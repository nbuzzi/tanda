//! Files, programs, HTTP, connections and the environment, for the builtins of `Run::Host`.
//!
//! Every use has to pass two limits: what the program declared with `needs`, and what the user allowed in `Options`. Changes to files
//! wait in memory until `commit`, `save()` or the start of a program. The caller ends a run with `commit`, or with `take_back` after an
//! error, which says what could not be taken back. A host that is dropped without either does the same and says it on stderr.
#[cfg(target_os = "linux")]
mod appimage;
mod db;
mod disk;
mod exec;
mod find;
mod gl;
mod grants;
mod kept;
mod log;
mod net;
pub mod outlet;
mod patch;
mod paths;
mod programs;
mod project;
mod proxy;
mod secure;
mod service;
mod signin;
mod socket;
mod sound;
mod store;
#[cfg(test)]
mod tests;
mod text;
mod tokens;
mod tree;
mod window;

#[cfg(target_os = "linux")]
pub use appimage::outside;
pub use programs::{end_tree, mark_tree, watch_tree, Programs};
pub use project::Project;
pub use store::{CHANGED, NO_RUN, STILL_RUNNING};
#[cfg(windows)]
pub use tanda_window::on_session_end;

use grants::{not_allowed, refused, undeclared, Grants, Scope};
use std::collections::{BTreeSet, VecDeque};
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use tanda_core::open::{Table, Thing};
use tanda_core::{Change, Effect, Error, Extern, Host, Need, Type, Value};
use tanda_ffi::Library;
use tree::{Bytes, Found, Part, Tree};

/// So many names of one kind are kept for `Accesses`.
const ACCESSES: usize = 10_000;

/// What a run touched, when `Options::trace` asked for it: names, and never contents, values, headers or bodies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Accesses {
    /// Files whose contents were loaded
    pub read: BTreeSet<String>,
    /// Hosts with their ports, never the rest of an address
    pub reached: BTreeSet<String>,
    /// Variables of the environment that were asked for, allowed or not
    pub env: BTreeSet<String>,
}

/// So many things may be open at once in one run.
pub const MAX_OPEN: usize = 1000;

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
    /// Where programs wait for others: `8080` for this computer only, `0.0.0.0:8080` for all
    pub listen: Allow,
    pub env: Allow,
    /// Libraries such as `user32`. A path has to be allowed as it is written. Allowing a library is allowing everything.
    pub lib: Allow,
    /// Windows on the screen, with what is typed into them. With `hold` they have no screen.
    pub window: bool,
    /// Playing sound. With `hold` nobody hears it, and it needs no permission.
    pub sound: bool,
    /// Nothing is written, and `commit` says what would be
    pub plan: bool,
    /// Every change that `commit` gives has its diff. Without it only the lines are counted, which is all that a run shows.
    pub diffs: bool,
    /// For tests: a program that declares more than the user allowed starts, and each use that is not allowed is refused at its time
    pub late: bool,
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
    /// With it, all programs that are started end when it says so, and with this process, however that one ends. Without it, what a program
    /// leaves running goes on.
    pub programs: Option<Arc<Programs>>,
    /// The user has `tanda undo`. Without it no note speaks of that.
    pub undo: bool,
    /// Keeps the names that `accesses` gives.
    pub trace: bool,
    /// The lines of `log_info` and its kin go to standard error, as for the command. Without it they are among those of `print`, for who
    /// embeds Tanda and shows what a program said.
    pub log_stderr: bool,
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
            listen: Allow::Nothing,
            env: Allow::Nothing,
            lib: Allow::Nothing,
            window: false,
            sound: false,
            plan: false,
            diffs: true,
            late: false,
            seconds: Some(60),
            file_bytes: 100 << 20,
            args: vec![],
            stdin: false,
            hold: false,
            live: None,
            programs: None,
            undo: true,
            trace: false,
            log_stderr: false,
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

/// How a run is stopped from outside, by Ctrl+C or a client that cancels it.
#[derive(Default)]
struct Halt {
    state: Mutex<HaltState>,
    news: Condvar,
}

#[derive(Default)]
struct HaltState {
    stopped: bool,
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

fn stopped() -> Error {
    Error::new("R009", "stopped")
}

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
    /// See `refused`
    refused: Mutex<Option<Error>>,
    ways: OnceLock<proxy::Ways>,
    /// Read once, and the same for every call
    input: OnceLock<Result<Value, Error>>,
    /// Connections and everything else that stays open
    open: Table,
    /// Connections that are closed for the program and not yet for the other side
    leaving: Arc<socket::Leaving>,
    /// The addresses of names that packets were sent to
    names: Mutex<socket::Names>,
    /// Windows. They are closed after everything else: a library may draw into one, so it has to come to its end before.
    windows: Table,
    /// Was there a window in this run?
    has_window: AtomicBool,
    pads: Mutex<tanda_window::Pads>,
    /// Pixels of what is open
    pixels: Arc<AtomicU64>,
    sounds: sound::Sounds,
    databases: db::Databases,
    visitors: secure::Visitors,
    /// What `log_level` has set
    level: AtomicU8,
    /// Until when the request may take that a server works on
    request: RwLock<Option<Instant>>,
    seen: Option<Mutex<Accesses>>,
}

impl LocalHost {
    pub fn new(options: Options) -> Result<LocalHost, Error> {
        let io = |e| store::failure("open", &options.root.display().to_string(), &e);
        let root = dunce::canonicalize(&options.root).map_err(io)?;
        if !root.is_dir() {
            return Err(Error::new("R010", format!("{} is not a folder", options.root.display())));
        }
        let seen = options.trace.then(Mutex::default);
        Ok(LocalHost {
            allowed: Grants::allowed(&root, &options)?,
            declared: RwLock::new(Grants::none()),
            tree: RwLock::new(Tree::new(&root, options.file_bytes)),
            start: Instant::now(),
            end: RwLock::new(end_of(options.seconds)),
            halt: Arc::default(),
            root,
            options,
            printed: Mutex::default(),
            started: Mutex::default(),
            refused: Mutex::default(),
            ways: OnceLock::new(),
            input: OnceLock::new(),
            open: Table::new(MAX_OPEN),
            leaving: Arc::default(),
            names: Mutex::default(),
            windows: Table::new(window::MAX_WINDOWS),
            has_window: AtomicBool::new(false),
            pads: Mutex::default(),
            pixels: Arc::default(),
            sounds: sound::Sounds::default(),
            databases: db::Databases::default(),
            visitors: secure::Visitors::default(),
            level: AtomicU8::new(log::USUAL),
            request: RwLock::default(),
            seen,
        })
    }

    /// The lines of `print`, and notes about the run. They are handed over and not copied, so a second call gives what came since.
    pub fn printed(&self) -> Vec<String> {
        let mut lines = lock(&self.printed);
        let gone = std::mem::take(&mut lines.gone);
        lines.bytes = 0;
        let gone = (gone > 0).then(|| format!("... {gone} earlier lines are gone"));
        gone.into_iter().chain(std::mem::take(&mut lines.list)).collect()
    }

    /// Were there lines that went out as they were printed?
    pub fn is_live(&self) -> bool {
        lock(&self.printed).live
    }

    /// The programs that ran and the libraries that were called, each one once. What they did themselves stays done after an error.
    pub fn started(&self) -> Vec<String> {
        lock(&self.started).clone()
    }

    /// The names that the run touched so far. Empty without `Options::trace`.
    pub fn accesses(&self) -> Accesses {
        self.seen.as_ref().map(|seen| lock(seen).clone()).unwrap_or_default()
    }

    /// Keeps a name for `accesses`. It is not made when nobody asked.
    fn traced(&self, kind: fn(&mut Accesses) -> &mut BTreeSet<String>, name: impl FnOnce() -> String) {
        if let Some(seen) = &self.seen {
            let mut seen = lock(seen);
            let names = kind(&mut seen);
            if names.len() < ACCESSES {
                names.insert(name());
            }
        }
    }

    fn traced_read(&self, path: &Path) {
        self.traced(|seen| &mut seen.read, || self.shown(path));
    }

    /// Where a value of this kind is kept
    fn table(&self, kind: &str) -> &Table {
        if matches!(kind, "Window" | "GlWindow") {
            &self.windows
        } else {
            &self.open
        }
    }

    /// Keeps something open, as a value of this kind of `core::open::KINDS`.
    fn keep(&self, kind: &str, thing: impl Thing) -> Result<Value, Error> {
        let table = self.table(kind);
        self.kept_in(table, table.add(kind, thing)?)
    }
    fn kept(&self, value: Value) -> Result<Value, Error> {
        self.kept_in(&self.open, value)
    }
    fn kept_in(&self, table: &Table, value: Value) -> Result<Value, Error> {
        // `stop` closes either everything that is there or, when it came first, nothing of this.
        self.going().inspect_err(|_| {
            table.close(&value);
        })?;
        Ok(value)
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
    /// The time that is left, or None when there is no limit: of the run, and of the request that a server works on, whichever ends
    /// first. It is an error when the time is over and when the run was stopped. Whoever waits for something asks here before, and again
    /// every now and then, at least 20 times a second.
    /// Until when the request of this thread may take
    fn request_end(&self) -> Option<Instant> {
        tanda_core::host::own_request_time().unwrap_or_else(|| *self.request.read().unwrap_or_else(|e| e.into_inner()))
    }

    fn left(&self) -> Result<Option<Duration>, Error> {
        let run = self.run_left()?;
        let Some(end) = self.request_end() else { return Ok(run) };
        if let Some(error) = self.late() {
            return Err(error);
        }
        let mine = end.saturating_duration_since(Instant::now());
        Ok(Some(run.map_or(mine, |run| run.min(mine))))
    }

    /// The error for a request whose time is over
    fn late(&self) -> Option<Error> {
        let end = self.request_end()?;
        (Instant::now() >= end).then(|| Error::new("R009", "the request took too long"))
    }

    /// As `late`, for something that gave up: a system may end a wait a moment before the time that it was given.
    fn gave_up_late(&self) -> Option<Error> {
        let end = self.request_end()?;
        let left = end.saturating_duration_since(Instant::now());
        if left > Duration::from_millis(20) {
            return None;
        }
        std::thread::sleep(left);
        self.late()
    }

    /// As `left`, for the run alone: the end of a request is not the end of the program.
    fn run_left(&self) -> Result<Option<Duration>, Error> {
        if lock(&self.halt.state).stopped {
            return Err(stopped());
        }
        let Some(end) = *self.end.read().unwrap_or_else(|e| e.into_inner()) else { return Ok(None) };
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let mut msg = format!("the program took more than {} s", self.options.seconds.unwrap_or(0));
            if self.has_window.load(Relaxed) {
                msg.push_str(": a program with a window needs as long as its user, and the option --seconds 0 is no limit");
            }
            return Err(Error::new("R009", msg));
        }
        Ok(Some(left))
    }

    /// For a file that another program is using, a call waits as long as the run may go on. What takes changes back does not end early.
    fn patience(&self) -> disk::While {
        let (halt, end) = (self.halt.clone(), *self.end.read().unwrap_or_else(|e| e.into_inner()));
        disk::wait_while(Rc::new(move || !lock(&halt.state).stopped && end.is_none_or(|end| Instant::now() < end)))
    }

    /// What was changed by the parts of the run that ended with `save()`. No error takes it back.
    pub fn saved(&self) -> Vec<Change> {
        self.tree().saved()
    }

    /// Takes back what the run changed since the last `save()`, or everything in a test, and closes what is open. For the end of a run.
    pub fn take_back(&self) -> Result<(), Error> {
        let done = self.change().take_back();
        // Whoever is at the other end finds the files as they stay.
        self.close_all();
        done
    }

    /// At the end of a run, when what was sent last still has to arrive
    fn close_all(&self) {
        self.leaving.all();
        self.open.close_all();
        self.leaving.wait();
        self.silence();
        self.windows.close_all();
    }

    /// Stops the run from outside. What is open is closed, the programs that it started are stopped, with everything that they started,
    /// and then its changes are taken back as with `take_back`. From here on it opens and starts nothing and writes nothing.
    pub fn stop(&self) -> Result<(), Error> {
        let mut state = lock(&self.halt.state);
        state.stopped = true;
        self.halt.news.notify_all();
        drop(state);
        self.leaving.stop();
        self.hush();
        self.open.close_all();
        let state = lock(&self.halt.state);
        // A program that does not even go when it is killed must not hold up the end.
        drop(self.halt.news.wait_timeout_while(state, LAST, |state| state.running > 0));
        let done = self.change().close();
        self.silence();
        // No call waits for a window longer than one frame, so nobody has to be woken up before.
        self.windows.close_all();
        done
    }

    /// The first half of `stop`: what waits in the run gives up, and what is already writing goes on.
    pub fn interrupt(&self) {
        lock(&self.halt.state).stopped = true;
        self.halt.news.notify_all();
        self.leaving.stop();
    }

    fn running(&self) -> Result<Running<'_>, Error> {
        let mut state = lock(&self.halt.state);
        if state.stopped {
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

    /// A line about the run, beside what the program prints
    fn say(&self, note: Option<String>) {
        self.tell(note.filter(|note| self.options.undo || !note.contains("undo")));
    }

    /// As `say`, for a note that names files of the project, whatever their names are.
    fn tell(&self, note: Option<String>) {
        let mut printed = lock(&self.printed);
        // The same one may come after each `save()`.
        if let Some(note) = note.filter(|note| !printed.notes.contains(note)) {
            printed.add(&note, &self.options);
            printed.notes.push(note);
        }
    }

    fn wait(&self, args: &[Value]) -> Result<Value, Error> {
        let end = until(args, 0)?;
        loop {
            let left = self.left()?;
            if tanda_core::host::given_up() {
                return Err(stopped());
            }
            let mine = end.map(|end| end.saturating_duration_since(Instant::now()));
            if mine.is_some_and(|mine| mine.is_zero()) {
                if let (true, Some(Value::Float(seconds))) = (self.options.hold, args.first()) {
                    self.sounds_go_on(*seconds);
                }
                return Ok(Value::Unit);
            }
            // A stop wakes it up at once.
            let most = if tanda_core::host::works_with_others() { socket::PIECE } else { LAST };
            let pause = [left, mine].into_iter().flatten().fold(most, Duration::min);
            let state = lock(&self.halt.state);
            drop(self.halt.news.wait_timeout_while(state, pause, |state| !state.stopped));
        }
    }

    /// What `tanda` runs as it finds it: no program may touch it.
    fn check_made_code(&self, path: &Path) -> Result<(), Error> {
        match tanda_core::made_code::is_in(path) {
            true => Err(refused(format!("{} holds code that tanda made, and no program may use it", self.shown(path)))),
            false => Ok(()),
        }
    }

    fn check_read(&self, path: &Path) -> Result<(), Error> {
        self.check_made_code(path)?;
        if paths::inside(path, &self.root) {
            return Ok(());
        }
        self.check_path(Effect::Read, path, &self.allowed.read, &self.declared().read)
    }

    fn check_write(&self, path: &Path) -> Result<(), Error> {
        self.check_made_code(path)?;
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
        if tanda_core::made_code::lies_in(&path) {
            return Err(refused(format!("{} holds code that tanda made, and has to stay", self.shown(&path))));
        }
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
            let loaded = tree.load(&path, &file)?;
            self.traced_read(&path);
            loaded
        };
        if let Some((source, seal)) = seen {
            self.change().saw(source, seal)?;
        }
        Ok(bytes)
    }

    /// The answer with a file of this folder. The server reads the file when it sends it. A visitor wrote `path`, so it cannot lead out of
    /// the folder, and names that begin with a dot are not there for them.
    fn http_file(&self, folder: &str, path: &str) -> Result<Value, Error> {
        let answer = |status, body: &str, file: Option<String>| {
            let mut headers = tanda_core::value::Map::default();
            let mut add = |name: &str, value: &str| headers.insert(tanda_core::value::Key(Value::str(name)), Value::str(value));
            add("X-Content-Type-Options", "nosniff");
            // The server says the type of a file, by its name.
            if file.is_none() {
                add("Content-Type", "text/plain; charset=utf-8");
            }
            if let Some(file) = file {
                add("Cache-Control", "no-cache");
                add(tanda_core::net::FILE_HEADER, &[tanda_core::net::file_mark(), &file].concat());
            }
            record("HttpResponse", vec![Value::Int(status), Value::str(body), Value::Map(Arc::new(headers))])
        };
        let good =
            |part: &str| !part.is_empty() && !part.starts_with('.') && !part.ends_with(['.', ' ']) && !part.contains(['\\', ':', '\0']);
        let full = format!("{}/{path}", folder.trim_end_matches('/'));
        let there = path.split('/').all(good) && {
            let tree = self.tree();
            // A link in the folder can lead out of it.
            match (self.found(&tree, folder, false), self.found(&tree, &full, false)) {
                // Also where it leads has no name with a dot: a link, or on Windows a short name, can stand for one.
                (Ok((folder, Found::Dir)), Ok((file, Found::File(_)))) => {
                    !self.of_sessions(&file)
                        && file.strip_prefix(folder).is_ok_and(|rest| rest.iter().all(|part| !part.as_encoded_bytes().starts_with(b".")))
                }
                _ => false,
            }
        };
        if !there {
            // A folder that this program may not read is a mistake of the program, and no page that is missing.
            self.exists(folder)?;
            return Ok(answer(404, "Not Found\n", None));
        }
        Ok(answer(200, "", Some(full)))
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
        self.traced_read(&path);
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
            if file.from.is_some() {
                self.traced_read(&path);
            }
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
            in_time: &|| self.left().map(drop),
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
        // Until the end of this function, so that whoever stops the run finds everything in its place.
        let _running = self.running()?;
        let time = self.left()?;
        self.change().starts(&|| self.left().map(drop))?;
        let limits = exec::Limits { time, stopped: &|| lock(&self.halt.state).stopped, hold: self.options.programs.as_deref() };
        let out = exec::run(&self.root, name, &list, input, limits, || self.starts(name));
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
        self.change().starts(&|| self.left().map(drop))?;
        let path = self.root.join(lib);
        let library = if tanda_ffi::is_path(lib) { Library::File(&path) } else { Library::Name(lib) };
        let result = tanda_ffi::call(library, function, args, || self.starts(lib));
        self.change().started_ended();
        result
    }

    fn http(&self, address: &str, ask: net::Ask) -> Result<Value, Error> {
        let resp = self.http_within(address, ask, Duration::MAX)?;
        let headers = resp.headers.into_iter().map(|(k, v)| (tanda_core::value::Key(Value::str(k)), Value::str(v))).collect();
        Ok(record("Resp", vec![Value::Int(resp.status), Value::str(resp.body), Value::Map(Arc::new(headers))]))
    }

    fn http_within(&self, address: &str, ask: net::Ask, most: Duration) -> Result<net::Resp, Error> {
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
                // Without a port the option would allow all of them, also to a database.
                let option = format!("{host}:{port}");
                let error = not_allowed(format!("cannot reach {name}: the user has not allowed it"), Effect::Net, &option);
                return Err(self.note(declared.names(|r| r.allows(&host, port)), error));
            }
            if !declared.has(|r| r.allows(&host, port)) {
                return Err(undeclared(Effect::Net, &host, &declared));
            }
            // The program does not know the proxy, so only the user is asked for it. A run starts without that, and there `try` catches the
            // error, so it is no use to note.
            let way = ways.to(url, |host, port| self.allowed.net.has(|r| r.allows(host, port)))?;
            self.traced(|seen| &mut seen.reached, || format!("{host}:{port}"));
            Ok(way)
        };
        let time = self.left()?.map_or(most, |left| left.min(most));
        net::fetch(address, ask, &way, self.options.file_bytes, Some(time))
    }

    fn post(&self, args: &[Value]) -> Result<Value, Error> {
        let (address, body, headers) = (text(args, 0)?, text(args, 1)?, texts(args, 2)?);
        self.http(address, net::Ask { method: net::Method::POST, body: Some(body), headers: &headers, any_status: false, only_here: false })
    }

    fn request(&self, args: &[Value]) -> Result<Value, Error> {
        let (method, address, body, headers) = (text(args, 0)?, text(args, 1)?, text(args, 2)?, texts(args, 3)?);
        let body = Some(body).filter(|b| !b.is_empty());
        self.http(address, net::Ask { method: net::method(method)?, body, headers: &headers, any_status: true, only_here: false })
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
            return Err(Error::new("R010", format!("the standard input has more than {} MB", max >> 20)));
        }
        let (text, _) = text::decode(&bytes).ok_or_else(|| Error::new("R004", "the standard input is not text in UTF-8 or UTF-16"))?;
        Ok(Value::str(text))
    }

    fn env(&self, name: &str) -> Result<Value, Error> {
        self.traced(|seen| &mut seen.env, || name.to_string());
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

impl LocalHost {
    fn answer(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        let unit = |()| Value::Unit;
        let count = |n: usize| Value::Int(n as i64);
        let _patience = self.patience();
        match name {
            "read" => self.read_text(text(args, 0)?),
            "read_bytes" => self.read(text(args, 0)?).map(Value::Bytes),
            "http_file" => self.http_file(text(args, 0)?, text(args, 1)?),
            "exists" => self.exists(text(args, 0)?).map(Value::Bool),
            "stat" => self.stat(text(args, 0)?),
            "files" => {
                let items = self.files(text(args, 0)?)?;
                Ok(Value::list(items.iter().map(|i| file_record(&i.shown, i.file.len, i.file.time, false)).collect()))
            }
            "search" => {
                let items = self.files(text(args, 0)?)?;
                for item in &items {
                    self.traced(|seen| &mut seen.read, || item.shown.clone());
                }
                let (hits, shown) = find::search(items, text(args, 1)?, self.options.file_bytes, &|| self.left().map(drop))?;
                if !shown.is_empty() {
                    self.change().searched(shown);
                }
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
                tree.copy(&from, &to)?;
                self.traced_read(&from);
                Ok(Value::Unit)
            }
            "save" => {
                let note = self.change().save(self.options.plan || self.options.hold, &|| self.left().map(drop))?;
                self.say(note);
                let changed = self.change().changed_note();
                self.tell(changed);
                Ok(Value::Unit)
            }
            "exec" => self.exec(args, None, true),
            "try_exec" => self.exec(args, None, false),
            "exec_in" => self.exec(args, Some(text(args, 2)?), true),
            "get" => self
                .http(text(args, 0)?, net::Ask { method: net::Method::GET, body: None, headers: &[], any_status: false, only_here: false }),
            "post" => self.post(args),
            "request" => self.request(args),
            "connect" => self.connect(text(args, 0)?),
            "listen" => self.listen(text(args, 0)?),
            "udp" => self.udp(),
            "listen_udp" => self.listen_udp(text(args, 0)?),
            _ if name.starts_with("tcp.") => self.tcp(name, args),
            _ if name.starts_with("listener.") => self.listener(name, args),
            _ if name.starts_with("udp.") => self.packets(name, args),
            "window" => self.window(args),
            "gamepad" => self.gamepad(args),
            "image" => self.image(args),
            "picture" => self.picture(args),
            "image.size" => self.image_size(args),
            _ if name.starts_with("window.") => self.pane(name, args),
            _ if name.starts_with("gl_") => self.gl_call(name, args),
            "sound" => self.sound(args),
            "tone" => self.tone(args),
            "sound.play" => self.play(args, false),
            "sound.play_loop" => self.play(args, true),
            _ if name.starts_with("playing.") => self.playing(name, args),
            "sqlite" => self.sqlite(args),
            "postgres" => self.postgres(args),
            _ if name.starts_with("db.") || name.starts_with("cursor.") => self.db(name, args, types),
            "env" => self.env(text(args, 0)?),
            "args" => Ok(Value::list(self.options.args.iter().map(Value::str).collect())),
            "log_level" => self.log_level(text(args, 0)?).map(unit),
            _ if name.starts_with("log_") => self.log(name, text(args, 0)?).map(unit),
            "session_file" => self.session_file(text(args, 0)?).map(unit),
            "wait" => self.wait(args),
            "random_token" | "random_bytes" | "password_hash" | "password_check" | "hmac_sha256" | "same_secret" | "session_start"
            | "session" | "session_end" | "rate_limit" => self.secure(name, args),
            "jwt_sign" | "jwt_check" | "jwt_from" | "refresh_start" | "refresh_next" | "refresh_end" => self.tokens(name, args),
            "oidc_start" | "oidc_finish" => self.sign_in(name, args),
            "clock" => Ok(Value::Float(self.start.elapsed().as_secs_f64())),
            "open.close" => match args.first() {
                Some(Value::Open(kind, _)) if kind.word() == "playing" => self.playing("playing.stop", args),
                Some(value @ Value::Open(kind, _)) => self.table(kind.name()).close(value).map(unit).ok_or_else(wrong),
                _ => Err(wrong()),
            },
            "stdin" => self.input.get_or_init(|| self.stdin()).clone(),
            _ => Err(Error::new("R010", format!("the host has no function {name}"))),
        }
    }
}

impl Host for LocalHost {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        let done = self.answer(name, args, types);
        // A stop closes what is open, and that is no error of the program, which could catch it and go on. An error of files stays as it is,
        // because it may say what could not be taken back.
        let network = ["connect", "listen", "tcp.", "udp"].iter().any(|start| name.starts_with(start));
        // What gave up because the time of the request was over is no error that `try` could catch, whatever the system calls it.
        done.map_err(|e| {
            let stopped = if network { self.going().err() } else { None };
            stopped.or_else(|| self.gave_up_late()).unwrap_or(e)
        })
    }

    fn request_until(&self, until: Option<Instant>) {
        if tanda_core::host::own_request_time().is_some() {
            tanda_core::host::set_own_request_time(Some(until));
        } else {
            *self.request.write().unwrap_or_else(|e| e.into_inner()) = until;
        }
    }

    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.library(function, args)
    }

    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        let declared = self.allowed.declared(&self.root, needs, self.options.late)?;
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
        let changes = if self.options.plan {
            self.plan_of_databases();
            self.tree().preview(self.options.diffs)?
        } else {
            let _patience = self.patience();
            let (changes, note) = self.change().commit(self.options.diffs, &|| self.left().map(drop))?;
            self.say(note);
            let changed = self.change().changed_note();
            self.tell(changed);
            changes
        };
        // Whoever is at the other end finds the files written.
        self.close_all();
        Ok(changes)
    }

    fn print(&self, line: &str) {
        lock(&self.printed).add(line, &self.options);
    }

    fn wait_any(&self, open: &[Value], longest: Duration) {
        self.any(open, longest);
    }

    fn readable(&self, open: &[Value]) -> Option<Vec<bool>> {
        Some(self.which_readable(open))
    }

    fn read_now(&self, open: &Value, max: usize) -> Option<Result<Option<Vec<u8>>, Error>> {
        Some(self.read_some(open, max))
    }

    fn write_now(&self, open: &Value, bytes: &[u8]) -> Option<Result<usize, Error>> {
        Some(self.write_some(open, bytes))
    }

    fn going(&self) -> Result<(), Error> {
        // The message of the end of the time is one of the host when there is a window.
        if self.has_window.load(Relaxed) {
            return self.run_left().map(drop);
        }
        match lock(&self.halt.state).stopped {
            true => Err(stopped()),
            false => Ok(()),
        }
    }

    fn service_begin(&self, name: &str, stop: Arc<std::sync::atomic::AtomicBool>) -> Result<Option<Box<dyn Send>>, Error> {
        service::begin(name, stop)
    }
}

impl Drop for LocalHost {
    fn drop(&mut self) {
        let tree = self.tree.get_mut().unwrap_or_else(|e| e.into_inner());
        if tree.has_written() {
            if let Err(e) = tree.take_back() {
                outlet::say(outlet::Stream::Err, format!("{}\n", e.msg).into_bytes());
            }
        }
    }
}

/// Where a path of `needs` leads, and whether that is inside of the project. For who asks the user before a run.
pub fn declared_place(root: &Path, text: &str) -> Result<(PathBuf, bool), Error> {
    let root = dunce::canonicalize(root).map_err(|e| store::failure("open", &root.display().to_string(), &e))?;
    let path = grants::declared_path(&root, text, &[])?;
    let inside = paths::inside(&path, &root);
    Ok((path, inside))
}

/// What `undo` did
#[derive(Debug, Clone, PartialEq)]
pub struct TakenBack {
    pub changes: Vec<Change>,
    /// Newer runs that stay, and their files
    pub note: Option<String>,
}

/// Takes back the last run that wrote in this project, when its files are still as it left them, and says what changed. It waits
/// for a run that is writing as long as `going` lets it. An error can be one that is said only once: whoever shows it calls `said` after
/// that, and when it could not be shown, `undo` says it again.
pub fn undo(root: &Path, going: tree::Going) -> (Result<TakenBack, Error>, Unsaid) {
    let root = match dunce::canonicalize(root) {
        Ok(root) => root,
        Err(e) => return (Err(store::failure("open", &root.display().to_string(), &e)), Unsaid::default()),
    };
    let part = |path: &Option<PathBuf>| -> Option<Part> { path.as_ref().map(|p| tree::part_of(p, u64::MAX)) };
    let look = |files: &[store::Undone]| {
        files.iter().map(|f| tree::change(&root, &f.path, None, part(&f.now).as_ref(), part(&f.back).as_ref(), true)).collect()
    };
    let mut unsaid = None;
    let done = store::undo(&root, going, look, &mut unsaid).map(|(changes, note)| TakenBack { changes, note });
    (done, Unsaid(unsaid.map(|run| (root, run))))
}

/// That an error of `undo` has to be shown, before the next one goes past that run
#[derive(Debug, Default)]
#[must_use]
pub struct Unsaid(Option<(PathBuf, PathBuf)>);

impl Unsaid {
    /// The error was shown.
    pub fn said(self) {
        if let Some((root, run)) = self.0 {
            store::said(&root, &run);
        }
    }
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

/// When the time is over that a program gives to `wait` and `x.wait`. None when the clock cannot say it, so far away is it: then only the end
/// of the run ends it.
fn until(args: &[Value], at: usize) -> Result<Option<Instant>, Error> {
    let Some(Value::Float(seconds)) = args.get(at) else { return Err(wrong()) };
    let Ok(time) = Duration::try_from_secs_f64(*seconds) else {
        // 1e300 would have 300 digits.
        let shown = if seconds.abs() < 1e16 { seconds.to_string() } else { format!("{seconds:?}") };
        return Err(Error::new("R001", format!("wait takes seconds from 0 to 1e19, and not {shown}")));
    };
    Ok(Instant::now().checked_add(time))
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
