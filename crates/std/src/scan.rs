//! Goes over text eight bytes at a time, and reads the common forms of numbers. Each function says the same as a simple loop, which is
//! beside it: tests run the readers in both ways, see `simply`.

const ONES: u64 = 0x0101_0101_0101_0101;
const TOPS: u64 = 0x8080_8080_8080_8080;

/// The highest bit of each byte that is zero. A byte after such a one may be marked by mistake, so only the lowest mark counts.
#[inline(always)]
fn zeros(word: u64) -> u64 {
    word.wrapping_sub(ONES) & !word & TOPS
}

#[inline(always)]
fn equal(word: u64, byte: u8) -> u64 {
    zeros(word ^ (ONES * byte as u64))
}

/// The first position from `at` on with a byte that `is` accepts, or the end. `marks` finds the same bytes in eight at once.
#[inline(always)]
fn find(bytes: &[u8], mut at: usize, marks: impl Fn(u64) -> u64, is: impl Fn(u8) -> bool) -> usize {
    if !simply() {
        while let Some(part) = bytes.get(at..).and_then(|rest| rest.first_chunk::<8>()) {
            let found = marks(u64::from_le_bytes(*part));
            if found != 0 {
                return at + found.trailing_zeros() as usize / 8;
            }
            at += 8;
        }
    }
    while bytes.get(at).is_some_and(|b| !is(*b)) {
        at += 1;
    }
    at
}

/// The end of a field of CSV that has no quotes around it
#[inline]
pub fn field_end(bytes: &[u8], at: usize) -> usize {
    find(bytes, at, |w| equal(w, b',') | equal(w, b'\n') | equal(w, b'\r'), |b| matches!(b, b',' | b'\n' | b'\r'))
}

/// The lines of a text, as `str::lines` gives them
pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at;
        if start == text.len() {
            return None;
        }
        let end = find(text.as_bytes(), start, |w| equal(w, b'\n'), |b| b == b'\n');
        let line = &text[start..end];
        if end == text.len() {
            at = end;
            return Some(line);
        }
        at = end + 1;
        Some(line.strip_suffix('\r').unwrap_or(line))
    })
}

/// The words of a text of ASCII, as `str::split_whitespace` gives them
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    let (bytes, mut at) = (text.as_bytes(), 0);
    let space = |b: &u8| matches!(b, b' ' | b'\t'..=b'\r');
    std::iter::from_fn(move || {
        while bytes.get(at).is_some_and(space) {
            at += 1;
        }
        let start = at;
        while bytes.get(at).is_some_and(|b| !space(b)) {
            at += 1;
        }
        (at > start).then(|| &text[start..at])
    })
}

/// The next byte that JSON does not have as it is inside of a text: `"`, `\` or a control character
#[inline]
pub fn special(bytes: &[u8], at: usize) -> usize {
    let control = |w: u64| w.wrapping_sub(ONES * 0x20) & !w & TOPS;
    find(bytes, at, |w| equal(w, b'"') | equal(w, b'\\') | control(w), |b| b < 0x20 || matches!(b, b'"' | b'\\'))
}

/// Whether JSON has all of a text as it is. For short texts, as most are, the parts that are read at once overlap.
#[inline]
pub fn plain(bytes: &[u8]) -> bool {
    let good = |w: u64| (equal(w, b'"') | equal(w, b'\\') | w.wrapping_sub(ONES * 0x20) & !w & TOPS) == 0;
    match (bytes.first_chunk::<8>(), bytes.last_chunk::<8>(), bytes.first_chunk::<4>(), bytes.last_chunk::<4>()) {
        (Some(a), Some(b), ..) if bytes.len() <= 16 => good(u64::from_le_bytes(*a)) && good(u64::from_le_bytes(*b)),
        (None, _, Some(a), Some(b)) => good(u64::from(u32::from_le_bytes(*a)) << 32 | u64::from(u32::from_le_bytes(*b))),
        _ => special(bytes, 0) == bytes.len(),
    }
}

/// Whether a field of CSV with this text has to stand in quotes
pub fn needs_quotes(text: &str) -> bool {
    let (bytes, mut at) = (text.as_bytes(), 0);
    let marks = |w| equal(w, b',') | equal(w, b'"') | equal(w, b'\n') | equal(w, b'\r') | equal(w, 0xef);
    loop {
        at = find(bytes, at, marks, |b| matches!(b, b',' | b'"' | b'\n' | b'\r' | 0xef));
        match bytes.get(at) {
            None => return false,
            // The first byte of U+FEFF and of other characters
            Some(0xef) if !bytes[at..].starts_with("\u{feff}".as_bytes()) => at += 1,
            Some(_) => return true,
        }
    }
}

/// Up to 18 digits, perhaps with `-`. None says nothing: the text has to be read in the usual way.
#[inline]
pub fn whole(text: &str) -> Option<i64> {
    let (minus, digits) = match text.as_bytes() {
        [b'-', rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    if simply() || digits.is_empty() || digits.len() > 18 {
        return None;
    }
    let mut x = 0;
    for b in digits {
        let digit = b.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        x = x * 10 + digit as i64;
    }
    Some(if minus { -x } else { x })
}

/// Digits, a point and digits, 15 of them at most. Both parts of the division are exact as Float, so its result is the number that is
/// closest to the text, which is what the usual way gives too. None says nothing.
#[inline]
pub fn decimal(text: &str) -> Option<f64> {
    const TENS: [f64; 16] = [1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];
    let (minus, digits) = match text.as_bytes() {
        [b'-', rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    if simply() || digits.len() > 16 {
        return None;
    }
    let (mut x, mut point) = (0u64, None);
    for (i, b) in digits.iter().enumerate() {
        let digit = b.wrapping_sub(b'0');
        if digit <= 9 {
            x = x * 10 + digit as u64;
        } else if *b == b'.' && point.is_none() {
            point = Some(i);
        } else {
            return None;
        }
    }
    let point = point.filter(|at| *at > 0 && at + 1 < digits.len())?;
    let x = x as f64 / TENS[digits.len() - point - 1];
    Some(if minus { -x } else { x })
}

/// Tests turn this on to read everything in the simple way.
#[cfg(test)]
pub fn simply() -> bool {
    SIMPLY.get()
}
#[cfg(test)]
thread_local!(pub static SIMPLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
#[cfg(not(test))]
#[inline(always)]
pub fn simply() -> bool {
    false
}
