//! Maps, whose keys and values have the form of compiled code: nothing is converted to look for a key or to change a value.
//!
//! | At | |
//! |---|---|
//! | 0 | the head of every block |
//! | 16 | how many entries there are |
//! | 24 | how many there is room for |
//! | 32 | the entries, one after another in the order in which their keys came: the key, then the value (`tanda_ir::map_entry`) |
//! | 40, 48 | the table, and how many places it has: a power of 2, or 0 as long as there are few entries |
//! | 56, 60 | where the value begins in an entry, and the size of an entry |
//!
//! The order is the one of the interpreter: a key that is there already keeps its place when its value changes, one that was removed and
//! comes again is the last one, and removing moves those behind it. Keys are Bool, Int, Str and tuples of these, so two are equal when their
//! numbers are and their texts have the same bytes. Two maps are equal when they have the same keys with equal values, in any order.
//!
//! A place of the table is 0, or has 32 bits of the hash above and the position of the entry plus 1 below. Whoever looks for a key begins
//! where its hash says and goes on until a place is 0.
//!
//! Unsafe for the same reason as `heap.rs`: a map is a block with such a form, and the words of a key are those of its type.
use crate::call::Ready;
use crate::convert::{retain_words, store_at, words_at};
use crate::heap::{bytes, count, fetch, len, load, no_memory, read, retain, store, write, Heap, Shape, AHEAD};
use crate::run::{Rt, Runtime};
use crate::value::{self, error, fault, too_large, Fault};
use std::hash::{BuildHasher, Hasher};
use std::ptr::{copy, copy_nonoverlapping, null_mut, write_bytes};
use tanda_core::value::{Key, Map};
use tanda_core::{Type, Value};
use tanda_ir::{BlockKind, Mem, PartAt, ENTRIES, HEAD, ITEMS, LEN, ROOM};
use tanda_layout::Call;

/// The size of the block, without its entries and its table
pub const MAP: usize = 64;
const TABLE: u32 = 40;
const PLACES: u32 = 48;
const VALUE_AT: u32 = 56;
const SIZE: u32 = 60;

/// With so many entries or fewer, comparing with each of them is faster than a table.
const FEW: usize = 8;

/// A key that somebody looks for
pub trait Look {
    fn feed(&self, heap: &Heap, to: &mut impl Hasher);
    /// Whether it is the one in this place
    ///
    /// # Safety
    /// There is a key of the same type.
    unsafe fn is(&self, heap: &Heap, at: *const u8) -> bool;
    /// Puts it there, with a reference of its own.
    ///
    /// # Safety
    /// There is room for it.
    unsafe fn keep(&self, at: *mut u8);
}

pub struct Whole(pub u64);
/// The block of a Str
pub struct Text(pub *mut u8);
/// The components of any key, with their places
pub struct Words<'a>(pub &'a [u64], pub &'a [PartAt]);

impl Look for Whole {
    fn feed(&self, _: &Heap, to: &mut impl Hasher) {
        to.write_u64(self.0);
    }
    unsafe fn is(&self, _: &Heap, at: *const u8) -> bool {
        read::<u64>(at, 0) == self.0
    }
    unsafe fn keep(&self, at: *mut u8) {
        write(at, 0, self.0);
    }
}

impl Look for Text {
    fn feed(&self, _: &Heap, to: &mut impl Hasher) {
        // SAFETY: it is a text.
        to.write(unsafe { bytes(self.0) });
    }
    unsafe fn is(&self, _: &Heap, at: *const u8) -> bool {
        let other = read::<*mut u8>(at, 0);
        other == self.0 || same_bytes(bytes(other), bytes(self.0))
    }
    unsafe fn keep(&self, at: *mut u8) {
        retain(self.0);
        write(at, 0, self.0);
    }
}

impl Look for Words<'_> {
    fn feed(&self, heap: &Heap, to: &mut impl Hasher) {
        for (part, word) in self.1.iter().zip(self.0) {
            // SAFETY: the words are those of a key.
            unsafe { heap.feed(part.mem, *word, to) };
        }
    }
    unsafe fn is(&self, heap: &Heap, at: *const u8) -> bool {
        self.1.iter().zip(self.0).all(|(part, word)| heap.same(part.mem, *word, load(at.add(part.at as usize), part.mem)))
    }
    unsafe fn keep(&self, at: *mut u8) {
        for (part, word) in self.1.iter().zip(self.0) {
            if part.mem == Mem::Ptr {
                retain(*word as *mut u8);
            }
            store(at.add(part.at as usize), part.mem, *word);
        }
    }
}

/// `a == b`, without a call for the short ones that most keys are
#[inline]
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    let n = a.len();
    if n != b.len() {
        return false;
    }
    macro_rules! ends {
        ($word:ty, $size:literal) => {{
            let of = |s: &[u8]| {
                (<$word>::from_ne_bytes(*s.first_chunk::<$size>().unwrap()), <$word>::from_ne_bytes(*s.last_chunk::<$size>().unwrap()))
            };
            of(a) == of(b)
        }};
    }
    match n {
        4..=7 => ends!(u32, 4),
        8..=16 => ends!(u64, 8),
        _ => a == b,
    }
}

/// Where a key is
enum Found {
    /// The position of its entry, and its place in the table if there is one
    At(usize, usize),
    /// Nowhere. Its hash and the place in the table where it would come, if there is one
    No(u32, usize),
}

fn table_slot(hash: u32, i: usize) -> u64 {
    u64::from(hash) << 32 | (i as u64 + 1)
}

impl Heap {
    // One component of a key

    unsafe fn feed(&self, mem: Mem, word: u64, to: &mut impl Hasher) {
        if mem != Mem::Ptr {
            return to.write_u64(word);
        }
        let p = word as *const u8;
        match self.kind(p) {
            // A tuple with many components is a box.
            BlockKind::Box(l) => {
                for part in &self.shapes[l as usize].parts {
                    self.feed(part.mem, load(p.add((HEAD + part.at) as usize), part.mem), to);
                }
            }
            _ => to.write(bytes(p)),
        }
    }

    unsafe fn same(&self, mem: Mem, a: u64, b: u64) -> bool {
        if mem != Mem::Ptr || a == b {
            return a == b;
        }
        let (a, b) = (a as *const u8, b as *const u8);
        match self.kind(a) {
            BlockKind::Box(l) => self.shapes[l as usize].parts.iter().all(|part| {
                let of = |p: *const u8| load(p.add((HEAD + part.at) as usize), part.mem);
                self.same(part.mem, of(a), of(b))
            }),
            _ => bytes(a) == bytes(b),
        }
    }

    fn hash(&self, key: &impl Look) -> u32 {
        let mut to = self.seed.hasher().build_hasher();
        key.feed(self, &mut to);
        to.finish() as u32
    }

    // The parts of a map

    /// The layouts of its keys and of its values
    ///
    /// # Safety
    /// It is a map.
    pub unsafe fn sides(&self, p: *const u8) -> (&Shape, &Shape) {
        let BlockKind::Map(k, v) = self.kind(p) else { panic!("a block that is no map") };
        (&self.shapes[k as usize], &self.shapes[v as usize])
    }

    /// Where the key and the value of an entry are
    ///
    /// # Safety
    /// It is a map with this entry, or with room for it.
    pub unsafe fn entry(&self, p: *const u8, i: usize) -> (*mut u8, *mut u8) {
        let key = read::<*mut u8>(p, ENTRIES).add(i * read::<u32>(p, SIZE) as usize);
        (key, key.add(read::<u32>(p, VALUE_AT) as usize))
    }

    /// Without entries. There will be room for so many.
    pub fn new_map(&self, kind: u32, entries: usize) -> Result<*mut u8, Fault> {
        let BlockKind::Map(k, v) = self.blocks[kind as usize] else { panic!("a block that is no map") };
        let (k, v) = (self.shapes[k as usize].size.next_multiple_of(8), self.shapes[v as usize].size.next_multiple_of(8));
        let p = self.block(kind, MAP)?;
        // SAFETY: a map has these.
        unsafe {
            write_bytes(p.add(HEAD as usize), 0, MAP - HEAD as usize);
            write(p, VALUE_AT, k as u32);
            write(p, SIZE, (k + v) as u32);
            if entries > 0 {
                self.more_room(p, entries).inspect_err(|_| self.release(p))?;
            }
        }
        Ok(p)
    }

    /// Room for so many entries, which are more than now. The map stays as it was when there is no memory.
    unsafe fn more_room(&self, p: *mut u8, entries: usize) -> Result<(), Fault> {
        let size = read::<u32>(p, SIZE) as usize;
        let (old, room) = (read::<*mut u8>(p, ENTRIES), read::<u64>(p, ROOM) as usize);
        let bytes = entries.checked_mul(size).filter(|n| *n <= isize::MAX as usize).ok_or_else(no_memory)?;
        let new = if old.is_null() { self.memory.alloc(bytes) } else { self.memory.resize(old, room * size, bytes) };
        if new.is_null() {
            return Err(no_memory());
        }
        write(p, ENTRIES, new);
        write(p, ROOM, entries as u64);
        Ok(())
    }

    /// A new table of this many places for all entries. The hashes are in the old one, if there is one.
    unsafe fn new_table(&self, p: *mut u8, places: usize) -> Result<(), Fault> {
        let new = self.memory.alloc(places * 8).cast::<u64>();
        if new.is_null() {
            return Err(no_memory());
        }
        write_bytes(new, 0, places);
        let (old, before) = (read::<*mut u64>(p, TABLE), read::<u64>(p, PLACES) as usize);
        let put = |slot: u64| {
            let mut at = (slot >> 32) as usize & (places - 1);
            while new.add(at).read() != 0 {
                at = (at + 1) & (places - 1);
            }
            new.add(at).write(slot);
        };
        if before == 0 {
            let parts = &self.sides(p).0.parts;
            (0..len(p)).for_each(|i| put(table_slot(self.hash(&Words(&words_at(self.entry(p, i).0, parts), parts)), i)));
        } else {
            (0..before).map(|at| old.add(at).read()).filter(|slot| *slot != 0).for_each(put);
            self.memory.free(old.cast(), before * 8);
        }
        write(p, TABLE, new);
        write(p, PLACES, places as u64);
        Ok(())
    }

    unsafe fn look(&self, p: *const u8, key: &impl Look) -> Found {
        let (first, size) = (read::<*const u8>(p, ENTRIES), read::<u32>(p, SIZE) as usize);
        let places = read::<u64>(p, PLACES) as usize;
        if places == 0 {
            return match (0..len(p)).find(|i| key.is(self, first.add(i * size))) {
                Some(i) => Found::At(i, 0),
                None => Found::No(0, 0),
            };
        }
        let table = read::<*const u64>(p, TABLE);
        let hash = self.hash(key);
        let mut at = hash as usize & (places - 1);
        loop {
            let slot = table.add(at).read();
            if slot == 0 {
                return Found::No(hash, at);
            }
            if (slot >> 32) as u32 == hash {
                let i = slot as u32 as usize - 1;
                if key.is(self, first.add(i * size)) {
                    self.last.set(i);
                    return Found::At(i, at);
                }
            }
            at = (at + 1) & (places - 1);
        }
    }

    /// The place of the value for this key
    ///
    /// # Safety
    /// A map, and a key of its type
    pub unsafe fn map_get(&self, p: *const u8, key: &impl Look) -> Option<*mut u8> {
        match self.look(p, key) {
            Found::At(i, _) => Some(self.entry(p, i).1),
            Found::No(..) => None,
        }
    }

    /// The same, for a key that is there after this. When it is new its value is all 0, and who calls puts the right one there. Refuses a
    /// map that has more than `most` entries then.
    ///
    /// # Safety
    /// A map that nobody else has, and a key of its type, which is borrowed
    pub unsafe fn map_put(&self, p: *mut u8, key: &impl Look, most: usize) -> Result<*mut u8, Fault> {
        let n = len(p);
        // `m[k] = m.get(k)...` looks for the same key twice. A key is in one place only, so where it is there, it is found.
        let last = self.last.get();
        if last < n && n <= most && key.is(self, self.entry(p, last).0) {
            return Ok(self.entry(p, last).1);
        }
        let (mut hash, mut at) = match self.look(p, key) {
            Found::At(..) if n > most => return Err(too_large(most)),
            Found::At(i, _) => return Ok(self.entry(p, i).1),
            Found::No(hash, at) => (hash, at),
        };
        if n >= most {
            return Err(too_large(most));
        }
        // A position plus 1 has 32 bits in the table.
        if n >= u32::MAX as usize - 1 {
            return Err(no_memory());
        }
        let room = read::<u64>(p, ROOM) as usize;
        if n == room {
            self.more_room(p, (room * 2).max(4))?;
        }
        let places = read::<u64>(p, PLACES) as usize;
        if n >= FEW && (n + 1) * 8 > places * 5 {
            self.new_table(p, (places * 2).max(4 * FEW))?;
            let Found::No(new, place) = self.look(p, key) else { return Err(fault("a key that is new")) };
            (hash, at) = (new, place);
        }
        let (to, value) = self.entry(p, n);
        key.keep(to);
        write_bytes(value, 0, (read::<u32>(p, SIZE) - read::<u32>(p, VALUE_AT)) as usize);
        if read::<u64>(p, PLACES) != 0 {
            read::<*mut u64>(p, TABLE).add(at).write(table_slot(hash, n));
        }
        write(p, LEN, n as u64 + 1);
        Ok(value)
    }

    /// Takes the entry of this key out, and gives the components of its value with their references.
    ///
    /// # Safety
    /// A map that nobody else has, and a key of its type, which is borrowed
    pub unsafe fn map_remove(&self, p: *mut u8, key: &impl Look) -> Option<Vec<u64>> {
        let Found::At(i, at) = self.look(p, key) else { return None };
        let (n, keys) = (len(p), &self.sides(p).0.parts);
        let places = read::<u64>(p, PLACES) as usize;
        if places != 0 {
            self.close_gap(read(p, TABLE), places, at);
            self.move_up(p, i);
        }
        let (gone, value) = self.entry(p, i);
        let value = words_at(value, &self.sides(p).1.parts);
        let key = words_at(gone, keys);
        copy(self.entry(p, i + 1).0, gone, (n - i - 1) * read::<u32>(p, SIZE) as usize);
        write(p, LEN, n as u64 - 1);
        keys.iter().zip(key).filter(|(part, _)| part.mem == Mem::Ptr).for_each(|(_, word)| self.release(word as *mut u8));
        Some(value)
    }

    /// Empties a place of the table. Those behind it that would not be found any more move back.
    unsafe fn close_gap(&self, table: *mut u64, places: usize, mut gap: usize) {
        let far = |from: usize, to: usize| to.wrapping_sub(from) & (places - 1);
        let mut at = gap;
        loop {
            at = (at + 1) & (places - 1);
            let slot = table.add(at).read();
            if slot == 0 {
                break;
            }
            if far((slot >> 32) as usize & (places - 1), at) >= far(gap, at) {
                table.add(gap).write(slot);
                gap = at;
            }
        }
        table.add(gap).write(0);
    }

    /// The entries behind `i` get a position less in the table. Their keys are still where they were.
    unsafe fn move_up(&self, p: *mut u8, i: usize) {
        let (table, places) = (read::<*mut u64>(p, TABLE), read::<u64>(p, PLACES) as usize);
        let behind = i + 1..len(p);
        if behind.len() * 8 > places {
            for at in (0..places).map(|at| table.add(at)) {
                if at.read() as u32 as usize > i + 1 {
                    at.write(at.read() - 1);
                }
            }
            return;
        }
        let parts = &self.sides(p).0.parts;
        for i in behind {
            let slot = table_slot(self.hash(&Words(&words_at(self.entry(p, i).0, parts), parts)), i);
            let mut at = (slot >> 32) as usize & (places - 1);
            while table.add(at).read() != slot {
                at = (at + 1) & (places - 1);
            }
            table.add(at).write(slot - 1);
        }
    }

    /// Another map with the same entries, which have references of their own
    ///
    /// # Safety
    /// It is a map.
    pub unsafe fn copy_map(&self, p: *const u8) -> Result<*mut u8, Fault> {
        let (n, size, places) = (len(p), read::<u32>(p, SIZE) as usize, read::<u64>(p, PLACES) as usize);
        let new = self.new_map(read(p, 8), n)?;
        if places != 0 {
            let table = self.memory.alloc(places * 8);
            if table.is_null() {
                self.release(new);
                return Err(no_memory());
            }
            copy_nonoverlapping(read::<*const u8>(p, TABLE), table, places * 8);
            write(new, TABLE, table);
            write(new, PLACES, places as u64);
        }
        if n > 0 {
            copy_nonoverlapping(read::<*const u8>(p, ENTRIES), read::<*mut u8>(new, ENTRIES), n * size);
        }
        write(new, LEN, n as u64);
        self.pointers(new, |p| retain(p));
        Ok(new)
    }

    /// Calls `f` with each reference that a map has.
    unsafe fn pointers(&self, p: *const u8, f: impl Fn(*mut u8)) {
        let (k, v) = self.sides(p);
        if k.ptrs.is_empty() && v.ptrs.is_empty() {
            return;
        }
        for i in 0..len(p) {
            let (key, value) = self.entry(p, i);
            k.ptrs.iter().for_each(|at| f(key.add(*at).cast::<*mut u8>().read()));
            v.ptrs.iter().for_each(|at| f(value.add(*at).cast::<*mut u8>().read()));
        }
    }

    /// Releases what is in a map, and frees all but its block.
    ///
    /// # Safety
    /// It is a map that is freed right after.
    pub unsafe fn empty_map(&self, p: *mut u8) {
        self.pointers(p, |p| self.release(p));
        let (entries, table) = (read::<*mut u8>(p, ENTRIES), read::<*mut u8>(p, TABLE));
        if !entries.is_null() {
            self.memory.free(entries, read::<u64>(p, ROOM) as usize * read::<u32>(p, SIZE) as usize);
        }
        if !table.is_null() {
            self.memory.free(table, read::<u64>(p, PLACES) as usize * 8);
        }
    }
}

/// Copies one component after the other, which may lie in another way there. The new ones have references of their own.
unsafe fn copy_parts<'p>(from: *const u8, parts: &[PartAt], to: *mut u8, places: impl Iterator<Item = &'p PartAt>) {
    for (part, place) in parts.iter().zip(places) {
        let word = load(from.add(part.at as usize), part.mem);
        if part.mem == Mem::Ptr {
            retain(word as *mut u8);
        }
        store(to.add(place.at as usize), part.mem, word);
    }
}

impl Runtime<'_> {
    /// The types of the keys and of the values of a map
    pub fn pair(&self, map: u32) -> (u32, u32) {
        let Type::Map(k, v) = &self.entry(map).ty else { panic!("a type that is no map") };
        let find = |ty| self.tables.types.find(ty).expect("the type of a key or a value");
        (find(k), find(v))
    }

    /// # Safety
    /// A map of this type
    pub unsafe fn map_to_value(&self, ty: u32, p: *mut u8) -> Value {
        let ((kt, vt), (k, v)) = (self.pair(ty), self.heap.sides(p));
        let n = len(p);
        self.worked(n / 16);
        let mut map = Map::with_capacity_and_hasher(n, Default::default());
        for i in 0..n {
            let (key, value) = self.heap.entry(p, i);
            map.insert(Key(self.to_value(kt, &words_at(key, &k.parts))), self.to_value(vt, &words_at(value, &v.parts)));
        }
        Value::Map(map.into())
    }

    /// A new map of this type. Nothing is left behind after an error.
    pub fn map_of_value(&self, ty: u32, map: &Map) -> Result<*mut u8, Fault> {
        let (kt, vt) = self.pair(ty);
        self.worked(map.len() / 16);
        let p = self.heap.new_map(self.entry(ty).block.expect("a map has a block"), map.len())?;
        // SAFETY: everything that is released or put together here was made here, with these types.
        unsafe {
            let (k, v) = self.heap.sides(p);
            for (key, value) in map {
                let put = self.words_of(kt, &key.0).and_then(|key| {
                    let value = self.words_of(vt, value).and_then(|value| {
                        let place = self.heap.map_put(p, &Words(&key, &k.parts), usize::MAX);
                        place.inspect_err(|_| self.release_words(self.parts(vt), &value)).map(|place| store_at(place, &v.parts, &value))
                    });
                    self.release_words(self.parts(kt), &key);
                    value
                });
                put.inspect_err(|_| self.heap.release(p))?;
            }
        }
        Ok(p)
    }

    /// # Safety
    /// Two maps of this type
    pub unsafe fn maps_equal(&self, ty: u32, a: *mut u8, b: *mut u8) -> bool {
        let ((_, vt), (k, v)) = (self.pair(ty), self.heap.sides(a));
        len(a) == len(b)
            && (0..len(a)).all(|i| {
                let (key, value) = self.heap.entry(a, i);
                let other = self.heap.map_get(b, &Words(&words_at(key, &k.parts), &k.parts));
                other.is_some_and(|other| self.equal(vt, &words_at(value, &v.parts), &words_at(other, &v.parts)))
            })
    }
}

// SAFETY of all blocks from here on: the words are what the tables of the program say, which is what who calls the table promises.

impl Rt<'_> {
    /// The time that a long key takes counts for the clock, as in the interpreter.
    pub fn long_key(&self, p: *mut u8) {
        // SAFETY: it is a text.
        let n = unsafe { len(p) };
        if n >= 1024 {
            self.hurry(n / 1024);
        }
    }

    /// A map that is shared is copied before it changes. That costs no steps.
    pub fn copies_map(&self, p: *mut u8) {
        // SAFETY: it is a block.
        unsafe {
            if !p.is_null() && matches!(self.run.heap.kind(p), BlockKind::Map(..)) && count(p) != 1 {
                self.hurry(len(p) / 16);
            }
        }
    }

    /// The key that stands in the area, for this map
    pub unsafe fn key_in_area(&self, map: *mut u8) -> Words<'_> {
        let parts = &self.run.heap.sides(map).0.parts;
        Words(self.area(parts.len()), parts)
    }

    pub fn entries_at_most(&self, most: u64) -> usize {
        self.run.limits.items.min(usize::try_from(most).unwrap_or(usize::MAX))
    }

    /// The error for a key that is not there. It stands in the area.
    pub fn no_key(&self, ty: u32, map: *mut u8) -> Fault {
        let run = self.run;
        let kt = run.pair(ty).0;
        // SAFETY: see above.
        unsafe {
            let key = run.to_value(kt, self.area(run.width(kt)));
            let parts = &run.heap.sides(map).0.parts;
            let first: Vec<Value> =
                (0..len(map).min(value::NAMES)).map(|i| run.to_value(kt, &words_at(run.heap.entry(map, i).0, parts))).collect();
            error("R002", format!("no key {} in {}", value::show(&key), value::listed(first.iter(), len(map))))
        }
    }

    /// Builtins that go through a whole map, or make one. None when it is none of them.
    pub unsafe fn whole_map(&self, ready: &Ready, call: &Call, words: &[u64]) -> Option<Result<Vec<u64>, Fault>> {
        let (run, heap) = (self.run, &self.run.heap);
        let given = words.first().map_or(null_mut(), |w| *w as *mut u8);
        let result = match ready.name {
            "map.keys" | "map.values" | "map.pairs" => self.list_of(ready.name, call.result, given),
            "list.to_map" => {
                let shape = heap.shape(given);
                let (k, v) = run.pair(call.result);
                let (keys, values) = (run.width(k), run.width(v));
                if shape.parts.len() != keys + values {
                    // A pair with many components is a box.
                    return None;
                }
                let made = heap.new_map(run.entry(call.result).block?, 0);
                made.and_then(|map| {
                    let (k, v) = heap.sides(map);
                    let value = shape_parts(&v.parts);
                    for i in 0..len(given) {
                        let pair = words_at(heap.item(given, i), &shape.parts);
                        let place = heap.map_put(map, &Words(&pair[..keys], &k.parts), usize::MAX).inspect_err(|_| heap.release(map))?;
                        let old = words_at(place, &v.parts);
                        retain_words(&value, &pair[keys..]);
                        store_at(place, &v.parts, &pair[keys..]);
                        run.release_words(&value, &old);
                    }
                    Ok(map)
                })
            }
            _ => return None,
        };
        let paid = result.and_then(|p| {
            let (items, entries) = if ready.name == "list.to_map" { (len(given), len(p)) } else { (len(p), len(given)) };
            self.hurry(items / 32 + entries / 16);
            let fits = self.few_enough(len(p)).and_then(|()| self.pay(items / 32 + entries / 16));
            fits.inspect_err(|_| heap.release(p)).map(|()| vec![p as u64])
        });
        Some(paid)
    }

    unsafe fn list_of(&self, name: &str, ty: u32, map: *mut u8) -> Result<*mut u8, Fault> {
        let (run, heap) = (self.run, &self.run.heap);
        let (n, (k, v)) = (len(map), heap.sides(map));
        let list = heap.new_list(run.entry(ty).block.expect("a list has a block"), n)?;
        let (item, parts) = (run.item(ty), &heap.shape(list).parts);
        let boxed = name == "map.pairs" && run.entry(item).boxed.is_some();
        for i in 0..n {
            let ((key, value), to) = (heap.entry(map, i), list.add(ITEMS as usize + i * heap.shape(list).size));
            if boxed {
                let pair = [words_at(key, &k.parts), words_at(value, &v.parts)].concat();
                retain_words(&shape_parts(&k.parts), &pair);
                retain_words(&shape_parts(&v.parts), &pair[k.parts.len()..]);
                let pair = run.boxed(item, pair).inspect_err(|_| heap.release(list))?;
                store_at(to, parts, &pair);
            } else {
                let keys = if name == "map.values" { &[][..] } else { &k.parts[..] };
                copy_parts(key, keys, to, parts.iter());
                if name != "map.keys" {
                    copy_parts(value, &v.parts, to, parts[keys.len()..].iter());
                }
            }
            write(list, LEN, i as u64 + 1);
        }
        Ok(list)
    }

    /// `group_by`, when the key of every item is known. The items stay in the form of compiled code.
    pub unsafe fn group(&self, call: &Call, list: *mut u8, keys: *mut u8) -> Result<Vec<u64>, Fault> {
        let (run, heap) = (self.run, &self.run.heap);
        let block = |ty: u32| run.entry(ty).block.expect("a map and a list have a block");
        let items = block(run.pair(call.result).1);
        let map = heap.new_map(block(call.result), 0)?;
        let (from, size) = (heap.shape(list), heap.shape(list).size);
        for i in 0..len(list) {
            // The group takes a reference of everything that the item refers to, so the heads of these blocks are written.
            if i + AHEAD < len(list) {
                from.ptrs.iter().for_each(|at| fetch(heap.item(list, i + AHEAD).add(*at).cast::<*const u8>().read()));
            }
            let parts = &heap.shape(keys).parts;
            let key = words_at(heap.item(keys, i), parts);
            let added = heap.map_put(map, &Words(&key, &heap.sides(map).0.parts), usize::MAX).and_then(|place| {
                let mut group = read::<*mut u8>(place, 0);
                if group.is_null() {
                    group = heap.new_list(items, 0)?;
                }
                // Nothing is left there meanwhile, so that whoever fails leaves a map that can be freed.
                write(place, 0, null_mut::<u8>());
                let (group, _) = heap.own_list(group, 1)?;
                let n = len(group);
                copy_parts(heap.item(list, i), &from.parts, group.add(ITEMS as usize + n * size), from.parts.iter());
                write(group, LEN, n as u64 + 1);
                write(place, 0, group);
                Ok(())
            });
            added.inspect_err(|_| heap.release(map))?;
        }
        Ok(vec![map as u64])
    }

    /// `map.remove`, whose key is the last argument. The map belongs to nobody else.
    pub unsafe fn change_map(&self, ready: &Ready, call: &Call, map: *mut u8, words: &[u64]) -> Result<Vec<u64>, Fault> {
        let (run, heap) = (self.run, &self.run.heap);
        if ready.name != "map.remove" {
            return Err(fault("a builtin that changes a map"));
        }
        let (keys, values) = heap.sides(map);
        let price = len(map) / 16 + run.weight(call.args[call.args.len() - 1], words);
        let gone = heap.map_remove(map, &Words(&words[..keys.parts.len()], &keys.parts));
        let value = shape_parts(&values.parts);
        if let Err(error) = self.few_enough(len(map)) {
            run.release_words(&value, gone.as_deref().unwrap_or(&[]));
            return Err(error);
        }
        // The price of an Option is 0, whatever is in it.
        let result = match gone {
            Some(words) => run.close(call.result, 1, words)?,
            None => run.close(call.result, 0, vec![])?,
        };
        self.pay(price).inspect_err(|_| run.release_words(run.parts(call.result), &result))?;
        Ok(result)
    }
}

/// The same components without their places
fn shape_parts(parts: &[PartAt]) -> Vec<tanda_layout::Part> {
    parts.iter().map(|p| tanda_layout::Part { mem: p.mem, nullable: p.nullable }).collect()
}
