//! Does a value from outside fit a type? The checker answers this for everything inside of a program.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tanda_core::builtins::{Run, ALL};
use tanda_core::types::{signature, EnumType, Guard, Shape};
use tanda_core::value::{too_deep, Key, Seen, MAX_LEVELS};
use tanda_core::{clock, CType, Change, Error, Extern, Host, Need, Type, Value};
use tanda_vm::Limits;

/// The structs and enums in the signatures of a program
pub struct Names {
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
    /// Takes in what this type is made of. True when a function is part of it. `seen` has the answer for each struct and enum, because one
    /// that is there many times inside of others would take very long.
    pub fn learn(&mut self, ty: &Type, seen: &mut HashMap<*const (), bool>) -> bool {
        let (place, name) = match ty {
            Type::List(a) | Type::Option(a) | Type::Shared(a) => return self.all([&**a], seen),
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

/// Does this value fit this type? Goes as deep as the type, and through Json data as deep as it may be. It ends with `limits.seconds` too.
pub fn check(value: &Value, ty: &Type, names: &Names, limits: &Limits) -> Result<(), Wrong> {
    let until = limits.seconds.and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
    let mut checker = Checker { names, limits, left: MAX_LEVELS, fits: Seen::default(), json: Seen::default(), same: HashMap::new() };
    let end = clock::within(until, || checker.check(value, ty));
    end.unwrap_or_else(|clock::Over| Err(Wrong::limit(format!("it took more than {} s to look at it", limits.seconds.unwrap_or(0)))))
}

struct Checker<'l> {
    names: &'l Names,
    limits: &'l Limits,
    /// Levels of Json data that may still come
    left: usize,
    /// The types that a part fits which is there more than once. `S { a: x, b: x }` inside of itself again and again is small in memory, and
    /// looking at each `x` would have no end.
    fits: Seen<Vec<*const ()>>,
    /// Levels of the parts of Json data that are there more than once
    json: Seen<usize>,
    /// Whether two enums are the same, one from this program and one from another load of it
    same: HashMap<(*const (), *const ()), bool>,
}

/// One address for each type. A struct or an enum has one, however often it is there.
fn address(ty: &Type) -> *const () {
    match ty {
        Type::Record(shape) => Arc::as_ptr(shape).cast(),
        Type::Enum(of) => Arc::as_ptr(of).cast(),
        _ => std::ptr::from_ref(ty).cast(),
    }
}

impl Checker<'_> {
    fn check(&mut self, value: &Value, ty: &Type) -> Result<(), Wrong> {
        if *ty == Type::Json {
            return self.data(value).map(drop);
        }
        let (part, ty_at) = (value.shared(), address(ty));
        if part.and_then(|at| self.fits.get(&at)).is_some_and(|types| types.contains(&ty_at)) {
            return Ok(());
        }
        self.inside(value, ty)?;
        if let Some(at) = part {
            self.fits.entry(at).or_default().push(ty_at);
        }
        Ok(())
    }

    fn each<'t>(&mut self, values: &[Value], types: impl Iterator<Item = &'t Type>) -> Result<(), Wrong> {
        for (i, (value, ty)) in values.iter().zip(types).enumerate() {
            self.check(value, ty).map_err(|wrong| wrong.inside(format!(".{i}")))?;
        }
        Ok(())
    }

    fn inside(&mut self, value: &Value, ty: &Type) -> Result<(), Wrong> {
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
            // The host looks up what it refers to, and knows its own only.
            (Value::Open(kind, _) | Value::Data(kind, _), Type::Open(of)) if kind == of => Ok(()),
            (Value::List(items), Type::List(ty)) => {
                clock::values(items.len());
                for (i, value) in items.iter().enumerate() {
                    self.check(value, ty).map_err(|wrong| wrong.inside(format!("[{i}]")))?;
                }
                Ok(())
            }
            (Value::Map(map), Type::Map(k, v)) => {
                clock::values(map.len());
                for (key, value) in map.iter() {
                    self.check(&key.0, k).map_err(|wrong| wrong.inside(".key".into()))?;
                    self.check(value, v).map_err(|wrong| wrong.inside(at(key)))?;
                }
                Ok(())
            }
            (Value::Tuple(items), Type::Tuple(types)) if items.len() == types.len() => self.each(items, types.iter()),
            (Value::Record(_), Type::Record(shape)) if shape.guard != Guard::Open => {
                let msg =
                    format!("{ty} is a class, which only its constructor makes: pass data, and make the object inside of the program");
                Err(Wrong { code: "R004", path: String::new(), msg })
            }
            (Value::Record(r), Type::Record(shape)) => {
                // Inside of a program a struct may go through a record with the same fields and become another struct. It keeps the name
                // that it was made with, so the name of any struct of the program is good.
                let named = match (&r.name, &shape.name) {
                    (Some(a), Some(b)) => a == b || self.names.structs.contains(&**a),
                    _ => true,
                };
                let same =
                    r.names.len() == shape.fields.len() && r.names.iter().zip(&shape.fields).all(|(a, (b, _))| Arc::ptr_eq(a, b) || a == b);
                if !named || !same || r.fields.len() != r.names.len() {
                    let fields: Vec<&str> = shape.fields.iter().map(|(name, _)| &**name).collect();
                    let has: Vec<&str> = r.names.iter().map(|name| &**name).collect();
                    let msg = format!("expected {ty} with the fields {}, in this order, found {}", fields.join(", "), has.join(", "));
                    return Err(Wrong { code: "R004", path: String::new(), msg });
                }
                for (value, (name, ty)) in r.fields.iter().zip(&shape.fields) {
                    self.check(value, ty).map_err(|wrong| wrong.inside(format!(".{name}")))?;
                }
                Ok(())
            }
            (Value::Enum(e), Type::Enum(of)) if self.same_enum(&e.of, of) => match of.variants.get(e.variant as usize) {
                Some((_, types)) if types.len() == e.args.len() => self.each(&e.args, types.iter()),
                Some((name, types)) => {
                    let msg = format!("{}::{name} holds {} values, found {}", of.name, types.len(), e.args.len());
                    Err(Wrong { code: "R004", path: String::new(), msg })
                }
                None => Err(Wrong::new(ty, value)),
            },
            (Value::Some(v), Type::Option(ty)) | (Value::Ok(v), Type::Result(ty, _)) | (Value::Err(v), Type::Result(_, ty)) => {
                self.check(v, ty)
            }
            _ => Err(Wrong::new(ty, value)),
        }
    }

    /// Is it Json data that a program could have? Gives its levels.
    fn data(&mut self, value: &Value) -> Result<usize, Wrong> {
        size(value, self.limits)?;
        let deep = || Wrong { code: "R004", path: String::new(), msg: too_deep() };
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
                clock::values(items.len());
                for (i, item) in items.iter().enumerate() {
                    most = most.max(self.data(item).map_err(|wrong| wrong.inside(format!("[{i}]")))?);
                }
            }
            Value::Map(map) => {
                clock::values(map.len());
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

    /// Two enums with one name and the same variants. That is the case for a value of another load of the same program.
    fn same_enum(&mut self, a: &Arc<EnumType>, b: &Arc<EnumType>) -> bool {
        self.pair(a, b, |me| {
            let mut pairs = a.variants.iter().zip(&b.variants);
            a.name == b.name && a.variants.len() == b.variants.len() && pairs.all(|(a, b)| a.0 == b.0 && me.same_types(&a.1, &b.1))
        })
    }

    fn same_types(&mut self, a: &[Type], b: &[Type]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.same_type(a, b))
    }

    fn same_type(&mut self, a: &Type, b: &Type) -> bool {
        match (a, b) {
            (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) | (Type::Shared(a), Type::Shared(b)) => {
                self.same_type(a, b)
            }
            (Type::Map(a, x), Type::Map(b, y)) | (Type::Result(a, x), Type::Result(b, y)) => self.same_type(a, b) && self.same_type(x, y),
            (Type::Tuple(a), Type::Tuple(b)) => self.same_types(a, b),
            (Type::Enum(a), Type::Enum(b)) => self.same_enum(a, b),
            (Type::Record(a), Type::Record(b)) => self.pair(a, b, |me| {
                let mut pairs = a.fields.iter().zip(&b.fields);
                a.name == b.name && a.fields.len() == b.fields.len() && pairs.all(|(a, b)| a.0 == b.0 && me.same_type(&a.1, &b.1))
            }),
            (a, b) => a == b,
        }
    }

    /// Asks once about each pair: an enum can be there many times inside of others.
    fn pair<T>(&mut self, a: &Arc<T>, b: &Arc<T>, ask: impl FnOnce(&mut Self) -> bool) -> bool {
        if Arc::ptr_eq(a, b) {
            return true;
        }
        let key = (Arc::as_ptr(a).cast(), Arc::as_ptr(b).cast());
        if let Some(same) = self.same.get(&key) {
            return *same;
        }
        let same = ask(self);
        self.same.insert(key, same);
        same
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
    fn wait_any(&self, open: &[Value], longest: std::time::Duration) {
        self.host.wait_any(open, longest);
    }
    fn readable(&self, open: &[Value]) -> Option<Vec<bool>> {
        self.host.readable(open)
    }
    fn read_now(&self, open: &Value, max: usize) -> Option<Result<Option<Vec<u8>>, Error>> {
        self.host.read_now(open, max)
    }
    fn write_now(&self, open: &Value, bytes: &[u8]) -> Option<Result<usize, Error>> {
        self.host.write_now(open, bytes)
    }
    fn going(&self) -> Result<(), Error> {
        self.host.going()
    }
}
