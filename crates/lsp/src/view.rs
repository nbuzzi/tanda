//! What an editor draws over and beside the text: colours by meaning, types after names, what can be folded, and the formatted text.
use crate::doc::Doc;
use crate::names::Kind;
use crate::scan;
use serde_json::{json, Value};
use tanda_core::Span;

/// The kinds of a coloured name. Their position is the number that the protocol sends.
pub const TOKENS: &[&str] = &["variable", "parameter", "function", "method", "property", "struct", "enum", "enumMember"];
/// Each one is a bit of a number.
pub const MARKS: &[&str] = &["declaration", "readonly"];
const PROPERTY: usize = 4;
const METHOD: usize = 3;

/// Every name whose meaning is known without types, so that the colours do not change while a line is unfinished.
pub fn tokens(doc: &Doc) -> Value {
    let names = doc.names();
    let mut all: Vec<(Span, usize, u32)> = vec![];
    for u in &names.uses {
        let def = &names.defs[u.def];
        let kind = match def.kind {
            Kind::Local { .. } | Kind::Const(_) => 0,
            Kind::Param => 1,
            Kind::Func(_) => 2,
            Kind::Field(..) => PROPERTY,
            Kind::Struct(_) => 5,
            Kind::Enum(_) => 6,
            Kind::Variant(..) => 7,
        };
        let marks = u32::from(def.span == u.span) | u32::from(matches!(def.kind, Kind::Const(_))) << 1;
        all.push((u.span, kind, marks));
    }
    all.extend(names.fields().map(|span| (span, PROPERTY, 0)));
    all.extend(names.members.iter().filter(|m| m.call).map(|m| (m.name.span, METHOD, 0)));
    // The first one of a place counts: the variable of `{name}`, and then the field.
    all.sort_by_key(|t| (t.0.start, t.1));
    let (mut out, mut line, mut column, mut last) = (vec![], 0, 0, 0);
    for (span, kind, marks) in all {
        if span.start < last || span.end <= span.start {
            continue;
        }
        last = span.end;
        let place = doc.lines.position(&doc.text, span.start as usize);
        let (l, c) = (place["line"].as_u64().unwrap_or(0), place["character"].as_u64().unwrap_or(0));
        let from = if l == line { column } else { 0 };
        // Names have one unit for each byte: no other letters are allowed in them.
        out.extend([l - line, c - from, u64::from(span.end - span.start), kind as u64, u64::from(marks)]);
        (line, column) = (l, c);
    }
    json!({"data": out})
}

/// Longer types are cut, and shown whole when the mouse is over them.
const WIDTH: usize = 40;

/// The types that nobody wrote, between two places
pub fn hints(doc: &Doc, from: usize, to: usize) -> Value {
    let mut out = vec![];
    let mut defs: Vec<_> = doc.names().defs.iter().collect();
    defs.sort_by_key(|d| d.span.start);
    for def in defs {
        if (def.span.end as usize) < from || to < def.span.start as usize {
            continue;
        }
        let Some(simple) = doc.names().bare(def) else { continue };
        let Some(ty) = doc.type_of(def) else { continue };
        let text = ty.to_string();
        let mut hint = json!({"position": doc.lines.position(&doc.text, def.span.end as usize), "kind": 1});
        if text.chars().count() > WIDTH {
            hint["label"] = format!(": {}…", text.chars().take(WIDTH - 1).collect::<String>()).into();
            hint["tooltip"] = text.into();
        } else {
            hint["label"] = format!(": {text}").into();
            if simple {
                let at = Span { start: def.span.end, end: def.span.end };
                hint["textEdits"] = json!([{"range": doc.span(at), "newText": format!(": {text}")}]);
            }
        }
        out.push(hint);
    }
    out.into()
}

/// Brackets, comments and texts of more than one line
pub fn folds(doc: &Doc) -> Value {
    let line = |at: usize| doc.lines.line_of(at);
    let mut all: Vec<(usize, usize, Option<&str>)> = vec![];
    let (mut open, mut texts) = (vec![], vec![]);
    // Line comments that follow each other, each one alone on its line
    let mut run: Option<(usize, usize)> = None;
    let mut code = None;
    for bit in doc.bits() {
        let (first, last) = (line(bit.start), line(bit.end.max(bit.start + 1) - 1));
        let text = bit.text(&doc.text);
        match bit.kind {
            scan::Kind::Comment if bit.open && !text.starts_with("/*") => {
                run = match run {
                    Some((from, to)) if to + 1 == first => Some((from, first)),
                    old => {
                        all.extend(old.map(|(from, to)| (from, to, Some("comment"))));
                        (code != Some(first)).then_some((first, first))
                    }
                };
                continue;
            }
            scan::Kind::Comment => all.push((first, last, Some("comment"))),
            scan::Kind::Text => {
                if !bit.after_hole {
                    texts.push(first);
                }
                if !bit.open {
                    all.extend(texts.pop().map(|from| (from, last, None)));
                }
            }
            scan::Kind::Sign if matches!(text, "(" | "[" | "{") => open.push(first),
            // The line with the bracket that closes stays.
            scan::Kind::Sign if matches!(text, ")" | "]" | "}") => all.extend(open.pop().map(|from| (from, first.saturating_sub(1), None))),
            _ => {}
        }
        code = Some(last);
    }
    all.extend(run.map(|(from, to)| (from, to, Some("comment"))));
    all.retain(|(from, to, _)| from < to);
    // An editor shows one mark for a line: that of the largest.
    all.sort_by_key(|(from, to, _)| (*from, std::cmp::Reverse(*to)));
    all.dedup_by_key(|f| f.0);
    let fold = |(from, to, kind): (usize, usize, Option<&str>)| {
        let mut out = json!({"startLine": from, "endLine": to});
        if let Some(kind) = kind {
            out["kind"] = kind.into();
        }
        out
    };
    all.into_iter().map(fold).collect()
}

/// The edit that puts the text in order, over the lines that change. None when there is nothing to do, or the program has a mistake.
pub fn format(doc: &Doc) -> Value {
    let old = &doc.text;
    let Ok(new) = tanda_syntax::format(old) else { return json!([]) };
    if new == *old {
        return json!([]);
    }
    let same = |a: &mut dyn Iterator<Item = &str>, b: &mut dyn Iterator<Item = &str>| -> usize {
        a.zip(b).take_while(|(a, b)| a == b).map(|(a, _)| a.len()).sum()
    };
    let before = same(&mut old.split_inclusive('\n'), &mut new.split_inclusive('\n'));
    let (a, b) = (&old[before..], &new[before..]);
    let after = same(&mut a.split_inclusive('\n').rev(), &mut b.split_inclusive('\n').rev());
    let span = Span::new(before, old.len() - after);
    json!([{"range": doc.span(span), "newText": &b[..b.len() - after]}])
}

/// The tests of a program, for a list of them
pub fn tests(doc: &Doc) -> Value {
    doc.read().program.tests.iter().map(|t| json!({"name": t.name, "range": doc.span(t.span)})).collect()
}
