//! The host of a page: files that are only in memory, and nothing else. It says the same as `crates/host` about the same mistake, as far
//! as a project without links, rights and other users has it.
use crate::text;
use crate::{patch, text::decode};
use globset::GlobBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use regex::RegexBuilder;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tanda_core::value::Record;
use tanda_core::{clock, closest, Change, Effect, Error, Found, Host, Lost, Need, Type, Value};

pub type Bytes = Arc<Vec<u8>>;
/// By path, with `/`, from the project on.
pub type Files = BTreeMap<String, Bytes>;

/// What is kept of `print`. A page cannot show more, and a program that prints without end should not take all memory.
const PRINTED: usize = 4 << 20;
const HITS: usize = 10_000;
/// Files larger than this are not compared line by line.
const COUNTED: usize = 1 << 20;

#[derive(Debug, Clone)]
struct File {
    bytes: Bytes,
    time: i64,
    /// The file of the beginning that has these contents, as long as nothing was written into this one
    same: Option<String>,
    /// The file of the beginning that this one was, or was copied from
    from: Option<String>,
    moved: bool,
}

#[derive(Debug, Clone)]
enum Node {
    Dir,
    File(File),
}

struct State {
    start: clock::Instant,
    /// The files before the run
    base: Files,
    nodes: BTreeMap<String, Node>,
    /// What was at a path before each change
    history: Vec<(String, Option<Node>)>,
    /// How much of the history `save()` keeps, whatever comes after it
    saved: usize,
    declared: Vec<Need>,
    printed: Vec<String>,
    size: usize,
    dropped: usize,
    /// Kinds of things that the program asked for and a page does not have
    refused: BTreeSet<&'static str>,
}

/// What the page gives to a program besides its files.
#[derive(Debug, Clone, Default)]
pub struct Given {
    pub args: Vec<String>,
    pub stdin: Option<String>,
    /// The limit of time, for what waits. None is no limit.
    pub seconds: Option<u64>,
}

pub struct Memory(Mutex<State>, Given);

/// A path as a program or a page writes it, from the project on. None when it leads out of it or names nothing.
pub fn plain(path: &str) -> Option<String> {
    let place = inside(path)?;
    (!place.is_empty()).then_some(place)
}

fn inside(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = vec![];
    if path.starts_with('/') || path.contains('\0') {
        return None;
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The files that a program takes in with `use`, found as `crates/host/src/project.rs` finds them on a disk.
pub struct Used<'a>(pub &'a Files);

impl tanda_core::Files for Used<'_> {
    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        let Some(bytes) = self.0.get(path) else {
            let folder = path.is_empty() || self.0.keys().any(|name| above(name).skip(1).any(|f| f == path));
            return Err(if folder { Lost::Because("it is a folder".into()) } else { Lost::Missing(near(self.0, path)) });
        };
        let text = std::str::from_utf8(bytes).map_err(|_| Lost::Because("it is not UTF-8 text".into()))?;
        Ok(Found { name: path.into(), text: text.into() })
    }
}

/// The closest path to a file, folder by folder.
fn near(files: &Files, path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    let mut folder = String::new();
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let inside = files.keys().filter_map(|name| name.strip_prefix(&folder));
        let names: BTreeSet<&str> = if last {
            inside.filter(|rest| !rest.contains('/')).collect()
        } else {
            inside.filter_map(|rest| rest.split_once('/')).map(|(name, _)| name).collect()
        };
        if names.contains(part) {
            folder.push_str(part);
        } else {
            // Compared without their ending, which would make all of them alike.
            let end = if last { ".tanda" } else { "" };
            let stems = names.iter().filter(|n| !last || n.len() > end.len()).filter_map(|n| n.strip_suffix(end));
            folder.push_str(closest(part.strip_suffix(end).unwrap_or(part), stems)?);
            folder.push_str(end);
        }
        if !last {
            folder.push('/');
        }
    }
    Some(folder)
}

/// A path that would be a file and a folder.
pub fn clash(files: &Files) -> Option<&str> {
    files.keys().find_map(|path| above(path).skip(1).find(|folder| files.contains_key(*folder)))
}

/// The path, then each folder around it, without the project itself.
fn above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors((!path.is_empty()).then_some(path), |p| p.rfind('/').map(|at| &p[..at]))
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn shown(path: &str) -> &str {
    if path.is_empty() {
        "."
    } else {
        path
    }
}

fn under(path: &str, folder: &str) -> bool {
    folder.is_empty() || path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

fn no_file(msg: String) -> Error {
    Error::new("R010", msg)
}

fn refused(msg: String) -> Error {
    Error::new("R011", msg)
}

const NOTHING: &str = "this page has only its own files";

impl State {
    fn place(&mut self, path: &str) -> Result<String, Error> {
        if path.is_empty() || path.contains('\0') {
            let why = if path.is_empty() { "is empty" } else { "has a zero character" };
            return Err(no_file(format!("the path {path:?} {why}")));
        }
        inside(path).ok_or_else(|| self.outside(path))
    }

    fn outside(&mut self, path: &str) -> Error {
        self.refused.insert("path");
        refused(format!("cannot use {path}: it is outside of the project, and {NOTHING}"))
    }

    fn writable(&mut self, path: &str) -> Result<String, Error> {
        let place = self.place(path)?;
        let scopes = || self.declared.iter().filter(|n| n.effect == Effect::Write).map(|n| &n.scope);
        let fits = |scope: &String| inside(scope.strip_suffix("/**").unwrap_or(scope)).is_some_and(|folder| under(&place, &folder));
        let at = shown(&place);
        if !scopes().any(|scope| scope.is_empty() || scope.iter().any(fits)) {
            return Err(refused(match scopes().next() {
                None => format!("{at} is not declared: the program has to begin with needs write({at:?})"),
                Some(_) => format!("{at} is not in what the program declares: add write({at:?}) to its needs"),
            }));
        }
        let low = place.to_lowercase();
        if low == ".tanda" || under(&low, ".tanda/undo") {
            return Err(refused(format!("{at} belongs to tanda undo")));
        }
        Ok(place)
    }

    /// For what goes away as a whole.
    fn removable(&mut self, path: &str) -> Result<String, Error> {
        match self.writable(path)? {
            place if place.is_empty() => Err(refused(". is a folder that the user named, and has to stay".into())),
            place => Ok(place),
        }
    }

    fn find(&self, path: &str) -> Option<&Node> {
        if path.is_empty() {
            Some(&Node::Dir)
        } else {
            self.nodes.get(path)
        }
    }

    /// Everything in a folder, however deep, the outer ones first.
    fn within<'a>(&'a self, folder: &str) -> impl Iterator<Item = (&'a String, &'a Node)> {
        let start = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let end = start.clone();
        self.nodes.range(start..).take_while(move |(path, _)| path.starts_with(&end))
    }

    fn missing(&self, path: &str) -> Error {
        let folder = path.rfind('/').map_or("", |at| &path[..at]);
        let names = self.within(folder).map(|(p, _)| &**p).filter(|p| p.rfind('/').map_or("", |at| &p[..at]) == folder).map(name_of);
        let mut msg = format!("there is no {:?}", shown(path));
        if let Some(close) = tanda_core::closest(name_of(path), names) {
            let close = if folder.is_empty() { close.to_string() } else { format!("{folder}/{close}") };
            msg.push_str(&format!(", did you mean {close:?}?"));
        }
        no_file(msg)
    }

    fn set(&mut self, path: &str, node: Option<Node>) {
        let old = match node {
            Some(node) => self.nodes.insert(path.into(), node),
            None => self.nodes.remove(path),
        };
        self.history.push((path.into(), old));
    }

    fn make_parents(&mut self, path: &str) -> Result<(), Error> {
        let mut missing = vec![];
        for folder in above(path).skip(1) {
            match self.find(folder) {
                Some(Node::Dir) => break,
                Some(Node::File(_)) => return Err(no_file(format!("{folder} is a file and not a folder"))),
                None => missing.push(folder),
            }
        }
        missing.iter().rev().for_each(|folder| self.set(folder, Some(Node::Dir)));
        Ok(())
    }

    fn write(&mut self, path: &str, bytes: Bytes) -> Result<(), Error> {
        let (from, moved) = match self.find(path) {
            Some(Node::File(file)) => (file.from.clone(), file.moved),
            Some(Node::Dir) => return Err(no_file(format!("{} is a folder", shown(path)))),
            None => (None, false),
        };
        self.make_parents(path)?;
        self.set(path, Some(Node::File(File { bytes, time: clock::seconds(), same: None, from, moved })));
        Ok(())
    }

    /// Changes the text of a file, with its coding. `make` gets None when the file is not there.
    fn rewrite(&mut self, path: &str, make: impl FnOnce(&str, Option<&str>) -> Result<String, Error>) -> Result<(), Error> {
        let at = shown(path);
        let bytes = match self.find(path) {
            None => make(at, None)?.into_bytes(),
            Some(Node::Dir) => return Err(no_file(format!("{at} is a folder"))),
            Some(Node::File(file)) => {
                let (old, coding) = decode(&file.bytes).ok_or_else(|| not_text(at, "write_bytes replaces it"))?;
                text::encode(&make(at, Some(&old))?, coding)
            }
        };
        self.write(path, Arc::new(bytes))
    }

    fn read(&mut self, name: &str) -> Result<Bytes, Error> {
        let path = self.place(name)?;
        match self.find(&path) {
            Some(Node::File(file)) => Ok(file.bytes.clone()),
            Some(Node::Dir) => Err(no_file(format!("{} is a folder: files({name:?}) lists what is in it", shown(&path)))),
            None => Err(self.missing(&path)),
        }
    }

    fn edit(&mut self, args: &[Value], all: bool) -> Result<usize, Error> {
        let (name, old, new) = (string(args, 0)?, string(args, 1)?, string(args, 2)?);
        let path = self.writable(name)?;
        if self.find(&path).is_none() {
            return Err(self.missing(&path));
        }
        let mut count = 0;
        self.rewrite(&path, |shown, raw| {
            let (text, found) = text::replace(shown, raw.unwrap_or(""), old, new, all)?;
            count = found;
            Ok(text)
        })?;
        Ok(count)
    }

    fn remove(&mut self, name: &str, all: bool) -> Result<usize, Error> {
        let path = self.removable(name)?;
        let inner: Vec<(String, bool)> = self.within(&path).map(|(p, node)| (p.clone(), matches!(node, Node::File(_)))).collect();
        let file = match self.find(&path) {
            None => return Err(self.missing(&path)),
            Some(node) => matches!(node, Node::File(_)),
        };
        if !all && !inner.is_empty() {
            return Err(no_file(format!("the folder {path} is not empty: remove_all deletes it with everything in it")));
        }
        for (path, _) in inner.iter().rev() {
            self.set(path, None);
        }
        self.set(&path, None);
        Ok(inner.iter().filter(|(_, file)| *file).count() + usize::from(file))
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let (from, to) = (self.place(from)?, self.writable(to)?);
        let mut file = match self.find(&from) {
            None => return Err(self.missing(&from)),
            Some(Node::Dir) => return Err(no_file(format!("{} is not a file, and copy takes only files", shown(&from)))),
            Some(Node::File(file)) => file.clone(),
        };
        if from == to {
            return Err(no_file(format!("{from} cannot be copied onto itself")));
        }
        if let Some(Node::Dir) = self.find(&to) {
            return Err(no_file(format!("{} is there and is not a file", shown(&to))));
        }
        self.make_parents(&to)?;
        file.from = file.from.or(file.same.clone());
        (file.moved, file.time) = (false, clock::seconds());
        self.set(&to, Some(Node::File(file)));
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let (from, to) = (self.removable(from)?, self.removable(to)?);
        let Some(node) = self.find(&from) else { return Err(self.missing(&from)) };
        if from == to {
            return Err(no_file(format!("{from} and {to} are the same file")));
        }
        if under(&to, &from) {
            return Err(no_file(format!("{from} cannot be moved into itself")));
        }
        if self.find(&to).is_some() {
            return Err(no_file(format!("{to} exists already, and rename does not replace it")));
        }
        let mut all = vec![(from.clone(), node.clone())];
        all.extend(self.within(&from).map(|(p, n)| (p.clone(), n.clone())));
        self.make_parents(&to)?;
        for (path, node) in &mut all {
            if let Node::File(file) = node {
                if file.from.is_none() && self.base.contains_key(path) {
                    (file.from, file.moved) = (Some(path.clone()), true);
                }
            }
            self.set(&format!("{to}{}", &path[from.len()..]), Some(node.clone()));
        }
        all.iter().rev().for_each(|(path, _)| self.set(path, None));
        Ok(())
    }

    fn patch(&mut self, patch: &str) -> Result<usize, Error> {
        let files = patch::parse(patch)?;
        let before = self.history.len();
        for file in &files {
            if let Err(e) = self.patch_file(file) {
                self.rollback(before);
                return Err(e);
            }
        }
        Ok(files.len())
    }

    /// As `patch_file` in `crates/host/src/lib.rs`.
    fn patch_file(&mut self, file: &patch::FilePatch) -> Result<(), Error> {
        let no = |msg: String| Err(Error::new("R014", format!("line {} of the patch: {msg}", file.line)));
        let there = |state: &mut State, name: &str| state.writable(name).map(|path| state.find(&path).is_some());
        let name = match (&file.from, &file.to) {
            (None, Some(to)) if there(self, to)? => return no(format!("{to} is new for the patch, and exists already")),
            (None, Some(to)) => to,
            (Some(from), Some(to)) if from != to && !file.renamed && there(self, to)? => to,
            (Some(from), _) if !there(self, from)? => {
                let path = self.writable(from)?;
                return no(self.missing(&path).msg);
            }
            (Some(from), None) => from,
            (Some(from), Some(to)) if from == to => to,
            (Some(from), Some(to)) if file.renamed => {
                self.rename(from, to)?;
                to
            }
            (Some(from), Some(to)) => return no(format!("it does not say if {from} becomes {to}: add \"rename from\" and \"rename to\"")),
            (None, None) => return no("the file has no name".into()),
        };
        let path = self.writable(name)?;
        if !file.hunks.is_empty() || file.from.is_none() {
            self.rewrite(&path, |shown, raw| patch::apply(shown, raw.unwrap_or(""), &file.hunks))?;
        }
        if file.to.is_none() {
            let left = matches!(self.find(&path), Some(Node::File(f)) if decode(&f.bytes).is_none_or(|(text, _)| !text.is_empty()));
            if left {
                return no(format!("{name} has more than what the patch deletes"));
            }
            self.remove(name, false)?;
        }
        Ok(())
    }

    /// The files that fit, sorted by path. Without glob characters the pattern names a file, or a folder with everything in it.
    fn files(&mut self, pattern: &str) -> Result<Vec<(String, File)>, Error> {
        let parts: Vec<&str> = pattern.split('/').collect();
        // `app/[id]/page.tsx` is a common name, so brackets that are there as written are not a glob.
        let there = |i: usize| inside(&parts[..=i].join("/")).is_some_and(|p| self.find(&p).is_some());
        let special = |i: usize| parts[i].contains(['*', '?', '{']) || (parts[i].contains('[') && !there(i));
        let fixed = (0..parts.len()).find(|i| special(*i)).unwrap_or(parts.len());
        let folder = match parts[..fixed].join("/") {
            text if !text.is_empty() => text,
            _ if fixed > 0 && pattern.starts_with('/') => "/".into(),
            _ if fixed == parts.len() => String::new(),
            _ => ".".into(),
        };
        let rest: Vec<&str> = parts[fixed..].iter().copied().filter(|p| !matches!(*p, "" | ".")).collect();
        let bad = |msg: &str| Error::new("R004", format!("bad glob {pattern:?}: {msg}"));
        if rest.contains(&"..") {
            return Err(bad(".. can only stand before the first glob character"));
        }
        let glob = match rest.is_empty() {
            true => None,
            false => {
                let glob = GlobBuilder::new(&rest.join("/")).literal_separator(true).build();
                Some(glob.map_err(|e| bad(&e.kind().to_string()))?.compile_matcher())
            }
        };
        let base = self.place(&folder)?;
        match self.find(&base) {
            Some(Node::Dir) => {}
            Some(Node::File(file)) if glob.is_none() => return Ok(vec![(base.clone(), file.clone())]),
            Some(_) => return Err(no_file(format!("{base} is not a folder"))),
            None => return Err(self.missing(&base)),
        }
        let rules = self.rules();
        let ignored = |path: &str, folder: bool| {
            let found = rules.iter().rev().filter(|(at, _)| under(path, at)).map(|(_, r)| r.matched(path, folder)).find(|m| !m.is_none());
            found.is_some_and(|m| m.is_ignore())
        };
        let cut = if base.is_empty() { 0 } else { base.len() + 1 };
        let fits = |path: &str| {
            let inner = &path[cut..];
            let own = |p: &str| p == ".git" || p.starts_with(".git/") || p.contains("/.git/") || p.starts_with(".tanda/undo/");
            glob.as_ref().is_none_or(|g| g.is_match(inner))
                && !own(inner)
                && !ignored(path, false)
                // A folder that was asked for by its name is looked at, also when git ignores it.
                && !above(path).skip(1).take_while(|folder| folder.len() > base.len()).any(|folder| ignored(folder, true))
        };
        let file = |(path, node): (&String, &Node)| match node {
            Node::File(file) if fits(path) => Some((path.clone(), file.clone())),
            _ => None,
        };
        Ok(self.within(&base).filter_map(file).collect())
    }

    /// What the files `.gitignore` say, the outer ones first. Their patterns are read as if each stood in its folder.
    fn rules(&self) -> Vec<(String, Gitignore)> {
        let mut out: Vec<(String, Gitignore)> = vec![];
        for (path, node) in &self.nodes {
            let Node::File(file) = node else { continue };
            if name_of(path) != ".gitignore" {
                continue;
            }
            let folder = path.rfind('/').map_or("", |at| &path[..at]);
            let mut builder = GitignoreBuilder::new(folder);
            for line in String::from_utf8_lossy(&file.bytes).trim_start_matches('\u{feff}').lines() {
                let _ = builder.add_line(None, line); // as git does, a line that is not a pattern is passed over
            }
            out.extend(builder.build().ok().map(|rules| (folder.to_string(), rules)));
        }
        out.sort_by_key(|(folder, _)| folder.matches('/').count() + usize::from(!folder.is_empty()));
        out
    }

    fn search(&mut self, glob: &str, pattern: &str) -> Result<Value, Error> {
        let files = self.files(glob)?;
        let regex = RegexBuilder::new(pattern).build().map_err(|e| {
            let why = e.to_string();
            Error::new("R004", format!("bad regex {pattern:?}: {}", why.lines().last().unwrap_or("").trim_start_matches("error: ")))
        })?;
        let mut hits = vec![];
        for (path, file) in files {
            let bytes = &file.bytes[..];
            let wide = bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
            if !wide && bytes[..bytes.len().min(8192)].contains(&0) {
                continue;
            }
            let text = decode(bytes).map_or_else(|| String::from_utf8_lossy(bytes), |(text, _)| text);
            let body = text.strip_suffix('\n').unwrap_or(&text);
            if text.is_empty() {
                continue;
            }
            for (i, line) in body.split('\n').enumerate() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if regex.is_match(line) {
                    hits.push(record("Hit", vec![Value::str(&path), Value::Int(i as i64 + 1), Value::str(line)]));
                }
            }
            if hits.len() > HITS {
                return Err(Error::new("R009", format!("more than {HITS} lines fit: use a narrower glob or regex")));
            }
        }
        Ok(Value::list(hits))
    }

    fn rollback(&mut self, savepoint: usize) {
        while self.history.len() > savepoint.max(self.saved) {
            match self.history.pop() {
                Some((path, Some(node))) => drop(self.nodes.insert(path, node)),
                Some((path, None)) => drop(self.nodes.remove(&path)),
                None => break,
            }
        }
    }

    /// One change per file for the whole run, whatever happened in between.
    fn changes(&self) -> Vec<Change> {
        // By the names on the way, as a disk sorts them: `a/b` comes before `a-b`.
        let mut all: BTreeMap<Vec<String>, Change> = BTreeMap::new();
        let mut named: BTreeSet<&str> = BTreeSet::new();
        let mut gone: BTreeSet<&str> = BTreeSet::new();
        let place = |path: &str| path.split('/').map(String::from).collect::<Vec<_>>();
        let before: BTreeSet<&str> = self.base.keys().flat_map(|path| above(path).skip(1)).collect();
        // Something moved to a place where nothing was.
        let new = |path: &str| !self.base.contains_key(path) && !before.contains(path);
        for (path, node) in &self.nodes {
            let Node::File(file) = node else { continue };
            let from = file.from.as_ref().filter(|from| file.moved && new(path) && !self.nodes.contains_key(*from));
            let old = self.base.get(from.unwrap_or(path));
            if from.is_none() && old == Some(&file.bytes) {
                continue;
            }
            named.extend(above(path).chain(from.into_iter().flat_map(|from| above(from))));
            gone.extend(from.map(|from| &**from));
            all.insert(place(path), change(path, from.map(|from| &**from), old, Some(file)));
        }
        for (path, bytes) in &self.base {
            if !gone.contains(&**path) && !matches!(self.nodes.get(path), Some(Node::File(_))) {
                named.extend(above(path));
                all.insert(place(path), change(path, None, Some(bytes), None));
            }
        }
        // An empty folder is only named when nothing inside of it is.
        let now: BTreeSet<&str> = self.nodes.iter().filter(|(_, n)| matches!(n, Node::Dir)).map(|(path, _)| &**path).collect();
        let mut folders: Vec<(&str, &'static str)> = before.difference(&now).map(|path| (*path, "delete")).collect();
        folders.extend(now.difference(&before).map(|path| (*path, "create")));
        // The deepest ones first.
        for (path, kind) in folders.into_iter().rev() {
            if !named.contains(path) {
                named.extend(above(path));
                all.insert(place(path), Change { path: path.into(), kind, added: 0, removed: 0, diff: String::new() });
            }
        }
        all.into_values().collect()
    }
}

/// A move has the path `old -> new`.
fn change(path: &str, from: Option<&str>, before: Option<&Bytes>, after: Option<&File>) -> Change {
    // Large files are only compared when the program wrote them itself.
    let old = before.map(|b| if b.len() > COUNTED { None } else { decode(b) });
    let new = after.map(|f| if f.same.is_some() && f.bytes.len() > COUNTED { None } else { decode(&f.bytes) });
    let (added, removed, diff) = match (old, new) {
        (Some(None), _) | (_, Some(None)) => (0, 0, String::new()),
        (old, new) => {
            let (old, new) = (old.flatten(), new.flatten());
            text::diff(old.as_ref().map(|(t, _)| (from.unwrap_or(path), &**t)), new.as_ref().map(|(t, _)| (path, &**t)))
        }
    };
    let kind = match (before, after, from) {
        (_, _, Some(_)) => "move",
        (None, _, _) => "create",
        (_, None, _) => "delete",
        _ => "edit",
    };
    let path = from.map_or(path.to_string(), |from| format!("{from} -> {path}"));
    Change { path, kind, added, removed, diff }
}

impl Memory {
    pub fn new(files: Files, given: Given) -> Memory {
        let mut nodes = BTreeMap::new();
        let time = clock::seconds();
        for (path, bytes) in &files {
            for folder in above(path).skip(1) {
                nodes.insert(folder.to_string(), Node::Dir);
            }
            let file = File { bytes: bytes.clone(), time, same: Some(path.clone()), from: None, moved: false };
            nodes.insert(path.clone(), Node::File(file));
        }
        let state = State {
            start: clock::Instant::now(),
            base: files,
            nodes,
            history: vec![],
            saved: 0,
            declared: vec![],
            printed: vec![],
            size: 0,
            dropped: 0,
            refused: BTreeSet::new(),
        };
        Memory(Mutex::new(state), given)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn printed(&self) -> Vec<String> {
        self.state().printed.clone()
    }

    /// The files as they are now.
    /// After an error: takes back what `save()` did not keep. False when nothing was saved.
    pub fn give_up(&self) -> bool {
        let state = &mut *self.state();
        state.rollback(0);
        state.saved > 0
    }

    pub fn files(&self) -> Files {
        let state = self.state();
        let file = |(path, node): (&String, &Node)| match node {
            Node::File(file) => Some((path.clone(), file.bytes.clone())),
            Node::Dir => None,
        };
        state.nodes.iter().filter_map(file).collect()
    }

    /// What was asked for and is not there, and how many printed lines were too many.
    pub fn notes(&self) -> (Vec<&'static str>, usize) {
        let state = self.state();
        (state.refused.iter().copied().collect(), state.dropped)
    }
}

impl Host for Memory {
    fn call(&self, name: &str, args: &[Value], _types: &[Type]) -> Result<Value, Error> {
        let unit = |()| Value::Unit;
        let count = |n: usize| Value::Int(n as i64);
        // A page has no standard error, so these are among the printed lines, without a time.
        if let Some(level) = name.strip_prefix("log_") {
            if level != "level" && level != "debug" {
                let text: String = string(args, 0)?.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                self.print(&format!("{} {text}", level.to_ascii_uppercase()));
            }
            return Ok(Value::Unit);
        }
        let state = &mut *self.state();
        match name {
            "read" => {
                let name = string(args, 0)?;
                let bytes = state.read(name)?;
                let (text, _) = decode(&bytes).ok_or_else(|| not_text(name, "read_bytes reads it"))?;
                Ok(Value::str(text))
            }
            "read_bytes" => state.read(string(args, 0)?).map(Value::Bytes),
            "exists" => {
                let path = state.place(string(args, 0)?)?;
                Ok(Value::Bool(state.find(&path).is_some()))
            }
            "stat" => {
                let path = state.place(string(args, 0)?)?;
                match state.find(&path) {
                    Some(Node::File(file)) => Ok(file_record(&path, file.bytes.len(), file.time, false)),
                    Some(Node::Dir) => Ok(file_record(shown(&path), 0, clock::seconds(), true)),
                    None => Err(state.missing(&path)),
                }
            }
            "files" => {
                let list = state.files(string(args, 0)?)?;
                Ok(Value::list(list.iter().map(|(path, file)| file_record(path, file.bytes.len(), file.time, false)).collect()))
            }
            "search" => state.search(string(args, 0)?, string(args, 1)?),
            "write" | "append" => {
                let new = string(args, 1)?;
                let path = state.writable(string(args, 0)?)?;
                let make = |old: &str| if name == "write" { text::like(old, new) } else { [old, &text::like(old, new)].concat() };
                state.rewrite(&path, |_, old| Ok(make(old.unwrap_or("")))).map(unit)
            }
            "write_bytes" => {
                let Some(Value::Bytes(bytes)) = args.get(1) else { return Err(wrong()) };
                let path = state.writable(string(args, 0)?)?;
                state.write(&path, bytes.clone()).map(unit)
            }
            "edit" => state.edit(args, false).map(|_| Value::Unit),
            "edit_all" => state.edit(args, true).map(count),
            "patch" => state.patch(string(args, 0)?).map(count),
            "remove" => state.remove(string(args, 0)?, false).map(|_| Value::Unit),
            "remove_all" => state.remove(string(args, 0)?, true).map(count),
            "rename" => state.rename(string(args, 0)?, string(args, 1)?).map(unit),
            "copy" => state.copy(string(args, 0)?, string(args, 1)?).map(unit),
            "save" => {
                state.saved = state.history.len();
                Ok(Value::Unit)
            }
            // A page has one thread and nobody else to wait for, so it looks at the clock until then.
            "wait" => {
                let Some(Value::Float(seconds)) = args.first() else { return Err(wrong()) };
                if !(0.0..=1e19).contains(seconds) {
                    let shown = if seconds.abs() < 1e16 { seconds.to_string() } else { format!("{seconds:?}") };
                    return Err(Error::new("R001", format!("wait takes seconds from 0 to 1e19, and not {shown}")));
                }
                let start = clock::Instant::now();
                while start.elapsed().as_secs_f64() < *seconds {
                    if let Some(limit) = self.1.seconds.filter(|limit| state.start.elapsed().as_secs() >= *limit) {
                        return Err(Error::new("R009", format!("the program took more than {limit} s")));
                    }
                }
                Ok(Value::Unit)
            }
            "exec" | "try_exec" | "exec_in" => Err(state.absent(Effect::Exec, string(args, 0)?)),
            "get" | "post" => Err(state.absent(Effect::Net, string(args, 0)?)),
            "request" => Err(state.absent(Effect::Net, string(args, 1)?)),
            "udp" => Err(state.absent(Effect::Net, "")),
            "sound" | "tone" => Err(state.absent(Effect::Sound, "")),
            "gamepad" | "image" | "picture" | "gl_mesh" | "gl_textured_mesh" => Err(state.absent(Effect::Window, "")),
            // What protects the visitors of a server. A page has none, and nothing in it is a secret for who looks at it.
            "oidc_start" | "oidc_finish" | "jwt_sign" | "jwt_check" | "jwt_from" | "refresh_start" | "refresh_next" | "refresh_end"
            | "random_token" | "random_bytes" | "password_hash" | "password_check" | "hmac_sha256" | "same_secret" | "session_start"
            | "session" | "session_end" | "session_file" | "rate_limit" => {
                state.refused.insert("server");
                Err(refused(format!(
                    "{name} does not work here: it is for a server, and a page in the browser keeps no secrets. The command tanda can"
                )))
            }
            "sqlite" | "postgres" => {
                state.refused.insert("server");
                Err(refused(format!("{name} does not work here: databases are not a part of the page. The command tanda has them")))
            }
            "clock" => Ok(Value::Float(state.start.elapsed().as_secs_f64())),
            // As on a computer where no variable is set.
            "env" => {
                state.refused.insert("env");
                Ok(Value::None)
            }
            "args" => Ok(Value::list(self.1.args.iter().map(Value::str).collect())),
            "stdin" => match &self.1.stdin {
                Some(text) => Ok(Value::str(text)),
                None => Err(no_file("nothing is given to the standard input".into())),
            },
            _ => Err(no_file(format!("the host has no function {name}"))),
        }
    }

    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        let state = &mut *self.state();
        for need in needs {
            match need.effect {
                Effect::Read | Effect::Write => {
                    for path in &need.scope {
                        let folder = path.strip_suffix("/**").unwrap_or(path);
                        if folder.contains(['*', '?']) {
                            return Err(refused(format!("needs takes a file or a folder, and {path:?} is a glob")));
                        }
                        state.place(folder)?;
                    }
                }
                // Refused before the program begins, so that it does not work for nothing.
                Effect::Exec | Effect::Net | Effect::Lib | Effect::Listen | Effect::Window | Effect::Sound => {
                    return Err(state.absent(need.effect, need.scope.first().map_or("", |s| s)))
                }
                Effect::Env | Effect::None => {}
            }
        }
        state.declared = needs.to_vec();
        Ok(())
    }

    fn savepoint(&self) -> usize {
        self.state().history.len()
    }

    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.state().rollback(savepoint);
        Ok(())
    }

    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(self.state().changes())
    }

    fn print(&self, line: &str) {
        let state = &mut *self.state();
        state.size += line.len() + 1;
        if state.size > PRINTED {
            state.dropped += 1;
        } else {
            state.printed.push(line.to_string());
        }
    }
}

impl State {
    /// For programs, the network, windows and sound, which a page does not have.
    fn absent(&mut self, effect: Effect, what: &str) -> Error {
        let (kind, act) = match effect {
            Effect::Exec => ("exec", "start programs"),
            Effect::Lib => ("lib", "call libraries of the system"),
            Effect::Listen => ("listen", "wait for connections"),
            Effect::Window => ("window", "open a window"),
            Effect::Sound => ("sound", "play sound"),
            _ => ("net", "reach other computers"),
        };
        self.refused.insert(kind);
        let what = if what.is_empty() { kind.to_string() } else { format!("{kind}({what:?})") };
        refused(format!("{what} does not work here: a program in the browser cannot {act}, and the command tanda can, when you allow it"))
    }
}

fn not_text(path: &str, instead: &str) -> Error {
    Error::new("R004", format!("{path} is not text in UTF-8 or UTF-16: {instead}"))
}

/// The checker makes sure that this does not happen.
fn wrong() -> Error {
    Error::new("R004", "an argument has another type than the function takes")
}

fn string(args: &[Value], at: usize) -> Result<&str, Error> {
    match args.get(at) {
        Some(Value::Str(text)) => Ok(text),
        _ => Err(wrong()),
    }
}

/// A builtin record. The names of its fields are shared by all of them.
fn record(name: &'static str, fields: Vec<Value>) -> Value {
    type Shape = (Arc<str>, Arc<[Arc<str>]>);
    static SHAPES: OnceLock<Vec<Shape>> = OnceLock::new();
    let shapes = SHAPES.get_or_init(|| {
        let names = |name| match tanda_core::types::record(name) {
            Some(Type::Record(shape)) => shape.fields.iter().map(|(n, _)| n.clone()).collect(),
            _ => Arc::from([]),
        };
        tanda_core::types::RECORDS.iter().map(|(name, _)| (Arc::from(*name), names(name))).collect()
    });
    let (label, names) = shapes.iter().find(|s| *s.0 == *name).cloned().unwrap_or_else(|| (Arc::from(name), Arc::from([])));
    Value::Record(Arc::new(Record { name: Some(label), names, fields }))
}

fn file_record(path: &str, size: usize, time: i64, folder: bool) -> Value {
    let name = name_of(path);
    // As `Path::extension`: `.env` has none.
    let ext = name.rfind('.').filter(|at| *at > 0).map_or("", |at| &name[at + 1..]);
    record(
        "File",
        vec![Value::str(path), Value::str(name), Value::str(ext), Value::Int(size as i64), Value::Int(time), Value::Bool(folder)],
    )
}
