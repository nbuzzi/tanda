//! Values while a program runs. A copy is cheap, and a change never shows in another copy.
use crate::types::EnumType;
use indexmap::IndexMap;
use std::any::Any;
use std::cmp::Ordering;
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
    /// The order that `sort` uses. The checker makes sure that both have the same type; floats use the total order.
    pub fn order(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
            (Value::Str(a), Value::Str(b)) => a.cmp(b),
            (Value::Bytes(a), Value::Bytes(b)) => a.cmp(b),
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

fn orders(a: &[Value], b: &[Value]) -> Ordering {
    a.iter().zip(b).map(|(x, y)| x.order(y)).find(|o| o.is_ne()).unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// Different kinds are never equal: `1` is not `"1"`, and null is not `"null"`. Functions are never equal. Only `1` and `1.0` are, which
/// the checker keeps apart except in Json data, where both are the same number.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        use Value::*;
        match (self, other) {
            (Unit, Unit) | (None, None) | (Null, Null) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Float(a), Float(b)) => a == b,
            (Int(a), Float(b)) | (Float(b), Int(a)) => whole(*b) == Option::Some(*a),
            (Str(a), Str(b)) => a == b,
            (Bytes(a), Bytes(b)) => a == b,
            (Range(a, b), Range(c, d)) => (a, b) == (c, d),
            (List(a), List(b)) | (Tuple(a), Tuple(b)) => a == b,
            (Map(a), Map(b)) => a == b,
            (Record(a), Record(b)) => a.names == b.names && a.fields == b.fields,
            (Enum(a), Enum(b)) => a.of.name == b.of.name && a.variant == b.variant && a.args == b.args,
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

/// Looks for a key without making one: `map.get(&Look(&value))`.
pub struct Look<'a>(pub &'a Value);

impl indexmap::Equivalent<Key> for Look<'_> {
    #[inline]
    fn equivalent(&self, key: &Key) -> bool {
        match (self.0, &key.0) {
            (Value::Str(a), Value::Str(b)) => a == b,
            (a, b) => a == b,
        }
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Look(&self.0).hash(state)
    }
}

impl Hash for Look<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        fn feed<H: Hasher>(value: &Value, state: &mut H) {
            match value {
                Value::Bool(b) => (0u8, b).hash(state),
                Value::Int(i) => (1u8, i).hash(state),
                // This byte marks the end, because no text has it. Without it ("a", "bc") and ("ab", "c") would be alike.
                Value::Str(s) => {
                    state.write(s.as_bytes());
                    state.write_u8(0xff);
                }
                Value::Tuple(items) => {
                    (3u8, items.len()).hash(state);
                    items.iter().for_each(|item| feed(item, state));
                }
                _ => 4u8.hash(state),
            }
        }
        feed(self.0, state)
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

    /// Everything that a key gives to be hashed, one byte after the other
    #[derive(Default)]
    struct Fed(Vec<u8>);
    impl Hasher for Fed {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend(bytes);
        }
        fn finish(&self) -> u64 {
            0
        }
    }

    /// Otherwise many keys that somebody chose could have one hash, whatever the hash is, and a map with them would be slow.
    #[test]
    fn keys_that_differ_are_hashed_differently() {
        let fed = |parts: &[&str]| {
            let mut state = Fed::default();
            Key(Value::Tuple(Arc::new(parts.iter().map(Value::str).collect()))).hash(&mut state);
            state.0
        };
        assert_ne!(fed(&["a", "bc"]), fed(&["ab", "c"]));
        assert_ne!(fed(&["", "\u{2}"]), fed(&["\u{2}", ""]));
        assert_ne!(fed(&["a\u{2}b", "c"]), fed(&["a", "b\u{2}c"]));
        let mut look = Fed::default();
        Look(&Value::str("a")).hash(&mut look);
        assert_eq!(look.0, b"a\xff");
    }

    #[test]
    fn big_numbers_keep_their_value() {
        assert_eq!(Value::Int(9007199254740993).order(&Value::Int(9007199254740992)), Ordering::Greater);
    }
}
