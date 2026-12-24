//! Numbers, order, time, Option and Result.
use crate::{arg, float, floats, int, string, wrong, Lib, Table};
use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};
use tanda_core::value::text_order;
use tanda_core::work::went;
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("min", Lib::Pure(|a, _| Ok(if compare(arg(a, 1)?, arg(a, 0)?).is_lt() { a[1].clone() } else { a[0].clone() }))),
    ("max", Lib::Pure(|a, _| Ok(if compare(arg(a, 1)?, arg(a, 0)?).is_gt() { a[1].clone() } else { a[0].clone() }))),
    ("now", Lib::Pure(|_, _| Ok(Value::Int(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64))))),
    ("date", Lib::Pure(|a, _| date(int(a, 0)?).map(Value::str))),
    ("path_join", Lib::Pure(|a, _| path_join(string(a, 0)?, string(a, 1)?))),
    ("int.abs", Lib::Pure(|a, _| int(a, 0)?.checked_abs().map(Value::Int).ok_or_else(|| out_of_range("abs")))),
    ("int.pow", Lib::Pure(|a, _| power(int(a, 0)?, int(a, 1)?).map(Value::Int))),
    ("int.float", Lib::Pure(|a, _| Ok(Value::Float(int(a, 0)? as f64)))),
    ("float.abs", Lib::Pure(|a, _| Ok(Value::Float(float(a, 0)?.abs())))),
    ("float.sqrt", Lib::Pure(|a, _| Ok(Value::Float(float(a, 0)?.sqrt())))),
    ("float.pow", Lib::Pure(|a, _| Ok(Value::Float(floats::pow(float(a, 0)?, float(a, 1)?))))),
    ("float.sin", Lib::Pure(|a, _| Ok(Value::Float(floats::sin(float(a, 0)?))))),
    ("float.cos", Lib::Pure(|a, _| Ok(Value::Float(floats::cos(float(a, 0)?))))),
    ("float.tan", Lib::Pure(|a, _| Ok(Value::Float(floats::tan(float(a, 0)?))))),
    ("float.ln", Lib::Pure(|a, _| Ok(Value::Float(floats::ln(float(a, 0)?))))),
    ("float.log2", Lib::Pure(|a, _| Ok(Value::Float(floats::log2(float(a, 0)?))))),
    ("float.log10", Lib::Pure(|a, _| Ok(Value::Float(floats::log10(float(a, 0)?))))),
    ("float.exp", Lib::Pure(|a, _| Ok(Value::Float(floats::exp(float(a, 0)?))))),
    ("float.atan2", Lib::Pure(|a, _| Ok(Value::Float(floats::atan2(float(a, 0)?, float(a, 1)?))))),
    ("float.floor", Lib::Pure(|a, _| whole(float(a, 0)?.floor()))),
    ("float.ceil", Lib::Pure(|a, _| whole(float(a, 0)?.ceil()))),
    ("float.round", Lib::Pure(|a, _| whole(float(a, 0)?.round()))),
    ("float.fixed", Lib::Pure(|a, _| crate::format::decimals(float(a, 0)?, int(a, 1)?).map(Value::str))),
    ("option.is_some", Lib::Pure(|a, _| Ok(Value::Bool(option(a)?.is_some())))),
    ("option.is_none", Lib::Pure(|a, _| Ok(Value::Bool(option(a)?.is_none())))),
    ("option.or", Lib::Pure(|a, _| Ok(option(a)?.unwrap_or(arg(a, 1)?).clone()))),
    (
        "option.expect",
        Lib::Pure(|a, _| match option(a)? {
            Some(v) => Ok(v.clone()),
            None => Err(Error::new("R008", string(a, 1)?)),
        }),
    ),
    (
        "option.ok_or",
        Lib::Pure(|a, _| {
            Ok(match option(a)? {
                Some(v) => Value::Ok(v.clone().into()),
                None => Value::Err(arg(a, 1)?.clone().into()),
            })
        }),
    ),
    ("result.is_ok", Lib::Pure(|a, _| Ok(Value::Bool(result(a)?.is_ok())))),
    ("result.is_err", Lib::Pure(|a, _| Ok(Value::Bool(result(a)?.is_err())))),
    ("result.or", Lib::Pure(|a, _| Ok(result(a)?.unwrap_or(arg(a, 1)?).clone()))),
    ("result.ok", Lib::Pure(|a, _| Ok(Value::option(result(a)?.ok().cloned())))),
    ("result.err", Lib::Pure(|a, _| Ok(Value::option(result(a)?.err().cloned())))),
];

fn option(args: &[Value]) -> Result<Option<&Value>, Error> {
    match args.first() {
        Some(Value::None) => Ok(None),
        Some(Value::Some(v)) => Ok(Some(v)),
        other => Err(wrong("an Option", other)),
    }
}

fn result(args: &[Value]) -> Result<Result<&Value, &Value>, Error> {
    match args.first() {
        Some(Value::Ok(v)) => Ok(Ok(v)),
        Some(Value::Err(e)) => Ok(Err(e)),
        other => Err(wrong("a Result", other)),
    }
}

/// `Value::order`, and different kinds inside of Json data have an order as well, so that sorting them is well defined.
/// It means nothing when `work::over`.
pub fn compare(a: &Value, b: &Value) -> Ordering {
    order(a, b, true)
}

/// Without `counts` the clock is not looked at, so the order always makes sense. That is only for what is `simple`.
pub fn order(a: &Value, b: &Value, counts: bool) -> Ordering {
    fn rank(value: &Value) -> u8 {
        match value {
            Value::Null | Value::None | Value::Unit => 0,
            Value::Bool(_) => 1,
            Value::Int(_) | Value::Float(_) => 2,
            Value::Str(_) => 3,
            Value::List(_) | Value::Tuple(_) => 4,
            Value::Map(_) => 5,
            _ => 6,
        }
    }
    let all = |a: &[Value], b: &[Value]| {
        if counts && !went(1 + a.len().min(b.len())) {
            return Ordering::Equal;
        }
        a.iter().zip(b).map(|(x, y)| order(x, y, counts)).find(|o| o.is_ne()).unwrap_or_else(|| a.len().cmp(&b.len()))
    };
    match (a, b) {
        (Value::Int(a), Value::Int(b)) => a.cmp(b),
        (Value::Str(a), Value::Str(b)) if counts => text_order(a, b),
        (Value::Str(a), Value::Str(b)) => a.cmp(b),
        (Value::Int(a), Value::Float(b)) => mixed(*a, *b),
        (Value::Float(a), Value::Int(b)) => mixed(*b, *a).reverse(),
        (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => all(a, b),
        (Value::Record(a), Value::Record(b)) => all(&a.fields, &b.fields),
        (Value::Enum(a), Value::Enum(b)) => a.variant.cmp(&b.variant).then_with(|| all(&a.args, &b.args)),
        (Value::Some(a), Value::Some(b)) => order(a, b, counts),
        _ => rank(a).cmp(&rank(b)).then_with(|| a.order(b)),
    }
}

/// Sorts, and equal ones keep their order. The sort of the standard library cannot be stopped, and it may panic when the time ends within
/// it and the order stops making sense. So it only gets short parts, and only when the caller says that this is `quick`, because all of it
/// is `simple`. The rest is merged here. `order` is the one above, of the items or of their keys, and `take` moves an item out of its
/// place. The result means nothing when `work::over`.
pub fn sorted<T>(mut items: Vec<T>, quick: bool, order: impl Fn(&T, &T, bool) -> Ordering, take: impl Fn(&mut T) -> T) -> Vec<T> {
    let mut run = if quick { SORTED } else { 1 };
    if quick {
        for part in items.chunks_mut(run) {
            if !went(part.len()) {
                return items;
            }
            part.sort_by(|a, b| order(a, b, false));
        }
    }
    while run < items.len() {
        let mut out = Vec::with_capacity(items.len());
        for start in (0..items.len()).step_by(run * 2) {
            let (middle, end) = (items.len().min(start + run), items.len().min(start + run * 2));
            let (mut a, mut b) = (start, middle);
            // Nothing to do when all of the first part comes before the second one.
            if a < middle && b < end && order(&items[middle - 1], &items[middle], true).is_gt() {
                while a < middle && b < end {
                    let from = if order(&items[b], &items[a], true).is_lt() { &mut b } else { &mut a };
                    out.push(take(&mut items[*from]));
                    *from += 1;
                    if out.len() % LOOK == 0 && !went(LOOK) {
                        return items;
                    }
                }
            }
            out.extend(items[a..middle].iter_mut().map(&take));
            out.extend(items[b..end].iter_mut().map(&take));
        }
        if !went(1) {
            return items;
        }
        items = out;
        run *= 2;
    }
    items
}

/// What the standard library sorts at once, and how many items are merged between two counts
const SORTED: usize = 1 << 18;
const LOOK: usize = 4096;

/// Whether comparing it is quick: a short text, a number, or a few of them together.
pub fn simple(value: &Value) -> bool {
    fn fits(value: &Value, left: &mut usize) -> bool {
        let size = match value {
            Value::Str(text) => 1 + text.len() / 64,
            Value::List(items) | Value::Tuple(items) => 1 + items.len(),
            Value::Bool(_) | Value::Int(_) | Value::Float(_) => 1,
            _ => return false,
        };
        let Some(rest) = left.checked_sub(size) else { return false };
        *left = rest;
        match value {
            Value::List(items) | Value::Tuple(items) => items.iter().all(|item| fits(item, left)),
            _ => true,
        }
    }
    fits(value, &mut 16)
}

/// Compares without losing digits of the Int. An Int comes before the equal Float, and NaN is at its end of the numbers.
fn mixed(a: i64, b: f64) -> Ordering {
    if b.is_nan() {
        return if b.is_sign_negative() { Ordering::Greater } else { Ordering::Less };
    }
    if b >= TWO_63 {
        return Ordering::Less;
    }
    if b < -TWO_63 {
        return Ordering::Greater;
    }
    a.cmp(&(b.floor() as i64)).then(Ordering::Less)
}

const TWO_63: f64 = 9_223_372_036_854_775_808.0;

fn out_of_range(what: &str) -> Error {
    Error::new("R001", format!("{what} does not fit in Int"))
}

fn whole(x: f64) -> Result<Value, Error> {
    if (-TWO_63..TWO_63).contains(&x) {
        return Ok(Value::Int(x as i64));
    }
    Err(out_of_range(&x.to_string()))
}

fn power(base: i64, exponent: i64) -> Result<i64, Error> {
    if exponent < 0 {
        return Err(Error::new("R001", format!("the exponent {exponent} is negative; use Float for that")));
    }
    let small = match base {
        0 | 1 if exponent > 0 => return Ok(base),
        -1 => return Ok(if exponent % 2 == 0 { 1 } else { -1 }),
        _ => u32::try_from(exponent).ok(),
    };
    small.and_then(|e| base.checked_pow(e)).ok_or_else(|| out_of_range(&format!("{base}.pow({exponent})")))
}

/// UTC. Years 0 to 9999, which is what the form with four digits can show.
fn date(seconds: i64) -> Result<String, Error> {
    if !(-62_167_219_200..253_402_300_800).contains(&seconds) {
        return Err(Error::new("R001", format!("{seconds} seconds is not in the years 0 to 9999")));
    }
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days since 0000-03-01, in eras of 400 years, so that a leap day is always the last day of a year.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    Ok(format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60))
}

fn path_join(a: &str, b: &str) -> Result<Value, Error> {
    crate::room(a.len() + b.len() + 1)?;
    if a.is_empty() || b.is_empty() {
        return Ok(Value::str(if a.is_empty() { b } else { a }));
    }
    Ok(Value::str(format!("{}/{}", a.trim_end_matches('/'), b.trim_start_matches('/'))))
}
