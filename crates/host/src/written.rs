//! The libraries that the runs of this process have written and that have not ended. The user allowed the files that were there before, so
//! no run may load one of these: not the run that wrote it, and no other one of a server. A system keeps what was loaded once, also when the
//! run that wrote it is taken back.
use crate::paths::key;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use tanda_ffi::{identity, Identity};

/// A file that a system could load as a library
#[derive(Debug)]
pub struct Made {
    path: PathBuf,
    /// Of the file, and of its folder. None when the disk has no such numbers.
    file: Option<Identity>,
    folder: Option<Identity>,
}

impl Made {
    pub fn at(path: &Path) -> Made {
        Made { path: path.into(), file: identity(path).ok(), folder: path.parent().and_then(|p| identity(p).ok()) }
    }
}

/// By the number of the run
pub type Table = BTreeMap<u64, Vec<Arc<Made>>>;

static TABLE: RwLock<Table> = RwLock::new(BTreeMap::new());
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Another number means that some run has changed files, so whatever was found out about libraries has to be looked at again.
pub fn changes() -> u64 {
    CHANGES.load(SeqCst)
}
pub fn changed() {
    CHANGES.fetch_add(1, SeqCst);
}

/// Held from the look at a library until it is loaded, so that nobody puts another one there in between.
pub fn loading() -> RwLockReadGuard<'static, Table> {
    TABLE.read().unwrap_or_else(PoisonError::into_inner)
}
/// Held while libraries are written.
pub fn writing() -> RwLockWriteGuard<'static, Table> {
    TABLE.write().unwrap_or_else(PoisonError::into_inner)
}

/// Why a library is not to be loaded
pub struct Clash<'a> {
    pub own: bool,
    /// It was not written itself, but another one was put into its folder.
    pub beside: bool,
    pub path: &'a Path,
}

/// `places` are the paths of one library: a link to it, and where that leads.
pub fn clash<'a>(table: &'a Table, run: u64, places: &[PathBuf]) -> Option<Clash<'a>> {
    if table.values().all(Vec::is_empty) {
        return None;
    }
    let known: Vec<(PathBuf, Made)> = places.iter().map(|path| (key(path), Made::at(path))).collect();
    let same = |a: Option<Identity>, b: Option<Identity>| a.is_some() && a == b;
    let find = |beside: bool, own: bool| {
        let all = table.iter().filter(|(of, _)| (**of == run) == own).flat_map(|(_, made)| made);
        let hit = |made: &&Arc<Made>| {
            let at = key(&made.path);
            // A system gives the number of a file that is gone to the next one.
            let is = |then: Option<Identity>, now, path: Option<&Path>| same(then, now) && same(then, path.and_then(|p| identity(p).ok()));
            known.iter().any(|(path, now)| match beside {
                false => at == *path || is(made.file, now.file, Some(&made.path)),
                true => at.parent() == path.parent() || is(made.folder, now.folder, made.path.parent()),
            })
        };
        let found = { all }.find(hit)?;
        Some(Clash { own, beside, path: &found.path })
    };
    [(false, true), (false, false), (true, true), (true, false)].into_iter().find_map(|(beside, own)| find(beside, own))
}

/// The number of a run, which is gone from the table when the run is.
pub struct Number(pub u64);

impl Number {
    pub fn new() -> Number {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Number(NEXT.fetch_add(1, SeqCst))
    }
    pub fn publish(&self, table: &mut Table, made: Vec<Arc<Made>>) {
        match made.is_empty() {
            true => drop(table.remove(&self.0)),
            false => drop(table.insert(self.0, made)),
        }
        changed();
    }
}

impl Drop for Number {
    fn drop(&mut self) {
        self.publish(&mut writing(), vec![]);
    }
}
