//! Errors while running, and the only door to files, programs and the network.
use crate::clock::Instant;
use crate::{Extern, Span, Type, Value};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// An error while a program runs. `try` turns it into `Err(msg)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    /// `R...`. Stable, like the codes of the checker.
    pub code: &'static str,
    pub msg: String,
    /// The machine fills it in when a builtin leaves it empty.
    pub span: Option<Span>,
}

impl Error {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Self {
        Error { code, msg: msg.into(), span: None }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.code, self.msg)
    }
}

/// `R001` number out of range or divided by zero, `R002` index or key that is not there, `R003` field that is not in the data,
/// `R004` text or data that cannot be read as asked, or is too deep, `R005` assert, `R006` requires, `R007` ensures, `R008` fail() or an empty
/// Option/Result, `R009` too much work, memory or calls, `R010` file, or something that was closed, `R011` not allowed, `R012` program,
/// library or window, `R013` network, `R014` edit that does not fit in exactly one place, `R015` a statement that
/// a database refused, or another number of rows than was asked for.
pub const CODES: &[&str] =
    &["R001", "R002", "R003", "R004", "R005", "R006", "R007", "R008", "R009", "R010", "R011", "R012", "R013", "R014", "R015"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    None,
    Read,
    Write,
    Exec,
    Net,
    Env,
    /// Functions of libraries of the system
    Lib,
    /// Waiting for connections and packets from others
    Listen,
    /// Windows on the screen of the user, with what is typed into them
    Window,
    /// Playing sound
    Sound,
}

impl Effect {
    /// All that have a word, in the order in which messages name them
    pub const ALL: [Effect; 9] =
        [Effect::Read, Effect::Write, Effect::Exec, Effect::Net, Effect::Listen, Effect::Env, Effect::Lib, Effect::Window, Effect::Sound];

    /// `needs window` and `needs sound` take no names: it is all or nothing.
    pub fn is_whole(self) -> bool {
        matches!(self, Effect::Window | Effect::Sound)
    }

    /// The word after `needs`.
    pub fn word(self) -> &'static str {
        match self {
            Effect::None => "",
            Effect::Read => "read",
            Effect::Write => "write",
            Effect::Exec => "exec",
            Effect::Net => "net",
            Effect::Env => "env",
            Effect::Lib => "lib",
            Effect::Listen => "listen",
            Effect::Window => "window",
            Effect::Sound => "sound",
        }
    }
    pub fn from_word(word: &str) -> Option<Effect> {
        Effect::ALL.into_iter().find(|e| e.word() == word)
    }
}

/// What a program declares. An empty `scope` means everything of that kind that the host allows.
/// Reading inside the project needs no declaration. The host checks each use against this and against its own limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub effect: Effect,
    pub scope: Vec<String>,
}

/// One change to a file, for the plan and for the summary after a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    /// `create`, `edit`, `delete`, `move`
    pub kind: &'static str,
    pub added: usize,
    pub removed: usize,
    /// A unified diff, empty for data that is not text
    pub diff: String,
}

/// Everything outside of the program. Changes to files are kept apart until `commit`, and the program sees them as if they were done.
/// Before a program is started they are written down, with what is needed to take them back.
/// What the pages of a program that is being written have to know
pub struct Watched {
    /// Another one for each start
    pub run: String,
    /// Why the program that was saved last does not run, or nothing. The one from before goes on then.
    pub wrong: std::sync::Mutex<String>,
    /// The files that `http_file` sent, by their address, in this run and in those before: an open page does not ask for them again
    pub sent: Arc<std::sync::Mutex<std::collections::BTreeMap<String, String>>>,
}

pub trait Host: Send + Sync {
    /// Runs the builtin of this name, one whose effect is not None. `types` are its type arguments.
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error>;
    /// Calls a function of a library. The arguments fit its declaration. The ones for `out bytes` are changed in place, also when the
    /// call then ends with an error, and nobody else sees that change. A host without libraries does not need to say anything.
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        let _ = args;
        Err(Error::new("R011", format!("{}: there are no libraries of the system here", function.name)))
    }
    /// Called once, before the program runs.
    fn declare(&self, needs: &[Need]) -> Result<(), Error>;
    fn savepoint(&self) -> usize;
    /// Takes back the changes to files since this savepoint, or since the last `save()` when that came later: what was saved stays. What a
    /// started program did stays done.
    fn rollback(&self, savepoint: usize) -> Result<(), Error>;
    /// Writes every change or none, and says what changed. With a plan nothing is written.
    fn commit(&self) -> Result<Vec<Change>, Error>;
    /// One line of `print`.
    fn print(&self, line: &str);
    /// Asked every now and then while a program runs. An R009 ends it: somebody outside wants it to stop. Most hosts have nobody like that.
    fn going(&self) -> Result<(), Error> {
        Ok(())
    }
    /// A server says until when the request that it works on may take, or None when it works on none. What waits inside of `call` gives up
    /// then with R009, as at the end of the time of the run, and the run goes on. A host where nothing waits can leave this out.
    /// Several threads may work on requests at once: one that has `own_request_time` sets and reads that one.
    fn request_until(&self, _until: Option<Instant>) {}
    /// Waits until one of these connections and listeners may have something to read, or for a moment. Too early is no harm, because the
    /// caller looks at each of them. A host that cannot wait for many together lets a little time pass.
    fn wait_any(&self, _open: &[Value], longest: std::time::Duration) {
        std::thread::sleep(longest.min(std::time::Duration::from_millis(2)));
    }
    /// Is somebody working on this program, with `tanda --watch`? Then its pages follow what is saved.
    fn watched(&self) -> Option<&Watched> {
        None
    }
    /// Which of these connections a `tcp.read` would not wait for now, asked for all of them at once. A server of many connections asks
    /// this and not `tcp.wait` for each one. None: this host cannot.
    fn readable(&self, _open: &[Value]) -> Option<Vec<bool>> {
        None
    }
    /// Reads what this connection has now, at most `max` bytes, without waiting. Nothing inside means that nothing has come, and no
    /// bytes that the other side has closed. It saves a server to ask first with `tcp.wait`. None: this host cannot.
    fn read_now(&self, _open: &Value, _max: usize) -> Option<Result<Option<Vec<u8>>, Error>> {
        None
    }
    /// Writes as much of `bytes` to this connection as it takes without waiting, and says how many bytes that was. A server of many
    /// connections uses it, so that one that does not read holds up nobody else. None: this host cannot, and `tcp.write` has to do it.
    fn write_now(&self, _open: &Value, _bytes: &[u8]) -> Option<Result<usize, Error>> {
        None
    }
    /// A server begins to answer others (true), or it is done (false). After `true`, whoever stops the program asks it with `closing` first,
    /// and gives it a moment to answer what it has. After `false` that moment is over.
    fn serves(&self, _on: bool) {}
    /// Is a server asked to take nothing new, to answer what it has and to end?
    fn closing(&self) -> bool {
        false
    }
    /// Starts platform service control integration (such as Windows SCM) when launched by a service manager.
    /// Sets `stop` to true when shutdown is requested. Dropping the returned guard reports the service as stopped.
    fn service_begin(&self, _name: &str, _stop: Arc<std::sync::atomic::AtomicBool>) -> Result<Option<Box<dyn Send>>, Error> {
        Ok(None)
    }
}

thread_local! {
    /// For a thread of `par_map`: the first item that is known to have failed, or usize::MAX
    static FAILED: RefCell<Option<Arc<AtomicUsize>>> = const { RefCell::new(None) };
    /// It was told so by `given_up`.
    static GAVE_UP: Cell<bool> = const { Cell::new(false) };
}

thread_local! {
    /// For a thread that answers a request beside others: the time of its own request. None: the thread shares the one of the host.
    static OWN_TIME: Cell<Option<Option<Instant>>> = const { Cell::new(None) };
}

/// Has this thread a time of its own for its request? Then `Host::request_until` on it changes only that one.
pub fn own_request_time() -> Option<Option<Instant>> {
    OWN_TIME.get()
}
/// Gives this thread a time of its own for its request, or takes it away. A thread that another one starts to do its work gets the same.
pub fn set_own_request_time(time: Option<Option<Instant>>) {
    OWN_TIME.set(time);
}

/// For `par_map`: this thread works for a list whose first failed item is in `failed`, or no longer.
pub fn works_for(failed: Option<Arc<AtomicUsize>>) {
    FAILED.set(failed);
    GAVE_UP.set(false);
}
/// Does this thread work for a `par_map`? Then others may fail while it waits.
pub fn works_with_others() -> bool {
    FAILED.with_borrow(Option::is_some)
}
/// Another item has failed, so nobody wants the result of this thread any more. A builtin that waits has to ask, because what it waits for
/// may never come. It ends with R009 then, which a program cannot catch, and nobody sees it.
pub fn given_up() -> bool {
    let failed = FAILED.with_borrow(|failed| failed.as_ref().is_some_and(|failed| failed.load(Ordering::Relaxed) != usize::MAX));
    GAVE_UP.set(GAVE_UP.get() || failed);
    failed
}
/// For `par_map`: is the error of this thread only that it gave up?
pub fn gave_up() -> bool {
    GAVE_UP.get()
}
