//! The parameters that a program gives, in the order that a statement needs.
use crate::row::refused;
use std::borrow::Cow;
use std::sync::Arc;
use tanda_core::sql::In;
use tanda_core::value::Record;
use tanda_core::{Error, Value};

/// The fields of a kind of record, and where the parameters are in them
type Known = (Arc<[Arc<str>]>, Vec<usize>);

/// The parameters of a statement, and where the fields of the record that was given last have them
#[derive(Debug, Default)]
pub struct Names {
    all: Vec<(Box<str>, After)>,
    known: Option<Known>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum After {
    Nothing,
    In,
    Brackets,
}

impl Names {
    pub fn of(sql: &str) -> Names {
        let mut all: Vec<(Box<str>, After)> = vec![];
        for p in tanda_core::sql::params(sql) {
            let after = match p.inside {
                In::No => After::Nothing,
                In::List(_) | In::NotList(_) => After::In,
                In::Brackets => After::Brackets,
            };
            match all.iter_mut().find(|(name, _)| **name == *p.name) {
                Some((_, old)) if *old == After::Nothing => *old = after,
                Some(_) => {}
                None => all.push((p.name.into(), after)),
            }
        }
        Names { all, known: None }
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// Calls `bind` with each value, in the order in which the names are first there.
    pub fn each<'a>(&mut self, given: &'a Value, mut bind: impl FnMut(usize, &str, &'a Value) -> Result<(), Error>) -> Result<(), Error> {
        let mut one = |i: usize, value: &'a Value| {
            check(&self.all[i], value)?;
            bind(i, &self.all[i].0, value)
        };
        match given {
            Value::Record(record) => {
                let known = self.known.as_ref().is_some_and(|(names, _)| Arc::ptr_eq(names, &record.names));
                if !known {
                    let places = self.all.iter().map(|(name, _)| place(record, name)).collect::<Result<_, _>>()?;
                    self.known = Some((record.names.clone(), places));
                }
                let Some((_, places)) = &self.known else { return Ok(()) };
                places.iter().enumerate().try_for_each(|(i, at)| one(i, &record.fields[*at]))
            }
            Value::Map(map) => (0..self.all.len()).try_for_each(|i| {
                let name = &self.all[i].0;
                let found = map.iter().find(|(k, _)| matches!(&k.0, Value::Str(k) if **k == **name));
                one(i, found.ok_or_else(|| lacks(name, map.keys().map(|k| tanda_std::text(&k.0)).collect()))?.1)
            }),
            Value::Unit if self.all.is_empty() => Ok(()),
            Value::Unit => Err(refused(format!("the SQL has @{}, and nothing gives it a value", self.all[0].0))),
            value if self.all.len() == 1 => one(0, value),
            _ if self.all.is_empty() => Err(refused("the SQL has no parameter for this value: write @name where it belongs".into())),
            _ => {
                let names: Vec<String> = self.all.iter().map(|(n, _)| format!("@{n}")).collect();
                Err(refused(format!("the SQL has {}: give a record with a field for each", names.join(", "))))
            }
        }
    }
}

fn place(record: &Record, name: &str) -> Result<usize, Error> {
    let found = record.names.iter().position(|n| **n == *name);
    found.ok_or_else(|| lacks(name, record.names.iter().map(|n| n.to_string()).collect()))
}

fn lacks(name: &str, fields: Vec<String>) -> Error {
    Error::new("R003", format!("the SQL has @{name}, and no field {name:?} is in {{{}}}", fields.join(", ")))
}

fn check((name, after): &(Box<str>, After), value: &Value) -> Result<(), Error> {
    let is_list = matches!(value, Value::List(_) | Value::Range(..));
    match after {
        After::Nothing => Ok(()),
        After::In if is_list => Ok(()),
        After::In => Err(refused(format!("in @{name} takes a list, and this is one value: write = @{name}"))),
        After::Brackets if is_list => Err(refused(format!("a list stands without brackets: write in @{name}"))),
        After::Brackets => Ok(()),
    }
}

/// A value in a form that every database takes
#[derive(Debug)]
pub enum Param<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Cow<'a, str>),
    Blob(&'a [u8]),
    /// A list, a record or anything else that has parts
    Data(&'a Value),
}

pub fn param(value: &Value) -> Param<'_> {
    match value {
        Value::Int(x) => Param::Int(*x),
        Value::Str(s) => Param::Text(Cow::Borrowed(s)),
        Value::None | Value::Null | Value::Unit => Param::Null,
        Value::Some(v) => param(v),
        Value::Float(x) => Param::Float(*x),
        Value::Bool(b) => Param::Bool(*b),
        Value::Bytes(b) => Param::Blob(b),
        Value::Enum(e) if e.args.is_empty() => {
            let name = e.of.variants.get(e.variant as usize).map_or("", |(name, _)| name);
            Param::Text(Cow::Borrowed(name))
        }
        other => Param::Data(other),
    }
}

/// What has parts, as JSON
pub fn json(value: &Value) -> Result<String, Error> {
    if let Value::Range(from, to) = value {
        let items: Vec<String> = (*from..*to).map(|x| x.to_string()).collect();
        return Ok(format!("[{}]", items.join(",")));
    }
    Ok(tanda_std::to_json(value)?.to_string())
}
