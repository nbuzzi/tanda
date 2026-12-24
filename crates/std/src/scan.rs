//! Finds the next byte that matters in data, eight bytes at a time.
//!
//! Each function here gives exactly what the plain way gives, which stands beside it in the tests.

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
