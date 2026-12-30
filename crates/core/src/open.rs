//! Things that stay open, such as a connection: a value of the program only refers to one, and the host keeps it.
//!
//! A kind can also be `data`, such as a sound: only the host can look into it, but it is a value like Bytes. Nothing keeps it open, and its
//! memory goes with the last copy.
//!
//! A new kind is one line in `KINDS`. Its type, its values, `close()`, `==`, how it is shown and what is refused are there with it, and
//! only its own builtins are left to write. docs/architecture.md says how.
use crate::{Error, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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
    stays("GlWindow", "gl", "A 3D OpenGL window, from `gl_open`."),
    stays("Mesh", "mesh", "Triangles to draw into a 3D window, from `gl_mesh` or `gl_textured_mesh`."),
    stays("Image", "image", "A picture to draw into a window, from `picture` or `image`."),
    stays("Playing", "playing", "A sound that was started, from `s.play(1.0)` or `s.play_loop(1.0)`."),
    About { name: "Sound", word: "sound", about: "A sound in memory, from `sound` or `tone`.", data: true },
    stays("Db", "db", "A database, from `sqlite`, or the transaction that `db.transaction` gives."),
    stays("Cursor", "cursor", "Rows that come one by one, from `db.cursor`."),
    stays("WebSocket", "ws", "A WebSocket connection, passed to `@ws` handlers."),
    // Its type is `Type::Shared`, because it says what is inside.
    About {
        name: "Shared",
        word: "shared",
        about: "One value that all who have it read and change together, from `shared(value)`.",
        data: true,
    },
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

/// `close` waits this long at most for the threads that still use what it closes.
const LAST: Duration = Duration::from_secs(1);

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
    /// The name of the kind comes from the code of a host, so a wrong one panics.
    fn new<T: Thing>(kind: &str, thing: T) -> (Kind, Entry) {
        let kind = Kind::of(kind).unwrap_or_else(|| panic!("{kind} is not in KINDS"));
        let close = |thing: &(dyn Any + Send + Sync)| {
            if let Some(thing) = thing.downcast_ref::<T>() {
                thing.close()
            }
        };
        (kind, Entry { thing: Arc::new(thing), close })
    }
    fn close(&self) {
        (self.close)(&*self.thing)
    }
    /// Lets go of it when nobody else has it any more, so that what belongs to it, such as a port, is free then.
    fn gone(self, end: Instant) {
        while Arc::strong_count(&self.thing) > 1 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// All that is open in one run. A host that has such things keeps one of these.
pub struct Table {
    max: usize,
    things: Mutex<HashMap<u64, Entry>>,
    /// What is being closed at this moment. Locked before `things` where both are.
    closing: Mutex<HashSet<u64>>,
    closed: Condvar,
    /// How many `Room` there are
    held: AtomicUsize,
}

/// A place in the table for something that is not there yet.
pub struct Room<'a>(&'a Table);

impl Room<'_> {
    pub fn fill<T: Thing>(self, kind: &str, thing: T) -> Value {
        let (kind, entry) = Entry::new(kind, thing);
        self.0.put(&mut self.0.things(), kind, entry)
    }
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        self.0.held.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A number is never used again in this process, so a value from another run is a closed one.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// For a host that keeps some things in a way of its own
pub fn number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Table {
    pub fn new(max: usize) -> Table {
        Table { max, things: Mutex::default(), closing: Mutex::default(), closed: Condvar::new(), held: AtomicUsize::new(0) }
    }

    fn things(&self) -> MutexGuard<'_, HashMap<u64, Entry>> {
        self.things.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn closing(&self) -> MutexGuard<'_, HashSet<u64>> {
        self.closing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps this and gives the value that refers to it.
    pub fn add<T: Thing>(&self, kind: &str, thing: T) -> Result<Value, Error> {
        let (kind, entry) = Entry::new(kind, thing);
        let mut things = self.things();
        if things.len() >= self.max {
            drop(things);
            entry.close();
            return Err(Error::new("R009", format!("more than {} things are open at once: close() ends one", self.max)));
        }
        Ok(self.put(&mut things, kind, entry))
    }

    fn put(&self, things: &mut HashMap<u64, Entry>, kind: Kind, entry: Entry) -> Value {
        let id = number();
        things.insert(id, entry);
        Value::Open(kind, id)
    }

    /// Room for one more, for who has to know before it takes something from others. `add` does not count these places: they are often only
    /// held for a moment, and nothing comes of them.
    pub fn room(&self) -> Option<Room<'_>> {
        let things = self.things();
        if things.len() + self.held.load(Ordering::SeqCst) >= self.max {
            return None;
        }
        self.held.fetch_add(1, Ordering::SeqCst);
        Some(Room(self))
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

    /// Closes it, and comes back when no other thread uses it any more, also when another one is just closing it. One that is closed already
    /// stays as it is.
    pub fn close(&self, value: &Value) -> Option<()> {
        let Value::Open(_, id) = value else { return None };
        let mut closing = self.closing();
        let entry = self.things().remove(id);
        let Some(entry) = entry else {
            drop(self.closed.wait_timeout_while(closing, LAST, |closing| closing.contains(id)));
            return Some(());
        };
        closing.insert(*id);
        // Closing may take a while, and others go on meanwhile.
        drop(closing);
        entry.close();
        entry.gone(Instant::now() + LAST);
        self.closing().remove(id);
        self.closed.notify_all();
        Some(())
    }

    /// At the end of a run
    pub fn close_all(&self) {
        let all = std::mem::take(&mut *self.things());
        all.values().for_each(Entry::close);
        let end = Instant::now() + LAST;
        all.into_values().for_each(|entry| entry.gone(end));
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

    /// The memory of a thing goes with the last who uses it, and with it a port or a file.
    struct Port(Arc<AtomicUsize>);
    impl Thing for Port {}
    impl Drop for Port {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn closing_is_over_when_it_comes_back() {
        for all in [false, true] {
            let (table, gone) = (Table::new(1), Arc::new(AtomicUsize::new(0)));
            let value = table.add("Listener", Port(gone.clone())).unwrap();
            let used = table.get::<Port>(&value).unwrap().unwrap();
            let user = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(used);
            });
            match all {
                true => table.close_all(),
                false => table.close(&value).unwrap(),
            }
            assert_eq!(gone.load(Ordering::SeqCst), 1);
            user.join().unwrap();
        }
    }

    #[test]
    fn whoever_closes_second_waits_too() {
        let (table, gone) = (Table::new(1), Arc::new(AtomicUsize::new(0)));
        let value = table.add("Listener", Port(gone.clone())).unwrap();
        let used = table.get::<Port>(&value).unwrap().unwrap();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| table.close(&value).unwrap());
            while !table.is_empty() {
                std::thread::yield_now();
            }
            let all: Vec<_> = (0..3)
                .map(|_| {
                    scope.spawn(|| {
                        table.close(&value).unwrap();
                        gone.load(Ordering::SeqCst)
                    })
                })
                .collect();
            std::thread::sleep(Duration::from_millis(100));
            assert!(!first.is_finished() && all.iter().all(|second| !second.is_finished()));
            drop(used);
            assert!(all.into_iter().all(|second| second.join().unwrap() == 1));
        });
        // Afterwards nobody waits.
        assert!(table.closing().is_empty());
        table.close(&value).unwrap();
    }

    #[test]
    fn room_is_taken_before_something_comes() {
        let table = Table::new(2);
        let (a, b) = (table.room().unwrap(), table.room().unwrap());
        assert!(table.room().is_none());
        drop(a);
        let value = b.fill("Udp", Other);
        assert!(table.get::<Other>(&value).unwrap().is_ok());
        let last = table.room().unwrap();
        assert!(table.room().is_none());
        table.add("Udp", Other).unwrap();
        drop(last);
        assert!(table.room().is_none() && table.len() == 2);
    }

    #[test]
    fn kinds_are_types_and_have_their_own_words() {
        for (i, kind) in KINDS.iter().enumerate() {
            let of = Kind::of(kind.name).unwrap();
            assert_eq!((of.name(), of.word()), (kind.name, kind.word));
            assert_eq!(crate::types::parse(kind.name), crate::Type::Open(of));
            assert!(crate::types::record(kind.name).is_none() && kind.word != SHARED);
            let data = matches!(kind.name, "Sound" | "Shared");
            assert_eq!((of.is_data(), is_word(kind.word)), (data, !data));
            assert!(KINDS[..i].iter().all(|k| k.name != kind.name && k.word != kind.word));
        }
        assert_eq!(Kind::of("tcp"), None);
    }
}
