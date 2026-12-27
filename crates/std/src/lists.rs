//! Lists. What has to compare many values with many others hashes them.
use crate::basic::compare;
use crate::{arg, bad, count, int, kind, list, room, size, string, wrong, Lib, Res, Table};
use std::collections::HashSet;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::Arc;
use tanda_core::value::{whole, Key, Map};
use tanda_core::{clock, Error, Type, Value};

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
        Value::Str(w) if w.len() < 1024 => items.iter().position(|v| matches!(v, Value::Str(x) if x == w)),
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
fn sort(items: &Arc<Vec<Value>>) -> Value {
    if let Some(sorted) = sort_ints(items) {
        return sorted;
    }
    // A list that is in order already is the answer, and nothing is copied.
    let in_order = items.is_sorted_by(|a, b| {
        clock::work(1);
        compare(a, b).is_le()
    });
    if in_order {
        return Value::List(items.clone());
    }
    let mut out = items.to_vec();
    out.sort_by(|a, b| {
        // Many short comparisons take long too.
        clock::work(1);
        compare(a, b)
    });
    Value::list(out)
}

/// A list of whole numbers and nothing else, sorted. Equal whole numbers cannot be told apart, so their order does not matter here.
fn sort_ints(items: &Arc<Vec<Value>>) -> Option<Value> {
    /// A shorter list is sorted before the tables of `by_digits` are filled.
    const LONG: usize = 1 << 14;
    fn int(item: &Value) -> Option<i64> {
        if let Value::Int(x) = item {
            Some(*x)
        } else {
            None
        }
    }
    /// The least and the largest one.
    fn spread<'a>(mut ints: impl Iterator<Item = &'a Value>) -> Option<(i64, i64)> {
        ints.try_fold((i64::MAX, i64::MIN), |(least, most), item| int(item).map(|x| (least.min(x), most.max(x))))
    }
    // As a number without a sign, the difference is right even when it does not fit in an Int.
    let bits = |(least, most): (i64, i64)| u64::BITS - (most.wrapping_sub(least) as u64).leading_zeros();
    // A list that is in order already is the answer, and nothing is copied.
    let mut before = i64::MIN;
    let in_order = items.iter().take_while(|item| int(item).is_some_and(|x| std::mem::replace(&mut before, x) <= x)).count();
    if in_order == items.len() {
        return Some(Value::List(items.clone()));
    }
    // 64 of the numbers say whether it is worth going over all of them to find out how far apart they are.
    if items.len() >= LONG && bits(spread(items.iter().step_by(items.len() / 64))?) <= 22 {
        let (least, most) = spread(items.iter())?;
        if bits((least, most)) <= 22 {
            return Some(Value::list(by_digits(items, least, bits((least, most)))));
        }
    }
    let mut ints = Vec::with_capacity(items.len());
    for item in items.iter() {
        ints.push(int(item)?);
    }
    ints.sort_unstable();
    Some(Value::list(ints.into_iter().map(Value::Int).collect()))
}

/// Sorts whole numbers that are less than 2^`bits` above `least`, with `bits` from 1 to 22, without comparing them. What each number
/// is above `least` is cut into one or two digits of at most 11 bits. Each pass puts the numbers in the order of one digit, the lower
/// digit first, and leaves numbers with the same digit in the order they had, so after the last pass they are in order. The work
/// grows with the length of the list and not with its logarithm too. The numbers are moved as 4 bytes each, in memory that is small
/// enough to stay close to the processor; with a third digit that is no longer faster than to compare.
fn by_digits(items: &[Value], least: i64, bits: u32) -> Vec<Value> {
    const DIGITS: usize = 1 << 11;
    let passes = bits.div_ceil(11) as usize;
    let width = bits.div_ceil(passes as u32);
    let above = |item: &Value| if let Value::Int(x) = item { x.wrapping_sub(least) as u32 } else { 0 };
    let digit = |above: u32, pass: usize| (above >> (pass as u32 * width)) as usize % (1 << width) % DIGITS;
    // How many numbers have each digit, and from that the place of the first of them.
    let mut places = [[0u32; DIGITS]; 2];
    for item in items {
        let above = above(item);
        for (pass, places) in places.iter_mut().enumerate().take(passes) {
            places[digit(above, pass)] += 1;
        }
    }
    for places in &mut places {
        let mut place = 0;
        for count in places.iter_mut() {
            (*count, place) = (place, place + *count);
        }
    }
    let (mut order, mut next) = (vec![], vec![0; items.len()]);
    for (pass, places) in places.iter_mut().enumerate().take(passes) {
        let mut put = |above: u32| {
            let place = &mut places[digit(above, pass)];
            next[*place as usize] = above;
            *place += 1;
        };
        match pass {
            0 => items.iter().for_each(|item| put(above(item))),
            _ => order.iter().for_each(|above| put(*above)),
        }
        std::mem::swap(&mut order, &mut next);
        if pass + 1 < passes {
            next = vec![0; items.len()];
        }
    }
    order.into_iter().map(|above| Value::Int(least.wrapping_add(i64::from(above)))).collect()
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
    // The hash of maps: it starts at random as the one of the standard library does, and is several times faster for short values.
    let state = Map::<()>::default().hasher().clone();
    let hash = |v: &Value| {
        let mut hasher = state.build_hasher();
        feed(v, &mut hasher, &state);
        hasher.finish()
    };
    // The set begins small: a long list with few different values never touches a table for all of them.
    let mut seen = HashSet::with_capacity_and_hasher(items.len().min(1 << 14), state.clone());
    let mut out = vec![];
    for v in items {
        // NaN is not equal to itself, so there is nothing to look up.
        if matches!(v, Value::Float(x) if x.is_nan()) || seen.insert(Hashed(v, hash(v))) {
            out.push(v.clone());
        }
    }
    Value::list(out)
}

/// Equal values give the same hash.
fn feed(value: &Value, h: &mut impl Hasher, state: &impl BuildHasher) {
    match value {
        Value::Bool(x) => (1u8, x).hash(h),
        Value::Int(x) => (2u8, x).hash(h),
        // As the Int that it equals. That covers -0.0 too.
        Value::Float(x) => match whole(*x) {
            Some(x) => (2u8, x).hash(h),
            None => (3u8, x.to_bits()).hash(h),
        },
        Value::Str(x) => {
            clock::bytes(x.len());
            (4u8, x).hash(h)
        }
        Value::Bytes(x) => {
            clock::bytes(x.len());
            (5u8, x).hash(h)
        }
        Value::Range(a, b) => (6u8, a, b).hash(h),
        Value::Ptr(x) => (14u8, x).hash(h),
        Value::Open(_, x) => (15u8, x).hash(h),
        Value::Data(_, x) => (16u8, Arc::as_ptr(x).cast::<()>()).hash(h),
        Value::List(items) | Value::Tuple(items) => {
            clock::values(items.len());
            (7u8, items.len()).hash(h);
            items.iter().for_each(|v| feed(v, h, state));
        }
        Value::Record(r) => {
            clock::values(r.fields.len());
            r.fields.iter().for_each(|v| feed(v, h, state))
        }
        Value::Enum(e) => {
            clock::values(e.args.len());
            (8u8, e.variant).hash(h);
            e.args.iter().for_each(|v| feed(v, h, state));
        }
        Value::Some(v) => {
            9u8.hash(h);
            feed(v, h, state);
        }
        Value::Ok(v) => {
            10u8.hash(h);
            feed(v, h, state);
        }
        Value::Err(v) => {
            11u8.hash(h);
            feed(v, h, state);
        }
        // Maps are equal in any order.
        Value::Map(map) => {
            clock::values(map.len());
            let sum = map.iter().fold(0u64, |sum, (k, v)| {
                let mut entry = state.build_hasher();
                k.hash(&mut entry);
                feed(v, &mut entry, state);
                sum.wrapping_add(entry.finish())
            });
            (12u8, sum).hash(h);
        }
        Value::Unit | Value::None | Value::Null | Value::Func(_) => 13u8.hash(h),
    }
}

fn join(items: &[Value], between: &str) -> Res {
    let mut bytes = between.len().saturating_mul(items.len().saturating_sub(1));
    for i in 0..items.len() {
        bytes = bytes.saturating_add(string(items, i)?.len());
    }
    room(bytes)?;
    // One text alone is the answer itself.
    if let [Value::Str(only)] = items {
        return Ok(Value::Str(only.clone()));
    }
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
