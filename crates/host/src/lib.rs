//! Files, programs, HTTP and the environment, for the builtins of `Run::Host`.
//!
//! Every use has to pass two limits: what the program declared with `needs`, and what the user allowed in `Options`. Changes to files
//! wait in memory until `commit`, or until a program is started. The caller ends a run with `commit`, or with `rollback(0)` after an
//! error, which says what could not be taken back. A host that is dropped without either does the same and says it on stderr.
mod disk;
mod exec;
mod find;
mod grants;
mod net;
mod patch;
mod paths;
mod project;
mod proxy;
mod store;
#[cfg(test)]
mod tests;
mod text;
mod tree;

pub use project::Project;

use grants::{not_allowed, refused, undeclared, Grants, Scope};
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use tanda_core::{Change, Effect, Error, Extern, Host, Need, Type, Value};
use tanda_ffi::Library;
use tree::{Bytes, Found, Part, Tree};

/// What the user allows of one kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Allow {
    #[default]
    Nothing,
    All,
    These(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Options {
    /// The project. It is always readable and, unless `read_only`, writable.
    pub root: PathBuf,
    /// Folders or files outside of it, relative to it or absolute
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub read_only: bool,
    /// Names such as `git`. A path has to be allowed as it is written in the program.
    pub exec: Allow,
    /// Hosts such as `api.github.com` or `*.example.com`
    pub net: Allow,
    pub env: Allow,
    /// Libraries such as `user32`. A path has to be allowed as it is written. Allowing a library is allowing everything.
    pub lib: Allow,
    /// Nothing is written, and `commit` says what would be
    pub plan: bool,
    /// Every change that `commit` gives has its diff. Without it only the lines are counted, which is all that a run shows.
    pub diffs: bool,
    /// For tests: a program that declares more than the user allowed starts, and each use that is not allowed is refused at its time
    pub late: bool,
    /// For the whole run, from `declare` on
    pub seconds: u64,
    /// The largest file or answer that is read
    pub file_bytes: u64,
    /// What `args()` gives
    pub args: Vec<String>,
    /// `stdin()` reads the standard input of this process
    pub stdin: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            root: ".".into(),
            read: vec![],
            write: vec![],
            read_only: false,
            exec: Allow::Nothing,
            net: Allow::Nothing,
            env: Allow::Nothing,
            lib: Allow::Nothing,
            plan: false,
            diffs: true,
            late: false,
            seconds: 60,
            file_bytes: 100 << 20,
            args: vec![],
            stdin: false,
        }
    }
}

pub struct LocalHost {
    options: Options,
    root: PathBuf,
    allowed: Grants,
    declared: RwLock<Grants>,
    /// Where `clock()` counts from
    start: Instant,
    end: RwLock<Instant>,
    tree: RwLock<Tree>,
    printed: Mutex<Vec<String>>,
    started: Mutex<Vec<String>>,
    /// See `refused`
    refused: Mutex<Option<Error>>,
    ways: OnceLock<proxy::Ways>,
    /// Read once, and the same for every call
    input: OnceLock<Result<Value, Error>>,
}

impl LocalHost {
    pub fn new(options: Options) -> Result<LocalHost, Error> {
        let io = |e| store::failure("open", &options.root.display().to_string(), &e);
        let root = dunce::canonicalize(&options.root).map_err(io)?;
        if !root.is_dir() {
            return Err(Error::new("R010", format!("{} is not a folder", options.root.display())));
        }
        Ok(LocalHost {
            allowed: Grants::allowed(&root, &options)?,
            declared: RwLock::new(Grants::none()),
            tree: RwLock::new(Tree::new(&root, options.file_bytes)),
            start: Instant::now(),
            end: RwLock::new(Instant::now() + Duration::from_secs(options.seconds)),
            root,
            options,
            printed: Mutex::default(),
            started: Mutex::default(),
            refused: Mutex::default(),
            ways: OnceLock::new(),
            input: OnceLock::new(),
        })
    }

    /// The lines of `print`, and notes about the run. They are handed over and not copied, so a second call gives what came since.
    pub fn printed(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.printed))
    }

    /// The programs that ran and the libraries that were called. What they did themselves stays done after an error.
    pub fn started(&self) -> Vec<String> {
        lock(&self.started).clone()
    }

    /// The first use that the program declares by its name and the user has not allowed, also when a `try` caught the error. Without
    /// `Options::late` such a program does not start, so nothing that it does afterwards means anything.
    pub fn refused(&self) -> Option<Error> {
        lock(&self.refused).clone()
    }

    /// `named`: the program declares this use by its name, so an error of the grants can only be about what the user allowed.
    fn note(&self, named: bool, error: Error) -> Error {
        if self.options.late && named {
            lock(&self.refused).get_or_insert_with(|| error.clone());
        }
        error
    }

    fn check_path(&self, effect: Effect, path: &Path, allowed: &Scope<PathBuf>, declared: &Scope<PathBuf>) -> Result<(), Error> {
        let shown = self.shown(path);
        let under = |folder: &PathBuf| paths::inside(path, folder);
        grants::check_path(effect, path, &shown, allowed, declared).map_err(|error| {
            let error = match self.options.late && !allowed.has(under) {
                true => grants::path_not_allowed(error, effect, &self.root, path, declared),
                false => error,
            };
            self.note(declared.names(under), error)
        })
    }

    fn check_name(&self, effect: Effect, name: &str, allowed: &Scope<String>, declared: &Scope<String>) -> Result<(), Error> {
        let named = || declared.names(|other| grants::same_name(other, name));
        grants::check_name(effect, name, allowed, declared).map_err(|error| self.note(named(), error))
    }

    fn tree(&self) -> RwLockReadGuard<'_, Tree> {
        self.tree.read().unwrap_or_else(|e| e.into_inner())
    }
    fn change(&self) -> RwLockWriteGuard<'_, Tree> {
        self.tree.write().unwrap_or_else(|e| e.into_inner())
    }
    fn declared(&self) -> RwLockReadGuard<'_, Grants> {
        self.declared.read().unwrap_or_else(|e| e.into_inner())
    }
    fn end(&self) -> Instant {
        *self.end.read().unwrap_or_else(|e| e.into_inner())
    }
    fn left(&self) -> Result<Duration, Error> {
        let left = self.end().saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::new("R009", format!("the program took more than {} s", self.options.seconds)));
        }
        Ok(left)
    }

    fn check_read(&self, path: &Path) -> Result<(), Error> {
        if paths::inside(path, &self.root) {
            return Ok(());
        }
        self.check_path(Effect::Read, path, &self.allowed.read, &self.declared().read)
    }

    fn check_write(&self, path: &Path) -> Result<(), Error> {
        let shown = self.shown(path);
        if self.options.read_only && paths::inside(path, &self.root) {
            let named = self.declared().write.names(|folder| paths::inside(path, folder));
            return Err(self.note(named, refused(format!("cannot write {shown}: the project is read only"))));
        }
        self.check_path(Effect::Write, path, &self.allowed.write, &self.declared().write)?;
        match paths::is_journal(&self.root, path) {
            true => Err(refused(format!("{shown} belongs to tanda undo"))),
            false => Ok(()),
        }
    }

    fn shown(&self, path: &Path) -> String {
        paths::shown(&self.root, path)
    }

    /// The place that a program means. Without `follow` a link at the end stands for itself.
    fn place(&self, tree: &Tree, text: &str, follow: bool) -> Result<PathBuf, Error> {
        paths::resolve(&self.root, text, follow, &self.allowed.shares, &|path| tree.held(path))
    }
    fn readable(&self, tree: &Tree, text: &str) -> Result<PathBuf, Error> {
        let path = self.place(tree, text, true)?;
        self.check_read(&path)?;
        Ok(path)
    }
    fn writable(&self, tree: &Tree, text: &str) -> Result<PathBuf, Error> {
        let path = self.place(tree, text, true)?;
        self.check_write(&path)?;
        Ok(path)
    }
    /// A place with what is there. Finding the place has looked at it, and that look is not made a second time.
    fn found(&self, tree: &Tree, text: &str, write: bool) -> Result<(PathBuf, Found), Error> {
        let (path, seen) = paths::resolve_seen(&self.root, text, true, &self.allowed.shares, &|path| tree.held(path))?;
        if write {
            self.check_write(&path)?;
        } else {
            self.check_read(&path)?;
        }
        let found = tree.find_seen(&path, seen)?;
        Ok((path, found))
    }
    /// For what goes away as a whole. The folders that the user named have to stay.
    fn removable(&self, tree: &Tree, text: &str) -> Result<PathBuf, Error> {
        let path = self.place(tree, text, false)?;
        self.check_write(&path)?;
        match self.allowed.write.has(|folder| paths::inside(folder, &path)) {
            true => Err(refused(format!("{} is a folder that the user named, and has to stay", self.shown(&path)))),
            false => Ok(path),
        }
    }

    fn read(&self, name: &str) -> Result<Bytes, Error> {
        let (bytes, seen) = {
            let tree = self.tree();
            let (path, found) = self.found(&tree, name, false)?;
            let file = match found {
                Found::File(file) => file,
                Found::Dir => {
                    return Err(Error::new("R010", format!("{} is a folder: files({name:?}) lists what is in it", self.shown(&path))))
                }
                Found::Missing => return Err(tree.missing(&path)),
                Found::Link | Found::Other => return Err(Error::new("R010", format!("{} is not a file", self.shown(&path)))),
            };
            tree.load(&path, &file)?
        };
        if let Some((source, seal)) = seen {
            self.change().saw(source, seal)?;
        }
        Ok(bytes)
    }

    fn read_text(&self, name: &str) -> Result<Value, Error> {
        let bytes = self.read(name)?;
        let (text, _) = text::decode(&bytes).ok_or_else(|| not_text(name, "read_bytes reads it"))?;
        Ok(Value::str(text))
    }

    /// Changes the text of a file, with its coding. `found` is what the tree has there, and `make` gets None when the file is not there.
    fn rewrite(
        &self,
        tree: &mut Tree,
        path: &Path,
        found: Found,
        make: impl FnOnce(&str, Option<&str>) -> Result<String, Error>,
    ) -> Result<(), Error> {
        let shown = self.shown(path);
        let bytes = match tree.old_of(path, found.clone())? {
            None => make(&shown, None)?.into_bytes(),
            Some(old) => {
                let (old, coding) = text::decode(&old).ok_or_else(|| not_text(&shown, "write_bytes replaces it"))?;
                text::encode(&make(&shown, Some(&old))?, coding)
            }
        };
        tree.write_over(path, Arc::new(bytes), found)
    }

    fn edit(&self, args: &[Value], all: bool) -> Result<usize, Error> {
        let (name, old, new) = (text(args, 0)?, text(args, 1)?, text(args, 2)?);
        let tree = &mut *self.change();
        let (path, found) = self.found(tree, name, true)?;
        if matches!(found, Found::Missing) {
            return Err(tree.missing(&path));
        }
        let mut count = 0;
        self.rewrite(tree, &path, found, |shown, raw| {
            let (text, found) = text::replace(shown, raw.unwrap_or(""), old, new, all)?;
            count = found;
            Ok(text)
        })?;
        Ok(count)
    }

    fn patch(&self, patch: &str) -> Result<usize, Error> {
        let files = patch::parse(patch)?;
        let tree = &mut *self.change();
        let before = tree.savepoint();
        for file in &files {
            if let Err(e) = self.patch_file(tree, file) {
                tree.rollback(before)?;
                return Err(e);
            }
        }
        Ok(files.len())
    }

    fn patch_file(&self, tree: &mut Tree, file: &patch::FilePatch) -> Result<(), Error> {
        let no = |msg: String| Err(Error::new("R014", format!("line {} of the patch: {msg}", file.line)));
        let there =
            |tree: &Tree, name: &str| -> Result<bool, Error> { Ok(!matches!(tree.find(&self.writable(tree, name)?)?, Found::Missing)) };
        let name = match (&file.from, &file.to) {
            (None, Some(to)) if there(tree, to)? => return no(format!("{to} is new for the patch, and exists already")),
            (None, Some(to)) => to,
            // `--- x.orig` and `+++ x`, as diff writes it
            (Some(from), Some(to)) if from != to && !file.renamed && there(tree, to)? => to,
            (Some(from), _) if !there(tree, from)? => return no(tree.missing(&self.writable(tree, from)?).msg),
            (Some(from), None) => from,
            (Some(from), Some(to)) if from == to => to,
            (Some(from), Some(to)) if file.renamed => {
                let (a, b) = (self.removable(tree, from)?, self.removable(tree, to)?);
                tree.rename(&a, &b)?;
                to
            }
            (Some(from), Some(to)) => return no(format!("it does not say if {from} becomes {to}: add \"rename from\" and \"rename to\"")),
            (None, None) => return no("the file has no name".into()),
        };
        let path = self.writable(tree, name)?;
        if !file.hunks.is_empty() || file.from.is_none() {
            let found = tree.find(&path)?;
            self.rewrite(tree, &path, found, |shown, raw| patch::apply(shown, raw.unwrap_or(""), &file.hunks))?;
        }
        if file.to.is_none() {
            // What is left is empty apart from a BOM.
            if tree.old(&path)?.is_some_and(|left| text::decode(&left).is_none_or(|(text, _)| !text.is_empty())) {
                return no(format!("{name} has more than what the patch deletes"));
            }
            let path = self.removable(tree, name)?;
            tree.remove(&path)?;
        }
        Ok(())
    }

    fn files(&self, pattern: &str) -> Result<Vec<find::Item>, Error> {
        let tree = self.tree();
        let scope = find::Scope {
            tree: &tree,
            root: &self.root,
            resolve: &|text| self.readable(&tree, text),
            may_read: &|path| self.check_read(path).is_ok(),
            until: self.end(),
        };
        find::files(&scope, pattern)
    }

    fn stat(&self, name: &str) -> Result<Value, Error> {
        let tree = self.tree();
        let (path, found) = self.found(&tree, name, false)?;
        let (size, time, folder) = match found {
            Found::File(file) => (file.len, file.time, false),
            Found::Dir => (0, disk::look(&path).ok().flatten().map_or_else(disk::now, |m| disk::time(&m)), true),
            Found::Missing => return Err(tree.missing(&path)),
            Found::Link | Found::Other => return Err(Error::new("R010", format!("{} is not a file or folder", self.shown(&path)))),
        };
        Ok(file_record(&self.shown(&path), size, time, folder))
    }

    fn exists(&self, name: &str) -> Result<bool, Error> {
        let tree = self.tree();
        let path = match self.place(&tree, name, true) {
            Err(e) if e.msg.ends_with(paths::DANGLING) => return Ok(false),
            path => path?,
        };
        self.check_read(&path)?;
        Ok(!matches!(tree.find(&path)?, Found::Missing))
    }

    fn exec(&self, args: &[Value], input: Option<&str>, check: bool) -> Result<Value, Error> {
        let name = text(args, 0)?;
        let Some(Value::List(items)) = args.get(1) else { return Err(wrong()) };
        let list = items.iter().map(|v| if let Value::Str(s) = v { Ok(&**s) } else { Err(wrong()) }).collect::<Result<Vec<_>, _>>()?;
        self.check_name(Effect::Exec, name, &self.allowed.exec, &self.declared().exec)?;
        if self.options.plan {
            return Err(refused(format!(
                "cannot run {name}: this is only a plan, and what a program does cannot be known without running it"
            )));
        }
        let time = self.left()?;
        self.change().starts()?;
        let out = exec::run(&self.root, name, &list, input, time, || lock(&self.started).push(name.to_string()));
        self.change().started_ended();
        let out = out?;
        if check {
            exec::check(name, &out)?;
        }
        Ok(record("Out", vec![Value::Int(out.code), Value::str(out.out), Value::str(out.err)]))
    }

    /// The clock cannot stop a function of a library, so it is only looked at before.
    fn library(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        let lib = &*function.lib;
        let declared = self.declared().lib.clone();
        let named = || declared.names(|d| *d == grants::library(lib));
        grants::check_library(lib, &self.allowed.lib, &declared).map_err(|e| self.note(named(), e))?;
        if self.options.plan {
            return Err(refused(format!(
                "cannot call {}: this is only a plan, and what a library does cannot be known without calling it",
                function.name
            )));
        }
        self.left()?;
        self.change().starts()?;
        let path = self.root.join(lib);
        let library = if tanda_ffi::is_path(lib) { Library::File(&path) } else { Library::Name(lib) };
        let result = tanda_ffi::call(library, function, args, || {
            let mut started = lock(&self.started);
            if !started.iter().any(|s| s == lib) {
                started.push(lib.to_string());
            }
        });
        self.change().started_ended();
        result
    }

    fn http(&self, address: &str, ask: net::Ask) -> Result<Value, Error> {
        if self.options.plan && !ask.method.is_safe() {
            let method = &ask.method;
            return Err(refused(format!("cannot send a {method}: this is only a plan, and it would change something somewhere else")));
        }
        let declared = self.declared().net.clone();
        let ways = self.ways.get_or_init(proxy::Ways::of_environment);
        let way = |url: &url::Url| {
            let (host, port) = net::place(url)?;
            if !self.allowed.net.has(|r| r.allows(&host, port)) {
                let name = if url.port().is_some() { format!("{host}:{port}") } else { host.clone() };
                let error = not_allowed(format!("cannot reach {name}: the user has not allowed it"), Effect::Net, &name);
                return Err(self.note(declared.names(|r| r.allows(&host, port)), error));
            }
            if !declared.has(|r| r.allows(&host, port)) {
                return Err(undeclared(Effect::Net, &host, &declared));
            }
            // The program does not know the proxy, so only the user is asked for it. A run starts without that, and there `try` catches the
            // error, so it is no use to note.
            ways.to(url, |host, port| self.allowed.net.has(|r| r.allows(host, port)))
        };
        let resp = net::fetch(address, ask, &way, self.options.file_bytes, self.left()?)?;
        let headers = resp.headers.into_iter().map(|(k, v)| (tanda_core::value::Key(Value::str(k)), Value::str(v))).collect();
        Ok(record("Resp", vec![Value::Int(resp.status), Value::str(resp.body), Value::Map(Arc::new(headers))]))
    }

    fn post(&self, args: &[Value]) -> Result<Value, Error> {
        let (address, body, headers) = (text(args, 0)?, text(args, 1)?, texts(args, 2)?);
        self.http(address, net::Ask { method: net::Method::POST, body: Some(body), headers: &headers, any_status: false })
    }

    fn request(&self, args: &[Value]) -> Result<Value, Error> {
        let (method, address, body, headers) = (text(args, 0)?, text(args, 1)?, text(args, 2)?, texts(args, 3)?);
        let body = Some(body).filter(|b| !b.is_empty());
        self.http(address, net::Ask { method: net::method(method)?, body, headers: &headers, any_status: true })
    }

    fn stdin(&self) -> Result<Value, Error> {
        if !self.options.stdin {
            return Err(Error::new("R010", "this program has no standard input: only one that is run with tanda FILE or tanda -e has"));
        }
        if std::io::stdin().is_terminal() {
            return Err(Error::new("R010", "nothing is given to the standard input: use a pipe, or < FILE"));
        }
        self.input_text(std::io::stdin())
    }

    /// Whoever writes the input may never end it, so it is read apart and waited for until the time is over.
    fn input_text(&self, from: impl Read + Send + 'static) -> Result<Value, Error> {
        let max = self.options.file_bytes;
        let (send, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = vec![];
            let _ = send.send(from.take(max.saturating_add(1)).read_to_end(&mut bytes).map(|_| bytes));
        });
        let bytes = match wait.recv_timeout(self.left()?) {
            Ok(read) => read.map_err(|e| Error::new("R010", format!("cannot read the standard input: {e}")))?,
            Err(_) => return Err(self.left().err().unwrap_or_else(|| Error::new("R010", "cannot read the standard input"))),
        };
        if bytes.len() as u64 > max {
            return Err(Error::new("R010", format!("the standard input has more than {} MB", max >> 20)));
        }
        let (text, _) = text::decode(&bytes).ok_or_else(|| Error::new("R004", "the standard input is not text in UTF-8 or UTF-16"))?;
        Ok(Value::str(text))
    }

    fn env(&self, name: &str) -> Result<Value, Error> {
        self.check_name(Effect::Env, name, &self.allowed.env, &self.declared().env)?;
        if name.is_empty() || name.contains(['=', '\0']) {
            return Ok(Value::None);
        }
        match std::env::var_os(name).map(|v| v.into_string()) {
            None => Ok(Value::None),
            Some(Ok(value)) => Ok(Value::some(Value::str(value))),
            Some(Err(_)) => Err(Error::new("R004", format!("the variable {name} is not valid text"))),
        }
    }
}

impl Host for LocalHost {
    fn call(&self, name: &str, args: &[Value], _types: &[Type]) -> Result<Value, Error> {
        let unit = |()| Value::Unit;
        let count = |n: usize| Value::Int(n as i64);
        match name {
            "read" => self.read_text(text(args, 0)?),
            "read_bytes" => self.read(text(args, 0)?).map(Value::Bytes),
            "exists" => self.exists(text(args, 0)?).map(Value::Bool),
            "stat" => self.stat(text(args, 0)?),
            "files" => {
                let items = self.files(text(args, 0)?)?;
                Ok(Value::list(items.iter().map(|i| file_record(&i.shown, i.file.len, i.file.time, false)).collect()))
            }
            "search" => {
                let items = self.files(text(args, 0)?)?;
                let hits = find::search(items, text(args, 1)?, self.options.file_bytes, self.end())?;
                Ok(Value::list(
                    hits.into_iter().map(|h| record("Hit", vec![Value::str(h.path), count(h.line), Value::str(h.text)])).collect(),
                ))
            }
            "write" | "append" => {
                let new = text(args, 1)?;
                let mut tree = self.change();
                let (path, found) = self.found(&tree, text(args, 0)?, true)?;
                let make = |old: &str| if name == "write" { text::like(old, new) } else { [old, &text::like(old, new)].concat() };
                self.rewrite(&mut tree, &path, found, |_, old| Ok(make(old.unwrap_or("")))).map(unit)
            }
            "write_bytes" => {
                let Some(Value::Bytes(bytes)) = args.get(1) else { return Err(wrong()) };
                let mut tree = self.change();
                let path = self.writable(&tree, text(args, 0)?)?;
                tree.old(&path)?;
                tree.write(&path, bytes.clone()).map(unit)
            }
            "edit" => self.edit(args, false).map(|_| Value::Unit),
            "edit_all" => self.edit(args, true).map(count),
            "patch" => self.patch(text(args, 0)?).map(count),
            "remove" | "remove_all" => {
                let mut tree = self.change();
                let path = self.removable(&tree, text(args, 0)?)?;
                match name {
                    "remove" => tree.remove(&path).map(unit),
                    _ => tree.remove_all(&path).map(count),
                }
            }
            "rename" => {
                let mut tree = self.change();
                let (from, to) = (self.removable(&tree, text(args, 0)?)?, self.removable(&tree, text(args, 1)?)?);
                tree.rename(&from, &to).map(unit)
            }
            "copy" => {
                let mut tree = self.change();
                let (from, to) = (self.readable(&tree, text(args, 0)?)?, self.writable(&tree, text(args, 1)?)?);
                tree.copy(&from, &to).map(unit)
            }
            "exec" => self.exec(args, None, true),
            "try_exec" => self.exec(args, None, false),
            "exec_in" => self.exec(args, Some(text(args, 2)?), true),
            "get" => self.http(text(args, 0)?, net::Ask { method: net::Method::GET, body: None, headers: &[], any_status: false }),
            "post" => self.post(args),
            "request" => self.request(args),
            "env" => self.env(text(args, 0)?),
            "args" => Ok(Value::list(self.options.args.iter().map(Value::str).collect())),
            "clock" => Ok(Value::Float(self.start.elapsed().as_secs_f64())),
            "stdin" => self.input.get_or_init(|| self.stdin()).clone(),
            _ => Err(Error::new("R010", format!("the host has no function {name}"))),
        }
    }

    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.library(function, args)
    }

    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        let declared = self.allowed.declared(&self.root, needs, self.options.late)?;
        *self.declared.write().unwrap_or_else(|e| e.into_inner()) = declared;
        *self.end.write().unwrap_or_else(|e| e.into_inner()) = Instant::now() + Duration::from_secs(self.options.seconds);
        Ok(())
    }

    fn savepoint(&self) -> usize {
        self.tree().savepoint()
    }

    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.change().rollback(savepoint)
    }

    fn commit(&self) -> Result<Vec<Change>, Error> {
        if self.options.plan {
            return self.tree().preview(self.options.diffs);
        }
        let (changes, note) = self.change().commit(self.options.diffs)?;
        lock(&self.printed).extend(note);
        Ok(changes)
    }

    fn print(&self, line: &str) {
        lock(&self.printed).push(line.to_string());
    }
}

impl Drop for LocalHost {
    fn drop(&mut self) {
        let tree = self.tree.get_mut().unwrap_or_else(|e| e.into_inner());
        if tree.has_written() {
            if let Err(e) = tree.rollback(0) {
                eprintln!("{}", e.msg);
            }
        }
    }
}

/// Takes back the last run that wrote in this project, when its files are still as it left them, and says what changed.
pub fn undo(root: &Path) -> Result<Vec<Change>, Error> {
    let root = dunce::canonicalize(root).map_err(|e| store::failure("open", &root.display().to_string(), &e))?;
    let part = |path: &Option<PathBuf>| -> Option<Part> { path.as_ref().map(|p| tree::part_of(p, u64::MAX)) };
    store::undo(&root, |files| {
        files.iter().map(|f| tree::change(&root, &f.path, None, part(&f.now).as_ref(), part(&f.back).as_ref(), true)).collect()
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn not_text(path: &str, instead: &str) -> Error {
    Error::new("R004", format!("{path} is not text in UTF-8 or UTF-16: {instead}"))
}

/// The checker makes sure that this does not happen.
fn wrong() -> Error {
    Error::new("R004", "an argument has another type than the function takes")
}

fn text(args: &[Value], at: usize) -> Result<&str, Error> {
    match args.get(at) {
        Some(Value::Str(text)) => Ok(text),
        _ => Err(wrong()),
    }
}

fn texts(args: &[Value], at: usize) -> Result<Vec<(&str, &str)>, Error> {
    let Some(Value::Map(map)) = args.get(at) else { return Err(wrong()) };
    let pairs = map.iter().map(|(k, v)| match (&k.0, v) {
        (Value::Str(k), Value::Str(v)) => Ok((&**k, &**v)),
        _ => Err(wrong()),
    });
    pairs.collect()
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
    Value::Record(Arc::new(tanda_core::value::Record { name: Some(label), names, fields }))
}

fn file_record(shown: &str, size: u64, time: u64, folder: bool) -> Value {
    let name = shown.rsplit('/').next().unwrap_or(shown);
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("");
    let seconds = (time / 1_000_000_000) as i64;
    record(
        "File",
        vec![Value::str(shown), Value::str(name), Value::str(ext), Value::Int(size as i64), Value::Int(seconds), Value::Bool(folder)],
    )
}
