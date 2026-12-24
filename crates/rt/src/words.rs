//! The words of messages. They are those of `crates/vm/src/values.rs`, byte for byte, and a test runs both.
use crate::errors::Fault;
use std::fmt::{self, Write};
use tanda_core::value::Map;
use tanda_core::{Error, Value};

/// Json data nested deeper than this is refused, like when it is read.
const MAX_NESTED: usize = 256;

#[cold]
pub fn error(code: &'static str, msg: impl Into<String>) -> Fault {
    Box::new(Error::new(code, msg))
}

/// Something that the checker or the lowering should have made impossible.
#[cold]
pub fn fault(what: &str) -> Fault {
    error("R009", format!("a mistake of tanda itself: the runtime expected {what}"))
}

#[cold]
pub fn too_large(limit: usize) -> Fault {
    error("R009", format!("a list of more than {limit} values"))
}

#[cold]
pub fn too_long(bytes: usize) -> Fault {
    error("R009", format!("a text of more than {bytes} bytes"))
}

#[cold]
pub fn too_deep(limit: usize) -> Fault {
    error("R009", format!("more than {limit} calls inside of each other"))
}

#[cold]
pub fn no_item(at: i64, len: usize) -> Fault {
    error("R002", format!("no item {at} in a list of {len}"))
}

/// `names` as `names_of` gives them
#[cold]
pub fn no_key(key: &Value, names: String) -> Fault {
    error("R002", format!("no key {} in {names}", show(key)))
}

/// What is in a message: like the source, on one line, and cut when it is long.
pub fn show(value: &Value) -> String {
    struct Short(String);
    impl Write for Short {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            let left = 120usize.saturating_sub(self.0.len());
            if text.len() <= left {
                self.0.push_str(text);
                return Ok(());
            }
            let end = (0..=left).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
            self.0.push_str(&text[..end]);
            self.0.push_str("...");
            Err(fmt::Error)
        }
    }
    let mut out = Short(String::new());
    let _cut = write!(out, "{value:?}");
    out.0
}

pub fn kind(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::List(items) => format!("a list of {}", items.len()),
        Value::Map(_) => "an object".into(),
        other => show(other),
    }
}

/// How many keys a message shows
pub const SHOWN: usize = 20;

/// The first keys of a map of so many.
pub fn names_of(first: &[Value], all: usize) -> String {
    let mut out: Vec<String> = first.iter().map(|k| if let Value::Str(s) = k { s.to_string() } else { show(k) }).collect();
    if all > SHOWN {
        out.push(format!("... {} more", all - SHOWN));
    }
    format!("{{{}}}", out.join(", "))
}

pub fn names(map: &Map) -> String {
    let first: Vec<Value> = map.keys().take(SHOWN).map(|k| k.0.clone()).collect();
    names_of(&first, map.len())
}

/// `a..b` is not inside of `what`, a value with this length.
#[cold]
pub fn outside(a: i64, b: i64, what: &str, len: usize) -> Fault {
    let hint = match () {
        _ if a < 0 => format!(": begin it at x.len() - {}", a.unsigned_abs()),
        _ if b < 0 => format!(": end it at x.len() - {}", b.unsigned_abs()),
        _ => String::new(),
    };
    error("R002", format!("{a}..{b} is outside of {what} of {len}{hint}"))
}

/// Looks for data nested too deeply along one way down. Data grows deep one level at a time, so it is noticed long before it matters,
/// and the cost does not depend on its size.
pub fn nested(value: &Value) -> Result<(), Fault> {
    let inside = |v: &&Value| matches!(v, Value::List(_) | Value::Map(_));
    let mut at = value;
    for _ in 0..MAX_NESTED {
        let next = match at {
            Value::List(items) => items.iter().take(4).chain(items.last()).find(inside),
            Value::Map(map) => map.values().take(4).chain(map.last().map(|(_, v)| v)).find(inside),
            _ => None,
        };
        match next {
            Some(next) => at = next,
            None => return Ok(()),
        }
    }
    Err(error("R009", format!("data nested more than {MAX_NESTED} levels")))
}
