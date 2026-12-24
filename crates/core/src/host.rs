//! Errors while running, and the only door to files, programs and the network.
use crate::foreign::Closing;
use crate::{Extern, Span, Type, Value};
use std::fmt;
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

/// `R001` whole number out of range or divided by zero, `R002` index or key that is not there, `R003` field that is not in the data,
/// `R004` text or data that cannot be read as asked, `R005` assert, `R006` requires, `R007` ensures, `R008` fail() or an empty
/// Option/Result, `R009` too much work, memory or depth, `R010` file, `R011` not allowed, `R012` program or library, `R013` network, `R014` edit
/// that does not fit in exactly one place.
pub const CODES: &[&str] =
    &["R001", "R002", "R003", "R004", "R005", "R006", "R007", "R008", "R009", "R010", "R011", "R012", "R013", "R014"];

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
}

impl Effect {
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
        }
    }
    pub fn from_word(word: &str) -> Option<Effect> {
        [Effect::Read, Effect::Write, Effect::Exec, Effect::Net, Effect::Env, Effect::Lib].into_iter().find(|e| e.word() == word)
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

/// How the code of a program ended
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Its last statement is done.
    Good,
    /// An error, a limit, a stop from outside or a panic
    Failed,
}

/// Everything outside of the program. Changes to files are kept apart until `commit`, and the program sees them as if they were done.
/// Before a program is started they are written down, with what is needed to take them back.
pub trait Host: Send + Sync {
    /// Runs the builtin of this name, one whose effect is not None. `types` are its type arguments.
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error>;
    /// Calls a function of a library. The arguments fit its declaration. The ones for `out bytes` are changed in place, also when the
    /// call then ends with an error, and nobody else sees that change. `Extern::enter` has to be told right before the function begins, which
    /// `tanda-ffi` does. A host without libraries does not need to say anything.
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
    /// The last thing of a run, on the thread that ran the program, also after an error, a limit or a panic. No code of the program comes after
    /// it. The host closes the libraries that `foreign::owed` finds in `closing`, and then what it keeps itself. After a good end, changes to
    /// files that wait are written before that, and otherwise they are dropped. Whoever calls single functions of a program does not call it.
    /// A host around another one passes it on, whatever it refuses otherwise.
    fn end(&self, closing: &[Arc<Closing>], how: End);
}
