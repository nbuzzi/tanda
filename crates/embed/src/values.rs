//! Does a value from outside fit a type? The checker answers this for everything inside of a program.
use std::collections::HashMap;
use std::sync::Arc;
use tanda_core::types::{EnumType, Shape};
use tanda_core::value::Key;
use tanda_core::{Error, Type, Value};
use tanda_vm::Limits;

/// Levels of Json data, as for data that a program makes
const MAX_NESTED: usize = 256;

/// The structs and enums in the signatures of a program
pub struct Names {
    pub records: HashMap<String, Struct>,
    pub enums: HashMap<String, Arc<EnumType>>,
}

/// `names` is what every value of it shares.
pub struct Struct {
    pub shape: Arc<Shape>,
    pub names: Arc<[Arc<str>]>,
}

impl Names {
    /// Takes in what this type is made of. True when a function is part of it. `seen` has the answer for each struct and enum, because one
    /// that is there many times inside of others would take very long.
    pub fn learn(&mut self, ty: &Type, seen: &mut HashMap<*const (), bool>) -> bool {
        let (place, name) = match ty {
            Type::List(a) | Type::Option(a) => return self.all([&**a], seen),
            Type::Map(a, b) | Type::Result(a, b) => return self.all([&**a, &**b], seen),
            Type::Tuple(items) => return self.all(items, seen),
            Type::Fn(..) => return true,
            Type::Record(shape) => (Arc::as_ptr(shape).cast(), shape.name.as_ref()),
            Type::Enum(of) => (Arc::as_ptr(of).cast(), Some(&of.name)),
            _ => return false,
        };
        if let Some(found) = seen.get(&place) {
            return *found;
        }
        let found = match ty {
            Type::Record(shape) => self.all(shape.fields.iter().map(|(_, ty)| ty), seen),
            Type::Enum(of) => self.all(of.variants.iter().flat_map(|(_, types)| types), seen),
            _ => false,
        };
        seen.insert(place, found);
        match (ty, name) {
            (Type::Record(shape), Some(name)) => {
                let names = shape.fields.iter().map(|(name, _)| name.clone()).collect();
                self.records.insert(name.to_string(), Struct { shape: shape.clone(), names });
            }
            (Type::Enum(of), Some(name)) => drop(self.enums.insert(name.to_string(), of.clone())),
            _ => {}
        }
        found
    }

    /// All of them have to be learned, so this does not stop at the first function.
    fn all<'t>(&mut self, types: impl IntoIterator<Item = &'t Type>, seen: &mut HashMap<*const (), bool>) -> bool {
        types.into_iter().fold(false, |found, ty| self.learn(ty, seen) | found)
    }
}

/// What does not fit, and where: `[3].size`
pub struct Wrong {
    code: &'static str,
    path: String,
    msg: String,
}

impl Wrong {
    fn new(expected: &impl std::fmt::Display, found: &Value) -> Wrong {
        Wrong { code: "R004", path: String::new(), msg: format!("expected {expected}, found {}", kind(found)) }
    }
    fn limit(msg: String) -> Wrong {
        Wrong { code: "R009", path: String::new(), msg }
    }
    fn inside(mut self, step: String) -> Wrong {
        self.path.insert_str(0, &step);
        self
    }
    pub fn error(self, what: &str) -> Error {
        let Wrong { code, path, msg } = self;
        let path = path.strip_prefix('.').unwrap_or(&path);
        Error::new(code, if path.is_empty() { format!("{what}: {msg}") } else { format!("{what}: {path}: {msg}") })
    }
}

/// Goes as deep as the type, and through Json data as deep as it may be.
pub fn check(value: &Value, ty: &Type, limits: &Limits) -> Result<(), Wrong> {
    size(value, limits)?;
    let all = |values: &[Value], ty: &Type| {
        for (i, value) in values.iter().enumerate() {
            check(value, ty, limits).map_err(|wrong| wrong.inside(format!("[{i}]")))?;
        }
        Ok(())
    };
    let each = |values: &[Value], types: &[Type]| {
        for (i, (value, ty)) in values.iter().zip(types).enumerate() {
            check(value, ty, limits).map_err(|wrong| wrong.inside(format!(".{i}")))?;
        }
        Ok(())
    };
    match (value, ty) {
        (Value::Unit, Type::Unit)
        | (Value::Bool(_), Type::Bool)
        | (Value::Int(_), Type::Int)
        | (Value::Float(_), Type::Float)
        | (Value::Str(_), Type::Str)
        | (Value::Bytes(_), Type::Bytes)
        | (Value::Range(..), Type::Range)
        | (Value::None, Type::Option(_)) => Ok(()),
        // The host looks up what it refers to, and knows its own only.
        (Value::Open(kind, _) | Value::Data(kind, _), Type::Open(of)) if kind == of => Ok(()),
        (_, Type::Json) => json(value, limits, &mut Data::new()).map(drop),
        (Value::List(items), Type::List(ty)) => all(items, ty),
        (Value::Map(map), Type::Map(k, v)) => {
            for (key, value) in map.iter() {
                check(&key.0, k, limits).map_err(|wrong| wrong.inside(".key".into()))?;
                check(value, v, limits).map_err(|wrong| wrong.inside(at(key)))?;
            }
            Ok(())
        }
        (Value::Tuple(items), Type::Tuple(types)) if items.len() == types.len() => each(items, types),
        (Value::Record(r), Type::Record(shape)) => {
            let named = r.name.is_none() || shape.name.is_none() || r.name == shape.name;
            let same =
                r.names.len() == shape.fields.len() && r.names.iter().zip(&shape.fields).all(|(a, (b, _))| Arc::ptr_eq(a, b) || a == b);
            if !named || !same || r.fields.len() != r.names.len() {
                let fields: Vec<&str> = shape.fields.iter().map(|(name, _)| &**name).collect();
                let has: Vec<&str> = r.names.iter().map(|name| &**name).collect();
                let msg = format!("expected {ty} with the fields {}, in this order, found {}", fields.join(", "), has.join(", "));
                return Err(Wrong { code: "R004", path: String::new(), msg });
            }
            for (value, (name, ty)) in r.fields.iter().zip(&shape.fields) {
                check(value, ty, limits).map_err(|wrong| wrong.inside(format!(".{name}")))?;
            }
            Ok(())
        }
        (Value::Enum(e), Type::Enum(of)) if Arc::ptr_eq(&e.of, of) || e.of == *of => match of.variants.get(e.variant as usize) {
            Some((_, types)) if types.len() == e.args.len() => each(&e.args, types),
            Some((name, types)) => {
                let msg = format!("{}::{name} holds {} values, found {}", of.name, types.len(), e.args.len());
                Err(Wrong { code: "R004", path: String::new(), msg })
            }
            None => Err(Wrong::new(ty, value)),
        },
        (Value::Some(v), Type::Option(ty)) | (Value::Ok(v), Type::Result(ty, _)) | (Value::Err(v), Type::Result(_, ty)) => {
            check(v, ty, limits)
        }
        _ => Err(Wrong::new(ty, value)),
    }
}

fn at(key: &Key) -> String {
    match &key.0 {
        // It may be long.
        Value::Str(text) => format!("[{:?}]", text.chars().take(40).collect::<String>()),
        key => format!("[{key:?}]"),
    }
}

fn size(value: &Value, limits: &Limits) -> Result<(), Wrong> {
    let (items, bytes) = match value {
        Value::List(items) => (items.len(), 0),
        Value::Map(map) => (map.len(), 0),
        Value::Str(text) => (0, text.len()),
        Value::Bytes(data) => (0, data.len()),
        _ => return Ok(()),
    };
    if items > limits.items {
        return Err(Wrong::limit(format!("a list of more than {} values", limits.items)));
    }
    if bytes > limits.bytes {
        return Err(Wrong::limit(format!("a text of more than {} bytes", limits.bytes)));
    }
    Ok(())
}

struct Data {
    left: usize,
    /// Levels of the parts that are there more than once, which are looked at once
    known: HashMap<*const (), usize>,
}

impl Data {
    fn new() -> Data {
        Data { left: MAX_NESTED, known: HashMap::new() }
    }
}

/// Is it Json data that a program could have? Gives its levels.
fn json(value: &Value, limits: &Limits, data: &mut Data) -> Result<usize, Wrong> {
    size(value, limits)?;
    let deep = || Wrong::limit(format!("data nested more than {MAX_NESTED} levels"));
    let (place, shared) = match value {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_) => return Ok(0),
        Value::Float(x) if x.is_finite() => return Ok(0),
        Value::Float(x) => return Err(Wrong { code: "R004", path: String::new(), msg: format!("{x} is no number for Json") }),
        Value::List(items) => (Arc::as_ptr(items).cast(), Arc::strong_count(items) > 1),
        Value::Map(map) => (Arc::as_ptr(map).cast(), Arc::strong_count(map) > 1),
        _ => return Err(Wrong::new(&"Json", value)),
    };
    if let Some(levels) = data.known.get(&place).filter(|_| shared) {
        return if *levels > data.left { Err(deep()) } else { Ok(*levels) };
    }
    data.left = data.left.checked_sub(1).ok_or_else(deep)?;
    let mut most = 0;
    match value {
        Value::List(items) => {
            for (i, item) in items.iter().enumerate() {
                most = most.max(json(item, limits, data).map_err(|wrong| wrong.inside(format!("[{i}]")))?);
            }
        }
        Value::Map(map) => {
            for (key, item) in map.iter() {
                let Value::Str(name) = &key.0 else { return Err(Wrong::new(&"a name", &key.0)) };
                size(&key.0, limits)?;
                most = most.max(json(item, limits, data).map_err(|wrong| wrong.inside(at(&Key(Value::Str(name.clone())))))?);
            }
        }
        _ => {}
    }
    data.left += 1;
    if shared {
        data.known.insert(place, most + 1);
    }
    Ok(most + 1)
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Unit => "()",
        Value::Bool(_) => "Bool",
        Value::Int(_) => "Int",
        Value::Float(_) => "Float",
        Value::Str(_) => "Str",
        Value::Bytes(_) => "Bytes",
        Value::Ptr(_) => "a Ptr",
        Value::Open(kind, _) | Value::Data(kind, _) => kind.name(),
        Value::Range(..) => "a range",
        Value::List(_) => "a list",
        Value::Map(_) => "a map",
        Value::Tuple(items) if items.len() == 1 => "a tuple of 1",
        Value::Tuple(_) => "a tuple",
        Value::Record(_) => "a record",
        Value::Enum(_) => "an enum",
        Value::None => "None",
        Value::Some(_) => "Some",
        Value::Ok(_) => "Ok",
        Value::Err(_) => "Err",
        Value::Null => "null",
        Value::Func(_) => "a function",
    }
}
