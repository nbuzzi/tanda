//! Does a value from outside fit a type? The checker answers this for everything inside of a program.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tanda_core::types::{Def, EnumType, Own, Shape, Types};
use tanda_core::value::{EnumValue, Key, Record};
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
    /// Takes in what these types are made of. True when a function is part of one of them.
    pub fn learn<'t>(&mut self, from: impl IntoIterator<Item = &'t Type>, types: &'t Types) -> bool {
        let (mut todo, mut seen, mut found): (Vec<&Type>, _, _) = (from.into_iter().collect(), HashSet::new(), false);
        while let Some(ty) = todo.pop() {
            match ty {
                Type::List(a) | Type::Option(a) => todo.push(a),
                Type::Map(a, b) | Type::Result(a, b) => todo.extend([&**a, &**b]),
                Type::Tuple(items) => todo.extend(items),
                Type::Fn(..) => found = true,
                Type::Record(shape) => {
                    self.shape(shape);
                    todo.extend(shape.fields.iter().map(|(_, ty)| ty));
                }
                Type::Own(own) if seen.insert(own.id) => {
                    match types.get(own) {
                        Def::Struct(shape) => self.shape(shape),
                        Def::Enum(of) => drop(self.enums.insert(of.name.to_string(), of.clone())),
                    }
                    todo.extend(types.get(own).parts());
                }
                _ => {}
            }
        }
        found
    }

    fn shape(&mut self, shape: &Arc<Shape>) {
        if let Some(name) = &shape.name {
            let names = shape.fields.iter().map(|(name, _)| name.clone()).collect();
            self.records.insert(name.to_string(), Struct { shape: shape.clone(), names });
        }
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

/// What a check knows, and what it has still to do. A struct or enum that can contain itself may be as deep as the memory allows, so
/// only some levels of it are done with calls.
struct Check<'a> {
    types: &'a Types,
    limits: &'a Limits,
    left: Vec<(&'a Value, &'a Own)>,
    /// Values that are there more than once, and are looked at once
    seen: HashSet<(*const (), u32)>,
    /// The parts that contain themselves are only looked at from outside.
    outside: bool,
}

const CALLS: usize = 8;

/// Does the whole value fit?
pub fn check(value: &Value, ty: &Type, types: &Types, limits: &Limits) -> Result<(), Wrong> {
    let mut check = Check { types, limits, left: vec![], seen: HashSet::new(), outside: false };
    check.fits(value, ty, CALLS)?;
    while let Some((value, own)) = check.left.pop() {
        // What is around it is not known any more.
        check.own(value, own, CALLS).map_err(|wrong| wrong.inside("...".into()))?;
    }
    Ok(())
}

/// The same for a value that is being built from parts that fit: when it goes into a program all of it is checked. So a tree that grows
/// by one value at a time does not take longer with each of them.
pub fn check_new(value: &Value, def: &Def, types: &Types, limits: &Limits) -> Result<(), Wrong> {
    let ty = def.open();
    let mut check = Check { types, limits, left: vec![], seen: HashSet::new(), outside: true };
    check.fits(value, &ty, CALLS)
}

impl<'a> Check<'a> {
    fn fits(&mut self, value: &'a Value, ty: &'a Type, calls: usize) -> Result<(), Wrong> {
        size(value, self.limits)?;
        match (value, ty) {
            (Value::Unit, Type::Unit)
            | (Value::Bool(_), Type::Bool)
            | (Value::Int(_), Type::Int)
            | (Value::Float(_), Type::Float)
            | (Value::Str(_), Type::Str)
            | (Value::Bytes(_), Type::Bytes)
            | (Value::Range(..), Type::Range)
            | (Value::None, Type::Option(_)) => Ok(()),
            (_, Type::Json) => json(value, self.limits, &mut Data::new()).map(drop),
            (Value::List(items), Type::List(ty)) => {
                for (i, value) in items.iter().enumerate() {
                    self.fits(value, ty, calls).map_err(|wrong| wrong.inside(format!("[{i}]")))?;
                }
                Ok(())
            }
            (Value::Map(map), Type::Map(k, v)) => {
                for (key, value) in map.iter() {
                    self.fits(&key.0, k, calls).map_err(|wrong| wrong.inside(".key".into()))?;
                    self.fits(value, v, calls).map_err(|wrong| wrong.inside(at(key)))?;
                }
                Ok(())
            }
            (Value::Tuple(items), Type::Tuple(types)) if items.len() == types.len() => self.each(items, types, calls),
            (Value::Record(r), Type::Record(shape)) => self.record(r, shape, calls),
            (Value::Enum(e), Type::Enum(of)) => self.variant(value, e, of, calls),
            (Value::Some(v), Type::Option(ty)) | (Value::Ok(v), Type::Result(ty, _)) | (Value::Err(v), Type::Result(_, ty)) => {
                self.fits(v, ty, calls)
            }
            (_, Type::Own(own)) if self.types.on_circle(own) => {
                if self.outside {
                    return self.kind(value, own);
                }
                let shared = match value {
                    Value::Record(r) if Arc::strong_count(r) > 1 => Arc::as_ptr(r).cast::<()>(),
                    Value::Enum(e) if Arc::strong_count(e) > 1 => Arc::as_ptr(e).cast::<()>(),
                    _ => std::ptr::null(),
                };
                if !shared.is_null() && !self.seen.insert((shared, own.id)) {
                    return Ok(());
                }
                match calls {
                    0 => self.left.push((value, own)),
                    _ => return self.own(value, own, calls - 1),
                }
                Ok(())
            }
            (_, Type::Own(own)) => self.own(value, own, calls),
            _ => Err(Wrong::new(ty, value)),
        }
    }

    fn own(&mut self, value: &'a Value, own: &'a Own, calls: usize) -> Result<(), Wrong> {
        match (value, self.types.get(own)) {
            (Value::Record(r), Def::Struct(shape)) => self.record(r, shape, calls),
            (Value::Enum(e), Def::Enum(of)) => self.variant(value, e, of, calls),
            _ => Err(Wrong::new(&own.name, value)),
        }
    }

    /// Only whether it is a value of this struct or enum.
    fn kind(&self, value: &Value, own: &Own) -> Result<(), Wrong> {
        match (value, self.types.get(own)) {
            (Value::Record(r), Def::Struct(shape)) => named(r, shape),
            (Value::Enum(e), Def::Enum(of)) if Arc::ptr_eq(&e.of, of) || e.of == *of => Ok(()),
            _ => Err(Wrong::new(&own.name, value)),
        }
    }

    fn each(&mut self, values: &'a [Value], types: &'a [Type], calls: usize) -> Result<(), Wrong> {
        for (i, (value, ty)) in values.iter().zip(types).enumerate() {
            self.fits(value, ty, calls).map_err(|wrong| wrong.inside(format!(".{i}")))?;
        }
        Ok(())
    }

    fn record(&mut self, r: &'a Record, shape: &'a Shape, calls: usize) -> Result<(), Wrong> {
        named(r, shape)?;
        for (value, (name, ty)) in r.fields.iter().zip(&shape.fields) {
            self.fits(value, ty, calls).map_err(|wrong| wrong.inside(format!(".{name}")))?;
        }
        Ok(())
    }

    fn variant(&mut self, value: &Value, e: &'a EnumValue, of: &'a Arc<EnumType>, calls: usize) -> Result<(), Wrong> {
        if !Arc::ptr_eq(&e.of, of) && e.of != *of {
            return Err(Wrong::new(&of.name, value));
        }
        match of.variants.get(e.variant as usize) {
            Some((_, types)) if types.len() == e.args.len() => self.each(&e.args, types, calls),
            Some((name, types)) => {
                let msg = format!("{}::{name} holds {} values, found {}", of.name, types.len(), e.args.len());
                Err(Wrong { code: "R004", path: String::new(), msg })
            }
            None => Err(Wrong::new(&of.name, value)),
        }
    }
}

/// Has the record the fields of the struct, in the same order?
fn named(r: &Record, shape: &Shape) -> Result<(), Wrong> {
    let named = r.name.is_none() || shape.name.is_none() || r.name == shape.name;
    let same = r.names.len() == shape.fields.len() && r.names.iter().zip(&shape.fields).all(|(a, (b, _))| Arc::ptr_eq(a, b) || a == b);
    if named && same && r.fields.len() == r.names.len() {
        return Ok(());
    }
    let ty = Type::Record(Arc::new(shape.clone()));
    let fields: Vec<&str> = shape.fields.iter().map(|(name, _)| &**name).collect();
    let has: Vec<&str> = r.names.iter().map(|name| &**name).collect();
    let msg = format!("expected {ty} with the fields {}, in this order, found {}", fields.join(", "), has.join(", "));
    Err(Wrong { code: "R004", path: String::new(), msg })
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
