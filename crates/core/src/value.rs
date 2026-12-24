//! Values while a program runs. A copy is cheap, and a change never shows in another copy.
use crate::types::EnumType;
use crate::work::{read, went};
use indexmap::IndexMap;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A map keeps the order in which its keys came. Its hash is faster than the one of std and starts at random too.
pub type Map<V = Value> = IndexMap<Key, V, foldhash::fast::RandomState>;

#[derive(Clone)]
pub enum Value {
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Arc<str>),
    Bytes(Arc<Vec<u8>>),
    /// An address of a library. 0 is null.
    Ptr(u64),
    /// From, and up to but not including
    Range(i64, i64),
    List(Arc<Vec<Value>>),
    /// Keeps the order in which keys were added.
    Map(Arc<Map>),
    Tuple(Arc<Vec<Value>>),
    Record(Arc<Record>),
    Enum(Arc<EnumValue>),
    None,
    Some(Arc<Value>),
    Ok(Arc<Value>),
    Err(Arc<Value>),
    /// The empty value of JSON. It is not `None`: only data of type Json contains it.
    Null,
    /// A closure or a function used as a value. What is inside belongs to the machine that runs it.
    Func(Arc<dyn Any + Send + Sync>),
}

/// Fields in the order of the type. `names` is shared by all records of one type.
#[derive(Clone)]
pub struct Record {
    pub name: Option<Arc<str>>,
    pub names: Arc<[Arc<str>]>,
    pub fields: Vec<Value>,
}

#[derive(Clone)]
pub struct EnumValue {
    pub of: Arc<EnumType>,
    pub variant: u32,
    pub args: Vec<Value>,
}

/// A value used as a key of a map. The checker only lets Bool, Int, Str and tuples of these be keys.
#[derive(Clone, Debug)]
pub struct Key(pub Value);

impl Value {
    pub fn str(text: impl AsRef<str>) -> Value {
        Value::Str(Arc::from(text.as_ref()))
    }
    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Arc::new(items))
    }
    pub fn some(value: Value) -> Value {
        Value::Some(Arc::new(value))
    }
    pub fn option(value: Option<Value>) -> Value {
        value.map_or(Value::None, Value::some)
    }
    /// The order that `sort` uses. The checker makes sure that both have the same type; floats use the total order. It means nothing when
    /// `work::over`.
    pub fn order(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
            (Value::Str(a), Value::Str(b)) => text_order(a, b),
            (Value::Bytes(a), Value::Bytes(b)) if read(a.len().min(b.len())) => a.cmp(b),
            (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => orders(a, b),
            (Value::Record(a), Value::Record(b)) => orders(&a.fields, &b.fields),
            (Value::Enum(a), Value::Enum(b)) => a.variant.cmp(&b.variant).then_with(|| orders(&a.args, &b.args)),
            (Value::None, Value::Some(_)) => Ordering::Less,
            (Value::Some(_), Value::None) => Ordering::Greater,
            (Value::Some(a), Value::Some(b)) => a.order(b),
            _ => Ordering::Equal,
        }
    }
}

/// Equal when there is no time to compare long ones.
pub fn text_order(a: &str, b: &str) -> Ordering {
    if read(a.len().min(b.len())) {
        a.cmp(b)
    } else {
        Ordering::Equal
    }
}

fn same_text(a: &str, b: &str) -> bool {
    a.len() == b.len() && read(a.len()) && a == b
}

fn orders(a: &[Value], b: &[Value]) -> Ordering {
    if !went(1 + a.len().min(b.len())) {
        return Ordering::Equal;
    }
    a.iter().zip(b).map(|(x, y)| x.order(y)).find(|o| o.is_ne()).unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// Structs and enums may contain themselves, so a value can be as deep as the memory allows, and nothing that goes through one may call
/// itself for each level. This many levels are done with calls, which is faster, and the rest with a list of what is left.
const CALLS: u32 = 32;

/// Different kinds are never equal: `1` is not `"1"`, and null is not `"null"`. Functions are never equal. Only `1` and `1.0` are, which
/// the checker keeps apart except in Json data, where both are the same number. The answer means nothing when `work::over`.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => return a == b,
            (Value::Str(a), Value::Str(b)) => return same_text(a, b),
            _ => {}
        }
        equal(self, other, &mut Left::default())
    }
}

fn equal<'a>(a: &'a Value, b: &'a Value, left: &mut Left<'a>) -> bool {
    if !same(a, b, CALLS, left) {
        return false;
    }
    while let Some((a, b)) = left.pairs.pop() {
        if !same(a, b, CALLS, left) {
            return false;
        }
    }
    true
}

/// What a comparison has still to do.
#[derive(Default)]
struct Left<'a> {
    pairs: Vec<(&'a Value, &'a Value)>,
    count: usize,
    /// When there are many: where each part that others share lies, and the one that stands for its group. Two parts that met are in one
    /// group, because if they differ the comparison is over. So two of one group are equal, or they are being compared. Without this a
    /// part that is there twice in each level of a value would be compared twice as often with each of them. Remembering the pairs is not
    /// enough: a few thousand parts on each side can meet in all combinations. This never has more entries than there are parts in memory.
    groups: HashMap<usize, usize, foldhash::fast::RandomState>,
}

impl Left<'_> {
    /// Do these two have to be compared, which have this many parts? Also false when the time is over.
    fn first<T>(&mut self, a: &Arc<T>, b: &Arc<T>, parts: usize) -> bool {
        const MANY: usize = 10_000;
        if !went(1 + parts) {
            return false;
        }
        self.count += 1;
        // Parts that only one other holds meet again only when those do, so remembering the ones that hold them is enough.
        if self.count <= MANY || Arc::strong_count(a) == 1 && Arc::strong_count(b) == 1 {
            return true;
        }
        let (a, b) = (Arc::as_ptr(a) as usize, Arc::as_ptr(b) as usize);
        if a == b {
            // What contains NaN or a function is not equal to itself. One that has met another is compared already.
            return self.groups.insert(a, a).is_none_or(|group| {
                self.groups.insert(a, group);
                false
            });
        }
        let (a, b) = (self.group(a), self.group(b));
        self.groups.insert(a, b);
        a != b
    }

    fn group(&mut self, mut at: usize) -> usize {
        loop {
            let next = *self.groups.entry(at).or_insert(at);
            if next == at {
                return at;
            }
            // Each look makes the way shorter for the next one.
            let after = self.groups.get(&next).copied().unwrap_or(next);
            self.groups.insert(at, after);
            at = after;
        }
    }
}

fn same<'a>(a: &'a Value, b: &'a Value, calls: u32, left: &mut Left<'a>) -> bool {
    use Value::*;
    let all = |a: &'a [Value], b: &'a [Value], left: &mut Left<'a>| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b, calls - 1, left))
    };
    match (a, b) {
        (Unit, Unit) | (None, None) | (Null, Null) => true,
        (Bool(a), Bool(b)) => a == b,
        (Int(a), Int(b)) => a == b,
        (Float(a), Float(b)) => a == b,
        (Int(a), Float(b)) | (Float(b), Int(a)) => whole(*b) == Option::Some(*a),
        (Str(a), Str(b)) => same_text(a, b),
        (Bytes(a), Bytes(b)) => a.len() == b.len() && read(a.len()) && a == b,
        (Ptr(a), Ptr(b)) => a == b,
        (Range(a, b), Range(c, d)) => (a, b) == (c, d),
        (List(_), List(_)) | (Tuple(_), Tuple(_)) | (Map(_), Map(_)) | (Record(_), Record(_)) | (Enum(_), Enum(_)) if calls == 0 => {
            left.pairs.push((a, b));
            true
        }
        (Some(_), Some(_)) | (Ok(_), Ok(_)) | (Err(_), Err(_)) if calls == 0 => {
            left.pairs.push((a, b));
            true
        }
        (List(a), List(b)) | (Tuple(a), Tuple(b)) => !left.first(a, b, a.len()) || all(a, b, left),
        (Map(a), Map(b)) => {
            !left.first(a, b, a.len())
                || a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|other| same(v, other, calls - 1, left)))
        }
        (Record(a), Record(b)) => !left.first(a, b, a.fields.len()) || a.names == b.names && all(&a.fields, &b.fields, left),
        (Enum(a), Enum(b)) => {
            !left.first(a, b, a.args.len()) || a.of.name == b.of.name && a.variant == b.variant && all(&a.args, &b.args, left)
        }
        (Some(a), Some(b)) | (Ok(a), Ok(b)) | (Err(a), Err(b)) => !left.first(a, b, 1) || same(a, b, calls - 1, left),
        _ => false,
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        release(&mut self.fields);
    }
}

impl Drop for EnumValue {
    fn drop(&mut self) {
        release(&mut self.args);
    }
}

/// Lets go of values that may be very deep. Whatever can hold a value that holds one of its own kind has to use this in its `Drop`:
/// records, enums, and the functions of the machine for what they captured.
pub fn release(values: &mut Vec<Value>) {
    thread_local! {
        static DEPTH: Cell<u32> = const { Cell::new(0) };
        static LATER: RefCell<Vec<Value>> = const { RefCell::new(vec![]) };
    }
    // Between two of these there can be as many levels as a type can be written with, so only a few are open at a time.
    const OPEN: u32 = 4;
    let holds = |value: &Value| {
        use Value::*;
        matches!(value, List(_) | Map(_) | Tuple(_) | Record(_) | Enum(_) | Some(_) | Ok(_) | Err(_) | Func(_))
    };
    if !values.iter().any(holds) {
        return;
    }
    // It has to end in any case, and the machine sees afterwards that it took long.
    went(1 + values.len());
    let depth = DEPTH.get();
    if depth >= OPEN {
        // While a thread ends this may be gone, and then they go the usual way.
        let _ = LATER.try_with(|later| later.borrow_mut().append(values));
        return;
    }
    DEPTH.set(depth + 1);
    values.clear();
    if depth == 0 {
        while let Ok(Some(value)) = LATER.try_with(|later| later.borrow_mut().pop()) {
            drop(value);
        }
    }
    DEPTH.set(depth);
}

/// The Int that is exactly this number.
pub fn whole(x: f64) -> Option<i64> {
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    (x.fract() == 0.0 && (-LIMIT..LIMIT).contains(&x)).then_some(x as i64)
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.0 == other.0
    }
}
impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        fn feed<H: Hasher>(value: &Value, state: &mut H) {
            match value {
                Value::Bool(b) => (0u8, b).hash(state),
                Value::Int(i) => (1u8, i).hash(state),
                Value::Str(s) if !read(s.len()) => {}
                Value::Str(s) => (2u8, s).hash(state),
                Value::Tuple(items) => {
                    went(1 + items.len());
                    (3u8, items.len()).hash(state);
                    items.iter().for_each(|item| feed(item, state));
                }
                _ => 4u8.hash(state),
            }
        }
        feed(&self.0, state)
    }
}

/// For messages and tests. What a program shows is written by the output part of the command. Below a depth that nobody reads, `...`
/// stands for the rest.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Shown(self, 100).fmt(f)
    }
}

/// A value, and how many levels of it are still written.
struct Shown<'a>(&'a Value, u32);

impl fmt::Debug for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Shown(value, levels) = *self;
        let Some(levels) = levels.checked_sub(1) else { return write!(f, "...") };
        let inner = |value| Shown(value, levels);
        match value {
            Value::Unit => write!(f, "()"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{x:?}"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Bytes(b) => write!(f, "<{} bytes>", b.len()),
            Value::Ptr(0) => write!(f, "<null ptr>"),
            Value::Ptr(_) => write!(f, "<ptr>"),
            Value::Range(a, b) => write!(f, "{a}..{b}"),
            Value::List(items) => f.debug_list().entries(items.iter().map(inner)).finish(),
            Value::Map(map) => f.debug_map().entries(map.iter().map(|(k, v)| (inner(&k.0), inner(v)))).finish(),
            Value::Tuple(items) => {
                let mut t = f.debug_tuple("");
                items.iter().for_each(|item| {
                    t.field(&inner(item));
                });
                t.finish()
            }
            Value::Record(r) => {
                let mut s = f.debug_struct(r.name.as_deref().unwrap_or(""));
                for (name, value) in r.names.iter().zip(&r.fields) {
                    s.field(name, &inner(value));
                }
                s.finish()
            }
            Value::Enum(e) => {
                let mut t = f.debug_tuple(&format!("{}::{}", e.of.name, e.of.variants[e.variant as usize].0));
                e.args.iter().for_each(|arg| {
                    t.field(&inner(arg));
                });
                t.finish()
            }
            Value::None => write!(f, "None"),
            Value::Some(v) => write!(f, "Some({:?})", inner(v)),
            Value::Ok(v) => write!(f, "Ok({:?})", inner(v)),
            Value::Err(v) => write!(f, "Err({:?})", inner(v)),
            Value::Null => write!(f, "null"),
            Value::Func(_) => write!(f, "<fn>"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_do_not_mix() {
        assert_ne!(Value::Int(1), Value::str("1"));
        assert_ne!(Value::Null, Value::str("null"));
        assert_ne!(Value::Null, Value::None);
        assert_eq!(Value::list(vec![Value::Int(1)]), Value::list(vec![Value::Int(1)]));
        assert!(std::mem::size_of::<Value>() <= 24);
        assert_eq!(Value::Int(5), Value::Float(5.0));
        assert_ne!(Value::Float(5.5), Value::Int(5));
        assert_ne!(Value::Int(9007199254740993), Value::Float(9007199254740992.0));
        assert_ne!(Value::Int(i64::MAX), Value::Float(9223372036854775808.0));
    }

    #[test]
    fn big_numbers_keep_their_value() {
        assert_eq!(Value::Int(9007199254740993).order(&Value::Int(9007199254740992)), Ordering::Greater);
    }

    fn node(next: Value, value: i64) -> Value {
        let names = Arc::from([Arc::from("next"), Arc::from("value")]);
        Value::Record(Arc::new(Record { name: Some("Item".into()), names, fields: vec![next, Value::Int(value)] }))
    }
    /// A chain of a million, built from its end. The first one has another number.
    fn chain(first: i64) -> Value {
        (0..1_000_000).fold(Value::None, |next, i| Value::some(node(next, if i == 0 { first } else { i })))
    }
    /// On less stack than any thread of a program has
    fn small<T: Send>(run: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|scope| {
            let builder = std::thread::Builder::new().stack_size(512 << 10);
            builder.spawn_scoped(scope, run).unwrap().join().unwrap()
        })
    }

    #[test]
    fn a_value_as_deep_as_the_memory_allows() {
        small(|| {
            let (a, b, other) = (chain(0), chain(0), chain(5));
            assert!(a == b);
            assert!(a != other);
            assert!(format!("{a:?}").contains("..."));
            let copy = a.clone();
            drop(a);
            assert!(copy == b);
        });
    }

    #[test]
    fn a_deep_value_of_each_kind_is_let_go() {
        let of = Arc::new(EnumType { name: "Tree".into(), variants: vec![("Node".into(), vec![])] });
        let tree = |args| Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: 0, args }));
        let wraps: Vec<Box<dyn Fn(Value) -> Value + Send + Sync>> = vec![
            Box::new(|v| tree(vec![Value::Int(1), v.clone(), v])),
            Box::new(|v| tree(vec![Value::list(vec![v, Value::Unit])])),
            Box::new(|v| tree(vec![Value::Map(Arc::new([(Key(Value::Int(1)), v)].into_iter().collect()))])),
            Box::new(|v| tree(vec![Value::Ok(Arc::new(Value::Tuple(Arc::new(vec![Value::Err(Arc::new(v))]))))])),
        ];
        for wrap in &wraps {
            small(|| {
                let build = || (0..300_000).fold(Value::None, |v, _| wrap(v));
                let (a, b) = (build(), build());
                assert!(a == b);
            });
        }
    }

    #[test]
    fn a_part_that_is_there_many_times_is_compared_once() {
        let build = |end: i64| (0..100).fold(Value::Int(end), |v, _| Value::list(vec![v.clone(), v]));
        assert!(build(1) == build(1));
        assert!(build(1) != build(2));
        // What is not equal to itself is not made equal by that.
        let odd = (0..100).fold(Value::Float(f64::NAN), |v, _| Value::list(vec![v.clone(), v]));
        assert!(odd != odd.clone());
    }

    /// 13 levels of lists of 4. In the one the first bit of a position leads to the next part, in the other the second bit. So the 8192 parts
    /// at the end of each meet in all combinations, 67 million, although there are only 16,383 on each side.
    #[test]
    fn parts_that_meet_in_all_combinations() {
        let build = |bit: usize, end: i64| {
            let last = (0..1 << 13).map(|i| Value::list(vec![Value::Int(if i == 0 { end } else { 1 })])).collect();
            let level = |below: Vec<Value>, k: u32| {
                let part = |i: usize| Value::list((0..4).map(|at| below[2 * i + (at >> bit & 1)].clone()).collect());
                (0..1 << k).map(part).collect()
            };
            (0..13).rev().fold(last, level).remove(0)
        };
        let (a, b) = (build(0, 1), build(1, 1));
        let mut left = Left::default();
        assert!(equal(&a, &b, &mut left));
        assert!(left.groups.len() <= 2 * 16_383, "{}", left.groups.len());
        assert!(a != build(1, 2) && build(0, 2) != b);
    }

    /// Its own parts are held by nobody else.
    #[test]
    fn a_large_part_that_is_there_many_times() {
        let large = || Value::list((0..5000).map(|i| Value::list(vec![Value::Int(i)])).collect());
        let often = |v: Value| Value::list((0..1_000_000).map(|_| v.clone()).collect());
        let (a, b) = (often(large()), often(large()));
        let mut left = Left::default();
        assert!(equal(&a, &b, &mut left));
        assert!(left.count < 1_100_000 && left.groups.len() <= 2, "{}", left.count);
    }

    #[test]
    fn a_comparison_stops_when_the_time_is_over() {
        let build = || Value::list((0..2000).map(|i| Value::list(vec![Value::Int(i)])).collect());
        let wide = || Value::list((0..100).map(|_| build()).collect());
        let (a, b) = (wide(), wide());
        let _watch = crate::work::watch(Some(std::time::Instant::now()));
        let mut left = Left::default();
        equal(&a, &b, &mut left);
        assert!(crate::work::over() && left.groups.len() < 100_000);
    }

    #[test]
    fn letting_go_works_in_many_threads() {
        let shared = chain(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let mine = shared.clone();
                scope.spawn(move || drop(mine));
            }
            drop(shared);
        });
    }
}
