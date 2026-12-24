//! One way to write a program: spaces, indentation and empty lines. Where a line ends stays the decision of the author, and what stands
//! inside of a text or a comment is never touched.
//!
//! It changes nothing but the space between tokens. Before the new text is given out it is read again: the tree, the tokens, the comments
//! and the line breaks between them have to be the same as before.
use crate::lexer::{Tok, Token};
use crate::parser::{BODY, HEAD, INFIX, JOINS, PART, PREFIX, TIGHT};
use crate::{lexer, walk};
use tanda_core::{ast::Program, Diag, Span};

const STEP: &str = "  ";

/// The program as it should be written, or the messages of the parser when it is none.
pub fn format(source: &str) -> Result<String, Vec<Diag>> {
    let (before, parser) = crate::read(source)?;
    let (items, end) = items(source, &parser.tokens, &parser.marks);
    let text = write(source, &items, end);
    if text == source {
        return Ok(text);
    }
    let same = crate::read(&text).is_ok_and(|(after, parser)| {
        let (new, _) = self::items(&text, &parser.tokens, &parser.marks);
        let alike = |(a, b): (&Item, &Item)| a.text == b.text && (a.lines > 0) == (b.lines > 0);
        new.len() == items.len() && new.iter().zip(&items).all(alike) && without_places(after) == without_places(before)
    });
    if !same {
        let msg = "error inside of tanda: the formatter would change what this program means, so it left it as it is";
        return Err(vec![Diag::new("P000", Span::default(), msg)]);
    }
    Ok(text)
}

fn without_places(mut program: Program) -> Program {
    walk::move_spans(&mut program, &|_| Span::default());
    program
}

/// A token, a whole text with its holes, a comment, or an attribute such as `#[derive(Debug)]`
struct Item<'a> {
    text: &'a str,
    /// None for a comment or attribute
    tok: Option<Tok<'a>>,
    marks: u8,
    /// How many lines end between the one before and this one
    lines: usize,
}

impl Item<'_> {
    fn is(&self, word: &str) -> bool {
        matches!(self.tok, Some(Tok::Word(w)) if w == word)
    }
    fn is_any(&self, words: &[&str]) -> bool {
        matches!(self.tok, Some(Tok::Word(w)) if words.contains(&w))
    }
    fn has(&self, mark: u8) -> bool {
        self.marks & mark != 0
    }
    fn opens(&self) -> bool {
        self.is_any(&["(", "[", "{"])
    }
    fn closes(&self) -> bool {
        self.is_any(&[")", "]", "}"])
    }
}

/// With it, how its lines end: like the first one, and one inside of a text does not count.
fn items<'a>(source: &'a str, tokens: &[Token<'a>], marks: &[u8]) -> (Vec<Item<'a>>, &'static str) {
    let mut out: Vec<Item> = vec![];
    let mut end = None;
    let (mut at, mut i) = (0, 0);
    while let Some(token) = tokens.get(i) {
        let mut start = token.span.start as usize;
        let mut lines = 0;
        while at < start {
            let rest = &source[at..start];
            let c = rest.chars().next().unwrap_or(' ');
            let len = match c {
                '/' | '#' => lexer::comment_length(rest),
                // The `'static` of `&'static str` goes with its `&`.
                '\'' => 1 + rest[1..].bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count(),
                // The parser cut the `>=` of `let x: Vec<Int>= y`.
                '>' => {
                    start = at;
                    break;
                }
                _ => {
                    if c == '\n' {
                        lines += 1;
                        end.get_or_insert(if source[..at].ends_with('\r') { "\r\n" } else { "\n" });
                    }
                    at += c.len_utf8();
                    continue;
                }
            };
            match out.last_mut().filter(|_| c == '\'') {
                Some(mark) => {
                    let from = at - mark.text.len();
                    mark.text = &source[from..at + len];
                    mark.marks &= !PREFIX;
                }
                None => out.push(Item { text: rest[..len].trim_end(), tok: None, marks: 0, lines: std::mem::take(&mut lines) }),
            }
            at += len;
        }
        if token.tok == Tok::End {
            break;
        }
        let first = i;
        // A text with holes is one thing, with everything in it.
        let mut depth = 0;
        loop {
            depth += i32::from(tokens[i].tok == Tok::Open) - i32::from(tokens[i].tok == Tok::Close);
            at = tokens[i].span.end as usize;
            i += 1;
            if depth <= 0 || i >= tokens.len() {
                break;
            }
        }
        out.push(Item { text: &source[start..at], tok: Some(token.tok), marks: marks.get(first).copied().unwrap_or(0), lines });
    }
    // Nothing stands before the first one, so its line breaks mean nothing.
    if let Some(first) = out.first_mut() {
        first.lines = 1;
    }
    (out, end.unwrap_or("\n"))
}

/// Goes on with what stands before it: `.map(f)` on a line of its own
const GOES_ON: &[&str] = &[".", "?", "=", "+=", "-=", "*=", "/=", "%=", "=>", "->", ":", "::"];
/// Nothing is complete after these.
const WAITS: &[&str] =
    &["=", "+=", "-=", "*=", "/=", "%=", "=>", "->", ":", "::", ".", "return", "if", "while", "match", "for", "in", "let", "mut", "assert"];

fn write(source: &str, items: &[Item], end: &str) -> String {
    let mut out = String::with_capacity(source.len() + source.len() / 8);
    if source.starts_with('\u{feff}') {
        out.push('\u{feff}');
    }
    // For each open bracket, how far its line is indented, and if it has no spaces inside
    let mut open: Vec<(usize, bool)> = vec![];
    let mut level = 0;
    // Words that wait for their body: how many brackets are open there, and how far their line is indented. When the condition of an
    // `if` takes several lines, its body stands under the `if`.
    let mut heads: Vec<(usize, usize)> = vec![];
    // The token before, which is not a comment
    let mut last: Option<&Item> = None;
    for (i, item) in items.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| &items[i]);
        match before {
            Some(before) if item.lines == 0 => {
                if space(before, item, items.get(i + 1), i.checked_sub(2).map(|i| &items[i]), open.last().is_some_and(|o| o.1)) {
                    out.push(' ');
                }
            }
            _ => {
                let empty = item.lines > 1 && before.is_some_and(|b| !b.opens()) && !item.closes();
                if before.is_some() {
                    out.push_str(if empty { end } else { "" });
                    out.push_str(end);
                }
                level = indentation(&items[i..], last, &open);
                (0..level).for_each(|_| out.push_str(STEP));
            }
        }
        out.push_str(item.text);
        if item.has(HEAD) {
            heads.push((open.len(), level));
        }
        if item.opens() {
            let head = if item.has(BODY) { heads.pop_if(|h| h.0 == open.len()) } else { None };
            open.push((head.map_or(level, |h| h.1), item.has(TIGHT)));
        } else if item.closes() {
            open.pop();
        }
        if item.tok.is_some() {
            last = Some(item);
        }
    }
    if !items.is_empty() {
        out.push_str(end);
    }
    out
}

fn indentation(line: &[Item], last: Option<&Item>, open: &[(usize, bool)]) -> usize {
    let inside = open.last().map_or(0, |o| o.0 + 1);
    // A comment stands like the code after it.
    let Some((n, first)) = line.iter().enumerate().find(|(_, item)| item.tok.is_some()) else { return inside };
    if first.closes() {
        return if n == 0 { inside.saturating_sub(1) } else { inside };
    }
    let Some(last) = last.filter(|l| !l.opens()) else { return inside };
    let more = first.has(INFIX | PART | JOINS) || first.is_any(GOES_ON) || last.has(INFIX | PREFIX) || last.is_any(WAITS);
    inside + usize::from(more)
}

/// Is there a space between two items on one line? `tight` is about the bracket around them.
fn space(a: &Item, b: &Item, after: Option<&Item>, before: Option<&Item>, tight: bool) -> bool {
    if a.tok.is_none() || b.tok.is_none() {
        // Around a comment, but not on the inner side of a bracket
        let edge = if a.tok.is_none() { b.is_any(&[")", "]", ",", ";"]) } else { a.is_any(&["(", "["]) };
        return !edge;
    }
    if b.is_any(&[",", ";"]) {
        return false;
    }
    if a.is("{") || b.is("}") {
        return !tight && !(a.is("{") && b.is("}"));
    }
    // `1 .0` would become a number.
    if let (Some(Tok::Int(_)), true, Some(Tok::Int(_))) = (a.tok, b.is("."), after.and_then(|i| i.tok)) {
        return !before.is_some_and(|i| i.is("."));
    }
    if a.has(PREFIX) || b.has(JOINS) || a.is_any(&["(", "[", ".", "::"]) || b.is_any(&[")", "]", ".", "::", "?", ":"]) {
        return one_sign(a.text, b.text);
    }
    true
}

/// Would these two be read as something else without a space, like `& &` and `| |`?
fn one_sign(a: &str, b: &str) -> bool {
    let signs = |s: &str| s.bytes().all(|b| b.is_ascii_punctuation() && !b"()[]{}\"'_".contains(&b));
    signs(a) && signs(b) && lexer::lex(&format!("{a}{b}")).tokens[0].tok != Tok::Word(a)
}
