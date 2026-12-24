//! Looking into Bytes: single bytes, numbers of several bytes, and hexadecimal. Positions count bytes from 0.
use crate::{bad, bytes, collect, int, room, size, Lib, Table};
use std::fmt::Write;
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    (
        "bytes.get",
        Lib::Pure(|a, _| {
            let at = usize::try_from(int(a, 1)?).ok();
            Ok(Value::option(at.and_then(|at| bytes(a, 0).ok()?.get(at)).map(|b| Value::Int(i64::from(*b)))))
        }),
    ),
    ("bytes.list", Lib::Pure(|a, _| collect(bytes(a, 0)?.iter().map(|b| Value::Int(i64::from(*b)))))),
    ("bytes.hex", Lib::Pure(|a, _| hex(bytes(a, 0)?))),
    ("bytes.int_be", Lib::Pure(|a, _| number(a, false))),
    ("bytes.int_le", Lib::Pure(|a, _| number(a, true))),
    ("bytes.signed_be", Lib::Pure(|a, _| signed(a, false))),
    ("bytes.signed_le", Lib::Pure(|a, _| signed(a, true))),
];

fn hex(data: &[u8]) -> Result<Value, Error> {
    let len = data.len().saturating_mul(2);
    room(len)?;
    let mut out = String::with_capacity(len);
    for b in data {
        let _ = write!(out, "{b:02x}");
    }
    Ok(Value::str(out))
}

/// How many bytes a whole number may have.
pub fn width(size: i64) -> Result<usize, Error> {
    usize::try_from(size).ok().filter(|n| (1..=8).contains(n)).ok_or_else(|| bad(format!("a number has 1 to 8 bytes, not {size}")))
}

/// The bits in the bytes of `(b, at, size)`, with the smallest part first when `little`. `width` says which sizes there are.
pub fn part(args: &[Value], width: fn(i64) -> Result<usize, Error>, little: bool) -> Result<u64, Error> {
    let (data, at, len) = (bytes(args, 0)?, size(args, 1)?, width(int(args, 2)?)?);
    let part = at.checked_add(len).and_then(|end| data.get(at..end));
    let part = part.ok_or_else(|| Error::new("R002", format!("{len} bytes at {at} are outside of {} bytes", data.len())))?;
    let join = |n: u64, b: &u8| n << 8 | u64::from(*b);
    Ok(if little { part.iter().rev().fold(0, join) } else { part.iter().fold(0, join) })
}

/// A number without a sign.
fn number(args: &[Value], little: bool) -> Result<Value, Error> {
    let n = part(args, width, little)?;
    i64::try_from(n)
        .map(Value::Int)
        .map_err(|_| Error::new("R001", format!("the number at byte {} is too large for Int", int(args, 1).unwrap_or(0))))
}

/// A number in two's complement: the first bit of its largest part is the sign.
fn signed(args: &[Value], little: bool) -> Result<Value, Error> {
    let n = part(args, width, little)?;
    let above = 64 - 8 * width(int(args, 2)?)? as u32;
    Ok(Value::Int((n << above) as i64 >> above))
}
