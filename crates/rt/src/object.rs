//! The head of an object, and the parts of a value in memory. Everything here is reading and writing at an address, which is what most of the
//! runtime is made of.
//!
//! **Why this is sound**, for the whole crate: an address comes from generated code, which keeps the promises of `abi`, or from `Heap`. It
//! leads to an object of the type that is named beside it, laid out as `layout` says, and nobody else changes the object during a call: a
//! run has one thread, its heap belongs to its context, and references into objects are not kept over anything that changes them. The one
//! thing that several runs share is constant data of the image. Of that only the owners and the number of characters are ever written, and
//! both go through atomic cells here, without an order. A lost count does not matter there: it stays far away from 0 and from 1.
use crate::layout::{Kind, Layout, Ty, Types};
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use tanda_ir::object::{BODY, CAP, COUNT, INFO, LEN};
use tanda_ir::Mem;

/// The address of an object, of a value, or of a part
pub type At = *mut u8;

/// Bytes of the head
pub const HEAD: usize = BODY as usize;

/// # Safety
/// Eight bytes can be read there.
#[inline(always)]
pub unsafe fn get(at: At, offset: i32) -> u64 {
    unsafe { at.offset(offset as isize).cast::<u64>().read() }
}

/// # Safety
/// Eight bytes can be written there.
#[inline(always)]
pub unsafe fn put(at: At, offset: i32, x: u64) {
    unsafe { at.offset(offset as isize).cast::<u64>().write(x) }
}

/// The pointer that lies there.
///
/// # Safety
/// As for `get`.
#[inline(always)]
pub unsafe fn pointer(at: At, offset: i32) -> At {
    unsafe { at.offset(offset as isize).cast::<At>().read() }
}

/// # Safety
/// As for `put`.
#[inline(always)]
pub unsafe fn put_pointer(at: At, offset: i32, x: At) {
    unsafe { at.offset(offset as isize).cast::<At>().write(x) }
}

/// # Safety
/// It is an object.
#[inline(always)]
unsafe fn shared<'a>(object: At, offset: i32) -> &'a AtomicI64 {
    unsafe { AtomicI64::from_ptr(object.offset(offset as isize).cast()) }
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn owners(object: At) -> i64 {
    unsafe { shared(object, COUNT) }.load(Relaxed)
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn set_owners(object: At, n: i64) {
    unsafe { shared(object, COUNT) }.store(n, Relaxed);
}

/// One more owner.
///
/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn retain(object: At) {
    unsafe { set_owners(object, owners(object) + 1) }
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn info(object: At) -> i64 {
    unsafe { shared(object, INFO) }.load(Relaxed)
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn set_info(object: At, x: i64) {
    unsafe { shared(object, INFO) }.store(x, Relaxed);
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn len(object: At) -> usize {
    unsafe { get(object, LEN) as usize }
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn cap(object: At) -> usize {
    unsafe { get(object, CAP) as usize }
}

/// # Safety
/// It is an object with one owner.
#[inline(always)]
pub unsafe fn set_len(object: At, n: usize) {
    unsafe { put(object, LEN, n as u64) }
}

/// # Safety
/// It is an object with one owner.
#[inline(always)]
pub unsafe fn set_cap(object: At, n: usize) {
    unsafe { put(object, CAP, n as u64) }
}

/// # Safety
/// It is an object.
#[inline(always)]
pub unsafe fn body(object: At) -> At {
    unsafe { object.add(HEAD) }
}

/// The bytes of a Str or Bytes.
///
/// # Safety
/// It is one of these, and it does not change as long as the bytes are used.
#[inline(always)]
pub unsafe fn bytes<'a>(object: At) -> &'a [u8] {
    unsafe { std::slice::from_raw_parts(body(object), len(object)) }
}

/// # Safety
/// It is a Str, which is always UTF-8, and it does not change as long as the text is used.
#[inline(always)]
pub unsafe fn text<'a>(object: At) -> &'a str {
    unsafe { std::str::from_utf8_unchecked(bytes(object)) }
}

/// Copies the bytes of a value. It has the same owners as before.
///
/// # Safety
/// There is a value of this size, room for another one, and they do not overlap.
#[inline(always)]
pub unsafe fn copy(from: At, to: At, size: usize) {
    // Nearly all values are one word, and then this is a load and a store.
    if size == 8 {
        return unsafe { put(to, 0, get(from, 0)) };
    }
    unsafe { std::ptr::copy_nonoverlapping(from, to, size) }
}

/// The pointers in a value of this type
pub fn pointers(layout: &Layout) -> impl Iterator<Item = (usize, Ty)> + '_ {
    layout.parts.iter().filter(|p| p.mem == Mem::Ptr).filter_map(|p| p.object.map(|ty| (p.at as usize, ty)))
}

/// One more owner for everything that a value owns.
///
/// # Safety
/// There is a value of this type.
#[inline]
pub unsafe fn retain_value(types: &Types, ty: Ty, at: At) {
    for (offset, _) in pointers(types.get(ty)) {
        let object = unsafe { pointer(at.add(offset), 0) };
        if !object.is_null() {
            unsafe { retain(object) };
        }
    }
}

/// The same for so many values, one after the other.
///
/// # Safety
/// They are there.
pub unsafe fn retain_values(types: &Types, ty: Ty, at: At, count: usize) {
    let layout = types.get(ty);
    if pointers(layout).next().is_none() {
        return;
    }
    for i in 0..count {
        unsafe { retain_value(types, ty, at.add(i * layout.size as usize)) };
    }
}

/// What is in the box, when a value of this type lies in one.
///
/// # Safety
/// There is a value of this type.
#[inline]
pub unsafe fn open(types: &Types, ty: Ty, at: At) -> (Ty, At) {
    match types.get(ty).kind {
        Kind::Boxed(inner) => (inner, unsafe { body(pointer(at, 0)) }),
        _ => (ty, at),
    }
}
