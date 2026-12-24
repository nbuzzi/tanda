//! Values as text and as JSON.
//!
//! A Float is the shortest text that reads back as the same number, and always looks like one: `1.0`, `1e+16`. It is the same in `text`, in
//! JSON and in CSV. An enum is its name, or `{"Name": value}` when it carries values, with a list for more than one. A Result is
//! `{"Ok": value}` or `{"Err": value}`. None and () are null, so None inside of Some reads back as None. Keys that are not text are
//! written as text, tuples among them as compact JSON. Bytes, functions, NaN and infinity cannot be JSON.
use crate::{arg, bad, count, kind, room, Lib, Table, MAX_BYTES, MAX_DEPTH, MAX_ITEMS};
use serde_json::Value as Json;
use std::fmt::Write;
use std::sync::Arc;
use tanda_core::value::{Key, Map};
use tanda_core::work::went;
use tanda_core::{Error, Value};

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
    match inside(value) {
        Value::Str(s) => s.to_string(),
        _ => {
            let mut writer = Writer { out: String::new(), pretty: false, strict: false };
            if writer.top(value).is_err() {
                writer.out.push_str("...");
            }
            writer.out
        }
    }
}

/// Without the Somes around it. They are no level of the data, so nothing else limits them.
fn inside(mut value: &Value) -> &Value {
    while let Value::Some(v) = value {
        value = v;
    }
    value
}

fn shown(value: &Value) -> Result<String, Error> {
    let mut writer = Writer { out: String::new(), pretty: false, strict: false };
    writer.top(value)?;
    Ok(writer.out)
}

fn written(value: &Value, pretty: bool) -> Result<String, Error> {
    let mut writer = Writer { out: String::new(), pretty, strict: true };
    writer.value(value, 0)?;
    room(writer.out.len())?;
    Ok(writer.out)
}

/// Text in double quotes, as JSON writes it.
pub fn quoted(out: &mut String, text: &str) {
    out.push('"');
    let mut plain = 0;
    for (i, b) in text.bytes().enumerate() {
        if b >= 0x20 && b != b'"' && b != b'\\' {
            continue;
        }
        out.push_str(&text[plain..i]);
        plain = i + 1;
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
    }
    out.push_str(&text[plain..]);
    out.push('"');
}

/// NaN and infinity in the way that `str.float` reads them.
pub fn float(out: &mut String, x: f64) {
    // Writing to a String cannot fail.
    let _ = match serde_json::Number::from_f64(x) {
        Some(n) => write!(out, "{n}"),
        None => write!(out, "{x}"),
    };
}

fn int(out: &mut String, x: i64) {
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
        out.push('-');
    }
    out.extend(digits[at..].iter().map(|b| char::from(*b)));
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
        let value = inside(value);
        match value {
            Value::Str(s) => self.out.push_str(s),
            Value::Unit => self.out.push_str("()"),
            Value::None => self.out.push_str("None"),
            Value::Enum(e) if e.args.is_empty() => self.out.push_str(&e.of.variants[e.variant as usize].0),
            Value::Range(..) | Value::Float(_) | Value::Bytes(_) | Value::Ptr(_) | Value::Func(_) => self.special(value),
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
            _ => self.out.push_str("<fn>"),
        }
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<(), Error> {
        deep(depth)?;
        if self.out.len() > MAX_BYTES {
            return room(self.out.len());
        }
        let value = inside(value);
        match value {
            Value::Unit | Value::None | Value::Null | Value::Some(_) => self.out.push_str("null"),
            Value::Bool(x) => self.out.push_str(if *x { "true" } else { "false" }),
            Value::Int(x) => int(&mut self.out, *x),
            Value::Str(s) => quoted(&mut self.out, s),
            Value::Float(x) if x.is_finite() => float(&mut self.out, *x),
            Value::Range(a, b) if self.strict => {
                let items = range(*a, *b)?;
                self.items('[', items.iter(), ']', depth, |w, v| w.value(v, depth + 1))?;
            }
            Value::Float(_) | Value::Bytes(_) | Value::Ptr(_) | Value::Func(_) | Value::Range(..) => {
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
            Value::Ok(v) => self.tagged("Ok", v, depth)?,
            Value::Err(v) => self.tagged("Err", v, depth)?,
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
        let empty = items.len() == 0;
        go_on(1 + items.len())?;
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

/// The machine says it in its own words.
pub fn go_on(values: usize) -> Result<(), Error> {
    if went(values) {
        return Ok(());
    }
    Err(Error::new("R009", "it took too long"))
}

fn deep(depth: usize) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(Error::new("R009", format!("data nested deeper than {MAX_DEPTH} levels")));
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
const MAX_NODES: usize = if cfg!(test) { 1_000_000 } else { 5 * MAX_ITEMS };

/// Into the form of Json: only Null, Bool, Int, Float, Str, List, and Map with Str keys. Data that already has it is not copied.
pub fn to_data(value: Value) -> Result<Value, Error> {
    if is_data(&value, 0, &mut 0)? {
        return Ok(value);
    }
    data(&value, 0, &mut 0)
}

fn visit(depth: usize, nodes: &mut usize) -> Result<(), Error> {
    *nodes += 1;
    if *nodes > MAX_NODES {
        return Err(Error::new("R009", format!("data of more than {MAX_NODES} values")));
    }
    deep(depth)
}

fn is_data(value: &Value, depth: usize, nodes: &mut usize) -> Result<bool, Error> {
    visit(depth, nodes)?;
    match value {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_) => Ok(true),
        Value::Float(x) => Ok(x.is_finite()),
        Value::List(items) => {
            go_on(1 + items.len())?;
            for v in items.iter() {
                if !is_data(v, depth + 1, nodes)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::Map(map) => {
            go_on(1 + map.len())?;
            for (k, v) in map.iter() {
                if !matches!(k.0, Value::Str(_)) || !is_data(v, depth + 1, nodes)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn data(value: &Value, depth: usize, nodes: &mut usize) -> Result<Value, Error> {
    visit(depth, nodes)?;
    let value = inside(value);
    let list = |items: &[Value], depth, nodes: &mut usize| {
        go_on(1 + items.len())?;
        Ok(Value::list(items.iter().map(|v| data(v, depth, nodes)).collect::<Result<_, Error>>()?))
    };
    let tagged = |name: &str, inner| Ok(Value::Map(Arc::new(Map::from_iter([(Key(Value::str(name)), inner)]))));
    match value {
        Value::Unit | Value::None | Value::Null | Value::Some(_) => Ok(Value::Null),
        Value::Bool(_) | Value::Int(_) | Value::Str(_) => Ok(value.clone()),
        Value::Float(x) if x.is_finite() => Ok(value.clone()),
        Value::Float(_) | Value::Bytes(_) | Value::Ptr(_) | Value::Func(_) => Err(not_json(value)),
        Value::Range(a, b) => range(*a, *b).map(Value::list),
        Value::List(items) | Value::Tuple(items) => list(items, depth + 1, nodes),
        Value::Map(map) => {
            go_on(1 + map.len())?;
            let entry = |(k, v): (&Key, &Value)| {
                let key = if let Value::Str(_) = k.0 { k.clone() } else { Key(Value::str(key_text(&k.0)?)) };
                Ok((key, data(v, depth + 1, nodes)?))
            };
            Ok(Value::Map(Arc::new(map.iter().map(entry).collect::<Result<_, Error>>()?)))
        }
        Value::Record(r) => {
            go_on(1 + r.fields.len())?;
            let entry = |(k, v): (&Arc<str>, &Value)| Ok((Key(Value::Str(k.clone())), data(v, depth + 1, nodes)?));
            Ok(Value::Map(Arc::new(r.names.iter().zip(&r.fields).map(entry).collect::<Result<_, Error>>()?)))
        }
        Value::Ok(v) => tagged("Ok", data(v, depth + 1, nodes)?),
        Value::Err(v) => tagged("Err", data(v, depth + 1, nodes)?),
        Value::Enum(e) => {
            let name = &e.of.variants[e.variant as usize].0;
            match e.args.as_slice() {
                [] => Ok(Value::Str(name.clone())),
                [one] => tagged(name, data(one, depth + 1, nodes)?),
                many => tagged(name, list(many, depth + 2, nodes)?),
            }
        }
    }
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
