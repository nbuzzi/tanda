//! Objects: how they are made, and what happens when the last owner is gone.
use crate::context::Context;
use crate::errors::{guard, Fault};
use crate::heap::Heap;
use crate::layout::{objects, Kind, Ty, Types};
use crate::object::*;
use std::ptr::null_mut;
use tanda_core::{Error, Value};
use tanda_ir::object::{BODY, COUNT};

/// What is said when the system gives no more memory, or a limit of the heap is passed. The interpreter has no such error, because the
/// process ends there.
#[cold]
pub fn no_memory() -> Fault {
    Box::new(Error::new("R009", "there is no memory left"))
}

/// An object with one owner, everything in its head 0, and a body with undefined contents.
#[inline]
pub fn object(heap: &mut Heap, body: usize) -> Result<At, Fault> {
    let object = body.checked_add(HEAD).and_then(|bytes| heap.alloc(bytes)).ok_or_else(no_memory)?;
    // SAFETY: there is room for the head.
    unsafe {
        put(object, COUNT, 1);
        put(object, COUNT + 8, 0);
        put(object, COUNT + 16, 0);
        put(object, COUNT + 24, 0);
    }
    Ok(object)
}

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn new(c: *mut Context, body: u64) -> u64 {
    unsafe { guard(c, |c| object(&mut c.heap, usize::try_from(body).unwrap_or(usize::MAX)).map(|o| o as u64)) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn drop(c: *mut Context, object: u64, ty: u64) -> u64 {
    // SAFETY: the first argument is the context, and nobody else uses it during the call.
    let c = unsafe { &mut *c };
    unsafe { bury(&mut c.heap, &c.tables.types, object as At, ty as Ty) };
    0
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn free(c: *mut Context, object: u64) -> u64 {
    // SAFETY: as in `drop`.
    unsafe { (*c).heap.free(object as At) };
    0
}

/// One owner less, and the object is gone with the last one. Nothing when it is null.
///
/// # Safety
/// It is an object of this type, and the caller gives away one of its owners.
#[inline]
pub unsafe fn release(heap: &mut Heap, types: &Types, object: At, ty: Ty) {
    if object.is_null() {
        return;
    }
    unsafe {
        let left = owners(object) - 1;
        set_owners(object, left);
        if left == 0 {
            bury(heap, types, object, ty);
        }
    }
}

/// Releases everything that a value owns.
///
/// # Safety
/// There is a value of this type. Afterwards the memory means nothing.
pub unsafe fn release_value(heap: &mut Heap, types: &Types, ty: Ty, at: At) {
    for (offset, object) in pointers(types.get(ty)) {
        unsafe { release(heap, types, pointer(at.add(offset), 0), object) };
    }
}

/// # Safety
/// So many values of this type lie there.
pub unsafe fn release_values(heap: &mut Heap, types: &Types, ty: Ty, at: At, count: usize) {
    let layout = types.get(ty);
    if pointers(layout).next().is_none() {
        return;
    }
    for i in 0..count {
        unsafe { release_value(heap, types, ty, at.add(i * layout.size as usize)) };
    }
}

/// Objects without owners that wait to be taken apart. The list goes through the objects themselves: the cell of the owners has the next
/// one, and the word in front of the block the type. So any value can be freed without asking for memory and without using the stack.
struct Waiting(At);

impl Waiting {
    /// # Safety
    /// It is an object of this type, or null, and one of its owners is given away.
    #[inline]
    unsafe fn release(&mut self, heap: &mut Heap, types: &Types, object: At, ty: Ty) {
        if object.is_null() {
            return;
        }
        unsafe {
            let left = owners(object) - 1;
            set_owners(object, left);
            if left != 0 {
                return;
            }
            match types.get(ty).kind {
                Kind::Str | Kind::Bytes => heap.free(object),
                _ => self.push(object, ty),
            }
        }
    }

    unsafe fn push(&mut self, object: At, ty: Ty) {
        unsafe {
            put_pointer(object, COUNT, self.0);
            put(object, -8, get(object, -8) as u32 as u64 | (ty as u64) << 32);
        }
        self.0 = object;
    }

    /// Everything that a value owns
    unsafe fn values(&mut self, heap: &mut Heap, types: &Types, ty: Ty, at: At, count: usize) {
        let layout = types.get(ty);
        if pointers(layout).next().is_none() {
            return;
        }
        for i in 0..count {
            let at = unsafe { at.add(i * layout.size as usize) };
            for (offset, object) in pointers(layout) {
                unsafe { self.release(heap, types, pointer(at.add(offset), 0), object) };
            }
        }
    }
}

/// Frees an object without owners, and what nobody owns after that.
///
/// # Safety
/// It is an object of this type from this heap, and nobody uses it any more. Its count means nothing.
pub unsafe fn bury(heap: &mut Heap, types: &Types, object: At, ty: Ty) {
    let mut waiting = Waiting(null_mut());
    unsafe { waiting.push(object, ty) };
    while !waiting.0.is_null() {
        let object = waiting.0;
        // SAFETY: what is in the list is an object whose contents are still there, and `push` wrote its type.
        unsafe {
            waiting.0 = pointer(object, COUNT);
            let ty = (get(object, -8) >> 32) as Ty;
            match &types.get(ty).kind {
                Kind::List(item) => waiting.values(heap, types, *item, body(object), len(object)),
                Kind::Map(entry) => {
                    let entries = pointer(object, objects::ENTRIES);
                    if !entries.is_null() {
                        waiting.values(heap, types, *entry, entries, len(object));
                        heap.free(entries);
                    }
                    let table = pointer(object, crate::maps::TABLE);
                    if !table.is_null() {
                        heap.free(table);
                    }
                }
                Kind::Boxed(inner) => waiting.values(heap, types, *inner, body(object), 1),
                Kind::Func => waiting.values(heap, types, info(object) as Ty, object.offset(objects::CAPTURED as isize), 1),
                Kind::Json => scatter(object.offset(BODY as isize).cast::<Value>().read()),
                _ => {}
            }
            heap.free(object);
        }
    }
}

/// Drops data without going down into it. Text and numbers have nothing inside, and only lists and maps of data do.
pub fn scatter(value: Value) {
    let mut waiting = vec![];
    let mut next = Some(value);
    while let Some(value) = next {
        let mut keep = |v: Value| {
            if matches!(v, Value::List(_) | Value::Map(_)) {
                waiting.push(v);
            }
        };
        match value {
            Value::List(items) => std::sync::Arc::into_inner(items).into_iter().flatten().for_each(&mut keep),
            Value::Map(map) => std::sync::Arc::into_inner(map).into_iter().flatten().for_each(|(_, v)| keep(v)),
            _ => {}
        }
        next = waiting.pop();
    }
}
