//! Runs programs: from the text to the committed changes, on a thread with enough stack, and so that a run can be stopped at any moment
//! without leaving files half changed.
use crate::args::{Grant, Settings};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use tanda_core::{hir, Change, Diag, Error, Host, Need, Span, Type, Value};
use tanda_host::{Allow, LocalHost, Options};
use tanda_vm::Limits;

/// For the machine and for the parser, which call themselves for what is nested. It is only reserved, and used as far as it is needed.
const STACK: usize = 256 << 20;

/// Runs `f` on a thread of its own. A panic comes back as its message.
pub fn guarded<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T, String> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, f).map_err(|e| e.to_string())?;
        thread.join().map_err(|panic| match panic.downcast_ref::<String>() {
            Some(text) => text.clone(),
            None => panic.downcast_ref::<&str>().unwrap_or(&"unknown").to_string(),
        })
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// One run, as seen by whoever wants to stop it.
#[derive(Default)]
pub struct Job {
    stopped: AtomicBool,
    finished: AtomicBool,
    /// The host while the program runs. Locked during the last step.
    active: Mutex<Option<Arc<LocalHost>>>,
}

impl Job {
    pub fn stopped(&self) -> bool {
        self.stopped.load(SeqCst)
    }
    /// It did its last step: what had to be written is written.
    pub fn finished(&self) -> bool {
        self.finished.load(SeqCst)
    }
    fn check(&self) -> Result<(), Error> {
        if self.stopped() {
            return Err(Error::new("R009", "stopped"));
        }
        Ok(())
    }
    fn begin(&self, host: &Arc<LocalHost>) -> Result<(), Error> {
        let mut active = lock(&self.active);
        self.check()?;
        *active = Some(host.clone());
        Ok(())
    }
    /// What must not be interrupted: `stop` waits for it, and after `stop` it is not done.
    pub fn last<T>(&self, f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        let mut active = lock(&self.active);
        self.check()?;
        let out = f();
        self.finished.store(out.is_ok(), SeqCst);
        if out.is_ok() {
            *active = None;
        }
        out
    }
    /// Takes back what the run changed in files so far.
    fn undo(&self) -> Result<(), Error> {
        match lock(&self.active).take() {
            Some(host) => host.rollback(0),
            None => Ok(()),
        }
    }
    /// From here on the program can do nothing outside of itself, and what it changed in files is taken back. Waits for a run that is
    /// already writing its files.
    pub fn stop(&self) -> Result<(), Error> {
        self.stopped.store(true, SeqCst);
        self.undo()
    }
}

/// The runs of a server, by the id of their request.
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<String, Arc<Job>>>);

impl Jobs {
    /// None when a run with this id has not ended.
    pub fn add(&self, id: &str) -> Option<Arc<Job>> {
        let mut jobs = lock(&self.0);
        if jobs.contains_key(id) {
            return None;
        }
        let job = Arc::new(Job::default());
        jobs.insert(id.into(), job.clone());
        Some(job)
    }
    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        lock(&self.0).get(id).cloned()
    }
    pub fn remove(&self, id: &str) {
        lock(&self.0).remove(id);
    }
    /// Stops all of them and ends the process. No other run can begin meanwhile.
    pub fn exit(&self) -> ! {
        let jobs = lock(&self.0);
        for job in jobs.values() {
            if let Err(error) = job.stop() {
                eprintln!("{error}");
            }
        }
        std::process::exit(130)
    }
}

/// What the program sees of the host: nothing after the run was stopped.
struct Door<'a>(&'a LocalHost, &'a Job);

impl Host for Door<'_> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        self.1.check()?;
        self.0.call(name, args, types)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.0.declare(needs)
    }
    fn savepoint(&self) -> usize {
        self.0.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.1.check()?;
        self.0.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.0.commit()
    }
    fn print(&self, line: &str) {
        self.0.print(line)
    }
}

/// One error, ready to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub msg: String,
    /// Line and column, from 1
    pub place: Option<(usize, usize)>,
    /// The text of that line
    pub line: String,
    pub fix: Option<String>,
}

impl Problem {
    fn new(code: &'static str, msg: String, span: Option<Span>, fix: Option<String>, source: &str) -> Problem {
        let place = span.map(|s| s.place(source));
        let line = place.and_then(|(line, _)| source.split('\n').nth(line - 1)).unwrap_or("").trim_end_matches('\r').to_string();
        Problem { code, msg, place, line, fix }
    }
    pub fn error(error: Error, source: &str) -> Problem {
        Problem::new(error.code, error.msg, error.span, None, source)
    }
    fn diag(diag: Diag, source: &str) -> Problem {
        Problem::new(diag.code, diag.msg, Some(diag.span), diag.fix.map(|f| f.text), source)
    }
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    /// The parser or the checker refused it, and nothing ran.
    Refused(Vec<Problem>),
    Failed(Problem),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Failure {
        Failure::Failed(problem)
    }
}

/// What came out of a run. `T` is its value in the form that the reader asked for.
#[derive(Debug)]
pub struct Report<T> {
    pub printed: Vec<String>,
    /// Programs that were started, for an error: what they did is not taken back.
    pub ran: Vec<String>,
    pub end: Result<(T, Vec<Change>), Failure>,
}

impl<T> Report<T> {
    fn refused(failure: Failure) -> Self {
        Report { printed: vec![], ran: vec![], end: Err(failure) }
    }
    /// For an error in this program itself, a panic.
    pub fn broken(msg: String) -> Self {
        Report::refused(Problem::error(Error::new("R009", format!("error inside of tanda: {msg}")), "").into())
    }
}

/// Parser and checker.
pub fn check(source: &str) -> Result<hir::Program, Vec<Diag>> {
    let tree = tanda_syntax::parse(source)?;
    tanda_check::check(&tree, source)
}

fn compile(source: &str) -> Result<hir::Program, Failure> {
    // `compile` is only called from `guarded`, which already runs on a 256 MB stack.
    let tree = tanda_syntax::parse(source).map_err(|diags| problems(diags, source))?;
    tanda_check::check_here(&tree, source).map_err(|diags| problems(diags, source))
}

pub fn problems(diags: Vec<Diag>, source: &str) -> Failure {
    Failure::Refused(diags.into_iter().map(|d| Problem::diag(d, source)).collect())
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Mode {
    /// Nothing is written
    pub plan: bool,
    /// The program may read the standard input of this process. A server has its requests there.
    pub stdin: bool,
}

fn options(set: &Settings, mode: Mode) -> Options {
    let allow = |grant: &Grant| match grant {
        None => Allow::Nothing,
        Some(names) if names.is_empty() => Allow::All,
        Some(names) => Allow::These(names.clone()),
    };
    Options {
        root: set.root.clone(),
        read: set.read.clone(),
        write: set.write.clone(),
        read_only: set.read_only,
        exec: allow(&set.exec),
        net: allow(&set.net),
        env: allow(&set.env),
        plan: mode.plan,
        seconds: set.seconds,
        args: set.args.clone(),
        stdin: mode.stdin,
        ..Options::default()
    }
}

fn limits(set: &Settings) -> Limits {
    Limits { seconds: set.seconds, steps: set.steps.unwrap_or(u64::MAX), ..Limits::default() }
}

/// Runs the statements of a program, or one of its tests, in the interpreter or as code of the processor.
fn execute(program: &hir::Program, test: Option<usize>, host: &dyn Host, set: &Settings) -> Result<Value, Error> {
    let limits = limits(set);
    if set.native {
        use tanda_native::Start;
        let Limits { seconds, items, depth, bytes, steps } = limits;
        let limits = tanda_native::Limits { seconds, items, depth, bytes, steps };
        return tanda_native::run(program, test.map_or(Start::Main, Start::Test), host, &limits, &native_options()).0;
    }
    match test {
        None => tanda_vm::run(program, host, &limits),
        Some(index) => tanda_vm::run_test(program, index, host, &limits).map(|()| Value::Unit),
    }
}

/// In a debug build `TANDA_NATIVE` can ask for the interpreter of the IR, or for no memory from the n-th request on: `interpreter`,
/// `memory=17`, or both with a comma.
fn native_options() -> tanda_native::Options {
    let mut options = tanda_native::Options::default();
    if cfg!(debug_assertions) {
        for word in std::env::var("TANDA_NATIVE").unwrap_or_default().split(',') {
            match word.strip_prefix("memory=") {
                Some(n) => options.checks.fail_at = n.parse().ok(),
                None if word == "interpreter" => options.engine = tanda_native::Engine::Interpreter,
                None => {}
            }
        }
    }
    options
}

/// Runs a program. `view` turns its value into what is shown, before anything is written: a value that cannot be shown changes nothing.
pub fn run<T: Send>(source: &str, set: &Settings, mode: Mode, job: &Job, view: fn(&Value) -> Result<T, Error>) -> Report<T> {
    let work = || {
        let program = match compile(source) {
            Ok(program) => program,
            Err(failure) => return Report::refused(failure),
        };
        let host = match LocalHost::new(options(set, mode)) {
            Ok(host) => Arc::new(host),
            Err(error) => return Report::refused(Problem::error(error, source).into()),
        };
        let door = Door(&host, job);
        let end = door
            .declare(&program.needs)
            .and_then(|()| job.begin(&host))
            .and_then(|()| execute(&program, None, &door, set))
            .and_then(|value| view(&value))
            .and_then(|shown| job.last(|| host.commit()).map(|changes| (shown, changes)));
        let end = end.map_err(|error| failed(error, job, source));
        let mut ran = host.started();
        ran.sort();
        ran.dedup();
        Report { printed: host.printed(), ran, end }
    };
    guarded(work).unwrap_or_else(|panic| {
        let back = job.undo().err().map(|e| format!("; {e}")).unwrap_or_default();
        Report::broken(panic + &back)
    })
}

/// Takes back the changes. When that does not work, the message says it.
fn failed(mut error: Error, job: &Job, source: &str) -> Failure {
    if let Err(second) = job.undo() {
        error.msg.push_str(&format!("; {}", second.msg));
    }
    Problem::error(error, source).into()
}

/// One test of a program: its name, what it printed and its error.
pub struct Tested {
    pub name: String,
    pub printed: Vec<String>,
    pub problem: Option<Problem>,
}

/// Runs the tests of a program one after the other. Each one starts with the files as they are, and its changes are taken back.
pub fn tests(source: &str, set: &Settings, job: &Job) -> Result<Vec<Tested>, Failure> {
    let work = || {
        let program = compile(source)?;
        let mut out = vec![];
        for (index, (name, _)) in program.tests.iter().enumerate() {
            let host = Arc::new(LocalHost::new(options(set, Mode::default())).map_err(|e| Problem::error(e, source))?);
            let door = Door(&host, job);
            let end =
                door.declare(&program.needs).and_then(|()| job.begin(&host)).and_then(|()| execute(&program, Some(index), &door, set));
            let problem = match (end, job.undo()) {
                (Err(error), _) | (Ok(_), Err(error)) => Some(Problem::error(error, source)),
                (Ok(_), Ok(())) => None,
            };
            out.push(Tested { name: name.clone(), printed: host.printed(), problem });
        }
        Ok(out)
    };
    guarded(work).unwrap_or_else(|panic| {
        let _ = job.undo();
        Report::<()>::broken(panic).end.map(|_| vec![])
    })
}

/// Takes back the last run that wrote files.
pub fn undo(set: &Settings, job: &Job) -> Result<Vec<Change>, Error> {
    job.last(|| tanda_host::undo(&set.root))
}
