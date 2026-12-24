//! Does a value from outside fit a type? The checker answers this for everything inside of a program.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tanda_core::builtins::{Run, ALL};
use tanda_core::types::{signature, Def, EnumType, Own, Shape, Types};
use tanda_core::value::{EnumValue, Key, Record, Seen, MAX_LEVELS};
use tanda_core::{work, CType, Change, Error, Extern, Host, Need, Type, Value};
use tanda_vm::Limits;

/// The structs and enums in the signatures of a program
pub struct Names {
    /// What is in all structs and enums of the program
    pub types: Arc<Types>,
    /// The names of all structs of the program, and of those that builtins give
    pub structs: HashSet<String>,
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
    names: &'a Names,
    limits: &'a Limits,
    todo: Vec<(&'a Value, &'a Own)>,
    /// The types that a part fits which is there more than once. `S { a: x, b: x }` inside of itself again and again is small in memory, and
    /// looking at each `x` would have no end.
    fits: Seen<Vec<*const ()>>,
    /// Levels of Json data that may still come
    left: usize,
    /// Levels of the parts of Json data that are there more than once
    json: Seen<usize>,
    /// The parts that contain themselves are only looked at from outside.
    outside: bool,
}

const CALLS: usize = 8;

/// Does the whole value fit? It ends with `limits.seconds` too.
pub fn check(value: &Value, ty: &Type, names: &Names, limits: &Limits) -> Result<(), Wrong> {
    let cut = work::Cut::default();
    let _watch = work::watch(Instant::now().checked_add(Duration::from_secs(limits.seconds)), &cut);
    let mut check = Check::new(names, limits, false);
    check.fits(value, ty, CALLS)?;
    while let Some((value, own)) = check.todo.pop() {
        // What is around it is not known any more.
        check.own(value, own, CALLS).map_err(|wrong| wrong.inside("...".into()))?;
    }
    Ok(())
}

/// The same for a value that is being built from parts that fit: when it goes into a program all of it is checked. So a tree that grows
/// by one value at a time does not take longer with each of them.
pub fn check_new(value: &Value, def: &Def, names: &Names, limits: &Limits) -> Result<(), Wrong> {
    let cut = work::Cut::default();
    let _watch = work::watch(Instant::now().checked_add(Duration::from_secs(limits.seconds)), &cut);
    let ty = def.open();
    Check::new(names, limits, true).fits(value, &ty, CALLS)
}

impl<'a> Check<'a> {
    fn new(names: &'a Names, limits: &'a Limits, outside: bool) -> Self {
        Check { names, limits, todo: vec![], fits: Seen::default(), left: MAX_LEVELS, json: Seen::default(), outside }
    }

    /// Counts the values that come now.
    fn goes_on(&self, values: usize) -> Result<(), Wrong> {
        if work::went(1 + values) {
            return Ok(());
        }
        Err(Wrong::limit(format!("it took more than {} s to look at it", self.limits.seconds)))
    }

    /// One address for each type. A struct or an enum has one, however often it is there.
    fn address(&self, ty: &Type) -> *const () {
        let own = match ty {
            Type::Own(own) => self.names.types.get(own),
            ty => return std::ptr::from_ref(ty).cast(),
        };
        std::ptr::from_ref(own).cast()
    }

    fn fits(&mut self, value: &'a Value, ty: &'a Type, calls: usize) -> Result<(), Wrong> {
        if *ty == Type::Json {
            return self.data(value).map(drop);
        }
        if let Type::Own(own) = ty {
            if self.outside && self.names.types.on_circle(own) {
                return self.kind(value, own);
            }
        }
        if let Some(part) = value.shared() {
            let at = self.address(ty);
            let types = self.fits.entry(part).or_default();
            // The first thing that does not fit is the end, so one that was begun fits or does not matter any more.
            if types.contains(&at) {
                return Ok(());
            }
            types.push(at);
        }
        size(value, self.limits)?;
        match (value, ty) {
            (Value::Unit, Type::Unit)
            | (Value::Bool(_), Type::Bool)
            | (Value::Int(_), Type::Int)
            | (Value::Float(_), Type::Float)
            | (Value::Str(_), Type::Str)
            | (Value::Bytes(_), Type::Bytes)
            | (Value::Range(..), Type::Range)
            | (Value::Ptr(_), Type::Ptr)
            | (Value::None, Type::Option(_)) => Ok(()),
            (Value::List(items), Type::List(ty)) => {
                self.goes_on(items.len())?;
                for (i, value) in items.iter().enumerate() {
                    self.fits(value, ty, calls).map_err(|wrong| wrong.inside(format!("[{i}]")))?;
                }
                Ok(())
            }
            (Value::Map(map), Type::Map(k, v)) => {
                self.goes_on(map.len())?;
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
            (_, Type::Own(own)) if self.names.types.on_circle(own) => match calls {
                0 => {
                    self.todo.push((value, own));
                    Ok(())
                }
                _ => self.own(value, own, calls - 1),
            },
            (_, Type::Own(own)) => self.own(value, own, calls),
            _ => Err(Wrong::new(ty, value)),
        }
    }

    fn own(&mut self, value: &'a Value, own: &'a Own, calls: usize) -> Result<(), Wrong> {
        match (value, self.names.types.get(own)) {
            (Value::Record(r), Def::Struct(shape)) => self.record(r, shape, calls),
            (Value::Enum(e), Def::Enum(of)) => self.variant(value, e, of, calls),
            _ => Err(Wrong::new(&own.name, value)),
        }
    }

    /// Only whether it is a value of this struct or enum.
    fn kind(&self, value: &Value, own: &Own) -> Result<(), Wrong> {
        match (value, self.names.types.get(own)) {
            (Value::Record(r), Def::Struct(shape)) => self.named(r, shape),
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
        self.goes_on(r.fields.len())?;
        self.named(r, shape)?;
        for (value, (name, ty)) in r.fields.iter().zip(&shape.fields) {
            self.fits(value, ty, calls).map_err(|wrong| wrong.inside(format!(".{name}")))?;
        }
        Ok(())
    }

    fn variant(&mut self, value: &Value, e: &'a EnumValue, of: &'a Arc<EnumType>, calls: usize) -> Result<(), Wrong> {
        if !Arc::ptr_eq(&e.of, of) && e.of != *of {
            return Err(Wrong::new(&of.name, value));
        }
        self.goes_on(e.args.len())?;
        match of.variants.get(e.variant as usize) {
            Some((_, types)) if types.len() == e.args.len() => self.each(&e.args, types, calls),
            Some((name, types)) => {
                let msg = format!("{}::{name} holds {} values, found {}", of.name, types.len(), e.args.len());
                Err(Wrong { code: "R004", path: String::new(), msg })
            }
            None => Err(Wrong::new(&of.name, value)),
        }
    }

    /// Has the record the fields of the struct, in the same order? Inside of a program a struct may go through a record with the same fields
    /// and become another struct. It keeps the name that it was made with, so the name of any struct of the program is good.
    fn named(&self, r: &Record, shape: &Shape) -> Result<(), Wrong> {
        let named = match (&r.name, &shape.name) {
            (Some(a), Some(b)) => a == b || self.names.structs.contains(&**a),
            _ => true,
        };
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

    /// Is it Json data that a program could have? Gives its levels.
    fn data(&mut self, value: &Value) -> Result<usize, Wrong> {
        size(value, self.limits)?;
        let deep = || Wrong::limit(format!("data nested more than {MAX_LEVELS} levels"));
        match value {
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_) => return Ok(0),
            Value::Float(x) if x.is_finite() => return Ok(0),
            Value::Float(x) => return Err(Wrong { code: "R004", path: String::new(), msg: format!("{x} is no number for Json") }),
            Value::List(_) | Value::Map(_) => {}
            _ => return Err(Wrong::new(&"Json", value)),
        }
        let part = value.shared();
        if let Some(levels) = part.and_then(|at| self.json.get(&at)) {
            return if *levels > self.left { Err(deep()) } else { Ok(*levels) };
        }
        self.left = self.left.checked_sub(1).ok_or_else(deep)?;
        let mut most = 0;
        match value {
            Value::List(items) => {
                self.goes_on(items.len())?;
                for (i, item) in items.iter().enumerate() {
                    most = most.max(self.data(item).map_err(|wrong| wrong.inside(format!("[{i}]")))?);
                }
            }
            Value::Map(map) => {
                self.goes_on(map.len())?;
                for (key, item) in map.iter() {
                    let Value::Str(_) = &key.0 else { return Err(Wrong::new(&"a name", &key.0)) };
                    size(&key.0, self.limits)?;
                    most = most.max(self.data(item).map_err(|wrong| wrong.inside(at(key)))?);
                }
            }
            _ => {}
        }
        self.left += 1;
        if let Some(at) = part {
            self.json.insert(at, most + 1);
        }
        Ok(most + 1)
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

/// A host whose answers are checked, because the machine believes that they have the types of the builtins.
pub struct Checked<'a> {
    pub host: &'a dyn Host,
    pub names: &'a Names,
    pub limits: &'a Limits,
}

impl Host for Checked<'_> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        static RESULTS: OnceLock<HashMap<&str, Type>> = OnceLock::new();
        let results = RESULTS.get_or_init(|| {
            let host = ALL.iter().filter(|b| b.run == Run::Host);
            host.map(|b| (b.name, signature(b.sig).result)).collect()
        });
        let value = self.host.call(name, args, types)?;
        if let Some(ty) = results.get(name) {
            check(&value, ty, self.names, self.limits).map_err(|wrong| wrong.error(&format!("the answer of the host to {name}")))?;
        }
        Ok(value)
    }
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        let fits = |value: &Value, ty: &Type| {
            let what = || format!("the answer of the host to {}", function.name);
            check(value, ty, self.names, self.limits).map_err(|wrong| wrong.error(&what()))
        };
        let mut end = self.host.foreign(function, args);
        if let Ok(value) = &end {
            if let Err(error) = fits(value, &function.result.map_or(Type::Unit, CType::result)) {
                end = Err(error);
            }
        }
        // What it left in the place of the bytes goes back into a variable of the program, also after an error.
        for (arg, _) in args.iter_mut().zip(&function.params).filter(|(_, ty)| **ty == CType::Out) {
            if let Err(error) = fits(arg, &Type::Bytes) {
                *arg = Value::Bytes(Arc::default());
                end = end.and(Err(error));
            }
        }
        end
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.host.declare(needs)
    }
    fn savepoint(&self) -> usize {
        self.host.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.host.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.host.commit()
    }
    fn print(&self, line: &str) {
        self.host.print(line)
    }
}
