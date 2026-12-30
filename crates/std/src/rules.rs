//! Compares values with the rules of their structs. What does not fit gets a message under its place: `email`, or `items[2].units`.
use crate::{regexes, text};
use std::sync::Arc;
use tanda_core::rules::{Demand, Number, Rule, Rules};
use tanda_core::value::{Key, Map};
use tanda_core::{Error, Value};

/// More than this many mistakes nobody reads, and a visitor who sends a million of them gets no answer of that size.
const MOST: usize = 50;
/// Only JSON without a type nests deeper than its struct says, and rules stand on structs.
const DEEP: usize = 64;

/// Are there enough mistakes to say?
pub fn full(out: &Map) -> bool {
    out.len() >= MOST
}

/// Checks a pattern of `@pattern` before the program runs.
pub fn check_pattern(pattern: &str) -> Result<(), Error> {
    regexes::fits(pattern, "").map(|_| ())
}

/// Every mistake in this value and in what is inside of it, for the rules of fields. The functions of `@check` are for the machine.
pub fn mistakes(all: &[Rules], value: &Value) -> Result<Map, Error> {
    let mut out = Map::default();
    look(all, value, 0, &mut String::new(), &mut out)?;
    Ok(out)
}

/// The mistakes in one field of the struct with this name, and in what is inside of it
pub fn one(all: &[Rules], of: Option<&str>, name: &Arc<str>, value: &Value, out: &mut Map) -> Result<(), Error> {
    let own = all.iter().find(|rules| Some(&*rules.of) == of).and_then(|rules| rules.fields.iter().find(|(n, _)| n == name));
    if let Some(why) = own.map_or(Ok(None), |(_, asked)| field(asked, value))? {
        out.insert(Key(Value::Str(name.clone())), Value::str(why));
    }
    look(all, value, 1, &mut name.to_string(), out)
}

/// The rules of the struct that this value is one of
pub fn of<'a>(all: &'a [Rules], value: &Value) -> Option<&'a Rules> {
    let Value::Record(record) = value else { return None };
    let name = record.name.as_deref()?;
    all.iter().find(|rules| *rules.of == *name)
}

/// Calls `each` for every value inside of this one that can have rules, with its place.
pub fn inside<E>(value: &Value, at: &mut String, each: &mut dyn FnMut(&Value, &mut String) -> Result<(), E>) -> Result<(), E> {
    let mut go = |value: &Value, step: &str, at: &mut String| {
        let end = at.len();
        at.push_str(step);
        let result = each(value, at);
        at.truncate(end);
        result
    };
    match value {
        Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => go(inner, "", at),
        Value::Record(record) => {
            for (name, field) in record.names.iter().zip(&record.fields) {
                let dot = if at.is_empty() { "" } else { "." };
                go(field, &format!("{dot}{name}"), at)?;
            }
            Ok(())
        }
        Value::List(items) => items.iter().enumerate().try_for_each(|(i, item)| go(item, &format!("[{i}]"), at)),
        // As in JSON: `{"Card": {...}}`, or with several values `{"Card": [...]}`.
        Value::Enum(one) => {
            // Nobody sees which type is behind an interface.
            let name = one.of.variants.get(one.variant as usize).filter(|_| !one.of.interface).map_or("", |(name, _)| name);
            let dot = if at.is_empty() || name.is_empty() { "" } else { "." };
            one.args.iter().enumerate().try_for_each(|(i, item)| {
                let place = if one.args.len() == 1 { String::new() } else { format!("[{i}]") };
                go(item, &format!("{dot}{name}{place}"), at)
            })
        }
        Value::Tuple(items) => items.iter().enumerate().try_for_each(|(i, item)| go(item, &format!("[{i}]"), at)),
        Value::Map(map) => map.iter().try_for_each(|(key, item)| go(item, &format!("[{}]", short(&text(&key.0))), at)),
        _ => Ok(()),
    }
}

/// The keys of a map come from the visitor too, and they are repeated in every message about what is inside.
fn short(key: &str) -> String {
    let mut cut: String = key.chars().take(40).collect();
    if cut.len() < key.len() {
        cut.push_str("...");
    }
    cut
}

fn look(all: &[Rules], value: &Value, deep: usize, at: &mut String, out: &mut Map) -> Result<(), Error> {
    if full(out) || simple(value, deep) {
        return Ok(());
    }
    if let (Some(rules), Value::Record(record)) = (of(all, value), value) {
        for (name, asked) in &rules.fields {
            let Some(i) = record.names.iter().position(|n| n == name) else { continue };
            if let Some(why) = field(asked, &record.fields[i])? {
                let dot = if at.is_empty() { "" } else { "." };
                out.insert(Key(Value::str(format!("{at}{dot}{name}"))), Value::str(why));
            }
        }
    }
    inside(value, at, &mut |value, at| look(all, value, deep + 1, at, out))
}

/// Is there nothing with rules inside? Texts and numbers have none, and a list of a million of them is not walked: all items of a list
/// have the same type.
pub fn simple(value: &Value, deep: usize) -> bool {
    match value {
        _ if deep > DEEP => true,
        Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Bool(_) | Value::Bytes(_) => true,
        Value::List(items) => items.first().is_none_or(|item| simple(item, deep + 1)),
        _ => false,
    }
}

/// What is wrong with one field: the first rule that it breaks.
pub fn field(rules: &[Rule], value: &Value) -> Result<Option<String>, Error> {
    let value = match value {
        // Whether it may be missing is said by its type.
        Value::None => return Ok(None),
        Value::Some(inner) => inner,
        value => value,
    };
    for rule in rules {
        if let Some(why) = broken(&rule.asks, value)? {
            return Ok(Some(rule.says.as_ref().map_or(why, |says| says.to_string())));
        }
    }
    Ok(None)
}

fn broken(asks: &Demand, value: &Value) -> Result<Option<String>, Error> {
    let string = if let Value::Str(text) = value { &**text } else { "" };
    let wrong = |is: bool, why: &str| is.then(|| why.to_string());
    Ok(match asks {
        Demand::Min(least) => measure(value).and_then(|(size, what)| match what {
            _ if !below(size, *least) => None,
            None => Some(format!("it is less than {least}")),
            Some(_) if size == Number::Int(0) => Some("it is empty".into()),
            Some(what) => Some(format!("it has fewer than {least} {}", many(what, *least))),
        }),
        Demand::Max(most) => measure(value).and_then(|(size, what)| match what {
            _ if !below(*most, size) => None,
            None => Some(format!("it is more than {most}")),
            Some(what) => Some(format!("it has more than {most} {}", many(what, *most))),
        }),
        Demand::Pattern(pattern) => wrong(!regexes::fits(pattern, string)?, "it does not have the right form"),
        Demand::Filled => wrong(string.trim().is_empty(), "it is empty"),
        Demand::Email => wrong(!is_email(string), "it is no e-mail address"),
        Demand::Url => wrong(!is_url(string), "it is no web address"),
    })
}

fn many(what: &str, n: Number) -> String {
    if n == Number::Int(1) {
        what.to_string()
    } else {
        format!("{what}s")
    }
}

/// A number itself, or how long something is, and of what
fn measure(value: &Value) -> Option<(Number, Option<&'static str>)> {
    let long = |n: usize| Number::Int(n as i64);
    Some(match value {
        Value::Int(n) => (Number::Int(*n), None),
        Value::Float(n) => (Number::Float(*n), None),
        Value::Str(text) => (long(text.chars().count()), Some("character")),
        Value::List(items) => (long(items.len()), Some("item")),
        Value::Map(map) => (long(map.len()), Some("item")),
        _ => return None,
    })
}

/// NaN is below everything and above everything: it fits no rule about a number.
fn below(a: Number, b: Number) -> bool {
    match (a, b) {
        (Number::Int(a), Number::Int(b)) => a < b,
        (a, b) => a.float().partial_cmp(&b.float()).is_none_or(|order| order.is_lt()),
    }
}

/// One `@`, something before it, and a name with a dot behind it. Whether anybody reads it only a mail can tell.
fn is_email(text: &str) -> bool {
    let Some((who, host)) = text.rsplit_once('@') else { return false };
    let known = |c: char| c.is_alphanumeric() || "!#$%&'*+/=?^_`{|}~-.".contains(c);
    let part = |part: &str| {
        !part.is_empty()
            && part.len() <= 63
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    let dots = !who.starts_with('.') && !who.ends_with('.') && !who.contains("..");
    text.len() <= 254
        && !who.is_empty()
        && who.len() <= 64
        && dots
        && who.chars().all(known)
        && host.contains('.')
        && host.split('.').all(part)
}

/// `https://` or `http://` with a host. Not `javascript:` and what else a browser would run.
fn is_url(text: &str) -> bool {
    let known = !text.chars().any(|c| c.is_control() || c.is_whitespace());
    known && tanda_core::net::is_web(text)
}

/// A map with what `@check` of the same value said, for places that have no mistake yet.
pub fn add(out: &mut Map, at: &str, said: &Arc<Map>) {
    for (name, why) in said.iter() {
        if full(out) {
            return;
        }
        let name = text(&name.0);
        let dot = if at.is_empty() || name.is_empty() { "" } else { "." };
        let key = Key(Value::str(format!("{at}{dot}{name}")));
        if !out.contains_key(&key) {
            out.insert(key, why.clone());
        }
    }
}
