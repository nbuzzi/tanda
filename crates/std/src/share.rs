//! What is there many times in data is made once: short texts, and the names of fields with their hash.
use crate::scan::simply;
use std::hash::BuildHasher;
use std::sync::Arc;
use tanda_core::value::{Key, Map};
use tanda_core::Value;

/// Texts longer than this are not looked for.
const SHORT: usize = 32;

/// Room for `most` things that were made, and less for short data: a program may read thousands of small texts, and each one would pay
/// for all of it. Always a power of two when `most` is one.
fn room(most: usize, data: usize) -> usize {
    (data / 32).next_power_of_two().clamp(8, most)
}

/// No texts are kept of data with fewer bytes: looking for them would take longer than making them.
pub const LITTLE: usize = 1024;

#[inline]
fn slot(text: &str, slots: usize) -> usize {
    let bytes = text.as_bytes();
    let mut hash = bytes.len() as u64;
    let mut mix = |word: u64| hash = (hash.rotate_left(23) ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    // The last part is read together with bytes before it that were read already, which takes less than reading it alone.
    match (bytes.last_chunk::<8>(), bytes.first_chunk::<4>(), bytes.last_chunk::<4>()) {
        (Some(last), ..) => {
            bytes.as_chunks::<8>().0.iter().for_each(|word| mix(u64::from_le_bytes(*word)));
            mix(u64::from_le_bytes(*last));
        }
        (None, Some(first), Some(last)) => mix(u64::from(u32::from_le_bytes(*first)) << 32 | u64::from(u32::from_le_bytes(*last))),
        _ => mix(bytes.iter().fold(0, |word, b| word << 8 | u64::from(*b))),
    }
    (hash >> 40) as usize % slots
}

/// Texts that were made before, for a column or a field. It stops looking when most of them are new.
pub struct Pool {
    slots: Vec<Option<Arc<str>>>,
    size: usize,
    asked: usize,
    found: usize,
}

impl Pool {
    /// Keeps at most this many texts out of data with this many bytes.
    pub fn new(most: usize, data: usize) -> Pool {
        Pool { slots: vec![], size: if simply() || data < LITTLE { 0 } else { room(most, data) }, asked: 0, found: 0 }
    }

    #[inline]
    pub fn text(&mut self, text: &str) -> Arc<str> {
        if self.size == 0 || text.len() > SHORT {
            return Arc::from(text);
        }
        self.look(text)
    }

    fn look(&mut self, text: &str) -> Arc<str> {
        // After as many as it holds, one in four has to be there already.
        self.asked += 1;
        if self.asked == self.size * 2 {
            if self.found * 4 < self.asked {
                (self.slots, self.size) = (vec![], 0);
                return Arc::from(text);
            }
            (self.asked, self.found) = (0, 0);
        }
        if self.slots.is_empty() {
            self.slots.resize(self.size, None);
        }
        let place = &mut self.slots[slot(text, self.size)];
        match place {
            Some(kept) if **kept == *text => {
                self.found += 1;
                kept.clone()
            }
            _ => place.insert(Arc::from(text)).clone(),
        }
    }
}

/// A name with its hash, for maps that are made by the same `Names`
#[derive(Clone)]
pub struct Name {
    pub text: Arc<str>,
    hash: u64,
}

/// The names of fields that were read. All maps made here hash in the same way, so each name is hashed once.
pub struct Names {
    kept: Vec<Option<Name>>,
    size: usize,
    /// Every map gets a copy of its hasher.
    empty: Map,
}

/// How many names are kept, and one more than the largest number of one
pub const SLOTS: usize = 256;

impl Names {
    /// For data with this many bytes
    pub fn new(data: usize) -> Names {
        Names { kept: vec![], size: room(SLOTS, data), empty: Map::default() }
    }

    pub fn name(&self, text: Arc<str>) -> Name {
        let key = Key(Value::Str(text.clone()));
        Name { text, hash: self.empty.hasher().hash_one(&key) }
    }

    /// The same name for the same text, while it is short, and its number: names that are different can have the same one.
    pub fn find(&mut self, text: &str) -> (Name, usize) {
        let i = slot(&text[..text.floor_char_boundary(SHORT)], self.size);
        if text.len() > SHORT || simply() {
            return (self.name(Arc::from(text)), i);
        }
        if self.kept.is_empty() {
            self.kept.resize(self.size, None);
        }
        if let Some(kept) = self.kept[i].as_ref().filter(|kept| *kept.text == *text) {
            return (kept.clone(), i);
        }
        let name = self.name(Arc::from(text));
        self.kept[i] = Some(name.clone());
        (name, i)
    }

    /// A map with room for this many fields, and not less than a map takes that grows to this size.
    pub fn map(&self, fields: usize) -> Map {
        let room = [0, 3, 7, 14, 28, 56].into_iter().find(|room| *room >= fields).unwrap_or(fields);
        Map::with_capacity_and_hasher(room, self.empty.hasher().clone())
    }

    /// Puts a field in a map that was made here. False when it has the name already, and then nothing changes.
    pub fn put(map: &mut Map, name: Name, value: Value) -> bool {
        use indexmap::map::raw_entry_v1::{RawEntryApiV1, RawEntryMut};
        let same = |key: &Key| matches!(&key.0, Value::Str(text) if Arc::ptr_eq(text, &name.text) || **text == *name.text);
        match map.raw_entry_mut_v1().from_hash(name.hash, same) {
            RawEntryMut::Occupied(_) => false,
            RawEntryMut::Vacant(place) => {
                place.insert_hashed_nocheck(name.hash, Key(Value::Str(name.text)), value);
                true
            }
        }
    }
}
