//! Maps: entries in the order of insertion, one after the other and without holes, and beside them an open table of positions.
//!
//! The table has a power of two of words. 0 is an empty place; else the lower half is a position plus 1, and the upper half the hash of its
//! key. A key belongs at the place that the upper bits of its hash say, or at the next free one behind it. The hash is in the table, so
//! growing does not look at the keys, and few entries whose key is another one are touched. A small map has no table: looking at a few
//! keys is faster than a hash.
use crate::context::Context;
use crate::errors::{guard, Fault};
use crate::layout::{objects::ENTRIES, Field, Kind, Ty, Types};
use crate::memory::{self, no_memory, object};
use crate::object::*;
use crate::values::{hash, hash_bytes, same};
use crate::words::{fault, names_of, no_key, too_large, SHOWN};
use crate::{border, limits};
use std::ptr::{copy_nonoverlapping, null_mut};
use tanda_core::Value;

/// Address of the table, or null
pub const TABLE: i32 = ENTRIES + 8;
/// The table has 2 to the power of this many places.
const BITS: i32 = ENTRIES + 16;
const BODY_SIZE: usize = 24;
/// The most entries without a table
const SMALL: usize = 8;
/// A position and one more fit in half a word.
const MOST: usize = u32::MAX as usize - 1;

/// Key and value in an entry
#[inline(always)]
pub fn fields(types: &Types, entry: Ty) -> (Field, Field) {
    match &types.get(entry).kind {
        Kind::Fields(f) => (f[0], f[1]),
        _ => unreachable!("an entry has a key and a value"),
    }
}

#[inline(always)]
pub fn entry_of(types: &Types, ty: Ty) -> Result<Ty, Fault> {
    match types.get(ty).kind {
        Kind::Map(entry) => Ok(entry),
        _ => Err(fault("a map")),
    }
}

/// # Safety
/// It is a map.
#[inline(always)]
pub unsafe fn entries(map: At) -> At {
    unsafe { pointer(map, ENTRIES) }
}

/// An empty map, with room for so many entries.
pub fn with_room(c: &mut Context, entry: Ty, room: usize) -> Result<At, Fault> {
    let map = object(&mut c.heap, BODY_SIZE)?;
    // SAFETY: the body has these three words.
    unsafe {
        put_pointer(map, ENTRIES, null_mut());
        put_pointer(map, TABLE, null_mut());
        put(map, BITS, 0);
        if room > 0 {
            if let Err(error) = reserve(c, map, entry, room) {
                c.heap.free(map);
                return Err(error);
            }
        }
    }
    Ok(map)
}

/// Room for so many entries in all. A failure changes nothing.
unsafe fn reserve(c: &mut Context, map: At, entry: Ty, room: usize) -> Result<(), Fault> {
    unsafe {
        if room <= cap(map) {
            return Ok(());
        }
        let size = c.tables.types.get(entry).size as usize;
        let bytes = room.max(cap(map) * 2).max(4).checked_mul(size.max(1)).ok_or_else(no_memory)?;
        let old = entries(map);
        let new = if old.is_null() { c.heap.alloc(bytes) } else { c.heap.grow(old, len(map) * size, bytes) };
        let new = new.ok_or_else(no_memory)?;
        put_pointer(map, ENTRIES, new);
        set_cap(map, c.heap.room(new) / size.max(1));
    }
    Ok(())
}

/// The upper half of a word of the table
#[inline(always)]
unsafe fn hash_key(types: &Types, seeds: [u64; 2], key: Ty, at: At) -> u64 {
    unsafe {
        let h = match types.get(key).kind {
            Kind::Str => hash_bytes(seeds, seeds[0], bytes(pointer(at, 0))),
            Kind::Int => crate::values::fold(seeds[0] ^ get(at, 0), seeds[1]),
            // Every type that can be a key has a hash.
            _ => hash(types, seeds, seeds[0], key, at).unwrap_or(0),
        };
        h >> 32
    }
}

/// The place in the table of the entry that is `wanted`, or the free place where the search ends.
///
/// # Safety
/// The table has 2 to the power of `bits` words, and some of them are 0.
#[inline(always)]
pub unsafe fn probe(table: At, bits: u64, hash: u64, mut wanted: impl FnMut(usize) -> bool) -> (usize, Option<usize>) {
    let mask = (1usize << bits) - 1;
    let mut i = (hash >> (32 - bits)) as usize;
    loop {
        // SAFETY: the mask keeps it inside, and a third of the table is empty, so the search ends.
        let word = unsafe { table.cast::<u64>().add(i).read() };
        if word == 0 {
            return (i, None);
        }
        let position = (word as u32 - 1) as usize;
        if word >> 32 == hash && wanted(position) {
            return (i, Some(position));
        }
        i = (i + 1) & mask;
    }
}

/// The position of this key, when it is there, and else the place in the table for it. `hash` is that of the key and 0 without a table.
#[inline]
unsafe fn search(types: &Types, seeds: [u64; 2], map: At, entry: Ty, key: At) -> (u64, usize, Option<usize>) {
    unsafe {
        let layout = types.get(entry);
        let Kind::Fields(f) = &layout.kind else { return (0, 0, None) };
        let (first, size, ty) = (entries(map).wrapping_add(f[0].at as usize), layout.size as usize, f[0].ty);
        let table = pointer(map, TABLE);
        macro_rules! with {
            ($equal:expr) => {{
                let equal = $equal;
                if table.is_null() {
                    return (0, 0, (0..len(map)).find(|i| equal(first.add(i * size))));
                }
                let hash = hash_key(types, seeds, ty, key);
                let (place, found) = probe(table, get(map, BITS), hash, |i| equal(first.add(i * size)));
                (hash, place, found)
            }};
        }
        match types.get(ty).kind {
            Kind::Str => {
                let wanted = bytes(pointer(key, 0));
                with!(|at: At| bytes(pointer(at, 0)) == wanted)
            }
            Kind::Int => {
                let wanted = get(key, 0);
                with!(|at: At| get(at, 0) == wanted)
            }
            _ => with!(|at: At| same(types, seeds, ty, at, key)),
        }
    }
}

/// The position of an entry
///
/// # Safety
/// It is a map with this type of entries, and a key of it.
#[inline]
pub unsafe fn find(types: &Types, seeds: [u64; 2], map: At, entry: Ty, key: At) -> Option<usize> {
    unsafe { search(types, seeds, map, entry, key).2 }
}

/// Makes the table for `count` entries: from the one before, or from the keys when there was none.
unsafe fn index(c: &mut Context, map: At, entry: Ty, count: usize) -> Result<(), Fault> {
    unsafe {
        let bits = (count * 2).next_power_of_two().ilog2().max(5) as u64;
        if bits > 32 {
            return Err(no_memory());
        }
        let table = c.heap.alloc(8 << bits).ok_or_else(no_memory)?;
        table.write_bytes(0, 8 << bits);
        let add = |hash: u64, position: usize| {
            let (place, _) = probe(table, bits, hash, |_| false);
            table.cast::<u64>().add(place).write(hash << 32 | (position as u64 + 1));
        };
        let old = pointer(map, TABLE);
        if old.is_null() {
            let types = &c.tables.types;
            let (key, size) = (fields(types, entry).0, types.get(entry).size as usize);
            for i in 0..len(map) {
                add(hash_key(types, c.seeds, key.ty, entries(map).add(i * size + key.at as usize)), i);
            }
        } else {
            for i in 0..1usize << get(map, BITS) {
                let word = old.cast::<u64>().add(i).read();
                if word != 0 {
                    add(word >> 32, (word as u32 - 1) as usize);
                }
            }
            c.heap.free(old);
        }
        put_pointer(map, TABLE, table);
        put(map, BITS, bits);
    }
    Ok(())
}

/// Room for one more entry in the entries and in the table. A failure changes nothing that can be seen.
#[inline]
unsafe fn ready(c: &mut Context, map: At, entry: Ty) -> Result<bool, Fault> {
    unsafe {
        let n = len(map);
        if n >= c.limits.items.min(MOST) {
            return Err(too_large(c.limits.items.min(MOST)));
        }
        if n == cap(map) {
            reserve(c, map, entry, n + 1)?;
        }
        let table = pointer(map, TABLE);
        let full = if table.is_null() { n >= SMALL } else { (n + 1) * 3 > 2 << get(map, BITS) };
        if full {
            index(c, map, entry, n + 1)?;
        }
        Ok(full)
    }
}

/// The address of the entry with this key, and whether it is new. A new one has the bytes of the key, whose owners are now those of the
/// entry, and a value of zeros. The map has one owner.
///
/// # Safety
/// It is a map with one owner and this type of entries, and a key.
#[inline]
pub unsafe fn add(c: &mut Context, map: At, entry: Ty, key_at: At) -> Result<(At, bool), Fault> {
    let types = &c.tables.types;
    unsafe {
        let size = types.get(entry).size as usize;
        let (mut hash, mut place, found) = search(types, c.seeds, map, entry, key_at);
        if let Some(i) = found {
            return Ok((entries(map).add(i * size), false));
        }
        if ready(c, map, entry)? {
            (hash, place, _) = search(types, c.seeds, map, entry, key_at);
        }
        let (n, key) = (len(map), fields(types, entry).0);
        let at = entries(map).add(n * size);
        at.write_bytes(0, size);
        copy(key_at, at.add(key.at as usize), types.get(key.ty).size as usize);
        let table = pointer(map, TABLE);
        if !table.is_null() {
            table.cast::<u64>().add(place).write(hash << 32 | (n as u64 + 1));
        }
        set_len(map, n + 1);
        Ok((at, true))
    }
}

/// A key from the border, for `border::write`: puts it into the map at this place and gives the address of the entry.
///
/// # Safety
/// `place` leads to a map of this type with one owner.
pub unsafe fn write_key(c: &mut Context, place: At, ty: Ty, value: &Value, key: Field) -> Result<At, Fault> {
    let types = &c.tables.types;
    let entry = entry_of(types, ty)?;
    let mut room = [0u64; crate::layout::MAX_PARTS + 1];
    // SAFETY: a key that is not in a box has at most `MAX_PARTS` parts of 8 bytes.
    unsafe {
        let at = room.as_mut_ptr().cast::<u8>();
        border::write(c, key.ty, value, at)?;
        match add(c, pointer(place, 0), entry, at) {
            Ok((there, true)) => Ok(there),
            // The keys of a `Value` are all different.
            other => {
                memory::release_value(&mut c.heap, types, key.ty, at);
                Err(other.err().unwrap_or_else(|| fault("another key")))
            }
        }
    }
}

/// Makes sure that the map at this place has one owner, and gives it.
///
/// # Safety
/// There is a map of this type.
#[inline]
pub unsafe fn own(c: &mut Context, place: At, ty: Ty) -> Result<At, Fault> {
    unsafe {
        let map = pointer(place, 0);
        if owners(map) == 1 {
            return Ok(map);
        }
        let types = &c.tables.types;
        let entry = entry_of(types, ty)?;
        let n = len(map);
        let new = with_room(c, entry, n)?;
        let old = pointer(map, TABLE);
        if !old.is_null() {
            let bytes = 8usize << get(map, BITS);
            match c.heap.alloc(bytes) {
                Some(table) => {
                    copy_nonoverlapping(old, table, bytes);
                    put_pointer(new, TABLE, table);
                    put(new, BITS, get(map, BITS));
                }
                None => {
                    memory::bury(&mut c.heap, types, new, ty);
                    return Err(no_memory());
                }
            }
        }
        if n > 0 {
            copy_nonoverlapping(entries(map), entries(new), n * types.get(entry).size as usize);
            retain_values(types, entry, entries(new), n);
        }
        set_len(new, n);
        limits::hurry(c, n as u64 / 16);
        put_pointer(place, 0, new);
        memory::release(&mut c.heap, types, map, ty);
        Ok(new)
    }
}

/// Takes an entry out. Those behind it move. The entry is copied to `to`, with its owners.
///
/// # Safety
/// It is a map with one owner, `at` is the position of an entry, and there is room for one.
pub unsafe fn take(c: &mut Context, map: At, entry: Ty, at: usize, to: At) {
    let types = &c.tables.types;
    unsafe {
        let (size, n) = (types.get(entry).size as usize, len(map));
        let there = entries(map).add(at * size);
        let table = pointer(map, TABLE);
        if !table.is_null() {
            let (bits, words) = (get(map, BITS), table.cast::<u64>());
            let mask = (1usize << bits) - 1;
            let key = there.add(fields(types, entry).0.at as usize);
            let hash = hash_key(types, c.seeds, fields(types, entry).0.ty, key);
            let mut hole = probe(table, bits, hash, |i| i == at).0;
            // Whatever stands behind the hole and belongs at it or before it moves there, so that no search stops too soon.
            let mut i = hole;
            loop {
                i = (i + 1) & mask;
                let word = words.add(i).read();
                if word == 0 {
                    break;
                }
                let home = (word >> 32 >> (32 - bits)) as usize;
                if (i.wrapping_sub(home) & mask) >= (i.wrapping_sub(hole) & mask) {
                    words.add(hole).write(word);
                    hole = i;
                }
            }
            words.add(hole).write(0);
            if at + 1 < n {
                for i in 0..=mask {
                    let word = words.add(i).read();
                    if word as u32 as usize > at + 1 {
                        words.add(i).write(word - 1);
                    }
                }
            }
        }
        copy(there, to, size);
        std::ptr::copy(there.add(size), there, (n - at - 1) * size);
        set_len(map, n - 1);
    }
}

/// The error of a key that is not there.
#[cold]
unsafe fn missing_key(c: &mut Context, map: At, entry: Ty, key: At) -> Fault {
    let types = &c.tables.types;
    unsafe {
        let (field, size) = (fields(types, entry).0, types.get(entry).size as usize);
        let first: Vec<Value> =
            (0..len(map).min(SHOWN)).map(|i| border::read(c, field.ty, entries(map).add(i * size + field.at as usize))).collect();
        let key = border::read(c, field.ty, key);
        no_key(&key, names_of(&first, len(map)))
    }
}

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_new(c: *mut Context, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let entry = entry_of(&c.tables.types, ty as Ty)?;
            with_room(c, entry, 0).map(|map| map as u64)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_find(c: *mut Context, map: u64, ty: u64, key: u64) -> u64 {
    // SAFETY: the first argument is the context, and nobody else uses it during the call.
    let c = unsafe { &mut *c };
    let types = &c.tables.types;
    let Kind::Map(entry) = types.get(ty as Ty).kind else { return -1i64 as u64 };
    unsafe { find(types, c.seeds, map as At, entry, key as At) }.map_or(-1i64 as u64, |i| i as u64)
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_at(c: *mut Context, map: u64, ty: u64, key: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let types = &c.tables.types;
            let (map, key, entry) = (map as At, key as At, entry_of(types, ty as Ty)?);
            match find(types, c.seeds, map, entry, key) {
                Some(i) => Ok(entries(map) as u64 + i as u64 * types.get(entry).size as u64),
                None => Err(missing_key(c, map, entry, key)),
            }
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_change(c: *mut Context, place: u64, ty: u64, key: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let types = &c.tables.types;
            let (place, entry) = (place as At, entry_of(types, ty as Ty)?);
            let Some(i) = find(types, c.seeds, pointer(place, 0), entry, key as At) else {
                return Err(missing_key(c, pointer(place, 0), entry, key as At));
            };
            // The copy has the same positions.
            let map = own(c, place, ty as Ty)?;
            Ok(entries(map) as u64 + i as u64 * types.get(entry).size as u64)
        })
    }
}

/// `m[k] = v`. The key and the value are taken, also when it fails.
///
/// # Safety
/// `place` leads to a map of this type, and the others to a key and a value.
#[inline]
pub unsafe fn set(c: &mut Context, place: At, ty: Ty, key_at: At, value_at: At) -> Result<(), Fault> {
    let types = &c.tables.types;
    let entry = entry_of(types, ty)?;
    let (key, value) = fields(types, entry);
    unsafe {
        let there = match own(c, place, ty) {
            Ok(map) => add(c, map, entry, key_at),
            Err(error) => Err(error),
        };
        match there {
            Ok((there, new)) => {
                let to = there.add(value.at as usize);
                if !new {
                    memory::release_value(&mut c.heap, types, value.ty, to);
                    memory::release_value(&mut c.heap, types, key.ty, key_at);
                }
                copy(value_at, to, types.get(value.ty).size as usize);
                Ok(())
            }
            Err(error) => {
                memory::release_value(&mut c.heap, types, key.ty, key_at);
                memory::release_value(&mut c.heap, types, value.ty, value_at);
                Err(error)
            }
        }
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_put(c: *mut Context, place: u64, ty: u64, key: u64, value: u64) -> u64 {
    unsafe { guard(c, |c| set(c, place as At, ty as Ty, key as At, value as At).map(|()| 0)) }
}

/// Whether the table and the entries say the same, for tests.
///
/// # Safety
/// It is a map with this type of entries.
pub unsafe fn sound(types: &Types, seeds: [u64; 2], map: At, entry: Ty) -> bool {
    unsafe {
        let (key, size) = (fields(types, entry).0, types.get(entry).size as usize);
        let table = pointer(map, TABLE);
        let words = if table.is_null() { 0 } else { 1usize << get(map, BITS) };
        let used = (0..words).filter(|i| table.cast::<u64>().add(*i).read() != 0).count();
        (table.is_null() && len(map) <= SMALL || used == len(map))
            && len(map) <= cap(map)
            && (0..len(map)).all(|i| find(types, seeds, map, entry, entries(map).add(i * size + key.at as usize)) == Some(i))
    }
}
