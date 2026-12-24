//! The files as the program sees them: what is on the disk, and on top of it what the program changed and is not written yet.
use crate::disk::{self, Seal};
use crate::paths::{self, key};
use crate::store::{self, failure, Put, Run, Work};
use crate::text;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tanda_core::{Change, Error};

pub type Bytes = Arc<Vec<u8>>;

/// Files larger than this are not read only to count their lines.
const COUNTED: u64 = 1 << 20;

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
        nodes: BTreeMap<PathBuf, Node>,
        base: HashMap<PathBuf, Seal>,
        entries: Vec<store::Entry>,
        raws: Vec<Raw>,
    },
}

pub struct Tree {
    root: PathBuf,
    max: u64,
    nodes: BTreeMap<PathBuf, Node>,
    /// What the program has seen of the disk, to notice when someone else changes it
    base: HashMap<PathBuf, Seal>,
    /// Files on the disk that wait to be copied somewhere else
    used: HashSet<PathBuf>,
    history: Vec<Event>,
    run: Run,
}

impl Tree {
    pub fn new(root: &Path, max: u64) -> Tree {
        Tree {
            root: root.into(),
            max,
            nodes: BTreeMap::new(),
            base: HashMap::new(),
            used: HashSet::new(),
            history: vec![],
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
        self.nodes.get(&key(path)).map(|n| n.path.clone())
    }

    pub fn find(&self, path: &Path) -> Result<Found, Error> {
        if !self.nodes.is_empty() {
            match self.nodes.get(&key(path)).map(|n| &n.what) {
                Some(What::Gone) => return Ok(Found::Missing),
                Some(What::Dir) => return Ok(Found::Dir),
                Some(What::File(file)) => return Ok(Found::File(file.clone())),
                None => {}
            }
            let above = path.ancestors().skip(1).find(|p| self.nodes.contains_key(&key(p)));
            if above.is_some_and(|p| !self.still_there(p)) {
                return Ok(Found::Missing);
            }
        }
        let meta = disk::look(path).map_err(|e| failure("read", &self.shown(path), &e))?;
        Ok(meta.map_or(Found::Missing, |meta| on_disk(path, &meta)))
    }

    /// Reads an ordinary file of the disk, and opens it for writing too when it is about to change. None when the program has changed
    /// something at this path or above it, or when it is anything else: then `find` says what it is.
    pub fn read_plain(&self, path: &Path, write: bool) -> Option<Result<(Vec<u8>, Seal), Error>> {
        if !self.nodes.is_empty() && key(path).ancestors().any(|p| self.nodes.contains_key(p)) {
            return None;
        }
        let (file, meta) = disk::open_plain(path, write)?;
        Some(read_opened(file, &meta, &self.shown(path), self.max))
    }

    /// For a path with a change: is it a folder, and the one that the disk has? What the disk has in a new one is something else,
    /// for example behind a link that was deleted.
    fn still_there(&self, path: &Path) -> bool {
        let at = key(path);
        matches!(self.nodes.get(&at), Some(Node { what: What::Dir, .. })) && self.base.get(&at) == Some(&Seal::Dir)
    }

    /// The disk has no folder where this path has one, so there is nothing of someone else to look for.
    fn under_no_folder(&self, path: &Path) -> bool {
        let above = path.ancestors().skip(1).map(key).find(|p| self.nodes.contains_key(p));
        above.and_then(|p| self.base.get(&p)).is_some_and(|seal| *seal != Seal::Dir)
    }

    /// The contents, and what they were read from when that was the disk.
    pub fn load(&self, path: &Path, file: &Contents) -> Result<(Bytes, Option<(PathBuf, Seal)>), Error> {
        match &file.data {
            Data::Memory(bytes) => Ok((bytes.clone(), None)),
            Data::Disk(source) => {
                let (bytes, seal) = read_file(source, &self.shown(path), self.max)?;
                Ok((Arc::new(bytes), Some((source.clone(), seal))))
            }
        }
    }

    /// Remembers what a program has seen. Contents that wait to be written somewhere else have to stay as they were.
    pub fn saw(&mut self, source: PathBuf, seal: Seal) -> Result<(), Error> {
        let at = key(&source);
        if (self.used.contains(&at) || self.nodes.contains_key(&at)) && !self.base.get(&at).is_none_or(|old| old.agrees(&seal)) {
            return Err(changed(&self.shown(&source)));
        }
        self.base.insert(at, seal);
        Ok(())
    }

    /// The bytes of a file that is about to change, or None when there is none.
    pub fn old(&mut self, path: &Path) -> Result<Option<Bytes>, Error> {
        if let Some(read) = self.read_plain(path, true) {
            let (bytes, seal) = read?;
            self.agree(path, seal)?;
            return Ok(Some(Arc::new(bytes)));
        }
        let file = match self.find(path)? {
            Found::Missing => return Ok(None),
            Found::File(file) => file,
            Found::Dir => return Err(Error::new("R010", format!("{} is a folder", self.shown(path)))),
            Found::Link | Found::Other => return Err(Error::new("R010", format!("{} is not a file", self.shown(path)))),
        };
        let (bytes, from_disk) = self.load(path, &file)?;
        if let Some((source, seal)) = from_disk {
            if key(&source) == key(path) {
                // It is refused now and not at the end, so that a program does not work for nothing.
                fs::File::options().write(true).open(path).map_err(|e| failure("change", &self.shown(path), &e))?;
                self.agree(path, seal)?;
            } else {
                self.saw(source, seal)?;
            }
        }
        Ok(Some(bytes))
    }

    /// Notes what a file has that is about to change. It has to be what the program saw before.
    fn agree(&mut self, path: &Path, seal: Seal) -> Result<(), Error> {
        let at = key(path);
        if !self.base.get(&at).is_none_or(|old| old.agrees(&seal)) {
            return Err(changed(&self.shown(path)));
        }
        self.base.insert(at, seal);
        Ok(())
    }

    /// Notes what the disk has there before the first change.
    fn mark(&mut self, path: &Path) -> Result<(), Error> {
        let at = key(path);
        if !self.base.contains_key(&at) {
            let seal = if self.under_no_folder(path) { Ok(Seal::Missing) } else { Seal::of(path, false) };
            self.base.insert(at, seal.map_err(|e| failure("read", &self.shown(path), &e))?);
        }
        Ok(())
    }

    fn set(&mut self, path: &Path, what: What) -> Result<(), Error> {
        self.mark(path)?;
        let at = key(path);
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
        let at = key(path);
        let (from, moved) = match self.nodes.get(&at).map(|n| &n.what) {
            Some(What::File(file)) => (file.from.clone(), file.moved),
            _ => (None, false),
        };
        // A file that the program has read and not changed is in its folder.
        if self.nodes.contains_key(&at) || !self.base.get(&at).is_some_and(Seal::is_file) {
            self.make_parents(path)?;
        }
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
            self.used.insert(key(&source));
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
            return fail(format!("{a} and {b} are the same file"));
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
        for (path, found) in all {
            let target = match path.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.to_path_buf(),
            };
            let what = match found {
                Found::File(mut file) => {
                    self.mark(&path)?;
                    if file.from.is_none() && self.base.get(&key(&path)).is_some_and(Seal::is_file) {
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
        let at = key(folder);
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
        let new = folder.ancestors().find(|p| self.nodes.contains_key(&key(p))).is_some_and(|p| !self.still_there(p));
        if new {
            return Ok(out);
        }
        let io = |e: std::io::Error| failure("read", &self.shown(folder), &e);
        for item in fs::read_dir(folder).map_err(io)? {
            let item = item.map_err(io)?;
            let path = item.path();
            if !seen.is_empty() && seen.contains(&key(&path)) {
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
        self.history.len()
    }

    pub fn rollback(&mut self, savepoint: usize) -> Result<(), Error> {
        let mut left = vec![];
        while self.history.len() > savepoint {
            match self.history.pop() {
                Some(Event::Set(at, Some(node))) => drop(self.nodes.insert(at, node)),
                Some(Event::Set(at, None)) => drop(self.nodes.remove(&at)),
                Some(Event::Flush { nodes, base, entries, .. }) => {
                    (self.nodes, self.base) = (nodes, base);
                    left.extend(self.run.revert(&entries));
                }
                None => break,
            }
        }
        match left.is_empty() {
            true => Ok(()),
            false => Err(Error::new("R010", format!("not taken back: {}", left.join(", ")))),
        }
    }

    /// Writes what is pending, so that a program that is started sees it.
    pub fn flush(&mut self) -> Result<(), Error> {
        self.write_all(true)
    }

    /// A started program has ended. What it changed is not a conflict with what was read before.
    pub fn started_ended(&mut self) {
        let nodes = &self.nodes;
        let sources: HashSet<PathBuf> = nodes
            .values()
            .filter_map(|n| match &n.what {
                What::File(Contents { data: Data::Disk(p), .. }) => Some(key(p)),
                _ => None,
            })
            .collect();
        self.base.retain(|path, _| nodes.contains_key(path) || sources.contains(path));
        self.run.look_again();
    }

    fn write_all(&mut self, more_follows: bool) -> Result<(), Error> {
        let (work, raws) = self.plan(!more_follows)?;
        if work.take.is_empty() && work.make.is_empty() && work.drop.is_empty() && work.put.is_empty() {
            return Ok(());
        }
        let entries = self.run.apply(&work)?;
        let (nodes, base) = (std::mem::take(&mut self.nodes), std::mem::take(&mut self.base));
        self.used.clear();
        self.history.push(Event::Flush { nodes, base, entries, raws });
        Ok(())
    }

    /// Writes everything. After an error every file is as before the run, also those written for a started program.
    pub fn commit(&mut self) -> Result<(Vec<Change>, Option<String>), Error> {
        if let Err(mut e) = self.write_all(false) {
            if let Err(more) = self.rollback(0) {
                e.msg.push_str(&format!("; {}", more.msg));
            }
            return Err(e);
        }
        let raws = self.history.drain(..).filter_map(|e| if let Event::Flush { raws, .. } = e { Some(raws) } else { None });
        let raws: Vec<Raw> = raws.flatten().collect();
        let changes = self.changes(raws);
        self.nodes.clear();
        self.base.clear();
        Ok((changes, self.run.finish()))
    }

    /// What a commit would do.
    pub fn preview(&self) -> Result<Vec<Change>, Error> {
        let (_, _, raws) = self.differences()?;
        Ok(self.changes(raws))
    }

    pub fn has_written(&self) -> bool {
        self.history.iter().any(|e| matches!(e, Event::Flush { .. }))
    }

    /// Compares the wish with the disk, and refuses when someone else has changed one of the files.
    fn differences(&self) -> Result<Wish<'_>, Error> {
        let (mut work, mut files, mut raws) = (Work::default(), vec![], vec![]);
        let base = |path: &Path| self.base.get(&key(path)).unwrap_or(&Seal::Missing);
        let moved = |file: &Contents, to: &Path| -> Option<PathBuf> {
            let from = file.from.as_ref().filter(|_| file.moved && *base(to) == Seal::Missing)?;
            matches!(self.nodes.get(&key(from))?.what, What::Gone).then(|| from.clone())
        };
        let gone: HashSet<PathBuf> = self
            .nodes
            .values()
            .filter_map(|n| if let What::File(file) = &n.what { moved(file, &n.path).map(|p| key(&p)) } else { None })
            .collect();
        let mut in_place = HashSet::new();
        for (at, node) in &self.nodes {
            let old = base(&node.path);
            let same = match (&node.what, old) {
                (What::Gone, Seal::Missing) | (What::Dir, Seal::Dir) => true,
                (What::File(Contents { data: Data::Disk(source), .. }), _) => key(source) == *at,
                (What::File(Contents { data: Data::Memory(bytes), len, .. }), Seal::File { len: old, hash: Some(hash), .. }) => {
                    len == old && disk::hash(bytes) == *hash
                }
                _ => false,
            };
            if same {
                continue;
            }
            let read = self.unchanged(&node.path, old, &mut in_place)?;
            let before = match old.is_file() && !gone.contains(at) {
                true => Some(read.unwrap_or_else(|| part_of(&node.path, self.max))),
                false => None,
            };
            let mut raw = Raw { path: node.path.clone(), from: None, before, after: None };
            match &node.what {
                What::Gone => match old {
                    Seal::Dir => work.drop.push(node.path.clone()),
                    _ => {
                        work.take.push((node.path.clone(), old.clone()));
                        raw.before = raw.before.or((*old == Seal::Other).then_some(Part::Opaque));
                    }
                },
                What::Dir => {
                    if *old != Seal::Missing {
                        work.take.push((node.path.clone(), old.clone()));
                    }
                    work.make.push(node.path.clone());
                }
                What::File(file) => {
                    match old {
                        Seal::Dir => work.drop.push(node.path.clone()),
                        Seal::Other => work.take.push((node.path.clone(), old.clone())),
                        _ => {}
                    }
                    raw.after = Some(match &file.data {
                        Data::Memory(bytes) => Part::Text(bytes.clone()),
                        Data::Disk(source) => {
                            self.unchanged(source, base(source), &mut in_place)?;
                            part_of(source, self.max)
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

    /// Gives the contents when it had to read all of them and they are small. `in_place` has the folders that were looked at already.
    fn unchanged(&self, path: &Path, seal: &Seal, in_place: &mut HashSet<PathBuf>) -> Result<Option<Part>, Error> {
        if self.under_no_folder(path) {
            return Ok(None);
        }
        let io = |e| failure("read", &self.shown(path), &e);
        let mut part = None;
        let holds = match seal {
            Seal::File { len, hash: Some(hash), .. } if *len <= COUNTED.min(self.max) => match disk::open_plain(path, false) {
                Some((file, meta)) => {
                    let (bytes, _) = read_opened(file, &meta, &self.shown(path), self.max)?;
                    let same = bytes.len() as u64 == *len && disk::hash(&bytes) == *hash;
                    part = Some(Part::Text(Arc::new(bytes)));
                    same
                }
                None => seal.holds(path).map_err(io)?,
            },
            _ => seal.holds(path).map_err(io)?,
        };
        let folder = path.parent().unwrap_or(path);
        if !holds || !(in_place.contains(folder) || disk::in_place(path).map_err(io)?) {
            return Err(changed(&self.shown(path)));
        }
        in_place.insert(folder.into());
        Ok(part)
    }

    /// Everything that can fail without touching a file of the project happens here: new contents are written beside their place.
    fn plan(&self, last: bool) -> Result<(Work, Vec<Raw>), Error> {
        let (mut work, files, raws) = self.differences()?;
        let mut folders: HashMap<&Path, PathBuf> = HashMap::new();
        for (node, _) in &files {
            let above = node.path.parent().unwrap_or(&node.path);
            let folder = match folders.entry(above) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => new.insert(disk::folder_for(&node.path).map_err(|e| failure("write", &self.shown(&node.path), &e))?),
            };
            let old = self.base.get(&key(&node.path)).cloned().unwrap_or(Seal::Missing);
            work.put.push(Put { path: node.path.clone(), temp: disk::temp_in(folder), after: Seal::Missing, old });
        }
        let pairs: Vec<(&Put, &Contents)> = work.put.iter().zip(files.iter().map(|(_, file)| *file)).collect();
        match disk::each(&pairs, |(put, file)| self.make_temp(put, file, last)) {
            Ok(made) => work.put.iter_mut().zip(made).for_each(|(put, after)| put.after = after),
            Err((i, e)) => {
                for put in &work.put {
                    let _ = fs::remove_file(&put.temp); // some may not be there
                }
                return Err(failure("write", &self.shown(&work.put[i].path), &e));
            }
        }
        Ok((work, raws))
    }

    /// Writes the new contents of one file beside its place, and says what it wrote.
    fn make_temp(&self, put: &Put, file: &Contents, last: bool) -> io::Result<Seal> {
        let (temp, replaces) = (&put.temp, put.old.is_file());
        match &file.data {
            Data::Memory(bytes) => {
                let like = file.from.as_ref().filter(|p| !replaces && p.exists());
                disk::create(temp, bytes, like.is_some() || replaces)?;
                if let Some(from) = like {
                    fs::set_permissions(temp, fs::metadata(from)?.permissions())?;
                }
            }
            // A program that is started later could change the file through its second name, so then it is a real copy.
            Data::Disk(source)
                if last && file.moved && !replaces && self.nodes.get(&key(source)).is_some_and(|n| matches!(n.what, What::Gone)) =>
            {
                disk::link_or_copy(source, temp)?;
            }
            Data::Disk(source) => {
                disk::copy(source, temp)?;
                if !file.moved {
                    disk::touch(temp)?;
                }
            }
        }
        if replaces {
            disk::keep_rights(&put.path, temp)?;
        }
        Ok(match &file.data {
            Data::Memory(bytes) => Seal::text(bytes, disk::look(temp)?.map_or(0, |m| disk::time(&m))),
            Data::Disk(_) => Seal::of(temp, file.len <= COUNTED)?,
        })
    }

    /// One change per file for the whole run, whatever happened in between.
    fn changes(&self, raws: Vec<Raw>) -> Vec<Change> {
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
        let mut out: Vec<Change> = vec![];
        for raw in all.values() {
            let same = matches!((&raw.before, &raw.after), (Some(Part::Text(a)), Some(Part::Text(b))) if a == b);
            if same && raw.from.is_none() {
                continue;
            }
            out.push(change(&self.root, &raw.path, raw.from.as_deref(), raw.before.as_ref(), raw.after.as_ref()));
        }
        out
    }
}

pub fn changed(path: &str) -> Error {
    Error::new("R010", format!("{path} was changed by someone else while the program ran, and is not overwritten"))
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
    let io = |e| failure("read", shown, &e);
    let file = fs::File::open(path).map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    read_opened(file, &meta, shown, max)
}

fn read_opened(file: fs::File, meta: &fs::Metadata, shown: &str, max: u64) -> Result<(Vec<u8>, Seal), Error> {
    let io = |e| failure("read", shown, &e);
    let mut bytes = Vec::with_capacity(meta.len().min(max) as usize + 1);
    file.take(max + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 > max {
        return Err(Error::new("R009", format!("{shown} is larger than {} MB, the limit for one file", max >> 20)));
    }
    let seal = Seal::text(&bytes, disk::time(meta));
    Ok((bytes, seal))
}

pub fn part_of(path: &Path, max: u64) -> Part {
    read_file(path, "", max.min(COUNTED)).map_or(Part::Opaque, |(bytes, _)| Part::Text(Arc::new(bytes)))
}

/// How a change is shown. A move has the path `old -> new`.
pub fn change(root: &Path, path: &Path, from: Option<&Path>, before: Option<&Part>, after: Option<&Part>) -> Change {
    let to = paths::shown(root, path);
    let old = from.map_or(to.clone(), |f| paths::shown(root, f));
    let text = |part: Option<&Part>| match part {
        None => Some(None),
        Some(Part::Text(bytes)) => text::decode(bytes).map(|(t, _)| Some(t.into_owned())),
        Some(Part::Opaque) => None,
    };
    let (added, removed, diff) = match (text(before), text(after)) {
        (Some(a), Some(b)) => text::diff(a.as_deref().map(|t| (&*old, t)), b.as_deref().map(|t| (&*to, t))),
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
