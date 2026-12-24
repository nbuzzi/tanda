//! Reading data into a type, for every format, and the errors that say where in the data the wrong value is.
use crate::show::go_on;
use crate::{arg, bad, maps::describe, string, Lib, Table, MAX_ITEMS};
use std::sync::Arc;
use tanda_core::types::{Def, EnumType, Own, Shape, Types};
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{Error, Type, Value};

pub const TABLE: Table = &[
    ("str.json", Lib::Typed(|a, types, own| crate::json::read(string(a, 0)?, &wanted(types, own)?))),
    ("str.jsonl", Lib::Typed(|a, types, own| crate::json::read_lines(string(a, 0)?, &wanted(types, own)?))),
    ("str.yaml", Lib::Typed(|a, types, own| fit(&crate::yaml::read(string(a, 0)?)?, &wanted(types, own)?))),
    ("str.toml", Lib::Typed(|a, types, own| fit(&crate::toml::read(string(a, 0)?)?, &wanted(types, own)?))),
    ("str.csv", Lib::Typed(|a, types, own| crate::csv::read(string(a, 0)?, types.first(), own))),
    ("json.to", Lib::Typed(|a, types, own| fit(arg(a, 0)?, &wanted(types, own)?))),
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
    /// A struct or an enum of the program, whose plan is in `Wanted`: it may contain itself.
    Own(u32),
}

/// The plan of a type, with those of all structs and enums that it leads to.
pub struct Wanted<'a> {
    pub plan: Plan<'a>,
    own: Vec<Option<Plan<'a>>>,
}

impl<'a> Wanted<'a> {
    pub fn new(ty: &'a Type, types: &'a Types) -> Result<Wanted<'a>, Error> {
        let mut todo = vec![];
        let mut wanted = Wanted { plan: plan(ty, &mut todo)?, own: vec![] };
        while let Some((ty, name)) = todo.pop() {
            let id = name.id as usize;
            if wanted.own.len() <= id {
                wanted.own.resize_with(id + 1, || None);
            }
            if wanted.own[id].is_none() {
                let kind = match types.get(name) {
                    Def::Struct(shape) => record(shape, &mut todo)?,
                    Def::Enum(of) => variants(of, &mut todo)?,
                };
                wanted.own[id] = Some(Plan { ty, kind });
            }
        }
        Ok(wanted)
    }

    /// The plan with what is in it
    pub fn open<'p>(&'p self, plan: &'p Plan<'a>) -> &'p Plan<'a> {
        match plan.kind {
            Kind::Own(id) => self.own.get(id as usize).and_then(Option::as_ref).unwrap_or(plan),
            _ => plan,
        }
    }

    /// The type inside of all Options, and how many there are. They are no level of the data, so nothing else limits them.
    pub fn inner<'p>(&'p self, mut plan: &'p Plan<'a>) -> (&'p Plan<'a>, usize) {
        let mut options = 0;
        while let Kind::Option(inner) = &plan.kind {
            (plan, options) = (inner, options + 1);
        }
        (self.open(plan), options)
    }
}

/// `Some(Some(value))` for 2
pub fn somes(value: Value, options: usize) -> Value {
    (0..options).fold(value, |v, _| Value::some(v))
}

pub struct Fields<'a> {
    pub name: Option<Arc<str>>,
    pub names: Arc<[Arc<str>]>,
    pub plans: Vec<Plan<'a>>,
}

fn wanted<'a>(types: &'a [Type], own: &'a Types) -> Result<Wanted<'a>, Error> {
    Wanted::new(types.first().unwrap_or(&Type::Json), own)
}

/// The structs and enums that still need a plan
type Todo<'a> = Vec<(&'a Type, &'a Own)>;

fn plan<'a>(ty: &'a Type, todo: &mut Todo<'a>) -> Result<Plan<'a>, Error> {
    let mut boxed = |t| plan(t, todo).map(Box::new);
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
        Type::Tuple(items) => Kind::Tuple(plans(items.iter(), todo)?),
        Type::Record(shape) => record(shape, todo)?,
        Type::Enum(of) => variants(of, todo)?,
        Type::Own(own) => {
            todo.push((ty, own));
            Kind::Own(own.id)
        }
        Type::Bytes => return Err(bad("Bytes cannot be read from data; read Str and use unbase64() or bytes()")),
        Type::Range => return Err(bad("Range cannot be read from data; read [Int]")),
        other => return Err(bad(format!("{other} cannot be read from data"))),
    };
    Ok(Plan { ty, kind })
}

fn plans<'a>(types: impl Iterator<Item = &'a Type>, todo: &mut Todo<'a>) -> Result<Vec<Plan<'a>>, Error> {
    types.map(|t| plan(t, todo)).collect()
}

fn record<'a>(shape: &'a Shape, todo: &mut Todo<'a>) -> Result<Kind<'a>, Error> {
    let names = shape.fields.iter().map(|(name, _)| name.clone()).collect();
    Ok(Kind::Record(Fields { name: shape.name.clone(), names, plans: plans(shape.fields.iter().map(|(_, t)| t), todo)? }))
}

fn variants<'a>(of: &'a Arc<EnumType>, todo: &mut Todo<'a>) -> Result<Kind<'a>, Error> {
    Ok(Kind::Enum(of, of.variants.iter().map(|(_, args)| plans(args.iter(), todo)).collect::<Result<_, _>>()?))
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
        let lacks = |i: usize| found[i].is_none() && !matches!(self.plans[i].kind, Kind::Option(_));
        if let Some(i) = (0..found.len()).find(|i| lacks(*i)) {
            let there = (0..found.len()).filter(|i| found[*i].is_some()).map(|i| self.names[i].to_string());
            return Err(Bad::new(format!("no field {:?} in {}", self.names[i], names(there.chain(others)))));
        }
        let fields = found.into_iter().map(|v| v.unwrap_or(Value::None)).collect();
        Ok(Value::Record(Arc::new(Record { name: self.name.clone(), names: self.names.clone(), fields })))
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

pub fn too_many() -> Box<Bad> {
    Bad::from(crate::count(MAX_ITEMS + 1).err().unwrap_or_else(|| bad("too many values")))
}

/// The key of a map from its text in the data. Keys of Bool, Int and tuples are written as text there.
pub fn key(text: &str, plan: &Plan, own: &Wanted) -> Reading<Key> {
    let value = match &plan.kind {
        Kind::Str => Some(Value::str(text)),
        Kind::Bool => text.parse().ok().map(Value::Bool),
        Kind::Int => text.parse().ok().map(Value::Int),
        Kind::Tuple(_) => return crate::json::read_inner(text, plan, own).map(Key),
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
pub fn fit(data: &Value, wanted: &Wanted) -> Result<Value, Error> {
    into(data, &wanted.plan, wanted).map_err(|e| e.error())
}

/// Data of type Json has a limit to its depth, so this calls itself.
fn into(data: &Value, plan: &Plan, own: &Wanted) -> Reading<Value> {
    let (plan, options) = own.inner(plan);
    if options > 0 {
        return if let Value::Null = data { Ok(Value::None) } else { bare(data, plan, own).map(|v| somes(v, options)) };
    }
    bare(data, plan, own)
}

/// `plan` is open and no Option.
fn bare(data: &Value, plan: &Plan, own: &Wanted) -> Reading<Value> {
    let other = || expected(plan.ty, &describe(data));
    let items = |items: &[Value], plans: &[Plan]| -> Reading<Vec<Value>> {
        items.iter().zip(plans).enumerate().map(|(i, (v, p))| into(v, p, own).at(|| Step::Index(i))).collect()
    };
    match (&plan.kind, data) {
        (Kind::Json, v) => Ok(v.clone()),
        (Kind::Unit, Value::Null) => Ok(Value::Unit),
        (Kind::Bool, Value::Bool(_)) | (Kind::Int, Value::Int(_)) | (Kind::Float, Value::Float(_)) | (Kind::Str, Value::Str(_)) => {
            Ok(data.clone())
        }
        (Kind::Float, Value::Int(x)) => Ok(Value::Float(*x as f64)),
        (Kind::List(p), Value::List(list)) => {
            go_on(1 + list.len()).map_err(Bad::syntax)?;
            let all = list.iter().enumerate().map(|(i, v)| into(v, p, own).at(|| Step::Index(i)));
            all.collect::<Reading<_>>().map(Value::list)
        }
        (Kind::Tuple(plans), Value::List(list)) if list.len() == plans.len() => Ok(Value::Tuple(Arc::new(items(list, plans)?))),
        (Kind::Tuple(_), Value::List(list)) => Err(expected(plan.ty, &format!("a list of {}", list.len()))),
        (Kind::Map(k, v), Value::Map(map)) => {
            go_on(1 + map.len()).map_err(Bad::syntax)?;
            let mut out = Map::with_capacity_and_hasher(map.len(), Default::default());
            for (name, value) in map.iter() {
                let name = crate::text(&name.0);
                if out.insert(key(&name, k, own)?, into(value, v, own).at(|| Step::Name(name.clone()))?).is_some() {
                    return Err(twice(&name));
                }
            }
            Ok(Value::Map(Arc::new(out)))
        }
        (Kind::Record(fields), Value::Map(map)) => {
            go_on(1 + fields.plans.len()).map_err(Bad::syntax)?;
            let mut found = Vec::with_capacity(fields.plans.len());
            for (name, plan) in fields.names.iter().zip(&fields.plans) {
                let value = map.get(&Key(Value::Str(name.clone())));
                found.push(value.map(|v| into(v, plan, own).at(|| Step::Name(name.to_string()))).transpose()?);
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
                ([one], v) => vec![into(v, one, own).at(step)?],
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
                "Ok" => Ok(Value::Ok(Arc::new(into(value, ok, own).at(step)?))),
                "Err" => Ok(Value::Err(Arc::new(into(value, err, own).at(step)?))),
                _ => Err(other()),
            }
        }
        _ => Err(other()),
    }
}
