//! Files of views, such as `views/invoice.tanda.html`: HTML with values and logic in it. Each `@view` becomes a plain function that gives an
//! `HtmlNode`, so names, types and matches in it are checked like everywhere, and nothing of the file is read again when a page is made.
//!
//! The function appends to one text: what is always the same as it stands, and each value through the builtin for its place. Those
//! builtins, `html.value` and its relatives, have a name that no program can write.
mod names;
mod reader;
mod tags;

use crate::lexer::{lex_piece, Lexed, Tok, Token, Until};
use std::collections::{HashMap, HashSet};
use tanda_core::ast::Program;
use tanda_core::{Diag, Span};

/// Does `use` of this file bring views?
pub(crate) fn is_view(name: &str) -> bool {
    name.ends_with(".tanda.html")
}

/// A parameter of a function, for a tag that names it
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Param {
    pub name: String,
    /// Its type is an `Option`.
    pub option: bool,
    /// Where its value is written, in the texts of all files
    pub default: Option<(usize, usize)>,
}

/// The functions of all files of the program
pub(crate) type Signatures = HashMap<String, Vec<Param>>;

/// Collects the functions that a file declares.
pub(crate) fn signatures(lexed: &Lexed, out: &mut Signatures) {
    let tokens = &lexed.tokens;
    for i in 0..tokens.len().saturating_sub(2) {
        if let (Tok::Word("fn"), Tok::Name(name)) = (tokens[i].tok, tokens[i + 1].tok) {
            // Generic parameters may stand before the bracket.
            let open = tokens[i + 2..].iter().take(60).position(|t| matches!(t.tok, Tok::Word("(" | "{" | ";")));
            if let Some(params) = open.and_then(|n| params(&tokens[i + 2 + n..])) {
                out.insert(name.to_string(), params);
            }
        }
    }
}

/// `(a: Int, b: Option<Str> = None)`
fn params(tokens: &[Token]) -> Option<Vec<Param>> {
    let mut out: Vec<Param> = vec![];
    let (mut depth, mut begins, mut from) = (0usize, true, None);
    for (i, token) in tokens.iter().enumerate() {
        let sign = if let Tok::Word(sign) = token.tok { sign } else { "" };
        if i == 0 && sign != "(" {
            return None;
        }
        let ends = depth == 1 && matches!(sign, "," | ")");
        if ends {
            if let (Some(start), Some(param)) = (from.take(), out.last_mut()) {
                param.default = Some((start, tokens[i - 1].span.end as usize));
            }
        }
        match (token.tok, sign) {
            (_, "(" | "[" | "{") => depth += 1,
            (_, ")" | "]" | "}") => depth = depth.checked_sub(1)?,
            (Tok::Name(name), _) if depth == 1 && begins && matches!(tokens.get(i + 1)?.tok, Tok::Word(":")) => {
                let option = matches!(tokens.get(i + 2)?.tok, Tok::Name("Option"));
                out.push(Param { name: name.into(), option, default: None });
                begins = false;
            }
            (_, "=") if depth == 1 => from = Some(tokens.get(i + 1)?.span.start as usize),
            _ => {}
        }
        if depth == 0 {
            return Some(out);
        }
        begins |= ends;
    }
    None
}

/// What other files have to know about a file of views before it is read: the files that it uses, and its views.
pub(crate) fn outline(src: &str, from: usize, out: &mut Signatures) -> (Vec<(String, Span)>, Vec<String>) {
    let (mut uses, mut views) = (vec![], vec![]);
    let mut at = from;
    while let Some(next) = src[at..].find('@') {
        at += next;
        if src[at..].starts_with("@*") {
            at = src[at..].find("*@").map_or(src.len(), |n| at + n + 2);
            continue;
        }
        let alone = src[from..at].bytes().rev().take_while(|b| *b != b'\n').all(|b| matches!(b, b' ' | b'\t' | b'\r'));
        at += 1;
        if !alone {
            continue;
        }
        if let Some(rest) = src[at..].strip_prefix("use ") {
            let quote = src.len() - rest.trim_start().len();
            let text = &src[quote..];
            if let Some(end) = text.strip_prefix('"').and_then(|t| t.find(['"', '\n'])).filter(|end| text.as_bytes()[end + 1] == b'"') {
                uses.push((text[1..=end].to_string(), Span::new(quote, quote + end + 2)));
            }
        } else if let Some(rest) = src[at..].strip_prefix("view ") {
            let rest = rest.trim_start();
            let len = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
            let open = src.len() - rest.len() + len;
            let found = lex_piece(src, open, Until::Brackets).filter(|_| src[open..].starts_with('('));
            out.insert(rest[..len].to_string(), found.and_then(|piece| params(&piece.lexed.tokens)).unwrap_or_default());
            views.push(rest[..len].to_string());
        }
    }
    (uses, views)
}

/// Reads the file of views that begins at `from` and goes to the end of `src`. `all` has the texts of all files.
pub(crate) fn parse(all: &str, src: &str, from: usize, names: &HashSet<String>, known: &Signatures) -> Result<Program, Vec<Diag>> {
    let mut reader = reader::Reader::new(all, src, from, names, known);
    reader.file();
    if reader.errors.is_empty() {
        Ok(reader.program)
    } else {
        Err(crate::sorted(reader.errors))
    }
}
