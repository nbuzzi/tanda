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

/// A number without a sign from `size` bytes at `at`, with the smallest part first when `little`.
fn number(args: &[Value], little: bool) -> Result<Value, Error> {
    let (data, at, len) = (bytes(args, 0)?, size(args, 1)?, int(args, 2)?);
    if !(1..=8).contains(&len) {
        return Err(bad(format!("a number has 1 to 8 bytes, not {len}")));
    }
    let part = at.checked_add(len as usize).and_then(|end| data.get(at..end));
    let part = part.ok_or_else(|| Error::new("R002", format!("{len} bytes at {at} are outside of {} bytes", data.len())))?;
    let join = |n: u64, b: &u8| n << 8 | u64::from(*b);
    let n = if little { part.iter().rev().fold(0, join) } else { part.iter().fold(0, join) };
    i64::try_from(n).map(Value::Int).map_err(|_| Error::new("R001", format!("the number at byte {at} is too large for Int")))
}
