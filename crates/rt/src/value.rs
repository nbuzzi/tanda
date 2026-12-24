//! What is done with maps, Json, and values of any type, in the form that they have in the interpreter. The words of every message are the
//! same as there: `crates/vm/src/values.rs` is the original, and tests compare both.
use crate::run::Limits;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::{self, Write};
use std::sync::Arc;
use tanda_core::ast::BinOp;
use tanda_core::value::{Key, Map};
use tanda_core::{Error, Value};

/// Json data nested deeper than this is refused, like when it is read.
const MAX_NESTED: usize = 256;

/// An error in a box, so that the result of what cannot fail most of the time stays small.
pub type Fault = Box<Error>;

#[cold]
pub fn error(code: &'static str, msg: impl Into<String>) -> Fault {
    Box::new(Error::new(code, msg))
}

/// A value of another kind than the checker promised.
#[cold]
pub fn fault(what: &str) -> Fault {
    error("R009", format!("a mistake of tanda itself: the machine expected {what}"))
}

#[cold]
pub fn too_large(limit: usize) -> Fault {
    error("R009", format!("a list of more than {limit} values"))
}

#[cold]
pub fn too_long(bytes: usize) -> Fault {
    error("R009", format!("a text of more than {bytes} bytes"))
}

/// The weight of a value, as in SPEC.md, section 7: what it costs in steps to do something with all of it.
pub fn weight(value: &Value) -> usize {
    match value {
        Value::Str(s) => s.len() / 1024,
        Value::Bytes(b) => b.len() / 1024,
        Value::List(items) => items.len() / 32,
        Value::Map(map) => map.len() / 16,
        _ => 0,
    }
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

fn kind(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::List(items) => format!("a list of {}", items.len()),
        Value::Map(_) => "an object".into(),
        other => show(other),
    }
}

fn names(map: &Map) -> String {
    let mut out: Vec<String> = map.keys().take(20).map(|k| if let Value::Str(s) = &k.0 { s.to_string() } else { show(&k.0) }).collect();
    if map.len() > 20 {
        out.push(format!("... {} more", map.len() - 20));
    }
    format!("{{{}}}", out.join(", "))
}

#[cold]
pub fn no_item(at: i64, len: usize) -> Fault {
    error("R002", format!("no item {at} in a list of {len}"))
}

#[cold]
fn no_key(key: &Value, map: &Map) -> Fault {
    error("R002", format!("no key {} in {}", show(key), names(map)))
}

/// The position in a list. A negative one counts from the end.
pub fn position(at: i64, len: usize) -> Result<usize, Fault> {
    let i = if at < 0 { at.wrapping_add(len as i64) } else { at } as usize;
    if i < len {
        Ok(i)
    } else {
        Err(no_item(at, len))
    }
}

pub fn index(from: &Value, at: &Value) -> Result<Value, Fault> {
    match (from, at) {
        (Value::List(items), Value::Int(i)) => Ok(items[position(*i, items.len())?].clone()),
        (Value::Map(map), key) => map.get(&Key(key.clone())).cloned().ok_or_else(|| no_key(key, map)),
        (from, at) => Err(error("R002", format!("{} cannot be read at {}", kind(from), show(at)))),
    }
}

pub fn json_field(from: &Value, name: &Arc<str>) -> Result<Value, Fault> {
    let name = Key(Value::Str(name.clone()));
    match from {
        Value::Map(map) => map.get(&name).cloned().ok_or_else(|| error("R003", format!("no field {} in {}", show(&name.0), names(map)))),
        other => Err(error("R003", format!("no field {} in {}", show(&name.0), kind(other)))),
    }
}

/// What `x[a..b]` takes from a list, a text or data with this many parts
pub fn bounds(a: i64, b: i64, len: usize, what: &str) -> Result<std::ops::Range<usize>, Fault> {
    if 0 <= a && a <= b && b <= len as i64 {
        return Ok(a as usize..b as usize);
    }
    let hint = match () {
        _ if a < 0 => format!(": begin it at x.len() - {}", a.unsigned_abs()),
        _ if b < 0 => format!(": end it at x.len() - {}", b.unsigned_abs()),
        _ => String::new(),
    };
    Err(error("R002", format!("{a}..{b} is outside of {what} of {len}{hint}")))
}

/// `<` and the like. A Float that is not a number has no order, so every comparison with it is false.
pub fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
            for (a, b) in a.iter().zip(b.iter()) {
                match compare(a, b) {
                    Some(Ordering::Equal) => {}
                    other => return other,
                }
            }
            Some(a.len().cmp(&b.len()))
        }
        _ => Some(a.order(b)),
    }
}

/// One more step to a place inside of a value
#[derive(Debug, Clone)]
pub enum Way {
    Field(usize),
    At(Value),
}

/// The items of a list, to change them. When the list is shared this makes a copy, with room for more, and adds its size to `cost`.
fn items<'v>(list: &'v mut Arc<Vec<Value>>, more: usize, cost: &mut usize) -> &'v mut Vec<Value> {
    if Arc::strong_count(list) != 1 {
        let mut copy = Vec::with_capacity(list.len() + more);
        copy.extend(list.iter().cloned());
        *cost += list.len() / 32;
        *list = Arc::new(copy);
    }
    Arc::make_mut(list)
}

pub fn entries<'v>(map: &'v mut Arc<Map>, cost: &mut usize) -> &'v mut Map {
    if Arc::strong_count(map) != 1 {
        *cost += map.len() / 16;
    }
    Arc::make_mut(map)
}

/// The place that a path leads to.
pub fn walk<'v>(root: &'v mut Value, path: &[Way], cost: &mut usize) -> Result<&'v mut Value, Fault> {
    let mut at = root;
    for step in path {
        at = match (at, step) {
            (Value::Record(r), Way::Field(i)) => Arc::make_mut(r).fields.get_mut(*i).ok_or_else(|| fault("a field"))?,
            (Value::Tuple(t), Way::Field(i)) => Arc::make_mut(t).get_mut(*i).ok_or_else(|| fault("a field"))?,
            (Value::List(list), Way::At(i)) => {
                let Value::Int(i) = *i else { return Err(error("R002", "a list is read by position")) };
                let i = position(i, list.len())?;
                &mut items(list, 0, cost)[i]
            }
            (Value::Map(map), Way::At(key)) => {
                let key = Key(key.clone());
                if !map.contains_key(&key) {
                    return Err(no_key(&key.0, map));
                }
                entries(map, cost).get_mut(&key).ok_or_else(|| fault("a key"))?
            }
            (other, _) => return Err(error("R002", format!("{} has no parts that can change", kind(other)))),
        };
    }
    Ok(at)
}

/// `root.path = value`, or `op=`.
pub fn set(root: &mut Value, path: &[Way], op: Option<BinOp>, value: Value, limits: &Limits, cost: &mut usize) -> Result<(), Fault> {
    if let (None, Some((Way::At(key), first))) = (op, path.split_last()) {
        if let Value::Map(map) = walk(root, first, cost)? {
            entries(map, cost).insert(Key(key.clone()), value);
            return if map.len() > limits.items { Err(too_large(limits.items)) } else { Ok(()) };
        }
    }
    let place = walk(root, path, cost)?;
    match (op, &mut *place, value) {
        (None, place, value) => *place = value,
        (Some(BinOp::Add), Value::List(list), Value::List(more)) => {
            if list.len() + more.len() > limits.items {
                return Err(too_large(limits.items));
            }
            items(list, more.len(), cost).extend(more.iter().cloned());
        }
        (Some(BinOp::Add), Value::Str(a), Value::Str(b)) => {
            if a.len() + b.len() > limits.bytes {
                return Err(too_long(limits.bytes));
            }
            *cost += a.len() / 1024;
            *a = [&**a, &*b].concat().into();
        }
        (Some(op), Value::Int(a), Value::Int(b)) => *a = whole(op, *a, b)?,
        (Some(op), Value::Float(a), Value::Float(b)) => *a = float(op, *a, b),
        _ => return Err(fault("two values that can be added")),
    }
    Ok(())
}

#[cold]
pub fn no_int(op: BinOp, a: i64, b: i64) -> Fault {
    let sign = match op {
        BinOp::Add => '+',
        BinOp::Sub => '-',
        BinOp::Mul => '*',
        BinOp::Div => '/',
        _ => '%',
    };
    if b == 0 && matches!(op, BinOp::Div | BinOp::Rem) {
        return error("R001", format!("{a} {sign} 0: division by zero"));
    }
    error("R001", format!("{a} {sign} {b} does not fit in Int"))
}

pub fn whole(op: BinOp, a: i64, b: i64) -> Result<i64, Fault> {
    let result = match op {
        BinOp::Add => a.checked_add(b),
        BinOp::Sub => a.checked_sub(b),
        BinOp::Mul => a.checked_mul(b),
        BinOp::Div => a.checked_div(b),
        // The rest of a division by -1 is 0, also for the smallest number.
        _ if b == -1 => Some(0),
        _ => a.checked_rem(b),
    };
    result.ok_or_else(|| no_int(op, a, b))
}

pub fn float(op: BinOp, a: f64, b: f64) -> f64 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        _ => a % b,
    }
}

/// Refuses Json data of more than `MAX_NESTED` levels, when `above` levels are around it. Everything that goes through data calls itself
/// for each level, so nothing deeper may ever exist. Adds to `cost` the work of looking.
pub fn nested(value: &Value, above: usize, cost: &mut usize) -> Result<(), Fault> {
    if !matches!(value, Value::List(_) | Value::Map(_)) {
        return Ok(());
    }
    let mut levels = Levels { known: HashMap::new(), seen: 0 };
    let found = levels.of(value, MAX_NESTED.saturating_sub(above));
    *cost += levels.seen / 32;
    found.map(drop).ok_or_else(|| error("R009", format!("data nested more than {MAX_NESTED} levels")))
}

struct Levels {
    /// Of lists and maps that are there more than once. Without this `j = [j, j]` would take twice as long each time.
    known: HashMap<*const (), usize>,
    seen: usize,
}

impl Levels {
    /// None when there are more than `left`.
    fn of(&mut self, value: &Value, left: usize) -> Option<usize> {
        let (at, shared) = match value {
            Value::List(items) => (Arc::as_ptr(items).cast::<()>(), Arc::strong_count(items) > 1),
            Value::Map(map) => (Arc::as_ptr(map).cast(), Arc::strong_count(map) > 1),
            _ => return Some(0),
        };
        if left == 0 {
            return None;
        }
        if let Some(levels) = self.known.get(&at).filter(|_| shared) {
            return Some(*levels).filter(|levels| *levels <= left);
        }
        let mut most = 0;
        match value {
            Value::List(items) => {
                self.seen += items.len();
                for item in items.iter() {
                    most = most.max(self.of(item, left - 1)?);
                }
            }
            Value::Map(map) => {
                self.seen += map.len();
                for item in map.values() {
                    most = most.max(self.of(item, left - 1)?);
                }
            }
            _ => {}
        }
        if shared {
            self.known.insert(at, most + 1);
        }
        Some(most + 1)
    }
}

/// Whether some part is deeper than `left` levels.
pub fn deeper(value: &Value, left: usize) -> bool {
    if left == 0 {
        return true;
    }
    let all = |items: &[Value]| items.iter().any(|v| deeper(v, left - 1));
    match value {
        Value::List(items) | Value::Tuple(items) => all(items),
        Value::Map(map) => map.values().any(|v| deeper(v, left - 1)),
        Value::Record(r) => all(&r.fields),
        Value::Enum(e) => all(&e.args),
        Value::Some(v) | Value::Ok(v) | Value::Err(v) => deeper(v, left - 1),
        _ => false,
    }
}

/// None when a value of this type does not have the form of Json data yet. Otherwise whether there is Json inside, so that only the
/// value knows how deep it is.
pub fn is_json(ty: &tanda_core::Type) -> Option<bool> {
    use tanda_core::Type;
    match ty {
        Type::Json => Some(true),
        Type::Int | Type::Str | Type::Bool => Some(false),
        Type::List(item) => is_json(item),
        Type::Map(k, v) if **k == Type::Str => is_json(v),
        _ => None,
    }
}
