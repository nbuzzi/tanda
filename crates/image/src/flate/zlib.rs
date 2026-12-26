//! The wrapper of zlib (RFC 1950): two bytes in front of deflate data, and the Adler-32 of the plain data behind it.
use super::{adler32, deflate, inflate_part};
use crate::{broken, count, Error};

/// Unpacks zlib data. The header and the checksum are checked, nothing may follow, and more than `limit` bytes is `Error::Limit`.
pub fn decode(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let [method, flags, rest @ ..] = data else { return broken("the zlib data is too short to have a header") };
    if method & 15 != 8 {
        return broken(format!("the zlib data has the compression method {}, and only 8 exists", method & 15));
    }
    if method >> 4 > 7 {
        return broken(format!("the zlib data has a window of 2^{} bytes, and at most 2^15 are possible", (method >> 4) + 8));
    }
    if (u16::from(*method) << 8 | u16::from(*flags)) % 31 != 0 {
        return broken("the zlib data has a header whose check does not agree");
    }
    if flags & 0x20 != 0 {
        return Err(Error::Unsupported("the zlib data needs a dictionary that only its writer has".into()));
    }
    let (out, used) = inflate_part(rest, limit)?;
    let Some(sum) = rest.get(used..used + 4) else { return broken("the zlib data ends too early: its checksum is missing") };
    if u32::from_be_bytes([sum[0], sum[1], sum[2], sum[3]]) != adler32(&out) {
        return broken("the zlib data has a wrong Adler-32 checksum: it is damaged");
    }
    if rest.len() > used + 4 {
        return broken(format!("the zlib data has {} after its end", count(rest.len() - used - 4, "byte")));
    }
    Ok(out)
}

/// Packs `data` as zlib data: the header for a window of 32768 bytes, deflate, and the Adler-32 of `data`.
pub fn encode(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x9C];
    out.extend_from_slice(&deflate(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}
