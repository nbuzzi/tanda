//! Reading data into a type, for every format, and the errors that say where in the data the wrong value is.
use crate::{arg, bad, maps::describe, string, Lib, Table};
use indexmap::map::raw_entry_v1::RawEntryMut;
use indexmap::map::RawEntryApiV1;
use std::hash::BuildHasher;
use std::sync::Arc;
use tanda_core::types::{Defaults, EnumType};
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{clock, Error, Type, Value};

pub const TABLE: Table = &[
    ("str.json", Lib::Pure(|a, types| crate::json::read(string(a, 0)?, &wanted(types)?))),
    ("str.jsonl", Lib::Pure(|a, types| crate::json::read_lines(string(a, 0)?, &wanted(types)?))),
    ("str.yaml", Lib::Pure(|a, types| fit(&crate::yaml::read(string(a, 0)?)?, &wanted(types)?))),
    ("str.toml", Lib::Pure(|a, types| fit(&crate::toml::read(string(a, 0)?)?, &wanted(types)?))),
    ("str.obj", Lib::Pure(|a, _| crate::obj::value(string(a, 0)?))),
    ("str.csv", Lib::Pure(|a, types| crate::csv::read(string(a, 0)?, types.first()))),
    ("json.to", Lib::Pure(|a, types| fit(arg(a, 0)?, &wanted(types)?))),
    ("list.csv", Lib::Pure(|a, _| crate::csv::write(crate::list(a, 0)?).map(Value::str))),
];

/// A type prepared for reading many values: what all records of one type share is made once.
pub struct Plan<'a> {
    pub ty: &'a Type,
    pub kind: Kind<'a>,
}

pub enum Kind<'a> {
    Unit,
    Bool,
    Int,
    Float,
    Str,
    Json,
    List(Box<Plan<'a>>),
    Map(Box<Plan<'a>>, Box<Plan<'a>>),
    Option(Box<Plan<'a>>),
    Result(Box<Plan<'a>>, Box<Plan<'a>>),
    Tuple(Vec<Plan<'a>>),
    Record(Fields<'a>),
    Enum(&'a Arc<EnumType>, Vec<Vec<Plan<'a>>>),
}

/// How a `Map` makes its hashes, which has no name of its own here.
pub trait Hashes {
    type State;
}
impl<K, V, S> Hashes for indexmap::IndexMap<K, V, S> {
    type State = S;
}
/// Maps with the same state give the same key the same hash, so a reader that makes many maps with the same keys works it out once.
pub type State = <Map as Hashes>::State;

/// The hash of a key of this text, in the maps of this state.
pub fn hash(state: &State, text: &Arc<str>) -> u64 {
    state.hash_one(Key(Value::Str(text.clone())))
}

/// Puts a key of text into a map of the state that gave this hash: `insert` without the hashing. Gives the key back when it was there.
pub fn insert(map: &mut Map, hash: u64, text: Arc<str>, value: Value) -> Result<(), Arc<str>> {
    match map.raw_entry_mut_v1().from_hash(hash, |other| matches!(&other.0, Value::Str(other) if **other == *text)) {
        RawEntryMut::Occupied(_) => Err(text),
        RawEntryMut::Vacant(place) => {
            place.insert_hashed_nocheck(hash, Key(Value::Str(text)), value);
            Ok(())
        }
    }
}

pub struct Fields<'a> {
    pub name: Option<Arc<str>>,
    pub names: Arc<[Arc<str>]>,
    pub plans: Vec<Plan<'a>>,
    pub defaults: &'a Defaults,
}

fn wanted(types: &[Type]) -> Result<Plan<'_>, Error> {
    plan(types.first().unwrap_or(&Type::Json))
}

pub fn plan(ty: &Type) -> Result<Plan<'_>, Error> {
    let boxed = |t| plan(t).map(Box::new);
    let kind = match ty {
        Type::Unit => Kind::Unit,
        Type::Bool => Kind::Bool,
        Type::Int => Kind::Int,
        Type::Float => Kind::Float,
        Type::Str => Kind::Str,
        Type::Json => Kind::Json,
        Type::List(t) => Kind::List(boxed(t)?),
        Type::Map(k, v) => Kind::Map(boxed(k)?, boxed(v)?),
        Type::Option(t) => Kind::Option(boxed(t)?),
        Type::Result(t, e) => Kind::Result(boxed(t)?, boxed(e)?),
        Type::Tuple(items) => Kind::Tuple(items.iter().map(plan).collect::<Result<_, _>>()?),
        Type::Record(shape) => Kind::Record(Fields {
            defaults: &shape.defaults,
            name: shape.name.clone(),
            names: shape.fields.iter().map(|(name, _)| name.clone()).collect(),
            plans: shape.fields.iter().map(|(_, t)| plan(t)).collect::<Result<_, _>>()?,
        }),
        Type::Enum(of) => Kind::Enum(of, of.variants.iter().map(|(_, args)| args.iter().map(plan).collect()).collect::<Result<_, _>>()?),
        Type::Bytes => return Err(bad("Bytes cannot be read from data; read Str and use unbase64() or bytes()")),
        Type::Range => return Err(bad("Range cannot be read from data; read [Int]")),
        other => return Err(bad(format!("{other} cannot be read from data"))),
    };
    Ok(Plan { ty, kind })
}

impl Fields<'_> {
    /// `next` is where the field most likely is, because most data has them in the order of the type.
    pub fn index(&self, name: &str, next: usize) -> Option<usize> {
        if self.names.get(next).is_some_and(|n| &**n == name) {
            return Some(next);
        }
        self.names.iter().position(|n| &**n == name)
    }

    /// The record, when every field is there that has to be. `others` are the names in the data that the type does not have.
    pub fn build(&self, found: Vec<Option<Value>>, others: &mut dyn Iterator<Item = String>) -> Reading<Value> {
        let lacks = |i: usize| found[i].is_none() && !matches!(self.plans[i].kind, Kind::Option(_)) && self.defaults.of(i).is_none();
        if let Some(i) = (0..found.len()).find(|i| lacks(*i)) {
            let there = (0..found.len()).filter(|i| found[*i].is_some()).map(|i| self.names[i].to_string());
            return Err(Bad::new(format!("no field {:?} in {}", self.names[i], names(there.chain(others)))));
        }
        let fields = found.into_iter().enumerate().map(|(i, v)| v.or_else(|| self.defaults.of(i).cloned()).unwrap_or(Value::None));
        Ok(self.record(fields.collect()))
    }

    /// What the fields hold before anything is read: their default values, and None
    pub fn start(&self) -> Vec<Value> {
        (0..self.plans.len()).map(|i| self.defaults.of(i).cloned().unwrap_or(Value::None)).collect()
    }

    /// The record with these values, one for each field.
    pub fn record(&self, fields: Vec<Value>) -> Value {
        Value::Record(Arc::new(Record { name: self.name.clone(), names: self.names.clone(), fields }))
    }
}

/// `{name, size}`, and not more than 20 of them
pub fn names(mut all: impl Iterator<Item = String>) -> String {
    let mut shown: Vec<String> = all.by_ref().take(20).collect();
    match all.count() {
        0 => {}
        more => shown.push(format!("... {more} more")),
    }
    format!("{{{}}}", shown.join(", "))
}

pub enum Step {
    Index(usize),
    Name(String),
}

/// A value that does not fit. The path is put together from the inside out, so that reading without errors pays nothing for it.
pub struct Bad {
    pub path: Vec<Step>,
    pub error: Error,
    /// The text could not be read at all. Its message has the line, and the path would only add length.
    pub syntax: bool,
}

/// Boxed to keep the results of reading small.
pub type Reading<T> = Result<T, Box<Bad>>;

impl Bad {
    pub fn new(msg: String) -> Box<Bad> {
        Bad::from(bad(msg))
    }
    pub fn from(error: Error) -> Box<Bad> {
        Box::new(Bad { path: vec![], error, syntax: false })
    }
    pub fn syntax(error: Error) -> Box<Bad> {
        Box::new(Bad { path: vec![], error, syntax: true })
    }
    /// `[3].size: expected Int, found "12kb"`
    pub fn error(self) -> Error {
        let mut path = String::new();
        for step in self.path.iter().rev() {
            match step {
                Step::Index(i) => path.push_str(&format!("[{i}]")),
                Step::Name(name) if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                    path.push_str(if path.is_empty() { "" } else { "." });
                    path.push_str(name);
                }
                Step::Name(name) => path.push_str(&format!("[{}]", crate::quote(name))),
            }
        }
        if path.is_empty() || self.syntax {
            return self.error;
        }
        Error { msg: format!("{path}: {}", self.error.msg), ..self.error }
    }
}

pub trait At<T> {
    fn at(self, step: impl FnOnce() -> Step) -> Reading<T>;
}

impl<T> At<T> for Reading<T> {
    fn at(self, step: impl FnOnce() -> Step) -> Reading<T> {
        self.map_err(|mut e| {
            e.path.push(step());
            e
        })
    }
}

pub fn expected(ty: &Type, found: &str) -> Box<Bad> {
    Bad::new(format!("expected {ty}, found {found}"))
}

pub fn twice(name: &str) -> Box<Bad> {
    Bad::new(format!("the key {} is there twice", crate::quote(name)))
}

/// The key of a map from its text in the data. Keys of Bool, Int and tuples are written as text there.
pub fn key(text: &str, plan: &Plan) -> Reading<Key> {
    let value = match &plan.kind {
        Kind::Str => Some(Value::str(text)),
        Kind::Bool => text.parse().ok().map(Value::Bool),
        Kind::Int => text.parse().ok().map(Value::Int),
        Kind::Tuple(_) => return crate::json::read_inner(text, plan).map(Key),
        _ => None,
    };
    value.map(Key).ok_or_else(|| Bad::new(format!("expected a key {}, found {}", plan.ty, crate::quote(text))))
}

/// The variant with this name, and its position.
pub fn variant(of: &EnumType, name: &str) -> Reading<usize> {
    of.variants.iter().position(|(n, _)| &**n == name).ok_or_else(|| {
        let known: Vec<&str> = of.variants.iter().map(|(n, _)| &**n).collect();
        Bad::new(format!("expected {} ({}), found {}", of.name, known.join(", "), crate::quote(name)))
    })
}

/// An enum that was found as its name alone, or with the values that belong to it.
pub fn enum_value(of: &Arc<EnumType>, variant: usize, args: Vec<Value>) -> Reading<Value> {
    let (name, types) = &of.variants[variant];
    if types.len() != args.len() {
        let form =
            if types.len() == 1 { format!("{{\"{name}\": {}}}", types[0]) } else { format!("{{\"{name}\": [{} values]}}", types.len()) };
        return Err(Bad::new(format!("{}::{name} carries values: expected {form}", of.name)));
    }
    Ok(Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: variant as u32, args })))
}

pub fn no_values(of: &EnumType, name: &str) -> Box<Bad> {
    Bad::new(format!("{}::{name} carries no value: expected \"{name}\"", of.name))
}

/// A variant with several values is written with a list of them.
pub fn values(count: usize, found: &str) -> Box<Bad> {
    Bad::new(format!("expected a list of {count} values, found {found}"))
}

/// Data in the form of Json into a type.
pub fn fit(data: &Value, plan: &Plan) -> Result<Value, Error> {
    into(data, plan).map_err(|e| e.error())
}

fn into(data: &Value, plan: &Plan) -> Reading<Value> {
    let other = || expected(plan.ty, &describe(data));
    let items = |items: &[Value], plans: &[Plan]| -> Reading<Vec<Value>> {
        items.iter().zip(plans).enumerate().map(|(i, (v, p))| into(v, p).at(|| Step::Index(i))).collect()
    };
    match (&plan.kind, data) {
        (Kind::Json, v) => Ok(v.clone()),
        (Kind::Unit, Value::Null) => Ok(Value::Unit),
        (Kind::Bool, Value::Bool(_)) | (Kind::Int, Value::Int(_)) | (Kind::Float, Value::Float(_)) | (Kind::Str, Value::Str(_)) => {
            Ok(data.clone())
        }
        (Kind::Float, Value::Int(x)) => Ok(Value::Float(*x as f64)),
        (Kind::Option(_), Value::Null) => Ok(Value::None),
        (Kind::Option(p), v) => into(v, p).map(Value::some),
        (Kind::List(p), Value::List(list)) => {
            clock::values(list.len());
            let all = list.iter().enumerate().map(|(i, v)| into(v, p).at(|| Step::Index(i)));
            all.collect::<Reading<_>>().map(Value::list)
        }
        (Kind::Tuple(plans), Value::List(list)) if list.len() == plans.len() => Ok(Value::Tuple(Arc::new(items(list, plans)?))),
        (Kind::Tuple(_), Value::List(list)) => Err(expected(plan.ty, &format!("a list of {}", list.len()))),
        (Kind::Map(k, v), Value::Map(map)) => {
            clock::values(map.len());
            let mut out = Map::with_capacity_and_hasher(map.len(), Default::default());
            for (name, value) in map.iter() {
                let name = crate::text(&name.0);
                if out.insert(key(&name, k)?, into(value, v).at(|| Step::Name(name.clone()))?).is_some() {
                    return Err(twice(&name));
                }
            }
            Ok(Value::Map(Arc::new(out)))
        }
        (Kind::Record(fields), Value::Map(map)) => {
            clock::values(fields.plans.len());
            let mut found = Vec::with_capacity(fields.plans.len());
            for (name, plan) in fields.names.iter().zip(&fields.plans) {
                let value = map.get(&Key(Value::Str(name.clone())));
                found.push(value.map(|v| into(v, plan).at(|| Step::Name(name.to_string()))).transpose()?);
            }
            let mut others = map.keys().map(|k| crate::text(&k.0)).filter(|k| fields.index(k, 0).is_none());
            fields.build(found, &mut others)
        }
        (Kind::Enum(of, _), Value::Str(name)) => enum_value(of, variant(of, name)?, vec![]),
        (Kind::Enum(of, plans), Value::Map(map)) if map.len() == 1 => {
            let Some((name, value)) = map.first() else { return Err(other()) };
            let name = crate::text(&name.0);
            let i = variant(of, &name)?;
            let step = || Step::Name(name.clone());
            let args = match (plans[i].as_slice(), value) {
                ([], _) => return Err(no_values(of, &name)),
                ([one], v) => vec![into(v, one).at(step)?],
                (many, Value::List(list)) if list.len() == many.len() => items(list, many).at(step)?,
                (many, Value::List(list)) => return Err(values(many.len(), &format!("a list of {}", list.len()))).at(step),
                (many, v) => return Err(values(many.len(), &describe(v))).at(step),
            };
            enum_value(of, i, args)
        }
        (Kind::Result(ok, err), Value::Map(map)) if map.len() == 1 => {
            let Some((name, value)) = map.first() else { return Err(other()) };
            let name = crate::text(&name.0);
            let step = || Step::Name(name.clone());
            match &*name {
                "Ok" => Ok(Value::Ok(Arc::new(into(value, ok).at(step)?))),
                "Err" => Ok(Value::Err(Arc::new(into(value, err).at(step)?))),
                _ => Err(other()),
            }
        }
        _ => Err(other()),
    }
}
