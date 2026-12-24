//! Lists. The items lie flat behind the head of the object.
use crate::context::{Call, Context};
use crate::errors::{guard, Fault};
use crate::layout::{Kind, Ty, Types};
use crate::memory::{self, no_memory, object};
use crate::object::*;
use crate::values::sorted;
use crate::words::{error, fault, no_item, too_large};
use crate::{border, limits, maps};
use std::cmp::Ordering;

#[inline(always)]
pub fn item_of(types: &Types, ty: Ty) -> Result<Ty, Fault> {
    match types.get(ty).kind {
        Kind::List(item) => Ok(item),
        _ => Err(fault("a list")),
    }
}

/// An empty list of these items, with one owner and room for at least so many. The limit was looked at by the caller, except that no
/// list says that it has room for more than the limit: the quick way of `push` looks at the room alone.
#[inline]
pub fn with_room(c: &mut Context, item: Ty, room: usize) -> Result<At, Fault> {
    let size = c.tables.types.get(item).size as usize;
    let list = object(&mut c.heap, room.checked_mul(size).ok_or_else(no_memory)?)?;
    // SAFETY: a new object.
    unsafe { set_room(c, list, size, room) };
    Ok(list)
}

/// Writes down how many items fit in the block, `least` or more.
#[inline(always)]
unsafe fn set_room(c: &Context, list: At, size: usize, least: usize) {
    unsafe {
        let fit = if size == 0 { usize::MAX } else { (c.heap.room(list) - HEAD) / size };
        set_cap(list, fit.min(c.items()).max(least));
    }
}

/// The same items in a list with one owner and room for `more`. The list is taken, also when it fails.
///
/// # Safety
/// It is a list of this type, and the caller gives away one owner.
#[inline]
pub unsafe fn reserve(c: &mut Context, list: At, ty: Ty, more: usize) -> Result<At, Fault> {
    unsafe {
        let need = len(list).saturating_add(more);
        if owners(list) == 1 && need <= cap(list) {
            return Ok(list);
        }
        let types = &c.tables.types;
        match enlarge(c, list, ty, need) {
            Ok(list) => Ok(list),
            Err(error) => {
                memory::release(&mut c.heap, types, list, ty);
                Err(error)
            }
        }
    }
}

/// After an error the list still belongs to the caller.
unsafe fn enlarge(c: &mut Context, list: At, ty: Ty, need: usize) -> Result<At, Fault> {
    let types = &c.tables.types;
    unsafe {
        let (item, n) = (item_of(types, ty)?, len(list));
        if need > c.items() && need > n {
            return Err(too_large(c.limits.items));
        }
        let size = types.get(item).size as usize;
        if owners(list) == 1 {
            let room = need.max(cap(list).saturating_mul(2)).max(4).min(c.items().max(need));
            let bytes = room.checked_mul(size).and_then(|b| b.checked_add(HEAD)).ok_or_else(no_memory)?;
            let new = c.heap.grow(list, HEAD + n * size, bytes).ok_or_else(no_memory)?;
            set_room(c, new, size, room);
            return Ok(new);
        }
        // Who asks for one more is likely to ask again.
        let room = if need > n { need.saturating_add(need / 2).min(c.items().max(need)) } else { need };
        let new = with_room(c, item, room)?;
        copy(body(list), body(new), n * size);
        retain_values(types, item, body(new), n);
        set_len(new, n);
        limits::hurry(c, n as u64 / 32);
        memory::release(&mut c.heap, types, list, ty);
        Ok(new)
    }
}

/// Makes sure that the list at this place has one owner and room for `more`, and gives it. After an error it is as it was.
///
/// # Safety
/// There is a list of this type.
#[inline]
pub unsafe fn own(c: &mut Context, place: At, ty: Ty, more: usize) -> Result<At, Fault> {
    unsafe {
        let list = pointer(place, 0);
        let need = len(list).saturating_add(more);
        if owners(list) == 1 && need <= cap(list) {
            return Ok(list);
        }
        let new = enlarge(c, list, ty, need)?;
        put_pointer(place, 0, new);
        Ok(new)
    }
}

/// The position in a list. A negative one counts from the end.
#[inline(always)]
pub fn position(at: i64, len: usize) -> Result<usize, Fault> {
    let i = if at < 0 { at.wrapping_add(len as i64) } else { at } as usize;
    if i < len {
        Ok(i)
    } else {
        Err(no_item(at, len))
    }
}

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_new(c: *mut Context, ty: u64, room: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let item = item_of(&c.tables.types, ty as Ty)?;
            c.fits_items(usize::try_from(room).unwrap_or(usize::MAX))?;
            with_room(c, item, room as usize).map(|list| list as u64)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_room(c: *mut Context, list: u64, ty: u64, more: u64) -> u64 {
    unsafe { guard(c, |c| reserve(c, list as At, ty as Ty, more as usize).map(|list| list as u64)) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_push(c: *mut Context, place: u64, ty: u64, item: u64) -> u64 {
    unsafe { guard(c, |c| push(c, place as At, ty as Ty, item as At).map(|()| 0)) }
}

/// The item is taken, also when it fails.
///
/// # Safety
/// `place` leads to a list of this type, and `item` to one of its items.
#[inline]
pub unsafe fn push(c: &mut Context, place: At, ty: Ty, item: At) -> Result<(), Fault> {
    let types = &c.tables.types;
    unsafe {
        let of = item_of(types, ty)?;
        match own(c, place, ty, 1) {
            Ok(list) => {
                let (n, size) = (len(list), types.get(of).size as usize);
                copy(item, body(list).add(n * size), size);
                set_len(list, n + 1);
                Ok(())
            }
            Err(error) => {
                memory::release_value(&mut c.heap, types, of, item);
                Err(error)
            }
        }
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_at(c: *mut Context, list: u64, ty: u64, at: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (list, size) = (list as At, c.tables.types.get(item_of(&c.tables.types, ty as Ty)?).size as usize);
            Ok(body(list).add(position(at as i64, len(list))? * size) as u64)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_change(c: *mut Context, place: u64, ty: u64, at: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let size = c.tables.types.get(item_of(&c.tables.types, ty as Ty)?).size as usize;
            let at = position(at as i64, len(pointer(place as At, 0)))?;
            Ok(body(own(c, place as At, ty as Ty, 0)?).add(at * size) as u64)
        })
    }
}

/// Adds copies of these items at the end of a list that has one owner and the room.
///
/// # Safety
/// So many items lie there.
pub unsafe fn extend(types: &Types, list: At, item: Ty, from: At, count: usize) {
    unsafe {
        let (n, size) = (len(list), types.get(item).size as usize);
        let to = body(list).add(n * size);
        copy(from, to, count * size);
        retain_values(types, item, to, count);
        set_len(list, n + count);
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_concat(c: *mut Context, a: u64, b: u64, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let types = &c.tables.types;
            let (a, b, ty) = (a as At, b as At, ty as Ty);
            let item = item_of(types, ty)?;
            if len(b) == 0 {
                return Ok(a as u64);
            }
            if len(a) == 0 && !(owners(a) == 1 && cap(a) >= len(b)) {
                retain(b);
                memory::release(&mut c.heap, types, a, ty);
                return Ok(b as u64);
            }
            let list = reserve(c, a, ty, len(b))?;
            extend(types, list, item, body(b), len(b));
            Ok(list as u64)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_range(c: *mut Context, from: u64, to: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (from, to) = (from as i64, to as i64);
            let count = to.saturating_sub(from).max(0) as usize;
            c.fits_items(count)?;
            let list = object(&mut c.heap, count.checked_mul(8).ok_or_else(no_memory)?)?;
            set_room(c, list, 8, count);
            let items = body(list).cast::<i64>();
            (0..count).for_each(|i| items.add(i).write(from + i as i64));
            set_len(list, count);
            limits::hurry(c, count as u64 / 32);
            Ok(list as u64)
        })
    }
}

/// A list with copies of the items at these positions.
///
/// # Safety
/// It is a list of this type of items, and the positions are inside of it.
pub unsafe fn gather(c: &mut Context, list: At, item: Ty, order: &[u32]) -> Result<At, Fault> {
    let types = &c.tables.types;
    let new = with_room(c, item, order.len())?;
    unsafe {
        let (size, from, to) = (types.get(item).size as usize, body(list), body(new));
        order.iter().enumerate().for_each(|(i, at)| copy(from.add(*at as usize * size), to.add(i * size), size));
        retain_values(types, item, to, order.len());
        set_len(new, order.len());
    }
    Ok(new)
}

/// The positions of the items in the order of `sort`. Equal ones keep their order.
///
/// # Safety
/// So many values of this type lie there.
pub unsafe fn sort(types: &Types, ty: Ty, at: At, count: usize) -> Result<Vec<u32>, Fault> {
    if count > u32::MAX as usize {
        return Err(no_memory());
    }
    let size = types.get(ty).size as usize;
    let mut order: Vec<u32> = (0..count as u32).collect();
    unsafe {
        match types.get(ty).kind {
            // The position makes equal keys keep their order.
            Kind::Int => {
                let mut pairs: Vec<(i64, u32)> = (0..count).map(|i| (get(at.add(i * 8), 0) as i64, i as u32)).collect();
                pairs.sort_unstable();
                order.iter_mut().zip(pairs).for_each(|(o, (_, i))| *o = i);
            }
            Kind::Str => {
                let text = |i: &u32| bytes(pointer(at.add(*i as usize * 8), 0));
                order.sort_by(|a, b| text(a).cmp(text(b)));
            }
            _ => order.sort_by(|a, b| sorted(types, ty, at.add(*a as usize * size), at.add(*b as usize * size))),
        }
    }
    Ok(order)
}

/// The first of the smallest or largest values.
///
/// # Safety
/// So many values of this type lie there.
pub unsafe fn best(types: &Types, ty: Ty, at: At, count: usize, wanted: Ordering) -> Option<usize> {
    let size = types.get(ty).size as usize;
    (0..count).reduce(|a, b| if unsafe { sorted(types, ty, at.add(b * size), at.add(a * size)) } == wanted { b } else { a })
}

/// Writes an Option of the item at this position, or None.
///
/// # Safety
/// There is room for an Option of this type of items, and the position is one of the list.
pub unsafe fn write_item(c: &mut Context, list: At, item: Ty, at: Option<usize>, option: Ty, to: At) -> Result<(), Fault> {
    let types = &c.tables.types;
    unsafe {
        let (option, to) = border::make(c, option, to)?;
        if let Some(at) = at {
            let size = types.get(item).size as usize;
            let to = border::some(types, option, to);
            copy(body(list).add(at * size), to, size);
            retain_value(types, item, to);
        }
    }
    Ok(())
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn combine(c: *mut Context, how: u64, list: u64, keys: u64, call: u64, result: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let tables = c.tables;
            let (list, keys, to) = (list as At, keys as At, result as At);
            if len(list) != len(keys) {
                return Err(fault("a key for each item"));
            }
            combined(c, how, list, keys, &tables.calls[call as usize], to)?;
            limits::hurry(c, len(list) as u64 / 8);
            Ok(0)
        })
    }
}

unsafe fn combined(c: &mut Context, how: u64, list: At, keys: At, call: &Call, to: At) -> Result<(), Fault> {
    let types = &c.tables.types;
    let Kind::Fields(args) = &types.get(call.args).kind else { return Err(fault("the arguments")) };
    let (item, key) = (item_of(types, args[0].ty)?, item_of(types, args[1].ty)?);
    let (n, key_size, item_size) = unsafe { (len(list), types.get(key).size as usize, types.get(item).size as usize) };
    unsafe {
        match how {
            0 => {
                let order = sort(types, key, body(keys), n)?;
                put_pointer(to, 0, gather(c, list, item, &order)?);
            }
            1 | 2 => {
                let wanted = if how == 1 { Ordering::Less } else { Ordering::Greater };
                write_item(c, list, item, best(types, key, body(keys), n, wanted), call.result, to)?;
            }
            3 => {
                let entry = maps::entry_of(types, call.result)?;
                let (_, group) = maps::fields(types, entry);
                let map = maps::with_room(c, entry, 0)?;
                let each = |c: &mut Context| -> Result<(), Fault> {
                    for i in 0..n {
                        let key_at = body(keys).add(i * key_size);
                        let (there, new) = maps::add(c, map, entry, key_at)?;
                        let place = there.add(group.at as usize);
                        if new {
                            // The entry has the key and a group that is null, so it can be released from here on.
                            retain_value(types, key, key_at);
                            let list = with_room(c, item, 1)?;
                            put_pointer(place, 0, list);
                        }
                        let one = own(c, place, group.ty, 1)?;
                        extend(types, one, item, body(list).add(i * item_size), 1);
                    }
                    Ok(())
                };
                if let Err(error) = each(c) {
                    memory::release(&mut c.heap, types, map, call.result);
                    return Err(error);
                }
                put_pointer(to, 0, map);
            }
            4 => {
                let Kind::Fields(sides) = &types.get(call.result).kind else { return Err(fault("two lists")) };
                let side =
                    |want: u8| (0..n as u32).filter(|i| (body(keys).add(*i as usize).read() != 0) == (want == 1)).collect::<Vec<_>>();
                let yes = gather(c, list, item, &side(1))?;
                match gather(c, list, item, &side(0)) {
                    Ok(no) => {
                        put_pointer(to, sides[0].at as i32, yes);
                        put_pointer(to, sides[1].at as i32, no);
                    }
                    Err(error) => {
                        memory::release(&mut c.heap, types, yes, call.result_part(types, 0));
                        return Err(error);
                    }
                }
            }
            _ => return Err(error("R009", "a mistake of tanda itself: another way to combine")),
        }
    }
    Ok(())
}

impl Call {
    /// The type of the n-th part of a result that is a tuple
    fn result_part(&self, types: &Types, n: usize) -> Ty {
        match &types.get(self.result).kind {
            Kind::Fields(fields) => fields[n].ty,
            _ => self.result,
        }
    }
}
