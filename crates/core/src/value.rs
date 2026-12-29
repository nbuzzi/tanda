//! Values while a program runs. A copy is cheap, and a change never shows in another copy.
use crate::clock;
use crate::open::Kind;
use crate::types::EnumType;
use indexmap::IndexMap;
use std::any::Any;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A map keeps the order in which its keys came. Its hash is faster than the one of std and starts at random too.
pub type Map<V = Value> = IndexMap<Key, V, foldhash::fast::RandomState>;

/// Json data has at most this many lists and maps inside of each other, an empty one too. Whoever makes data keeps to it: what goes through
/// data calls itself for each level, so deeper data could not even be freed on the stack that is promised.
pub const MAX_LEVELS: usize = 256;

/// What everybody says who refuses deeper data.
pub fn too_deep() -> String {
    format!("data nested deeper than {MAX_LEVELS} levels")
}

/// Whether every list and map in it, at any depth, has at most `most` values. Adds to `cost` the work of looking.
pub fn keeps_to(most: usize, value: &Value, cost: &mut usize) -> bool {
    let mut left = vec![value];
    let mut looked = 0;
    let mut fits = true;
    while let Some(value) = left.pop() {
        // Numbers and texts have nothing inside, so they do not wait here.
        let compound = |v: &&Value| {
            use Value::*;
            matches!(v, List(_) | Map(_) | Record(_) | Tuple(_) | Enum(_) | Some(_) | Ok(_) | Err(_))
        };
        match value {
            Value::List(items) => {
                (fits, looked) = (items.len() <= most, looked + items.len().min(most));
                left.extend(items.iter().take(most).filter(compound));
            }
            Value::Map(map) => {
                (fits, looked) = (map.len() <= most, looked + map.len().min(most));
                left.extend(map.values().take(most).filter(compound));
            }
            Value::Record(record) => left.extend(record.fields.iter().filter(compound)),
            Value::Tuple(items) => left.extend(items.iter().filter(compound)),
            Value::Enum(of) => left.extend(of.args.iter().filter(compound)),
            Value::Some(v) | Value::Ok(v) | Value::Err(v) => left.extend([&**v]),
            _ => {}
        }
        if !fits {
            break;
        }
        looked += 1;
    }
    *cost += looked / 32;
    fits
}

/// What is known already about the parts of a value that are there more than once. `[x, x]` inside of itself again and again is small in memory
/// and endless for whoever looks at each part of it.
pub type Seen<T> = HashMap<*const (), T, foldhash::fast::RandomState>;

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
    /// Refers to something that the host keeps, by its number in `open::Table`
    Open(Kind, u64),
    /// What only the host can look into. Its kind is one of those of `open::KINDS` that are data.
    Data(Kind, Arc<Blob>),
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

/// See `Value::Data`.
pub struct Blob {
    pub inside: Box<dyn Any + Send + Sync>,
    /// What it takes in memory. The builtin that made it costs the weight of this.
    pub bytes: usize,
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
    /// The address of what this value shares with others. None when nobody else has it, and for what holds no other values.
    pub fn shared(&self) -> Option<*const ()> {
        fn address<T>(part: &Arc<T>) -> Option<*const ()> {
            (Arc::strong_count(part) > 1).then(|| Arc::as_ptr(part).cast())
        }
        match self {
            Value::List(x) | Value::Tuple(x) => address(x),
            Value::Map(x) => address(x),
            Value::Record(x) => address(x),
            Value::Enum(x) => address(x),
            Value::Some(x) | Value::Ok(x) | Value::Err(x) => address(x),
            _ => None,
        }
    }
    /// The order that `sort`, `min`, `max` and their relatives use, in which any two values have a place. The checker makes sure that both
    /// have the same type.
    pub fn order(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Float(a), Value::Float(b)) => order_floats(*a, *b),
            (Value::Str(a), Value::Str(b)) => {
                clock::bytes(a.len().min(b.len()));
                a.cmp(b)
            }
            (Value::Bytes(a), Value::Bytes(b)) => {
                clock::bytes(a.len().min(b.len()));
                a.cmp(b)
            }
            (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => orders(a, b),
            (Value::Record(a), Value::Record(b)) => orders(&a.fields, &b.fields),
            (Value::Enum(a), Value::Enum(b)) => a.variant.cmp(&b.variant).then_with(|| orders(&a.args, &b.args)),
            (Value::None, Value::Some(_)) => Ordering::Less,
            (Value::Some(_), Value::None) => Ordering::Greater,
            (Value::Some(a), Value::Some(b)) => a.order(b),
            _ => Ordering::Equal,
        }
    }

    /// What `<` and its relatives use, while a program runs and in constants. It follows IEEE inside of lists and tuples too: a Float that is
    /// not a number has no order, so every comparison with it is false, and -0.0 equals 0.0.
    pub fn compare(&self, other: &Value) -> Option<Ordering> {
        match (self, other) {
            (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
            (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
                clock::values(a.len().min(b.len()));
                for (a, b) in a.iter().zip(b.iter()) {
                    match a.compare(b) {
                        Some(Ordering::Equal) => {}
                        other => return other,
                    }
                }
                Some(a.len().cmp(&b.len()))
            }
            _ => Some(self.order(other)),
        }
    }
}

/// NaN comes after every other Float, and all NaN are equal here. Their sign counts for nothing, because processors choose it: `0.0 / 0.0`
/// has another one on x86-64 than on arm64. -0.0 comes before 0.0.
fn order_floats(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (false, false) => a.total_cmp(&b),
        (a, b) => a.cmp(&b),
    }
}

fn orders(a: &[Value], b: &[Value]) -> Ordering {
    clock::values(a.len().min(b.len()));
    a.iter().zip(b).map(|(x, y)| x.order(y)).find(|o| o.is_ne()).unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// Measures values, and looks at each part once.
#[derive(Default)]
pub struct Measure {
    known: Seen<Size>,
    /// The values that were looked at
    pub looked: usize,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Size {
    /// How many values that hold others are inside of each other, an empty one too. A text has none.
    pub levels: usize,
    /// All values in it, counted as often as they are there
    pub values: usize,
}

impl Measure {
    /// None when it has more levels than `most`. Goes no deeper than that.
    pub fn of(&mut self, value: &Value, most: usize) -> Option<Size> {
        let (items, one): (&[Value], Option<&Value>) = match value {
            Value::List(items) | Value::Tuple(items) => (items, None),
            Value::Map(_) => (&[], None),
            Value::Record(r) => (&r.fields, None),
            Value::Enum(e) => (&e.args, None),
            Value::Some(v) | Value::Ok(v) | Value::Err(v) => (&[], Some(v)),
            _ => return Some(Size { levels: 0, values: 1 }),
        };
        let left = most.checked_sub(1)?;
        let shared = value.shared();
        if let Some(size) = shared.and_then(|at| self.known.get(&at)) {
            return Some(*size).filter(|size| size.levels <= most);
        }
        let mut whole = Size { levels: 0, values: 1 };
        let mut add = |me: &mut Self, part: &Value| -> Option<()> {
            let size = me.of(part, left)?;
            whole = Size { levels: whole.levels.max(size.levels), values: whole.values.saturating_add(size.values) };
            Some(())
        };
        self.looked += items.len();
        items.iter().chain(one).try_for_each(|part| add(self, part))?;
        if let Value::Map(map) = value {
            self.looked += map.len();
            map.values().try_for_each(|part| add(self, part))?;
        }
        whole.levels += 1;
        if let Some(at) = shared {
            self.known.insert(at, whole);
        }
        Some(whole)
    }
}

/// Different kinds are never equal: `1` is not `"1"`, and null is not `"null"`. Functions are never equal. Only `1` and `1.0` are, which
/// the checker keeps apart except in Json data, where both are the same number.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        use Value::*;
        // Those of another length are different at once.
        let bytes = |a: usize, b: usize| {
            a == b && {
                clock::bytes(a);
                true
            }
        };
        let values = |a: usize, b: usize| {
            a == b && {
                clock::values(a);
                true
            }
        };
        match (self, other) {
            (Unit, Unit) | (None, None) | (Null, Null) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Float(a), Float(b)) => a == b,
            (Int(a), Float(b)) | (Float(b), Int(a)) => whole(*b) == Option::Some(*a),
            (Str(a), Str(b)) => bytes(a.len(), b.len()) && a == b,
            (Bytes(a), Bytes(b)) => bytes(a.len(), b.len()) && a == b,
            (Ptr(a), Ptr(b)) => a == b,
            (Open(_, a), Open(_, b)) => a == b,
            (Data(_, a), Data(_, b)) => Arc::ptr_eq(a, b),
            (Range(a, b), Range(c, d)) => (a, b) == (c, d),
            (List(a), List(b)) | (Tuple(a), Tuple(b)) => values(a.len(), b.len()) && a == b,
            (Map(a), Map(b)) => values(a.len(), b.len()) && a == b,
            (Record(a), Record(b)) => values(a.fields.len(), b.fields.len()) && a.names == b.names && a.fields == b.fields,
            (Enum(a), Enum(b)) => {
                values(a.args.len(), b.args.len()) && a.of.name == b.of.name && a.variant == b.variant && a.args == b.args
            }
            (Some(a), Some(b)) | (Ok(a), Ok(b)) | (Err(a), Err(b)) => a == b,
            _ => false,
        }
    }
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
                Value::Str(s) => {
                    clock::bytes(s.len());
                    (2u8, s).hash(state)
                }
                Value::Tuple(items) => {
                    (3u8, items.len()).hash(state);
                    items.iter().for_each(|item| feed(item, state));
                }
                _ => 4u8.hash(state),
            }
        }
        feed(&self.0, state)
    }
}

/// For messages and tests. What a program shows is written by the output part of the command.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Unit => write!(f, "()"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{x:?}"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Bytes(b) => write!(f, "<{} bytes>", b.len()),
            Value::Ptr(0) => write!(f, "<null ptr>"),
            Value::Ptr(_) => write!(f, "<ptr>"),
            Value::Open(kind, _) | Value::Data(kind, _) => write!(f, "<{}>", kind.name()),
            Value::Range(a, b) => write!(f, "{a}..{b}"),
            Value::List(items) => f.debug_list().entries(items.iter()).finish(),
            Value::Map(map) => f.debug_map().entries(map.iter().map(|(k, v)| (&k.0, v))).finish(),
            Value::Tuple(items) => {
                let mut t = f.debug_tuple("");
                items.iter().for_each(|item| {
                    t.field(item);
                });
                t.finish()
            }
            Value::Record(r) => {
                let mut s = f.debug_struct(r.name.as_deref().unwrap_or(""));
                for (name, value) in r.names.iter().zip(&r.fields) {
                    s.field(name, value);
                }
                s.finish()
            }
            Value::Enum(e) => {
                let mut t = f.debug_tuple(&format!("{}::{}", e.of.name, e.of.variants[e.variant as usize].0));
                e.args.iter().for_each(|arg| {
                    t.field(arg);
                });
                t.finish()
            }
            Value::None => write!(f, "None"),
            Value::Some(v) => write!(f, "Some({v:?})"),
            Value::Ok(v) => write!(f, "Ok({v:?})"),
            Value::Err(v) => write!(f, "Err({v:?})"),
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
    fn parts_that_are_shared_are_measured_once() {
        let of = |value: &Value| Measure::default().of(value, 100);
        assert_eq!(of(&Value::Int(1)), Some(Size { levels: 0, values: 1 }));
        assert_eq!(of(&Value::list(vec![])), Some(Size { levels: 1, values: 1 }));
        let twice = (0..100).fold(Value::Int(1), |v, _| Value::list(vec![v.clone(), v]));
        assert_eq!(of(&twice), Some(Size { levels: 100, values: usize::MAX }));
        assert_eq!(of(&Value::some(twice)), None);
        // The deep place comes first, and then the same part where it is not deep.
        let part = Value::list(vec![Value::Int(1)]);
        let both = Value::list(vec![Value::list(vec![part.clone()]), part]);
        assert_eq!((of(&both), Measure::default().of(&both, 2)), (Some(Size { levels: 3, values: 6 }), None));
    }

    #[test]
    fn big_numbers_keep_their_value() {
        assert_eq!(Value::Int(9007199254740993).order(&Value::Int(9007199254740992)), Ordering::Greater);
    }

    #[test]
    fn nan_is_the_last_float_in_the_order() {
        let nans = [0x7FF8000000000000, 0xFFF8000000000000, 0x7FF0000000000001, 0xFFFFFFFFFFFFFFFF].map(f64::from_bits);
        let list = |x: f64| Value::list(vec![Value::Float(x), Value::Int(1)]);
        let record = |x: f64| {
            let names = [Arc::from("a"), Arc::from("b")].into();
            Value::Record(Arc::new(Record { name: None, names, fields: vec![Value::some(Value::Float(x)), Value::Int(1)] }))
        };
        for nan in nans {
            for other in [f64::NEG_INFINITY, -1.0, -0.0, 0.0, 1.0, f64::INFINITY] {
                assert_eq!(Value::Float(nan).order(&Value::Float(other)), Ordering::Greater);
                assert_eq!(Value::Float(other).order(&Value::Float(nan)), Ordering::Less);
                assert_eq!(list(nan).order(&list(other)), Ordering::Greater);
                assert_eq!(record(other).order(&record(nan)), Ordering::Less);
            }
            for same in nans {
                assert_eq!(Value::Float(nan).order(&Value::Float(same)), Ordering::Equal);
                assert_eq!(record(nan).order(&record(same)), Ordering::Equal);
                // Then the next item decides.
                let pair = |x: f64, n: i64| Value::Tuple(Arc::new(vec![Value::Float(x), Value::Int(n)]));
                assert_eq!(pair(nan, 1).order(&pair(same, 2)), Ordering::Less);
            }
        }
        assert_eq!(Value::Float(-0.0).order(&Value::Float(0.0)), Ordering::Less);
    }
}
