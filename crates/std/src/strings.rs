//! Text and bytes. Positions and lengths count characters.
use crate::{arg, bad, bytes, collect, quote, room, scan, share::Pool, size, string, Lib, Table, MAX_BYTES};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("str.len", Lib::Pure(|a, _| Ok(Value::Int(string(a, 0)?.chars().count() as i64)))),
    ("str.is_empty", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.is_empty())))),
    ("str.lines", Lib::Pure(|a, _| collect(scan::lines(string(a, 0)?).map(Value::str)))),
    (
        "str.words",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            let mut texts = Pool::new(WORDS, text.len());
            let mut shared = |word: &str| Value::Str(texts.text(word));
            match text.is_ascii() && !scan::simply() {
                true => collect(scan::words(text).map(&mut shared)),
                false => collect(text.split_whitespace().map(&mut shared)),
            }
        }),
    ),
    ("str.chars", Lib::Pure(|a, _| collect(string(a, 0)?.chars().map(char_value)))),
    ("str.split", Lib::Pure(|a, _| collect(string(a, 0)?.split(separator(a)?).map(Value::str)))),
    (
        "str.split_once",
        Lib::Pure(|a, _| {
            let parts = string(a, 0)?.split_once(separator(a)?);
            Ok(Value::option(parts.map(|(x, y)| Value::Tuple(Arc::new(vec![Value::str(x), Value::str(y)])))))
        }),
    ),
    ("str.trim", Lib::Pure(|a, _| same_or(a, str::trim))),
    ("str.trim_start", Lib::Pure(|a, _| same_or(a, str::trim_start))),
    ("str.trim_end", Lib::Pure(|a, _| same_or(a, str::trim_end))),
    ("str.strip_prefix", Lib::Pure(|a, _| Ok(Value::option(string(a, 0)?.strip_prefix(string(a, 1)?).map(Value::str))))),
    ("str.strip_suffix", Lib::Pure(|a, _| Ok(Value::option(string(a, 0)?.strip_suffix(string(a, 1)?).map(Value::str))))),
    ("str.upper", Lib::Pure(|a, _| Ok(Value::str(string(a, 0)?.to_uppercase())))),
    ("str.lower", Lib::Pure(|a, _| Ok(Value::str(string(a, 0)?.to_lowercase())))),
    ("str.contains", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.contains(string(a, 1)?))))),
    ("str.starts_with", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.starts_with(string(a, 1)?))))),
    ("str.ends_with", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.ends_with(string(a, 1)?))))),
    (
        "str.find",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            Ok(Value::option(text.find(string(a, 1)?).map(|at| Value::Int(text[..at].chars().count() as i64))))
        }),
    ),
    ("str.replace", Lib::Pure(|a, _| replace(string(a, 0)?, string(a, 1)?, string(a, 2)?))),
    (
        "str.repeat",
        Lib::Pure(|a, _| {
            let (text, times) = (string(a, 0)?, size(a, 1)?);
            room(text.len().saturating_mul(times))?;
            Ok(Value::str(text.repeat(times)))
        }),
    ),
    (
        "str.int",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            parse_int(text).map(Value::Int).ok_or_else(|| not_a_number(text, "a whole number"))
        }),
    ),
    (
        "str.float",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            parse_float(text).map(Value::Float).ok_or_else(|| not_a_number(text, "a number"))
        }),
    ),
    ("str.bytes", Lib::Pure(|a, _| Ok(Value::Bytes(Arc::new(string(a, 0)?.as_bytes().to_vec()))))),
    ("str.sha256", Lib::Pure(|a, _| Ok(sha256(string(a, 0)?.as_bytes())))),
    ("str.base64", Lib::Pure(|a, _| base64(string(a, 0)?.as_bytes()))),
    ("str.unbase64", Lib::Pure(|a, _| unbase64(string(a, 0)?))),
    ("bytes.len", Lib::Pure(|a, _| Ok(Value::Int(bytes(a, 0)?.len() as i64)))),
    (
        "bytes.text",
        Lib::Pure(|a, _| {
            std::str::from_utf8(bytes(a, 0)?).map(Value::str).map_err(|e| bad(format!("not UTF-8 at byte {}", e.valid_up_to())))
        }),
    ),
    ("bytes.sha256", Lib::Pure(|a, _| Ok(sha256(bytes(a, 0)?)))),
    ("bytes.base64", Lib::Pure(|a, _| base64(bytes(a, 0)?))),
];

/// Words that are kept while a text is cut into words, to share them
const WORDS: usize = 4096;

/// One character as text. The ones of ASCII are made once and shared.
pub fn char_value(c: char) -> Value {
    static ASCII: OnceLock<Vec<Arc<str>>> = OnceLock::new();
    let ascii = ASCII.get_or_init(|| (0..128u8).map(|b| Arc::from(char::from(b).encode_utf8(&mut [0; 4]) as &str)).collect());
    Value::Str(ascii.get(c as usize).cloned().unwrap_or_else(|| Arc::from(c.encode_utf8(&mut [0; 4]) as &str)))
}

/// The text itself, without a copy, when the function changes nothing.
fn same_or(args: &[Value], f: fn(&str) -> &str) -> Result<Value, Error> {
    let text = string(args, 0)?;
    let out = f(text);
    Ok(if out.len() == text.len() { arg(args, 0)?.clone() } else { Value::str(out) })
}

fn separator(args: &[Value]) -> Result<&str, Error> {
    match string(args, 1)? {
        "" => Err(bad("the separator is empty; chars() gives the characters")),
        s => Ok(s),
    }
}

fn replace(text: &str, old: &str, new: &str) -> Result<Value, Error> {
    if new.len() > old.len() && text.len().saturating_mul(new.len() + 1) > MAX_BYTES {
        room(text.len().saturating_add(text.matches(old).count().saturating_mul(new.len() - old.len())))?;
    }
    Ok(Value::str(text.replace(old, new)))
}

/// Spaces around it do not matter: the output of programs has them.
pub fn parse_int(text: &str) -> Option<i64> {
    scan::whole(text).or_else(|| text.trim().parse().ok())
}

/// As Rust reads it. Of the special values only `NaN`, `inf` and `-inf`, which is how they are shown, and no number too large for Float.
pub fn parse_float(text: &str) -> Option<f64> {
    if let Some(x) = scan::decimal(text) {
        return Some(x);
    }
    let text = text.trim();
    let x: f64 = text.parse().ok()?;
    (x.is_finite() || matches!(text, "NaN" | "inf" | "-inf")).then_some(x)
}

fn not_a_number(text: &str, what: &str) -> Error {
    let digits = text.trim().trim_start_matches(['+', '-']);
    let large = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    bad(format!("{} {}", quote(text), if large { "is too large".to_string() } else { format!("is not {what}") }))
}

fn sha256(data: &[u8]) -> Value {
    Value::str(Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn base64(data: &[u8]) -> Result<Value, Error> {
    room(data.len().div_ceil(3) * 4)?;
    Ok(Value::str(STANDARD.encode(data)))
}

/// Takes line breaks, missing `=` and the form for URLs as well.
fn unbase64(text: &str) -> Result<Value, Error> {
    let clean = text.bytes().filter(|b| !b.is_ascii_whitespace()).map(|b| match b {
        b'-' => b'+',
        b'_' => b'/',
        b => b,
    });
    let mut clean: Vec<u8> = clean.collect();
    let padding = clean.iter().rev().take(2).take_while(|b| **b == b'=').count();
    if padding > 0 && !clean.len().is_multiple_of(4) {
        return Err(bad("not base64: wrong length"));
    }
    clean.truncate(clean.len() - padding);
    let data = STANDARD_NO_PAD.decode(clean).map_err(|e| bad(format!("not base64: {}", e.to_string().to_lowercase())))?;
    Ok(Value::Bytes(Arc::new(data)))
}
