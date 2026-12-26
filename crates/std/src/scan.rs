//! Finds the next byte that matters in data, eight bytes at a time, and reads the short numbers that most data has.
//!
//! Each function here gives exactly what the plain way gives, which stands beside it in the tests.
use crate::strings;

const ONES: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = 0x8080_8080_8080_8080;
const SPACES: u64 = 0x2020_2020_2020_2020;

/// The high bit of each byte that is `byte`. A byte after the first one that was found can have it wrongly, so only the first counts.
#[inline(always)]
fn equal(word: u64, byte: u8) -> u64 {
    let other = word ^ (ONES * u64::from(byte));
    other.wrapping_sub(ONES) & !other & HIGH
}

/// The high bit of each byte below `limit`, which is at most 128. Again only the first one counts.
#[inline(always)]
fn below(word: u64, limit: u8) -> u64 {
    word.wrapping_sub(ONES * u64::from(limit)) & !word & HIGH
}

macro_rules! first {
    ($(#[$doc:meta])* $name:ident, |$word:ident| $found:expr, $slow:pat) => {
        $(#[$doc])*
        #[inline]
        pub fn $name(bytes: &[u8], mut at: usize) -> usize {
            while let Some(chunk) = bytes.get(at..).and_then(|rest| rest.first_chunk::<8>()) {
                let $word = u64::from_le_bytes(*chunk);
                let found: u64 = $found;
                if found != 0 {
                    return at + (found.trailing_zeros() / 8) as usize;
                }
                at += 8;
            }
            // The last bytes together with some before them, which count as spaces: a space is never looked for.
            if let Some(chunk) = bytes.last_chunk::<8>().filter(|_| at < bytes.len()) {
                let keep = !0u64 << (8 * (at + 8 - bytes.len()));
                let $word = (u64::from_le_bytes(*chunk) & keep) | (SPACES & !keep);
                let found: u64 = $found;
                return bytes.len() - 8 + (found.trailing_zeros() / 8) as usize;
            }
            while let Some(byte) = bytes.get(at) {
                if matches!(byte, $slow) {
                    return at;
                }
                at += 1;
            }
            at
        }
    };
}

first! {
    /// Where the first `"`, `\` or control character is, from `at` on, or the length when there is none: what ends the plain part of a
    /// text of JSON.
    in_json, |word| equal(word, b'"') | equal(word, b'\\') | below(word, 0x20), b'"' | b'\\' | 0..=0x1f
}

first! {
    /// Where the first comma or end of a line is, from `at` on, or the length: what ends a field of CSV without quotes.
    in_csv, |word| equal(word, b',') | equal(word, b'\n') | equal(word, b'\r'), b',' | b'\n' | b'\r'
}

/// What `strings::parse_int` gives. Up to 18 digits, with a minus sign or none, need no look at spaces, signs and overflow.
#[inline]
pub fn int(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let (negative, digits) = match bytes {
        [b'-', rest @ ..] => (true, rest),
        _ => (false, bytes),
    };
    if digits.is_empty() || digits.len() > 18 {
        return strings::parse_int(text);
    }
    let mut n = 0i64;
    for byte in digits {
        let digit = byte.wrapping_sub(b'0');
        if digit > 9 {
            return strings::parse_int(text);
        }
        n = n * 10 + i64::from(digit);
    }
    Some(if negative { -n } else { n })
}

/// 10 to the power of the index. Every one of them is a Float without rounding.
const TENS: [f64; 16] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];

/// What `strings::parse_float` gives. Up to 15 digits with at most one point among them are a whole number below 2^53 divided by a
/// power of ten, both without rounding, so the one division rounds as reading the text does.
#[inline]
pub fn float(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let (negative, rest) = match bytes {
        [b'-', rest @ ..] => (true, rest),
        _ => (false, bytes),
    };
    if rest.len() > 16 {
        return strings::parse_float(text);
    }
    let (mut whole, mut digits, mut after, mut point) = (0u64, 0usize, 0usize, false);
    for byte in rest {
        let digit = byte.wrapping_sub(b'0');
        if digit <= 9 {
            whole = whole * 10 + u64::from(digit);
            digits += 1;
            after += usize::from(point);
        } else if *byte == b'.' && !point {
            point = true;
        } else {
            return strings::parse_float(text);
        }
    }
    if digits == 0 || digits > 15 {
        return strings::parse_float(text);
    }
    let x = whole as f64 / TENS[after];
    Some(if negative { -x } else { x })
}
