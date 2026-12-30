//! The builtins that only need their arguments: numbers, text, data, lists and maps.
//!
//! `lookup` finds one by its name in `tanda_core::builtins`. The checker has already made sure that the arguments fit, so a value of another
//! kind is reported as an error of the language itself and never as a panic.
use std::collections::HashMap;
use std::sync::OnceLock;
use tanda_core::{builtins, Error, Type, Value};

mod basic;
mod binary;
mod bits;
mod bytes;
mod csv;
pub mod floats;
mod format;
mod json;
mod lists;
mod maps;
mod obj;
mod read;
mod regexes;
pub mod rules;
mod scan;
mod show;
pub mod ssr;
mod strings;
#[cfg(test)]
mod tests;
mod toml;
pub mod view;
pub mod web;
mod yaml;

pub use basic::compare;
pub use csv::{read_records, Cell, Records};
pub use format::{check_format, format};
pub use show::{float as write_float, text, to_data, to_json};
pub use strings::{parse_float, parse_int};
pub use view::{writer as view_writer, ViewFn};

/// `text.json::<T>()`, for data that the host finds inside of other data
pub fn read_json(text: &str, ty: &tanda_core::Type) -> Result<Value, Error> {
    json::read(text, &read::plan(ty)?)
}

pub type PureFn = fn(&[Value], &[Type]) -> Result<Value, Error>;
/// Gets the present value of the changed place, and the other arguments.
pub type ChangeFn = fn(&mut Value, &[Value]) -> Result<Value, Error>;

#[derive(Clone, Copy)]
pub enum Lib {
    Pure(PureFn),
    Change(ChangeFn),
}

/// The code of a builtin with `Run::Pure`.
pub fn lookup(name: &str) -> Option<Lib> {
    static INDEX: OnceLock<HashMap<&str, Lib>> = OnceLock::new();
    INDEX.get_or_init(|| tables().copied().collect()).get(name).copied()
}

type Table = &'static [(&'static str, Lib)];

fn tables() -> impl Iterator<Item = &'static (&'static str, Lib)> {
    [
        basic::TABLE,
        bits::TABLE,
        strings::TABLE,
        bytes::TABLE,
        binary::TABLE,
        regexes::TABLE,
        read::TABLE,
        show::TABLE,
        lists::TABLE,
        maps::TABLE,
        web::TABLE,
        ssr::TABLE,
        view::TABLE,
    ]
    .into_iter()
    .flatten()
}

/// The largest text or data that a builtin makes.
const MAX_BYTES: usize = if cfg!(test) { 4 << 20 } else { 256 << 20 };
/// The most values that a builtin puts in one list or map, at any depth.
pub const MAX_ITEMS: usize = if cfg!(test) { 1_000_000 } else { 10_000_000 };

type Res = Result<Value, Error>;

fn bad(msg: impl Into<String>) -> Error {
    Error::new("R004", msg)
}

/// Refuses a text of this many bytes before it is made.
fn room(bytes: usize) -> Result<(), Error> {
    if bytes > MAX_BYTES {
        return Err(Error::new("R009", format!("the result is larger than {} MB", MAX_BYTES >> 20)));
    }
    Ok(())
}

/// Refuses a list of this many values before it is made.
fn count(items: usize) -> Result<(), Error> {
    if items > MAX_ITEMS {
        return Err(Error::new("R009", format!("a list of more than {MAX_ITEMS} values")));
    }
    Ok(())
}

/// Makes a list from an iterator whose length is not known, for the builtin with this name.
fn collect(name: &str, items: impl Iterator<Item = Value>) -> Res {
    let list: Vec<Value> = items.take(MAX_ITEMS + 1).collect();
    if list.len() > MAX_ITEMS {
        return Err(builtins::too_many(name, MAX_ITEMS));
    }
    Ok(Value::list(list))
}

/// What a value is, for messages.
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

/// An argument that the checker should not have let through.
fn wrong(expected: &str, found: Option<&Value>) -> Error {
    bad(format!("expected {expected}, found {}", found.map_or("nothing", kind)))
}

fn arg(args: &[Value], i: usize) -> Result<&Value, Error> {
    args.get(i).ok_or_else(|| wrong("an argument", None))
}

macro_rules! getters {
    ($($name:ident $variant:ident $ty:ty, $label:literal;)*) => {$(
        fn $name(args: &[Value], i: usize) -> Result<$ty, Error> {
            match args.get(i) {
                Some(Value::$variant(x)) => Ok(x),
                other => Err(wrong($label, other)),
            }
        }
    )*};
}
getters! {
    string Str &str, "Str";
    bytes Bytes &[u8], "Bytes";
    list List &std::sync::Arc<Vec<Value>>, "a list";
    map Map &std::sync::Arc<tanda_core::value::Map>, "a map";
}

fn int(args: &[Value], i: usize) -> Result<i64, Error> {
    match args.get(i) {
        Some(Value::Int(x)) => Ok(*x),
        other => Err(wrong("Int", other)),
    }
}

fn float(args: &[Value], i: usize) -> Result<f64, Error> {
    match args.get(i) {
        Some(Value::Float(x)) => Ok(*x),
        other => Err(wrong("Float", other)),
    }
}

/// A size or position that may not be negative.
fn size(args: &[Value], i: usize) -> Result<usize, Error> {
    let n = int(args, i)?;
    usize::try_from(n).map_err(|_| Error::new("R002", format!("{n} is negative")))
}

/// Text in a message: quoted, on one line and not long.
fn quote(text: &str) -> String {
    let short: String = text.chars().take(60).collect();
    let mut out = String::new();
    show::quoted(&mut out, &short);
    if short.len() < text.len() {
        out.insert_str(out.len() - 1, "...");
    }
    out
}
