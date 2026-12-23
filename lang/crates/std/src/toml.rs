//! Reading TOML into data. Dates and times become text.
use crate::bad;
use al_core::value::Key;
use al_core::{Error, Value};
use std::sync::Arc;

pub fn read(text: &str) -> Result<Value, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let table: toml::Table = toml::from_str(text).map_err(|e| problem(text, &e))?;
    Ok(data(toml::Value::Table(table)))
}

fn problem(text: &str, error: &toml::de::Error) -> Error {
    let place = error.span().map_or(String::new(), |span| {
        let (line, column) = al_core::Span::new(span.start, span.end).place(text);
        format!(" {line}:{column}")
    });
    bad(format!("TOML{place}: {}", error.message().replace('\n', ", ")))
}

fn data(value: toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::str(s),
        toml::Value::Integer(x) => Value::Int(x),
        toml::Value::Float(x) => Value::Float(x),
        toml::Value::Boolean(x) => Value::Bool(x),
        toml::Value::Datetime(x) => Value::str(x.to_string()),
        toml::Value::Array(items) => Value::list(items.into_iter().map(data).collect()),
        toml::Value::Table(map) => Value::Map(Arc::new(map.into_iter().map(|(k, v)| (Key(Value::str(k)), data(v))).collect())),
    }
}
