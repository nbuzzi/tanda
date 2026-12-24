//! Maps, and the fields of Json data.
use crate::{arg, bad, kind, map, quote, wrong, Lib, Table};
use std::sync::Arc;
use tanda_core::value::{Key, Look, Map};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("map.len", Lib::Pure(|a, _| Ok(Value::Int(map(a, 0)?.len() as i64)))),
    ("map.is_empty", Lib::Pure(|a, _| Ok(Value::Bool(map(a, 0)?.is_empty())))),
    ("map.get", Lib::Pure(|a, _| Ok(Value::option(map(a, 0)?.get(&Look(arg(a, 1)?)).cloned())))),
    ("map.has", Lib::Pure(|a, _| Ok(Value::Bool(map(a, 0)?.contains_key(&Look(arg(a, 1)?)))))),
    ("map.keys", Lib::Pure(|a, _| Ok(Value::list(map(a, 0)?.keys().map(|k| k.0.clone()).collect())))),
    ("map.values", Lib::Pure(|a, _| Ok(Value::list(map(a, 0)?.values().cloned().collect())))),
    (
        "map.pairs",
        Lib::Pure(|a, _| Ok(Value::list(map(a, 0)?.iter().map(|(k, v)| Value::Tuple(Arc::new(vec![k.0.clone(), v.clone()]))).collect()))),
    ),
    (
        "map.insert",
        Lib::Change(|place, a| {
            let (key, value) = (key(a, 0)?, arg(a, 1)?.clone());
            let map = change(place)?;
            map.insert(key, value);
            crate::count(map.len()).map(|()| Value::Unit)
        }),
    ),
    (
        "map.remove",
        Lib::Change(|place, a| {
            let key = key(a, 0)?;
            Ok(Value::option(change(place)?.shift_remove(&key)))
        }),
    ),
    ("json.get", Lib::Pure(|a, _| Ok(Value::option(fields(a)?.get(&Look(arg(a, 1)?)).filter(|v| !matches!(v, Value::Null)).cloned())))),
    ("json.has", Lib::Pure(|a, _| Ok(Value::Bool(fields(a)?.contains_key(&Look(arg(a, 1)?)))))),
    ("json.keys", Lib::Pure(|a, _| Ok(Value::list(fields(a)?.keys().map(|k| k.0.clone()).collect())))),
    (
        "json.list",
        Lib::Pure(|a, _| match arg(a, 0)? {
            Value::List(items) => Ok(Value::List(items.clone())),
            Value::Map(_) => Err(bad("expected a list, found a map: .keys() gives the names of its fields")),
            other => Err(not("a list", other)),
        }),
    ),
    (
        "json.str",
        Lib::Pure(|a, _| match arg(a, 0)? {
            Value::Str(text) => Ok(Value::Str(text.clone())),
            other => Err(not("Str", other)),
        }),
    ),
    (
        "json.int",
        Lib::Pure(|a, _| match arg(a, 0)? {
            Value::Int(x) => Ok(Value::Int(*x)),
            other => Err(not("Int", other)),
        }),
    ),
    (
        "json.float",
        Lib::Pure(|a, _| match arg(a, 0)? {
            Value::Float(x) => Ok(Value::Float(*x)),
            Value::Int(x) => Ok(Value::Float(*x as f64)),
            other => Err(not("Float", other)),
        }),
    ),
    (
        "json.bool",
        Lib::Pure(|a, _| match arg(a, 0)? {
            Value::Bool(x) => Ok(Value::Bool(*x)),
            other => Err(not("Bool", other)),
        }),
    ),
    ("json.is_null", Lib::Pure(|a, _| Ok(Value::Bool(matches!(arg(a, 0)?, Value::Null))))),
    (
        "json.set",
        Lib::Change(|place, a| {
            let (key, value) = (key(a, 0)?, arg(a, 1)?.clone());
            change(place)?.insert(key, value);
            Ok(Value::Unit)
        }),
    ),
    (
        "json.remove",
        Lib::Change(|place, a| {
            let key = key(a, 0)?;
            Ok(Value::Bool(change(place)?.shift_remove(&key).is_some()))
        }),
    ),
];

fn key(args: &[Value], i: usize) -> Result<Key, Error> {
    arg(args, i).map(|v| Key(v.clone()))
}

fn fields(args: &[Value]) -> Result<&Map, Error> {
    match arg(args, 0)? {
        Value::Map(map) => Ok(map),
        other => Err(not("a map", other)),
    }
}

/// The map in a place, copied only when somebody else has it too.
fn change(place: &mut Value) -> Result<&mut Map, Error> {
    match place {
        Value::Map(map) => Ok(Arc::make_mut(map)),
        other => Err(wrong("a map", Some(other))),
    }
}

/// Json data of another kind, with the value when it is short.
fn not(expected: &str, found: &Value) -> Error {
    bad(format!("expected {expected}, found {}", describe(found)))
}

/// A value of data as messages show it.
pub fn describe(value: &Value) -> String {
    match value {
        Value::Str(s) => quote(s),
        Value::Bool(_) | Value::Int(_) | Value::Float(_) => crate::text(value),
        other => kind(other).to_string(),
    }
}
