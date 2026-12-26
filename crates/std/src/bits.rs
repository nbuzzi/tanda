//! The 64 bits of an Int, and sums and products that wrap around, for hashes, checksums and flags. A negative number has the bits of two's
//! complement.
use crate::{int, Lib, Table};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("int.bit_and", Lib::Pure(|a, _| Ok(Value::Int(int(a, 0)? & int(a, 1)?)))),
    ("int.bit_or", Lib::Pure(|a, _| Ok(Value::Int(int(a, 0)? | int(a, 1)?)))),
    ("int.bit_xor", Lib::Pure(|a, _| Ok(Value::Int(int(a, 0)? ^ int(a, 1)?)))),
    ("int.bit_not", Lib::Pure(|a, _| Ok(Value::Int(!int(a, 0)?)))),
    ("int.shl", Lib::Pure(|a, _| left(int(a, 0)?, places(int(a, 1)?)?))),
    ("int.shr", Lib::Pure(|a, _| Ok(Value::Int(int(a, 0)? >> places(int(a, 1)?)?)))),
    ("int.wrapping_add", Lib::Pure(|a, _| Ok(Value::Int(int(a, 0)?.wrapping_add(int(a, 1)?))))),
    ("int.wrapping_mul", Lib::Pure(|a, _| Ok(Value::Int(int(a, 0)?.wrapping_mul(int(a, 1)?))))),
];

fn places(n: i64) -> Result<u32, Error> {
    u32::try_from(n).ok().filter(|n| *n < 64).ok_or_else(|| Error::new("R001", format!("a shift goes 0 to 63 bits, not {n}")))
}

/// `x * 2^n`, and like a product it has to fit: a bit that would be lost, or would change the sign, is an error.
fn left(x: i64, n: u32) -> Result<Value, Error> {
    let shifted = x << n;
    if shifted >> n == x {
        return Ok(Value::Int(shifted));
    }
    // 1.shl(63) does not fit itself.
    let hint = if n < 63 { "; x.wrapping_mul(1.shl(n)) drops the upper bits" } else { "" };
    Err(Error::new("R001", format!("{x}.shl({n}) does not fit in Int{hint}")))
}
