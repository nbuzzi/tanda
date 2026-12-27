//! Reads JSON straight into the type that was asked for, without data in between.
//!
//! Strict: no comments, no trailing commas, no text after the value, no key twice in one object. A whole number that does not fit in 64
//! bits is an error and never becomes a Float, unless Float was asked for.
use crate::read::{self, expected, insert, key, names, twice, At, Bad, Fields, Kind, Plan, Reading, State, Step};
use crate::{bad, quote, scan, MAX_ITEMS};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use tanda_core::value::{too_deep, Map, MAX_LEVELS};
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
        (parser.text, parser.pos, parser.first_line) = (line, 0, i + 1);
        if out.len() == MAX_ITEMS {
            return Err(parser.too_many("list").error());
        }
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
const SLOTS: usize = 256;

/// A key of an object.
#[derive(Clone)]
struct Known {
    text: Arc<str>,
    /// Its hash in the maps of this parser
    hash: u64,
    /// It stands in JSON as it is, with nothing written with `\`.
    plain: bool,
    /// A plain and short key with its quotes and its colon, as the 16 bytes of JSON that begin with it, read as one number. Most keys
    /// of most data are found again by one comparison with it.
    quick: u128,
    /// The bytes among the 16 that count, which are none for a key that has no such form
    counted: u128,
    /// How many bytes that are
    len: u8,
}

/// The keys of the object that was read last at one depth. In most data the next object there has the same keys in the same order, and
/// then no key is read as text, hashed or looked up again.
#[derive(Default)]
struct Shape {
    keys: Vec<Known>,
    /// These are all the keys of one object, so no two of them are the same. While an object is read, some are still of the one before.
    whole: bool,
    /// A map with these keys and no values yet, after two objects in a row had them. The next one begins as a copy of it.
    like: Option<Map>,
    /// How many keys the object before had
    len: usize,
    /// The object before and the one before that had the same room. Objects that are read by themselves get this room ahead of their
    /// keys then. An object that leaves the keys of the one before gets room for the keys that it had in common, and grows as it
    /// always did: where sizes change, every map has the room that it would have grown to, and no more.
    steady: bool,
    /// How many objects had fewer than half of their keys where the object before had them, since one had all of them there
    apart: u8,
    /// This many of the next objects are read without a look at the one before, because the keys at this depth keep changing.
    alone: u16,
}

/// After this many objects that were not like the one before, the next `ALONE` objects are read by themselves.
const APART: u8 = 8;
const ALONE: u16 = 256;

/// The room that a map of this many keys has when it grew key by key. A map that gets it at once is the same map with less work. A map
/// of many keys is left to grow.
fn room(keys: usize) -> usize {
    [3, 7, 14, 28, 56].into_iter().find(|room| keys > 0 && keys <= *room).unwrap_or(0)
}

/// The same for a list of this many values.
fn ahead(values: usize) -> usize {
    match values {
        0 => 0,
        1..=64 => values.next_power_of_two().max(4),
        _ => 0,
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
    first_line: usize,
    depth: usize,
    /// Keys that were read, so that the objects of a list share them
    keys: Vec<Option<Known>>,
    /// At each depth, the object before
    shapes: Vec<Shape>,
    /// At each depth, how long the list before was
    lengths: Vec<usize>,
    /// All maps of one text hash in the same way, which is what lets a key keep its hash.
    state: State,
    /// The values of the objects that are open now, as long as their keys are those of the objects before them
    values: Vec<Value>,
    /// The names that the records which are open now have found and their types do not have
    others: Vec<Cow<'a, str>>,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Parser {
            text: text.strip_prefix('\u{feff}').unwrap_or(text),
            pos: 0,
            first_line: 1,
            depth: 0,
            keys: vec![],
            shapes: vec![],
            lengths: vec![],
            state: State::default(),
            values: vec![],
            others: vec![],
        }
    }

    fn whole(&mut self, plan: &Plan) -> Reading<Value> {
        self.values.clear();
        self.others.clear();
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

    fn too_many(&self, what: &str) -> Box<Bad> {
        self.syntax(&format!("a {what} of more than {MAX_ITEMS} values"))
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
                Kind::Str | Kind::Json => self.string().map(Value::str),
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
            let mut i = from;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            *at = i;
            i - from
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

    /// Goes past a whole number of up to 18 digits, which is most of them, and gives it. Any other number is left for `digits`.
    fn short(&mut self) -> Option<i64> {
        let bytes = self.text.as_bytes();
        let negative = bytes[self.pos] == b'-';
        let first = self.pos + usize::from(negative);
        let (mut at, mut n) = (first, 0i64);
        while let Some(digit) = bytes.get(at).map(|b| b.wrapping_sub(b'0')).filter(|digit| *digit <= 9) {
            if at - first == 18 {
                return None;
            }
            (at, n) = (at + 1, n * 10 + i64::from(digit));
        }
        let zeros = at - first > 1 && bytes[first] == b'0';
        if at == first || zeros || matches!(bytes.get(at), Some(b'.' | b'e' | b'E')) {
            return None;
        }
        self.pos = at;
        Some(if negative { -n } else { n })
    }

    fn number(&mut self, plan: &Plan) -> Reading<Value> {
        if matches!(plan.kind, Kind::Int | Kind::Json) {
            if let Some(x) = self.short() {
                return Ok(Value::Int(x));
            }
        }
        let (text, whole) = self.digits()?;
        let shown = if text.len() > 40 { "a long number" } else { text };
        match &plan.kind {
            Kind::Int | Kind::Json if whole => match scan::int(text) {
                Some(x) => Ok(Value::Int(x)),
                None => Err(Bad::new(format!("{shown} does not fit in Int; only Float can hold it, with fewer digits"))),
            },
            Kind::Float | Kind::Json => match scan::float(text) {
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
            at = scan::in_json(bytes, at);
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
        if self.depth == MAX_LEVELS {
            return Err(self.syntax(&too_deep()));
        }
        self.pos += 1;
        self.depth += 1;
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
        if self.peek() == Some(b']') {
            self.leave(b']')?;
            return Ok(Value::list(vec![]));
        }
        let depth = self.depth;
        if self.lengths.len() <= depth {
            self.lengths.resize(depth + 1, 0);
        }
        let mut items = Vec::with_capacity(ahead(self.lengths[depth]));
        loop {
            if items.len() == MAX_ITEMS {
                return Err(self.too_many("list"));
            }
            items.push(self.value(item).at(|| Step::Index(items.len()))?);
            if !self.more(b']')? {
                self.lengths[depth] = items.len();
                if items.capacity() > 2 * items.len() + 4 {
                    items.shrink_to_fit();
                }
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
            Kind::Json => self.map(JSON),
            Kind::Map(k, v) if matches!(k.kind, Kind::Str) => self.map(v),
            Kind::Map(k, v) => self.keyed(k, v),
            Kind::Record(fields) => self.record(fields),
            Kind::Enum(..) | Kind::Result(..) => self.tagged(plan),
            _ => Err(expected(plan.ty, "a map")),
        }
    }

    /// A map with keys that are not text.
    fn keyed(&mut self, keys: &Plan, values: &Plan) -> Reading<Value> {
        self.enter()?;
        let mut map = Map::default();
        if self.peek() == Some(b'}') {
            self.leave(b'}')?;
            return Ok(Value::Map(Arc::new(map)));
        }
        loop {
            if map.len() == MAX_ITEMS {
                return Err(self.too_many("map"));
            }
            let name = self.name()?;
            let key = key(&name, keys)?;
            let value = self.value(values).at(|| Step::Name(name.to_string()))?;
            if map.insert(key, value).is_some() {
                return Err(twice(&name));
            }
            if !self.more(b'}')? {
                return Ok(Value::Map(Arc::new(map)));
            }
        }
    }

    fn map(&mut self, values: &Plan) -> Reading<Value> {
        self.enter()?;
        if self.peek() == Some(b'}') {
            self.leave(b'}')?;
            return Ok(Value::Map(Arc::new(Map::default())));
        }
        let depth = self.depth;
        if self.shapes.len() <= depth {
            self.shapes.resize_with(depth + 1, Shape::default);
        }
        let shape = &mut self.shapes[depth];
        let follow = shape.alone == 0;
        shape.alone = shape.alone.saturating_sub(1);
        // As long as the keys are those of the object before, in its order, only the values are kept. They cannot be twice there.
        let first = self.values.len();
        let mut n = 0;
        if follow && shape.whole {
            while self.again(depth, n)? {
                let value = self.value(values).at(|| Step::Name(self.shapes[depth].keys[n].text.to_string()))?;
                self.values.push(value);
                n += 1;
                if !self.more(b'}')? {
                    return Ok(Value::Map(Arc::new(self.alike(depth, first, n))));
                }
            }
        }
        // From the first key that is another one, key by key.
        let shape = &mut self.shapes[depth];
        (shape.whole, shape.like) = (false, None);
        let ahead = if shape.steady && !follow { shape.len } else { n + 1 };
        let mut map = Map::with_capacity_and_hasher(room(ahead), self.state.clone());
        for (known, value) in shape.keys.iter().zip(self.values.drain(first..)) {
            let _ = insert(&mut map, known.hash, known.text.clone(), value);
        }
        // The keys of this object take the place of those of the one before, as long as that changes one of them or adds some. An
        // object with more changes than that is not remembered, because each change costs more than reading the key does.
        let (mut same, mut exact, mut changed) = (n, true, false);
        loop {
            if map.len() == MAX_ITEMS {
                return Err(self.too_many("map"));
            }
            let known = if follow && self.again(depth, n)? {
                same += 1;
                self.shapes[depth].keys[n].clone()
            } else {
                let name = self.name()?;
                match self.shapes[depth].keys.get(n).filter(|known| *known.text == *name) {
                    Some(known) => {
                        same += 1;
                        known.clone()
                    }
                    None => {
                        // A name that was read without a change has no `\`, and nothing else in it would have let it be read.
                        let known = self.shared(&name, matches!(name, Cow::Borrowed(_)));
                        let keys = &mut self.shapes[depth].keys;
                        if follow && exact {
                            if n == keys.len() {
                                keys.push(known.clone());
                            } else if let Some(before) = keys.get_mut(n).filter(|_| !changed) {
                                (*before, changed) = (known.clone(), true);
                            } else {
                                exact = false;
                            }
                        }
                        known
                    }
                }
            };
            let value = self.value(values).at(|| Step::Name(known.text.to_string()))?;
            if let Err(name) = insert(&mut map, known.hash, known.text, value) {
                return Err(twice(&name));
            }
            n += 1;
            if !self.more(b'}')? {
                let shape = &mut self.shapes[depth];
                (shape.steady, shape.len) = (room(n) == room(shape.len), n);
                if follow {
                    shape.keys.truncate(n);
                    shape.whole = exact;
                    match same {
                        _ if same * 2 < n => shape.apart += 1,
                        _ if same == n => shape.apart = 0,
                        _ => {}
                    }
                    if shape.apart == APART {
                        *shape = Shape { len: n, steady: shape.steady, alone: ALONE, ..Shape::default() };
                    }
                }
                if map.capacity() > 2 * n + 4 {
                    map.shrink_to_fit();
                }
                return Ok(Value::Map(Arc::new(map)));
            }
        }
    }

    /// The map of an object whose keys were the first `n` of the object before, with the values that were kept from `first` on.
    fn alike(&mut self, depth: usize, first: usize, n: usize) -> Map {
        let shape = &mut self.shapes[depth];
        let values = self.values.drain(first..);
        if let Some(like) = shape.like.as_ref().filter(|like| like.len() == n) {
            let mut map = like.clone();
            map.values_mut().zip(values).for_each(|(place, value)| *place = value);
            return map;
        }
        // All keys of the object before for the first time: the next one is likely to have them too.
        let all = n == shape.keys.len();
        shape.keys.truncate(n);
        (shape.steady, shape.len, shape.apart) = (room(n) == room(shape.len), n, 0);
        let mut map = Map::with_capacity_and_hasher(room(n), self.state.clone());
        for (known, value) in shape.keys.iter().zip(values) {
            let _ = insert(&mut map, known.hash, known.text.clone(), value);
        }
        shape.like = all.then(|| {
            let mut like = Map::with_capacity_and_hasher(room(n), self.state.clone());
            for known in &shape.keys {
                let _ = insert(&mut like, known.hash, known.text.clone(), Value::Null);
            }
            like
        });
        map
    }

    /// Goes past the key that the object before had at this place, and the colon after it, when exactly that key comes next.
    fn again(&mut self, depth: usize, place: usize) -> Reading<bool> {
        if self.peek() != Some(b'"') {
            return Ok(false);
        }
        let Some(known) = self.shapes[depth].keys.get(place).filter(|known| known.plain) else { return Ok(false) };
        let bytes = self.text.as_bytes();
        if let Some(next) = bytes[self.pos..].first_chunk::<16>().filter(|_| known.len > 0) {
            if u128::from_le_bytes(*next) & known.counted == known.quick {
                self.pos += usize::from(known.len);
                return Ok(true);
            }
        }
        let from = self.pos + 1;
        let to = from + known.text.len();
        // Nothing in a plain key ends a text or begins a `\`, so these bytes between quotes are this key and no other.
        if bytes.get(from..to) != Some(known.text.as_bytes()) || bytes.get(to) != Some(&b'"') {
            return Ok(false);
        }
        self.pos = to + 1;
        if !self.take(b':') {
            return Err(self.instead(":"));
        }
        Ok(true)
    }

    /// The same text for the same key, while it is short.
    fn shared(&mut self, name: &str, plain: bool) -> Known {
        let known = |state: &State| {
            let text: Arc<str> = Arc::from(name);
            let hash = read::hash(state, &text);
            let (mut bytes, len) = ([0; 16], name.len() + 3);
            if plain && len <= 16 {
                bytes[0] = b'"';
                bytes[1..len - 2].copy_from_slice(name.as_bytes());
                bytes[len - 2..len].copy_from_slice(b"\":");
                return Known {
                    text,
                    hash,
                    plain,
                    quick: u128::from_le_bytes(bytes),
                    counted: u128::MAX >> (8 * (16 - len)),
                    len: len as u8,
                };
            }
            Known { text, hash, plain, quick: 0, counted: 0, len: 0 }
        };
        if name.len() > 32 {
            return known(&self.state);
        }
        if self.keys.is_empty() {
            self.keys.resize(SLOTS, None);
        }
        let hash = name.bytes().fold(name.len(), |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b)));
        let slot = &mut self.keys[hash % SLOTS];
        match slot {
            Some(kept) if *kept.text == *name => kept.clone(),
            _ => slot.insert(known(&self.state)).clone(),
        }
    }

    fn record(&mut self, fields: &Fields) -> Reading<Value> {
        self.enter()?;
        let mut found: Vec<Option<Value>> = vec![None; fields.plans.len()];
        if self.peek() == Some(b'}') {
            self.leave(b'}')?;
            return fields.build(found, &mut std::iter::empty());
        }
        // Names that the type does not have are kept in order from here on, and are quick to look up when there are many.
        let first = self.others.len();
        let mut seen: Option<HashSet<Cow<str>>> = None;
        let mut next = 0;
        loop {
            let name = self.name()?;
            if let Some(i) = fields.index(&name, next) {
                next = i + 1;
                let value = self.value(&fields.plans[i]).at(|| Step::Name(name.to_string()))?;
                if found[i].replace(value).is_some() {
                    return Err(twice(&name));
                }
            } else {
                self.skip()?;
                let others = &self.others[first..];
                let known = if others.len() < 16 {
                    others.contains(&name)
                } else {
                    !seen.get_or_insert_with(|| others.iter().cloned().collect()).insert(name.clone())
                };
                if known {
                    return Err(twice(&name));
                }
                self.others.push(name);
            }
            if !self.more(b'}')? {
                let record = fields.build(found, &mut self.others[first..].iter().map(|n| n.to_string()));
                self.others.truncate(first);
                return record;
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
