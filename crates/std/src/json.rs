//! Reads JSON straight into the type that was asked for, without data in between.
//!
//! Strict: no comments, no trailing commas, no text after the value, no key twice in one object. A whole number that does not fit in 64
//! bits is an error and never becomes a Float, unless Float was asked for.
use crate::read::{self, expected, key, names, too_many, twice, At, Bad, Fields, Kind, Plan, Reading, Step};
use crate::share::{self, Names, Pool};
use crate::{bad, count, quote, scan, MAX_DEPTH, MAX_ITEMS};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use tanda_core::value::Map;
use tanda_core::{Error, Type, Value};

pub fn read(text: &str, plan: &Plan) -> Result<Value, Error> {
    let mut parser = Parser::new(text);
    parser.whole(plan).map_err(|e| e.error())
}

/// JSON inside of a text, which is how a tuple is a key.
pub fn read_inner(text: &str, plan: &Plan) -> Reading<Value> {
    Parser::new(text).whole(plan)
}

/// One value per line. Empty lines are skipped.
pub fn read_lines(text: &str, plan: &Plan) -> Result<Value, Error> {
    let mut parser = Parser::new(text);
    let mut out = vec![];
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        count(out.len() + 1)?;
        (parser.text, parser.pos, parser.first_line) = (line, 0, i + 1);
        let value = parser.whole(plan).at(|| Step::Index(out.len()));
        out.push(value.map_err(|e| {
            let syntax = e.syntax;
            let error = e.error();
            // An error of the syntax has its line already.
            if syntax {
                error
            } else {
                Error { msg: format!("{} (line {})", error.msg, i + 1), ..error }
            }
        })?);
    }
    Ok(Value::list(out))
}

const JSON: &Plan = &Plan { ty: &Type::Json, kind: Kind::Json };
/// Texts that are kept for one field, to share them
const TEXTS: usize = 64;
/// Room for more fields than this is not made before they are there: a large object says nothing about the next one.
const MOST_ROOM: usize = 56;

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    first_line: usize,
    depth: usize,
    /// Names of fields that were read, so that the objects of a list share them
    names: Names,
    /// The number of the field that is being read, and the texts that fields had
    field: usize,
    texts: Vec<Option<Box<Pool>>>,
    /// How many bytes all of the data has, which says how much is worth keeping
    size: usize,
    /// The last object at each depth: the next one is most likely like it.
    last: Vec<Last>,
}

/// What is kept of the last object at some depth
#[derive(Default)]
struct Last {
    fields: usize,
    shape: Option<Box<Shape>>,
    /// Up with each new shape and down with each object that has it: no more are made when it gets too high, as in data without order.
    price: usize,
}

/// The names of an object, with the number of each, and a map that has them already
struct Shape {
    names: Vec<(Arc<str>, usize)>,
    map: Map,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Parser {
            text: text.strip_prefix('\u{feff}').unwrap_or(text),
            pos: 0,
            first_line: 1,
            depth: 0,
            names: Names::new(text.len()),
            field: 0,
            texts: vec![],
            size: text.len(),
            last: vec![],
        }
    }

    fn whole(&mut self, plan: &Plan) -> Reading<Value> {
        let value = self.value(plan)?;
        if self.peek().is_some() {
            return Err(self.syntax("text after the end of the value"));
        }
        Ok(value)
    }

    /// The next byte that is not a space
    fn peek(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = bytes.get(self.pos) {
            self.pos += 1;
        }
        bytes.get(self.pos).copied()
    }

    /// Takes this byte when it is the next one.
    fn take(&mut self, byte: u8) -> bool {
        let there = self.peek() == Some(byte);
        self.pos += usize::from(there);
        there
    }

    fn syntax(&self, msg: &str) -> Box<Bad> {
        let before = &self.text[..self.text.floor_char_boundary(self.pos)];
        let line = before.matches('\n').count() + self.first_line;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        Bad::syntax(bad(format!("JSON {line}:{column}: {msg}")))
    }

    fn instead(&self, wanted: &str) -> Box<Bad> {
        let rest = &self.text[self.text.floor_char_boundary(self.pos)..];
        match rest.chars().next() {
            None => self.syntax(&format!("expected {wanted}, found the end")),
            Some('\'') => self.syntax(&format!("expected {wanted}, found '; text stands in double quotes")),
            Some(c) => self.syntax(&format!("expected {wanted}, found {}", quote(&c.to_string()))),
        }
    }

    fn value(&mut self, plan: &Plan) -> Reading<Value> {
        let Some(first) = self.peek() else { return Err(self.instead("a value")) };
        if let Kind::Option(inner) = &plan.kind {
            return if first == b'n' { self.word("null", Value::None) } else { self.value(inner).map(Value::some) };
        }
        match first {
            b'"' => match &plan.kind {
                Kind::Str | Kind::Json => self.string().map(|text| self.shared(&text)),
                Kind::Enum(of, _) => {
                    let name = self.string()?;
                    read::enum_value(of, read::variant(of, &name)?, vec![])
                }
                _ => {
                    let found = self.string()?;
                    Err(expected(plan.ty, &quote(&found)))
                }
            },
            b'{' => self.object(plan),
            b'[' => self.array(plan),
            b'-' | b'0'..=b'9' => self.number(plan),
            b't' => self.word("true", Value::Bool(true)).and_then(|v| self.simple(plan, v)),
            b'f' => self.word("false", Value::Bool(false)).and_then(|v| self.simple(plan, v)),
            b'n' => self.word("null", Value::Null).and_then(|v| self.simple(plan, v)),
            _ => Err(self.instead("a value")),
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Reading<Value> {
        if !self.text.as_bytes()[self.pos..].starts_with(word.as_bytes()) {
            return Err(self.instead("a value"));
        }
        self.pos += word.len();
        Ok(value)
    }

    fn simple(&self, plan: &Plan, value: Value) -> Reading<Value> {
        match (&plan.kind, &value) {
            (Kind::Json, _) | (Kind::Bool, Value::Bool(_)) => Ok(value),
            (Kind::Unit, Value::Null) => Ok(Value::Unit),
            _ => Err(expected(plan.ty, &crate::text(&value))),
        }
    }

    /// Goes past a number, and says if it is a whole one.
    fn digits(&mut self) -> Reading<(&'a str, bool)> {
        let bytes = self.text.as_bytes();
        let start = self.pos;
        let digits = |at: &mut usize| {
            let from = *at;
            while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
            *at - from
        };
        let mut at = start + usize::from(bytes[start] == b'-');
        let zero = bytes.get(at) == Some(&b'0');
        let count = digits(&mut at);
        let (mut good, mut whole) = (count == 1 || (count > 1 && !zero), true);
        if good && bytes.get(at) == Some(&b'.') {
            (whole, at) = (false, at + 1);
            good = digits(&mut at) > 0;
        }
        if good && matches!(bytes.get(at), Some(b'e' | b'E')) {
            (whole, at) = (false, at + 1);
            at += usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));
            good = digits(&mut at) > 0;
        }
        if !good {
            return Err(self.syntax("this is not a number of JSON"));
        }
        self.pos = at;
        Ok((&self.text[start..at], whole))
    }

    fn number(&mut self, plan: &Plan) -> Reading<Value> {
        let (text, whole) = self.digits()?;
        let shown = if text.len() > 40 { "a long number" } else { text };
        match &plan.kind {
            Kind::Int | Kind::Json if whole => match scan::whole(text).or_else(|| text.parse().ok()) {
                Some(x) => Ok(Value::Int(x)),
                None => Err(Bad::new(format!("{shown} does not fit in Int; only Float can hold it, with fewer digits"))),
            },
            Kind::Float | Kind::Json => match scan::decimal(text).or_else(|| text.parse::<f64>().ok()) {
                Some(x) if x.is_finite() => Ok(Value::Float(x)),
                _ => Err(Bad::new(format!("{shown} does not fit in Float"))),
            },
            _ => Err(expected(plan.ty, shown)),
        }
    }

    /// Goes past a value that nobody asked for. It has to be JSON, but its numbers may have any size.
    fn skip(&mut self) -> Reading<()> {
        match self.peek() {
            Some(b'"') => self.string().map(drop),
            Some(b'-' | b'0'..=b'9') => self.digits().map(drop),
            Some(open @ (b'[' | b'{')) => {
                let close = open + 2;
                self.enter()?;
                if self.peek() == Some(close) {
                    return self.leave(close);
                }
                loop {
                    if open == b'{' {
                        self.name()?;
                    }
                    self.skip()?;
                    if !self.more(close)? {
                        return Ok(());
                    }
                }
            }
            _ => self.value(JSON).map(drop),
        }
    }

    fn string(&mut self) -> Reading<Cow<'a, str>> {
        let text = self.text;
        let bytes = text.as_bytes();
        let start = self.pos;
        let mut out = String::new();
        let mut plain = start + 1;
        let mut at = plain;
        loop {
            at = scan::special(bytes, at);
            match bytes.get(at) {
                Some(b'"') => {
                    self.pos = at + 1;
                    let rest = &text[plain..at];
                    return Ok(if out.is_empty() { Cow::Borrowed(rest) } else { Cow::Owned(out + rest) });
                }
                Some(b'\\') => {
                    out.push_str(&text[plain..at]);
                    self.pos = at;
                    let c = match bytes.get(at + 1) {
                        Some(b'n') => '\n',
                        Some(b't') => '\t',
                        Some(b'r') => '\r',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(c @ (b'"' | b'\\' | b'/')) => char::from(*c),
                        Some(b'u') => {
                            let (c, used) = self.unicode(at)?;
                            at += used - 2;
                            c
                        }
                        _ => return Err(self.syntax("unknown \\ in a text")),
                    };
                    out.push(c);
                    at += 2;
                    plain = at;
                }
                Some(_) => {
                    self.pos = at;
                    return Err(self.syntax("a line break or other control character inside a text has to be written with \\"));
                }
                None => {
                    self.pos = start;
                    return Err(self.syntax("this text has no end"));
                }
            }
        }
    }

    /// `\u00f1`, or two of them for one character, and how many bytes they are.
    fn unicode(&self, at: usize) -> Reading<(char, usize)> {
        let code = |at: usize| {
            let digits = self.text.as_bytes().get(at..at + 6)?.strip_prefix(b"\\u")?;
            digits.iter().try_fold(0u32, |n, b| Some(n * 16 + char::from(*b).to_digit(16)?))
        };
        let first = code(at).ok_or_else(|| self.syntax("\\u needs 4 hex digits"))?;
        if let Some(c) = char::from_u32(first) {
            return Ok((c, 6));
        }
        let second = code(at + 6).filter(|n| first < 0xdc00 && (0xdc00..0xe000).contains(n));
        let whole = second.and_then(|n| char::from_u32(0x10000 + ((first - 0xd800) << 10) + (n - 0xdc00)));
        whole.map(|c| (c, 12)).ok_or_else(|| self.syntax("\\u is half of a character"))
    }

    /// Enters a list or object.
    fn enter(&mut self) -> Reading<()> {
        self.pos += 1;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Bad::syntax(Error::new("R009", format!("JSON nested deeper than {MAX_DEPTH} levels"))));
        }
        Ok(())
    }

    /// After a value: true when another one follows.
    fn more(&mut self, close: u8) -> Reading<bool> {
        if self.take(b',') {
            if self.peek() == Some(close) {
                return Err(self.syntax("a comma before the end"));
            }
            return Ok(true);
        }
        self.leave(close)?;
        Ok(false)
    }

    fn leave(&mut self, close: u8) -> Reading<()> {
        if !self.take(close) {
            return Err(self.instead(if close == b']' { ", or ]" } else { ", or }" }));
        }
        self.depth -= 1;
        Ok(())
    }

    fn array(&mut self, plan: &Plan) -> Reading<Value> {
        let item = match &plan.kind {
            Kind::Json => JSON,
            Kind::List(item) => item,
            Kind::Tuple(plans) => {
                return self.tuple(plans, |n| expected(plan.ty, &format!("a list of {n}"))).map(|v| Value::Tuple(Arc::new(v)))
            }
            _ => return Err(expected(plan.ty, "a list")),
        };
        self.enter()?;
        let mut items = vec![];
        if self.peek() == Some(b']') {
            self.leave(b']')?;
            return Ok(Value::list(items));
        }
        loop {
            if items.len() == MAX_ITEMS {
                return Err(too_many());
            }
            items.push(self.value(item).at(|| Step::Index(items.len()))?);
            if !self.more(b']')? {
                return Ok(Value::list(items));
            }
        }
    }

    /// As many values as there are plans. `wrong` says what another number of them means.
    fn tuple(&mut self, plans: &[Plan], wrong: impl Fn(usize) -> Box<Bad>) -> Reading<Vec<Value>> {
        self.enter()?;
        let mut out = Vec::with_capacity(plans.len());
        let mut n = 0;
        if self.peek() == Some(b']') {
            self.leave(b']')?;
        } else {
            loop {
                match plans.get(n) {
                    Some(plan) => out.push(self.value(plan).at(|| Step::Index(n))?),
                    None => self.skip()?,
                }
                n += 1;
                if !self.more(b']')? {
                    break;
                }
            }
        }
        if n != plans.len() {
            Err(wrong(n))
        } else {
            Ok(out)
        }
    }

    /// The name of a field, and the colon after it
    fn name(&mut self) -> Reading<Cow<'a, str>> {
        if self.peek() != Some(b'"') {
            return Err(self.instead("a name in double quotes"));
        }
        let name = self.string()?;
        if !self.take(b':') {
            return Err(self.instead(":"));
        }
        Ok(name)
    }

    fn object(&mut self, plan: &Plan) -> Reading<Value> {
        match &plan.kind {
            Kind::Json => self.map(None, JSON),
            Kind::Map(k, v) => self.map(Some(k), v),
            Kind::Record(fields) => self.record(fields),
            Kind::Enum(..) | Kind::Result(..) => self.tagged(plan),
            _ => Err(expected(plan.ty, "a map")),
        }
    }

    fn map(&mut self, keys: Option<&Plan>, values: &Plan) -> Reading<Value> {
        let keys = keys.filter(|k| !matches!(k.kind, Kind::Str));
        self.enter()?;
        if self.peek() == Some(b'}') {
            self.leave(b'}')?;
            return Ok(Value::Map(Arc::default()));
        }
        let depth = self.depth;
        if self.last.len() <= depth {
            self.last.resize_with(depth + 1, Last::default);
        }
        let shape = if keys.is_none() { self.last[depth].shape.take() } else { None };
        let mut map = Map::default();
        if let Some(shape) = shape {
            let end = self.same_fields(&shape, values, &mut map)?;
            let last = &mut self.last[depth];
            if map.is_empty() || map.len() * 2 >= shape.names.len() {
                last.shape = Some(shape);
            } else {
                // Small objects must not keep the room of a large one.
                map.shrink_to_fit();
            }
            if end {
                last.price = last.price.saturating_sub(1);
                return Ok(Value::Map(Arc::new(map)));
            }
        }
        if keys.is_none() && map.is_empty() {
            map = self.names.map(self.last[depth].fields);
        }
        loop {
            let name = self.name()?;
            let new = match keys {
                Some(plan) => {
                    let key = key(&name, plan)?;
                    self.room(&map)?;
                    let value = self.value(values).at(|| Step::Name(name.to_string()))?;
                    map.insert(key, value).is_none()
                }
                None => {
                    self.room(&map)?;
                    let (field, number) = self.names.find(&name);
                    self.field = number;
                    let value = self.value(values).at(|| Step::Name(name.to_string()))?;
                    Names::put(&mut map, field, value)
                }
            };
            if !new {
                return Err(twice(&name));
            }
            if !self.more(b'}')? {
                self.remember(depth, &map, keys.is_none());
                return Ok(Value::Map(Arc::new(map)));
            }
        }
    }

    /// Reads fields as long as they have the names of the shape, in its order. True when the object ended there.
    fn same_fields(&mut self, shape: &Shape, values: &Plan, map: &mut Map) -> Reading<bool> {
        for (i, (name, number)) in shape.names.iter().enumerate() {
            if !self.known(name)? {
                map.truncate(i);
                return Ok(false);
            }
            if i == 0 {
                *map = shape.map.clone();
            }
            self.field = *number;
            let value = self.value(values).at(|| Step::Name(name.to_string()))?;
            if let Some((_, place)) = map.get_index_mut(i) {
                *place = value;
            }
            if !self.more(b'}')? {
                map.truncate(i + 1);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Goes past this name and the colon after it when they come next. It must be one that JSON writes as it is.
    fn known(&mut self, name: &str) -> Reading<bool> {
        if self.peek() != Some(b'"') {
            return Ok(false);
        }
        let end = self.pos + 1 + name.len();
        let bytes = self.text.as_bytes();
        if bytes.get(end) != Some(&b'"') || bytes[self.pos + 1..end] != *name.as_bytes() {
            return Ok(false);
        }
        self.pos = end + 1;
        if !self.take(b':') {
            return Err(self.instead(":"));
        }
        Ok(true)
    }

    /// Keeps the shape of an object when the one before it had as many fields.
    fn remember(&mut self, depth: usize, map: &Map, text_keys: bool) {
        let last = &mut self.last[depth];
        let again = last.fields == map.len();
        last.fields = map.len().min(MOST_ROOM);
        if !again || !text_keys || last.price >= 8 || scan::simply() {
            return;
        }
        last.price += 4;
        let mut shape = Shape { names: vec![], map: self.names.map(map.len()) };
        for key in map.keys() {
            let Value::Str(name) = &key.0 else { return };
            if scan::special(name.as_bytes(), 0) != name.len() {
                return;
            }
            let (field, number) = self.names.find(name);
            shape.names.push((field.text.clone(), number));
            Names::put(&mut shape.map, field, Value::Null);
        }
        last.shape = Some(Box::new(shape));
    }

    fn room(&self, map: &Map) -> Reading<()> {
        if map.len() == MAX_ITEMS {
            return Err(too_many());
        }
        Ok(())
    }

    /// The value for a text, and the same one for the same text in the same field, when that happens often.
    fn shared(&mut self, text: &str) -> Value {
        if self.size < share::LITTLE {
            return Value::str(text);
        }
        let (field, size) = (self.field % share::SLOTS, self.size);
        if self.texts.len() <= field {
            self.texts.resize_with(field + 1, || None);
        }
        Value::Str(self.texts[field].get_or_insert_with(|| Box::new(Pool::new(TEXTS, size))).text(text))
    }

    fn record(&mut self, fields: &Fields) -> Reading<Value> {
        self.enter()?;
        let mut found: Vec<Option<Value>> = vec![None; fields.plans.len()];
        // Names that the type does not have, in order, and quick to look up when there are many
        let mut others: Vec<Cow<str>> = vec![];
        let mut seen: Option<HashSet<Cow<str>>> = None;
        let mut next = 0;
        if self.peek() == Some(b'}') {
            self.leave(b'}')?;
            return fields.build(found, &mut std::iter::empty());
        }
        loop {
            let (name, found_at) = match fields.names.get(next).filter(|_| fields.plain && !scan::simply()) {
                Some(name) if self.known(name)? => (Cow::Borrowed(&**name), Some(next)),
                _ => {
                    let name = self.name()?;
                    let i = fields.index(&name, next);
                    (name, i)
                }
            };
            if let Some(i) = found_at {
                next = i + 1;
                // The plan of a field has the same address each time.
                self.field = std::ptr::from_ref(&fields.plans[i]).addr() / size_of::<Plan>();
                let value = self.value(&fields.plans[i]).at(|| Step::Name(name.to_string()))?;
                if found[i].replace(value).is_some() {
                    return Err(twice(&name));
                }
            } else {
                self.skip()?;
                let known = if others.len() < 16 {
                    others.contains(&name)
                } else {
                    !seen.get_or_insert_with(|| others.iter().cloned().collect()).insert(name.clone())
                };
                if known {
                    return Err(twice(&name));
                }
                others.push(name);
            }
            if !self.more(b'}')? {
                return fields.build(found, &mut others.iter().map(|n| n.to_string()));
            }
        }
    }

    /// `{"Circle": 1.5}`, `{"Rect": [1.5, 2.0]}`, `{"Ok": 1}`
    fn tagged(&mut self, plan: &Plan) -> Reading<Value> {
        self.enter()?;
        if self.peek() == Some(b'}') {
            return Err(expected(plan.ty, "{}"));
        }
        let name = self.name()?;
        let step = || Step::Name(name.to_string());
        let value = match &plan.kind {
            Kind::Enum(of, plans) => {
                let i = read::variant(of, &name)?;
                let args = match plans[i].as_slice() {
                    [] => return Err(read::no_values(of, &name)),
                    [one] => vec![self.value(one).at(step)?],
                    many if self.peek() == Some(b'[') => {
                        self.tuple(many, |n| read::values(many.len(), &format!("a list of {n}"))).at(step)?
                    }
                    many => {
                        let found = self.value(JSON)?;
                        return Err(read::values(many.len(), &crate::maps::describe(&found))).at(step);
                    }
                };
                read::enum_value(of, i, args)?
            }
            Kind::Result(ok, _) if name == "Ok" => Value::Ok(Arc::new(self.value(ok).at(step)?)),
            Kind::Result(_, err) if name == "Err" => Value::Err(Arc::new(self.value(err).at(step)?)),
            _ => return Err(expected(plan.ty, &names(std::iter::once(name.to_string())))),
        };
        if self.take(b',') {
            return Err(expected(plan.ty, "a map with more than one name"));
        }
        self.leave(b'}')?;
        Ok(value)
    }
}
