//! Things that stay open, such as a connection: a value of the program only refers to one, and the host keeps it.
//!
//! A kind can also be `data`, such as a sound: only the host can look into it, but it is a value like Bytes. Nothing keeps it open, and its
//! memory goes with the last copy.
//!
//! A new kind is one line in `KINDS`. Its type, its values, `close()`, `==`, how it is shown and what is refused are there with it, and
//! only its own builtins are left to write. docs/architecture.md says how.
use crate::{Error, Value};
use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct About {
    /// The name of its type
    pub name: &'static str,
    /// Before the dot in the names of its builtins
    pub word: &'static str,
    /// For people, in an editor
    pub about: &'static str,
    /// It is never open or closed: a `Value::Data`
    pub data: bool,
}

const fn stays(name: &'static str, word: &'static str, about: &'static str) -> About {
    About { name, word, about, data: false }
}

pub const KINDS: &[About] = &[
    stays("Tcp", "tcp", "A connection to another program, from `connect` or `l.accept()`."),
    stays("Listener", "listener", "Waits for connections from others, from `listen`."),
    stays("Udp", "udp", "Sends and receives packets, from `udp` or `listen_udp`."),
    stays("Window", "window", "A window with a canvas to draw on, and what its user does, from `window`."),
    stays("Image", "image", "A picture to draw into a window, from `image`."),
    stays("Playing", "playing", "A sound that was started, from `s.play(1.0)` or `s.play_loop(1.0)`."),
    About { name: "Sound", word: "sound", about: "A sound in memory, from `sound` or `tone`.", data: true },
];

/// The builtins that every kind has are called `open.close` and so on.
pub const SHARED: &str = "open";

/// One of `KINDS`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Kind(u8);

impl Kind {
    /// The kind whose type has this name.
    pub fn of(name: &str) -> Option<Kind> {
        KINDS.iter().position(|k| k.name == name).map(|i| Kind(i as u8))
    }
    pub fn name(self) -> &'static str {
        KINDS[self.0 as usize].name
    }
    pub fn word(self) -> &'static str {
        KINDS[self.0 as usize].word
    }
    pub fn is_data(self) -> bool {
        KINDS[self.0 as usize].data
    }
    /// What it is an error to use after `close()`.
    pub fn closed(self) -> Error {
        Error::new("R010", format!("this {} is closed", self.name()))
    }
}

/// Is `tcp` in `tcp.read` the word of a kind that stays open?
pub fn is_word(word: &str) -> bool {
    KINDS.iter().any(|k| k.word == word && !k.data)
}

/// What the host keeps for a value.
pub trait Thing: Any + Send + Sync {
    /// Called once, from any thread. Whoever waits for this thing in another one has to stop soon, with the error `Kind::closed`. The
    /// memory goes when the last of them is done.
    fn close(&self) {}
}

struct Entry {
    thing: Arc<dyn Any + Send + Sync>,
    close: fn(&(dyn Any + Send + Sync)),
}

impl Entry {
    fn close(&self) {
        (self.close)(&*self.thing)
    }
}

/// All that is open in one run. A host that has such things keeps one of these.
pub struct Table {
    max: usize,
    things: Mutex<HashMap<u64, Entry>>,
}

/// A number is never used again in this process, so a value from another run is a closed one.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// For a host that keeps some things in a way of its own
pub fn number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Table {
    pub fn new(max: usize) -> Table {
        Table { max, things: Mutex::default() }
    }

    fn things(&self) -> MutexGuard<'_, HashMap<u64, Entry>> {
        self.things.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps this and gives the value that refers to it. The name of the kind comes from the code of a host, so a wrong one panics.
    pub fn add<T: Thing>(&self, kind: &str, thing: T) -> Result<Value, Error> {
        let kind = Kind::of(kind).unwrap_or_else(|| panic!("{kind} is not in KINDS"));
        let entry = Entry {
            thing: Arc::new(thing),
            close: |thing| {
                if let Some(thing) = thing.downcast_ref::<T>() {
                    thing.close()
                }
            },
        };
        let mut things = self.things();
        if things.len() >= self.max {
            drop(things);
            entry.close();
            return Err(Error::new("R009", format!("more than {} things are open at once: close() ends one", self.max)));
        }
        let id = number();
        things.insert(id, entry);
        Ok(Value::Open(kind, id))
    }

    /// What a value refers to. None when it is no value of this kind of thing, which the checker does not let through.
    pub fn get<T: Thing>(&self, value: &Value) -> Option<Result<Arc<T>, Error>> {
        let Value::Open(kind, id) = value else { return None };
        let thing = match self.things().get(id) {
            Some(entry) => entry.thing.clone(),
            None => return Some(Err(kind.closed())),
        };
        thing.downcast().ok().map(Ok)
    }

    /// Closes it. One that is closed already stays as it is.
    pub fn close(&self, value: &Value) -> Option<()> {
        let Value::Open(_, id) = value else { return None };
        // Not in the same expression: closing may take a while, and others go on meanwhile.
        let entry = self.things().remove(id);
        if let Some(entry) = entry {
            entry.close();
        }
        Some(())
    }

    /// At the end of a run
    pub fn close_all(&self) {
        let all = std::mem::take(&mut *self.things());
        all.values().for_each(Entry::close);
    }

    /// How many are open, of all kinds
    pub fn len(&self) -> usize {
        self.things().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        self.close_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct Counts(Arc<AtomicUsize>);
    impl Thing for Counts {
        fn close(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    struct Other;
    impl Thing for Other {}

    #[test]
    fn a_copy_refers_to_the_same_thing() {
        let (table, closed) = (Table::new(3), Arc::new(AtomicUsize::new(0)));
        let count = || closed.load(Ordering::SeqCst);
        let a = table.add("Tcp", Counts(closed.clone())).unwrap();
        let b = table.add("Tcp", Counts(closed.clone())).unwrap();
        let copy = a.clone();
        assert!(copy == a && a != b && format!("{a:?}") == "<Tcp>");
        let kept = table.get::<Counts>(&a).unwrap().unwrap();
        table.close(&copy).unwrap();
        table.close(&a).unwrap();
        assert_eq!((count(), table.len()), (1, 1), "closed once");
        assert_eq!(table.get::<Counts>(&a).unwrap().err().unwrap().to_string(), "R010 this Tcp is closed");
        assert!(copy == a && a != b, "also when it is closed");
        drop(kept);
        assert!(table.get::<Other>(&b).is_none() && table.get::<Counts>(&Value::Int(2)).is_none() && table.close(&Value::Unit).is_none());
        // Another run does not know it.
        assert!(Table::new(3).get::<Counts>(&b).unwrap().is_err());
        drop(table);
        assert_eq!(count(), 2);
    }

    #[test]
    fn there_is_a_limit() {
        let (table, closed) = (Table::new(2), Arc::new(AtomicUsize::new(0)));
        let add = || table.add("Udp", Counts(closed.clone()));
        let first = add().unwrap();
        add().unwrap();
        assert_eq!(add().unwrap_err().to_string(), "R009 more than 2 things are open at once: close() ends one");
        assert_eq!(closed.load(Ordering::SeqCst), 1, "the one too many is closed");
        table.close(&first).unwrap();
        add().unwrap();
        table.close_all();
        assert!(table.is_empty() && closed.load(Ordering::SeqCst) == 4);
        assert!(add().is_ok());
    }

    #[test]
    fn kinds_are_types_and_have_their_own_words() {
        for (i, kind) in KINDS.iter().enumerate() {
            let of = Kind::of(kind.name).unwrap();
            assert_eq!((of.name(), of.word()), (kind.name, kind.word));
            assert_eq!(crate::types::parse(kind.name), crate::Type::Open(of));
            assert!(crate::types::record(kind.name).is_none() && kind.word != SHARED);
            assert_eq!((of.is_data(), is_word(kind.word)), (kind.name == "Sound", kind.name != "Sound"));
            assert!(KINDS[..i].iter().all(|k| k.name != kind.name && k.word != kind.word));
        }
        assert_eq!(Kind::of("tcp"), None);
    }
}
