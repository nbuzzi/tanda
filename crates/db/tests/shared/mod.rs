//! What the tests of all databases use
#![allow(dead_code)]
pub mod migrations;

use std::sync::Arc;
use tanda_core::types::Shape;
use tanda_core::value::Record;
use tanda_core::{Error, Type, Value};
use tanda_db::Database;

pub fn sql(text: &str) -> Arc<str> {
    Arc::from(text)
}

pub fn record(fields: &[(&str, Value)]) -> Value {
    let names = fields.iter().map(|(n, _)| Arc::from(*n)).collect();
    Value::Record(Arc::new(Record { name: None, names, fields: fields.iter().map(|(_, v)| v.clone()).collect() }))
}

pub fn shape(fields: &[(&str, Type)]) -> Type {
    Type::Record(Arc::new(Shape {
        name: None,
        args: vec![],
        fields: fields.iter().map(|(n, t)| (Arc::from(*n), t.clone())).collect(),
        defaults: Default::default(),
        guard: Default::default(),
    }))
}

pub fn option(ty: Type) -> Type {
    Type::Option(Box::new(ty))
}

pub fn go() -> Result<(), Error> {
    Ok(())
}

pub trait Short {
    fn q(&self, text: &str, given: Value, ty: Type) -> Result<String, Error>;
    fn r(&self, text: &str, given: Value) -> Result<i64, Error>;
}

impl Short for Database {
    fn q(&self, text: &str, given: Value, ty: Type) -> Result<String, Error> {
        self.query(&sql(text), &given, &ty, &go).map(|v| tanda_std::text(&v))
    }
    fn r(&self, text: &str, given: Value) -> Result<i64, Error> {
        self.run(&sql(text), &given, &go)
    }
}

#[track_caller]
pub fn fails<T: std::fmt::Debug>(result: Result<T, Error>, code: &str, part: &str) {
    let e = result.unwrap_err();
    assert!(e.code == code && e.msg.contains(part), "{e}");
}
