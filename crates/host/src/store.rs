//! Changes files so that every step can be taken back, and keeps what is needed for that in `.tanda/undo` of the project.
use crate::disk::{self, trouble, Seal};
use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tanda_core::Error;

pub const FOLDER: &str = ".tanda/undo";
const RUNS: usize = 20;
const BYTES: u64 = 200 << 20;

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
    fn seal(&self) -> Seal {
        match self {
            Was::Missing => Seal::Missing,
            Was::Dir => Seal::Dir,
            Was::Kept { seal, .. } => seal.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Relative to the project when it is inside
    pub path: PathBuf,
    pub before: Was,
    pub after: Seal,
    /// Someone else changed the path after the change of this run before, and `before` has what they wrote
    #[serde(default)]
    foreign: bool,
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

/// The journal of one run. Its folder is made when the first change is written.
pub struct Run {
    root: PathBuf,
    folder: Option<(PathBuf, File)>,
    numbers: u32,
    journal: Journal,
    /// The program calls `save`, so it stays: each step waits for the disk, and a power cut does no more than a crash. Runs that write once
    /// and end do not pay for that.
    pub lasting: bool,
    /// Paths that somebody else changed after us, so that `undo` refuses them
    edited: HashSet<PathBuf>,
    /// What a program left and nobody could read when it had ended, by length and time
    unread: HashMap<PathBuf, Seal>,
    /// How many programs and libraries run now
    running: usize,
}

impl Run {
    pub fn new(root: &Path) -> Run {
        Run {
            root: root.into(),
            folder: None,
            numbers: 0,
            journal: Journal::default(),
            edited: HashSet::new(),
            unread: HashMap::new(),
            running: 0,
            lasting: false,
        }
    }

    fn open(&mut self) -> io::Result<PathBuf> {
        if let Some((folder, _)) = &self.folder {
            return Ok(folder.clone());
        }
        let all = self.root.join(FOLDER);
        fs::create_dir_all(&all)?;
        if !journal_in_place(&self.root) {
            return Err(io::Error::other("it is a link"));
        }
        let ignore = all.join(".gitignore");
        if disk::look(&ignore)?.is_none() {
            fs::write(&ignore, "*\n")?;
        }
        // Later ones have a larger number, also when the clock stands still or goes back.
        static LAST: Mutex<u64> = Mutex::new(0);
        let number = {
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            *last = disk::now().max(*last + 1);
            *last
        };
        let folder = all.join(format!("{number:020}-{}", std::process::id()));
        fs::create_dir(&folder)?;
        let lock = File::options().write(true).create_new(true).open(folder.join("lock"))?;
        lock.lock()?;
        self.folder = Some((folder.clone(), lock));
        Ok(folder)
    }

    fn save(&self) -> io::Result<()> {
        let Some((folder, _)) = &self.folder else { return Ok(()) };
        let temp = folder.join("journal.tmp");
        fs::write(&temp, serde_json::to_vec(&self.journal)?)?;
        if self.lasting {
            disk::settle(&temp)?;
        }
        fs::rename(temp, folder.join("journal.json"))?;
        if self.lasting {
            // The folder itself, and the names of those above it, which may be new
            folder.ancestors().take_while(|above| above.starts_with(&self.root)).for_each(disk::settle_folder);
        }
        Ok(())
    }

    /// The changes themselves are on the disk before the journal says that they are complete.
    fn settle(&self) {
        let mut folders = BTreeSet::new();
        for entry in &self.journal.entries {
            let path = self.root.join(&entry.path);
            if entry.after.is_file() {
                let _ = disk::settle(&path); // a started program may have taken it away since
            }
            folders.extend(path.parent().map(PathBuf::from));
        }
        folders.iter().for_each(|folder| disk::settle_folder(folder));
    }

    /// Does all of it. After an error everything is as before, and the message says so when that was not possible.
    pub fn apply(&mut self, work: &Work) -> Result<Vec<Entry>, Error> {
        let mut entries = vec![];
        let Err((path, e)) = self.try_apply(work, &mut entries) else { return Ok(entries) };
        for put in &work.put {
            let _ = fs::remove_file(&put.temp); // most of them are gone, and the rest is only garbage
        }
        let mut msg = failure("change", &paths::shown(&self.root, &path), &e).msg;
        let left = self.revert(&entries);
        if !left.is_empty() {
            msg.push_str(&format!("; and it was not possible to take back {}", left.join(", ")));
        }
        Err(Error::new("R010", msg))
    }

    /// `entries` gets what may have to be reverted, before anything visible happens.
    fn try_apply(&mut self, work: &Work, entries: &mut Vec<Entry>) -> Result<(), (PathBuf, io::Error)> {
        let at = |path: &Path| {
            let path = path.to_path_buf();
            move |e: io::Error| (path, e)
        };
        let journal = self.root.join(FOLDER);
        let folder = self.open().map_err(at(&journal))?;
        let (root, mut number) = (self.root.clone(), self.numbers);
        let entry =
            |path: &Path, before, after| Entry { path: path.strip_prefix(&root).unwrap_or(path).into(), before, after, foreign: false };
        let mut keep = |seal: &Seal| {
            number += 1;
            (Was::Kept { number, seal: seal.clone() }, folder.join(number.to_string()))
        };
        let (mut plan, mut takes, mut puts) = (vec![], vec![], vec![]);
        for (path, seal) in &work.take {
            let (before, kept) = keep(seal);
            plan.push(entry(path, before, Seal::Missing));
            takes.push((path, kept));
        }
        plan.extend(work.make.iter().map(|path| entry(path, Was::Missing, Seal::Dir)));
        plan.extend(work.drop.iter().map(|path| entry(path, Was::Dir, Seal::Missing)));
        for put in &work.put {
            let before = if put.old.is_file() {
                let (before, kept) = keep(&put.old);
                puts.push((&put.path, kept));
                before
            } else {
                Was::Missing
            };
            plan.push(entry(&put.path, before, put.after.clone()));
        }
        self.numbers = number;
        // The backups of files that are replaced come first: they change nothing that anyone sees.
        for (path, kept) in puts {
            trouble::step().and_then(|_| disk::link_or_copy(path, &kept)).map_err(at(path))?;
            if self.lasting {
                let _ = disk::settle(&kept); // undo notices a damaged copy
            }
        }
        let (known, mut seen) = (self.known(), HashSet::new());
        // A path can come twice, a file that goes and then a folder, and only the first one begins with what was there.
        for entry in plan.iter_mut().filter(|e| seen.insert(e.path.clone())) {
            let before = entry.before.seal();
            let ours = |seal: &Seal| {
                let read = !matches!(before, Seal::File { hash: None, .. });
                (read && seal.agrees(&before))
                    || seal.holds(&root.join(&entry.path)).unwrap_or(false)
                    || self.unread.get(&entry.path).is_some_and(|then| same(then, &before))
            };
            // While a program runs it may have been that one, which is looked at when it has ended.
            let other = self.running == 0 && known.get(&entry.path).is_some_and(|seal| !ours(seal));
            entry.foreign = self.edited.remove(&entry.path) || other;
            self.unread.remove(&entry.path);
        }
        self.journal.later.retain(|(path, _)| !plan.iter().any(|e| e.path == *path));
        self.journal.entries.extend(plan.iter().cloned());
        *entries = plan;
        trouble::step().and_then(|_| self.save()).map_err(at(&journal))?;

        for (path, kept) in takes {
            trouble::step().and_then(|_| disk::move_to(path, &kept)).map_err(at(path))?;
        }
        for path in &work.make {
            trouble::step().and_then(|_| fs::create_dir(path)).map_err(at(path))?;
        }
        for path in &work.drop {
            trouble::step().and_then(|_| fs::remove_dir(path)).map_err(at(path))?;
        }
        for put in &work.put {
            let free = || match put.old.is_file() || disk::look(&put.path)?.is_none() {
                true => Ok(()),
                false => Err(io::ErrorKind::AlreadyExists.into()),
            };
            trouble::step().and_then(|_| free()).and_then(|_| fs::rename(&put.temp, &put.path)).map_err(at(&put.path))?;
        }
        Ok(())
    }

    /// Takes back these entries, which are the last ones, where the files are still as we left them. Gives the others.
    pub fn revert(&mut self, entries: &[Entry]) -> Vec<String> {
        let Some((folder, _)) = &self.folder else { return vec![] };
        let known = self.known();
        let (states, changed) = compare(&self.root, entries, &HashMap::new());
        let mut left: Vec<String> = changed.iter().map(|path| format!("{} (changed since)", paths::shown(&self.root, path))).collect();
        let failed = restore(folder, &states);
        left.extend(failed.iter().map(|(path, why)| format!("{} ({why})", paths::shown(&self.root, path))));
        self.journal.entries.truncate(self.journal.entries.len() - entries.len());
        if self.journal.entries.is_empty() && left.is_empty() {
            self.discard();
        } else {
            let stays: HashSet<&PathBuf> = changed.iter().chain(failed.iter().map(|(path, _)| path)).collect();
            self.went_back(entries, &known, |path| stays.contains(path));
            if let Err(e) = self.save() {
                left.push(format!("{FOLDER} ({e})"));
            }
        }
        left
    }

    fn discard(&mut self) {
        if let Some((folder, lock)) = self.folder.take() {
            let _ = lock.unlock(); // closing it does the same, unless a program is being started in this moment
            drop(lock);
            let _ = forget(&folder); // only our own copies: what stays is removed with the old runs
        }
        self.journal = Journal::default();
        (self.edited, self.unread) = (HashSet::new(), HashMap::new());
    }

    /// What is at each path as far as the run knows: what it left, or a program of its own after it.
    fn known(&self) -> HashMap<PathBuf, Seal> {
        let last = self.journal.entries.iter().map(|e| (e.path.clone(), e.after.clone()));
        last.chain(self.journal.later.iter().cloned()).collect()
    }

    /// After these last entries were taken back, for the paths that an earlier one changed too. What is there now was not looked at again:
    /// somebody else may have changed it.
    fn went_back(&mut self, entries: &[Entry], known: &HashMap<PathBuf, Seal>, stays: impl Fn(&PathBuf) -> bool) {
        let earlier: HashMap<PathBuf, Seal> = self.journal.entries.iter().map(|e| (e.path.clone(), e.after.clone())).collect();
        let mut seen = HashSet::new();
        for entry in entries.iter().filter(|e| seen.insert(&e.path)) {
            let path = &entry.path;
            self.journal.later.retain(|(p, _)| p != path);
            let Some(after) = earlier.get(path) else {
                self.edited.remove(path);
                self.unread.remove(path);
                continue;
            };
            let full = self.root.join(path);
            let stays = stays(&full);
            let want = if stays { known.get(path).cloned() } else { Some(entry.before.seal()) };
            // Read again, because a file that went back has another time.
            let now = Seal::of(&full, true).ok().filter(|now| want.is_some_and(|want| want.agrees(now)) && (stays || !entry.foreign));
            let Some(now) = now else {
                if self.running == 0 || (!stays && entry.foreign) {
                    self.edited.insert(path.clone());
                }
                continue;
            };
            self.edited.remove(path);
            if !same(after, &now) {
                self.journal.later.push((path.clone(), now));
            }
        }
    }

    /// Right before a program or a library is started. What is not as the run knows it now was not done by that one, so it is not taken for
    /// its work later. Gives all paths that somebody else changed. While another one runs, nobody can tell, and it gives nothing.
    pub fn look_before(&mut self) -> Option<Vec<PathBuf>> {
        self.running += 1;
        if self.running > 1 {
            return None;
        }
        for (path, seal) in self.known() {
            let full = self.root.join(&path);
            let now = Seal::of(&full, false);
            if now.as_ref().is_ok_and(|now| same(now, &seal)) {
                self.edited.remove(&path);
                continue;
            }
            let hashed = Seal::of(&full, true);
            let left = self.unread.get(&path).zip(now.ok()).is_some_and(|(then, now)| same(then, &now));
            match hashed {
                Ok(now) if left || now.agrees(&seal) => {
                    self.edited.remove(&path);
                    self.unread.remove(&path);
                    self.journal.later.retain(|(p, _)| *p != path);
                    self.journal.later.push((path, now)); // with the time that it has now
                }
                Err(_) if left => {}
                _ => drop(self.edited.insert(path)),
            }
        }
        Some(self.edited.iter().map(|path| self.root.join(path)).collect())
    }

    /// A program or library has ended: what it did to files of ours belongs to this run too.
    pub fn look_again(&mut self) {
        self.running = self.running.saturating_sub(1);
        let mut later = vec![];
        self.unread.clear();
        let known = self.known();
        for (path, seal) in known.into_iter().filter(|(path, _)| !self.edited.contains(path)) {
            let full = self.root.join(&path);
            // A file that cannot be read keeps its old seal, and then undo refuses it.
            let Ok(now) = Seal::of(&full, false) else { continue };
            // One that looks as before keeps it too: should its contents be others, they are not of a program, and undo sees that.
            if same(&now, &seal) {
                later.push((path, seal));
                continue;
            }
            match Seal::of(&full, true) {
                Ok(now) => later.push((path, now)),
                Err(_) => drop(self.unread.insert(path, now)),
            }
        }
        let left: HashMap<&PathBuf, &Seal> = self.journal.entries.iter().map(|e| (&e.path, &e.after)).collect();
        later.retain(|(path, now)| left.get(path) != Some(&now));
        self.journal.later = later;
    }

    /// The run ended well. Gives a note when `undo` will not be able to take it back.
    pub fn finish(&mut self) -> Option<String> {
        let (folder, lock) = self.folder.as_ref()?;
        let folder = folder.clone();
        let bytes = self.journal.entries.iter().map(|e| if let Was::Kept { seal, .. } = &e.before { seal.len() } else { 0 }).sum();
        self.journal.bytes = Some(bytes);
        let fits = bytes <= BYTES;
        if !fits {
            self.journal = Journal { dropped: true, bytes: Some(0), ..Default::default() };
        }
        if self.lasting {
            self.settle();
        }
        let saved = self.save();
        if !fits && saved.is_ok() {
            for number in 1..=self.numbers {
                let _ = disk::remove(&folder.join(number.to_string())); // what stays goes with the old runs
            }
        }
        let _ = lock.unlock(); // as in discard
        *self = Run { lasting: self.lasting, running: self.running, ..Run::new(&self.root) };
        match saved.and_then(|_| prune(&self.root)) {
            Err(e) => Some(format!("note: {FOLDER} could not be completed: {e}")),
            Ok(()) => (!fits).then(|| "note: these changes measure more than 200 MB, and undo cannot take them back".into()),
        }
    }
}

/// By length and time, without reading
fn same(a: &Seal, b: &Seal) -> bool {
    match (a, b) {
        (Seal::File { len: a, time: x, .. }, Seal::File { len: b, time: y, .. }) => (a, x) == (b, y),
        _ => a == b,
    }
}

pub fn failure(what: &str, path: &str, e: &io::Error) -> Error {
    let why = match e.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        io::ErrorKind::NotFound => "no such file or folder".into(),
        io::ErrorKind::AlreadyExists => "something else is there now".into(),
        io::ErrorKind::DirectoryNotEmpty => "the folder has files that were not there before".into(),
        _ => e.to_string(),
    };
    Error::new("R010", format!("cannot {what} {path}: {why}"))
}

fn journal_in_place(root: &Path) -> bool {
    [".tanda", FOLDER].iter().all(|f| matches!(disk::look(&root.join(f)), Ok(Some(m)) if m.is_dir()))
}

/// The runs that are kept, oldest first.
fn runs(root: &Path) -> io::Result<Vec<PathBuf>> {
    if !journal_in_place(root) {
        return Ok(vec![]);
    }
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
    let ours = |name: &str| name.split_once('-').is_some_and(|(a, b)| a.len() == 20 && digits(a) && digits(b));
    let mut out = vec![];
    for item in fs::read_dir(root.join(FOLDER))? {
        let item = item?;
        if item.file_type()?.is_dir() && item.file_name().to_str().is_some_and(ours) {
            out.push(item.path());
        }
    }
    out.sort();
    Ok(out)
}

/// Removes a run. Its journal goes first: without it, what is left after a crash is known to be garbage.
fn forget(run: &Path) -> io::Result<()> {
    match fs::remove_file(run.join("journal.json")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => fs::remove_dir_all(run),
    }
}

fn load(run: &Path) -> io::Result<Journal> {
    Ok(serde_json::from_slice(&fs::read(run.join("journal.json"))?)?)
}

/// Is the process that made this run still working on it?
fn in_use(run: &Path) -> bool {
    File::options().write(true).open(run.join("lock")).is_ok_and(|f| match f.try_lock() {
        // Closing it is not enough when a program is being started in this moment: until it runs, it has the file open too.
        Ok(()) => f.unlock().is_err(),
        Err(_) => true,
    })
}

/// Keeps the last runs that fit into the limits.
fn prune(root: &Path) -> io::Result<()> {
    let (mut count, mut bytes) = (0, 0);
    for run in runs(root)?.iter().rev() {
        if in_use(run) {
            continue;
        }
        let size: u64 = match load(run) {
            Ok(Journal { bytes: Some(bytes), .. }) => bytes,
            _ => fs::read_dir(run)?.filter_map(|f| f.ok()?.metadata().ok()).map(|m| m.len()).sum(),
        };
        (count, bytes) = (count + 1, bytes + size);
        if count > RUNS || bytes > BYTES {
            forget(run)?;
            bytes = BYTES + 1; // and everything older
        }
    }
    Ok(())
}

/// One path over all entries: what it was, and what is there now.
struct State {
    path: PathBuf,
    before: Was,
    now: Seal,
}

/// Compares each path with what the entries left there. Gives what to restore, and the paths that someone else has changed.
fn compare(root: &Path, entries: &[Entry], later: &HashMap<&Path, &Seal>) -> (Vec<State>, Vec<PathBuf>) {
    let mut paths: BTreeMap<&Path, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        paths.entry(&entry.path).or_default().push(entry);
    }
    let (mut states, mut changed) = (vec![], vec![]);
    for (path, entries) in paths {
        let full = root.join(path);
        let is = |seal: &Seal| seal.holds(&full).unwrap_or(false);
        let was = |entry: &Entry| match &entry.before {
            Was::Missing => is(&Seal::Missing),
            Was::Dir => is(&Seal::Dir),
            Was::Kept { seal, .. } => is(seal),
        };
        let last = later.get(path).copied().or(entries.last().map(|e| &e.after)).is_some_and(is);
        // Asked in this order, because two files can have the same length and time.
        if was(entries[0]) && !(last && matches!(entries[0].before, Was::Kept { .. })) {
            continue;
        }
        // States in between are there when the run was cut.
        let between = || !later.contains_key(path) && (entries.iter().any(|e| is(&e.after)) || entries.iter().skip(1).any(|e| was(e)));
        let ours = last || between();
        match Seal::of(&full, false) {
            Ok(now) if ours && disk::in_place(&full).unwrap_or(false) => {
                states.push(State { path: full, before: entries[0].before.clone(), now })
            }
            _ => changed.push(full),
        }
    }
    (states, changed)
}

/// Puts everything back, and gives what did not work.
fn restore(folder: &Path, states: &[State]) -> Vec<(PathBuf, String)> {
    let mut failed = vec![];
    let mut attempt = |path: &Path, done: io::Result<()>| {
        if let Err(e) = done {
            failed.push((path.to_path_buf(), e.to_string()));
        }
    };
    let kept = |s: &State| matches!(s.before, Was::Kept { .. });
    for s in states.iter().filter(|s| (s.now.is_file() || s.now == Seal::Other) && !kept(s)) {
        attempt(&s.path, disk::remove(&s.path));
    }
    // States are sorted by path: outer folders come first.
    for s in states.iter().rev().filter(|s| s.now == Seal::Dir) {
        match fs::remove_dir(&s.path) {
            // A program that was started has put something there, which stays.
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty && !kept(s) => {}
            done => attempt(&s.path, done),
        }
    }
    for s in states.iter().filter(|s| matches!(s.before, Was::Dir)) {
        attempt(&s.path, fs::create_dir(&s.path));
    }
    for s in states {
        if let Was::Kept { number, seal } = &s.before {
            attempt(&s.path, put_back(&folder.join(number.to_string()), seal, &s.path));
        }
    }
    failed
}

fn put_back(kept: &Path, seal: &Seal, path: &Path) -> io::Result<()> {
    if !seal.holds(kept)? {
        return Err(io::Error::other("the copy to restore it is damaged"));
    }
    match fs::rename(kept, path) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices && seal.is_file() => {
            let temp = disk::temp_for(path)?;
            disk::copy(kept, &temp)?;
            fs::rename(temp, path)?;
        }
        done => done?,
    }
    if matches!(seal, Seal::File { hash: Some(_), .. }) {
        let _ = disk::touch(path); // a file of another user stays with its old time
    }
    Ok(())
}

/// A file that undo changes: where its contents are now, and those that come back.
pub struct Undone {
    pub path: PathBuf,
    pub now: Option<PathBuf>,
    pub back: Option<PathBuf>,
}

/// Takes back the last run that wrote, or nothing. `look` sees the files before anything happens.
pub fn undo<T>(root: &Path, look: impl FnOnce(&[Undone]) -> T) -> Result<T, Error> {
    let fail = |msg: String| Err(Error::new("R010", msg));
    let broken = |e: io::Error| failure("read", FOLDER, &e);
    let mut found = runs(root).map_err(broken)?;
    let (run, journal) = loop {
        let Some(run) = found.pop() else { return fail("there is no run to take back".into()) };
        if in_use(&run) {
            return fail("a program is still running in this project".into());
        }
        match load(&run) {
            Ok(journal) => break (run, journal),
            // It was cut before it changed anything.
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::remove_dir_all(&run).map_err(broken)?,
            Err(e) => return Err(broken(e)),
        }
    };
    if journal.dropped {
        return fail("the last run changed more than 200 MB, and that is not kept".into());
    }
    // The journal is a file like any other, and could have come with a project from somewhere: it must not lead out of it.
    let plain = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_)));
    if let Some(entry) = journal.entries.iter().find(|e| !plain(&e.path) || paths::is_journal(root, &root.join(&e.path))) {
        return fail(format!("the last run also changed {}, outside of the project, and undo does not go there", entry.path.display()));
    }
    let later = journal.later.iter().map(|(p, s)| (p.as_path(), s)).collect();
    let (states, changed) = compare(root, &journal.entries, &later);
    let list = |paths: Vec<&Path>| paths.iter().take(10).map(|p| paths::shown(root, &root.join(p))).collect::<Vec<_>>().join(", ");
    let mut why = vec![];
    if !changed.is_empty() {
        why.push(format!("this changed after the run: {}", list(changed.iter().map(PathBuf::as_path).collect())));
    }
    // Going back behind a change by hand would lose it, and only this run has what it was.
    let foreign: Vec<&Entry> = journal.entries.iter().filter(|e| e.foreign).collect();
    if !foreign.is_empty() {
        let mut names: Vec<&Path> = foreign.iter().map(|e| e.path.as_path()).collect();
        names.sort();
        names.dedup();
        why.push(format!("somebody else changed this during the run, and then the run changed it again: {}", list(names)));
    }
    if !why.is_empty() {
        let copy = |e: &&Entry| match e.before {
            Was::Kept { number, .. } => {
                Some(format!("{} ({})", paths::shown(root, &run.join(number.to_string())), paths::shown(root, &root.join(&e.path))))
            }
            _ => None,
        };
        let copies: Vec<String> = foreign.iter().filter_map(copy).collect();
        let kept = if copies.is_empty() {
            String::new()
        } else {
            format!(
                "; what they wrote is here: {}, until 20 more runs have written or the runs measure more than 200 MB together",
                copies.join(", ")
            )
        };
        return fail(format!("nothing was taken back, because {}{kept}", why.join(", and ")));
    }
    let damaged =
        |s: &&State| matches!(&s.before, Was::Kept { number, seal } if !seal.holds(&run.join(number.to_string())).unwrap_or(false));
    if let Some(s) = states.iter().find(damaged) {
        return fail(format!("nothing was taken back, because the copy of {} is damaged", paths::shown(root, &s.path)));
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
    let failed = restore(&run, &states);
    if !failed.is_empty() {
        let list: Vec<String> = failed.iter().map(|(p, why)| format!("{}: {why}", paths::shown(root, p))).collect();
        return fail(format!("some files were not taken back, and undo can be run again: {}", list.join("; ")));
    }
    forget(&run).map_err(broken)?;
    Ok(seen)
}
