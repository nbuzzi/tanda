//! What the editor shows about a word, and about the call that is being written.
use crate::doc::Doc;
use crate::names::{method_of, Def, Kind, Member};
use crate::scan::{self, Bit, Kind as Bits};
use crate::show;
use serde_json::{json, Value};
use tanda_core::builtins::{self, Builtin};
use tanda_core::{Span, Type};

fn code(text: &str) -> String {
    format!("```tanda\n{text}\n```")
}

fn plain(name: &str) -> Option<&'static Builtin> {
    let same = || builtins::SAME.iter().find(|(other, _)| *other == name).map(|(_, same)| *same);
    let (_, b) = builtins::find(name).or_else(|| builtins::find(same()?))?;
    (!b.name.contains('.')).then_some(b)
}

/// The member whose name stands here
fn member(doc: &Doc, span: Span) -> Option<&Member> {
    doc.names().members.iter().find(|m| m.name.span == span)
}

fn builtin_of(doc: &Doc, m: &Member) -> Option<(&'static Builtin, Option<Type>)> {
    let types = doc.types(m.piece);
    let of = types.of(m.of);
    let found = of.and_then(|t| method_of(t, &m.name.text, None)).or_else(|| plain(&m.name.text));
    match (found, of) {
        (Some(b), of) => Some((b, of.cloned())),
        // The type is not known, and only one type has a method with this name.
        (None, None) => {
            let mut all = builtins::ALL.iter().filter(|b| b.name.split_once('.').is_some_and(|(_, n)| n == m.name.text));
            all.next().filter(|_| all.next().is_none()).map(|b| (b, None))
        }
        _ => None,
    }
}

pub fn hover(doc: &Doc, at: usize) -> Option<Value> {
    // In a text there is nothing to say, unless an annotation names a function there.
    if scan::inside(doc.bits(), at).is_some() && doc.uses_at(at).is_empty() {
        return None;
    }
    let (start, end) = scan::word_at(&doc.text, at);
    let word = &doc.text[start..end];
    let span = Span::new(start, end);
    if word.is_empty() || word.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let text = described(doc, word, span, at)?;
    Some(json!({"contents": {"kind": "markdown", "value": text}, "range": doc.span(span)}))
}

fn described(doc: &Doc, word: &str, span: Span, at: usize) -> Option<String> {
    // `@get` is not the builtin `get`.
    if scan::before(doc.bits(), span.start as usize).is_some_and(|i| doc.bits()[i].text(&doc.text) == "@") {
        let (_, written, help) = show::ANNOTATIONS.iter().chain(show::RULES).find(|a| a.0 == word)?;
        return Some(format!("{}\n\n{help}", code(&show::annotation_text(written))));
    }
    let uses = doc.uses_at(at);
    if !uses.is_empty() {
        let one = |def: &Def| {
            let ty = if let Kind::Local { .. } = def.kind { doc.type_of(def) } else { None };
            let mut text = code(&show::def_text(&doc.read().program, def, ty.as_ref()));
            // A record says what is in it.
            if let Some(Type::Record(shape)) = ty.map(|t| if let Type::List(t) = t { *t } else { t }).filter(|_| uses.len() == 1) {
                if let Some(name) = &shape.name {
                    let fields: Vec<String> = shape.fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                    text.push_str(&format!("\n{}", code(&format!("struct {name} {{ {} }}", fields.join(", ")))));
                }
            }
            if let Some(comment) = comment(doc, def) {
                text.push_str(&format!("\n\n{comment}"));
            }
            text
        };
        let all: Vec<String> = uses.iter().map(|u| one(doc.def(u))).collect();
        return Some(all.join("\n\n"));
    }
    if let Some(m) = member(doc, span) {
        let types = doc.types(m.piece);
        if !m.call {
            let ty = types.of(m.whole)?;
            let of = types.of(m.of).map(|t| format!("{t}.")).unwrap_or_default();
            return Some(code(&format!("{of}{word}: {ty}")));
        }
        let Some((b, of)) = builtin_of(doc, m) else {
            let same =
                builtins::NOTHING.contains(&word).then(|| format!("`{word}` does nothing here: values are copied when they have to be."));
            return same.or_else(|| types.of(m.whole).map(|t| code(&format!("{word}(...): {t}"))));
        };
        let (sig, _) = show::builtin_text(b, of.as_ref(), true);
        let of = of.map_or_else(|| b.name.split('.').next().unwrap_or("").to_string(), |t| t.to_string());
        let mut text = code(&format!("{of}.{sig}"));
        let real = b.name.rsplit('.').next().unwrap_or(b.name);
        let mut say = |line: &str| {
            if !line.is_empty() {
                text.push_str(&format!("\n\n{line}"));
            }
        };
        if real != word {
            say(&format!("`{word}` is `{real}` here."));
        }
        say(&show::builtin_help(b));
        if let Some(ty) = types.of(m.whole).filter(|t| **t != Type::Unit) {
            say(&format!("Gives `{ty}` here."));
        }
        return Some(text);
    }
    let bits = doc.bits();
    let i = bits.iter().position(|b| b.start == span.start as usize && b.kind == Bits::Word)?;
    let sign = |i: Option<usize>| i.and_then(|i| bits.get(i)).map_or("", |b| b.text(&doc.text));
    if doc.read().program.needs.iter().any(|n| n.kind.span == span) {
        return show::effect_help(word).map(String::from);
    }
    if sign(i.checked_sub(1)) == "." {
        return None;
    }
    if let Some(help) = show::word_help(word) {
        return Some(help.into());
    }
    if let Some(help) = show::type_help(word) {
        return Some(help);
    }
    let b = plain(word).filter(|_| matches!(sign(Some(i + 1)), "(" | "::" | ")" | ","))?;
    let help = show::builtin_help(b);
    Some(format!("{}\n\n{help}", code(&show::builtin_text(b, None, false).0)))
}

/// The lines of comment right above a declaration
fn comment(doc: &Doc, def: &Def) -> Option<String> {
    if matches!(def.kind, Kind::Local { .. } | Kind::Param) {
        return None;
    }
    let mut line = doc.lines.line_of(def.span.start as usize);
    let mut out = vec![];
    while line > 0 {
        line -= 1;
        let (start, end) = doc.lines.range(&doc.text, line);
        let text = doc.text[start..end].trim();
        let Some(rest) = text.strip_prefix("//").or_else(|| text.strip_prefix("# ")) else { break };
        out.push(rest.trim_start_matches('/').trim());
    }
    out.reverse();
    (!out.is_empty()).then(|| out.join("  \n"))
}

// ---- the call that is being written ----

/// The `(` of the innermost call around a place, and which argument it is in
fn open_call(src: &str, bits: &[Bit], at: usize) -> Option<(usize, usize)> {
    // For each open bracket: where, and how many commas were at its level
    let mut open: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while let Some(b) = bits.get(i).filter(|b| b.start < at) {
        if b.kind == Bits::Sign {
            match b.text(src) {
                "(" | "[" | "{" => open.push((i, 0)),
                ")" | "]" | "}" if b.end <= at => {
                    open.pop();
                }
                "," => {
                    if let Some(last) = open.last_mut() {
                        last.1 += 1;
                    }
                }
                // The commas between the bars of a lambda separate no arguments.
                "|" => {
                    let begins = i == 0 || matches!(bits[i - 1].text(src), "(" | "," | "=" | "{" | "=>" | "[" | ":");
                    let close = (i + 1..bits.len()).find(|j| bits[*j].text(src) == "|");
                    match close.filter(|j| begins && bits[*j].start < at) {
                        Some(j) => i = j,
                        None if begins => return open.iter().rfind(|(i, _)| bits[*i].text(src) == "(").copied(),
                        None => {}
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    let (i, commas) = *open.last()?;
    // In a list inside of the call, the call is still what one wants to see. In a block or a record it is not.
    match bits[i].text(src) {
        "(" => Some((i, commas)),
        "[" => open.iter().rfind(|(i, _)| bits[*i].text(src) == "(").copied(),
        _ => None,
    }
}

/// The function of the program in whose arguments the cursor is, and how many of its parameters stand before the dot
pub fn called(doc: &Doc, at: usize) -> Option<(&tanda_core::ast::FnDecl, usize)> {
    let (src, bits, p) = (&doc.text, doc.bits(), &doc.read().program);
    let i = open_call(src, bits, at)?.0.checked_sub(1)?;
    let name = bits[i];
    let sign = |back: usize| i.checked_sub(back).map_or("", |i| bits[i].text(src));
    let func = || p.funcs.iter().find(|f| f.name.text == name.text(src) && f.owner.is_none());
    let method = |def: Option<usize>| match doc.names().defs[def?].kind {
        Kind::Func(i) => p.funcs.get(i),
        _ => None,
    };
    match sign(1) {
        "fn" => None,
        "::" => Some((method(doc.names().kin.method(sign(2), name.text(src)))?, 0)),
        "." => {
            let of = member(doc, Span::new(name.start, name.end)).and_then(|m| doc.types(m.piece).of(m.of).cloned());
            let own = of.and_then(|of| method(doc.names().method(&of, name.text(src))));
            Some((own.or_else(func)?, 1))
        }
        _ => Some((func()?, 0)),
    }
}

pub fn signature(doc: &Doc, at: usize) -> Option<Value> {
    let (src, bits) = (&doc.text, doc.bits());
    if scan::inside(bits, at).is_some_and(|b| b.kind == Bits::Comment) {
        return None;
    }
    let (open, argument) = open_call(src, bits, at)?;
    // `text.json::<Row>(`: the name stands before the types.
    let mut i = open.checked_sub(1)?;
    if bits[i].text(src) == ">" {
        i = (0..i).rev().find(|j| bits[*j].text(src) == "::")?.checked_sub(1)?;
    }
    let name = bits[i];
    if name.kind != Bits::Word {
        return None;
    }
    let (word, span) = (name.text(src), Span::new(name.start, name.end));
    let sign = |back: usize| i.checked_sub(back).map_or("", |i| bits[i].text(src));
    let p = &doc.read().program;
    let func = || p.funcs.iter().find(|f| f.name.text == word && f.owner.is_none());
    let method = |def: Option<usize>| match doc.names().defs[def?].kind {
        Kind::Func(i) => p.funcs.get(i),
        _ => None,
    };
    let mut help = String::new();
    let (label, places) = if sign(1) == "fn" {
        return None;
    } else if sign(1) == "." {
        let m = member(doc, span);
        let own = m.and_then(|m| method(doc.names().method(doc.types(m.piece).of(m.of)?, word)));
        if let Some(f) = own {
            let (params, result) = show::func_parts(f);
            return Some(shown(show::call_text(word, params.get(1..).unwrap_or(&[]), &result), help, argument));
        }
        match (m.and_then(|m| builtin_of(doc, m)), func()) {
            (Some((b, of)), None) => {
                help = show::builtin_help(b);
                show::builtin_text(b, of.as_ref(), true)
            }
            (Some((b, of)), Some(_)) if of.as_ref().is_some_and(|t| method_of(t, word, None).is_some()) => {
                help = show::builtin_help(b);
                show::builtin_text(b, of.as_ref(), true)
            }
            (_, Some(f)) => {
                let (params, result) = show::func_parts(f);
                show::call_text(word, params.get(1..).unwrap_or(&[]), &result)
            }
            _ => return None,
        }
    } else if let (true, Some(f)) = (sign(1) == "::", method(doc.names().kin.method(sign(2), word))) {
        let (params, result) = show::func_parts(f);
        show::call_text(&format!("{}::{word}", sign(2)), &params, &result)
    } else if sign(1) == "::" {
        let e = p.enums.iter().find(|e| e.name.text == sign(2))?;
        let (_, types) = e.variants.iter().find(|(n, _)| n.text == word)?;
        let types: Vec<String> = types.iter().map(show::type_text).collect();
        show::call_text(&format!("{}::{word}", e.name.text), &types, &e.name.text)
    } else if let Some(f) = func() {
        let (params, result) = show::func_parts(f);
        show::call_text(word, &params, &result)
    } else if let Some(f) = p.externs.iter().find(|f| f.name.text == word) {
        let (params, result) = show::extern_parts(f);
        show::call_text(word, &params, &result)
    } else if let "Some" | "Ok" | "Err" = word {
        let result = if word == "Some" { "Option<T>" } else { "Result<T, E>" };
        show::call_text(word, &[if word == "Err" { "E".into() } else { "T".into() }], result)
    } else {
        let b = plain(word)?;
        help = show::builtin_help(b);
        show::builtin_text(b, None, false)
    };
    Some(shown((label, places), help, argument))
}

fn shown((label, places): (String, Vec<(usize, usize)>), help: String, argument: usize) -> Value {
    let units = |at: usize| label[..at].encode_utf16().count();
    let params: Vec<Value> = places.iter().map(|(a, b)| json!({"label": [units(*a), units(*b)]})).collect();
    let mut one = json!({"label": label, "parameters": params});
    if !help.is_empty() {
        one["documentation"] = json!({"kind": "markdown", "value": help});
    }
    json!({"signatures": [one], "activeSignature": 0, "activeParameter": argument})
}
