//! Regular expressions, with the patterns used last kept compiled.
use crate::{bad, collect, quote, room, string, Lib, Table};
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use tanda_core::{clock, Error, Value};

pub const TABLE: Table = &[
    ("str.matches", Lib::Pure(|a, _| Ok(Value::Bool(compiled(string(a, 1)?)?.is_match(string(a, 0)?))))),
    (
        "str.captures",
        Lib::Pure(|a, _| {
            let found = compiled(string(a, 1)?)?.captures(string(a, 0)?);
            Ok(Value::option(found.map(|c| Value::list(c.iter().map(|g| Value::str(g.map_or("", |g| g.as_str()))).collect()))))
        }),
    ),
    (
        "str.find_all",
        Lib::Pure(|a, _| {
            collect(
                "str.find_all",
                compiled(string(a, 1)?)?.find_iter(string(a, 0)?).map(|m| {
                    clock::work(1);
                    Value::str(m.as_str())
                }),
            )
        }),
    ),
    ("str.replace_re", Lib::Pure(|a, _| replace(string(a, 0)?, string(a, 1)?, string(a, 2)?))),
];

const KEPT: usize = 128;

/// Does the whole text have this form?
pub fn fits(pattern: &str, text: &str) -> Result<bool, Error> {
    // By itself first, so that a message is about what was written.
    compiled(pattern)?;
    Ok(compiled(&format!(r"\A(?:{pattern})\z"))?.is_match(text))
}

fn compiled(pattern: &str) -> Result<Arc<Regex>, Error> {
    static CACHE: OnceLock<RwLock<HashMap<Box<str>, Arc<Regex>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(RwLock::default);
    if let Some(regex) = cache.read().unwrap_or_else(PoisonError::into_inner).get(pattern) {
        return Ok(regex.clone());
    }
    let regex = Arc::new(Regex::new(pattern).map_err(|e| problem(pattern, &e))?);
    let mut cache = cache.write().unwrap_or_else(PoisonError::into_inner);
    if cache.len() >= KEPT {
        cache.clear();
    }
    cache.insert(pattern.into(), regex.clone());
    Ok(regex)
}

/// The library draws the pattern with a mark below it over several lines. Here it is one line with the position.
fn problem(pattern: &str, error: &regex::Error) -> Error {
    if let regex::Error::CompiledTooBig(_) = error {
        return bad(format!("regex {} is too large", quote(pattern)));
    }
    let text = error.to_string();
    let what = text.lines().rev().find_map(|l| l.strip_prefix("error: ")).unwrap_or(&text).replace('\n', " ");
    let mark = text.lines().rev().find(|l| l.trim_start().starts_with('^') && l.trim().chars().all(|c| c == '^' || c == ' '));
    let place = match mark.and_then(|l| l.find('^')) {
        Some(column) if !pattern.contains('\n') && column >= 4 => format!(" at character {}", column - 3),
        _ => String::new(),
    };
    bad(format!("regex {}: {what}{place}", quote(pattern)))
}

enum Piece<'a> {
    Text(&'a str),
    Group(usize),
}

/// Reads `$1`, `$name`, `${1}`, `${name}` and `$$`. A group that the pattern does not have is an error instead of an empty text.
fn pieces<'a>(new: &'a str, regex: &Regex) -> Result<Vec<Piece<'a>>, Error> {
    let (mut out, mut rest) = (vec![], new);
    while let Some(at) = rest.find('$') {
        out.push(Piece::Text(&rest[..at]));
        let after = &rest[at + 1..];
        let end = |s: &str, f: fn(char) -> bool| s.find(|c| !f(c)).unwrap_or(s.len());
        if let Some(more) = after.strip_prefix('$') {
            out.push(Piece::Text("$"));
            rest = more;
            continue;
        }
        let (name, used) = if let Some((name, _)) = after.strip_prefix('{').and_then(|s| s.split_once('}')) {
            (name, name.len() + 2)
        } else if after.starts_with(|c: char| c.is_ascii_digit()) {
            let n = end(after, |c| c.is_ascii_digit());
            (&after[..n], n)
        } else {
            let n = end(after, |c| c.is_ascii_alphanumeric() || c == '_');
            (&after[..n], n)
        };
        rest = &after[used..];
        if used == 0 {
            out.push(Piece::Text("$"));
            continue;
        }
        let group = match name.parse::<usize>() {
            Ok(n) => (n < regex.captures_len()).then_some(n),
            Err(_) => regex.capture_names().position(|n| n == Some(name)),
        };
        out.push(Piece::Group(group.ok_or_else(|| {
            bad(format!("regex {} has no group {name:?}; ${{1}} marks the end of a number and $$ is a plain $", quote(regex.as_str())))
        })?));
    }
    out.push(Piece::Text(rest));
    Ok(out)
}

fn replace(text: &str, pattern: &str, new: &str) -> Result<Value, Error> {
    let regex = compiled(pattern)?;
    let pieces = pieces(new, &regex)?;
    let (mut out, mut last) = (String::with_capacity(text.len()), 0);
    for found in regex.captures_iter(text) {
        clock::work(1);
        let whole = found.get_match();
        out.push_str(&text[last..whole.start()]);
        last = whole.end();
        fill(&mut out, &pieces, &found);
        room(out.len())?;
    }
    out.push_str(&text[last..]);
    room(out.len())?;
    Ok(Value::str(out))
}

fn fill(out: &mut String, pieces: &[Piece], found: &Captures) {
    for piece in pieces {
        match piece {
            Piece::Text(t) => out.push_str(t),
            Piece::Group(n) => out.push_str(found.get(*n).map_or("", |g| g.as_str())),
        }
    }
}
