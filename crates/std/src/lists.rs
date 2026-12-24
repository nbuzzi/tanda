//! Lists. What has to compare many values with many others hashes them.
use crate::basic::{compare, order, simple, sorted};
use crate::{arg, bad, count, int, kind, list, room, size, string, wrong, Lib, Res, Table};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash, Hasher, RandomState};
use std::sync::Arc;
use tanda_core::value::{order_floats, whole, Key, Map};
use tanda_core::work::{over, read, went};
use tanda_core::{Error, Type, Value};

pub const TABLE: Table = &[
    ("list.len", Lib::Pure(|a, _| Ok(Value::Int(list(a, 0)?.len() as i64)))),
    ("list.is_empty", Lib::Pure(|a, _| Ok(Value::Bool(list(a, 0)?.is_empty())))),
    ("list.first", Lib::Pure(|a, _| Ok(Value::option(list(a, 0)?.first().cloned())))),
    ("list.last", Lib::Pure(|a, _| Ok(Value::option(list(a, 0)?.last().cloned())))),
    (
        "list.get",
        Lib::Pure(|a, _| {
            let items = list(a, 0)?;
            Ok(Value::option(place(items.len(), int(a, 1)?).map(|i| items[i].clone())))
        }),
    ),
    ("list.contains", Lib::Pure(|a, _| Ok(Value::Bool(index_of(list(a, 0)?, arg(a, 1)?).is_some())))),
    ("list.index_of", Lib::Pure(|a, _| Ok(Value::option(index_of(list(a, 0)?, arg(a, 1)?).map(|i| Value::Int(i as i64)))))),
    ("list.take", Lib::Pure(|a, _| part(a, |len, n| (0, n.min(len))))),
    ("list.skip", Lib::Pure(|a, _| part(a, |len, n| (n.min(len), len)))),
    ("list.rev", Lib::Pure(|a, _| Ok(Value::list(list(a, 0)?.iter().rev().cloned().collect())))),
    ("list.sort", Lib::Pure(|a, _| Ok(sort(list(a, 0)?)))),
    ("list.unique", Lib::Pure(|a, _| Ok(unique(list(a, 0)?)))),
    (
        "list.flatten",
        Lib::Pure(|a, _| {
            let lists = list(a, 0)?;
            let mut out = Vec::new();
            for i in 0..lists.len() {
                let items = list(lists, i)?;
                count(out.len() + items.len())?;
                out.extend_from_slice(items);
            }
            Ok(Value::list(out))
        }),
    ),
    ("list.join", Lib::Pure(|a, _| join(list(a, 0)?, string(a, 1)?))),
    ("list.sum", Lib::Pure(|a, types| sum(list(a, 0)?, types))),
    ("list.min", Lib::Pure(|a, _| Ok(Value::option(best(list(a, 0)?, std::cmp::Ordering::Less))))),
    ("list.max", Lib::Pure(|a, _| Ok(Value::option(best(list(a, 0)?, std::cmp::Ordering::Greater))))),
    (
        "list.zip",
        Lib::Pure(|a, _| {
            let pairs = list(a, 0)?.iter().zip(list(a, 1)?.iter());
            Ok(Value::list(pairs.map(|(x, y)| Value::Tuple(Arc::new(vec![x.clone(), y.clone()]))).collect()))
        }),
    ),
    (
        "list.enumerate",
        Lib::Pure(|a, _| {
            let pairs = list(a, 0)?.iter().enumerate();
            Ok(Value::list(pairs.map(|(i, x)| Value::Tuple(Arc::new(vec![Value::Int(i as i64), x.clone()]))).collect()))
        }),
    ),
    (
        "list.chunks",
        Lib::Pure(|a, _| match int(a, 1)? {
            n if n < 1 => Err(Error::new("R002", format!("chunks of {n}: the size has to be at least 1"))),
            n => Ok(Value::list(list(a, 0)?.chunks(usize::try_from(n).unwrap_or(usize::MAX)).map(|c| Value::list(c.to_vec())).collect())),
        }),
    ),
    (
        "list.to_map",
        Lib::Pure(|a, _| {
            let pairs = list(a, 0)?;
            let mut map = Map::with_capacity_and_hasher(pairs.len(), Default::default());
            for pair in pairs.iter() {
                match pair {
                    Value::Tuple(p) if p.len() == 2 => map.insert(Key(p[0].clone()), p[1].clone()),
                    other => return Err(wrong("a pair", Some(other))),
                };
            }
            Ok(Value::Map(Arc::new(map)))
        }),
    ),
    (
        "list.push",
        Lib::Change(|place, a| {
            let items = change(place)?;
            count(items.len() + 1)?;
            items.push(arg(a, 0)?.clone());
            Ok(Value::Unit)
        }),
    ),
    ("list.pop", Lib::Change(|place, _| Ok(Value::option(change(place)?.pop())))),
    (
        "list.insert",
        Lib::Change(|place, a| {
            let (items, at) = (change(place)?, int(a, 0)?);
            count(items.len() + 1)?;
            let i = usize::try_from(at).ok().filter(|i| *i <= items.len()).ok_or_else(|| outside(at, items.len()))?;
            items.insert(i, arg(a, 1)?.clone());
            Ok(Value::Unit)
        }),
    ),
    (
        "list.remove",
        Lib::Change(|value, a| {
            let (items, at) = (change(value)?, int(a, 0)?);
            let i = place(items.len(), at).ok_or_else(|| outside(at, items.len()))?;
            Ok(items.remove(i))
        }),
    ),
    (
        "list.extend",
        Lib::Change(|place, a| {
            let (items, more) = (change(place)?, list(a, 0)?);
            count(items.len() + more.len())?;
            items.extend_from_slice(more);
            Ok(Value::Unit)
        }),
    ),
];

/// The position in a list, where -1 is the last one, as in `xs[-1]`.
fn place(len: usize, at: i64) -> Option<usize> {
    let i = if at < 0 { at.checked_add(len as i64)? } else { at };
    usize::try_from(i).ok().filter(|i| *i < len)
}

fn outside(at: i64, len: usize) -> Error {
    Error::new("R002", format!("no position {at} in a list of {len}"))
}

/// The list in a place, copied only when somebody else has it too.
fn change(place: &mut Value) -> Result<&mut Vec<Value>, Error> {
    match place {
        Value::List(items) => Ok(Arc::make_mut(items)),
        other => Err(wrong("a list", Some(other))),
    }
}

fn index_of(items: &[Value], wanted: &Value) -> Option<usize> {
    match wanted {
        Value::Int(w) => items.iter().position(|v| matches!(v, Value::Int(x) if x == w)),
        Value::Str(w) => items.iter().position(|v| matches!(v, Value::Str(x) if x.len() == w.len() && read(w.len()) && x == w)),
        _ => items.iter().position(|v| v == wanted),
    }
}

/// A part from and up to a position. The whole list is not copied.
fn part(args: &[Value], cut: fn(usize, usize) -> (usize, usize)) -> Res {
    let items = list(args, 0)?;
    let (from, to) = cut(items.len(), size(args, 1)?);
    Ok(if to - from == items.len() { Value::List(items.clone()) } else { Value::list(items[from..to].to_vec()) })
}

/// Equal ones keep their order.
fn sort(items: &[Value]) -> Value {
    let ints: Option<Vec<i64>> = items.iter().map(|v| if let Value::Int(x) = v { Some(*x) } else { None }).collect();
    if let Some(mut ints) = ints {
        ints.sort_unstable();
        return Value::list(ints.into_iter().map(Value::Int).collect());
    }
    let floats: Option<Vec<f64>> = items.iter().map(|v| if let Value::Float(x) = v { Some(*x) } else { None }).collect();
    if let Some(mut floats) = floats {
        floats.sort_unstable_by(|a, b| order_floats(*a, *b));
        return Value::list(floats.into_iter().map(Value::Float).collect());
    }
    Value::list(sorted(items.to_vec(), items.iter().all(simple), order, |v| std::mem::replace(v, Value::Unit)))
}

/// The first of the smallest or largest ones.
fn best(items: &[Value], wanted: std::cmp::Ordering) -> Option<Value> {
    items.iter().reduce(|best, v| if compare(v, best) == wanted { v } else { best }).cloned()
}

struct Hashed<'a>(&'a Value, u64);

impl PartialEq for Hashed<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1 && self.0 == other.0
    }
}
impl Eq for Hashed<'_> {}
impl Hash for Hashed<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.1);
    }
}

fn unique(items: &[Value]) -> Value {
    let state = RandomState::new();
    let mut seen = HashSet::with_capacity(items.len());
    let mut out = vec![];
    for v in items {
        if over() {
            break;
        }
        // NaN is not equal to itself, so there is nothing to look up.
        if matches!(v, Value::Float(x) if x.is_nan()) || seen.insert(Hashed(v, hash(v, &state))) {
            out.push(v.clone());
        }
    }
    Value::list(out)
}

/// Equal values give the same hash. The parts come first and the whole after them, with a list of what is left instead of a call for each
/// level, because a struct or an enum that contains itself can be as deep as the memory allows. What is shared is hashed once.
/// It means nothing when `work::over`.
fn hash(value: &Value, state: &RandomState) -> u64 {
    enum Step<'a> {
        Into(&'a Value),
        /// The parts of this one are done: they are the last of `done`.
        Out(&'a Value),
    }
    if let Some(found) = plain(value, state).or_else(|| flat(value, state)) {
        return found;
    }
    let (mut left, mut done): (Vec<Step>, Vec<u64>) = (vec![Step::Into(value)], vec![]);
    let mut seen: HashMap<*const (), u64> = HashMap::new();
    while let Some(step) = left.pop() {
        match step {
            Step::Into(value) => match plain(value, state).or_else(|| seen.get(&value.shared()?).copied()) {
                Some(found) => done.push(found),
                None => {
                    if !went(1 + if let Value::Map(map) = value { map.len() } else { parts(value).len() }) {
                        return 0;
                    }
                    left.push(Step::Out(value));
                    match value {
                        Value::Map(map) => left.extend(map.values().map(Step::Into)),
                        value => left.extend(parts(value).iter().map(Step::Into)),
                    }
                }
            },
            Step::Out(value) => {
                let mut h = state.build_hasher();
                let count = if let Value::Map(map) = value { map.len() } else { parts(value).len() };
                let inside = done.drain(done.len() - count..);
                match value {
                    // Maps are equal in any order.
                    Value::Map(map) => {
                        let one = |(key, value): (&Key, u64)| {
                            let mut entry = state.build_hasher();
                            key.hash(&mut entry);
                            entry.write_u64(value);
                            entry.finish()
                        };
                        // The last part that went in came out first.
                        let sum = map.keys().zip(inside.rev()).map(one).fold(0u64, u64::wrapping_add);
                        (12u8, sum).hash(&mut h);
                    }
                    value => {
                        (shape(value), count).hash(&mut h);
                        inside.for_each(|part| h.write_u64(part));
                    }
                }
                let found = h.finish();
                if let Some(at) = value.shared() {
                    seen.insert(at, found);
                }
                done.push(found);
            }
        }
    }
    done.pop().unwrap_or(0)
}

fn shape(value: &Value) -> (u8, u32) {
    match value {
        Value::Record(_) => (8, 0),
        Value::Enum(e) => (9, e.variant),
        Value::Some(_) => (10, 0),
        Value::Ok(_) => (10, 1),
        Value::Err(_) => (10, 2),
        _ => (7, 0),
    }
}

/// The hash of what has only parts without parts, such as a pair of numbers: the most frequent case, which needs no list of what is left.
/// It is another one than below, and equal values still have the same, because all of them are flat or none is.
fn flat(value: &Value, state: &RandomState) -> Option<u64> {
    if matches!(value, Value::Map(_)) {
        return None;
    }
    let parts = parts(value);
    went(1 + parts.len());
    let mut h = state.build_hasher();
    (shape(value), parts.len()).hash(&mut h);
    parts.iter().all(|part| feed(part, &mut h)).then(|| h.finish())
}

/// The hash of what has no parts
fn plain(value: &Value, state: &RandomState) -> Option<u64> {
    let mut h = state.build_hasher();
    feed(value, &mut h).then(|| h.finish())
}

/// False for what has parts
fn feed(value: &Value, h: &mut impl Hasher) -> bool {
    match value {
        Value::Bool(x) => (1u8, x).hash(h),
        Value::Int(x) => (2u8, x).hash(h),
        // As the Int that it equals. That covers -0.0 too.
        Value::Float(x) => match whole(*x) {
            Some(x) => (2u8, x).hash(h),
            None => (3u8, x.to_bits()).hash(h),
        },
        Value::Str(x) if read(x.len()) => (4u8, x).hash(h),
        Value::Bytes(x) if read(x.len()) => (5u8, x).hash(h),
        Value::Range(a, b) => (6u8, a, b).hash(h),
        Value::Ptr(x) => (14u8, x).hash(h),
        Value::Unit | Value::None | Value::Null | Value::Func(_) | Value::Str(_) | Value::Bytes(_) => 13u8.hash(h),
        _ => return false,
    }
    true
}

/// What is directly in a value that is no map
fn parts(value: &Value) -> &[Value] {
    match value {
        Value::List(items) | Value::Tuple(items) => items,
        Value::Record(r) => &r.fields,
        Value::Enum(e) => &e.args,
        Value::Some(v) | Value::Ok(v) | Value::Err(v) => std::slice::from_ref(&**v),
        _ => &[],
    }
}

fn join(items: &[Value], between: &str) -> Res {
    let mut bytes = between.len().saturating_mul(items.len().saturating_sub(1));
    for i in 0..items.len() {
        bytes = bytes.saturating_add(string(items, i)?.len());
    }
    room(bytes)?;
    let mut out = String::with_capacity(bytes);
    for i in 0..items.len() {
        if i > 0 {
            out.push_str(between);
        }
        out.push_str(string(items, i)?);
    }
    Ok(Value::str(out))
}

/// The type is only needed for the sum of an empty list.
fn sum(items: &[Value], types: &[Type]) -> Res {
    match items.first() {
        None if types.first() == Some(&Type::Float) => Ok(Value::Float(0.0)),
        None => Ok(Value::Int(0)),
        Some(Value::Float(_)) => items
            .iter()
            .try_fold(0.0, |sum, v| match v {
                Value::Float(x) => Ok(sum + x),
                other => Err(bad(format!("sum of Float and {}", kind(other)))),
            })
            .map(Value::Float),
        Some(_) => items
            .iter()
            .try_fold(0i64, |sum, v| match v {
                Value::Int(x) => sum.checked_add(*x).ok_or_else(|| Error::new("R001", "the sum does not fit in Int")),
                other => Err(bad(format!("sum of Int and {}", kind(other)))),
            })
            .map(Value::Int),
    }
}
