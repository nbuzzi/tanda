//! Reads a program that is not finished. The parser says what is wrong and where; what is missing is put in there, and a line that
//! cannot be understood is left out, until the parser takes the rest. The tree has the places of the text as it was written.
use crate::scan;
use tanda_core::ast::Program;
use tanda_core::{Diag, Span};
use tanda_syntax::walk;

/// Never gives a value, so it fits everywhere and causes no message of its own.
const NOTHING: &str = " loop {} ";
/// Stands for a name that is not written yet
const NAME: &str = " unnamed ";

pub struct Read {
    pub program: Program,
    /// What the parser says about the text as it is
    pub errors: Vec<Diag>,
    /// Where something was put in or left out
    pub spots: Vec<u32>,
    /// Something was left out, or a brace was put in at a guess: a name may be missing without a mistake of the author.
    pub guessed: bool,
}

/// Text that was put in: at this place of the original, this many bytes
type Added = (usize, usize);

/// The place in the original for one in the mended text
fn back(added: &[Added], at: usize) -> usize {
    let mut moved = 0;
    for (place, len) in added {
        let from = place + moved;
        if at <= from {
            break;
        }
        if at < from + len {
            return *place;
        }
        moved += len;
    }
    at - moved
}

/// `mark`: a place where `word` is put in before reading, for the cursor.
pub fn read(source: &str, mark: Option<(usize, &str)>) -> Read {
    let mut text = source.to_string();
    let mut added: Vec<Added> = vec![];
    if let Some((at, word)) = mark {
        text.insert_str(at, word);
        added.push((at, word.len()));
    }
    let mut out = Read { program: Program::default(), errors: vec![], spots: vec![], guessed: false };
    // By line: how often something was wrong in it
    let mut tries: Vec<(usize, u8)> = vec![];
    let mut all = true;
    for round in 0..MOST_ROUNDS {
        let errors = match tanda_syntax::parse(&text) {
            Ok(mut program) => {
                if !added.is_empty() {
                    let to = |s: Span| Span::new(back(&added, s.start as usize), back(&added, s.end as usize));
                    walk::move_spans(&mut program, &to);
                }
                out.program = program;
                return out;
            }
            Err(errors) => errors,
        };
        let original = |s: Span| Span::new(back(&added, s.start as usize), back(&added, s.end as usize));
        // The parser stops at a number of messages. As long as it does, the next round finds more of them.
        if all && mark.is_none() {
            let known: Vec<usize> = out.errors.iter().map(|e| line_start(source, e.span.start as usize)).collect();
            let more = errors.iter().filter(|e| known.is_empty() || !known.contains(&line_start(source, original(e.span).start as usize)));
            out.errors.extend(more.cloned().map(|mut e| {
                e.span = original(e.span);
                if let Some(fix) = &mut e.fix {
                    fix.span = original(fix.span);
                }
                e
            }));
        }
        all &= errors.len() >= PARSER_STOPS && out.errors.len() < 200;
        if round > MOST_ROUNDS / 2 {
            // Nothing helps any more: leave out more at once.
            tries.iter_mut().for_each(|t| t.1 = t.1.max(1));
        }
        let places: Vec<u32> = errors.iter().map(|e| original(e.span).start).collect();
        // From the end, so that the places before stay right.
        for (e, at) in errors.iter().zip(places).rev() {
            out.spots.push(at);
            let line = line_start(source, at as usize);
            let seen = match tries.iter_mut().find(|t| t.0 == line) {
                Some(t) => {
                    t.1 += 1;
                    t.1
                }
                None => {
                    tries.push((line, 0));
                    0
                }
            };
            let done = seen < 6 && {
                match repair(&text, e) {
                    Some((at, new, sure)) => {
                        out.guessed |= !sure;
                        text.insert_str(at, &new);
                        let place = back(&added, at);
                        let i = added.partition_point(|a| a.0 <= place);
                        added.insert(i, (place, new.len()));
                        true
                    }
                    None => match &e.fix {
                        // Shorter ones are filled up with spaces, so that nothing moves.
                        Some(fix) if fix.text.len() <= (fix.span.end - fix.span.start) as usize && fits(&text, fix.span) => {
                            let (from, to) = (fix.span.start as usize, fix.span.end as usize);
                            text.replace_range(from..to, &format!("{:1$}", fix.text, to - from));
                            true
                        }
                        _ => false,
                    },
                }
            };
            if !done {
                out.guessed = true;
                leave_out(&mut text, e.span, seen);
            }
        }
    }
    out.guessed = true;
    out
}

const MOST_ROUNDS: usize = 48;
/// The parser gives at most this many messages.
const PARSER_STOPS: usize = 10;

fn line_start(text: &str, at: usize) -> usize {
    text.as_bytes()[..at.min(text.len())].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}

fn fits(text: &str, span: Span) -> bool {
    span.start <= span.end && text.get(span.start as usize..span.end as usize).is_some()
}

/// What to put in, where, and whether that is sure to be what is missing.
fn repair(text: &str, e: &Diag) -> Option<(usize, String, bool)> {
    let at = (e.span.start as usize).min(text.len());
    if let Some(fix) = &e.fix {
        // A bracket that only opens would need its end too: `MISSING` has both.
        let opens = fix.text.ends_with(['{', '(', '[']);
        if fix.span.start == fix.span.end && !fix.text.is_empty() && !opens && text.is_char_boundary(fix.span.start as usize) {
            // Spaces keep it apart from a word.
            return Some((fix.span.start as usize, format!(" {} ", fix.text), true));
        }
    }
    match e.code {
        "P002" if text[at..].starts_with('{') => Some((block_end(text, at), " }".into(), false)),
        "P003" => {
            let opening = text.get(at..e.span.end as usize).unwrap_or("");
            if opening.starts_with("/*") {
                return Some((text[at..].find("\n\n").map_or(text.len(), |i| at + i), "*/".into(), false));
            }
            if opening.ends_with('{') {
                // A hole of an f-string
                return None;
            }
            let quote = opening.trim_start_matches(|c| c != '"' && c != '\'');
            let long = quote.len() == 3 || opening.contains('#');
            // Also a text that may have several lines ends here, so that what follows is still read as code.
            let end = at + text[at..].find('\n').unwrap_or(text.len() - at);
            let hashes: String = opening.chars().filter(|c| *c == '#').collect();
            let quote = if long { quote.to_string() } else { quote.chars().take(1).collect() };
            Some((end, format!("{quote}{hashes}"), true))
        }
        "P001" => {
            let wanted = e.msg.strip_prefix("expected ")?;
            let wanted = &wanted[..wanted.rfind(", found ").unwrap_or(wanted.len())];
            let new = MISSING.iter().find(|(says, _)| wanted.starts_with(says)).map(|(_, new)| *new)?;
            // Right behind the last word, so that it does not end up in the next line.
            Some((code_end(text.get(..at)?), new.to_string(), true))
        }
        _ => None,
    }
}

/// How a message of the parser begins after "expected", and what makes the program whole there. When the words of a message change,
/// the line is left out instead, which costs only comfort. A test goes through them.
pub const MISSING: &[(&str, &str)] = &[
    ("a value", NOTHING),
    ("`=` and a value", " = loop {} "),
    ("`:` and a value", ": loop {} "),
    ("`:` and the type", ": Json "),
    ("`=>`", " => loop {} "),
    ("`{`", " {} "),
    ("`in`", " in loop {} "),
    ("`(`", "() "),
    ("`:`", ": loop {} "),
    ("a type", " Json "),
    ("a pattern", " _ "),
    ("a field or a method", NAME),
    ("a name", NAME),
    ("the name of", NAME),
];

/// The end of the code before a place: without spaces and comments
fn code_end(before: &str) -> usize {
    let bits = scan::scan(before);
    bits.iter().rfind(|b| b.kind != scan::Kind::Comment).map_or(0, |b| b.end)
}

/// Where the block most likely ends whose `{` is at `at`: before the next line that is not further to the right than its own.
fn block_end(text: &str, at: usize) -> usize {
    let own = line_start(text, at);
    let indent = |line: &str| line.len() - line.trim_start().len();
    let limit = indent(&text[own..]).min(at - own);
    let mut end = at + text[at..].find('\n').unwrap_or(text.len() - at);
    let mut from = end;
    while from < text.len() {
        let start = from + 1;
        let stop = start + text[start..].find('\n').unwrap_or(text.len() - start);
        let line = &text[start..stop];
        if !line.trim().is_empty() {
            if indent(line) <= limit {
                break;
            }
            end = stop;
        }
        from = stop;
    }
    // Not into a comment at the end of the line
    let line = line_start(text, end);
    line.max(line + code_end(&text[line..end]))
}

/// Puts spaces in the place of what the parser cannot read: first the rest of the line, then all of it, then what stands around it.
fn leave_out(text: &mut String, span: Span, tried: u8) {
    let at = (span.start as usize).min(text.len());
    let at = (0..=at).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let bytes = text.as_bytes();
    let end_of = |i: usize| i + bytes[i..].iter().position(|b| *b == b'\n').unwrap_or(bytes.len() - i);
    let blank = |t: &str| t.trim().is_empty();
    let (mut from, mut to) = match tried {
        0 => (at, end_of(at)),
        1 | 2 => (line_start(text, at), end_of(at)),
        _ => {
            // Up to the lines that are not indented
            let mut from = line_start(text, at);
            while from > 0 && matches!(bytes.get(from), Some(b' ' | b'\t' | b'\n' | b'\r' | b'}') | None) {
                from = line_start(text, from - 1);
            }
            let mut to = end_of(at);
            while to < bytes.len() && matches!(bytes.get(to + 1), Some(b' ' | b'\t' | b'\n' | b'\r' | b'}')) {
                to = end_of(to + 1);
            }
            (from, to)
        }
    };
    if tried > 8 || (from == to && at >= text.len()) || blank(&text[from..to]) {
        // The end of the file, or nothing left here: the last line that has something
        let last = text[..to].trim_end().len();
        (from, to) = if tried > 12 { (0, text.len()) } else { (line_start(text, last), last) };
    }
    let new: String = text[from..to].bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    text.replace_range(from..to, &new);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_places() {
        let added = [(2, 3), (5, 1)];
        // "ab" + "xxx" + "cde" + "y" + "f"
        let places: Vec<usize> = (0..=10).map(|i| back(&added, i)).collect();
        assert_eq!(places, [0, 1, 2, 2, 2, 2, 3, 4, 5, 5, 6]);
    }

    #[test]
    fn what_is_missing_is_put_in() {
        for (source, wants) in [
            ("let x = ", "a value"),
            ("let x ", "`=` and a value"),
            ("let m = {\"a\": 1, \"b\" }", "`:` and a value"),
            ("fn f(a) { }", "`:` and the type"),
            ("match 1 { 1 }", "`=>`"),
            ("if true", "`{`"),
            ("for x ", "`in`"),
            ("let x: ", "a type"),
            ("let ", "a pattern"),
            ("let a = 1; a.", "a field or a method"),
            ("Shape::", "a name"),
            ("struct ", "the name of"),
        ] {
            let text = format!("fn before() {{ }}\n{source}\nconst AFTER = 1");
            let read = read(&text, None);
            assert!(!read.errors.is_empty(), "{source}");
            assert_eq!(
                (read.program.funcs.len(), read.program.consts.len()),
                (if source.starts_with("fn") { 2 } else { 1 }, 1),
                "{source}"
            );
            assert!(!read.guessed, "{source}: {:?}", read.errors);
            assert!(MISSING.iter().any(|(says, _)| *says == wants && read.errors[0].msg.contains(says)), "{source}: {:?}", read.errors);
        }
    }

    #[test]
    fn a_broken_line_leaves_the_others() {
        for bad in [
            "let x = = 3;",
            "foo(a; b);",
            "@@@",
            "x y z",
            "let s = \"abc",
            "if x { let y = 1;",
            "}",
            "rows.map(|r|",
            "f\"{a\"",
            "''' ",
            ") ] }",
            "class A { }",
        ] {
            let text = format!("struct Row {{ a: Int }}\nlet first = 1;\n{bad}\n\nfn after() -> Int {{\n  let deep = 2;\n  deep\n}}\n");
            let read = read(&text, None);
            assert!(!read.errors.is_empty(), "{bad}");
            assert_eq!((read.program.structs.len(), read.program.funcs.len()), (1, 1), "{bad}");
            let f = &read.program.funcs[0];
            assert_eq!(&text[f.name.span.start as usize..f.name.span.end as usize], "after", "{bad}");
            assert_eq!(f.body.stmts.len(), 1, "{bad}");
        }
    }

    #[test]
    fn says_more_than_the_parser_does_at_once() {
        let text = "let a = @;\n".repeat(35);
        assert_eq!(read(&text, None).errors.len(), 35);
    }
}
