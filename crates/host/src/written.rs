//! The libraries that the runs of this process have written and that have not ended. The user allowed the files that were there before, so
//! no run may load one of these: not the run that wrote it, and no other one of a server. A system keeps what was loaded once, also when the
//! run that wrote it is taken back.
//!
//! The code of a library runs while it is loaded, for as long as it likes. Nothing is locked meanwhile: whoever loads says what, and only a
//! run that writes in the same place waits.
use crate::paths::key;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tanda_core::Error;
use tanda_ffi::{identity, Identity};

/// A file that a system could load as a library, or that it loads
#[derive(Debug, Clone)]
pub struct Made {
    path: PathBuf,
    key: PathBuf,
    /// Of the file, and of its folder. None when the disk has no such numbers.
    file: Option<Identity>,
    folder: Option<Identity>,
}

impl Made {
    pub fn at(path: &Path) -> Made {
        Made::from(path, path)
    }
    /// A file that is going to have this path, and is somewhere else now
    pub fn from(path: &Path, now: &Path) -> Made {
        Made { path: path.into(), key: key(path), file: identity(now), folder: path.parent().and_then(identity) }
    }
    pub fn again(&self) -> Made {
        Made::at(&self.path)
    }
    pub fn is_there(&self) -> bool {
        self.file.map_or(self.path.exists(), |file| identity(&self.path).is_some_and(|now| now.is_file(&file)))
    }
    /// Is it the same file as `other`, or one in its folder?
    fn meets(&self, other: &Made, beside: bool) -> bool {
        // A system gives the number of a file that is gone to the next one, so it has to be there still.
        let same = |ours: Option<Identity>, theirs: Option<Identity>, at: Option<&Path>| {
            let is = |a: Option<Identity>| a.zip(ours).is_some_and(|(a, b)| a.is_file(&b));
            is(theirs) && is(at.and_then(identity))
        };
        match beside {
            false => self.key == other.key || same(self.file, other.file, Some(&self.path)),
            true => self.key.parent() == other.key.parent() || same(self.folder, other.folder, self.path.parent()),
        }
    }
}

struct Table {
    /// By the number of the run
    made: BTreeMap<u64, Vec<Arc<Made>>>,
    /// The libraries that are being loaded in this moment, each with its paths
    loading: BTreeMap<u64, Vec<Made>>,
}

static TABLE: Mutex<Table> = Mutex::new(Table { made: BTreeMap::new(), loading: BTreeMap::new() });
static LOADED: Condvar = Condvar::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Only for a moment, never while a library is loaded or a file is written
fn table() -> MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Another number means that some run has changed files, so whatever was found out about libraries has to be looked at again.
pub fn changes() -> u64 {
    CHANGES.load(SeqCst)
}
pub fn changed() {
    CHANGES.fetch_add(1, SeqCst);
}

/// Why a library is not to be loaded
pub struct Clash {
    pub own: bool,
    /// It was not written itself, but another one was put into its folder.
    pub beside: bool,
    pub path: PathBuf,
}

/// A library that is being loaded. Until this is dropped nobody of this process writes there.
pub struct Loading(u64);

impl Drop for Loading {
    fn drop(&mut self) {
        table().loading.remove(&self.0);
        LOADED.notify_all();
    }
}

/// `places` are the paths of one library: a link to it, and where that leads.
pub fn load(run: u64, places: &[PathBuf]) -> Result<Loading, Clash> {
    let places: Vec<Made> = places.iter().map(|path| Made::at(path)).collect();
    let mut table = table();
    for (beside, own) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut all = table.made.iter().filter(|(of, _)| (**of == run) == own).flat_map(|(_, made)| made);
        if let Some(found) = all.find(|made| places.iter().any(|place| made.meets(place, beside))) {
            return Err(Clash { own, beside, path: found.path.clone() });
        }
    }
    let id = NEXT.fetch_add(1, SeqCst);
    table.loading.insert(id, places);
    Ok(Loading(id))
}

/// The number of a run, which is gone from the table when the run is.
pub struct Number {
    pub id: u64,
    published: bool,
}

impl Number {
    pub fn new() -> Number {
        Number { id: NEXT.fetch_add(1, SeqCst), published: false }
    }

    /// Says which libraries the run has written. A run without any never touches the table.
    pub fn publish(&mut self, made: Vec<Arc<Made>>) {
        if !made.is_empty() {
            table().made.insert(self.id, made);
            self.published = true;
        } else if self.published {
            table().made.remove(&self.id);
            self.published = false;
        }
        changed();
    }

    /// After `publish` nobody begins to load one of `new`. This waits for those who had begun, as long as `going` lets it.
    pub fn wait(&self, new: &[Arc<Made>], going: crate::tree::Going) -> Result<(), Error> {
        loop {
            let table = table();
            if !table.loads(new) {
                return Ok(());
            }
            drop(LOADED.wait_timeout(table, Duration::from_millis(50)));
            going()?;
        }
    }
}

impl Table {
    fn loads(&self, new: &[Arc<Made>]) -> bool {
        let mut places = self.loading.values().flatten();
        places.any(|place| new.iter().any(|made| made.meets(place, false) || made.meets(place, true)))
    }
}

/// Is this file being loaded in this moment?
pub fn is_loading(path: &Path) -> bool {
    let made = Made::at(path);
    table().loading.values().flatten().any(|place| made.meets(place, false))
}

/// Is one of these being loaded, or one in the same folder?
pub fn blocks(new: &[Arc<Made>]) -> bool {
    table().loads(new)
}

impl Drop for Number {
    fn drop(&mut self) {
        if self.published {
            self.publish(vec![]);
        }
    }
}

/// Does a run of this project wait for a library that is being loaded?
#[cfg(test)]
pub fn waiting(root: &Path) -> bool {
    let table = table();
    let ours: Vec<Arc<Made>> = table.made.values().flatten().filter(|made| made.path.starts_with(root)).cloned().collect();
    table.loads(&ours)
}
