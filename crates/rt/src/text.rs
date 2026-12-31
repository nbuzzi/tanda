//! Texts, as compiled code has them, without the values of the interpreter: numbers that become text, texts that are put together, and the
//! builtins of `str` that are used most. What costs steps, and the words of errors, are those of `crates/std`. Where one of these would be
//! an error, the function here has no answer, and the usual way through `crates/std` says it.
use crate::heap::{ascii, bytes, len, read, retain, text, write, Heap};
use crate::run::Rt;
use crate::value::{bounds, Fault};
use std::mem::MaybeUninit;
use tanda_core::{builtins, Span, Type};
use tanda_ir::abi::{MARKED, SHOWN_BOOL, SHOWN_FLOAT, SHOWN_INT};
use tanda_ir::{ASCII, ITEMS, LEN, ROOM};
use tanda_layout::{Call, What};

// SAFETY of all blocks in this file: the words are what the tables of the program say, which is what who calls the table promises.

// Numbers

const PAIRS: [[u8; 2]; 100] = {
    let mut pairs = [[0; 2]; 100];
    let mut i = 0;
    while i < 100 {
        pairs[i] = [b'0' + (i / 10) as u8, b'0' + (i % 10) as u8];
        i += 1;
    }
    pairs
};

/// How many bytes a number has as text
pub fn width(x: i64) -> usize {
    x.unsigned_abs().checked_ilog10().unwrap_or(0) as usize + 1 + usize::from(x < 0)
}

/// Writes a number two digits at a time from the end, and gives how many bytes it has: `width(x)`, at most 20.
///
/// # Safety
/// There is room for them.
pub unsafe fn write_int(to: *mut u8, x: i64) -> usize {
    let (all, mut rest) = (width(x), x.unsigned_abs());
    let mut at = all;
    while rest >= 100 {
        at -= 2;
        to.add(at).cast::<[u8; 2]>().write(PAIRS[(rest % 100) as usize]);
        rest /= 100;
    }
    if rest >= 10 {
        to.add(at - 2).cast::<[u8; 2]>().write(PAIRS[rest as usize]);
    } else {
        to.add(at - 1).write(b'0' + rest as u8);
    }
    if x < 0 {
        to.write(b'-');
    }
    all
}

fn word(yes: u64) -> &'static str {
    if yes != 0 {
        "true"
    } else {
        "false"
    }
}

// Parts of a text

/// Texts, numbers and Bools that stand in the area and become one text. Two bits of `marks` for each say what it is.
struct Parts<'a> {
    words: &'a [u64],
    marks: u64,
    /// Every Float among them as text, one after another, and where the one at each position ends. Empty when there is none.
    floats: String,
    ends: Vec<usize>,
    all: usize,
}

impl<'a> Parts<'a> {
    unsafe fn new(rt: &'a Rt, n: u64, marks: u64) -> Parts<'a> {
        let mut parts = Parts { words: rt.area(n as usize), marks, floats: String::new(), ends: vec![], all: 0 };
        // Both bits of one of them
        if marks & marks >> 1 & 0x5555_5555_5555_5555 != 0 {
            for (i, word) in parts.words.iter().enumerate() {
                if parts.mark(i) == SHOWN_FLOAT {
                    tanda_std::write_float(&mut parts.floats, f64::from_bits(*word));
                }
                parts.ends.push(parts.floats.len());
            }
        }
        parts.all = (0..parts.words.len()).map(|i| parts.size(i)).sum();
        parts
    }

    /// Those behind the last mark are texts.
    fn mark(&self, i: usize) -> u64 {
        if i < MARKED {
            self.marks >> (2 * i) & 3
        } else {
            0
        }
    }

    fn float(&self, i: usize) -> &str {
        let from = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.floats[from..self.ends[i]]
    }

    unsafe fn size(&self, i: usize) -> usize {
        match self.mark(i) {
            SHOWN_INT => width(self.words[i] as i64),
            SHOWN_BOOL => word(self.words[i]).len(),
            SHOWN_FLOAT => self.float(i).len(),
            _ => len(self.words[i] as *const u8),
        }
    }

    /// What they weigh, one by one. A number weighs nothing.
    unsafe fn weight(&self, from: usize) -> usize {
        (from..self.words.len()).filter(|i| self.mark(*i) == 0).map(|i| len(self.words[i] as *const u8) / 1024).sum()
    }

    /// The text that is all of them, because the others are empty
    unsafe fn only(&self) -> Option<*mut u8> {
        let whole = |i: &usize| self.mark(*i) == 0 && len(self.words[*i] as *const u8) == self.all;
        (0..self.words.len()).find(whole).map(|i| self.words[i] as *mut u8)
    }

    /// Writes all of them behind the end of a text that nobody else has.
    ///
    /// # Safety
    /// It has room, and is none of them.
    unsafe fn add_to(&self, p: *mut u8) {
        let before = len(p);
        let (mut to, mut marks) = (p.add(ITEMS as usize + before), ASCII);
        for (i, part) in self.words.iter().enumerate() {
            let size = self.size(i);
            let from = match self.mark(i) {
                SHOWN_INT => {
                    write_int(to, *part as i64);
                    to = to.add(size);
                    continue;
                }
                SHOWN_BOOL => word(*part).as_ptr(),
                SHOWN_FLOAT => self.float(i).as_ptr(),
                _ => {
                    if !ascii(*part as *const u8) {
                        marks = 0;
                    }
                    bytes(*part as *const u8).as_ptr()
                }
            };
            std::ptr::copy_nonoverlapping(from, to, size);
            to = to.add(size);
        }
        write(p, LEN, (before + self.all) as u64);
        if marks == 0 {
            write(p, 12, 0u32);
        }
    }
}

/// The most bytes of a text that is put together in one go
const SHORT: usize = 512;

/// The most bytes that these parts can have. None when that is over `SHORT`, or there is a Float. Such parts weigh nothing.
unsafe fn short(rt: &Rt, n: u64, marks: u64) -> Option<usize> {
    if n as usize > MARKED {
        return None;
    }
    let (mut most, mut left) = (0, marks);
    for word in rt.area(n as usize) {
        most += match left & 3 {
            SHOWN_INT => 20,
            SHOWN_BOOL => 5,
            SHOWN_FLOAT => return None,
            _ => len(*word as *const u8),
        };
        left >>= 2;
    }
    (most <= SHORT).then_some(most)
}

/// Writes parts for which `short` has an answer. Gives how many bytes they have, and their marks as a text.
///
/// # Safety
/// There is room for as many bytes as `short` says, and none of the parts lies there.
unsafe fn write_short(rt: &Rt, n: u64, marks: u64, to: *mut u8) -> (usize, u32) {
    let (mut at, mut left, mut out) = (0, marks, ASCII);
    for word in rt.area(n as usize) {
        at += match left & 3 {
            SHOWN_INT => write_int(to.add(at), *word as i64),
            SHOWN_BOOL => {
                let text = self::word(*word);
                copy(text.as_ptr(), to.add(at), text.len());
                text.len()
            }
            _ => {
                let p = *word as *const u8;
                out &= read::<u32>(p, 12);
                copy(p.add(ITEMS as usize), to.add(at), len(p));
                len(p)
            }
        };
        left >>= 2;
    }
    (at, out)
}

/// Copies a few bytes without a call.
///
/// # Safety
/// As `copy_nonoverlapping`
#[inline(always)]
unsafe fn copy(from: *const u8, to: *mut u8, n: usize) {
    // Two words that may lie over each other in the middle
    macro_rules! ends {
        ($word:ty) => {{
            let last = n - size_of::<$word>();
            let (a, b) = (from.cast::<$word>().read_unaligned(), from.add(last).cast::<$word>().read_unaligned());
            to.cast::<$word>().write_unaligned(a);
            to.add(last).cast::<$word>().write_unaligned(b);
        }};
    }
    match n {
        0 => {}
        1 => to.write(from.read()),
        2..=3 => ends!(u16),
        4..=7 => ends!(u32),
        8..=16 => ends!(u64),
        _ => std::ptr::copy_nonoverlapping(from, to, n),
    }
}

/// One text of the parts in the area, for `text_join`, `text_build` and `show`. `costs` is what the table says.
///
/// # Safety
/// See above.
pub unsafe fn build(rt: &Rt, n: u64, marks: u64, costs: u64) -> Result<*mut u8, Fault> {
    // Without a number it may be one of the texts, and not a new one.
    if let Some(most) = short(rt, n, marks).filter(|most| marks != 0 && *most <= rt.run.limits.bytes) {
        debug_assert!(most <= SHORT);
        let mut buffer = [const { MaybeUninit::<u8>::uninit() }; SHORT];
        let from = buffer.as_mut_ptr().cast::<u8>();
        let (size, marks) = write_short(rt, n, marks, from);
        if size == 1 {
            return rt.run.heap.new_text(&[from.read()]);
        }
        let new = rt.run.heap.empty_text(size)?;
        copy(from, new.add(ITEMS as usize), size);
        write(new, LEN, size as u64);
        write(new, 12, marks);
        return Ok(new);
    }
    let parts = Parts::new(rt, n, marks);
    // The parts of a chain of `+` count before they are joined, and a text when it is made.
    match costs {
        0 => rt.pay(parts.weight(1))?,
        2 => rt.pay(parts.weight(0))?,
        _ => {}
    }
    rt.short_enough(parts.all)?;
    if costs == 1 {
        rt.pay(parts.all / 1024)?;
    }
    if let Some(p) = parts.only() {
        retain(p);
        return Ok(p);
    }
    let heap = &rt.run.heap;
    if parts.all <= 1 {
        // Nothing, or one digit. Both are there already.
        let digit = (0..parts.words.len()).find(|i| parts.mark(*i) == SHOWN_INT).map(|i| b'0' + parts.words[i] as u8);
        return heap.new_text(digit.as_slice());
    }
    let new = heap.empty_text(parts.all)?;
    parts.add_to(new);
    Ok(new)
}

/// Adds the parts in the area at the end of a text, which it takes. `inside` is the place of an f-string that has all of them, whose text
/// counts twice: when it is made, and when it is added. Without one each part counts for itself.
///
/// # Safety
/// See above.
pub unsafe fn grow(rt: &Rt, p: *mut u8, n: u64, marks: u64, inside: Option<u64>) -> Result<*mut u8, Fault> {
    let heap = &rt.run.heap;
    if let Some(most) = short(rt, n, marks).filter(|most| len(p) + most <= rt.run.limits.bytes) {
        if most == 0 {
            return Ok(p);
        }
        let (p, copied) = heap.roomy(p, most)?;
        let before = len(p);
        let (size, marks) = write_short(rt, n, marks, p.add(ITEMS as usize + before));
        write(p, LEN, (before + size) as u64);
        write(p, 12, read::<u32>(p, 12) & marks);
        rt.hurry(copied / 1024);
        return Ok(p);
    }
    let parts = Parts::new(rt, n, marks);
    let fine = || {
        if let Some(site) = inside {
            let made = rt.short_enough(parts.all).and_then(|()| rt.pay(parts.all / 1024));
            made.map_err(|error| placed(rt, error, site))?;
            rt.pay(parts.all / 1024)?;
        } else {
            rt.pay(parts.weight(0))?;
        }
        rt.short_enough(len(p) + parts.all)
    };
    if let Err(error) = fine() {
        heap.release(p);
        return Err(error);
    }
    if parts.all == 0 {
        return Ok(p);
    }
    if let Some(other) = parts.only() {
        let (p, copied) = heap.add(p, other)?;
        rt.hurry(copied / 1024);
        return Ok(p);
    }
    let (p, copied) = heap.roomy(p, parts.all)?;
    parts.add_to(p);
    rt.hurry(copied / 1024);
    Ok(p)
}

/// An error with a place of its own
fn placed(rt: &Rt, mut error: Fault, site: u64) -> Fault {
    error.span = rt.run.sites.get(site as usize).map(|s| Span { start: s.start, end: s.end });
    error
}

/// The text of a value with one component, when it is a number or a Bool
///
/// # Safety
/// See above.
pub unsafe fn shown(rt: &Rt, ty: &Type) -> Option<Result<*mut u8, Fault>> {
    let mark = match ty {
        Type::Int => SHOWN_INT,
        Type::Bool => SHOWN_BOOL,
        Type::Float => SHOWN_FLOAT,
        _ => return None,
    };
    Some(build(rt, 1, mark, 3))
}

// Builtins

/// What a builtin gives: its first two words, however many it has. None when it has to go the usual way, and nothing happened yet.
pub type Quick = Result<Option<[u64; 2]>, Fault>;
/// It gets the words of the arguments.
pub type QuickFn = unsafe fn(&Rt, &Call, &[u64]) -> Quick;

/// A text that is larger goes the usual way, where the limit of the builtins is known.
const LARGE: usize = 64 << 20;

/// And a list with more items, which is an error with the words of one limit or the other
const MANY: usize = 10_000_000;

/// The code of a call that needs no values of the interpreter
pub fn quick(call: &Call) -> Option<QuickFn> {
    let id = match &call.what {
        What::Builtin(id, _) => id,
        What::Slice => {
            return Some(|rt, call, w| unsafe {
                match &rt.run.entry(call.args[0]).ty {
                    ty @ (Type::Str | Type::Bytes) => Ok(Some([slice(rt, ty, w)? as u64, 0])),
                    _ => Ok(None),
                }
            })
        }
        _ => return None,
    };
    Some(match builtins::ALL[*id as usize].name {
        "str.contains" => |rt, _, w| unsafe { found(rt, w, |t, x| t.contains(x)) },
        "str.starts_with" => |rt, _, w| unsafe { found(rt, w, |t, x| t.starts_with(x)) },
        "str.ends_with" => |rt, _, w| unsafe { found(rt, w, |t, x| t.ends_with(x)) },
        "str.trim" => |rt, _, w| unsafe { trimmed(rt, w, str::trim) },
        "str.trim_start" => |rt, _, w| unsafe { trimmed(rt, w, str::trim_start) },
        "str.trim_end" => |rt, _, w| unsafe { trimmed(rt, w, str::trim_end) },
        "str.strip_prefix" => |rt, _, w| unsafe { stripped(rt, w, |t, x| t.strip_prefix(x)) },
        "str.strip_suffix" => |rt, _, w| unsafe { stripped(rt, w, |t, x| t.strip_suffix(x)) },
        "str.find" => find,
        "str.replace" => replace,
        "str.upper" => |rt, _, w| unsafe { cased(rt, w, <[u8]>::make_ascii_uppercase) },
        "str.lower" => |rt, _, w| unsafe { cased(rt, w, <[u8]>::make_ascii_lowercase) },
        "str.int" => |rt, _, w| unsafe {
            let Some(x) = tanda_std::parse_int(at(w, 0)) else { return Ok(None) };
            rt.pay(at(w, 0).len() / 1024)?;
            Ok(Some([x as u64, 0]))
        },
        "str.float" => |rt, _, w| unsafe {
            let Some(x) = tanda_std::parse_float(at(w, 0)) else { return Ok(None) };
            rt.pay(at(w, 0).len() / 1024)?;
            Ok(Some([x.to_bits(), 0]))
        },
        "str.lines" => |rt, call, w| unsafe { split(rt, call, w, 1, at(w, 0).lines()) },
        "str.words" => |rt, call, w| unsafe {
            let p = w[0] as *const u8;
            if ascii(p) {
                split_ascii(rt, call, w, 1, ascii_words(bytes(p)))
            } else {
                split(rt, call, w, 1, at(w, 0).split_whitespace())
            }
        },
        "str.split" => |rt, call, w| unsafe {
            match at(w, 1) {
                "" => Ok(None),
                by => split(rt, call, w, 2, at(w, 0).split(by)),
            }
        },
        "str.chars" => |rt, call, w| unsafe {
            let t = at(w, 0);
            split(rt, call, w, 1, t.char_indices().map(|(i, c)| &t[i..i + c.len_utf8()]))
        },
        "list.join" => join,
        name => return crate::numbers::quick(name),
    })
}

unsafe fn at<'a>(words: &[u64], i: usize) -> &'a str {
    text(words[i] as *const u8)
}

/// The weight of the first arguments, which are texts
unsafe fn weight(words: &[u64], n: usize) -> usize {
    words[..n].iter().map(|p| len(*p as *const u8) / 1024).sum()
}

/// Gives a text that was made, or an argument, and counts it with the arguments.
unsafe fn give(rt: &Rt, words: &[u64], n: usize, new: *mut u8) -> Quick {
    let fine = rt.short_enough(len(new)).and_then(|()| rt.pay(weight(words, n) + len(new) / 1024));
    fine.inspect_err(|_| rt.run.heap.release(new))?;
    Ok(Some([new as u64, 0]))
}

unsafe fn found(rt: &Rt, words: &[u64], test: fn(&str, &str) -> bool) -> Quick {
    let yes = test(at(words, 0), at(words, 1));
    rt.pay(weight(words, 2))?;
    Ok(Some([u64::from(yes), 0]))
}

/// A part of the first argument, which is the same block when it is all of it
unsafe fn part(rt: &Rt, words: &[u64], part: &str) -> Result<*mut u8, Fault> {
    let p = words[0] as *mut u8;
    if part.len() == len(p) {
        retain(p);
        return Ok(p);
    }
    rt.run.heap.new_text(part.as_bytes())
}

unsafe fn trimmed(rt: &Rt, words: &[u64], trim: fn(&str) -> &str) -> Quick {
    let new = part(rt, words, trim(at(words, 0)))?;
    give(rt, words, 1, new)
}

/// An Option of a text: null is None. An Option weighs nothing and has no limit.
unsafe fn stripped(rt: &Rt, words: &[u64], strip: for<'a> fn(&'a str, &str) -> Option<&'a str>) -> Quick {
    let new = match strip(at(words, 0), at(words, 1)) {
        Some(rest) => part(rt, words, rest)?,
        None => std::ptr::null_mut(),
    };
    rt.pay(weight(words, 2)).inspect_err(|_| rt.run.heap.release(new))?;
    Ok(Some([new as u64, 0]))
}

unsafe fn find(rt: &Rt, _: &Call, words: &[u64]) -> Quick {
    let t = at(words, 0);
    let place = t.find(at(words, 1));
    let place = place.map(|i| if ascii(words[0] as *const u8) { i } else { t[..i].chars().count() });
    rt.pay(weight(words, 2))?;
    // The tag, and then the number
    Ok(Some(place.map_or([0, 0], |i| [1, i as u64])))
}

unsafe fn replace(rt: &Rt, _: &Call, words: &[u64]) -> Quick {
    let (t, old, new) = (at(words, 0), at(words, 1), at(words, 2));
    if new.len() > old.len() && t.len().saturating_mul(new.len() + 1) > LARGE {
        return Ok(None);
    }
    let mut matches = t.match_indices(old).peekable();
    let made = if matches.peek().is_none() {
        part(rt, words, t)?
    } else {
        let (mut out, mut from) = (rt.scratch(), 0);
        for (i, _) in matches {
            out.push_str(&t[from..i]);
            out.push_str(new);
            from = i + old.len();
        }
        out.push_str(&t[from..]);
        let made = rt.run.heap.new_text(out.as_bytes());
        rt.put_scratch(out);
        made?
    };
    give(rt, words, 3, made)
}

/// `upper` and `lower` of a text of ASCII. Others may get longer or shorter.
unsafe fn cased(rt: &Rt, words: &[u64], change: fn(&mut [u8])) -> Quick {
    let p = words[0] as *mut u8;
    if !ascii(p) {
        return Ok(None);
    }
    if len(p) <= 1 {
        let mut one = bytes(p).to_vec();
        change(&mut one);
        let new = rt.run.heap.new_text(&one)?;
        return give(rt, words, 1, new);
    }
    let new = rt.run.heap.new_known_text(bytes(p), true)?;
    // It is new, longer than one byte, and nobody else has it.
    change(std::slice::from_raw_parts_mut(new.add(ITEMS as usize), len(new)));
    give(rt, words, 1, new)
}

/// Splits ASCII bytes on ASCII whitespace (matches `str::split_whitespace` exactly for ASCII).
fn ascii_words(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    data.split(|&b| b == b' ' || (9..=13).contains(&b)).filter(|s| !s.is_empty())
}

/// A list of parts of the first argument. `n` arguments are texts.
unsafe fn split<'a>(rt: &Rt, call: &Call, words: &[u64], n: usize, parts: impl Iterator<Item = &'a str>) -> Quick {
    let is_ascii = ascii(words[0] as *const u8);
    split_bytes(rt, call, words, n, is_ascii, parts.map(str::as_bytes))
}

unsafe fn split_ascii<'a>(rt: &Rt, call: &Call, words: &[u64], n: usize, parts: impl Iterator<Item = &'a [u8]>) -> Quick {
    split_bytes(rt, call, words, n, true, parts)
}

unsafe fn split_bytes<'a>(rt: &Rt, call: &Call, words: &[u64], n: usize, is_ascii: bool, parts: impl Iterator<Item = &'a [u8]>) -> Quick {
    let heap: &Heap = &rt.run.heap;
    let kind = rt.run.entry(call.result).block.expect("a list has a block");
    let most = rt.run.limits.items.min(MANY);
    let mut cap = most.min(4);
    let mut count = 0usize;
    let mut list = heap.new_list(kind, cap)?;
    let mut items = list.add(ITEMS as usize).cast::<*mut u8>();
    for part in parts {
        if count == most {
            write(list, LEN, count as u64);
            heap.release(list);
            return Ok(None);
        }
        if count == cap {
            write(list, LEN, count as u64);
            list = heap.own_list(list, 1)?.0;
            cap = read::<u64>(list, ROOM) as usize;
            items = list.add(ITEMS as usize).cast::<*mut u8>();
        }
        let new = heap.new_known_text(part, is_ascii).inspect_err(|_| {
            write(list, LEN, count as u64);
            heap.release(list);
        })?;
        items.add(count).write(new);
        count += 1;
    }
    write(list, LEN, count as u64);
    rt.pay(weight(words, n) + count / 32).inspect_err(|_| heap.release(list))?;
    Ok(Some([list as u64, 0]))
}

unsafe fn join(rt: &Rt, _: &Call, words: &[u64]) -> Quick {
    let (list, between) = (words[0] as *mut u8, words[1] as *const u8);
    let n = len(list);
    // Each item is the address of a text.
    let item = |i: usize| list.add(ITEMS as usize).cast::<*const u8>().add(i).read();
    let mut all = len(between).saturating_mul(n.saturating_sub(1));
    let mut marks = n < 2 || ascii(between);
    for i in 0..n {
        all = all.saturating_add(len(item(i)));
        marks &= ascii(item(i));
    }
    if all > LARGE {
        return Ok(None);
    }
    let cost = n / 32 + len(between) / 1024 + all / 1024;
    rt.short_enough(all)?;
    rt.pay(cost)?;
    let heap = &rt.run.heap;
    if all <= 1 {
        let one = (0..n).map(item).chain((n > 1).then_some(between)).find(|p| len(*p) == all);
        return Ok(Some([heap.new_text(one.map_or(&[], |p| bytes(p)))? as u64, 0]));
    }
    let new = heap.empty_text(all)?;
    let mut to = new.add(ITEMS as usize);
    let mut add = |p: *const u8| {
        std::ptr::copy_nonoverlapping(p.add(ITEMS as usize), to, len(p));
        to = to.add(len(p));
    };
    for i in 0..n {
        if i > 0 {
            add(between);
        }
        add(item(i));
    }
    write(new, LEN, all as u64);
    if !marks {
        write(new, 12, 0u32);
    }
    // Reading that many texts took time, and no steps.
    rt.hurry(n / 32);
    Ok(Some([new as u64, 0]))
}

/// `x[a..b]` of a text or of Bytes
unsafe fn slice(rt: &Rt, ty: &Type, words: &[u64]) -> Result<*mut u8, Fault> {
    let (p, a, b) = (words[0] as *mut u8, words[1] as i64, words[2] as i64);
    let what = if *ty == Type::Bytes { "data" } else { "a text" };
    let part = if *ty == Type::Bytes || ascii(p) {
        bounds(a, b, len(p), what)?
    } else {
        let text = text(p);
        let part = bounds(a, b, text.chars().count(), what)?;
        let mut starts = text.char_indices().map(|(i, _)| i).chain([text.len()]);
        let start = starts.nth(part.start).unwrap_or(text.len());
        let end = if part.is_empty() { start } else { starts.nth(part.len() - 1).unwrap_or(text.len()) };
        rt.hurry(text.len() / 1024);
        start..end
    };
    rt.pay(part.len() / 1024)?;
    if part.len() == len(p) {
        retain(p);
        return Ok(p);
    }
    rt.run.heap.new_text(&bytes(p)[part])
}
