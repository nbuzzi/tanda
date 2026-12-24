//! Files, programs, HTTP and the environment, for the builtins of `Run::Host`.
//!
//! Every use has to pass two limits: what the program declared with `needs`, and what the user allowed in `Options`. Changes to files
//! wait in memory until `commit`, `save()` or the start of a program. The caller ends a run with `commit`, or with `take_back` after an
//! error, which says what could not be taken back. A host that is dropped without either does the same and says it on stderr.
mod disk;
mod exec;
mod find;
mod grants;
mod net;
mod patch;
mod paths;
mod project;
mod store;
#[cfg(test)]
mod tests;
mod text;
mod tree;
mod written;

pub use project::Project;

use grants::{not_allowed, refused, undeclared, Grants, Scope};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use tanda_core::foreign::Closing;
use tanda_core::{Change, Effect, End, Error, Extern, Host, Need, Type, Value};
use tanda_ffi::{Address, Library};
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
    /// For the whole run, from `declare` on. None is no limit.
    pub seconds: Option<u64>,
    /// The largest file or answer that is read
    pub file_bytes: u64,
    /// What `args()` gives
    pub args: Vec<String>,
    /// `stdin()` reads the standard input of this process
    pub stdin: bool,
    /// Everything is taken back at the end, as after a test, so `save()` makes nothing final.
    pub hold: bool,
    /// Takes each line of `print` when it comes. Without it they are kept for `printed`.
    pub live: Option<fn(&str)>,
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
            seconds: Some(60),
            file_bytes: 100 << 20,
            args: vec![],
            stdin: false,
            hold: false,
            live: None,
        }
    }
}

/// So much of what a run without a limit of time prints is kept. Then the oldest lines go.
const KEPT: usize = 10 << 20;

/// What was printed
#[derive(Default)]
struct Lines {
    list: VecDeque<String>,
    bytes: usize,
    /// So many lines are gone.
    gone: usize,
    /// They went out as they came.
    live: bool,
    /// The notes of `save()`, each one once
    notes: Vec<String>,
}

impl Lines {
    fn add(&mut self, line: &str, options: &Options) {
        if let Some(show) = options.live {
            self.live = true;
            return show(line);
        }
        // Also an empty line takes room.
        const EACH: usize = std::mem::size_of::<String>();
        self.bytes += line.len() + EACH;
        self.list.push_back(line.to_string());
        while options.seconds.is_none() && self.bytes > KEPT && self.list.len() > 1 {
            self.bytes -= self.list.pop_front().map_or(0, |line| line.len() + EACH);
            self.gone += 1;
        }
    }
}

/// A library with a `closing fn` that was called and is not closed
#[derive(Clone)]
struct Open {
    closing: Arc<Closing>,
    close: Address,
}

/// Which run a library belongs to. The number of the library is the one of `Address::library`.
static OWNERS: Mutex<BTreeMap<usize, u64>> = Mutex::new(BTreeMap::new());

/// How a run is stopped from outside, by Ctrl+C or a client that cancels it.
#[derive(Default)]
struct Halt {
    state: Mutex<HaltState>,
    news: Condvar,
}

#[derive(Default)]
struct HaltState {
    /// When it was
    stopped: Option<Instant>,
    /// The libraries that belong to this run
    open: Vec<Open>,
    /// Calls that run a program at this moment
    running: usize,
}

/// A program runs as long as this is there.
struct Running<'a>(&'a Halt);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        lock(&self.0.state).running -= 1;
        self.0.news.notify_all();
    }
}

/// When a run is stopped, the programs that it started get this long to be gone. They are killed, so they need much less.
const LAST: Duration = Duration::from_secs(10);
/// And this long is for closing its libraries, all of them together, with the function that still runs. Windows ends a process about 5 s
/// after its console was closed.
const CLOSING: Duration = Duration::from_secs(3);

fn stopped() -> Error {
    Error::new("R009", "stopped")
}

/// By library and name
type Functions = HashMap<Arc<str>, HashMap<Arc<str>, Address>>;

pub struct LocalHost {
    options: Options,
    root: PathBuf,
    allowed: Grants,
    declared: RwLock<Grants>,
    /// Where `clock()` counts from
    start: Instant,
    end: RwLock<Option<Instant>>,
    halt: Arc<Halt>,
    tree: RwLock<Tree>,
    printed: Mutex<Lines>,
    started: Mutex<Vec<String>>,
    agent: OnceLock<ureq::Agent>,
    /// Functions of libraries that were looked at, and `written::changes` at that moment
    found: Mutex<(u64, Functions)>,
    /// The function that closes each library that was called
    closers: Mutex<HashMap<Arc<str>, Address>>,
    /// Which run it is among those of this process
    number: u64,
    /// An error of writing at the end of the program, before its libraries were closed
    unwritten: Mutex<Option<Error>>,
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
        let allowed = Grants::allowed(&root, &options)?;
        let mut tree = Tree::new(&root, options.file_bytes);
        tree.watch(allowed.lib != Scope::Nothing);
        Ok(LocalHost {
            allowed,
            number: tree.number(),
            unwritten: Mutex::default(),
            declared: RwLock::new(Grants::none()),
            tree: RwLock::new(tree),
            start: Instant::now(),
            end: RwLock::new(end_of(options.seconds)),
            halt: Arc::default(),
            root,
            options,
            printed: Mutex::default(),
            started: Mutex::default(),
            agent: OnceLock::new(),
            found: Mutex::default(),
            closers: Mutex::default(),
            input: OnceLock::new(),
        })
    }

    /// The lines of `print`, and notes about the run.
    pub fn printed(&self) -> Vec<String> {
        let lines = lock(&self.printed);
        let gone = (lines.gone > 0).then(|| format!("... {} earlier lines are gone", lines.gone));
        gone.into_iter().chain(lines.list.iter().cloned()).collect()
    }
    /// Were there lines that went out as they were printed?
    pub fn is_live(&self) -> bool {
        lock(&self.printed).live
    }

    /// The programs that ran and the libraries that were called, each one once. What they did themselves stays done after an error.
    pub fn started(&self) -> Vec<String> {
        lock(&self.started).clone()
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
    /// The time that is left for the run, or None when it has no limit. It is an error when the time is over and when the run was
    /// stopped. Whoever waits for something asks here before, and again every now and then, at least 20 times a second.
    fn left(&self) -> Result<Option<Duration>, Error> {
        if lock(&self.halt.state).stopped.is_some() {
            return Err(stopped());
        }
        let Some(end) = *self.end.read().unwrap_or_else(|e| e.into_inner()) else { return Ok(None) };
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::new("R009", format!("the program took more than {} s", self.options.seconds.unwrap_or(0))));
        }
        Ok(Some(left))
    }

    /// For a file that another program is using, a call waits as long as the run may go on. What takes changes back does not end early.
    fn patience(&self) -> disk::While {
        let (halt, end) = (self.halt.clone(), *self.end.read().unwrap_or_else(|e| e.into_inner()));
        disk::wait_while(Rc::new(move || lock(&halt.state).stopped.is_none() && end.is_none_or(|end| Instant::now() < end)))
    }

    /// What was changed by the parts of the run that ended with `save()`. No error takes it back.
    pub fn saved(&self) -> Vec<Change> {
        self.tree().saved()
    }

    /// Takes back what the run changed since the last `save()`, or everything in a test. For the end of a run.
    pub fn take_back(&self) -> Result<(), Error> {
        let done = self.change().take_back();
        match (lock(&self.unwritten).take(), done) {
            (Some(e), Err(more)) => Err(Error::new(e.code, format!("{}; {}", e.msg, more.msg))),
            (Some(e), Ok(())) => Err(e),
            (None, done) => done,
        }
    }

    /// Stops the run from outside. The programs that it started are stopped, with everything that they started, and then its changes
    /// are taken back as with `take_back`. From here on it starts nothing and writes nothing.
    pub fn stop(&self) -> Result<(), Error> {
        self.interrupt();
        // A program that does not even go when it is killed must not hold up the end.
        self.wait_after_stop(LAST, |state| state.running > 0);
        // The thread of the run closes its libraries, and nobody else may do that for it. They may still have files open that are taken back.
        self.wait_after_stop(CLOSING, |state| !state.open.is_empty());
        self.change().close()
    }

    /// The first half of `stop`: what waits in the run gives up, and what is already writing goes on.
    pub fn interrupt(&self) {
        lock(&self.halt.state).stopped.get_or_insert_with(Instant::now);
        self.halt.news.notify_all();
    }

    /// Waits while `busy`, at most until so long after the stop. Several runs that are stopped together have the same time.
    fn wait_after_stop(&self, time: Duration, busy: impl FnMut(&mut HaltState) -> bool) {
        let state = lock(&self.halt.state);
        let left = time.saturating_sub(state.stopped.map_or(Duration::ZERO, |at| at.elapsed()));
        drop(self.halt.news.wait_timeout_while(state, left, busy));
    }

    /// The libraries that have a `closing fn` and are not closed: after `stop`, those that did not come back in time.
    pub fn not_closed(&self) -> Vec<String> {
        lock(&self.halt.state).open.iter().map(|open| open.closing.lib.to_string()).collect()
    }

    fn running(&self) -> Result<Running<'_>, Error> {
        let mut state = lock(&self.halt.state);
        if state.stopped.is_some() {
            return Err(stopped());
        }
        state.running += 1;
        Ok(Running(&self.halt))
    }

    /// Notes a program or library that is about to do something.
    fn starts(&self, name: &str) {
        let mut started = lock(&self.started);
        if !started.iter().any(|s| s == name) {
            started.push(name.to_string());
        }
    }

    fn note(&self, note: Option<String>) {
        let mut printed = lock(&self.printed);
        // The same one may come after each `save()`.
        if let Some(note) = note.filter(|note| !printed.notes.contains(note)) {
            printed.add(&note, &self.options);
            printed.notes.push(note);
        }
    }

    fn wait(&self, args: &[Value]) -> Result<Value, Error> {
        let Some(Value::Float(seconds)) = args.first() else { return Err(wrong()) };
        let Ok(time) = Duration::try_from_secs_f64(*seconds) else {
            return Err(Error::new("R001", format!("wait takes seconds from 0 on, and not {seconds}")));
        };
        let end = Instant::now().checked_add(time);
        loop {
            let left = self.left()?;
            let mine = end.map(|end| end.saturating_duration_since(Instant::now()));
            if mine.is_some_and(|mine| mine.is_zero()) {
                return Ok(Value::Unit);
            }
            // A stop wakes it up at once.
            let pause = [left, mine].into_iter().flatten().min().unwrap_or(LAST);
            let state = lock(&self.halt.state);
            drop(self.halt.news.wait_timeout_while(state, pause, |state| state.stopped.is_none()));
        }
    }

    fn check_read(&self, path: &Path) -> Result<(), Error> {
        if paths::inside(path, &self.root) {
            return Ok(());
        }
        grants::check_path(Effect::Read, path, &self.shown(path), &self.allowed.read, &self.declared().read)
    }

    fn check_write(&self, path: &Path) -> Result<(), Error> {
        let shown = self.shown(path);
        if self.options.read_only && paths::inside(path, &self.root) {
            return Err(refused(format!("cannot write {shown}: the project is read only")));
        }
        grants::check_path(Effect::Write, path, &shown, &self.allowed.write, &self.declared().write)?;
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
        paths::resolve(&self.root, text, follow, &|path| tree.held(path))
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
            let path = self.readable(&tree, name)?;
            let file = match tree.find(&path)? {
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

    /// Changes the text of a file, with its coding. `make` gets None when the file is not there.
    fn rewrite(&self, tree: &mut Tree, path: &Path, make: impl FnOnce(&str, Option<&str>) -> Result<String, Error>) -> Result<(), Error> {
        let shown = self.shown(path);
        let bytes = match tree.old(path)? {
            None => make(&shown, None)?.into_bytes(),
            Some(old) => {
                let (old, coding) = text::decode(&old).ok_or_else(|| not_text(&shown, "write_bytes replaces it"))?;
                text::encode(&make(&shown, Some(&old))?, coding)
            }
        };
        tree.write(path, Arc::new(bytes))
    }

    fn edit(&self, args: &[Value], all: bool) -> Result<usize, Error> {
        let (name, old, new) = (text(args, 0)?, text(args, 1)?, text(args, 2)?);
        let tree = &mut *self.change();
        let path = self.writable(tree, name)?;
        if matches!(tree.find(&path)?, Found::Missing) {
            return Err(tree.missing(&path));
        }
        let mut count = 0;
        self.rewrite(tree, &path, |shown, raw| {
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
            self.rewrite(tree, &path, |shown, raw| patch::apply(shown, raw.unwrap_or(""), &file.hunks))?;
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
            in_time: &|| self.left().map(drop),
        };
        find::files(&scope, pattern)
    }

    fn stat(&self, name: &str) -> Result<Value, Error> {
        let tree = self.tree();
        let path = self.readable(&tree, name)?;
        let (size, time, folder) = match tree.find(&path)? {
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
        grants::check_name(Effect::Exec, name, &self.allowed.exec, &self.declared().exec)?;
        if self.options.plan {
            return Err(refused(format!(
                "cannot run {name}: this is only a plan, and what a program does cannot be known without running it"
            )));
        }
        // Until the end of this function, so that whoever stops the run finds everything in its place.
        let _running = self.running()?;
        let time = self.left()?;
        self.change().flush(&|| self.left().map(drop))?;
        let limits = exec::Limits { time, stopped: &|| lock(&self.halt.state).stopped.is_some() };
        let out = exec::run(&self.root, name, &list, input, limits, || self.starts(name));
        self.change().started_ended();
        written::changed();
        let out = out?;
        if check {
            exec::check(name, &out)?;
        }
        Ok(record("Out", vec![Value::Int(out.code), Value::str(out.out), Value::str(out.err)]))
    }

    /// The user allowed the library that was there, and not one that a program makes. The library may load others from its own folder, so those
    /// count as well. `path` is the file without links on the way to it.
    fn loading(&self, file: &str, path: PathBuf) -> Result<written::Loading, Error> {
        // The file itself, and the link that may lead to it
        let places = [self.library_file(file, true)?, path];
        let run = self.tree().number();
        let clash = match written::load(run, &places) {
            Ok(loading) => return Ok(loading),
            Err(clash) => clash,
        };
        let (who, when) = match clash.own {
            true => ("this run", "Another run may call it"),
            false => ("another run that has not ended", "Call it when that run is over"),
        };
        let what = match clash.beside {
            true => format!("{} beside it, which it may load", self.shown(&clash.path)),
            false => "it".into(),
        };
        Err(refused(format!(
            "cannot load the library {file}: {who} has written {what}, and the user allowed what was there before. {when}"
        )))
    }

    fn library_file(&self, file: &str, follow: bool) -> Result<PathBuf, Error> {
        paths::resolve(&self.root, file, follow, &|_| None).map_err(|e| Error::new("R012", e.msg))
    }

    /// The clock cannot stop a function of a library, so it is only looked at before.
    fn library(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        let lib = &*function.lib;
        grants::check_library(lib, &self.allowed.lib, &self.declared().lib)?;
        if self.options.plan {
            return Err(refused(format!(
                "cannot call {}: this is only a plan, and what a library does cannot be known without calling it",
                function.name
            )));
        }
        self.left()?;
        {
            let _patience = self.patience();
            self.change().flush(&|| self.left().map(drop))?;
        }
        let result = self.function(function).and_then(|address| {
            self.takes(function, address)?;
            self.starts(lib);
            let result = tanda_ffi::enter(address, function, args);
            // It was the closing one, or the first call was refused before it entered the library.
            if let Some(closing) = function.closing.as_ref().filter(|closing| !closing.is_owed()) {
                self.gives_back(closing);
            }
            result
        });
        self.change().started_ended();
        result
    }

    /// From the first call to its closing, a library with a `closing fn` belongs to one run of this process. Otherwise one run would close it for
    /// another. This happens under the lock of a stop: whoever stops the run finds here all that has to be closed, and nothing comes after it.
    fn takes(&self, function: &Extern, address: Address) -> Result<(), Error> {
        let library = address.library();
        let mut state = lock(&self.halt.state);
        if state.stopped.is_some() {
            return Err(stopped());
        }
        let mut owners = lock(&OWNERS);
        if owners.get(&library).is_some_and(|run| *run != self.number) {
            return Err(Error::new("R012", format!("another program is using {}", function.lib)));
        }
        let Some(closing) = &function.closing else { return Ok(()) };
        if !state.open.iter().any(|open| Arc::ptr_eq(&open.closing, closing)) {
            let close = if closes(function) { Some(address) } else { lock(&self.closers).get(&function.lib).copied() };
            state.open.push(Open { closing: closing.clone(), close: close.ok_or_else(wrong)? });
            owners.insert(library, self.number);
        }
        Ok(())
    }

    /// The library was closed, or nothing of it was ever entered.
    fn gives_back(&self, closing: &Arc<Closing>) {
        let mut state = lock(&self.halt.state);
        state.open.retain(|open| !Arc::ptr_eq(&open.closing, closing));
        // A program may have two names for one library, each with a function that closes it.
        let ours = |library: &usize| state.open.iter().any(|open| open.close.library() == *library);
        lock(&OWNERS).retain(|library, run| *run != self.number || ours(library));
        self.halt.news.notify_all();
    }

    /// On the thread that made the calls, and also after a stop. The one that was called first comes last.
    fn close_libraries(&self, how: End) {
        let open = lock(&self.halt.state).open.clone();
        if open.is_empty() {
            return;
        }
        let going = || self.left().map(drop);
        // As before each call of a library. After an error or a stop nothing more is written.
        if how == End::Good && going().is_ok() {
            let _patience = self.patience();
            if let Err(e) = self.change().flush(&going) {
                *lock(&self.unwritten) = Some(e);
            }
        }
        let marks: Vec<_> = open.iter().map(|open| open.closing.clone()).collect();
        for closing in tanda_core::foreign::owed(&marks) {
            let Some(open) = open.iter().find(|open| Arc::ptr_eq(&open.closing, &closing)) else { continue };
            // Nobody looks at its result, and it has no arguments that could be wrong.
            let _ = tanda_ffi::enter(open.close, &closing.function(), &mut []);
            self.gives_back(&closing);
        }
        marks.iter().for_each(|closing| self.gives_back(closing));
        self.change().started_ended();
    }

    /// Finds the function, and looks at its library again only when files have changed.
    fn function(&self, function: &Extern) -> Result<Address, Error> {
        let (lib, now) = (&function.lib, written::changes());
        let known = |(before, found): &(u64, Functions)| found.get(lib)?.get(&function.name).filter(|_| *before == now).copied();
        if let Some(address) = known(&lock(&self.found)) {
            return Ok(address);
        }
        // The one that closes a library was found before the first call. What has happened to the file since then changes nothing.
        if let Some(address) = lock(&self.closers).get(lib).filter(|_| closes(function)) {
            return Ok(*address);
        }
        // Noted before it is loaded, so that a run that is stopped meanwhile names it too.
        let noted = lock(&self.started).iter().any(|s| **s == **lib);
        let mut runs = |runs| match runs {
            true => self.starts(lib),
            false if noted => {}
            false => lock(&self.started).retain(|s| **s != **lib),
        };
        let (going, began) = (|| self.left().map(drop), Instant::now());
        let found = if tanda_ffi::is_path(lib) {
            let file = tanda_core::foreign::whole(lib);
            // What is looked at is what is loaded. Windows itself reads `link/../x` as `x`, wherever the link leads.
            let path = self.library_file(&file, false)?;
            let _loading = self.loading(&file, path.clone())?;
            tanda_ffi::find(Library::File(&path), function, &mut runs, &going)?
        } else {
            tanda_ffi::find(Library::Name(lib), function, &mut runs, &going)?
        };
        if let Some(closing) = found.closing {
            lock(&self.closers).entry(lib.clone()).or_insert(closing);
        }
        let mut known = lock(&self.found);
        if known.0 != now {
            *known = (now, Functions::default());
        }
        known.1.entry(lib.clone()).or_default().insert(function.name.clone(), found.function);
        drop(known);
        // Windows lets no thread begin while it loads a library, so a Ctrl+C from then only arrives now. A new thread gets its turn after
        // the one of that key, which then has a moment to say it.
        if cfg!(windows) && began.elapsed() >= Duration::from_millis(100) {
            let _ = std::thread::Builder::new().spawn(|| {}).map(|thread| thread.join());
            std::thread::sleep(Duration::from_millis(50));
        }
        // Loading may take long. After a stop, or when the time is over, nothing of it is called.
        self.left()?;
        Ok(found.function)
    }

    fn http(&self, address: &str, ask: net::Ask) -> Result<Value, Error> {
        if self.options.plan && !ask.method.is_safe() {
            let method = &ask.method;
            return Err(refused(format!("cannot send a {method}: this is only a plan, and it would change something somewhere else")));
        }
        let declared = self.declared().net.clone();
        let allowed = |url: &url::Url| {
            let (host, port) = net::place(url)?;
            if !self.allowed.net.has(|r| r.allows(&host, port)) {
                let name = if url.port().is_some() { format!("{host}:{port}") } else { host };
                return Err(not_allowed(format!("cannot reach {name}: the user has not allowed it"), Effect::Net, &name));
            }
            match declared.has(|r| r.allows(&host, port)) {
                true => Ok(()),
                false => Err(undeclared(Effect::Net, &host, &declared)),
            }
        };
        let resp = net::fetch(self.agent.get_or_init(net::agent), address, ask, &allowed, self.options.file_bytes, self.left()?)?;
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
        let look = Duration::from_millis(50);
        let bytes = loop {
            match wait.recv_timeout(self.left()?.map_or(look, |left| left.min(look))) {
                Ok(read) => break read.map_err(|e| Error::new("R010", format!("cannot read the standard input: {e}")))?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Error::new("R010", "cannot read the standard input")),
            }
        };
        if bytes.len() as u64 > max {
            return Err(Error::new("R009", format!("the standard input has more than {} MB", max >> 20)));
        }
        let (text, _) = text::decode(&bytes).ok_or_else(|| Error::new("R004", "the standard input is not text in UTF-8 or UTF-16"))?;
        Ok(Value::str(text))
    }

    fn env(&self, name: &str) -> Result<Value, Error> {
        grants::check_name(Effect::Env, name, &self.allowed.env, &self.declared().env)?;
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
        let _patience = self.patience();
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
                let hits = find::search(items, text(args, 1)?, self.options.file_bytes, &|| self.left().map(drop))?;
                Ok(Value::list(
                    hits.into_iter().map(|h| record("Hit", vec![Value::str(h.path), count(h.line), Value::str(h.text)])).collect(),
                ))
            }
            "write" | "append" => {
                let new = text(args, 1)?;
                let mut tree = self.change();
                let path = self.writable(&tree, text(args, 0)?)?;
                let make = |old: &str| if name == "write" { text::like(old, new) } else { [old, &text::like(old, new)].concat() };
                self.rewrite(&mut tree, &path, |_, old| Ok(make(old.unwrap_or("")))).map(unit)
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
            "save" => {
                let note = self.change().save(self.options.plan || self.options.hold, &|| self.left().map(drop))?;
                self.note(note);
                Ok(Value::Unit)
            }
            "exec" => self.exec(args, None, true),
            "try_exec" => self.exec(args, None, false),
            "exec_in" => self.exec(args, Some(text(args, 2)?), true),
            "get" => self.http(text(args, 0)?, net::Ask { method: net::Method::GET, body: None, headers: &[], any_status: false }),
            "post" => self.post(args),
            "request" => self.request(args),
            "env" => self.env(text(args, 0)?),
            "args" => Ok(Value::list(self.options.args.iter().map(Value::str).collect())),
            "wait" => self.wait(args),
            "clock" => Ok(Value::Float(self.start.elapsed().as_secs_f64())),
            "stdin" => self.input.get_or_init(|| self.stdin()).clone(),
            _ => Err(Error::new("R010", format!("the host has no function {name}"))),
        }
    }

    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.library(function, args)
    }

    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        let declared = self.allowed.declared(&self.root, needs)?;
        *self.declared.write().unwrap_or_else(|e| e.into_inner()) = declared;
        *self.end.write().unwrap_or_else(|e| e.into_inner()) = end_of(self.options.seconds);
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
            return self.tree().preview();
        }
        // What could not be written before the libraries were closed. A program that saves would not see it again.
        if let Some(e) = lock(&self.unwritten).take() {
            return Err(e);
        }
        let _patience = self.patience();
        let (changes, note) = self.change().commit(&|| self.left().map(drop))?;
        self.note(note);
        Ok(changes)
    }

    fn print(&self, line: &str) {
        lock(&self.printed).add(line, &self.options);
    }

    /// The marks are those that came with the calls.
    fn end(&self, _: &[Arc<Closing>], how: End) {
        self.close_libraries(how)
    }

    fn going(&self) -> Result<(), Error> {
        match lock(&self.halt.state).stopped.is_some() {
            true => Err(stopped()),
            false => Ok(()),
        }
    }
}

impl Drop for LocalHost {
    fn drop(&mut self) {
        // Of a run that nobody told that it was over
        lock(&OWNERS).retain(|_, run| *run != self.number);
        let tree = self.tree.get_mut().unwrap_or_else(|e| e.into_inner());
        if tree.has_written() {
            if let Err(e) = tree.take_back() {
                eprintln!("{}", e.msg);
            }
        }
    }
}

/// What `undo` did
#[derive(Debug, Clone, PartialEq)]
pub struct TakenBack {
    pub changes: Vec<Change>,
    /// Newer runs that stay, and their files
    pub note: Option<String>,
}

/// Takes back the last run that wrote in this project, when its files are still as it left them, and says what changed. It waits
/// for a run that is writing as long as `going` lets it.
pub fn undo(root: &Path, going: tree::Going) -> Result<TakenBack, Error> {
    let root = dunce::canonicalize(root).map_err(|e| store::failure("open", &root.display().to_string(), &e))?;
    let part = |path: &Option<PathBuf>| -> Option<Part> { path.as_ref().map(|p| tree::part_of(p, u64::MAX)) };
    store::undo(&root, going, |files| {
        files.iter().map(|f| tree::change(&root, &f.path, None, part(&f.now).as_ref(), part(&f.back).as_ref())).collect()
    })
    .map(|(changes, note)| TakenBack { changes, note })
}

/// Ends the programs that all runs of this process have started and wait for. For the end of the process, when nothing else is waited for.
pub fn end_programs() {
    exec::end_all()
}

/// A limit so far away that the clock cannot say it is none either.
fn end_of(seconds: Option<u64>) -> Option<Instant> {
    Instant::now().checked_add(Duration::from_secs(seconds?))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn not_text(path: &str, instead: &str) -> Error {
    Error::new("R004", format!("{path} is not text in UTF-8 or UTF-16: {instead}"))
}

/// Is it the function that closes its library?
fn closes(function: &Extern) -> bool {
    function.closing.as_ref().is_some_and(|closing| closing.name == function.name)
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
