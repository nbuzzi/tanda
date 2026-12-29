//! `files` and `search`: globs over the files as the program sees them, without what git ignores.
use crate::disk::{Id, Seal};
use crate::paths;
use crate::store::failure;
use crate::text::decode;
use crate::tree::{Contents, Data, Found, Tree};
use globset::{GlobBuilder, GlobMatcher};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use regex::{Regex, RegexBuilder};
use std::borrow::Cow;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tanda_core::Error;

pub const HITS: usize = 10_000;
const HIT_BYTES: usize = 64 << 20;

pub struct Item {
    pub shown: String,
    pub file: Contents,
}

/// Where paths are looked up, and what may be read.
pub struct Scope<'a> {
    pub tree: &'a Tree,
    pub root: &'a Path,
    pub resolve: &'a dyn Fn(&str) -> Result<PathBuf, Error>,
    pub may_read: &'a dyn Fn(&Path) -> bool,
    /// An error when the time is over or the run was stopped
    pub in_time: InTime<'a>,
}

pub type InTime<'a> = &'a (dyn Fn() -> Result<(), Error> + Sync);

/// The files that fit, sorted by path. Without glob characters the pattern names a file, or a folder with everything in it.
pub fn files(scope: &Scope, pattern: &str) -> Result<Vec<Item>, Error> {
    let pattern = if cfg!(windows) { Cow::Owned(pattern.replace('\\', "/")) } else { Cow::Borrowed(pattern) };
    let parts: Vec<&str> = pattern.split('/').collect();
    // `app/[id]/page.tsx` is a common name, so brackets that are there as written are not a glob.
    let there = |path: &str| (scope.resolve)(path).and_then(|p| scope.tree.find(&p)).is_ok_and(|f| !matches!(f, Found::Missing));
    let special = |i: usize| parts[i].contains(['*', '?', '{']) || (parts[i].contains('[') && !there(&parts[..=i].join("/")));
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
            let glob = GlobBuilder::new(&rest.join("/")).literal_separator(true).case_insensitive(cfg!(windows)).build();
            Some(glob.map_err(|e| bad(&e.kind().to_string()))?.compile_matcher())
        }
    };
    let base = (scope.resolve)(&folder)?;
    let shown = paths::shown(scope.root, &base);
    match scope.tree.find(&base)? {
        Found::Dir => {}
        Found::File(file) if glob.is_none() => return Ok(vec![Item { shown, file }]),
        Found::Missing => return Err(scope.tree.missing(&base)),
        _ => return Err(Error::new("R010", format!("{shown} is not a folder"))),
    }
    let deep = rest.is_empty() || rest.iter().any(|p| p.contains("**") || p.contains('{'));
    let levels = if deep { usize::MAX } else { rest.len() };
    let prefix = if shown == "." { String::new() } else { format!("{}/", shown.trim_end_matches('/')) };
    let mut walk = Walk { scope, glob, levels, prefix, rules: rules_above(scope.root, &base), out: vec![] };
    walk.folder(&base, "", 1)?;
    walk.out.sort_unstable_by(|a, b| a.shown.cmp(&b.shown));
    Ok(walk.out)
}

/// What git ignores in a folder because of the files above it, the outermost first.
fn rules_above(root: &Path, base: &Path) -> Vec<Gitignore> {
    let above: Vec<&Path> = base.ancestors().skip(1).collect();
    let top = base.ancestors().position(|p| p.join(".git").exists());
    let count = top.unwrap_or_else(|| above.iter().position(|p| *p == root).map_or(0, |i| i + 1));
    let mut rules = vec![];
    if let Some(top) = top.and_then(|i| base.ancestors().nth(i)) {
        rules.push(GitignoreBuilder::new(top).build_global().0);
        rules.push(read_rules(top, &fs::read(top.join(".git/info/exclude")).unwrap_or_default()));
    }
    for folder in above[..count.min(above.len())].iter().rev() {
        if let Ok(bytes) = fs::read(folder.join(".gitignore")) {
            rules.push(read_rules(folder, &bytes));
        }
    }
    rules.retain(|r| !r.is_empty());
    rules
}

/// As git does, a line that is not a pattern is passed over.
fn read_rules(folder: &Path, bytes: &[u8]) -> Gitignore {
    let mut builder = GitignoreBuilder::new(folder);
    for line in String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').lines() {
        let _ = builder.add_line(None, line);
    }
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

struct Walk<'a> {
    scope: &'a Scope<'a>,
    glob: Option<GlobMatcher>,
    levels: usize,
    prefix: String,
    /// The closest one that says something decides.
    rules: Vec<Gitignore>,
    out: Vec<Item>,
}

impl Walk<'_> {
    fn ignored(&self, path: &Path, folder: bool) -> bool {
        self.rules.iter().rev().map(|r| r.matched(path, folder)).find(|m| !m.is_none()).is_some_and(|m| m.is_ignore())
    }

    fn folder(&mut self, folder: &Path, inside: &str, level: usize) -> Result<(), Error> {
        (self.scope.in_time)()?;
        let tree = self.scope.tree;
        let items = tree.list(folder)?;
        let before = self.rules.len();
        if let Some((_, Found::File(file))) = items.iter().find(|(name, _)| name == ".gitignore") {
            let bytes = tree.load(&folder.join(".gitignore"), file)?.0;
            self.rules.push(read_rules(folder, &bytes));
        }
        for (name, found) in items {
            if name == ".git" || (name == "undo" && inside == ".tanda") {
                continue;
            }
            let path = folder.join(&name);
            let name = name.to_string_lossy();
            let shown = if inside.is_empty() { name.into_owned() } else { format!("{inside}/{name}") };
            match found {
                Found::Dir if level < self.levels && !self.ignored(&path, true) => self.folder(&path, &shown, level + 1)?,
                Found::File(_) | Found::Link if self.glob.as_ref().is_none_or(|g| g.is_match(&shown)) && !self.ignored(&path, false) => {
                    let file = match found {
                        Found::File(file) => Some(file),
                        // A link to a file counts as a file. One to a folder is not entered: what is there has its own path.
                        _ => match dunce::canonicalize(&path) {
                            Ok(target) if (self.scope.may_read)(&target) => match tree.find(&target)? {
                                Found::File(file) => Some(file),
                                _ => None,
                            },
                            _ => None,
                        },
                    };
                    let shown = format!("{}{shown}", self.prefix);
                    self.out.extend(file.map(|file| Item { shown, file }));
                }
                _ => {}
            }
        }
        self.rules.truncate(before);
        Ok(())
    }
}

pub struct Hit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

/// The files of the disk that lines were shown of, as they were read
pub type Shown = Vec<(PathBuf, Seal)>;

/// A file that lines were shown of, when it came from the disk
type Seen = Option<(PathBuf, Seal)>;

/// What one thread found: the number of each file with its lines
type PerFile = Vec<(usize, Vec<Hit>, Seen)>;

/// The lines that fit, in the order of the files.
pub fn search(items: Vec<Item>, pattern: &str, max: u64, in_time: InTime) -> Result<(Vec<Hit>, Shown), Error> {
    let bad = |e: regex::Error| {
        Error::new("R004", format!("bad regex {pattern:?}: {}", e.to_string().lines().last().unwrap_or("").trim_start_matches("error: ")))
    };
    let line = RegexBuilder::new(pattern).build().map_err(bad)?;
    // Going over the whole text at once is much faster, except where a pattern asks for the ends of the text.
    let whole = match ["\\A", "\\z", "(?-", "-m", "-R"].iter().any(|p| pattern.contains(p)) {
        true => None,
        false => RegexBuilder::new(pattern).multi_line(true).crlf(true).build().ok(),
    };
    let find = Search {
        line,
        whole,
        max,
        in_time,
        next: AtomicUsize::new(0),
        count: AtomicUsize::new(0),
        size: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(items.len() / 16 + 1);
    let mut parts: PerFile = vec![];
    if threads == 1 {
        parts = find.work(&items)?;
    } else {
        let results: Vec<_> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..threads).map(|_| s.spawn(|| find.work(&items))).collect();
            workers.into_iter().map(|w| w.join().unwrap_or_else(|_| Err(Error::new("R010", "the search broke off")))).collect()
        });
        for result in results {
            parts.extend(result?);
        }
    }
    if find.count.into_inner() > HITS || find.size.into_inner() > HIT_BYTES {
        return Err(Error::new("R009", format!("more than {HITS} lines fit: use a narrower glob or regex")));
    }
    parts.sort_unstable_by_key(|(i, ..)| *i);
    let (mut hits, mut shown) = (vec![], vec![]);
    for (_, found, seen) in parts {
        hits.extend(found);
        shown.extend(seen);
    }
    Ok((hits, shown))
}

struct Search<'a> {
    line: Regex,
    whole: Option<Regex>,
    max: u64,
    in_time: InTime<'a>,
    next: AtomicUsize,
    count: AtomicUsize,
    size: AtomicUsize,
    stop: AtomicBool,
}

impl Search<'_> {
    fn work(&self, items: &[Item]) -> Result<PerFile, Error> {
        let mut out = vec![];
        while !self.stop.load(Ordering::Relaxed) {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else { break };
            let (hits, seen) = (self.in_time)().and_then(|_| self.file(item)).inspect_err(|_| self.stop.store(true, Ordering::Relaxed))?;
            if !hits.is_empty() {
                out.push((i, hits, seen));
            }
        }
        Ok(out)
    }

    fn file(&self, item: &Item) -> Result<(Vec<Hit>, Seen), Error> {
        let read;
        let mut seen = None;
        let bytes: &[u8] = match &item.file.data {
            Data::Memory(bytes) => bytes,
            Data::Disk(path) => {
                let (bytes, id) = self.read(path, &item.shown)?;
                seen = id.map(|id| (path.clone(), Seal::File { len: bytes.len() as u64, hash: None, id: Some(id) }));
                read = bytes;
                &read
            }
        };
        let wide = bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
        if !wide && bytes[..bytes.len().min(8192)].contains(&0) {
            return Ok((vec![], None));
        }
        // Old files in other codings are still worth searching: a letter that cannot be read shows as such.
        let text = decode(bytes).map_or_else(|| String::from_utf8_lossy(bytes), |(text, _)| text);
        let (mut hits, mut at, mut number, mut counted) = (vec![], 0, 1, 0);
        while at < text.len() {
            if let Some(whole) = &self.whole {
                match whole.find_at(&text, at) {
                    Some(found) => at = text[..found.start()].rfind('\n').map_or(0, |i| i + 1).max(at),
                    None => break,
                }
            }
            let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
            let line = text[at..end].strip_suffix('\r').unwrap_or(&text[at..end]);
            if at < text.len() && self.line.is_match(line) {
                number += text[counted..at].bytes().filter(|b| *b == b'\n').count();
                counted = at;
                hits.push(Hit { path: item.shown.clone(), line: number, text: line.to_string() });
                let count = self.count.fetch_add(1, Ordering::Relaxed) + 1;
                let size = self.size.fetch_add(line.len(), Ordering::Relaxed) + line.len();
                if count > HITS || size > HIT_BYTES {
                    self.stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
            at = end + 1;
        }
        Ok((hits, seen))
    }

    /// A binary file is recognized by its beginning, and the rest is not read. A file that is deleted in this moment is empty.
    fn read(&self, path: &Path, shown: &str) -> Result<(Vec<u8>, Option<Id>), Error> {
        let io = |e| failure("read", shown, &e);
        let mut file = match crate::disk::open(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok((vec![], None)),
            file => file.map_err(io)?,
        };
        let id = Id::of(&file);
        let mut bytes = Vec::with_capacity(8192);
        file.by_ref().take(8192).read_to_end(&mut bytes).map_err(io)?;
        if bytes.len() == 8192 && (!bytes.contains(&0) || bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff])) {
            file.take(self.max - 8191).read_to_end(&mut bytes).map_err(io)?;
            if bytes.len() as u64 > self.max {
                return Err(Error::new(
                    "R010",
                    format!("{shown} is larger than {} MB, the limit for one file: leave it out of the glob", self.max >> 20),
                ));
            }
        }
        Ok((bytes, id))
    }
}
