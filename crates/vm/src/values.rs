//! What instructions do with values, apart from numbers.
use crate::code::{How, StepCode};
use crate::Limits;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::{self, Write};
use std::mem::take;
use std::sync::{Arc, OnceLock};
use tanda_core::ast::BinOp;
use tanda_core::value::{Key, Map, Record};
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

pub fn too_large(limit: usize) -> Fault {
    error("R009", format!("a list of more than {limit} values"))
}

pub fn too_long(bytes: usize) -> Fault {
    error("R009", format!("a text of more than {bytes} bytes"))
}

/// Whether a register with this value holds on to memory.
#[inline(always)]
pub fn owns(value: &Value) -> bool {
    use Value::*;
    !matches!(value, Unit | Bool(_) | Int(_) | Float(_) | Ptr(_) | Range(..) | None | Null)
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
fn no_item(at: i64, len: usize) -> Fault {
    error("R002", format!("no item {at} in a list of {len}"))
}

#[cold]
fn no_key(key: &Value, map: &Map) -> Fault {
    error("R002", format!("no key {} in {}", show(key), names(map)))
}

/// The position in a list. A negative one counts from the end.
#[inline(always)]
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

pub fn json_field(from: &Value, name: &Key) -> Result<Value, Fault> {
    match from {
        Value::Map(map) => map.get(name).cloned().ok_or_else(|| error("R003", format!("no field {} in {}", show(&name.0), names(map)))),
        other => Err(error("R003", format!("no field {} in {}", show(&name.0), kind(other)))),
    }
}

/// `xs[a..b]`
pub fn slice(from: &Value, range: &Value) -> Result<Value, Fault> {
    let Value::Range(a, b) = *range else { return Err(fault("a range")) };
    let outside = |len: usize, what: &str| {
        let hint = match () {
            _ if a < 0 => format!(": begin it at x.len() - {}", a.unsigned_abs()),
            _ if b < 0 => format!(": end it at x.len() - {}", b.unsigned_abs()),
            _ => String::new(),
        };
        error("R002", format!("{a}..{b} is outside of {what} of {len}{hint}"))
    };
    let bounds = |len: usize| (0 <= a && a <= b && b <= len as i64).then_some(a as usize..b as usize);
    match from {
        Value::List(items) => Ok(Value::list(items[bounds(items.len()).ok_or_else(|| outside(items.len(), "a list"))?].to_vec())),
        Value::Bytes(bytes) => {
            let part = &bytes[bounds(bytes.len()).ok_or_else(|| outside(bytes.len(), "data"))?];
            Ok(Value::Bytes(Arc::new(part.to_vec())))
        }
        Value::Str(text) if text.is_ascii() => Ok(Value::str(&text[bounds(text.len()).ok_or_else(|| outside(text.len(), "a text"))?])),
        Value::Str(text) => {
            let length = text.chars().count();
            let part = bounds(length).ok_or_else(|| outside(length, "a text"))?;
            let mut starts = text.char_indices().map(|(i, _)| i).chain([text.len()]);
            let start = starts.nth(part.start).unwrap_or(text.len());
            let end = if part.is_empty() { start } else { starts.nth(part.len() - 1).unwrap_or(text.len()) };
            Ok(Value::str(&text[start..end]))
        }
        other => Err(error("R002", format!("{} has no parts", kind(other)))),
    }
}

/// `<` and the like inside of lists and tuples. A Float that is not a number has no order, so every comparison with it is false.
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

/// The items of a list, to change them. When the list is shared this makes a copy, with room for more, and adds its size to `cost`.
#[inline]
pub fn items<'v>(list: &'v mut Arc<Vec<Value>>, more: usize, cost: &mut usize) -> &'v mut Vec<Value> {
    if Arc::strong_count(list) != 1 {
        let mut copy = Vec::with_capacity(list.len() + more);
        copy.extend(list.iter().cloned());
        *cost += list.len() / 32;
        *list = Arc::new(copy);
    }
    Arc::make_mut(list)
}

/// The same for Bytes.
pub fn bytes<'v>(data: &'v mut Arc<Vec<u8>>, more: usize, cost: &mut usize) -> &'v mut Vec<u8> {
    if Arc::strong_count(data) != 1 {
        let mut copy = Vec::with_capacity(data.len() + more);
        copy.extend_from_slice(data);
        *cost += data.len() / 1024;
        *data = Arc::new(copy);
    }
    Arc::make_mut(data)
}

pub fn entries<'v>(map: &'v mut Arc<Map>, cost: &mut usize) -> &'v mut Map {
    if Arc::strong_count(map) != 1 {
        *cost += map.len() / 16;
    }
    Arc::make_mut(map)
}

/// The place that a path leads to.
pub fn walk<'v>(root: &'v mut Value, path: &[StepCode], regs: &[Value], cost: &mut usize) -> Result<&'v mut Value, Fault> {
    let mut at = root;
    for step in path {
        at = match (at, step) {
            (Value::Record(r), StepCode::Field(i)) => Arc::make_mut(r).fields.get_mut(*i as usize).ok_or_else(|| fault("a field"))?,
            (Value::Tuple(t), StepCode::Field(i)) => Arc::make_mut(t).get_mut(*i as usize).ok_or_else(|| fault("a field"))?,
            (Value::Some(v) | Value::Ok(v) | Value::Err(v), StepCode::Case(0)) => Arc::make_mut(v),
            (Value::Enum(e), StepCode::Case(i)) => Arc::make_mut(e).args.get_mut(*i as usize).ok_or_else(|| fault("a value"))?,
            (Value::List(list), StepCode::Index(r)) => {
                let Value::Int(i) = regs[*r as usize] else { return Err(error("R002", "a list is read by position")) };
                let i = position(i, list.len())?;
                &mut items(list, 0, cost)[i]
            }
            (Value::Map(map), StepCode::Index(r)) => {
                let key = Key(regs[*r as usize].clone());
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
pub fn set(
    root: &mut Value,
    path: &[StepCode],
    op: Option<BinOp>,
    value: Value,
    regs: &[Value],
    limits: &Limits,
    cost: &mut usize,
) -> Result<(), Fault> {
    if let (None, Some((StepCode::Index(r), first))) = (op, path.split_last()) {
        if let Value::Map(map) = walk(root, first, regs, cost)? {
            entries(map, cost).insert(Key(regs[*r as usize].clone()), value);
            return Ok(());
        }
    }
    let place = walk(root, path, regs, cost)?;
    match (op, &mut *place, value) {
        (None, place, value) => *place = value,
        (Some(BinOp::Add), Value::List(list), Value::List(more)) if list.len() + more.len() > limits.items => {
            return Err(too_large(limits.items));
        }
        (Some(BinOp::Add), Value::Str(a), Value::Str(b)) if a.len() + b.len() > limits.bytes => return Err(too_long(limits.bytes)),
        (Some(BinOp::Add), Value::Bytes(a), Value::Bytes(b)) if a.len() + b.len() > limits.bytes => return Err(too_long(limits.bytes)),
        (Some(BinOp::Add), Value::List(list), Value::List(more)) => {
            items(list, more.len(), cost).extend(more.iter().cloned());
        }
        (Some(BinOp::Add), Value::Bytes(data), Value::Bytes(more)) => {
            bytes(data, more.len(), cost).extend_from_slice(&more);
        }
        (Some(BinOp::Add), Value::Str(a), Value::Str(b)) => {
            *cost += a.len() / 1024;
            *a = joined(a, &b);
        }
        (Some(op), Value::Int(a), Value::Int(b)) => *a = whole(op, *a, b)?,
        (Some(op), Value::Float(a), Value::Float(b)) => *a = float(op, *a, b),
        _ => return Err(fault("two values that can be added")),
    }
    Ok(())
}

pub fn joined(a: &str, b: &str) -> Arc<str> {
    let mut out = String::with_capacity(a.len() + b.len());
    out.push_str(a);
    out.push_str(b);
    out.into()
}

/// Errors of whole numbers. Away from the fast path, which only finds out that something is wrong.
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

/// None when the result does not fit in an Int, and for a division by zero.
#[inline(always)]
pub fn int(op: BinOp, a: i64, b: i64) -> Option<i64> {
    match op {
        BinOp::Add => a.checked_add(b),
        BinOp::Sub => a.checked_sub(b),
        BinOp::Mul => a.checked_mul(b),
        BinOp::Div => a.checked_div(b),
        // The rest of a division by -1 is 0, also for the smallest number.
        _ if b == -1 => Some(0),
        _ => a.checked_rem(b),
    }
}

pub fn whole(op: BinOp, a: i64, b: i64) -> Result<i64, Fault> {
    int(op, a, b).ok_or_else(|| no_int(op, a, b))
}

#[inline(always)]
pub fn float(op: BinOp, a: f64, b: f64) -> f64 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        _ => a % b,
    }
}

/// A text of one character. Those of ASCII exist only once.
pub fn character(c: char) -> Value {
    static ASCII: OnceLock<Vec<Value>> = OnceLock::new();
    if c.is_ascii() {
        return ASCII.get_or_init(|| (0..128u8).map(|b| Value::str((b as char).encode_utf8(&mut [0; 4]))).collect())[c as usize].clone();
    }
    Value::str(c.encode_utf8(&mut [0; 4]))
}

/// The items, without copying them when nobody else has the list.
pub fn taken(list: Arc<Vec<Value>>) -> Vec<Value> {
    Arc::try_unwrap(list).unwrap_or_else(|shared| shared.to_vec())
}

pub fn field(value: &Value, i: usize) -> Result<Value, Fault> {
    let fields = match value {
        Value::Record(r) => &r.fields,
        Value::Tuple(items) => &**items,
        _ => return Err(fault("a record")),
    };
    fields.get(i).cloned().ok_or_else(|| fault("a field"))
}

pub fn payload(value: &Value, i: usize) -> Result<Value, Fault> {
    match value {
        Value::Some(v) | Value::Ok(v) | Value::Err(v) => Ok((**v).clone()),
        Value::Enum(e) => e.args.get(i).cloned().ok_or_else(|| fault("a value of a variant")),
        _ => Err(fault("a variant with a value")),
    }
}

pub fn variant(value: &Value) -> Option<u32> {
    Some(match value {
        Value::None | Value::Ok(_) => 0,
        Value::Some(_) | Value::Err(_) => 1,
        Value::Enum(e) => e.variant,
        _ => return None,
    })
}

pub fn set_field(value: &mut Value, i: usize, new: Value) -> Result<(), Fault> {
    let place = match value {
        Value::Record(r) => Arc::<Record>::make_mut(r).fields.get_mut(i),
        Value::Tuple(items) => Arc::make_mut(items).get_mut(i),
        _ => None,
    };
    *place.ok_or_else(|| fault("a field"))? = new;
    Ok(())
}

/// Refuses Json data of more than `MAX_NESTED` levels, when `above` levels are around it. Everything that goes through data calls itself
/// for each level, so nothing deeper may ever exist: a stack of the documented size would not be enough to free it. Adds to `cost`
/// the work of looking.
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

/// The end of `sort_by` and its relatives, when the key of every item is known.
pub fn combine(how: How, list: Arc<Vec<Value>>, keys: Arc<Vec<Value>>) -> Result<Value, Fault> {
    if list.len() != keys.len() {
        return Err(fault("a key for each item"));
    }
    Ok(match how {
        How::Sort => {
            let mut order: Vec<u32> = (0..keys.len() as u32).collect();
            match whole_keys(&keys) {
                // The position makes equal keys keep their order.
                Some(mut pairs) => {
                    pairs.sort_unstable();
                    order.iter_mut().zip(pairs).for_each(|(o, (_, i))| *o = i);
                }
                None => order.sort_by(|a, b| tanda_std::compare(&keys[*a as usize], &keys[*b as usize])),
            }
            let mut items = taken(list);
            Value::list(order.into_iter().map(|i| take_value(&mut items[i as usize])).collect())
        }
        How::Min | How::Max => {
            let better = if how == How::Min { Ordering::Less } else { Ordering::Greater };
            let best = (0..keys.len()).reduce(|a, b| if tanda_std::compare(&keys[b], &keys[a]) == better { b } else { a });
            Value::option(best.map(|i| list[i].clone()))
        }
        How::Group => {
            let mut groups: Map<Vec<Value>> = Map::default();
            for (key, item) in taken(keys).into_iter().zip(taken(list)) {
                groups.entry(Key(key)).or_default().push(item);
            }
            Value::Map(Arc::new(groups.into_iter().map(|(k, v)| (k, Value::list(v))).collect()))
        }
        How::Partition => {
            let (mut yes, mut no) = (vec![], vec![]);
            for (key, item) in keys.iter().zip(taken(list)) {
                if *key == Value::Bool(true) { &mut yes } else { &mut no }.push(item);
            }
            Value::Tuple(Arc::new(vec![Value::list(yes), Value::list(no)]))
        }
    })
}

fn whole_keys(keys: &[Value]) -> Option<Vec<(i64, u32)>> {
    keys.iter().zip(0u32..).map(|(k, i)| if let Value::Int(k) = k { Some((*k, i)) } else { None }).collect()
}

pub fn take_value(value: &mut Value) -> Value {
    std::mem::replace(value, Value::Unit)
}

/// Takes the values of registers that follow each other.
pub fn take_all(regs: &mut [Value]) -> Vec<Value> {
    regs.iter_mut().map(take_value).collect()
}

/// A text that belongs to one variable and grows. Inside of a register it is a `Value::Func`, which no program can see: the compiler
/// knows these registers and reads them with `Op::Text`.
pub struct Buffer(pub String);

/// `value += more`
pub fn append(value: &mut Value, more: &str, limit: usize) -> Result<(), Fault> {
    match value {
        Value::Str(text) => {
            let length = text.len() + more.len();
            if length > limit {
                return Err(too_long(limit));
            }
            if length < 256 {
                *text = joined(text, more);
                return Ok(());
            }
            let mut buffer = String::with_capacity(length * 2);
            buffer.push_str(text);
            buffer.push_str(more);
            *value = Value::Func(Arc::new(Buffer(buffer)));
        }
        Value::Func(any) => {
            let buffer = Arc::get_mut(any).and_then(|any| any.downcast_mut::<Buffer>()).ok_or_else(|| fault("a text"))?;
            if buffer.0.len() + more.len() > limit {
                return Err(too_long(limit));
            }
            buffer.0.push_str(more);
        }
        _ => return Err(fault("a text")),
    }
    Ok(())
}

/// The text of a buffer. The register has it as a plain text after this, so reading it twice makes one copy.
pub fn settle(value: &mut Value) -> Value {
    if let Value::Func(any) = value {
        if let Some(Buffer(text)) = Arc::get_mut(any).and_then(|any| any.downcast_mut::<Buffer>()) {
            *value = Value::Str(take(text).into());
        }
    }
    value.clone()
}

/// Faster than the way of the standard library, which has to know about widths and signs.
pub fn decimal(out: &mut String, x: i64) {
    let (mut digits, mut at, mut left) = ([0u8; 20], 20, x.unsigned_abs());
    loop {
        at -= 1;
        digits[at] = b'0' + (left % 10) as u8;
        left /= 10;
        if left == 0 {
            break;
        }
    }
    if x < 0 {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&digits[at..]).unwrap_or_default());
}
