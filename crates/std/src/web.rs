//! Pure HTTP response builders: `http_json`, `http_text`, `http_response`.
use crate::{arg, string, wrong, Lib, Table};
use std::sync::{Arc, OnceLock};
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("http_json", Lib::Pure(|a, _| http_json(int_status(arg(a, 0)?)?, arg(a, 1)?))),
    ("http_text", Lib::Pure(|a, _| http_text(int_status(arg(a, 0)?)?, string(a, 1)?))),
    ("http_response", Lib::Pure(|a, _| http_response(int_status(arg(a, 0)?)?, string(a, 1)?, map(arg(a, 2)?)?))),
];

pub(crate) fn int_status(value: &Value) -> Result<i64, Error> {
    let Value::Int(status) = *value else { return Err(wrong("Int", Some(value))) };
    if !(100..=599).contains(&status) {
        return Err(Error::new("R001", format!("HTTP status {status} must be between 100 and 599")));
    }
    Ok(status)
}

fn map(value: &Value) -> Result<Arc<Map>, Error> {
    match value {
        Value::Map(m) => Ok(m.clone()),
        other => Err(wrong("a map of headers", Some(other))),
    }
}

pub(crate) fn response_record(status: i64, body: String, headers: Arc<Map>) -> Value {
    type Shape = (Arc<str>, Arc<[Arc<str>]>);
    static NAMES: OnceLock<Shape> = OnceLock::new();
    let (label, names) = NAMES
        .get_or_init(|| {
            let names: Arc<[Arc<str>]> = match tanda_core::types::record("HttpResponse") {
                Some(tanda_core::Type::Record(shape)) => shape.fields.iter().map(|(n, _)| n.clone()).collect(),
                _ => Arc::from([]),
            };
            (Arc::from("HttpResponse"), names)
        })
        .clone();
    Value::Record(Arc::new(Record { name: Some(label), names, fields: vec![Value::Int(status), Value::str(body), Value::Map(headers)] }))
}

pub(crate) fn content_type(value: &'static str) -> Arc<Map> {
    let mut headers = Map::default();
    headers.insert(Key(Value::str("Content-Type")), Value::str(value));
    Arc::new(headers)
}

fn http_json(status: i64, value: &Value) -> Result<Value, Error> {
    let body = crate::show::written(value, false)?;
    Ok(response_record(status, body, content_type("application/json")))
}

fn http_text(status: i64, body: &str) -> Result<Value, Error> {
    Ok(response_record(status, body.to_string(), content_type("text/plain; charset=utf-8")))
}

fn http_response(status: i64, body: &str, headers: Arc<Map>) -> Result<Value, Error> {
    Ok(response_record(status, body.to_string(), headers))
}
