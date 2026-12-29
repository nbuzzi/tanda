//! Text and bytes. Positions and lengths count characters.
use crate::{arg, bad, bytes, collect, quote, room, size, string, Lib, Res, Table, MAX_BYTES, MAX_ITEMS};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};
use tanda_core::{builtins, Error, Value};

pub const TABLE: Table = &[
    ("str.len", Lib::Pure(|a, _| Ok(Value::Int(length(string(a, 0)?) as i64)))),
    ("str.is_empty", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.is_empty())))),
    ("str.lines", Lib::Pure(|a, _| parts(string(a, 0)?, Cut::Lines))),
    ("str.words", Lib::Pure(|a, _| parts(string(a, 0)?, Cut::Words))),
    ("str.chars", Lib::Pure(|a, _| chars(string(a, 0)?))),
    (
        "str.split",
        Lib::Pure(|a, _| match (string(a, 0)?, separator(a)?) {
            (text, between) if between.len() == 1 => parts(text, Cut::At(between.as_bytes()[0])),
            (text, between) => collect("str.split", text.split(between).map(Value::str)),
        }),
    ),
    (
        "str.split_once",
        Lib::Pure(|a, _| {
            let parts = string(a, 0)?.split_once(separator(a)?);
            Ok(Value::option(parts.map(|(x, y)| Value::Tuple(Arc::new(vec![Value::str(x), Value::str(y)])))))
        }),
    ),
    ("str.trim", Lib::Pure(|a, _| same_or(a, str::trim))),
    ("str.trim_start", Lib::Pure(|a, _| same_or(a, str::trim_start))),
    ("str.trim_end", Lib::Pure(|a, _| same_or(a, str::trim_end))),
    ("str.strip_prefix", Lib::Pure(|a, _| Ok(Value::option(string(a, 0)?.strip_prefix(string(a, 1)?).map(Value::str))))),
    ("str.strip_suffix", Lib::Pure(|a, _| Ok(Value::option(string(a, 0)?.strip_suffix(string(a, 1)?).map(Value::str))))),
    ("str.upper", Lib::Pure(|a, _| case(a, true))),
    ("str.lower", Lib::Pure(|a, _| case(a, false))),
    ("str.contains", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.contains(string(a, 1)?))))),
    ("str.starts_with", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.starts_with(string(a, 1)?))))),
    ("str.ends_with", Lib::Pure(|a, _| Ok(Value::Bool(string(a, 0)?.ends_with(string(a, 1)?))))),
    (
        "str.find",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            Ok(Value::option(text.find(string(a, 1)?).map(|at| Value::Int(length(&text[..at]) as i64))))
        }),
    ),
    ("str.replace", Lib::Pure(|a, _| replace(a))),
    (
        "str.repeat",
        Lib::Pure(|a, _| {
            let (text, times) = (string(a, 0)?, size(a, 1)?);
            room(text.len().saturating_mul(times))?;
            Ok(Value::str(text.repeat(times)))
        }),
    ),
    (
        "str.int",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            parse_int(text).map(Value::Int).ok_or_else(|| not_a_number(text, "a whole number"))
        }),
    ),
    (
        "str.float",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            parse_float(text).map(Value::Float).ok_or_else(|| not_a_number(text, "a number"))
        }),
    ),
    ("str.bytes", Lib::Pure(|a, _| Ok(Value::Bytes(Arc::new(string(a, 0)?.as_bytes().to_vec()))))),
    ("str.sha256", Lib::Pure(|a, _| Ok(sha256(string(a, 0)?.as_bytes())))),
    ("str.base64", Lib::Pure(|a, _| base64(string(a, 0)?.as_bytes()))),
    ("str.unbase64", Lib::Pure(|a, _| unbase64(string(a, 0)?))),
    (
        "str.url_encode",
        Lib::Pure(|a, _| {
            let text = string(a, 0)?;
            room(text.len() * 3)?;
            Ok(Value::str(crate::view::encoded(text)))
        }),
    ),
    ("bytes.len", Lib::Pure(|a, _| Ok(Value::Int(bytes(a, 0)?.len() as i64)))),
    (
        "bytes.text",
        Lib::Pure(|a, _| {
            std::str::from_utf8(bytes(a, 0)?).map(Value::str).map_err(|e| bad(format!("not UTF-8 at byte {}", e.valid_up_to())))
        }),
    ),
    ("bytes.sha256", Lib::Pure(|a, _| Ok(sha256(bytes(a, 0)?)))),
    ("bytes.base64", Lib::Pure(|a, _| base64(bytes(a, 0)?))),
];

/// How many characters a text has: the bytes that do not continue a character.
fn length(text: &str) -> usize {
    tally(text.as_bytes(), |byte| byte as i8 >= -0x40)
}

/// Each character as a text. The ones of ASCII are made once and shared.
fn chars(text: &str) -> Res {
    static ASCII: OnceLock<Vec<Arc<str>>> = OnceLock::new();
    let ascii = ASCII.get_or_init(|| (0..128u8).map(|b| Arc::from(char::from(b).encode_utf8(&mut [0; 4]) as &str)).collect());
    let found = length(text);
    few("str.chars", found)?;
    let mut out = Vec::with_capacity(found);
    for c in text.chars() {
        out.push(Value::Str(ascii.get(c as usize).cloned().unwrap_or_else(|| Arc::from(c.encode_utf8(&mut [0; 4]) as &str))));
    }
    Ok(Value::list(out))
}

/// A text in capital or in small letters. One of ASCII keeps its length: it is handed back itself when no letter changes, and is
/// changed in the place where it will stay when one does. Any other text is made by Rust, and then copied to its place.
fn case(args: &[Value], capital: bool) -> Res {
    let text = string(args, 0)?;
    let other = || Value::str(if capital { text.to_uppercase() } else { text.to_lowercase() });
    if !text.is_ascii() {
        return Ok(other());
    }
    let changes = |byte: u8| if capital { byte.is_ascii_lowercase() } else { byte.is_ascii_uppercase() };
    if !text.as_bytes().chunks(255).any(|part| tally(part, changes) > 0) {
        return Ok(arg(args, 0)?.clone());
    }
    let mut out: Arc<str> = Arc::from(text);
    match Arc::get_mut(&mut out) {
        Some(letters) if capital => letters.make_ascii_uppercase(),
        Some(letters) => letters.make_ascii_lowercase(),
        None => return Ok(other()),
    }
    Ok(Value::Str(out))
}

/// The text itself, without a copy, when the function changes nothing.
fn same_or(args: &[Value], f: fn(&str) -> &str) -> Result<Value, Error> {
    let text = string(args, 0)?;
    let out = f(text);
    Ok(if out.len() == text.len() { arg(args, 0)?.clone() } else { Value::str(out) })
}

fn separator(args: &[Value]) -> Result<&str, Error> {
    match string(args, 1)? {
        "" => Err(bad("the separator is empty; chars() gives the characters")),
        s => Ok(s),
    }
}

/// Where a text is cut into a list of texts.
#[derive(Clone, Copy)]
enum Cut {
    /// At line ends, as `str::lines` does.
    Lines,
    /// At white space, as `str::split_whitespace` does.
    Words,
    /// At each one of this byte of ASCII, as `str::split` does.
    At(u8),
}

impl Cut {
    /// The builtin that cuts this way.
    fn name(self) -> &'static str {
        match self {
            Cut::Lines => "str.lines",
            Cut::Words => "str.words",
            Cut::At(_) => "str.split",
        }
    }
}

/// Refuses more parts of one text than a list may have, before the list is made. `try` catches it, as `collect` says for the same
/// builtin.
fn few(name: &str, found: usize) -> Result<(), Error> {
    if found > MAX_ITEMS {
        return Err(builtins::too_many(name, MAX_ITEMS));
    }
    Ok(())
}

/// The parts of a text as a list. How many there are is found first, so that a list over the limit is refused before any of it is
/// made, and so that a list of words or fields is made in one piece.
fn parts(text: &str, how: Cut) -> Res {
    let bytes = text.as_bytes();
    let found = match how {
        // Only a text that could have too many lines is counted. See below.
        Cut::Lines if text.len() <= MAX_ITEMS => 0,
        Cut::Lines => tally(bytes, |byte| byte == b'\n') + usize::from(!text.is_empty() && !text.ends_with('\n')),
        Cut::Words if text.is_ascii() => {
            // The bytes that begin a word: they are no space, and the one before is, or there is none before.
            let begins = bytes.first().is_some_and(|byte| !space(*byte));
            usize::from(begins) + tally_pairs(bytes, |before, byte| space(before) & !space(byte))
        }
        Cut::Words => {
            let mut found = 0;
            cut(text, how, |_| found += 1);
            found
        }
        Cut::At(wanted) => tally(bytes, |byte| byte == wanted) + 1,
    };
    few(how.name(), found)?;
    let mut out = vec![];
    match how {
        // A whole line is seldom there twice, so each one is a text of its own. Their list grows with them: the memory of its
        // shorter copies goes to the next lines, which a list of the final size would take in addition.
        Cut::Lines => cut(text, how, |part| out.push(Value::str(part))),
        Cut::Words | Cut::At(_) => {
            out.reserve_exact(found);
            let mut texts = Texts::new(found);
            cut(text, how, |part| out.push(texts.text(part)));
            debug_assert_eq!(out.len(), found);
        }
    }
    Ok(Value::list(out))
}

/// Makes the texts of a long list. A short one that it made a moment ago is handed out again: words and the fields of a table repeat, and
/// to share a text costs much less than to make an equal one, to compare the two later byte by byte, and to free both.
struct Texts {
    /// The last text that was made for each of this many hashes. Empty when sharing does not pay.
    recent: Vec<Option<Arc<str>>>,
    asked: usize,
    shared: usize,
}

impl Texts {
    /// A longer text is seldom there twice.
    const LONGEST: usize = 24;
    /// The most texts that are remembered. More of them find more, and cost memory that is seldom in the processor's cache.
    const MOST: usize = 1 << 17;
    /// After this many texts, and at least once for each one that can be remembered, it is decided again whether enough are shared.
    /// One in eight is about where sharing begins to pay.
    const LOOK: usize = 4096;

    fn new(parts: usize) -> Texts {
        let slots = if parts < 256 { 0 } else { (parts / 4).next_power_of_two().min(Self::MOST) };
        Texts { recent: vec![None; slots], asked: 0, shared: 0 }
    }

    fn text(&mut self, part: &str) -> Value {
        if self.recent.is_empty() || part.len() > Self::LONGEST {
            return Value::str(part);
        }
        if self.asked == Self::LOOK.max(self.recent.len()) {
            if self.shared < self.asked / 8 {
                self.recent = vec![];
                return Value::str(part);
            }
            (self.asked, self.shared) = (0, 0);
        }
        self.asked += 1;
        let slot = mixed(part.as_bytes()) as usize & (self.recent.len() - 1);
        match &mut self.recent[slot] {
            Some(same) if **same == *part => {
                self.shared += 1;
                Value::Str(same.clone())
            }
            other => {
                let new: Arc<str> = Arc::from(part);
                *other = Some(new.clone());
                Value::Str(new)
            }
        }
    }
}

/// A number that depends on every byte of a text of up to 24 bytes, and differs for most texts. Not for anything that has to be safe.
fn mixed(bytes: &[u8]) -> u64 {
    let (first, middle, last) = match (bytes.first_chunk::<8>(), bytes.last_chunk::<8>()) {
        // The first and the last eight overlap in a text of less than 16.
        (Some(first), Some(last)) => {
            let middle = bytes.get(8..16).and_then(|part| part.first_chunk::<8>()).map_or(0, |part| u64::from_le_bytes(*part));
            (u64::from_le_bytes(*first), middle, u64::from_le_bytes(*last))
        }
        _ => match (bytes.first_chunk::<4>(), bytes.last_chunk::<4>()) {
            (Some(first), Some(last)) => (u32::from_le_bytes(*first) as u64, 0, u32::from_le_bytes(*last) as u64),
            _ => (bytes.iter().fold(0, |all, byte| all << 8 | *byte as u64), 0, 0),
        },
    };
    let mixed = (first ^ bytes.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (last.rotate_left(32) ^ middle).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed ^ (mixed >> 29)).wrapping_mul(0x94d0_49bb_1331_11eb) >> 32
}

/// Hands over each part, in order. Only bytes of ASCII are looked for, and no character outside of ASCII has such a byte, so every
/// part begins and ends between two characters.
fn cut<'a>(text: &'a str, how: Cut, mut found: impl FnMut(&'a str)) {
    let mut start = 0;
    match how {
        Cut::Lines => {
            line_feeds(text.as_bytes(), |end| {
                let line = &text[start..end];
                found(line.strip_suffix('\r').unwrap_or(line));
                start = end + 1;
            });
            if start < text.len() {
                found(&text[start..]);
            }
        }
        Cut::Words => {
            // The white space outside of ASCII is rare. A piece between two spaces of ASCII that could have some is cut once more.
            let ascii = text.is_ascii();
            let mut piece = |part: &'a str| match ascii || part.is_ascii() {
                true => found(part),
                false => part.split_whitespace().for_each(&mut found),
            };
            marked(text.as_bytes(), spaces, |end| {
                if start < end {
                    piece(&text[start..end]);
                }
                start = end + 1;
            });
            if start < text.len() {
                piece(&text[start..]);
            }
        }
        Cut::At(byte) => {
            marked(
                text.as_bytes(),
                |bytes| equal(bytes, byte),
                |end| {
                    found(&text[start..end]);
                    start = end + 1;
                },
            );
            found(&text[start..]);
        }
    }
}

/// White space of ASCII: tab, line feed, the two feeds after it, carriage return and space. `char::is_whitespace` has no other below 128.
fn space(byte: u8) -> bool {
    (byte == b' ') | (byte.wrapping_sub(b'\t') < 5)
}

const ONES: u64 = u64::from_ne_bytes([1; 8]);
const TOPS: u64 = ONES * 0x80;

/// Eight bytes at once: the top bit of each byte that is `wanted`, and nothing else.
fn equal(bytes: u64, wanted: u8) -> u64 {
    let other = bytes ^ (ONES * wanted as u64);
    // Adding 0x7f carries into the top bit of a byte unless its lower seven bits are all 0, and never into the next byte.
    !(((other & !TOPS) + !TOPS) | other) & TOPS
}

/// Eight bytes at once: the top bit of each byte that is a `space`.
fn spaces(bytes: u64) -> u64 {
    let low = bytes & !TOPS;
    let from_tab = low + ONES * (0x80 - 0x09);
    let after_return = low + ONES * (0x80 - 0x0e);
    (from_tab & !after_return & !bytes & TOPS) | equal(bytes, b' ')
}

/// Calls `found` with the place of each byte that `marks` marks, in order. `marks` never marks the byte 0xff.
fn marked(bytes: &[u8], marks: impl Fn(u64) -> u64, mut found: impl FnMut(usize)) {
    let (eights, rest) = bytes.as_chunks::<8>();
    for (i, eight) in eights.iter().enumerate() {
        each_mark(marks(u64::from_le_bytes(*eight)), i * 8, &mut found);
    }
    let mut last = [0xff; 8];
    last[..rest.len()].copy_from_slice(rest);
    each_mark(marks(u64::from_le_bytes(last)), eights.len() * 8, &mut found);
}

/// Calls `found` with the place of each line feed, in order. Lines are long, so 32 bytes are asked together whether one of them is a
/// line feed, in a loop that the compiler turns into vector code, before the one is looked for.
fn line_feeds(bytes: &[u8], mut found: impl FnMut(usize)) {
    let (blocks, rest) = bytes.as_chunks::<32>();
    for (i, block) in blocks.iter().enumerate() {
        if block.iter().fold(false, |any, byte| any | (*byte == b'\n')) {
            marked(block, |bytes| equal(bytes, b'\n'), |at| found(i * 32 + at));
        }
    }
    marked(rest, |bytes| equal(bytes, b'\n'), |at| found(blocks.len() * 32 + at));
}

#[inline(always)]
fn each_mark(mut marks: u64, at: usize, found: &mut impl FnMut(usize)) {
    while marks != 0 {
        found(at + marks.trailing_zeros() as usize / 8);
        marks &= marks - 1;
    }
}

/// How many bytes are like this. A sum of at most 255 fits in a byte, and with that the compiler counts 16 bytes or more at once.
fn tally(bytes: &[u8], like: impl Fn(u8) -> bool) -> usize {
    bytes.chunks(255).map(|part| part.iter().map(|byte| u8::from(like(*byte))).sum::<u8>() as usize).sum()
}

/// How many bytes are like this together with the byte before them.
fn tally_pairs(bytes: &[u8], like: impl Fn(u8, u8) -> bool) -> usize {
    let (before, after) = (&bytes[..bytes.len().saturating_sub(1)], bytes.get(1..).unwrap_or_default());
    let pairs = before.chunks(255).zip(after.chunks(255));
    pairs.map(|(before, after)| before.iter().zip(after).map(|(a, b)| u8::from(like(*a, *b))).sum::<u8>() as usize).sum()
}

fn replace(args: &[Value]) -> Result<Value, Error> {
    let (text, old, new) = (string(args, 0)?, string(args, 1)?, string(args, 2)?);
    if new.len() > old.len() && text.len().saturating_mul(new.len() + 1) > MAX_BYTES {
        room(text.len().saturating_add(text.matches(old).count().saturating_mul(new.len() - old.len())))?;
    }
    // Without one to replace, the text itself is the answer and nothing is copied.
    if !text.contains(old) {
        return Ok(arg(args, 0)?.clone());
    }
    Ok(Value::str(text.replace(old, new)))
}

/// Spaces around it do not matter: the output of programs has them.
pub fn parse_int(text: &str) -> Option<i64> {
    text.trim().parse().ok()
}

/// As Rust reads it. Of the special values only `NaN`, `inf` and `-inf`, which is how they are shown, and no number too large for Float.
pub fn parse_float(text: &str) -> Option<f64> {
    let text = text.trim();
    let x: f64 = text.parse().ok()?;
    (x.is_finite() || matches!(text, "NaN" | "inf" | "-inf")).then_some(x)
}

fn not_a_number(text: &str, what: &str) -> Error {
    let digits = text.trim().trim_start_matches(['+', '-']);
    let large = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    bad(format!("{} {}", quote(text), if large { "is too large".to_string() } else { format!("is not {what}") }))
}

fn sha256(data: &[u8]) -> Value {
    Value::str(Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn base64(data: &[u8]) -> Result<Value, Error> {
    room(data.len().div_ceil(3) * 4)?;
    Ok(Value::str(STANDARD.encode(data)))
}

/// Takes line breaks, missing `=` and the form for URLs as well.
fn unbase64(text: &str) -> Result<Value, Error> {
    let clean = text.bytes().filter(|b| !b.is_ascii_whitespace()).map(|b| match b {
        b'-' => b'+',
        b'_' => b'/',
        b => b,
    });
    let mut clean: Vec<u8> = clean.collect();
    let padding = clean.iter().rev().take(2).take_while(|b| **b == b'=').count();
    if padding > 0 && !clean.len().is_multiple_of(4) {
        return Err(bad("not base64: wrong length"));
    }
    clean.truncate(clean.len() - padding);
    let data = STANDARD_NO_PAD.decode(clean).map_err(|e| bad(format!("not base64: {}", e.to_string().to_lowercase())))?;
    Ok(Value::Bytes(Arc::new(data)))
}
