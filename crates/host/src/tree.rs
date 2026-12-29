//! The files as the program sees them: what is on the disk, and on top of it what the program changed and is not written yet.
use crate::disk::{self, Seal};
use crate::paths::{self, key, Seen};
use crate::store::{clean, failure, Entry, Lock, Put, Run, Work, GARBAGE};
use crate::text;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tanda_core::{Change, Error};

pub type Bytes = Arc<Vec<u8>>;
/// Says if the run may go on. Whoever has to wait asks this again and again.
pub type Going<'a> = &'a dyn Fn() -> Result<(), Error>;

/// Files larger than this are not read only to count their lines.
const COUNTED: u64 = 1 << 20;
/// So many files are remembered to notice when someone else changes them. With more, those without a pending change are forgotten.
const SEEN: usize = 100_000;
/// So many files changed by the parts before a `save` are named at the end.
const NAMED: usize = 10_000;
/// So many files that others changed are named in the note about them.
const OUTSIDE: usize = 10;

#[derive(Debug, Clone)]
pub enum Data {
    Memory(Bytes),
    /// The contents of this file, as they were when it was moved or copied
    Disk(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Contents {
    pub data: Data,
    /// The file on the disk that this one was before, or was copied from. Its rights are kept.
    from: Option<PathBuf>,
    moved: bool,
    pub time: u64,
    pub len: u64,
}

#[derive(Debug, Clone)]
enum What {
    Gone,
    Dir,
    File(Contents),
}

#[derive(Debug, Clone)]
struct Node {
    path: PathBuf,
    what: What,
}

impl Node {
    /// The file on the disk that has its contents
    fn source(&self) -> Option<&PathBuf> {
        match &self.what {
            What::File(Contents { data: Data::Disk(source), .. }) => Some(source),
            _ => None,
        }
    }
    /// The file that it was before
    fn moved_from(&self) -> Option<&PathBuf> {
        match &self.what {
            What::File(file) if file.moved => file.from.as_ref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Found {
    Missing,
    Dir,
    File(Contents),
    Link,
    /// Neither file nor folder, such as a pipe
    Other,
}

/// One file before and after a commit. None is a file that is not there.
#[derive(Debug, Clone)]
struct Raw {
    path: PathBuf,
    from: Option<PathBuf>,
    before: Option<Part>,
    after: Option<Part>,
}

#[derive(Debug, Clone)]
pub enum Part {
    Text(Bytes),
    /// Too large to count, a folder or a link
    Opaque,
}

/// The work without its new files, those files, and what to show
type Wish<'a> = (Work, Vec<(&'a Node, &'a Contents)>, Vec<Raw>);

enum Event {
    Set(PathBuf, Option<Node>),
    /// The changes were written for a program to see them.
    Flush {
        nodes: Nodes,
        base: HashMap<PathBuf, Seal>,
        entries: Vec<Entry>,
        raws: Vec<Raw>,
    },
}

/// What the program has put or removed, by the key of its path.
///
/// Nearly every question is about a path that has nothing of the program at it or above it. Comparing paths to find that out in a
/// sorted map costs much more than the answer is worth, so two cheaper things are asked first: how many names the paths have that
/// came in, because a path with another number is not here, and their keys alone.
#[derive(Default)]
struct Nodes {
    all: BTreeMap<PathBuf, Node>,
    keys: HashSet<PathBuf>,
    /// Bit n for a path of n names, and the last bit for all longer ones. A path that went away leaves its bit.
    depths: u128,
}

impl std::ops::Deref for Nodes {
    type Target = BTreeMap<PathBuf, Node>;
    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

impl Nodes {
    fn may_have(&self, depth: usize) -> bool {
        self.depths & (1 << depth.min(127)) != 0
    }
    fn has(&self, path: &Path, depth: usize) -> bool {
        self.may_have(depth) && self.keys.contains(&*key(path))
    }
    /// What is at this path.
    fn at(&self, path: &Path) -> Option<&Node> {
        match !self.all.is_empty() && self.has(path, path.components().count()) {
            true => self.all.get(&*key(path)),
            false => None,
        }
    }
    /// The closest folder above this path that has something, or with `itself` also the path.
    fn above<'a>(&self, path: &'a Path, itself: bool) -> Option<&'a Path> {
        if self.all.is_empty() {
            return None;
        }
        // Each step up has one name less.
        let depths = (0..=path.components().count()).rev();
        let mut steps = path.ancestors().zip(depths).skip(usize::from(!itself));
        steps.find(|(path, depth)| self.has(path, *depth)).map(|(path, _)| path)
    }
    fn insert(&mut self, at: PathBuf, node: Node) -> Option<Node> {
        if self.keys.insert(at.clone()) {
            self.depths |= 1 << at.components().count().min(127);
        }
        self.all.insert(at, node)
    }
    fn remove(&mut self, at: &Path) {
        self.all.remove(at);
        self.keys.remove(at);
    }
}

pub struct Tree {
    root: PathBuf,
    max: u64,
    nodes: Nodes,
    /// What the program has seen of the disk, to notice when someone else changes it
    base: HashMap<PathBuf, Seal>,
    /// Files on the disk that wait to be copied somewhere else
    used: HashSet<PathBuf>,
    history: Vec<Event>,
    /// What the program saw of files that somebody else changed since. A program that was started has nothing to do with it.
    stale: HashMap<PathBuf, Seal>,
    /// Savepoints below this one lie before the last `save`, which no rollback passes.
    floor: usize,
    /// What a `save` did not make final, because it is a test: see `save`
    held: Vec<Entry>,
    saved: Saved,
    /// The run was stopped, and nothing is written any more.
    closed: bool,
    outside: Outside,
    pub run: Run,
}

/// What is kept to say at the end that somebody else changed a file that the run had read.
#[derive(Default)]
struct Outside {
    /// Files that a search showed lines of. They are not in `base`, which decides what may be written.
    searched: HashMap<PathBuf, Seal>,
    /// Looked at again by a `save` or before a program. Only the end of the run looks at them once more.
    checked: HashSet<PathBuf>,
    /// Written by the run before a `save`, so what is there now is not what it read.
    own: HashSet<PathBuf>,
    /// The changed ones, and whether that was said
    changed: BTreeMap<PathBuf, bool>,
    /// The run wrote at least one file.
    wrote: bool,
}

/// Is this file still the one that was read? One that is the same file with the same time of its last change is not read again.
fn as_read(path: &Path, seal: &Seal) -> bool {
    seal.unmoved(path) || seal.holds(path).unwrap_or(true)
}

/// What the parts of a run did that ended with a `save`: one line per file, and no contents, so it stays small.
#[derive(Default)]
struct Saved {
    /// By the name that the file has now, or had when it is gone
    lines: BTreeMap<String, Line>,
    /// Some are missing, because there are too many files
    full: bool,
}

/// One file over all these parts
struct Line {
    /// Its name before the run. None for a new one.
    first: Option<String>,
    there: bool,
    /// Its contents were changed too.
    edited: bool,
    added: usize,
    removed: usize,
}

impl Line {
    fn new(first: Option<&str>) -> Line {
        Line { first: first.map(String::from), there: true, edited: false, added: 0, removed: 0 }
    }
    fn count(&mut self, added: usize, removed: usize) {
        self.added = self.added.saturating_add(added);
        self.removed = self.removed.saturating_add(removed);
    }
}

impl Saved {
    fn note(&self) -> Option<String> {
        self.full.then(|| format!("note: more than {NAMED} files changed, and the others are not listed"))
    }

    fn take(&mut self, name: &str) -> Line {
        match self.lines.get(name) {
            Some(line) if line.there => self.lines.remove(name).unwrap_or_else(|| Line::new(Some(name))),
            _ => Line::new(Some(name)),
        }
    }

    fn put(&mut self, name: &str, line: Line) {
        match self.lines.len() < NAMED || self.lines.contains_key(name) {
            true => drop(self.lines.insert(name.into(), line)),
            false => self.full = true,
        }
    }

    /// The file that had this name before the run is gone. When another one has the name now, it was edited.
    fn gone(&mut self, name: &str, was: Line) {
        let Some(line) = self.lines.get_mut(name).filter(|line| line.there) else {
            return self.put(name, Line { first: Some(name.into()), there: false, ..was });
        };
        line.count(was.added, was.removed);
        let other = line.first.replace(name.into());
        line.edited = true;
        if let Some(other) = other.filter(|other| other != name) {
            self.gone(&other, Line::new(None));
        }
    }

    /// A file is at this name now, where no other one is any more.
    fn arrives(&mut self, name: &str, line: Line) {
        let replaced = self.lines.remove(name);
        if line.first.as_deref() == Some(name) && !line.edited {
            return; // it is back
        }
        self.put(name, line);
        if let Some(replaced) = replaced {
            self.gone(name, replaced);
        }
    }

    /// The changes of one part. They happened at the same time, so first all files leave their old names.
    fn add(&mut self, new: Vec<Step>) {
        let mut arriving = vec![];
        for step in new {
            let Step { from, to, before, after, change } = step;
            let mut line = match (&from, before) {
                (Some(from), _) => self.take(from),
                (None, true) => self.take(&to),
                (None, false) => Line::new(None),
            };
            line.edited |= from.is_none() || change.added + change.removed > 0;
            line.count(change.added, change.removed);
            arriving.push((to, line, after));
        }
        for (_, line, _) in arriving.iter_mut().filter(|(_, _, after)| !after) {
            if let Some(first) = line.first.clone() {
                self.gone(&first, std::mem::replace(line, Line::new(None)));
            }
        }
        for (to, line, _) in arriving.into_iter().filter(|(_, _, after)| *after) {
            self.arrives(&to, line);
        }
    }

    fn list(&self) -> Vec<Change> {
        let change = |(name, line): (&String, &Line)| {
            let (kind, path) = match &line.first {
                None => ("create", name.clone()),
                Some(_) if !line.there => ("delete", name.clone()),
                Some(first) if first == name => ("edit", name.clone()),
                Some(first) => ("move", format!("{first} -> {name}")),
            };
            Change { path, kind, added: line.added, removed: line.removed, diff: String::new() }
        };
        self.lines.iter().map(change).collect()
    }
}

/// One line of a part that ended with a `save`
struct Step {
    from: Option<String>,
    to: String,
    before: bool,
    after: bool,
    change: Change,
}

impl Tree {
    pub fn new(root: &Path, max: u64) -> Tree {
        Tree {
            root: root.into(),
            max,
            nodes: Nodes::default(),
            base: HashMap::new(),
            used: HashSet::new(),
            history: vec![],
            stale: HashMap::new(),
            floor: 0,
            held: vec![],
            saved: Saved::default(),
            closed: false,
            outside: Outside::default(),
            run: Run::new(root),
        }
    }

    pub fn shown(&self, path: &Path) -> String {
        paths::shown(&self.root, path)
    }

    /// The path of what the program itself has put or removed there.
    pub fn held(&self, path: &Path) -> Option<PathBuf> {
        if self.nodes.is_empty() {
            return None;
        }
        self.nodes.at(path).map(|n| n.path.clone())
    }

    pub fn find(&self, path: &Path) -> Result<Found, Error> {
        self.find_seen(path, None)
    }

    /// As `find`, for a path that was just looked at: what was seen there is believed.
    pub fn find_seen(&self, path: &Path, seen: Seen) -> Result<Found, Error> {
        if !self.nodes.is_empty() {
            match self.nodes.at(path).map(|n| &n.what) {
                Some(What::Gone) => return Ok(Found::Missing),
                Some(What::Dir) => return Ok(Found::Dir),
                Some(What::File(file)) => return Ok(Found::File(file.clone())),
                None => {}
            }
            if self.nodes.above(path, false).is_some_and(|p| !self.still_there(p)) {
                return Ok(Found::Missing);
            }
        }
        let meta = seen.map_or_else(|| disk::look(path), disk::looked).map_err(|e| failure("read", &self.shown(path), &e))?;
        Ok(meta.map_or(Found::Missing, |meta| on_disk(path, &meta)))
    }

    /// For a path with a change: is it a folder, and the one that the disk has? What the disk has in a new one is something else,
    /// for example behind a link that was deleted.
    fn still_there(&self, path: &Path) -> bool {
        matches!(self.nodes.at(path), Some(Node { what: What::Dir, .. })) && matches!(self.base.get(&*key(path)), Some(Seal::Dir))
    }

    /// The disk has no folder where this path has one, so there is nothing of someone else to look for.
    fn under_no_folder(&self, path: &Path) -> bool {
        let above = self.nodes.above(path, false);
        above.and_then(|p| self.base.get(&*key(p))).is_some_and(|seal| !matches!(seal, Seal::Dir))
    }

    /// The contents, and what they were read from when that was the disk.
    pub fn load(&self, path: &Path, file: &Contents) -> Result<(Bytes, Option<(PathBuf, Seal)>), Error> {
        self.load_for(path, file, false)
    }

    /// With `change`, a file that is read from its own place also has to be one that may be written.
    fn load_for(&self, path: &Path, file: &Contents, change: bool) -> Result<(Bytes, Option<(PathBuf, Seal)>), Error> {
        match &file.data {
            Data::Memory(bytes) => Ok((bytes.clone(), None)),
            Data::Disk(source) => {
                let (bytes, seal) = read(source, &self.shown(path), self.max, change && key(source) == key(path))?;
                Ok((Arc::new(bytes), Some((source.clone(), seal))))
            }
        }
    }

    /// Remembers what a program has seen. Contents that wait to be written somewhere else have to stay as they were.
    pub fn saw(&mut self, source: PathBuf, seal: Seal) -> Result<(), Error> {
        let at = key(&source);
        if (self.used.contains(&*at) || self.nodes.at(&source).is_some()) && !self.base.get(&*at).is_none_or(|old| old.agrees(&seal)) {
            return Err(self.run.refused(&source));
        }
        self.stale.remove(&*at);
        let at = at.into_owned();
        let ours = self.outside.own.remove(&at);
        self.outside.checked.remove(&at);
        // Two reads of one file that do not agree: somebody changed it between them.
        if let Some(old) = self.base.insert(at.clone(), seal) {
            if !ours && old.is_file() && self.nodes.at(&source).is_none() && self.base.get(&at).is_some_and(|new| !old.agrees(new)) {
                self.outside.changed.entry(at).or_insert(false);
            }
        }
        if self.base.len() > SEEN {
            self.forget();
        }
        Ok(())
    }

    /// A search has shown lines of these files.
    pub fn searched(&mut self, files: Vec<(PathBuf, Seal)>) {
        for (path, seal) in files {
            let at = key(&path).into_owned();
            self.outside.checked.remove(&at);
            if self.outside.searched.len() < SEEN {
                self.outside.searched.insert(at, seal);
            }
        }
    }

    /// Looks again at what was read and is not written by the program itself. Without `all`, only at what no earlier look has seen, so
    /// that a program which saves again and again does not look at everything each time.
    fn look_again(&mut self, all: bool) {
        let outside = &mut self.outside;
        let read: Vec<(&PathBuf, &Seal)> = self
            .base
            .iter()
            .chain(&outside.searched)
            .filter(|(at, seal)| seal.is_file() && (all || !outside.checked.contains(*at)))
            .filter(|(at, _)| !self.nodes.contains_key(*at) && !outside.own.contains(*at))
            .collect();
        // One after the other: each is one look at the file, and several threads were slower on a busy computer.
        for (path, _) in read.iter().filter(|(path, seal)| !as_read(path, seal)) {
            outside.changed.entry((*path).clone()).or_insert(false);
        }
        if !all {
            outside.checked.extend(read.into_iter().map(|(path, _)| path.clone()));
        }
    }

    /// Names the files that somebody else changed after the run read them, each one once, and only for a run that wrote.
    pub fn changed_note(&mut self) -> Option<String> {
        if !self.outside.wrote && self.saved.lines.is_empty() {
            return None;
        }
        let new: Vec<PathBuf> = self.outside.changed.iter().filter(|(_, said)| !**said).map(|(path, _)| path.clone()).collect();
        if new.is_empty() {
            return None;
        }
        self.outside.changed.values_mut().for_each(|said| *said = true);
        // Where names are kept without their case, the disk says how the file is written.
        // For one that is gone, at least the project is taken off the front.
        let written = |path: &PathBuf| match cfg!(windows) {
            true => dunce::canonicalize(path)
                .unwrap_or_else(|_| path.strip_prefix(key(&self.root)).map_or_else(|_| path.clone(), |rest| self.root.join(rest))),
            false => path.clone(),
        };
        let mut names = new.iter().take(OUTSIDE).map(|path| self.shown(&written(path))).collect::<Vec<_>>().join(", ");
        if new.len() > OUTSIDE {
            names.push_str(&format!(" and {} more", new.len() - OUTSIDE));
        }
        Some(format!(
            "note: changed by someone else during the run, after it was read: {names}; what was written may come from the old contents"
        ))
    }

    /// The bytes of a file that is about to change, or None when there is none.
    pub fn old(&mut self, path: &Path) -> Result<Option<Bytes>, Error> {
        let found = self.find(path)?;
        self.old_of(path, found)
    }

    /// As `old`, for who has asked `find` already.
    pub fn old_of(&mut self, path: &Path, found: Found) -> Result<Option<Bytes>, Error> {
        let file = match found {
            Found::Missing => return Ok(None),
            Found::File(file) => file,
            Found::Dir => return Err(Error::new("R010", format!("{} is a folder", self.shown(path)))),
            Found::Link | Found::Other => return Err(Error::new("R010", format!("{} is not a file", self.shown(path)))),
        };
        // A file that may not be written is refused now and not at the end, so that a program does not work for nothing.
        let (bytes, from_disk) = self.load_for(path, &file, true)?;
        if let Some((source, seal)) = from_disk {
            if key(&source) == key(path) {
                if !self.base.get(&*key(path)).is_none_or(|old| old.agrees(&seal)) {
                    // The program knows it now. Its next change begins with what is there.
                    self.base.remove(&*key(path));
                    self.stale.remove(&*key(path));
                    return Err(self.run.refused(path));
                }
                self.outside.checked.remove(&*key(path));
                self.base.insert(key(path).into_owned(), seal);
            } else {
                self.saw(source, seal)?;
            }
        }
        Ok(Some(bytes))
    }

    /// Notes what the disk has there before the first change.
    fn mark(&mut self, path: &Path) -> Result<(), Error> {
        let at = key(path);
        if !self.base.contains_key(&*at) {
            let seal = if self.under_no_folder(path) { Ok(Seal::Missing) } else { Seal::of(path, false) };
            self.base.insert(at.into_owned(), seal.map_err(|e| failure("read", &self.shown(path), &e))?);
        }
        Ok(())
    }

    fn set(&mut self, path: &Path, what: What) -> Result<(), Error> {
        self.mark(path)?;
        let at = key(path).into_owned();
        let old = self.nodes.insert(at.clone(), Node { path: path.into(), what });
        self.history.push(Event::Set(at, old));
        Ok(())
    }

    /// Makes the folders above a path that are not there.
    fn make_parents(&mut self, path: &Path) -> Result<(), Error> {
        let mut missing = vec![];
        for folder in path.ancestors().skip(1) {
            match self.find(folder)? {
                Found::Dir => break,
                Found::Missing => missing.push(folder.to_path_buf()),
                _ => return Err(Error::new("R010", format!("{} is a file and not a folder", self.shown(folder)))),
            }
        }
        missing.iter().rev().try_for_each(|folder| self.set(folder, What::Dir))
    }

    /// Creates a file or replaces what it has. The caller has made sure with `old` that it may.
    pub fn write(&mut self, path: &Path, bytes: Bytes) -> Result<(), Error> {
        let found = self.find(path)?;
        self.write_over(path, bytes, found)
    }

    /// As `write`, for who has asked `find` already.
    pub fn write_over(&mut self, path: &Path, bytes: Bytes, found: Found) -> Result<(), Error> {
        // Where the disk has a file, it has its folders. A file that only the program has put there says nothing about the disk now.
        if !matches!(found, Found::File(_)) || self.nodes.at(path).is_some() {
            self.make_parents(path)?;
        }
        let (from, moved) = match found {
            Found::File(file) => (file.from, file.moved),
            _ => (None, false),
        };
        let len = bytes.len() as u64;
        self.set(path, What::File(Contents { data: Data::Memory(bytes), from, moved, time: disk::now(), len }))
    }

    pub fn copy(&mut self, from: &Path, to: &Path) -> Result<(), Error> {
        let mut file = match self.find(from)? {
            Found::File(file) => file,
            Found::Missing => return Err(self.missing(from)),
            _ => return Err(Error::new("R010", format!("{} is not a file, and copy takes only files", self.shown(from)))),
        };
        if key(from) == key(to) {
            return Err(Error::new("R010", format!("{} cannot be copied onto itself", self.shown(from))));
        }
        match self.find(to)? {
            Found::Missing => {}
            Found::File(_) => drop(self.old(to)?),
            _ => return Err(Error::new("R010", format!("{} is there and is not a file", self.shown(to)))),
        }
        if let Data::Disk(source) = &file.data {
            let source = source.clone();
            self.mark(&source)?;
            self.used.insert(key(&source).into_owned());
            file.from = file.from.or(Some(source));
        }
        self.make_parents(to)?;
        file.moved = false;
        file.time = disk::now();
        self.set(to, What::File(file))
    }

    /// Deletes a file, a link or an empty folder.
    pub fn remove(&mut self, path: &Path) -> Result<(), Error> {
        match self.find(path)? {
            Found::Missing => return Err(self.missing(path)),
            Found::Dir if !self.list(path)?.is_empty() => {
                return Err(Error::new(
                    "R010",
                    format!("the folder {} is not empty: remove_all deletes it with everything in it", self.shown(path)),
                ));
            }
            _ => {}
        }
        self.set(path, What::Gone)
    }

    /// Deletes a folder with everything in it. Links are deleted, and not what they lead to.
    pub fn remove_all(&mut self, path: &Path) -> Result<usize, Error> {
        if matches!(self.find(path)?, Found::Missing) {
            return Err(self.missing(path));
        }
        let mut count = 0;
        for (path, found) in self.everything(path)?.into_iter().rev() {
            count += usize::from(!matches!(found, Found::Dir));
            self.set(&path, What::Gone)?;
        }
        Ok(count)
    }

    pub fn rename(&mut self, from: &Path, to: &Path) -> Result<(), Error> {
        let fail = |msg: String| Err(Error::new("R010", msg));
        let (a, b) = (self.shown(from), self.shown(to));
        if matches!(self.find(from)?, Found::Missing) {
            return Err(self.missing(from));
        }
        if key(from) == key(to) {
            let hint = match a != b && a.to_lowercase() == b.to_lowercase() {
                true => format!(" here: to change only the case, rename it to another name, call save(), and rename that to {b}"),
                false => String::new(),
            };
            return fail(format!("{a} and {b} are the same file{hint}"));
        }
        if key(to).starts_with(key(from)) {
            return fail(format!("{a} cannot be moved into itself"));
        }
        if !matches!(self.find(to)?, Found::Missing) {
            return fail(format!("{b} exists already, and rename does not replace it"));
        }
        let all = self.everything(from)?;
        if let Some((link, _)) = all.iter().find(|(_, f)| matches!(f, Found::Link | Found::Other)) {
            return fail(format!("{} is a link or a device, and those cannot be moved: use exec for this", self.shown(link)));
        }
        self.make_parents(to)?;
        let mut old = vec![];
        // The files whose old contents are at another place already
        let mut moved = None;
        for (path, found) in all {
            let target = match path.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.to_path_buf(),
            };
            let what = match found {
                Found::File(mut file) => {
                    self.mark(&path)?;
                    let at = key(&path);
                    let mut first = || {
                        let all =
                            || self.nodes.values().filter_map(Node::moved_from).map(|from| key(from).into_owned()).collect::<HashSet<_>>();
                        self.nodes.at(&path).is_none() || !moved.get_or_insert_with(all).contains(&*at)
                    };
                    if file.from.is_none() && self.base.get(&*at).is_some_and(Seal::is_file) && first() {
                        (file.from, file.moved) = (Some(path.clone()), true);
                    }
                    What::File(file)
                }
                _ => What::Dir,
            };
            self.set(&target, what)?;
            old.push(path);
        }
        old.iter().rev().try_for_each(|path| self.set(path, What::Gone))
    }

    /// A path with all that is in it, outer folders first.
    fn everything(&self, path: &Path) -> Result<Vec<(PathBuf, Found)>, Error> {
        let mut out = vec![(path.to_path_buf(), self.find(path)?)];
        let mut at = 0;
        while at < out.len() {
            if matches!(out[at].1, Found::Dir) {
                let folder = out[at].0.clone();
                for (name, found) in self.list(&folder)? {
                    if name.to_str().is_none() {
                        return Err(Error::new("R010", format!("{} has a name that is not valid text", self.shown(&folder.join(name)))));
                    }
                    out.push((folder.join(name), found));
                }
            }
            at += 1;
        }
        Ok(out)
    }

    /// What is in a folder, in no order.
    pub fn list(&self, folder: &Path) -> Result<Vec<(OsString, Found)>, Error> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        let at = key(folder).into_owned();
        for (path, node) in self.nodes.range(at.clone()..).take_while(|(p, _)| p.starts_with(&at)) {
            if path.parent() == Some(&at) {
                seen.insert(path.clone());
                let name = node.path.file_name().unwrap_or_default().to_os_string();
                match &node.what {
                    What::Gone => {}
                    What::Dir => out.push((name, Found::Dir)),
                    What::File(file) => out.push((name, Found::File(file.clone()))),
                }
            }
        }
        let new = self.nodes.above(folder, true).is_some_and(|p| !self.still_there(p));
        if new {
            return Ok(out);
        }
        let io = |e: std::io::Error| failure("read", &self.shown(folder), &e);
        for item in fs::read_dir(folder).map_err(io)? {
            let item = item.map_err(io)?;
            let path = item.path();
            if !seen.is_empty() && seen.contains(&*key(&path)) {
                continue;
            }
            match item.metadata() {
                Ok(meta) => out.push((item.file_name(), on_disk(&path, &meta))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // deleted in this moment
                Err(e) => return Err(io(e)),
            }
        }
        Ok(out)
    }

    /// `no file "src/man.rs", did you mean "src/main.rs"?`
    pub fn missing(&self, path: &Path) -> Error {
        let mut msg = format!("there is no {:?}", self.shown(path));
        if let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
            let names: Vec<String> = self.list(folder).unwrap_or_default().into_iter().filter_map(|(n, _)| n.into_string().ok()).collect();
            if let Some(close) = tanda_core::closest(name, names.iter().map(String::as_str)) {
                msg.push_str(&format!(", did you mean {:?}?", self.shown(&folder.join(close))));
            }
        }
        Error::new("R010", msg)
    }

    pub fn savepoint(&self) -> usize {
        self.floor + self.history.len()
    }

    /// Goes back to a savepoint, or only to the last `save` when that came after it.
    pub fn rollback(&mut self, savepoint: usize) -> Result<(), Error> {
        let (mut left, mut lock, mut alone) = (vec![], None, true);
        while self.savepoint() > savepoint {
            match self.history.pop() {
                Some(Event::Set(at, Some(node))) => drop(self.nodes.insert(at, node)),
                Some(Event::Set(at, None)) => self.nodes.remove(&at),
                Some(Event::Flush { nodes, base, entries, .. }) => {
                    (self.nodes, self.base) = (nodes, base);
                    if lock.is_none() && alone {
                        lock = Lock::soon(&self.root);
                        alone = lock.is_some();
                    }
                    left.extend(self.run.revert(&entries));
                    self.renew();
                }
                None => break,
            }
        }
        if !self.used.is_empty() {
            self.used = self.nodes.values().filter_map(Node::source).map(|p| key(p).into_owned()).collect();
        }
        not_taken_back(&self.run, left, alone)
    }

    /// Takes back everything, also what a `save` in a test only marked.
    pub fn take_back(&mut self) -> Result<(), Error> {
        let done = self.rollback(0);
        let held = std::mem::take(&mut self.held);
        if held.is_empty() {
            return done;
        }
        let lock = Lock::soon(&self.root);
        let left = self.run.revert(&held);
        done.and(not_taken_back(&self.run, left, lock.is_some()))
    }

    /// The same, and from here on nothing is written.
    pub fn close(&mut self) -> Result<(), Error> {
        self.closed = true;
        let done = self.take_back();
        self.run.remember();
        done
    }

    /// Makes final what the program changed so far: no later error takes it back, and for `undo` it is a run of its own. After an
    /// error nothing was written, and the changes are still pending, except when another program changed something: then all of them are
    /// dropped, because what the program knew when it made them is no longer true. So are those that were written and that the disk could
    /// not keep, or that could not be taken back. With `hold`, for a plan and for a test, nothing is written: only an error does not go
    /// back further than this. Gives a note, as `commit`.
    pub fn save(&mut self, hold: bool, going: Going) -> Result<Option<String>, Error> {
        if hold {
            self.floor = self.savepoint();
            for event in self.history.drain(..) {
                if let Event::Flush { entries, .. } = event {
                    self.held.extend(entries);
                }
            }
            return Ok(None);
        }
        self.run.lasting = true;
        let before = self.history.len();
        let lock = match self.write_all(true, going) {
            Ok(lock) => lock,
            Err(e) => {
                return Err(self.maybe_drop(e));
            }
        };
        if let Err(e) = self.run.settle() {
            drop(lock);
            return Err(self.drop_changes(&[], &e.msg)); // the disk may say it only once, so nothing of it stays for the next `save`
        }
        self.floor = self.savepoint();
        let written = self.history.len() > before;
        let mut raws = vec![];
        for (i, event) in self.history.drain(..).enumerate() {
            let Event::Flush { base, entries, raws: more, .. } = event else { continue };
            raws.extend(more);
            if written && i >= before {
                // Files that the program knows are still protected from being overwritten after someone else changed them.
                self.base = base;
                for entry in entries {
                    let at = key(&self.root.join(&entry.path)).into_owned();
                    self.outside.own.insert(at.clone());
                    match entry.after.is_file() {
                        true => drop(self.base.insert(at, entry.after)),
                        false => drop(self.base.remove(&at)),
                    }
                }
            }
        }
        self.nodes = Nodes::default();
        self.used.clear();
        self.stale.clear();
        self.base.retain(|_, seal| seal.is_file());
        if self.base.len() > SEEN {
            self.forget();
        }
        self.note_saved(raws);
        Ok(self.run.finish().or(self.saved.note()))
    }

    /// What keeps the pending changes from being written because another program did something there. What cannot be read is no such case:
    /// it may only be busy.
    fn changed_by_others(&self) -> Vec<PathBuf> {
        let mut out = vec![];
        let seen = |path: &Path| self.base.get(&*key(path)).unwrap_or(&Seal::Missing);
        let differs = |path: &Path| {
            let same = |path| Ok::<_, std::io::Error>(seen(path).holds(path)? && disk::in_place(path)?);
            !self.under_no_folder(path) && !same(path).unwrap_or(true)
        };
        for (_, node) in self.nodes.iter().filter(|(at, node)| !self.is_same(at, node)) {
            out.extend(std::iter::once(&node.path).chain(node.source()).filter(|path| differs(path)).cloned());
            // The folder that it goes into is gone.
            if let (false, Some(folder)) = (matches!(node.what, What::Gone), node.path.parent()) {
                if self.nodes.at(folder).is_none() && !folder.is_dir() {
                    out.push(folder.into());
                }
            }
            // The folder that goes away has something new.
            if !matches!(node.what, What::Dir) && matches!(seen(&node.path), Seal::Dir) {
                let new = |item: std::io::Result<fs::DirEntry>| item.is_ok_and(|item| self.nodes.at(&item.path()).is_none());
                if fs::read_dir(&node.path).is_ok_and(|mut items| items.any(new)) {
                    out.push(node.path.clone());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// After an error of writing: when another program changed something, all is dropped and the error says so.
    fn maybe_drop(&mut self, e: Error) -> Error {
        let others = if e.code == "R010" { self.changed_by_others() } else { vec![] };
        match others.is_empty() {
            true => e,
            // Then it is our own change that is still there, and the error says so.
            false if self.run.waits() => self.drop_changes(&others, &e.msg),
            false => {
                let mut names = others.iter().take(10).map(|path| self.shown(path)).collect::<Vec<_>>().join(", ");
                if others.len() > 10 {
                    names.push_str(&format!(" and {} more", others.len() - 10));
                }
                let verb = if others.len() == 1 { "was" } else { "were" };
                let garbage = e.msg.find(GARBAGE).map_or("", |at| &e.msg[at..]);
                self.drop_changes(&others, &format!("{names} {verb} changed by another program{garbage}"))
            }
        }
    }

    /// Drops everything since the last `save`, also what was written for a started program, so that the program sees the disk as it is.
    fn drop_changes(&mut self, others: &[PathBuf], why: &str) -> Error {
        let no_folder =
            |path: &Path, new: bool| new || self.base.get(&*key(path)).is_some_and(|seal| !matches!(seal, Seal::Dir | Seal::Missing));
        let pending = self.nodes.iter().filter(|(at, node)| !self.is_same(at, node));
        let mut files: HashSet<PathBuf> =
            pending.filter(|(_, n)| no_folder(&n.path, matches!(n.what, What::File(_)))).map(|(at, _)| at.clone()).collect();
        for event in &self.history {
            if let Event::Flush { raws, .. } = event {
                files.extend(raws.iter().flat_map(|raw| std::iter::once(&raw.path).chain(&raw.from)).map(|path| key(path).into_owned()));
            }
        }
        // No savepoint from before may match one that comes later.
        let border = self.savepoint();
        let back = self.rollback(self.floor);
        self.floor = border;
        self.stale.clear();
        self.base.retain(|_, seal| seal.is_file());
        for path in others {
            self.base.remove(&*key(path));
        }
        let which = match files.len() {
            0 => "the changes".into(),
            1 => "the changes of 1 file".into(),
            n => format!("the changes of {n} files"),
        };
        let more = back.err().map(|e| format!("; {}", e.msg)).unwrap_or_default();
        Error::new("R010", format!("{why}; {which} since the last save() are dropped{more}"))
    }

    /// The process ends here, without a chance to put anything right.
    #[cfg(test)]
    pub fn cut(&mut self) {
        self.run.cut();
        self.history.clear();
        self.held.clear();
    }

    #[cfg(test)]
    pub fn sizes(&self) -> (usize, usize, usize, usize) {
        (self.history.len(), self.nodes.len(), self.used.len(), self.base.len())
    }

    /// What was changed by the parts that ended with a `save`.
    pub fn saved(&self) -> Vec<Change> {
        self.saved.list()
    }

    fn note_saved(&mut self, raws: Vec<Raw>) {
        let step = |(raw, change): (Raw, Change)| Step {
            from: raw.from.as_ref().map(|from| self.shown(from)),
            to: self.shown(&raw.path),
            before: raw.before.is_some(),
            after: raw.after.is_some(),
            change,
        };
        // Only the lines are counted: nothing of the contents is kept.
        let steps = self.differing(raws, false).into_iter().map(step).collect();
        self.saved.add(steps);
    }

    /// From here on only what is about to be written is compared with what the program saw before.
    fn forget(&mut self) {
        let nodes = &self.nodes;
        let sources: HashSet<PathBuf> = nodes
            .values()
            .filter_map(|n| match &n.what {
                What::File(Contents { data: Data::Disk(p), .. }) => Some(key(p).into_owned()),
                _ => None,
            })
            .collect();
        self.base.retain(|path, _| nodes.contains_key(path) || sources.contains(path) || self.stale.contains_key(path));
        self.outside.searched.clear();
        self.outside.checked.clear();
    }

    /// Writes what is pending, so that a program that is started sees it.
    pub fn flush(&mut self, going: Going) -> Result<(), Error> {
        match self.write_all(true, going) {
            // One that saves goes on after this, and would be stuck. For the others it stays an error until the end, which nobody can
            // take for a good one.
            Err(e) if self.run.lasting => Err(self.maybe_drop(e)),
            done => done.map(drop),
        }
    }

    /// Writes what is pending, so that the program or library that is started next sees it. `started_ended` follows whatever happens.
    pub fn starts(&mut self, going: Going) -> Result<(), Error> {
        let events = self.history.len();
        // What the program changes is not told apart from what others do, so what was read is looked at before. With something to
        // write, `flush` does that under the lock.
        if !self.run.is_open() && self.nodes.iter().all(|(at, node)| self.is_same(at, node)) {
            self.look_again(false);
        }
        self.flush(going)?;
        if let Some(edited) = self.run.look_before() {
            let flushed = self.history[events..].iter().find_map(|e| if let Event::Flush { base, .. } = e { Some(base) } else { None });
            let seen = |at: &Path| self.base.get(at).or_else(|| flushed.and_then(|base| base.get(at))).cloned();
            self.stale = edited
                .iter()
                .filter_map(|path| {
                    let at = key(path);
                    seen(&at).filter(|seal| !seal.holds(path).unwrap_or(false)).map(|seal| (at.into_owned(), seal))
                })
                .collect();
        }
        self.base.extend(self.stale.clone());
        Ok(())
    }

    /// A started program has ended. What it changed is not a conflict with what was read before.
    pub fn started_ended(&mut self) {
        self.forget();
        self.run.started_ended();
    }

    /// Gives the lock of the project, when there was something to write or to close.
    fn write_all(&mut self, more_follows: bool, going: Going) -> Result<Option<Lock>, Error> {
        if self.closed {
            return Err(crate::stopped());
        }
        if !self.run.is_open() && self.nodes.iter().all(|(at, node)| self.is_same(at, node)) {
            return Ok(None);
        }
        let lock = Lock::take(&self.root, going)?;
        // No other run can write from here on.
        self.look_again(!more_follows);
        self.know_contents()?;
        let (work, raws) = self.plan(!more_follows)?;
        if work.take.is_empty() && work.make.is_empty() && work.drop.is_empty() && work.put.is_empty() {
            return Ok(Some(lock));
        }
        let entries = self.run.apply(&work, &lock).inspect_err(|_| self.renew())?;
        let (nodes, base) = (std::mem::take(&mut self.nodes), std::mem::take(&mut self.base));
        self.used.clear();
        self.history.push(Event::Flush { nodes, base, entries, raws });
        Ok(Some(lock))
    }

    /// Writes everything. After an error every file is as before the run or as the last `save` left it, also those written for a started
    /// program.
    pub fn commit(&mut self, diffs: bool, going: Going) -> Result<(Vec<Change>, Option<String>), Error> {
        let written = self.write_all(false, going).and_then(|lock| {
            if self.run.lasting {
                self.run.settle()?;
            }
            Ok(lock)
        });
        let _lock = match written {
            Ok(lock) => lock,
            Err(mut e) => {
                if let Err(more) = self.rollback(0) {
                    e.msg.push_str(&format!("; {}", more.msg));
                }
                return Err(e);
            }
        };
        let raws = self.history.drain(..).filter_map(|e| if let Event::Flush { raws, .. } = e { Some(raws) } else { None });
        let raws: Vec<Raw> = raws.flatten().collect();
        let changes = if self.run.lasting {
            // One list for the whole run
            self.note_saved(raws);
            self.saved()
        } else {
            self.changes(raws, diffs)
        };
        self.outside.wrote |= !changes.is_empty();
        self.nodes = Nodes::default();
        self.base.clear();
        let mut note = self.run.finish();
        if self.run.lasting {
            note = note.or(self.saved.note());
        }
        Ok((changes, note))
    }

    /// What a commit would do.
    pub fn preview(&self, diffs: bool) -> Result<Vec<Change>, Error> {
        let (_, _, raws) = self.differences()?;
        Ok(self.changes(raws, diffs))
    }

    pub fn has_written(&self) -> bool {
        !self.held.is_empty() || self.history.iter().any(|e| matches!(e, Event::Flush { .. }))
    }

    /// All files that are about to change or go get a hash, also those that the program did not read. The backups are compared with it for as
    /// long as they stay, whatever the disk says about names and times.
    fn know_contents(&mut self) -> Result<(), Error> {
        let mut known = vec![];
        for (_, node) in self.nodes.iter().filter(|(at, node)| !self.is_same(at, node)) {
            for (path, goes) in std::iter::once((&node.path, !matches!(node.what, What::File(_)))).chain(node.source().map(|p| (p, false)))
            {
                let Some(old) = self.base.get(&*key(path)).filter(|old| !old.has_hash()) else { continue };
                let io = |e| failure("read", &self.shown(path), &e);
                let now = Seal::of(path, true).map_err(io)?;
                if !old.agrees(&now) {
                    return Err(self.run.refused(path));
                }
                // One that nobody may read can still be deleted.
                if !now.has_hash() && !goes {
                    return Err(io(std::io::ErrorKind::PermissionDenied.into()));
                }
                known.push((key(path).into_owned(), now));
            }
        }
        self.base.extend(known);
        Ok(())
    }

    /// After something was taken back. Of the files that change, only those that nobody may read are without a hash now.
    fn renew(&mut self) {
        for (at, node) in self.nodes.iter() {
            if let Some(seal) = self.base.get(at).and_then(|old| old.renewed(&node.path)) {
                self.base.insert(at.clone(), seal);
            }
        }
    }

    /// Would writing this change nothing?
    fn is_same(&self, at: &Path, node: &Node) -> bool {
        match (&node.what, self.base.get(at).unwrap_or(&Seal::Missing)) {
            (What::Gone, Seal::Missing) | (What::Dir, Seal::Dir) => true,
            (What::File(Contents { data: Data::Disk(source), .. }), _) => key(source) == *at,
            (What::File(Contents { data: Data::Memory(bytes), len, .. }), Seal::File { len: old, hash: Some(hash), .. }) => {
                len == old && disk::hash(bytes) == *hash
            }
            _ => false,
        }
    }

    /// Compares the wish with the disk, and refuses when someone else has changed one of the files.
    fn differences(&self) -> Result<Wish<'_>, Error> {
        let (mut work, mut files, mut raws) = (Work::default(), vec![], vec![]);
        let mut places = HashMap::new();
        let text = |bytes: Vec<u8>| Part::Text(Arc::new(bytes));
        let base = |path: &Path| self.base.get(&*key(path)).unwrap_or(&Seal::Missing);
        let moved = |file: &Contents, to: &Path| -> Option<PathBuf> {
            let from = file.from.as_ref().filter(|_| file.moved && matches!(base(to), Seal::Missing))?;
            matches!(self.nodes.at(from)?.what, What::Gone).then(|| from.clone())
        };
        let gone: HashSet<PathBuf> = self
            .nodes
            .values()
            .filter_map(|n| if let What::File(file) = &n.what { moved(file, &n.path).map(|p| key(&p).into_owned()) } else { None })
            .collect();
        for (at, node) in self.nodes.iter() {
            if self.is_same(at, node) {
                continue;
            }
            let old = base(&node.path);
            let read = self.unchanged(&node.path, old, &mut places)?;
            let before = match old.is_file() && !gone.contains(at) {
                true => Some(read.map_or_else(|| part_of(&node.path, self.max), text)),
                false => None,
            };
            let mut raw = Raw { path: node.path.clone(), from: None, before, after: None };
            match &node.what {
                What::Gone => match old {
                    Seal::Dir => work.drop.push(node.path.clone()),
                    _ => {
                        work.take.push((node.path.clone(), old.clone()));
                        raw.before = raw.before.or(old.is_other().then_some(Part::Opaque));
                    }
                },
                What::Dir => {
                    if !matches!(old, Seal::Missing) {
                        work.take.push((node.path.clone(), old.clone()));
                    }
                    work.make.push(node.path.clone());
                }
                What::File(file) => {
                    match old {
                        Seal::Dir => work.drop.push(node.path.clone()),
                        Seal::Other | Seal::Link(_) => work.take.push((node.path.clone(), old.clone())),
                        _ => {}
                    }
                    raw.after = Some(match &file.data {
                        Data::Memory(bytes) => Part::Text(bytes.clone()),
                        Data::Disk(source) => {
                            let read = self.unchanged(source, base(source), &mut places)?;
                            read.map_or_else(|| part_of(source, self.max), text)
                        }
                    });
                    if let Some(from) = moved(file, &node.path) {
                        raw.before = Some(part_of(&from, self.max));
                        raw.from = Some(from);
                    }
                    files.push((node, file));
                }
            }
            if raw.before.is_some() || raw.after.is_some() {
                raws.push(raw);
            }
        }
        work.drop.reverse();
        // An empty folder is only named when no file inside of it is.
        let mut named: HashSet<PathBuf> =
            raws.iter().flat_map(|r| r.path.ancestors().chain(r.from.iter().flat_map(|f| f.ancestors()))).map(Into::into).collect();
        for (path, new) in work.drop.iter().map(|p| (p, false)).chain(work.make.iter().rev().map(|p| (p, true))) {
            if !named.contains(path) {
                named.extend(path.ancestors().map(PathBuf::from));
                let side = |there: bool| there.then_some(Part::Opaque);
                raws.push(Raw { path: path.clone(), from: None, before: side(!new), after: side(new) });
            }
        }
        Ok((work, files, raws))
    }

    /// Is the path as the program saw it? Gives the contents of a small file when it read them to find that out. `places` keeps
    /// what is known about folders while one commit is prepared.
    fn unchanged(&self, path: &Path, seal: &Seal, places: &mut HashMap<PathBuf, bool>) -> Result<Option<Vec<u8>>, Error> {
        if self.under_no_folder(path) {
            return Ok(None);
        }
        let io = |e| failure("read", &self.shown(path), &e);
        let (holds, read) = seal.check(path, self.max.min(COUNTED)).map_err(io)?;
        // Where the folder is does not depend on the file in it, so it is looked up once for all of them.
        let in_place = |places: &mut HashMap<PathBuf, bool>| -> std::io::Result<bool> {
            let Some(folder) = path.parent() else { return disk::in_place(path) };
            if !places.contains_key(folder) {
                places.insert(folder.into(), disk::in_place(path)?);
            }
            Ok(places[folder])
        };
        match holds && in_place(places).map_err(io)? {
            true => Ok(read),
            false => Err(self.run.refused(path)),
        }
    }

    /// Everything that can fail without touching a file of the project happens here: new contents are written beside their place.
    fn plan(&self, last: bool) -> Result<(Work, Vec<Raw>), Error> {
        let (mut work, files, raws) = self.differences()?;
        // The files of one folder get their temporary names in the same place.
        let mut folders: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut temp_for = |path: &Path| -> std::io::Result<PathBuf> {
            let Some(parent) = path.parent() else { return disk::temp_for(path) };
            if !folders.contains_key(parent) {
                folders.insert(parent.into(), disk::temp_folder(path)?.into());
            }
            disk::temp_in(&folders[parent])
        };
        for (node, file) in files {
            let old = self.base.get(&*key(&node.path)).cloned().unwrap_or(Seal::Missing);
            let made = temp_for(&node.path).and_then(|temp| {
                work.put.push(Put { path: node.path.clone(), temp: temp.clone(), after: Seal::Missing, old: old.clone() });
                disk::trouble::step()?;
                match &file.data {
                    Data::Memory(bytes) => {
                        let like = file.from.as_ref().filter(|p| !old.is_file() && p.exists());
                        disk::create(&temp, bytes, like.is_some() || old.is_file())?;
                        if let Some(from) = like {
                            fs::set_permissions(&temp, fs::metadata(from)?.permissions())?;
                        }
                    }
                    // A program that is started later could change the file through its second name, so then it is a real copy.
                    Data::Disk(source)
                        if last && file.moved && !old.is_file() && self.nodes.at(source).is_some_and(|n| matches!(n.what, What::Gone)) =>
                    {
                        disk::link_or_copy(source, &temp)?;
                    }
                    Data::Disk(source) => {
                        disk::copy(source, &temp)?;
                        if !file.moved {
                            disk::touch(&temp)?;
                        }
                    }
                }
                if old.is_file() {
                    disk::keep_rights(&node.path, &temp)?;
                }
                disk::trouble::point();
                if self.run.lasting {
                    disk::settle(&temp)?;
                }
                Ok(match &file.data {
                    Data::Memory(bytes) => Seal::text(bytes, None),
                    // The source is compared with its seal again before it goes.
                    Data::Disk(source) if disk::one_file(source, &temp) => {
                        self.base.get(&*key(source)).cloned().ok_or(std::io::ErrorKind::NotFound)?
                    }
                    Data::Disk(_) => Seal::of(&temp, true)?,
                })
            });
            match made {
                Ok(after) => work.put.last_mut().into_iter().for_each(|p| p.after = after.clone()),
                Err(e) => {
                    let mut e = failure("write", &self.shown(&node.path), &e);
                    e.msg.push_str(&clean(&self.root, &work.put));
                    return Err(e);
                }
            }
        }
        Ok((work, raws))
    }

    /// One change per file for the whole run, whatever happened in between.
    fn changes(&self, raws: Vec<Raw>, diffs: bool) -> Vec<Change> {
        self.differing(raws, diffs).into_iter().map(|(_, change)| change).collect()
    }

    fn differing(&self, raws: Vec<Raw>, diffs: bool) -> Vec<(Raw, Change)> {
        let mut all: BTreeMap<PathBuf, Raw> = BTreeMap::new();
        for mut raw in raws {
            let at = raw.path.clone();
            if let Some(from) = raw.from.take() {
                let first = Raw { path: from.clone(), from: None, before: raw.before.take(), after: None };
                let old = all.remove(&from).unwrap_or(first);
                if !all.contains_key(&at) {
                    raw.from = old.from.or(old.before.as_ref().map(|_| from));
                    raw.before = old.before;
                } else if old.before.is_some() {
                    // Its new place had another file at the beginning, so this is not only a move.
                    let path = old.from.unwrap_or(from);
                    all.insert(path.clone(), Raw { path, from: None, before: old.before, after: None });
                }
            }
            if let Some(old) = all.remove(&at) {
                (raw.before, raw.from) = (old.before, old.from);
            }
            if raw.after.is_none() {
                // Deleted after it was moved: what is gone is the file it was.
                raw.path = raw.from.take().unwrap_or(raw.path);
            }
            if raw.before.is_some() || raw.after.is_some() {
                all.insert(raw.path.clone(), raw);
            }
        }
        let mut out = vec![];
        for raw in all.into_values() {
            let same = matches!((&raw.before, &raw.after), (Some(Part::Text(a)), Some(Part::Text(b))) if a == b);
            if same && raw.from.is_none() {
                continue;
            }
            let change = change(&self.root, &raw.path, raw.from.as_deref(), raw.before.as_ref(), raw.after.as_ref(), diffs);
            out.push((raw, change));
        }
        out
    }
}

/// `alone` says that nobody else could write meanwhile.
fn not_taken_back(run: &Run, left: Vec<String>, alone: bool) -> Result<(), Error> {
    let left = (!left.is_empty()).then(|| run.not_taken_back(&left));
    let risk = (!alone).then(|| "taken back without the lock of the project after 10 s: another run may still write".to_string());
    match left.into_iter().chain(risk).collect::<Vec<_>>().join("; ") {
        msg if msg.is_empty() => Ok(()),
        msg => Err(Error::new("R010", msg)),
    }
}

fn on_disk(path: &Path, meta: &fs::Metadata) -> Found {
    if meta.is_symlink() {
        Found::Link
    } else if meta.is_dir() {
        Found::Dir
    } else if meta.is_file() {
        Found::File(Contents { data: Data::Disk(path.into()), from: None, moved: false, time: disk::time(meta), len: meta.len() })
    } else {
        Found::Other
    }
}

/// Reads a whole file, up to the limit.
pub fn read_file(path: &Path, shown: &str, max: u64) -> Result<(Vec<u8>, Seal), Error> {
    read(path, shown, max, false)
}

/// With `change` the file also has to be one that may be written, which is asked after it was read.
fn read(path: &Path, shown: &str, max: u64, change: bool) -> Result<(Vec<u8>, Seal), Error> {
    let io = |e| failure("read", shown, &e);
    let large = || Error::new("R010", format!("{shown} is larger than {} MB, the limit for one file", max >> 20));
    // Opened for both, one file answers both questions. When that does not work, each is asked alone, to say which one failed.
    let both = match change {
        true => disk::patient(|| disk::open_once(path, fs::File::options().read(true).write(true))).ok(),
        false => None,
    };
    let may_change = !change || both.is_some();
    let file = both.map_or_else(|| disk::open(path), Ok).map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    let id = disk::Id::of(&file);
    if meta.len() > max {
        // Not read up to the limit only to find this out.
        return Err(large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    file.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 > max {
        return Err(large());
    }
    if !may_change {
        disk::patient(|| disk::open_once(path, fs::File::options().write(true))).map_err(|e| failure("change", shown, &e))?;
    }
    let seal = Seal::text(&bytes, id);
    Ok((bytes, seal))
}

pub fn part_of(path: &Path, max: u64) -> Part {
    read_file(path, "", max.min(COUNTED)).map_or(Part::Opaque, |(bytes, _)| Part::Text(Arc::new(bytes)))
}

/// How a change is shown. A move has the path `old -> new`. Without `diffs` it has its lines counted and no diff.
pub fn change(root: &Path, path: &Path, from: Option<&Path>, before: Option<&Part>, after: Option<&Part>, diffs: bool) -> Change {
    let to = paths::shown(root, path);
    let old = from.map_or(to.clone(), |f| paths::shown(root, f));
    /// None for what is not text, and inside of it None for a file that is not there.
    fn text(part: Option<&Part>) -> Option<Option<std::borrow::Cow<'_, str>>> {
        match part {
            None => Some(None),
            Some(Part::Text(bytes)) => text::decode(bytes).map(|(t, _)| Some(t)),
            Some(Part::Opaque) => None,
        }
    }
    let (added, removed, diff) = match (text(before), text(after)) {
        (Some(a), Some(b)) if diffs => text::diff(a.as_deref().map(|t| (&*old, t)), b.as_deref().map(|t| (&*to, t))),
        (Some(a), Some(b)) => {
            let (added, removed) = text::count(a.as_deref().unwrap_or(""), b.as_deref().unwrap_or(""));
            (added, removed, String::new())
        }
        _ => (0, 0, String::new()),
    };
    let kind = match (before, after, from) {
        (_, _, Some(_)) => "move",
        (None, _, _) => "create",
        (_, None, _) => "delete",
        _ => "edit",
    };
    let path = if from.is_some() { format!("{old} -> {to}") } else { to };
    Change { path, kind, added, removed, diff }
}
