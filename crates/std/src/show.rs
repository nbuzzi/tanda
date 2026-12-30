//! Values as text and as JSON.
//!
//! A Float is the shortest text that reads back as the same number, and always looks like one: `1.0`, `1e+16`. It is the same in `text`, in
//! JSON and in CSV. An enum is its name, or `{"Name": value}` when it carries values, with a list for more than one. A Result is
//! `{"Ok": value}` or `{"Err": value}`. None and () are null, so None inside of Some reads back as None. Keys that are not text are
//! written as text, tuples among them as compact JSON. Bytes, functions, NaN and infinity cannot be JSON.
use crate::{arg, bad, count, kind, room, Lib, Table, MAX_BYTES, MAX_ITEMS};
use serde_json::Value as Json;
use std::fmt::Write;
use std::sync::Arc;
use tanda_core::value::{too_deep, Key, Map, Seen, MAX_LEVELS};
use tanda_core::{clock, Error, Value};

pub const TABLE: Table = &[
    (
        "str",
        Lib::Pure(|a, _| match arg(a, 0)? {
            Value::Str(s) => Ok(Value::Str(s.clone())),
            other => shown(other).map(Value::str),
        }),
    ),
    ("to_json", Lib::Pure(|a, _| written(arg(a, 0)?, false).map(Value::str))),
    ("to_json_pretty", Lib::Pure(|a, _| written(arg(a, 0)?, true).map(Value::str))),
    ("to_yaml", Lib::Pure(|a, _| crate::yaml::write(&to_data(arg(a, 0)?.clone())?).map(Value::str))),
];

/// How `str()` and f-strings show a value: Str as it is, Some(x) as x, None as `None`, a Float so that it can be told from an Int, an enum
/// without values as its name, and what has parts as compact JSON. What JSON cannot hold is shown as well: `NaN`, `<12 bytes>`, `<fn>`.
/// A text larger than 256 MB or data nested deeper than 256 levels is cut and ends in `...`; the builtin `str` refuses it.
pub fn text(value: &Value) -> String {
    match value {
        Value::Str(s) => s.to_string(),
        Value::Some(v) => text(v),
        _ => {
            let mut writer = Writer { out: String::new(), pretty: false, strict: false };
            if writer.top(value).is_err() {
                writer.out.push_str("...");
            }
            writer.out
        }
    }
}

fn shown(value: &Value) -> Result<String, Error> {
    let mut writer = Writer { out: String::new(), pretty: false, strict: false };
    writer.top(value)?;
    Ok(writer.out)
}

pub(crate) fn written(value: &Value, pretty: bool) -> Result<String, Error> {
    let cap = match value {
        Value::List(items) | Value::Tuple(items) => items.len().saturating_mul(64).min(16 << 20),
        Value::Map(map) => map.len().saturating_mul(64).min(16 << 20),
        _ => 0,
    };
    let mut writer = Writer { out: String::with_capacity(cap), pretty, strict: true };
    writer.value(value, 0)?;
    room(writer.out.len())?;
    Ok(writer.out)
}

/// Text in double quotes, as JSON writes it.
pub fn quoted(out: &mut String, text: &str) {
    out.push('"');
    let mut rest = text;
    loop {
        let at = plain(rest.as_bytes(), |b| (b < 0x20) | (b == b'"') | (b == b'\\'));
        out.push_str(&rest[..at]);
        let Some(&b) = rest.as_bytes().get(at) else { break };
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            _ => out.push_str(&format!("\\u{b:04x}")),
        }
        // What was special is one byte of ASCII, so a letter begins after it.
        rest = &rest[at + 1..];
    }
    out.push('"');
}

/// How many bytes from the start are not special. Sixteen are looked at together, which the compiler does with few instructions of the
/// processor: most of a text has nothing that has to change.
pub(crate) fn plain(bytes: &[u8], special: impl Fn(u8) -> bool) -> usize {
    let mut at = 0;
    while let Some(chunk) = bytes[at..].first_chunk::<16>() {
        if chunk.iter().fold(false, |any, &b| any | special(b)) {
            break;
        }
        at += 16;
    }
    bytes[at..].iter().position(|&b| special(b)).map_or(bytes.len(), |more| at + more)
}

/// NaN and infinity in the way that `str.float` reads them.
pub fn float(out: &mut String, x: f64) {
    // Writing to a String cannot fail.
    let _ = match serde_json::Number::from_f64(x) {
        Some(n) => write!(out, "{n}"),
        None => write!(out, "{x}"),
    };
}

pub(crate) fn int(out: &mut String, x: i64) {
    let mut digits = [0u8; 20];
    let (mut at, mut rest) = (20, x.unsigned_abs());
    loop {
        at -= 1;
        digits[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if x < 0 {
        at -= 1;
        digits[at] = b'-';
    }
    out.push_str(std::str::from_utf8(&digits[at..]).unwrap());
}

struct Writer {
    out: String,
    pretty: bool,
    /// Refuses what JSON cannot hold. Without it, that is shown as text.
    strict: bool,
}

impl Writer {
    /// A whole value of `text`: names and the like without quotes.
    fn top(&mut self, value: &Value) -> Result<(), Error> {
        match value {
            Value::Str(s) => self.out.push_str(s),
            Value::Some(v) => return self.top(v),
            Value::Unit => self.out.push_str("()"),
            Value::None => self.out.push_str("None"),
            Value::Enum(e) if e.of.interface => return self.top(&e.args[0]),
            Value::Enum(e) if e.args.is_empty() => self.out.push_str(&e.of.variants[e.variant as usize].0),
            Value::Range(..) | Value::Float(_) | Value::Bytes(_) | Value::Ptr(_) | Value::Open(..) | Value::Data(..) | Value::Func(_) => {
                self.special(value)
            }
            other => self.value(other, 0)?,
        }
        room(self.out.len())
    }

    /// Kinds that JSON does not have, as `text` shows them.
    fn special(&mut self, value: &Value) {
        match value {
            Value::Float(x) => float(&mut self.out, *x),
            Value::Range(a, b) => self.out.push_str(&format!("{a}..{b}")),
            Value::Bytes(b) => self.out.push_str(&format!("<{} bytes>", b.len())),
            Value::Ptr(0) => self.out.push_str("<null ptr>"),
            Value::Ptr(_) => self.out.push_str("<ptr>"),
            Value::Open(kind, _) | Value::Data(kind, _) => self.out.push_str(&format!("<{}>", kind.name())),
            _ => self.out.push_str("<fn>"),
        }
    }

    /// `depth` is how many lists and maps are around it.
    fn value(&mut self, value: &Value, depth: usize) -> Result<(), Error> {
        if self.out.len() > MAX_BYTES {
            return room(self.out.len());
        }
        match value {
            Value::Unit | Value::None | Value::Null => self.out.push_str("null"),
            Value::Bool(x) => self.out.push_str(if *x { "true" } else { "false" }),
            Value::Int(x) => int(&mut self.out, *x),
            Value::Str(s) => quoted(&mut self.out, s),
            Value::Float(x) if x.is_finite() => float(&mut self.out, *x),
            Value::Range(a, b) if self.strict => {
                let items = range(*a, *b)?;
                self.items('[', items.iter(), ']', depth, |w, v| w.value(v, depth + 1))?;
            }
            Value::Float(_) | Value::Bytes(_) | Value::Ptr(_) | Value::Open(..) | Value::Data(..) | Value::Func(_) | Value::Range(..) => {
                if self.strict {
                    return Err(not_json(value));
                }
                self.out.push('"');
                self.special(value);
                self.out.push('"');
            }
            Value::List(items) | Value::Tuple(items) => self.items('[', items.iter(), ']', depth, |w, v| w.value(v, depth + 1))?,
            Value::Map(map) => self.items('{', map.iter(), '}', depth, |w, (k, v)| {
                match &k.0 {
                    Value::Str(s) => quoted(&mut w.out, s),
                    other => {
                        let name = key_text(other)?;
                        quoted(&mut w.out, &name)
                    }
                }
                w.colon();
                w.value(v, depth + 1)
            })?,
            Value::Record(r) => self.items('{', r.names.iter().zip(&r.fields), '}', depth, |w, (name, v)| {
                quoted(&mut w.out, name);
                w.colon();
                w.value(v, depth + 1)
            })?,
            Value::Some(v) => self.value(v, depth)?,
            Value::Ok(v) => self.tagged("Ok", v, depth)?,
            Value::Err(v) => self.tagged("Err", v, depth)?,
            Value::Enum(e) if e.of.interface => self.value(&e.args[0], depth)?,
            Value::Enum(e) => {
                let name = &e.of.variants[e.variant as usize].0;
                match e.args.as_slice() {
                    [] => quoted(&mut self.out, name),
                    [one] => self.tagged(name, one, depth)?,
                    many => self.items('{', [()].into_iter(), '}', depth, |w, ()| {
                        quoted(&mut w.out, name);
                        w.colon();
                        w.items('[', many.iter(), ']', depth + 1, |w, v| w.value(v, depth + 2))
                    })?,
                }
            }
        }
        Ok(())
    }

    fn tagged(&mut self, name: &str, value: &Value, depth: usize) -> Result<(), Error> {
        self.items('{', [value].into_iter(), '}', depth, |w, v| {
            quoted(&mut w.out, name);
            w.colon();
            w.value(v, depth + 1)
        })
    }

    fn colon(&mut self) {
        self.out.push_str(if self.pretty { ": " } else { ":" });
    }

    fn items<T>(
        &mut self,
        open: char,
        items: impl ExactSizeIterator<Item = T>,
        close: char,
        depth: usize,
        mut each: impl FnMut(&mut Self, T) -> Result<(), Error>,
    ) -> Result<(), Error> {
        deep(depth + 1)?;
        clock::values(items.len());
        let empty = items.len() == 0;
        self.out.push(open);
        for (i, item) in items.enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            self.line(depth + 1);
            each(self, item)?;
        }
        if !empty {
            self.line(depth);
        }
        self.out.push(close);
        Ok(())
    }

    fn line(&mut self, depth: usize) {
        if self.pretty {
            self.out.push('\n');
            (0..depth).for_each(|_| self.out.push_str("  "));
        }
    }
}

/// Refuses this many lists and maps inside of each other.
fn deep(levels: usize) -> Result<(), Error> {
    if levels > MAX_LEVELS {
        return Err(bad(too_deep()));
    }
    Ok(())
}

fn not_json(value: &Value) -> Error {
    bad(match value {
        Value::Bytes(_) => "Bytes cannot be JSON; base64() and text() give text".to_string(),
        Value::Float(x) => format!("{x} cannot be JSON"),
        other => format!("{} cannot be JSON", kind(other)),
    })
}

fn range(from: i64, to: i64) -> Result<Vec<Value>, Error> {
    count(usize::try_from(to.saturating_sub(from).max(0)).unwrap_or(usize::MAX))?;
    Ok((from..to).map(Value::Int).collect())
}

/// A key of a map as JSON has it.
fn key_text(key: &Value) -> Result<String, Error> {
    match key {
        Value::Str(s) => Ok(s.to_string()),
        Value::Bool(_) | Value::Int(_) | Value::Tuple(_) => written(key, false),
        other => Err(bad(format!("{} cannot be a key", kind(other)))),
    }
}

/// The most values in one piece of data. Parts that are shared are small in memory and can still be endless as data.
const MAX_NODES: usize = if cfg!(test) { MAX_ITEMS } else { 5 * MAX_ITEMS };

/// Into the form of Json: only Null, Bool, Int, Float, Str, List, and Map with Str keys. What already has it is not copied, and a part that
/// is there several times is looked at once and stays one part.
pub fn to_data(value: Value) -> Result<Value, Error> {
    let new = Converter::default().data(&value, 0)?;
    Ok(new.unwrap_or(value))
}

#[derive(Default)]
struct Converter {
    values: usize,
    /// The deepest level so far of the part that is being made
    deepest: usize,
    known: Seen<Known>,
}

/// A shared part: what became of it, the values in it, and its levels
#[derive(Clone)]
struct Known {
    new: Option<Value>,
    values: usize,
    levels: usize,
}

impl Converter {
    fn count(&mut self, values: usize) -> Result<(), Error> {
        self.values = self.values.saturating_add(values);
        if self.values > MAX_NODES {
            return Err(Error::new("R009", format!("data of more than {MAX_NODES} values")));
        }
        Ok(())
    }

    /// A list or a map with this many of them around it, or something that becomes one
    fn enter(&mut self, around: usize) -> Result<(), Error> {
        self.deepest = self.deepest.max(around + 1);
        deep(around + 1)
    }

    /// None when the value is data already. `around` is how many lists and maps it is in.
    fn data(&mut self, value: &Value, around: usize) -> Result<Option<Value>, Error> {
        let shared = value.shared();
        if let Some(Known { new, values, levels }) = shared.and_then(|at| self.known.get(&at)).cloned() {
            self.count(values)?;
            deep(around + levels)?;
            self.deepest = self.deepest.max(around + levels);
            return Ok(new);
        }
        let (before, outer) = (self.values, std::mem::replace(&mut self.deepest, around));
        self.count(1)?;
        let new = self.convert(value, around)?;
        if let Some(at) = shared {
            self.known.insert(at, Known { new: new.clone(), values: self.values - before, levels: self.deepest - around });
        }
        self.deepest = self.deepest.max(outer);
        Ok(new)
    }

    /// The value as data, a new one or not
    fn whole(&mut self, value: &Value, around: usize) -> Result<Value, Error> {
        Ok(self.data(value, around)?.unwrap_or_else(|| value.clone()))
    }

    fn list(&mut self, items: &[Value], around: usize) -> Result<Option<Value>, Error> {
        self.enter(around)?;
        clock::values(items.len());
        for (i, item) in items.iter().enumerate() {
            let Some(new) = self.data(item, around + 1)? else { continue };
            // Everything before it was data already.
            let mut all = Vec::with_capacity(items.len());
            all.extend_from_slice(&items[..i]);
            all.push(new);
            for item in &items[i + 1..] {
                all.push(self.whole(item, around + 1)?);
            }
            return Ok(Some(Value::list(all)));
        }
        Ok(None)
    }

    fn map(&mut self, map: &Map, around: usize) -> Result<Option<Value>, Error> {
        self.enter(around)?;
        clock::values(map.len());
        for (i, (key, item)) in map.iter().enumerate() {
            let new = self.data(item, around + 1)?;
            if new.is_none() && matches!(key.0, Value::Str(_)) {
                continue;
            }
            let mut all = Map::with_capacity_and_hasher(map.len(), Default::default());
            all.extend(map.iter().take(i).map(|(k, v)| (k.clone(), v.clone())));
            all.insert(name(key)?, new.unwrap_or_else(|| item.clone()));
            for (key, item) in map.iter().skip(i + 1) {
                all.insert(name(key)?, self.whole(item, around + 1)?);
            }
            return Ok(Some(Value::Map(Arc::new(all))));
        }
        Ok(None)
    }

    fn convert(&mut self, value: &Value, around: usize) -> Result<Option<Value>, Error> {
        Ok(Some(match value {
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_) => return Ok(None),
            Value::Float(x) if x.is_finite() => return Ok(None),
            Value::Unit | Value::None => Value::Null,
            Value::Float(_) | Value::Bytes(_) | Value::Ptr(_) | Value::Open(..) | Value::Data(..) | Value::Func(_) => {
                return Err(not_json(value))
            }
            Value::Range(a, b) => {
                self.enter(around)?;
                Value::list(range(*a, *b)?)
            }
            Value::List(items) => return self.list(items, around),
            Value::Map(map) => return self.map(map, around),
            Value::Tuple(items) => self.list(items, around)?.unwrap_or_else(|| Value::List(items.clone())),
            Value::Record(r) => {
                self.enter(around)?;
                let mut all = Map::with_capacity_and_hasher(r.fields.len(), Default::default());
                for (name, field) in r.names.iter().zip(&r.fields) {
                    all.insert(Key(Value::Str(name.clone())), self.whole(field, around + 1)?);
                }
                Value::Map(Arc::new(all))
            }
            Value::Some(v) => self.whole(v, around)?,
            Value::Ok(v) => self.tagged("Ok", v, around)?,
            Value::Err(v) => self.tagged("Err", v, around)?,
            Value::Enum(e) if e.of.interface => self.whole(&e.args[0], around)?,
            Value::Enum(e) => {
                let name = &e.of.variants[e.variant as usize].0;
                match e.args.as_slice() {
                    [] => Value::Str(name.clone()),
                    [one] => self.tagged(name, one, around)?,
                    many => {
                        self.enter(around)?;
                        let list = self.list(many, around + 1)?.unwrap_or_else(|| Value::list(many.to_vec()));
                        tagged(name, list)
                    }
                }
            }
        }))
    }

    fn tagged(&mut self, name: &str, value: &Value, around: usize) -> Result<Value, Error> {
        self.enter(around)?;
        Ok(tagged(name, self.whole(value, around + 1)?))
    }
}

fn tagged(name: &str, value: Value) -> Value {
    Value::Map(Arc::new(Map::from_iter([(Key(Value::str(name)), value)])))
}

/// A key of a map as text
fn name(key: &Key) -> Result<Key, Error> {
    if let Value::Str(_) = key.0 {
        return Ok(key.clone());
    }
    key_text(&key.0).map(|text| Key(Value::str(text)))
}

/// The same data as the builtin `to_json` writes.
pub fn to_json(value: &Value) -> Result<Json, Error> {
    fn json(value: &Value) -> Json {
        match value {
            Value::Bool(x) => Json::Bool(*x),
            Value::Int(x) => Json::from(*x),
            Value::Float(x) => Json::from(*x),
            Value::Str(s) => Json::from(&**s),
            Value::List(items) => Json::Array(items.iter().map(json).collect()),
            Value::Map(map) => Json::Object(map.iter().map(|(k, v)| (text(&k.0), json(v))).collect()),
            _ => Json::Null,
        }
    }
    to_data(value.clone()).map(|v| json(&v))
}

#[cfg(test)]
mod tests {
    use super::quoted;

    /// Text is looked at sixteen bytes at a time, so what has to change stands at every place of such a piece.
    #[test]
    fn what_has_to_change_is_found_at_every_place() {
        for before in 0..40 {
            let specials =
                [("\"", "\\\""), ("\\", "\\\\"), ("\n", "\\n"), ("\r", "\\r"), ("\t", "\\t"), ("\u{1}", "\\u0001"), ("\u{1f}", "\\u001f")];
            for (special, written) in specials {
                let (a, b) = ("x".repeat(before), "é ~\u{7f}".repeat(8));
                let mut out = String::new();
                quoted(&mut out, &[&a, special, &b, special].concat());
                assert_eq!(out, ["\"", &a, written, &b, written, "\""].concat(), "{before} {special:?}");
            }
        }
    }
}
