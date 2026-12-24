//! Reading TOML into data. Dates and times become text.
use crate::bad;
use std::sync::Arc;
use tanda_core::value::{Key, MAX_LEVELS};
use tanda_core::{Error, Value};
use toml_parser::lexer::TokenKind;
use toml_parser::Source;

pub fn read(text: &str) -> Result<Value, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if levels(text) > MAX_LEVELS {
        return Err(too_deep());
    }
    let table: toml::Table = toml::from_str(text).map_err(|e| problem(text, &e))?;
    data(toml::Value::Table(table), 1)
}

fn too_deep() -> Error {
    Error::new("R009", format!("TOML nested deeper than {MAX_LEVELS} levels"))
}

/// How deep one value is with its key, without the header above it. The parser has a limit for the brackets and another one for the names
/// in a key, so with both a short text makes thousands of levels, and it calls itself for each of them when it lets go of them. So this has
/// to be known before.
fn levels(text: &str) -> usize {
    let (mut around, mut deepest) = (vec![], 1);
    // The levels of what is open, and the same with the tables that the names before `=` make.
    let (mut here, mut value, mut dots) = (1, 1, 0);
    for token in Source::new(text).lex() {
        match token.kind() {
            TokenKind::Dot => dots += 1,
            TokenKind::Equals => (value, dots) = (here + dots, 0),
            TokenKind::LeftSquareBracket | TokenKind::LeftCurlyBracket => {
                around.push(here);
                here = value + 1;
                (value, dots) = (here, 0);
            }
            TokenKind::RightSquareBracket | TokenKind::RightCurlyBracket => {
                here = around.pop().unwrap_or(1);
                (value, dots) = (here, 0);
            }
            TokenKind::Comma | TokenKind::Newline => (value, dots) = (here, 0),
            _ => {}
        }
        deepest = deepest.max(value);
    }
    deepest
}

fn problem(text: &str, error: &toml::de::Error) -> Error {
    // Its own limits, for brackets and for the names in a key
    if ["cannot recurse further; max recursion depth met", "recursion limit"].contains(&error.message()) {
        return Error::new("R009", "TOML nested deeper than 80 levels in one value or one key");
    }
    let place = error.span().map_or(String::new(), |span| {
        let (line, column) = tanda_core::Span::new(span.start, span.end).place(text);
        format!(" {line}:{column}")
    });
    bad(format!("TOML{place}: {}", error.message().replace('\n', ", ")))
}

/// `depth` is how many lists and maps there are with this one, if it is one.
fn data(value: toml::Value, depth: usize) -> Result<Value, Error> {
    if depth > MAX_LEVELS && matches!(value, toml::Value::Array(_) | toml::Value::Table(_)) {
        return Err(too_deep());
    }
    Ok(match value {
        toml::Value::String(s) => Value::str(s),
        toml::Value::Integer(x) => Value::Int(x),
        toml::Value::Float(x) => Value::Float(x),
        toml::Value::Boolean(x) => Value::Bool(x),
        toml::Value::Datetime(x) => Value::str(x.to_string()),
        toml::Value::Array(items) => Value::list(items.into_iter().map(|v| data(v, depth + 1)).collect::<Result<_, _>>()?),
        toml::Value::Table(map) => {
            let entry = |(name, v)| Ok((Key(Value::str(name)), data(v, depth + 1)?));
            Value::Map(Arc::new(map.into_iter().map(entry).collect::<Result<_, Error>>()?))
        }
    })
}
