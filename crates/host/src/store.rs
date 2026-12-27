//! Changes files so that every step can be taken back, and keeps what is needed for that in `.tanda/undo` of the project.
use crate::disk::{self, trouble, Seal};
use crate::paths;
use crate::tree::Going;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tanda_core::Error;

pub const FOLDER: &str = ".tanda/undo";
/// How the messages of `undo` begin that somebody may want to tell apart.
pub const NO_RUN: &str = "there is no run to take back";
pub const STILL_RUNNING: &str = "a program is still running in this project";
pub const CHANGED: &str = "this changed after the run";
const RUNS: usize = 20;
const BYTES: u64 = 200 << 20;

/// Held from the look at the files until the last one is written, and by `undo`: of all runs in a project only one writes at a time.
/// The system frees it when the process ends, however that happens.
pub struct Lock(File);

impl Lock {
    /// Nobody writes for longer than this. Whoever does was halted in the middle, and may never go on.
    const LONGEST: Duration = Duration::from_secs(60);

    /// First comes the lock `next`, for only as long as one waits for the other. So whoever has just written stands behind who waits.
    pub fn take(root: &Path, going: Going) -> Result<Lock, Error> {
        let end = Instant::now() + Lock::LONGEST;
        let wait = || {
            going()?;
            match Instant::now() < end {
                true => Ok(()),
                false => Err(Error::new("R010", format!("another run has been writing in this project for {} s", Lock::LONGEST.as_secs()))),
            }
        };
        let _next = Lock::named(root, "next", &wait)?;
        Lock::named(root, "lock", &wait)
    }

    /// For taking back, which has to happen also when somebody else does not come to an end. It does not stand in the line.
    pub fn soon(root: &Path) -> Option<Lock> {
        let end = Instant::now() + Duration::from_secs(10);
        let wait = || if Instant::now() < end { Ok(()) } else { Err(crate::stopped()) };
        Lock::named(root, "lock", &wait).ok()
    }

    /// `wait` is asked again and again while somebody else has it, and ends the waiting with an error.
    fn named(root: &Path, name: &str, wait: Going) -> Result<Lock, Error> {
        let io = |e| failure("lock", FOLDER, &e);
        loop {
            let path = make_folder(root).map_err(io)?.join(name);
            if disk::look(&path).map_err(io)?.is_some_and(|meta| !meta.is_file()) {
                return Err(io(io::Error::other(format!("its file {name:?} is something else"))));
            }
            let file = disk::patient(|| File::options().write(true).create(true).truncate(false).open(&path)).map_err(io)?;
            match file.try_lock() {
                // Somebody may have deleted the folder meanwhile, and then the next one takes another file.
                Ok(()) if is_at(&file, &path) => return Ok(Lock(file)),
                Ok(()) => {}
                Err(TryLockError::Error(e)) => return Err(io(e)),
                Err(TryLockError::WouldBlock) => {
                    wait()?;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock(); // closing it does the same, unless a program is being started in this moment
    }
}

#[cfg(unix)]
fn is_at(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let same = |a: &fs::Metadata, b: &fs::Metadata| (a.dev(), a.ino()) == (b.dev(), b.ino());
    matches!((file.metadata(), disk::look(path)), (Ok(a), Ok(Some(b))) if same(&a, &b))
}
#[cfg(not(unix))]
fn is_at(_: &File, path: &Path) -> bool {
    matches!(disk::look(path), Ok(Some(_)))
}

/// The folder for the runs, which is made when it is not there.
fn make_folder(root: &Path) -> io::Result<PathBuf> {
    let all = root.join(FOLDER);
    fs::create_dir_all(&all)?;
    if !journal_in_place(root) {
        return Err(io::Error::other("it is a link"));
    }
    let ignore = all.join(".gitignore");
    if disk::look(&ignore)?.is_none() {
        fs::write(&ignore, "*\n")?;
    }
    Ok(all)
}

/// What a path had before a change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Was {
    Missing,
    Dir,
    /// A file or link, kept under this number
    Kept {
        number: u32,
        seal: Seal,
    },
}

impl Was {
    fn is_kept(&self) -> bool {
        matches!(self, Was::Kept { .. })
    }
    fn number(&self) -> Option<u32> {
        if let Was::Kept { number, .. } = self {
            Some(*number)
        } else {
            None
        }
    }
    fn agrees(&self, seal: &Seal) -> bool {
        match self {
            Was::Missing => matches!(seal, Seal::Missing),
            Was::Dir => matches!(seal, Seal::Dir),
            Was::Kept { seal: old, .. } => old.agrees(seal),
        }
    }
    fn holds(&self, path: &Path) -> io::Result<bool> {
        match self {
            Was::Missing => Seal::Missing.holds(path),
            Was::Dir => Seal::Dir.holds(path),
            Was::Kept { seal, .. } => seal.holds(path),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Relative to the project when it is inside
    pub path: PathBuf,
    pub before: Was,
    pub after: Seal,
    /// The rights of a folder that goes away, on Unix
    #[serde(default)]
    mode: Option<u32>,
    /// The number of the change among all changes of all runs. Runs of before have 0, and then the number of the run counts.
    #[serde(default)]
    at: u64,
    /// Someone else changed the path after the change of this run before
    #[serde(default)]
    foreign: bool,
    /// It could not be taken back after an error, so it is no part of what the run did well.
    #[serde(default)]
    waits: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Journal {
    entries: Vec<Entry>,
    /// Files of ours that a started program changed afterwards
    later: Vec<(PathBuf, Seal)>,
    /// What the backups measure. None until the run ended well.
    bytes: Option<u64>,
    /// Too large to be kept
    dropped: bool,
    /// It was cut in the middle, and only its folder has the old contents of some file. It stays until `undo` takes it back.
    #[serde(default)]
    cut: bool,
    /// Taking it back has begun, by `undo` or after an error, and has to be able to go on. Only an `undo` that finishes ends this.
    #[serde(default)]
    undoing: bool,
    /// The process was killed, although nothing is missing: `undo` does what it can, as with those above.
    #[serde(default)]
    killed: bool,
    /// Somebody was told so.
    #[serde(default)]
    told: bool,
    /// The run wrote over a change by hand, or a file of it could not be read, and `undo` has said that and where the copies are. While that
    /// is so, it goes past this run.
    #[serde(default)]
    passed: bool,
    /// It is only here for its copies of what somebody else wrote and the run wrote over.
    #[serde(default)]
    copies: bool,
    /// The number of its last change, as in the entries, which are gone when it was too large
    #[serde(default)]
    last: u64,
}

impl Journal {
    fn write(&self, folder: &Path, settle: bool) -> io::Result<()> {
        let temp = folder.join("journal.tmp");
        fs::write(&temp, serde_json::to_vec(self)?)?;
        if settle {
            disk::settle(&temp)?;
        }
        trouble::point();
        disk::patient(|| disk::rename(&temp, &folder.join("journal.json")))
    }

    /// It did not end well, so `undo` takes back what it can and goes past the rest.
    fn half(&self) -> bool {
        self.undoing || self.cut || self.killed
    }

    fn size(&self) -> u64 {
        self.entries.iter().map(|e| if let Was::Kept { seal, .. } = &e.before { seal.len() } else { 0 }).sum()
    }
}

/// A file to write: `temp` is ready, `old` says what is in its place.
pub struct Put {
    pub path: PathBuf,
    pub temp: PathBuf,
    pub after: Seal,
    pub old: Seal,
}

/// Everything that one commit does, in the order in which it is done.
#[derive(Default)]
pub struct Work {
    /// Files and links that go away, or make place for a folder
    pub take: Vec<(PathBuf, Seal)>,
    /// New folders, outer ones first
    pub make: Vec<PathBuf>,
    /// Folders that go away, inner ones first
    pub drop: Vec<PathBuf>,
    pub put: Vec<Put>,
}

/// One change of a commit
enum Step<'a> {
    Make(&'a PathBuf),
    Put(&'a Put),
    /// Moves it to this backup
    Take(&'a PathBuf, &'a Seal, PathBuf),
    Drop(&'a PathBuf),
}

/// The journal of one run. Its folder is made when the first change is written.
pub struct Run {
    root: PathBuf,
    folder: Option<(PathBuf, File)>,
    numbers: u32,
    journal: Journal,
    /// Which files are at its paths while these are as the journal says, to see later without reading whether someone changed them
    left: HashMap<PathBuf, disk::Id>,
    /// Those that could not be read after a started program, why, and which file it was then
    unread: Vec<(PathBuf, String, Option<disk::Id>)>,
    /// Paths that somebody else changed after us while no program of ours was running. `undo` refuses them.
    edited: BTreeSet<PathBuf>,
    /// The number of the last change that a program could see that was started
    shown: u64,
    /// How many programs and libraries run now
    running: usize,
    /// Paths that wait for `undo` and that somebody else changed after us, so what is there now is not ours. Those that no other run
    /// explains have `true`.
    theirs: BTreeMap<PathBuf, bool>,
    /// Something waits for `undo`, and the disk could not even be told that.
    unmarked: bool,
    /// The program calls `save`, so it stays: each step waits for the disk, and a power cut does no more than a crash. Runs that write once
    /// and end do not pay for that.
    pub lasting: bool,
}

impl Run {
    pub fn new(root: &Path) -> Run {
        Run {
            root: root.into(),
            folder: None,
            numbers: 0,
            journal: Journal::default(),
            left: HashMap::new(),
            unread: vec![],
            edited: BTreeSet::new(),
            shown: 0,
            running: 0,
            theirs: BTreeMap::new(),
            unmarked: false,
            lasting: false,
        }
    }

    /// Has it written something that `finish` did not close yet?
    pub fn is_open(&self) -> bool {
        self.folder.is_some()
    }

    /// Only under the lock of the project.
    fn open(&mut self) -> io::Result<PathBuf> {
        if let Some((folder, _)) = &self.folder {
            return Ok(folder.clone());
        }
        let all = make_folder(&self.root)?;
        drop_doubles(&self.root)?;
        // Before anything changes, because now it can still be seen how far they came.
        for run in runs(&self.root)? {
            if !in_use(&run) {
                let _ = look_at_cut(&self.root, &run, false); // without an answer it stays
            }
        }
        let number = next_number(&self.root)?;
        let folder = all.join(format!("{number:020}-{}", std::process::id()));
        fs::create_dir(&folder)?;
        trouble::point();
        let lock = File::options().write(true).create_new(true).open(folder.join("lock"))?;
        lock.lock()?;
        trouble::point();
        self.folder = Some((folder.clone(), lock));
        Ok(folder)
    }

    fn save(&self) -> io::Result<()> {
        let Some((folder, _)) = &self.folder else { return Ok(()) };
        self.journal.write(folder, self.lasting)?;
        if self.lasting {
            // The folder itself, and the names of those above it, which may be new
            folder.ancestors().take_while(|above| above.starts_with(&self.root)).for_each(disk::settle_folder);
        }
        Ok(())
    }

    /// Waits until the disk has the changes themselves, before `finish` says in the journal that they are complete. An error names the file.
    pub fn settle(&self) -> Result<(), Error> {
        let mut folders = BTreeSet::new();
        for entry in &self.journal.entries {
            let path = self.root.join(&entry.path);
            settled(&path, &entry.after).map_err(|e| {
                let shown = paths::shown(&self.root, &path);
                Error::new("R010", format!("cannot write {shown} to the disk: {}", reason(&e)))
            })?;
            folders.extend(path.parent().map(PathBuf::from));
        }
        folders.iter().for_each(|folder| disk::settle_folder(folder));
        Ok(())
    }

    /// Does all of it. After an error everything is as before, and the message says so when that was not possible.
    /// The lock of the project shows that nobody else is writing.
    pub fn apply(&mut self, work: &Work, _: &Lock) -> Result<Vec<Entry>, Error> {
        let (mut entries, mut done, later) = (vec![], 0, self.journal.later.clone());
        let Err((path, e)) = self.try_apply(work, &mut entries, &mut done) else { return Ok(entries) };
        let garbage = clean(&self.root, &work.put);
        let shown = paths::shown(&self.root, &path);
        let mut msg = e.map_or_else(|| self.refused(&path), |e| failure("change", &shown, &e)).msg;
        // What was not reached is as someone else may have changed it in this moment, and there is nothing to take back.
        self.journal.entries.truncate(self.journal.entries.len() - (entries.len() - done));
        let (entries, others) = entries.split_at(done);
        let lost = |path: &PathBuf| others.iter().any(|e| e.path == *path) && !entries.iter().any(|e| e.path == *path);
        self.journal.later.extend(later.into_iter().filter(|(path, _)| lost(path)));
        let left = self.revert(entries);
        if !left.is_empty() {
            msg.push_str(&format!("; {}", self.not_taken_back(&left)));
        }
        msg.push_str(&garbage);
        Err(Error::new("R010", msg))
    }

    /// `entries` gets all that it will do, before anything visible happens, and `done` how many of them it did. An error without a cause
    /// says that someone else changed the file, who does not know the lock.
    fn try_apply(&mut self, work: &Work, entries: &mut Vec<Entry>, done: &mut usize) -> Result<(), (PathBuf, Option<io::Error>)> {
        let at = |path: &Path| {
            let path = path.to_path_buf();
            move |e: io::Error| (path, Some(e))
        };
        let same = |yes: bool, path: &Path| if yes { Ok(()) } else { Err((path.to_path_buf(), None)) };
        let journal = self.root.join(FOLDER);
        let again = if self.is_open() { Some(next_number(&self.root).map_err(at(&journal))?) } else { None };
        let folder = self.open().map_err(at(&journal))?;
        let now = again.or_else(|| number_of(folder.file_name()?.to_str()?)).unwrap_or(0);
        let (root, mut number) = (self.root.clone(), self.numbers);
        let entry = |path: &Path, before, after| Entry {
            path: path.strip_prefix(&root).unwrap_or(path).into(),
            before,
            after,
            mode: None,
            at: now,
            foreign: false,
            waits: false,
        };
        let mut keep = |seal: &Seal| {
            number += 1;
            (Was::Kept { number, seal: seal.clone() }, folder.join(number.to_string()))
        };
        // Nothing is taken away before its contents are at their new place. Only what needs the place of something that goes in the same
        // step, such as a folder instead of a file, has to come after that.
        let going: HashSet<PathBuf> =
            work.take.iter().map(|(path, _)| path).chain(&work.drop).map(|path| paths::key(path).into_owned()).collect();
        let waits = |path: &Path| !going.is_empty() && path.ancestors().any(|p| going.contains(&*paths::key(p)));
        let (mut steps, mut last, mut puts) = (vec![], vec![], vec![]);
        for path in &work.make {
            let to = if waits(path) { &mut last } else { &mut steps };
            to.push((Step::Make(path), entry(path, Was::Missing, Seal::Dir)));
        }
        for put in &work.put {
            let before = if put.old.is_file() {
                let (before, kept) = keep(&put.old);
                puts.push((put, kept));
                before
            } else {
                Was::Missing
            };
            let to = if waits(&put.path) { &mut last } else { &mut steps };
            to.push((Step::Put(put), entry(&put.path, before, put.after.clone())));
        }
        for (path, seal) in &work.take {
            let (before, kept) = keep(seal);
            steps.push((Step::Take(path, seal, kept), entry(path, before, Seal::Missing)));
        }
        for path in &work.drop {
            steps.push((Step::Drop(path), Entry { mode: disk::rights(path), ..entry(path, Was::Dir, Seal::Missing) }));
        }
        steps.append(&mut last);
        self.numbers = number;
        // The backups of files that are replaced come first: they change nothing that anyone sees.
        let mut seen = HashMap::new();
        for (put, kept) in puts {
            let path = &put.path;
            trouble::step().and_then(|_| disk::link_or_copy(path, &kept)).map_err(at(path))?;
            let now = Seal::of(path, true).map_err(at(path))?;
            same(put.old.agrees(&now), path)?;
            if !disk::one_file(path, &kept) {
                same(put.old.holds(&kept).map_err(at(path))?, path)?;
            }
            seen.insert(path, now);
            if self.lasting {
                settled(&kept, &put.old).map_err(at(path))?;
            }
        }
        *entries = steps.iter().map(|(_, entry)| entry.clone()).collect();
        for i in 0..entries.len() {
            let path = &entries[i].path;
            if entries[..i].iter().any(|e| e.path == *path) {
                continue; // a folder and then a file, in one step
            }
            let left = self.journal.later.iter().find(|(p, _)| p == path).map(|(_, seal)| seal);
            let last = left.or_else(|| self.journal.entries.iter().rev().find(|e| e.path == *path).map(|e| &e.after));
            // While a program runs it may have been that one, which is looked at when it has ended.
            let before = &entries[i].before;
            let left = |id: Option<disk::Id>| matches!(before, Was::Kept { seal: Seal::File { id: now, .. }, .. } if id.zip(*now).is_some_and(|(a, b)| a.is(&b)));
            let unread = self.unread.iter().any(|(p, _, id)| p == path && left(*id));
            let other = self.running == 0 && !unread && last.is_some_and(|last| !before.agrees(last));
            entries[i].foreign = other || self.edited.contains(path);
        }
        self.journal.last = now;
        // For a change that waits, and that is a run of its own later, it stays known.
        for (path, seal) in self.journal.later.iter().filter(|(path, _)| entries.iter().any(|e| e.path == *path)) {
            let last = self.journal.entries.iter_mut().rev().find(|e| e.path == *path);
            last.into_iter().filter(|e| e.waits).for_each(|e| e.after = seal.clone());
        }
        self.journal.later.retain(|(path, _)| !entries.iter().any(|e| e.path == *path));
        self.journal.entries.extend(entries.iter().cloned());
        trouble::step().and_then(|_| self.save()).map_err(at(&journal))?;

        // Right before each step comes another look. Between the two a small gap stays for programs that do not know the lock.
        for (i, (step, _)) in steps.iter().enumerate() {
            let path = match step {
                Step::Make(path) | Step::Drop(path) | Step::Take(path, ..) => path,
                Step::Put(put) => &put.path,
            };
            trouble::step().map_err(at(path))?;
            let old = match step {
                Step::Take(_, seal, _) => Some(*seal),
                Step::Put(_) => Some(seen.get(path).unwrap_or(&Seal::Missing)),
                _ => None,
            };
            let changed = disk::patient(|| {
                if old.map_or(Ok(true), |old| old.holds(path))? {
                    match step {
                        Step::Make(path) => fs::create_dir(path)?,
                        Step::Drop(path) => fs::remove_dir(path)?,
                        Step::Take(path, seal, kept) => disk::move_to(path, kept, seal)?,
                        Step::Put(put) => disk::rename(&put.temp, path)?,
                    }
                    return Ok(false);
                }
                Ok(true)
            });
            same(!changed.map_err(at(path))?, path)?;
            if let Step::Take(_, seal, kept) = step {
                if let (false, Was::Kept { seal, .. }, Ok(now)) = (seal.has_hash(), &mut entries[i].before, Seal::of(kept, false)) {
                    *seal = now; // it could not be read, and now it has another name
                }
            }
            *done += 1;
        }
        for put in &work.put {
            let path = put.path.strip_prefix(&self.root).unwrap_or(&put.path);
            self.left.extend(disk::id(&put.path).map(|id| (path.to_path_buf(), id)));
        }
        self.edited.retain(|path| !entries.iter().any(|e| e.path == *path));
        Ok(())
    }

    /// Takes back these entries, which are the last ones, where the files are still as we left them. Gives the others. Those that failed stay
    /// in the journal, and with it their copies, so that `undo` can try again. So do those that somebody else changed since: `undo` comes to
    /// them after a later run, or says where the old contents are.
    pub fn revert(&mut self, entries: &[Entry]) -> Vec<String> {
        let Some((folder, _)) = &self.folder else { return vec![] };
        let folder = folder.clone();
        // If the disk fails from here on, also for the journal, this says that the run was not a good one.
        let marked = entries.is_empty() || trouble::step().and_then(|_| mark(&folder, self.lasting)).is_ok();
        let _patience = disk::wait_while(Rc::new(|| true)); // also after a stop
                                                            // What came after them is gone already, except where that failed. There these wait for `undo` too.
        let last = entries.iter().map(|e| e.at).max().unwrap_or(0);
        let held: BTreeSet<PathBuf> = self.journal.entries.iter().filter(|e| e.at > last).map(|e| e.path.clone()).collect();
        let free: Vec<Entry> = entries.iter().filter(|e| !held.contains(&e.path)).cloned().collect();
        let (states, changed, closed) = compare(&self.root, &free, &HashMap::new());
        let failed = restore(&folder, &states);
        let shown = |path: &Path| paths::shown(&self.root, path);
        let mut left: Vec<String> = changed.iter().map(|path| format!("{} (changed since)", shown(path))).collect();
        left.extend(closed.iter().map(|(path, e)| format!("{} (cannot be read: {})", shown(path), reason(e))));
        left.extend(failed.iter().map(|(path, why)| format!("{} ({why})", shown(path))));
        let again = failed.iter().filter(|(_, why)| why != MEANWHILE).map(|(path, _)| path).chain(closed.iter().map(|(path, _)| path));
        let inner = |path: &Path| path.strip_prefix(&self.root).unwrap_or(path).to_path_buf();
        let mut again: BTreeSet<PathBuf> = again.map(|path| inner(path)).collect();
        let away: BTreeSet<PathBuf> =
            failed.iter().filter(|(_, why)| why == MEANWHILE).map(|(path, _)| path).chain(&changed).map(|path| inner(path)).collect();
        // Another run can have made of it by chance what was there before us. After that run is taken back, ours is there again.
        let looked: BTreeSet<PathBuf> =
            states.iter().map(|s| &s.path).chain(closed.iter().map(|(path, _)| path)).map(|path| inner(path)).collect();
        let same: BTreeSet<&PathBuf> =
            free.iter().map(|e| &e.path).filter(|path| !looked.contains(*path) && !away.contains(*path)).collect();
        let others = if away.is_empty() && same.is_empty() { vec![] } else { kept(&self.root).unwrap_or_default() };
        for path in away.iter().chain(same.iter().copied()) {
            let Some(first) = free.iter().find(|e| e.path == *path) else { continue };
            let after = |run: &Kept| run.folder != folder && run.changes(path).is_some_and(|(_, last)| last > first.at);
            let known = others.iter().any(|run| after(run) && run.left(&self.root, path));
            let full = self.root.join(path);
            let ours = || self.journal.later.iter().any(|(p, seal)| p == path && seal.holds(&full).unwrap_or(false));
            if known || (away.contains(path) && !ours() && first.before.is_kept()) {
                self.theirs.insert(path.clone(), !known);
                again.insert(path.clone());
            } else if away.contains(path) && ours() {
                again.insert(path.clone());
            }
        }
        again.extend(held);
        // The folders that they are in could not go either.
        again.extend(again.iter().flat_map(|path| path.ancestors().skip(1).map(PathBuf::from)).collect::<Vec<_>>());
        let gone: BTreeSet<(u64, &Path)> =
            entries.iter().map(|e| (e.at, e.path.as_path())).filter(|(_, path)| !again.contains(*path)).collect();
        self.journal.entries.retain(|e| !gone.contains(&(e.at, &e.path)));
        // Now is there what these found. Where an earlier change of this run stays, a program of ours had made that of it, or somebody else.
        for (i, first) in entries.iter().enumerate().filter(|(_, e)| gone.contains(&(e.at, e.path.as_path()))) {
            let path = &first.path;
            if entries[..i].iter().any(|e| e.path == *path) {
                continue;
            }
            self.left.remove(path);
            self.edited.remove(path);
            self.unread.retain(|(p, ..)| p != path);
            self.journal.later.retain(|(p, _)| p != path);
            let Some(last) = self.journal.entries.iter().rev().find(|e| e.path == *path) else { continue };
            match &first.before {
                _ if first.foreign => drop(self.edited.insert(path.clone())),
                before if before.agrees(&last.after) => {}
                Was::Missing => self.journal.later.push((path.clone(), Seal::Missing)),
                Was::Dir => self.journal.later.push((path.clone(), Seal::Dir)),
                Was::Kept { seal, .. } => self.journal.later.push((path.clone(), seal.clone())),
            }
        }
        let these: BTreeSet<u64> = entries.iter().map(|e| e.at).collect();
        self.journal.entries.iter_mut().filter(|e| these.contains(&e.at)).for_each(|e| e.waits = true);
        self.journal.undoing = self.waits();
        if self.journal.entries.is_empty() && left.is_empty() {
            self.discard();
        } else {
            match trouble::step().and_then(|_| self.save()) {
                Ok(()) => {
                    self.unmarked = false;
                    let _ = disk::remove(&folder.join(MARK)); // the journal says it now, and is asked first
                }
                Err(e) => {
                    self.unmarked = self.waits() && !marked;
                    left.push(format!("{FOLDER} ({})", reason(&e)));
                }
            }
        }
        left
    }

    /// Is something here that could not be taken back?
    pub fn waits(&self) -> bool {
        self.journal.entries.iter().any(|e| e.waits)
    }

    /// Why a file is not overwritten that is not as the program knows it.
    pub fn refused(&self, path: &Path) -> Error {
        let shown = paths::shown(&self.root, path);
        let last = self.journal.entries.iter().rev().find(|e| self.root.join(&e.path) == path).filter(|e| e.waits);
        let ours = last.is_some_and(|e| {
            let later = self.journal.later.iter().filter(|(p, _)| *p == e.path).map(|(_, seal)| seal);
            !self.theirs.contains_key(&e.path) && later.chain([&e.after]).any(|seal| seal.holds(path).unwrap_or(false))
        });
        Error::new(
            "R010",
            match ours {
                true => format!("{shown} still has what could not be taken back after an error, and is not overwritten"),
                false => format!("{shown} was changed by someone else while the program ran, and is not overwritten"),
            },
        )
    }

    /// Tries once more to tell the disk that something waits for `undo`.
    pub fn remember(&mut self) {
        let Some((folder, _)) = &self.folder else { return };
        if self.unmarked && (self.save().is_ok() || mark(folder, self.lasting).is_ok()) {
            self.unmarked = false;
        }
    }

    /// Gives what waits for `undo` a folder of its own, so that the good part can be closed. Until the journal without it is written, both
    /// folders have it, which does no harm. Gives false when it all has to stay together.
    fn split(&mut self, folder: &Path) -> io::Result<bool> {
        let (waits, good): (Vec<Entry>, Vec<Entry>) = self.journal.entries.iter().cloned().partition(|e| e.waits);
        if waits.is_empty() || good.is_empty() {
            return Ok(waits.is_empty());
        }
        // Each of two parts can only go first when it has no file that the other one changed both before and after it.
        let sides = |e: &Entry| {
            let at = paths::key(&e.path);
            let others = || waits.iter().filter(|w| paths::key(&w.path) == at);
            (others().any(|w| w.at < e.at), others().any(|w| w.at > e.at))
        };
        let (after, before) = good.iter().map(sides).fold((false, false), |a, b| (a.0 | b.0, a.1 | b.1));
        if after && before {
            return Ok(false);
        }
        // Each part begins with what it found, whoever made that.
        let own = |mut part: Vec<Entry>| {
            for i in 0..part.len() {
                part[i].foreign &= part[..i].iter().any(|e| e.path == part[i].path);
            }
            part
        };
        let (waits, good) = (own(waits), own(good));
        let (all, first) = (self.root.join(FOLDER), waits.iter().map(|e| e.at).min().unwrap_or(0));
        let mut number = std::process::id();
        let new = loop {
            let new = all.join(format!("{first:020}-{number}"));
            match fs::create_dir(&new) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => number = number.wrapping_add(1),
                done => break done.map(|_| new)?,
            }
        };
        trouble::point();
        let mut copies = vec![];
        for entry in &waits {
            let Was::Kept { number, seal } = &entry.before else { continue };
            let (from, to) = (folder.join(number.to_string()), new.join(number.to_string()));
            if disk::look(&from)?.is_some() {
                trouble::step().and_then(|_| disk::link_or_copy(&from, &to))?;
                settled(&to, seal)?;
                copies.push(from);
            }
        }
        // What a program did to a file afterwards belongs to the part that changed it last.
        let last = |path: &Path| self.journal.entries.iter().rev().find(|e| e.path == path).is_some_and(|e| e.waits);
        let (later, rest) = self.journal.later.iter().cloned().partition(|(path, _)| last(path));
        let number = |entries: &[Entry]| entries.iter().map(|e| e.at).max().unwrap_or(0);
        let part = Journal { last: number(&waits), entries: waits, later, cut: true, undoing: true, ..Default::default() };
        trouble::step().and_then(|_| part.write(&new, self.lasting))?;
        if self.lasting {
            disk::settle_folder(&new);
            disk::settle_folder(&all);
        }
        trouble::point();
        self.journal = Journal { last: number(&good), entries: good, later: rest, ..Default::default() };
        self.save()?;
        trouble::point();
        copies.iter().for_each(|copy| drop(disk::remove(copy))); // what stays goes with this run
        Ok(true)
    }

    /// The end of a message about what `revert` gave.
    pub fn not_taken_back(&self, left: &[String]) -> String {
        let shown = |path: &Path| paths::shown(&self.root, &self.root.join(path));
        let named = |path: &Path| left.iter().any(|text| text.starts_with(&format!("{} (", shown(path))));
        let waits: BTreeSet<&Path> = self.journal.entries.iter().filter(|e| e.waits).map(|e| e.path.as_path()).collect();
        let (stay, again): (Vec<&Path>, Vec<&Path>) =
            waits.into_iter().filter(|path| named(path)).partition(|path| self.theirs.get(*path) == Some(&true));
        let mut out = format!("not taken back: {}", left.join(", "));
        if let (true, Some((folder, _))) = (self.unmarked, &self.folder) {
            let folder = paths::shown(&self.root, folder);
            out.push_str(&format!("; the old contents are in {folder}: run `tanda undo` before anything else runs here"));
            return out;
        }
        if !again.is_empty() {
            out.push_str("; `tanda undo` can try again when the run has ended");
        }
        if !stay.is_empty() {
            let more = if stay.len() > 10 { format!(" and {} more", stay.len() - 10) } else { String::new() };
            let stay: Vec<String> = stay.iter().take(10).map(|path| shown(path)).collect();
            out.push_str(&format!("; the old contents of {}{more} are kept, and `tanda undo` says where", stay.join(", ")));
        }
        out
    }

    fn discard(&mut self) {
        if let Some((folder, lock)) = self.folder.take() {
            let _ = lock.unlock(); // closing it does the same, unless a program is being started in this moment
            drop(lock);
            let _ = forget(&folder); // only our own copies: what stays is removed with the old runs
        }
        self.journal = Journal::default();
    }

    /// As if a file had been written again in the same moment, in which its `Id` stays the same.
    #[cfg(test)]
    pub fn same_moment(&mut self, path: &str) {
        if let Some(mut id) = disk::id(&self.root.join(path)) {
            id.sure = false;
            self.left.insert(path.into(), id);
        }
    }

    /// What the end of the process does, and nothing else.
    #[cfg(test)]
    pub fn cut(&mut self) {
        if let Some((_, lock)) = self.folder.take() {
            let _ = lock.unlock(); // as in discard
        }
    }

    /// A started program has ended: what it did to files of ours belongs to this run too. The journal says
    /// so at once, for an `undo` after a crash.
    pub fn started_ended(&mut self) {
        self.running = self.running.saturating_sub(1);
        let before = self.journal.later.clone();
        self.look_again();
        let later = &self.journal.later;
        if later.len() != before.len() || !later.iter().all(|(path, now)| before.iter().any(|(p, seal)| p == path && seal.agrees(now))) {
            let _ = self.save(); // `finish` writes it again, and without it undo refuses these files after a crash
        }
    }

    /// The path of each entry, unless it waits and is not ours any more, with what the journal says that is there: what we left, or a
    /// program of ours after us.
    fn known(&self) -> Vec<(PathBuf, Seal, u64)> {
        let mut last: BTreeMap<&Path, &Entry> = BTreeMap::new();
        for entry in &self.journal.entries {
            last.insert(&entry.path, entry);
        }
        let later: HashMap<&Path, &Seal> = self.journal.later.iter().map(|(path, seal)| (path.as_path(), seal)).collect();
        last.retain(|path, entry| !(entry.waits && self.theirs.contains_key(*path)));
        last.into_iter().map(|(path, entry)| (path.into(), (*later.get(path).unwrap_or(&&entry.after)).clone(), entry.at)).collect()
    }

    /// Is this file still the one that was looked at, by its number and the time of its last change?
    fn is_same(&self, path: &Path, seal: &Seal, id: Option<disk::Id>) -> bool {
        seal.is_file() && id.zip(self.left.get(path).copied()).is_some_and(|(now, left)| left.sure && left.is(&now))
    }

    /// Right before a program or a library is started: what is not as the journal says now was not done by it. While another one runs,
    /// nobody can tell, and it gives nothing. Else it gives all paths that somebody else changed.
    pub fn look_before(&mut self) -> Option<Vec<PathBuf>> {
        self.running += 1;
        if self.running > 1 {
            return None;
        }
        self.look_at_unread();
        self.shown = self.journal.last;
        self.look_for_edits();
        Some(self.edited.iter().map(|path| self.root.join(path)).collect())
    }

    /// Gives the files that differ for sure.
    fn look_for_edits(&mut self) -> Vec<String> {
        let mut out = vec![];
        for (path, seal, at) in self.known() {
            // What is written only at the end was there for nobody to change.
            if at > self.shown {
                continue;
            }
            let full = self.root.join(&path);
            let id = disk::id(&full);
            if self.is_same(&path, &seal, id) {
                continue;
            }
            match Seal::of(&full, true) {
                Ok(now) if seal.agrees(&now) => {
                    self.edited.remove(&path);
                    self.left.extend(id.map(|id| (path, id)));
                }
                now => {
                    out.extend(now.is_ok_and(|now| now.has_hash()).then(|| paths::shown(&self.root, &full)));
                    self.edited.insert(path); // also when nobody can say
                }
            }
        }
        out
    }

    /// Files that could not be read when a program had ended. Only one that nobody touched since then is as the program left it.
    fn look_at_unread(&mut self) {
        for (path, why, then) in std::mem::take(&mut self.unread) {
            let full = self.root.join(&path);
            let untouched = then.zip(disk::id(&full)).is_some_and(|(then, now)| then.is(&now));
            let last = self.journal.entries.iter().rev().find(|e| e.path == path).map(|e| e.after.clone());
            match (Seal::of(&full, true), last) {
                (Ok(now), Some(last)) if now.has_hash() && (untouched || last.agrees(&now)) => {
                    self.journal.later.retain(|(p, _)| *p != path);
                    if !last.agrees(&now) {
                        self.journal.later.push((path, now));
                    }
                }
                _ => self.unread.push((path, why, then)),
            }
        }
    }

    /// Right after a program of ours has ended, and never else: whatever differs now goes into the journal as its work.
    fn look_again(&mut self) {
        for (path, seal, _) in self.known() {
            let full = self.root.join(&path);
            let id = disk::id(&full);
            if self.edited.contains(&path) || self.is_same(&path, &seal, id) {
                continue;
            }
            self.unread.retain(|(p, ..)| *p != path);
            // One that cannot be read keeps its old seal, and `finish` looks again. If that fails too, undo refuses the file.
            let now = match Seal::of(&full, true) {
                Ok(now) if now.has_hash() => now,
                now => {
                    let e = now.err().unwrap_or_else(|| io::ErrorKind::PermissionDenied.into());
                    self.unread.push((path, reason(&e), id));
                    continue;
                }
            };
            if !seal.agrees(&now) {
                self.journal.later.retain(|(p, _)| *p != path);
                if !self.journal.entries.iter().rev().find(|e| e.path == path).is_some_and(|e| e.after.agrees(&now)) {
                    self.journal.later.push((path.clone(), now));
                }
            }
            self.left.remove(&path);
            self.left.extend(id.map(|id| (path, id)));
        }
    }

    /// The run ended well. Gives a note when `undo` will not be able to take it back.
    pub fn finish(&mut self) -> Option<String> {
        let folder = self.folder.as_ref()?.0.clone();
        self.look_at_unread();
        let open: BTreeSet<String> = self.unread.iter().map(|(path, ..)| paths::shown(&self.root, &self.root.join(path))).collect();
        let edited: Vec<String> = match self.shown {
            0 => vec![],
            _ => self.look_for_edits().into_iter().filter(|path| !open.contains(path)).collect(),
        };
        let unread: Vec<String> = std::mem::take(&mut self.unread)
            .into_iter()
            .map(|(path, why, _)| format!("{} ({why})", paths::shown(&self.root, &self.root.join(path))))
            .collect();
        self.remember();
        let whole = self.split(&folder);
        let bytes = self.journal.size();
        // With something in it that waits, it stays as a run that was cut.
        let good = !self.waits();
        self.journal.bytes = good.then_some(bytes);
        self.journal.cut = !good;
        let fits = bytes <= trouble::limit(BYTES) || !good;
        // What somebody else wrote and the run wrote over is nowhere else, so that stays as far as it fits.
        let (mut edits, mut gone) = (Journal::default(), BTreeSet::new());
        if !fits {
            for entry in self.journal.entries.iter().filter(|e| e.foreign && e.before.is_kept()) {
                edits.entries.push(entry.clone());
                if edits.size() > trouble::limit(BYTES) {
                    edits.entries.pop();
                    gone.insert(paths::shown(&self.root, &self.root.join(&entry.path)));
                }
            }
            let (bytes, copies) = (Some(edits.size()), !edits.entries.is_empty());
            self.journal = Journal { entries: edits.entries, copies, dropped: true, bytes, last: self.journal.last, ..Default::default() };
        }
        let kept: BTreeSet<u32> = self.journal.entries.iter().filter_map(|e| e.before.number()).collect();
        let written_over = written_over(&self.root, &folder, &self.journal, self.journal.entries.iter().filter(|_| !fits));
        trouble::point();
        let saved = self.save();
        trouble::point();
        if !fits && saved.is_ok() {
            for number in (1..=self.numbers).filter(|number| !kept.contains(number)) {
                let _ = disk::remove(&folder.join(number.to_string())); // what stays goes with the old runs
            }
        }
        self.remember();
        let lost = match self.unmarked {
            true => {
                let folder = paths::shown(&self.root, &folder);
                format!(". Old contents that could not be taken back are in {folder}: run `tanda undo` before anything else runs here")
            }
            false => String::new(),
        };
        let _ = self.folder.as_ref().map(|(_, lock)| lock.unlock()); // as in discard
        trouble::point();
        let mut next = Run::new(&self.root);
        (next.lasting, next.running) = (self.lasting, self.running);
        self.unmarked = false;
        *self = next;
        match whole.and(saved).and_then(|_| prune(&self.root, &folder)) {
            Err(e) => Some(format!("note: {FOLDER} could not be completed: {}{lost}", reason(&e))),
            Ok(note) => {
                let unread = (!unread.is_empty())
                    .then(|| format!("note: undo cannot take back {}, which a started program may have changed", unread.join(", ")));
                let large = (!fits).then(|| {
                    let mut text = format!("note: these changes measure more than 200 MB, and undo cannot take them back{written_over}");
                    if !gone.is_empty() {
                        let more = if gone.len() > 10 { format!(" and {} more", gone.len() - 10) } else { String::new() };
                        let gone: Vec<String> = gone.into_iter().take(10).collect();
                        text.push_str(&format!(
                            "; there is no copy of what somebody else wrote into {}{more} before the run wrote it again",
                            gone.join(", ")
                        ));
                    }
                    text
                });
                let edited = (!edited.is_empty() && fits).then(|| {
                    let more = if edited.len() > 10 { format!(" and {} more", edited.len() - 10) } else { String::new() };
                    format!(
                        "note: somebody else changed {}{more} while the program ran, so undo refuses this run",
                        edited[..edited.len().min(10)].join(", ")
                    )
                });
                let notes: Vec<String> = large.into_iter().chain(unread).chain(edited).chain(note).collect();
                (!notes.is_empty()).then(|| notes.join("\n"))
            }
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.remember();
        let _ = self.folder.as_ref().map(|(_, lock)| lock.unlock()); // as in discard
    }
}

/// In the folder of a run from the moment in which taking it back begins, until its journal says how that ended.
const MARK: &str = "undoing";

fn mark(folder: &Path, settle: bool) -> io::Result<()> {
    let mark = folder.join(MARK);
    disk::patient(|| disk::open_once(&mark, File::options().write(true).create(true).truncate(true)))?;
    if settle {
        disk::settle(&mark)?;
        disk::settle_folder(folder);
    }
    Ok(())
}

/// A run that was cut in `split` is in two folders. The first one still has all of it, so the other one goes, before anything is taken back
/// or changed: its copies may be second names of the same files. Only under the lock of the project.
fn drop_doubles(root: &Path) -> io::Result<()> {
    let all = kept(root)?;
    let names = |run: &Kept| -> BTreeSet<(u64, PathBuf)> {
        let entries = run.journal.iter().flat_map(|j| &j.entries).filter(|e| e.at > 0);
        entries.map(|e| (e.at, e.path.clone())).collect()
    };
    for run in all.iter().filter(|run| run.journal.as_ref().is_ok_and(|j| j.undoing) && !in_use(&run.folder)) {
        let these = names(run);
        let whole = |other: &&Kept| {
            let there = names(other);
            there.len() > these.len() && there.is_superset(&these)
        };
        if these.is_empty() {
            continue;
        }
        if let Some(other) = all.iter().find(whole) {
            // It may not know that a part of it waits.
            if other.journal.as_ref().is_ok_and(|j| !j.undoing) {
                mark(&other.folder, true)?;
            }
            forget(&run.folder)?;
        }
    }
    Ok(())
}

/// How the part of a message about temporary files begins
pub const GARBAGE: &str = "; temporary files that can be deleted: ";
const MEANWHILE: &str = "it was changed meanwhile";
const IN_USE: &str = "another program is using it";

/// Removes the temporary files that are still there. Gives the end of a message when that fails.
pub fn clean(root: &Path, puts: &[Put]) -> String {
    let stays = |put: &&Put| {
        trouble::step().and_then(|_| disk::patient(|| disk::remove(&put.temp))).is_err() && !matches!(disk::look(&put.temp), Ok(None))
    };
    let stay: Vec<String> = puts.iter().filter(stays).map(|put| paths::shown(root, &put.temp)).collect();
    if stay.is_empty() {
        String::new()
    } else {
        format!("{GARBAGE}{}", stay.join(", "))
    }
}

pub fn failure(what: &str, path: &str, e: &io::Error) -> Error {
    Error::new("R010", format!("cannot {what} {path}: {}", reason(e)))
}

/// Always the same words, because those of the system come in the language of the computer.
pub fn reason(e: &io::Error) -> String {
    if disk::in_use(e) {
        return IN_USE.into();
    }
    match e.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        io::ErrorKind::NotFound => "no such file or folder".into(),
        io::ErrorKind::AlreadyExists => "something else is there now".into(),
        io::ErrorKind::DirectoryNotEmpty => "the folder has files that were not there before".into(),
        io::ErrorKind::NotADirectory => "it is not a folder".into(),
        io::ErrorKind::IsADirectory => "it is a folder".into(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "the disk is full".into(),
        io::ErrorKind::ReadOnlyFilesystem => "the disk cannot be written to".into(),
        io::ErrorKind::InvalidFilename => "the system does not take this name".into(),
        _ => e.to_string(),
    }
}

fn journal_in_place(root: &Path) -> bool {
    [".tanda", FOLDER].iter().all(|f| matches!(disk::look(&root.join(f)), Ok(Some(m)) if m.is_dir()))
}

/// The runs that are kept, oldest first.
fn runs(root: &Path) -> io::Result<Vec<PathBuf>> {
    if !journal_in_place(root) {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for item in fs::read_dir(root.join(FOLDER))? {
        let item = item?;
        if item.file_type()?.is_dir() && item.file_name().to_str().is_some_and(|name| number_of(name).is_some()) {
            out.push(item.path());
        }
    }
    out.sort();
    Ok(out)
}

/// A run with its journal, when that can be read
struct Kept {
    folder: PathBuf,
    /// The number of the run, and of its last change
    first: u64,
    last: u64,
    journal: io::Result<Journal>,
}

impl Kept {
    /// The numbers of the first and the last change of this path, when the run changed it
    fn changes(&self, path: &Path) -> Option<(u64, u64)> {
        let at = paths::key(path);
        let entries = self.journal.as_ref().ok()?.entries.iter().filter(|e| paths::key(&e.path) == at);
        let numbers: Vec<u64> = entries.map(|e| if e.at == 0 { self.first } else { e.at }).collect();
        Some((*numbers.iter().min()?, *numbers.iter().max()?))
    }
    fn files(&self) -> BTreeSet<PathBuf> {
        self.journal.iter().flat_map(|j| &j.entries).map(|e| e.path.clone()).collect()
    }
    /// Is this path on the disk now as this run left it?
    fn left(&self, root: &Path, path: &Path) -> bool {
        let at = paths::key(path);
        let Ok(journal) = &self.journal else { return false };
        let later = journal.later.iter().find(|(p, _)| paths::key(p) == at).map(|(_, seal)| seal);
        let last = journal.entries.iter().rev().find(|e| paths::key(&e.path) == at).map(|e| &e.after);
        later.into_iter().chain(last).any(|seal| seal.holds(&root.join(path)).unwrap_or(false))
    }
}

/// The runs in the order of their last change, oldest first.
fn kept(root: &Path) -> io::Result<Vec<Kept>> {
    let read = |folder: PathBuf| {
        let first = folder.file_name().and_then(|name| number_of(name.to_str()?)).unwrap_or(0);
        let journal = load(&folder);
        let last = journal.as_ref().map_or(0, |j| j.last).max(first);
        Kept { folder, first, last, journal }
    };
    let mut all: Vec<Kept> = runs(root)?.into_iter().map(read).collect();
    all.sort_by_key(|run| run.last);
    Ok(all)
}

/// Later changes have a larger number, also when the clock stands still or goes back. It begins with the time only so that numbers of runs
/// that were removed do not come again. Only under the lock of the project.
fn next_number(root: &Path) -> io::Result<u64> {
    let last = kept(root)?.last().map_or(0, |run| run.last);
    let next = last.checked_add(1).ok_or_else(|| io::Error::other("the numbers for its runs are used up, so delete this folder"))?;
    Ok(disk::now().max(next))
}

/// The number of a run, by the name of its folder: 20 digits, `-`, and the number of the process.
fn number_of(name: &str) -> Option<u64> {
    let digits = |text: &&str| !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
    let (number, _) = name.split_once('-').filter(|(a, b)| a.len() == 20 && digits(a) && digits(b))?;
    number.parse().ok()
}

/// Removes a run. Its journal goes first: without it, what is left after a crash is known to be garbage.
fn forget(run: &Path) -> io::Result<()> {
    trouble::point();
    match disk::patient(|| disk::remove(&run.join("journal.json"))) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => trouble::point(),
    }
    disk::patient(|| fs::remove_dir_all(run))
}

fn load(run: &Path) -> io::Result<Journal> {
    let mut bytes = vec![];
    disk::open(&run.join("journal.json"))?.read_to_end(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Is the process that made this run still working on it?
fn in_use(run: &Path) -> bool {
    match disk::patient(|| disk::open_once(&run.join("lock"), File::options().write(true))) {
        // Closing it is not enough when a program is being started in this moment: until it runs, it has the file open too.
        Ok(f) => f.try_lock().is_err() || f.unlock().is_err(),
        // Nobody can say, and one that still runs must not be taken for one that was cut.
        Err(e) => disk::in_use(&e),
    }
}

/// Finds out what a run was doing when its process was killed. When the old contents of each file are still at their place, or when it
/// had done everything, it is a run like any other from here on. When it had done nothing, it goes. Otherwise it is marked. With `again`,
/// one that waits for `undo` is looked at although that was done before.
fn look_at_cut(root: &Path, run: &Path, again: bool) -> io::Result<()> {
    let mut journal = match load(run) {
        Ok(journal) if journal.bytes.is_none() && !journal.dropped && (!journal.cut || (again && journal.undoing)) => journal,
        _ => return Ok(()),
    };
    journal.undoing |= !journal.cut && disk::look(&run.join(MARK))?.is_some();
    // What each path was before, and what it is after
    let mut paths: HashMap<&Path, (&Was, &Seal)> = HashMap::new();
    for entry in &journal.entries {
        paths.entry(&entry.path).or_insert((&entry.before, &entry.after)).1 = &entry.after;
    }
    for (path, seal) in &journal.later {
        paths.entry(path).and_modify(|(_, after)| *after = seal);
    }
    let copied = |before: &Was| match before {
        Was::Kept { number, .. } => Ok(disk::look(&run.join(number.to_string()))?.is_some()),
        _ => Ok::<_, io::Error>(false),
    };
    // Copies of what somebody else wrote and the run wrote over are nowhere else. With nothing more to take back they are still kept, as long
    // as a run that ended well.
    let mut edits = vec![];
    for entry in journal.entries.iter().filter(|e| e.foreign) {
        if copied(&entry.before)? {
            edits.push(entry.clone());
        }
    }
    let nothing_left = || {
        if edits.is_empty() {
            return forget(run);
        }
        let mut rest =
            Journal { entries: edits.clone(), copies: true, killed: true, told: journal.told, last: journal.last, ..Journal::default() };
        rest.bytes = Some(rest.size());
        rest.write(run, true)
    };
    // When a later run changed a file, only taking that run back shows what is there then.
    let all = kept(root)?;
    let this = all.iter().find(|kept| kept.folder == run);
    let first = |path: &Path| this.and_then(|this| this.changes(path)).map_or(0, |(first, _)| first);
    let over = |path: &Path| all.iter().any(|other| other.folder != run && other.changes(path).is_some_and(|(_, last)| last > first(path)));
    // Of a file that is as it was before the run nothing is left to do, and it has no part any more in what older runs did.
    let mut back: BTreeSet<PathBuf> = paths
        .iter()
        .filter(|(path, (before, _))| before.holds(&root.join(path)).unwrap_or(false) && !over(path))
        .map(|(p, _)| p.into())
        .collect();
    back.retain(|path| !edits.iter().any(|e| e.path == *path));
    // But others may need it: a folder what is in it, and contents that went away the name that they have now.
    loop {
        let rest = || journal.entries.iter().filter(|e| !back.contains(&e.path));
        let mut needed: BTreeSet<PathBuf> = rest().flat_map(|e| e.path.ancestors().skip(1)).map(PathBuf::from).collect();
        for entry in rest().filter(|e| !copied(&e.before).unwrap_or(false)) {
            match moved_to(root, &journal, &entry.before) {
                Ok(new) => needed.extend(new.map(PathBuf::from)),
                Err(_) => needed.extend(back.iter().cloned()), // nobody can say which
            }
        }
        let count = back.len();
        back.retain(|path| !needed.contains(path));
        if back.len() == count {
            break;
        }
    }
    let without = |journal: &mut Journal| {
        journal.entries.retain(|e| !back.contains(&e.path));
        journal.later.retain(|(path, _)| !back.contains(path));
    };
    if journal.undoing {
        // It is done when all is back. Until then it stays, whatever the files are like, because somebody was told that `undo` can go on.
        let done = |path: &Path, before: &Was| {
            Ok::<_, io::Error>((before.holds(&root.join(path))? && !over(path)) || (before.is_kept() && !copied(before)?))
        };
        if paths.iter().all(|(path, (before, _))| done(path, before).unwrap_or(false)) {
            return nothing_left();
        }
        if journal.cut && back.is_empty() {
            return Ok(());
        }
        journal.cut = true;
        without(&mut journal);
        return journal.write(run, true);
    }
    // What cannot be read now is no answer, and then nothing is decided.
    let (mut complete, mut there, mut untouched) = (true, true, true);
    for (path, (before, after)) in &paths {
        let was = before.holds(&root.join(path))?;
        let copied = copied(before)?;
        complete &= after.holds(&root.join(path))?;
        there &= !copied || was || moved_to(root, &journal, before)?.is_some();
        // Without a copy the run had not come to this file, and whoever changed it was somebody else.
        untouched &= was || (before.is_kept() && !copied);
    }
    if untouched {
        return nothing_left();
    }
    without(&mut journal);
    if complete || there {
        (journal.bytes, journal.killed) = (Some(journal.size()), true);
    } else {
        journal.cut = true;
    }
    journal.write(run, true)
}

/// Keeps the last runs that fit into the limits, and always `just`, which has ended now and may have begun before many others. Those that
/// were cut do not count and stay, whatever they measure. Gives a note when nobody was told of one of them.
/// Where the run itself has put these contents, when they are still there
fn moved_to<'a>(root: &Path, journal: &'a Journal, before: &Was) -> io::Result<Option<&'a Path>> {
    let Was::Kept { seal, .. } = before else { return Ok(None) };
    for entry in journal.entries.iter().filter(|entry| seal.is_file() && seal.agrees(&entry.after)) {
        if entry.after.holds(&root.join(&entry.path))? {
            return Ok(Some(&entry.path));
        }
    }
    Ok(None)
}

fn prune(root: &Path, just: &Path) -> io::Result<Option<String>> {
    let (mut count, mut bytes) = (0, 0);
    let (mut edits, mut edit_bytes) = (0, 0);
    let (mut cut, mut cut_bytes, mut waits, mut wait_bytes, mut new) = (0, 0, 0, 0, vec![]);
    drop_doubles(root)?; // first, because a look at one of the two can leave them different
    let runs = kept(root)?;
    for run in std::iter::once(just).chain(runs.iter().rev().map(|run| run.folder.as_path()).filter(|run| *run != just)) {
        if in_use(run) {
            continue;
        }
        if look_at_cut(root, run, false).is_err() {
            continue; // it stays, and the next run looks again
        }
        let size: u64 = match load(run) {
            Ok(journal) if journal.cut => {
                match journal.undoing {
                    true => (waits, wait_bytes) = (waits + 1, wait_bytes + journal.size()),
                    false => (cut, cut_bytes) = (cut + 1, cut_bytes + journal.size()),
                }
                if !journal.told {
                    new.push((run, journal));
                }
                continue;
            }
            // It takes no place from the runs that can be taken back, and goes after as many of them as it would among them.
            Ok(Journal { copies: true, bytes: Some(size), .. }) => {
                (edits, edit_bytes) = (edits + 1, edit_bytes + size);
                let limit = trouble::limit(BYTES);
                if edits > RUNS || edit_bytes > limit || count >= RUNS || bytes > limit {
                    forget(run)?;
                }
                continue;
            }
            Ok(Journal { bytes: Some(bytes), .. }) => bytes,
            _ => match fs::read_dir(run) {
                Ok(files) => files.filter_map(|f| f.ok()?.metadata().ok()).map(|m| m.len()).sum(),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            },
        };
        (count, bytes) = (count + 1, bytes + size);
        if count > RUNS || bytes > trouble::limit(BYTES) {
            forget(run)?;
            bytes = u64::MAX >> 1; // and everything older
        }
    }
    if new.is_empty() {
        return Ok(None);
    }
    let (tell_cut, tell_waits) = (new.iter().any(|(_, j)| !j.undoing), new.iter().any(|(_, j)| j.undoing));
    for (run, mut journal) in new {
        journal.told = true;
        journal.write(run, false)?;
    }
    let runs = |n: i32| if n == 1 { "1 run was".to_string() } else { format!("{n} runs were") };
    let size = |n: u64| if n < 1 << 20 { format!("{} KB", n.div_ceil(1024)) } else { format!("{} MB", n >> 20) };
    let which = |n: i32| if n == 1 { "it" } else { "them" };
    let mut notes = vec![];
    if tell_cut {
        notes.push(format!(
            "note: {} cut in the middle, and only {FOLDER} has some old contents ({}): tanda undo takes {} back, after the later runs",
            runs(cut),
            size(cut_bytes),
            which(cut)
        ));
    }
    if tell_waits {
        let runs = if waits == 1 { "1 run".to_string() } else { format!("{waits} runs") };
        notes.push(format!("note: {runs} could not be taken back completely, with old contents in {FOLDER} ({}): tanda undo tries it again, after the later runs",
            size(wait_bytes)));
    }
    Ok(Some(notes.join("\n")))
}

/// One path over all entries: what it was, and what is there now.
struct State {
    path: PathBuf,
    before: Was,
    mode: Option<u32>,
    now: Seal,
}

/// Compares each path with what the entries left there. Gives what to restore, and the paths that someone else has changed.
/// The third are those that cannot be read, of which nobody can say anything.
fn compare(root: &Path, entries: &[Entry], later: &HashMap<&Path, &Seal>) -> (Vec<State>, Vec<PathBuf>, Vec<(PathBuf, io::Error)>) {
    let mut paths: BTreeMap<&Path, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        paths.entry(&entry.path).or_default().push(entry);
    }
    let (mut states, mut changed, mut closed) = (vec![], vec![], vec![]);
    for (path, entries) in paths {
        let full = root.join(path);
        let now = match Seal::of(&full, true) {
            Ok(now) if now.has_hash() => now,
            Ok(_) => {
                closed.push((full, io::ErrorKind::PermissionDenied.into()));
                continue;
            }
            Err(e) => {
                closed.push((full, e));
                continue;
            }
        };
        let is = |seal: &Seal| seal.agrees(&now);
        let was = |entry: &Entry| entry.before.agrees(&now);
        // What came later may be of another run, which was taken back since.
        let last = later.get(path).copied().is_some_and(is) || entries.last().is_some_and(|e| is(&e.after));
        // Asked in this order, because it can have been changed to what it was, and then its time is newer.
        if was(entries[0]) && !(last && matches!(entries[0].before, Was::Kept { .. })) {
            continue;
        }
        // States in between are there when the run was cut.
        let between = || !later.contains_key(path) && (entries.iter().any(|e| is(&e.after)) || entries.iter().skip(1).any(|e| was(e)));
        match (last || between()) && disk::in_place(&full).unwrap_or(false) {
            true => states.push(State { path: full, before: entries[0].before.clone(), mode: entries[0].mode, now }),
            false => changed.push(full),
        }
    }
    (states, changed, closed)
}

/// Puts everything back, and gives what did not work.
fn restore(folder: &Path, states: &[State]) -> Vec<(PathBuf, String)> {
    let mut failed = vec![];
    let mut attempt = |path: &Path, done: io::Result<()>| {
        trouble::point();
        if let Err(e) = done {
            failed.push((path.to_path_buf(), reason(&e)));
        }
    };
    let kept = |s: &State| matches!(s.before, Was::Kept { .. });
    // Right before something goes away, it has to be what was looked at.
    let still = |s: &State| match s.now.holds(&s.path)? {
        true => Ok(()),
        false => Err(io::Error::other(MEANWHILE)),
    };
    for s in states.iter().filter(|s| (s.now.is_file() || s.now.is_other()) && !kept(s)) {
        attempt(&s.path, trouble::step().and_then(|_| disk::patient(|| still(s).and_then(|_| disk::remove(&s.path)))));
    }
    // States are sorted by path: outer folders come first.
    for s in states.iter().rev().filter(|s| matches!(s.now, Seal::Dir)) {
        match trouble::step().and_then(|_| disk::patient(|| fs::remove_dir(&s.path))) {
            // A program that was started has put something there, which stays.
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty && !kept(s) => {}
            done => attempt(&s.path, done),
        }
    }
    for s in states.iter().filter(|s| matches!(s.before, Was::Dir)) {
        attempt(&s.path, trouble::step().and_then(|_| fs::create_dir(&s.path)));
    }
    for s in states {
        if let Was::Kept { number, seal } = &s.before {
            let back = || {
                match s.now {
                    Seal::Dir if disk::look(&s.path).is_ok_and(|now| now.is_none()) => {} // removed right now
                    _ => still(s)?,
                }
                put_back(&folder.join(number.to_string()), seal, &s.path, s.now.is_file())
            };
            attempt(&s.path, trouble::step().and_then(|_| disk::patient(back)));
        }
    }
    // Last, because they may forbid to put something in, and inner ones first.
    for s in states.iter().rev().filter(|s| matches!(s.before, Was::Dir)) {
        if let Some(mode) = s.mode {
            attempt(&s.path, disk::set_rights(&s.path, mode));
        }
    }
    failed
}

/// `newer` gives it the time of now, because other contents were there since.
fn put_back(kept: &Path, seal: &Seal, path: &Path, newer: bool) -> io::Result<()> {
    if !seal.holds(kept)? {
        return Err(io::Error::other("the copy to restore it is damaged"));
    }
    match disk::rename(kept, path) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices && seal.is_file() => {
            let temp = disk::temp_for(path)?;
            let copied = || {
                disk::copy(kept, &temp)?;
                disk::settle(&temp)?; // the copy is removed after this
                if seal.has_hash() && !seal.holds(&temp)? {
                    return Err(io::Error::other("the copy to restore it is damaged"));
                }
                disk::rename(&temp, path)
            };
            copied().map_err(|e| match disk::remove(&temp).is_err() && !matches!(disk::look(&temp), Ok(None)) {
                true => io::Error::other(format!("{}; temporary file that can be deleted: {}", reason(&e), temp.display())),
                false => e,
            })?;
        }
        done => done?,
    }
    if newer && seal.is_file() {
        let _ = disk::touch(path); // a file of another user stays with its old time
    }
    Ok(())
}

/// Waits for one file of a run. A started program may have taken it away since.
fn settled(path: &Path, seal: &Seal) -> io::Result<()> {
    if !seal.is_file() {
        return Ok(());
    }
    match disk::settle(path) {
        Err(_) if !disk::look(path)?.is_some_and(|meta| meta.is_file()) => Ok(()),
        done => done,
    }
}

/// A file that undo changes: where its contents are now, and those that come back.
pub struct Undone {
    pub path: PathBuf,
    pub now: Option<PathBuf>,
    pub back: Option<PathBuf>,
}

/// Somebody could read why this run cannot be taken back, so from now on `undo` goes past it. When it cannot be written, it is said again.
pub fn said(root: &Path, run: &Path) {
    let Some(_lock) = Lock::soon(root) else { return };
    let _ = load(run).and_then(|journal| Journal { passed: true, ..journal }.write(run, true));
}

const LIMITS: &str = "until 20 more runs have written or the runs measure more than 200 MB together";
const NOTHING: &str = "nothing was taken back, because ";

/// Takes back the last run that wrote, or nothing. `look` sees the files before anything happens. The second result is a note about newer
/// runs that stay.
///
/// Runs may overlap. When another run that is still here changed a file of the last one after it, that one has to go first, and so on. This
/// never leads to a run that is not in the way, because nobody asked for that, and to none at all when a circle keeps the last one there. A
/// file that anybody else changed is a reason to do nothing. `unsaid` gets the folder of a run for `said`.
pub fn undo<T>(
    root: &Path,
    going: Going,
    look: impl Fn(&[Undone]) -> T,
    unsaid: &mut Option<PathBuf>,
) -> Result<(T, Option<String>), Error> {
    let fail = |msg: String| Err(Error::new("R010", msg));
    let broken = |e: io::Error| failure("read", FOLDER, &e);
    if runs(root).map_err(broken)?.is_empty() {
        return fail(NO_RUN.into());
    }
    let _lock = Lock::take(root, going)?;
    let mut stuck = BTreeMap::new();
    loop {
        if let Some(done) = undo_one(root, &look, &mut stuck, unsaid)? {
            return Ok(done);
        }
    }
}

/// `stuck` has the runs that could not be put back now, and why. Gives nothing when there is a new one, and then the next run is looked for.
fn undo_one<T>(
    root: &Path,
    look: impl Fn(&[Undone]) -> T,
    stuck: &mut BTreeMap<PathBuf, String>,
    unsaid: &mut Option<PathBuf>,
) -> Result<Option<(T, Option<String>)>, Error> {
    let fail = |msg: String| Err(Error::new("R010", msg));
    let broken = |e: io::Error| failure("read", FOLDER, &e);
    let none = || fail(NO_RUN.into());
    let list = |paths: &[&Path]| paths.iter().take(10).map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
    drop_doubles(root).map_err(broken)?;
    for run in runs(root).map_err(broken)? {
        if !in_use(&run) {
            if !run.join("journal.json").exists() {
                // It was cut before it changed anything.
                fs::remove_dir_all(&run).map_err(|e| failure("change", FOLDER, &e))?;
            } else {
                let _ = look_at_cut(root, &run, true); // without an answer it stays
            }
        }
    }
    let mut all = kept(root).map_err(broken)?;
    // Runs that wait since an error, that cannot go back now, and why. Nobody knows whether they ever can, so they are in nobody's way.
    let mut aside: BTreeMap<usize, String> =
        all.iter().enumerate().filter_map(|(at, run)| Some((at, stuck.get(&run.folder)?.clone()))).collect();
    let (at, mut seen) = 'again: loop {
        let why = || aside.values().rev().map(String::as_str).collect::<Vec<_>>().join(". Also ");
        let also = || if aside.is_empty() { String::new() } else { format!(". A run was passed over, because {}", why()) };
        let Some(newest) = (0..all.len()).rev().find(|at| !aside.contains_key(at)) else {
            return if aside.is_empty() { none() } else { fail(format!("nothing was taken back, because {}", why())) };
        };
        // Every run on some way from the newest one, and the runs that changed its files after it and have to go first.
        let mut seen: BTreeMap<usize, Way> = BTreeMap::new();
        let mut open = vec![newest];
        while let Some(at) = open.pop() {
            if seen.contains_key(&at) {
                continue;
            }
            let run = &all[at];
            if in_use(&run.folder) {
                return fail("a program is still running in this project".into());
            }
            let journal = match &run.journal {
                Ok(journal) => journal,
                Err(e) => return fail(failure("read", FOLDER, e).msg),
            };
            // The journal is a file like any other, and could have come with a project from somewhere: it must not lead out of it.
            let plain = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_)));
            if let Some(entry) = journal.entries.iter().find(|e| !plain(&e.path) || paths::is_journal(root, &root.join(&e.path))) {
                return fail(format!(
                    "the last run also changed {}, outside of the project, and undo does not go there",
                    entry.path.display()
                ));
            }
            if journal.dropped {
                let copies = written_over(root, &run.folder, journal, &journal.entries);
                return fail(format!("the last run changed more than 200 MB, and that is not kept{copies}"));
            }
            let later = journal.later.iter().map(|(p, s)| (p.as_path(), s)).collect();
            // A run that was passed over changed these after it, and what is there now says nothing about that.
            let over = |path: &Path| {
                let last = run.changes(path).map_or(0, |(_, last)| last);
                aside.keys().copied().find(|i| all[*i].changes(path).is_some_and(|(_, other)| other > last))
            };
            let (mut states, changed, closed) = compare(root, &journal.entries, &later);
            let closed: Vec<(&Path, &io::Error)> = closed
                .iter()
                .map(|(path, e)| (path.strip_prefix(root).unwrap_or(path), e))
                .filter(|(path, _)| over(path).is_none())
                .collect();
            // One that is in use comes first, because that ends.
            if let Some((path, e)) = closed.iter().find(|(_, e)| disk::in_use(e)).or(closed.first()) {
                let why = format!("{} cannot be read: {}", paths::shown(root, &root.join(path)), reason(e));
                let edits = || written_over(root, &run.folder, journal, journal.entries.iter().filter(|e| e.foreign));
                let old = old_text(root, &run.folder, journal, |old| closed.iter().any(|(path, _)| *path == old));
                if disk::in_use(e) {
                    return fail(format!("{NOTHING}{why}: run it again when it is free{old}{}", also()));
                }
                if journal.half() {
                    aside.insert(at, why + &where_kept(root, &run.folder, journal));
                    continue 'again;
                }
                // It can be another program that lets go, so the first time it is only said.
                if journal.passed {
                    aside.insert(at, why + &edits() + &old_text(root, &run.folder, journal, |_| true));
                    continue 'again;
                }
                *unsaid = Some(run.folder.clone());
                let edits = edits();
                return fail(format!("{NOTHING}{why}{edits}{old}; if that stays so, the next undo goes past that run{}", also()));
            }
            let after = |path: &Path| {
                let first = run.changes(path).map_or(0, |(first, _)| first);
                let is_after =
                    |i: &usize| *i != at && !aside.contains_key(i) && all[*i].changes(path).is_some_and(|(_, last)| last > first);
                (0..all.len()).filter(is_after).collect::<Vec<_>>()
            };
            let changed = changed.iter().map(|path| path.strip_prefix(root).unwrap_or(path));
            let mut strange: Vec<&Path> = changed.filter(|path| !after(path).iter().any(|i| all[*i].left(root, path))).collect();
            let mut why = vec![];
            let files = run.files();
            let blocked: Vec<(&Path, usize)> = files.iter().filter_map(|path| Some((path.as_path(), over(path)?))).collect();
            strange.extend(blocked.iter().map(|(path, _)| path));
            strange.sort();
            strange.dedup();
            if !strange.is_empty() {
                let mut text = format!("{CHANGED}: {}", list(&strange));
                if !blocked.is_empty() {
                    let runs: BTreeSet<usize> = blocked.iter().map(|(_, run)| *run).collect();
                    let runs: Vec<String> = runs.iter().map(|run| paths::shown(root, &all[*run].folder)).collect();
                    text.push_str(&format!("; that was in {}, a run that was passed over", runs.join(", ")));
                }
                why.push(text);
            }
            // Going back behind a change by hand would lose it, and only this run has what it was.
            let foreign: Vec<&Entry> = journal.entries.iter().filter(|e| e.foreign && after(&e.path).is_empty()).collect();
            if !foreign.is_empty() {
                let mut names: Vec<&Path> = foreign.iter().map(|e| e.path.as_path()).collect();
                names.sort();
                names.dedup();
                why.push(format!("somebody else changed this during the run, and then the run changed it again: {}", list(&names)));
                strange.extend(names);
            }
            if !why.is_empty() && !journal.half() {
                let copies = written_over(root, &run.folder, journal, foreign.iter().copied());
                let mut msg = format!("{NOTHING}{}{copies}", why.join(", and "));
                // This never gets better, so it is not in the way of older runs after it was said once.
                if (journal.passed && !foreign.is_empty()) || !blocked.is_empty() {
                    msg.push_str(&old_text(root, &run.folder, journal, |_| true));
                    aside.insert(at, msg.trim_start_matches(NOTHING).into());
                    continue 'again;
                }
                if journal.bytes.is_some() {
                    msg.push_str(&old_text(root, &run.folder, journal, |old| strange.contains(&old)));
                }
                if !foreign.is_empty() {
                    *unsaid = Some(run.folder.clone());
                    msg.push_str("; the next undo goes past that run");
                }
                if journal.bytes.is_none() {
                    msg.push_str(&where_kept(root, &run.folder, journal));
                }
                return fail(msg + &also());
            }
            // What cannot go back stays in the run, and the rest goes.
            let mut stays: BTreeSet<PathBuf> = strange.iter().map(PathBuf::from).collect();
            for s in states.iter().filter(|_| journal.half()) {
                let path = s.path.strip_prefix(root).unwrap_or(&s.path);
                if let (Some(fault), false) = (fault(&run.folder, &s.before), stays.contains(path)) {
                    if !matches!(moved_to(root, journal, &s.before), Ok(Some(_))) {
                        why.push(format!("the copy of {} {fault}", path.display()));
                    }
                    stays.insert(path.into());
                }
            }
            // The run may have moved these contents to another name and come no further. Then they are nowhere else, and stay there.
            for entry in journal.entries.iter().filter(|_| journal.half()) {
                let Was::Kept { number, .. } = &entry.before else { continue };
                if stays.contains(&entry.path) && !run.folder.join(number.to_string()).exists() {
                    if let Ok(Some(new)) = moved_to(root, journal, &entry.before) {
                        let (path, new_name) = (entry.path.display(), new.display());
                        why.push(format!("what {path} had is in {new_name} now, so rename that yourself if you want it back"));
                        stays.insert(new.into());
                    }
                }
            }
            states.retain(|s| !stays.contains(s.path.strip_prefix(root).unwrap_or(&s.path)));
            let first: BTreeSet<usize> = journal.entries.iter().filter(|e| !stays.contains(&e.path)).flat_map(|e| after(&e.path)).collect();
            let why = why.join(", and ");
            if !stays.is_empty() && states.is_empty() && first.is_empty() {
                aside.insert(at, why + &where_kept(root, &run.folder, journal));
                continue 'again;
            }
            open.extend(&first);
            seen.insert(at, Way { states, first, stays, why });
        }
        // Taking away what has nothing in its way, again and again, leaves the circles and what waits for them.
        let mut left: BTreeSet<usize> = seen.keys().copied().collect();
        while let Some(free) = left.iter().copied().find(|at| seen[at].first.is_disjoint(&left)) {
            left.remove(&free);
        }
        if !left.is_empty() {
            // Without those that only wait for a circle
            while let Some(end) = left.iter().copied().find(|at| !left.iter().any(|other| seen[other].first.contains(at))) {
                left.remove(&end);
            }
            let shared = |path: &PathBuf| left.iter().filter(|at| all[**at].changes(path).is_some()).count() > 1;
            let shared: BTreeSet<PathBuf> = left.iter().flat_map(|at| all[*at].files()).filter(shared).collect();
            let runs = if left.len() == 2 { "two".into() } else { left.len().to_string() };
            let shared: Vec<&Path> = shared.iter().map(PathBuf::as_path).collect();
            let why = format!("{runs} runs changed this at the same time: {}", list(&shared));
            let waits = |at: &&usize| all[**at].journal.as_ref().is_ok_and(Journal::half);
            if let Some((at, Ok(journal))) = left.iter().rev().find(waits).map(|at| (*at, &all[*at].journal)) {
                aside.insert(at, why + &where_kept(root, &all[at].folder, journal));
                continue 'again;
            }
            return fail(format!("nothing was taken back, because {why}{}", also()));
        }
        break (seen.iter().rev().find(|(_, way)| way.first.is_empty()).map_or(newest, |(at, _)| *at), seen);
    };
    // Those that wait for it, directly or behind others
    let mut passed: BTreeSet<usize> = BTreeSet::new();
    while let Some(next) =
        seen.keys().find(|i| !passed.contains(i) && seen[i].first.iter().any(|first| *first == at || passed.contains(first)))
    {
        passed.insert(*next);
    }
    let stay: BTreeSet<PathBuf> = passed.iter().flat_map(|at| all[*at].files()).collect();
    let Way { states, stays, why, .. } = seen.remove(&at).unwrap_or_default();
    let run = all.swap_remove(at);
    let Kept { folder: run, journal, .. } = run;
    let mut journal = journal.map_err(broken)?;
    let mut notes: Vec<String> = aside.values().map(|why| format!("note: a run was passed over, because {why}")).collect();
    notes.extend((!passed.is_empty()).then(|| {
        let runs = if passed.len() == 1 { "1 newer run was".into() } else { format!("{} runs were", passed.len()) };
        let stay: Vec<&Path> = stay.iter().map(PathBuf::as_path).collect();
        let more = if stay.len() > 10 { format!(" and {} more", stay.len() - 10) } else { String::new() };
        format!("note: {runs} passed over, because another one had changed the same files after that; what stays: {}{more}", list(&stay))
    }));
    for s in &states {
        let (Was::Kept { number, .. }, Some(why)) = (&s.before, fault(&run, &s.before)) else { continue };
        let copy = run.join(number.to_string());
        if let Ok(Some(new)) = moved_to(root, &journal, &s.before) {
            let (path, new, run) = (paths::shown(root, &s.path), paths::shown(root, &root.join(new)), paths::shown(root, &run));
            return fail(format!(
                "nothing was taken back, because {path} was deleted by someone else: what {path} had is in {new} now, so rename that yourself if you want it back, and then delete {run}"
            ));
        }
        let (path, copy) = (paths::shown(root, &s.path), paths::shown(root, &copy));
        return fail(format!("nothing was taken back, because the copy of {path} {why}; its copy is {copy}"));
    }
    let files: Vec<Undone> = states
        .iter()
        .map(|s| Undone {
            path: s.path.clone(),
            now: s.now.is_file().then(|| s.path.clone()),
            back: if let Was::Kept { number, seal: Seal::File { .. } } = &s.before { Some(run.join(number.to_string())) } else { None },
        })
        .filter(|u| u.back.is_some() || u.now.is_some())
        .collect();
    let seen = look(&files);
    let again = journal.undoing;
    // Until all is back this run is one that was cut, which no later run removes.
    (journal.bytes, journal.cut, journal.undoing) = (None, false, true);
    journal.write(&run, true).map_err(|e| failure("change", FOLDER, &e))?;
    trouble::point();
    let failed = restore(&run, &states);
    if !failed.is_empty() {
        let list: Vec<String> = failed.iter().map(|(p, why)| format!("{}: {why}", paths::shown(root, p))).collect();
        let lasting = failed.iter().all(|(_, why)| why != IN_USE && why != MEANWHILE);
        let done = |s: &State| !failed.iter().any(|(path, _)| *path == s.path) && s.before.holds(&s.path).unwrap_or(false);
        if again && lasting && !states.iter().any(done) {
            stuck.insert(run.clone(), list.join("; ") + &where_kept(root, &run, &journal));
            return Ok(None);
        }
        return fail(format!("some files were not taken back, and undo can be run again: {}", list.join("; ")));
    }
    journal.entries.retain(|e| stays.contains(&e.path));
    if let Some(kept) = old_contents(root, &run, &journal).first() {
        trouble::point();
        journal.cut = true;
        journal.write(&run, true).map_err(|e| {
            Error::new("R010", format!("the files are taken back but for {kept}, and {}", failure("change", FOLDER, &e).msg))
        })?;
        notes.push(format!("note: this could not be taken back, because {why}{}", where_kept(root, &run, &journal)));
        return Ok(Some((seen, Some(notes.join("\n")))));
    }
    forget(&run).map_err(|e| {
        Error::new("R010", format!("all files are taken back, but {}", failure("remove", &paths::shown(root, &run), &e).msg))
    })?;
    Ok(Some((seen, (!notes.is_empty()).then(|| notes.join("\n")))))
}

/// What `undo` knows of a run on its way.
#[derive(Default)]
struct Way {
    states: Vec<State>,
    /// The runs that have to go before it
    first: BTreeSet<usize>,
    /// What cannot go back, of a run that waits, and why
    stays: BTreeSet<PathBuf>,
    why: String,
}

/// What is wrong with the copy of a file, when it cannot be used
fn fault(run: &Path, before: &Was) -> Option<String> {
    let Was::Kept { number, seal } = before else { return None };
    match seal.holds(&run.join(number.to_string())) {
        Ok(true) => None,
        Ok(false) if seal.has_hash() => Some("is damaged".into()),
        Ok(false) => Some("has no hash, so nobody can say whether it is whole".into()),
        Err(e) => Some(format!("cannot be read: {}", reason(&e))),
    }
}

/// The places of the old contents of a run, with the names that they had
fn old_contents(root: &Path, run: &Path, journal: &Journal) -> Vec<String> {
    journal.entries.iter().filter_map(|entry| copy_of(root, run, journal, entry)).take(10).collect()
}

fn copy_of(root: &Path, run: &Path, journal: &Journal, entry: &Entry) -> Option<String> {
    let Was::Kept { number, .. } = &entry.before else { return None };
    let copy = run.join(number.to_string());
    let place = if copy.exists() { copy } else { root.join(moved_to(root, journal, &entry.before).ok()??) };
    Some(format!("{} ({})", paths::shown(root, &place), entry.path.display()))
}

/// The part of a message that says where the copies of these edits are
fn written_over<'a>(root: &Path, run: &Path, journal: &Journal, edits: impl IntoIterator<Item = &'a Entry>) -> String {
    let copies: Vec<String> = edits.into_iter().filter_map(|e| copy_of(root, run, journal, e)).collect();
    if copies.is_empty() {
        return String::new();
    }
    format!("; what they wrote is here: {}, {LIMITS}", copies.join(", "))
}

/// The part of a message that says where the text is that these files had before a run that ended well
fn old_text(root: &Path, run: &Path, journal: &Journal, which: impl Fn(&Path) -> bool) -> String {
    let mut seen = BTreeSet::new();
    let first = journal.entries.iter().filter(|e| seen.insert(&e.path) && which(&e.path));
    let copies: Vec<String> = first.filter_map(|e| copy_of(root, run, journal, e)).take(10).collect();
    if copies.is_empty() {
        return String::new();
    }
    format!("; the old contents are here: {}, {LIMITS}", copies.join(", "))
}

/// Where the old contents of a run are that was cut
fn where_kept(root: &Path, run: &Path, journal: &Journal) -> String {
    let (kept, run) = (old_contents(root, run, journal).join(", "), paths::shown(root, run));
    let what = if journal.undoing { "was taken back only in part" } else { "was cut in the middle" };
    if kept.is_empty() {
        return format!(". That run {what}, and it has no old contents: delete {run}, and the runs before it can be taken back");
    }
    format!(". That run {what}, and its old contents are here: {kept}; copy what you need, and then delete {run}")
}
