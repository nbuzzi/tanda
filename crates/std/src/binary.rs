//! Making Bytes: numbers of several bytes in both orders, lists of bytes and hexadecimal. And the way back for Float, whose size is 4 or 8.
//!
//! Every NaN is written and read as the same one, because processors disagree about its bits.
use crate::bytes::{part, width};
use crate::{bad, float, floats, int, list, quote, string, Lib, Table};
use std::sync::Arc;
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("int.bytes_be", Lib::Pure(|a, _| whole(a, false))),
    ("int.bytes_le", Lib::Pure(|a, _| whole(a, true))),
    ("float.bytes_be", Lib::Pure(|a, _| broken(a, false))),
    ("float.bytes_le", Lib::Pure(|a, _| broken(a, true))),
    ("bytes.float_be", Lib::Pure(|a, _| read(a, false))),
    ("bytes.float_le", Lib::Pure(|a, _| read(a, true))),
    ("list.bytes", Lib::Pure(|a, _| small(list(a, 0)?))),
    ("str.unhex", Lib::Pure(|a, _| unhex(string(a, 0)?))),
];

fn made(data: Vec<u8>) -> Value {
    Value::Bytes(Arc::new(data))
}

/// The lowest `size` bytes of `bits`, with the smallest part first when `little`.
fn ordered(bits: u64, size: usize, little: bool) -> Value {
    made(if little { bits.to_le_bytes()[..size].to_vec() } else { bits.to_be_bytes()[8 - size..].to_vec() })
}

/// Any number that these bytes can hold, with a sign or without one.
fn whole(args: &[Value], little: bool) -> Result<Value, Error> {
    let (n, size) = (int(args, 0)?, width(int(args, 1)?)?);
    let bits = 8 * size as u32;
    if size < 8 && !(-(1 << (bits - 1))..1 << bits).contains(&n) {
        let unit = if size == 1 { "byte" } else { "bytes" };
        return Err(Error::new("R001", format!("{n} does not fit in {size} {unit}")));
    }
    Ok(ordered(n as u64, size, little))
}

fn float_width(size: i64) -> Result<usize, Error> {
    match size {
        4 | 8 => Ok(size as usize),
        _ => Err(bad(format!("a Float has 4 or 8 bytes, not {size}"))),
    }
}

/// In 4 bytes it is the nearest one that they can hold.
fn broken(args: &[Value], little: bool) -> Result<Value, Error> {
    let (x, size) = (float(args, 0)?, float_width(int(args, 1)?)?);
    let bits = match size {
        8 if x.is_nan() => floats::NAN.to_bits(),
        8 => x.to_bits(),
        _ if x.is_nan() => 0x7FC00000,
        _ => {
            let short = x as f32;
            if short.is_infinite() && x.is_finite() {
                return Err(Error::new("R001", format!("{x:?} does not fit in 4 bytes")));
            }
            u64::from(short.to_bits())
        }
    };
    Ok(ordered(bits, size, little))
}

fn read(args: &[Value], little: bool) -> Result<Value, Error> {
    let bits = part(args, float_width, little)?;
    let x = if int(args, 2)? == 4 { f64::from(f32::from_bits(bits as u32)) } else { f64::from_bits(bits) };
    Ok(Value::Float(if x.is_nan() { floats::NAN } else { x }))
}

fn small(items: &[Value]) -> Result<Value, Error> {
    let byte = |(i, item): (usize, &Value)| match item {
        Value::Int(n) => u8::try_from(*n).map_err(|_| Error::new("R001", format!("[{i}] is {n}, and a byte is 0 to 255"))),
        other => Err(crate::wrong("Int", Some(other))),
    };
    Ok(made(items.iter().enumerate().map(byte).collect::<Result<_, _>>()?))
}

/// Two digits for each byte. Spaces and line breaks may stand between bytes.
fn unhex(text: &str) -> Result<Value, Error> {
    let mut out = Vec::with_capacity(text.len() / 2);
    let mut chars = text.chars();
    while let Some(a) = chars.by_ref().find(|c| !c.is_ascii_whitespace()) {
        let b = chars.next().ok_or_else(|| bad("not hex: the last byte has only one digit"))?;
        let (Some(high), Some(low)) = (a.to_digit(16), b.to_digit(16)) else {
            return Err(bad(format!("not hex: a byte has two digits, found {}", quote(&format!("{a}{b}")))));
        };
        out.push((high << 4 | low) as u8);
    }
    Ok(made(out))
}
