//! Str and Bytes, and values as text.
//!
//! `INFO` of a Str has the number of its characters. When it is the number of bytes there is only ASCII, and a position is an address.
use crate::context::Context;
use crate::errors::{guard, Fault};
use crate::layout::{objects::NOT_COUNTED, Kind, Ty};
use crate::memory::{no_memory, object};
use crate::object::*;
use crate::words::{fault, no_item, outside, too_long};
use crate::{border, lists};
use std::ptr::copy_nonoverlapping;
use tanda_ir::object::FOREVER;

/// A Str with room for so many bytes. The caller writes them, and the length.
#[inline]
fn with_room(c: &mut Context, room: usize) -> Result<At, Fault> {
    let text = object(&mut c.heap, room)?;
    // SAFETY: a new object.
    unsafe { set_cap(text, c.heap.room(text) - HEAD) };
    Ok(text)
}

/// A Str that the caller owns. One ASCII character is always the same object, and shared.
#[inline]
pub fn new_str(c: &mut Context, text: &str) -> Result<At, Fault> {
    if let [byte @ 0..=127] = text.as_bytes() {
        return Ok(character(c, *byte));
    }
    let new = new_bytes(c, text.as_bytes())?;
    // SAFETY: a new object.
    unsafe { set_info(new, if text.is_ascii() { text.len() as i64 } else { NOT_COUNTED }) };
    Ok(new)
}

/// Bytes that the caller owns.
#[inline]
pub fn new_bytes(c: &mut Context, bytes: &[u8]) -> Result<At, Fault> {
    let new = with_room(c, bytes.len())?;
    // SAFETY: there is room for them.
    unsafe {
        copy_nonoverlapping(bytes.as_ptr(), body(new), bytes.len());
        set_len(new, bytes.len());
    }
    Ok(new)
}

fn character(c: &mut Context, byte: u8) -> At {
    if c.chars.is_empty() {
        c.chars = (0..128).map(|b: u8| [FOREVER as u64, 1, 1, 1, u64::from_ne_bytes([b; 8])]).collect();
    }
    // SAFETY: there are 128 of them. Each looks like a Str and lives as long as the run.
    unsafe {
        let text = c.chars.as_mut_ptr().add(byte as usize & 127).cast::<u8>();
        retain(text);
        text
    }
}

/// Characters
///
/// # Safety
/// It is a Str.
#[inline]
pub unsafe fn characters(at: At) -> usize {
    unsafe {
        if info(at) < 0 {
            set_info(at, text(at).chars().count() as i64);
        }
        info(at) as usize
    }
}

/// The bytes of `more` behind those of `a`, which is taken, also when it fails. In place when there is one owner.
///
/// # Safety
/// `a` is a Str and the caller gives away an owner. `more` is UTF-8 and not in `a`.
#[inline]
pub unsafe fn append(c: &mut Context, a: At, more: &[u8], count: i64) -> Result<At, Fault> {
    unsafe {
        let old = len(a);
        let all = old.saturating_add(more.len());
        let known = if info(a) >= 0 && count >= 0 { info(a) + count } else { NOT_COUNTED };
        let alone = owners(a) == 1;
        let new = match () {
            _ if all > c.limits.bytes => Err(too_long(c.limits.bytes)),
            _ if alone && all <= cap(a) => Ok(a),
            _ if alone => {
                // It grows at the end, so it probably will again.
                let grown = all.max(old * 2).checked_add(HEAD).and_then(|bytes| c.heap.grow(a, HEAD + old, bytes)).ok_or_else(no_memory);
                grown.inspect(|new| set_cap(*new, c.heap.room(*new) - HEAD))
            }
            _ => with_room(c, all).inspect(|new| copy_nonoverlapping(body(a), body(*new), old)),
        };
        match new {
            Ok(new) => {
                copy_nonoverlapping(more.as_ptr(), body(new).add(old), more.len());
                set_len(new, all);
                set_info(new, known);
                if !alone {
                    crate::limits::hurry(c, old as u64 / 1024);
                    release(c, a);
                }
                Ok(new)
            }
            Err(error) => {
                release(c, a);
                Err(error)
            }
        }
    }
}

/// One owner less of a Str or Bytes, whose type does not matter.
///
/// # Safety
/// The caller gives away an owner.
#[inline]
pub unsafe fn release(c: &mut Context, at: At) {
    unsafe {
        let left = owners(at) - 1;
        set_owners(at, left);
        if left == 0 {
            c.heap.free(at);
        }
    }
}

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_concat(c: *mut Context, a: u64, b: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (a, b) = (a as At, b as At);
            if len(b) == 0 {
                return Ok(a as u64);
            }
            if len(a) == 0 && !(owners(a) == 1 && cap(a) >= len(b)) {
                c.fits_bytes(len(b)).inspect_err(|_| release(c, a))?;
                retain(b);
                release(c, a);
                return Ok(b as u64);
            }
            append(c, a, bytes(b), info(b)).map(|text| text as u64)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_join(c: *mut Context, texts: u64, count: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let parts = || (0..count as usize).map(|i| pointer((texts as At).add(i * 8), 0));
            let all = parts().fold(0usize, |all, part| all.saturating_add(len(part)));
            c.fits_bytes(all)?;
            let new = with_room(c, all)?;
            let (mut at, mut characters) = (body(new), 0);
            for part in parts() {
                copy_nonoverlapping(body(part), at, len(part));
                at = at.add(len(part));
                characters = if info(part) < 0 || characters < 0 { NOT_COUNTED } else { characters + info(part) };
            }
            set_len(new, all);
            set_info(new, characters);
            Ok(new as u64)
        })
    }
}

/// A Str of ASCII, whatever its length is.
fn new_ascii(c: &mut Context, bytes: &[u8]) -> Result<u64, Fault> {
    c.fits_bytes(bytes.len())?;
    let new = new_bytes(c, bytes)?;
    // SAFETY: a new object.
    unsafe { set_info(new, bytes.len() as i64) };
    Ok(new as u64)
}

fn decimal(c: &mut Context, x: i64) -> Result<u64, Fault> {
    let (mut digits, mut at, mut left) = ([0u8; 20], 20, x.unsigned_abs());
    loop {
        at -= 1;
        digits[at] = b'0' + (left % 10) as u8;
        left /= 10;
        if left == 0 {
            break;
        }
    }
    if x < 0 {
        at -= 1;
        digits[at] = b'-';
    }
    new_ascii(c, &digits[at..])
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_int(c: *mut Context, x: u64) -> u64 {
    unsafe { guard(c, |c| decimal(c, x as i64)) }
}

/// A text that std made, when it is not too long.
fn made(c: &mut Context, text: &str) -> Result<u64, Fault> {
    c.fits_bytes(text.len())?;
    new_str(c, text).map(|text| text as u64)
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_of(c: *mut Context, value: u64, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (at, ty) = (value as At, ty as Ty);
            match c.tables.types.get(ty).kind {
                Kind::Str => {
                    let text = pointer(at, 0);
                    c.fits_bytes(len(text))?;
                    retain(text);
                    Ok(text as u64)
                }
                Kind::Int => decimal(c, get(at, 0) as i64),
                _ => {
                    let value = border::read(c, ty, at);
                    let text = made(c, &tanda_std::text(&value));
                    c.let_go();
                    text
                }
            }
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_format(c: *mut Context, value: u64, ty: u64, format: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let value = border::read(c, ty as Ty, value as At);
            let shown = tanda_std::format(&value, text(format as At));
            c.let_go();
            made(c, &shown?)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_len(_: *mut Context, text: u64) -> u64 {
    unsafe { characters(text as At) as u64 }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_compare(_: *mut Context, a: u64, b: u64) -> u64 {
    unsafe { bytes(a as At).cmp(bytes(b as At)) as i64 as u64 }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_equal(_: *mut Context, a: u64, b: u64) -> u64 {
    unsafe { (a == b || bytes(a as At) == bytes(b as At)) as u64 }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_char(c: *mut Context, from: u64, at: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let from = from as At;
            let Some(first) = text(from).get(at as usize..).and_then(|rest| rest.chars().next()) else {
                return Err(no_item(at as i64, len(from)));
            };
            if first.is_ascii() {
                return Ok(character(c, first as u8) as u64);
            }
            let new = new_bytes(c, first.encode_utf8(&mut [0; 4]).as_bytes())?;
            set_info(new, 1);
            Ok(new as u64)
        })
    }
}

/// The byte where so many characters end.
fn skip(text: &str, characters: usize) -> usize {
    text.char_indices().nth(characters).map_or(text.len(), |(at, _)| at)
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn slice(c: *mut Context, value: u64, ty: u64, from: u64, to: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (value, a, b) = (value as At, from as i64, to as i64);
            let types = &c.tables.types;
            let kind = &types.get(ty as Ty).kind;
            let (length, what) = match kind {
                Kind::Str => (characters(value), "a text"),
                Kind::Bytes => (len(value), "data"),
                Kind::List(_) => (len(value), "a list"),
                _ => return Err(fault("something that has parts")),
            };
            if !(0 <= a && a <= b && b <= length as i64) {
                return Err(outside(a, b, what, length));
            }
            let (mut a, mut b) = (a as usize, b as usize);
            if (a, b) == (0, length) {
                retain(value);
                return Ok(value as u64);
            }
            match kind {
                Kind::List(item) => {
                    let new = lists::with_room(c, *item, b - a)?;
                    lists::extend(types, new, *item, body(value).add(a * types.get(*item).size as usize), b - a);
                    Ok(new as u64)
                }
                Kind::Str => {
                    let (whole, count) = (text(value), b - a);
                    if length != len(value) {
                        a = skip(whole, a);
                        b = a + skip(&whole[a..], count);
                    }
                    let new = new_str(c, &whole[a..b])?;
                    if owners(new) == 1 {
                        set_info(new, count as i64);
                    }
                    Ok(new as u64)
                }
                _ => new_bytes(c, &bytes(value)[a..b]).map(|new| new as u64),
            }
        })
    }
}
