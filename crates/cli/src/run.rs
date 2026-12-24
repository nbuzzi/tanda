//! Runs programs: from the text to the committed changes, on a thread with enough stack, and so that a run can be stopped at any moment
//! without leaving files half changed.
use crate::args::{Grant, Settings};
use crate::pack::{Pack, Packed};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use tanda_core::{hir, Change, Diag, Error, Extern, Host, Need, Sources, Span, Type, Value};
use tanda_host::{Allow, LocalHost, Options, Project};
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
    /// The same, also after the run
    seen: Mutex<Option<Arc<LocalHost>>>,
}

/// What stays after a run that failed or was stopped.
#[derive(Debug, Default, PartialEq)]
pub struct Stays {
    /// Programs that were started and libraries that were called
    pub ran: Vec<String>,
    /// What the program wrote with `save()`
    pub saved: Vec<Change>,
}

impl Stays {
    fn of(host: &LocalHost) -> Stays {
        let mut ran = host.started();
        ran.sort();
        Stays { ran, saved: host.saved() }
    }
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
        *lock(&self.seen) = Some(host.clone());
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
    /// Takes back what the run changed in files and did not save.
    fn undo(&self) -> Result<(), Error> {
        match lock(&self.active).take() {
            Some(host) => host.take_back(),
            None => Ok(()),
        }
    }
    /// From here on the program can do nothing outside of itself. The programs that it started are stopped, and what it changed in files
    /// and did not save is taken back. Waits for a run that is already writing its files.
    pub fn stop(&self) -> Result<(), Error> {
        self.stopped.store(true, SeqCst);
        match lock(&self.active).take() {
            Some(host) => host.stop(),
            None => Ok(()),
        }
    }
    /// What it leaves behind, after `stop`
    pub fn stays(&self) -> Stays {
        lock(&self.seen).as_deref().map(Stays::of).unwrap_or_default()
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
struct Door<'a> {
    host: &'a LocalHost,
    job: &'a Job,
    /// For a built program, whose user has no options to give
    built: bool,
}

impl Door<'_> {
    fn error(&self, error: Error) -> Error {
        if self.built {
            crate::built::for_its_user(error)
        } else {
            error
        }
    }
}

impl Host for Door<'_> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        self.job.check()?;
        self.host.call(name, args, types).map_err(|e| self.error(e))
    }
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.job.check()?;
        self.host.foreign(function, args).map_err(|e| self.error(e))
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.host.declare(needs).map_err(|e| self.error(e))
    }
    fn savepoint(&self) -> usize {
        self.host.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.job.check()?;
        self.host.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.host.commit()
    }
    fn print(&self, line: &str) {
        self.host.print(line)
    }
    fn going(&self) -> Result<(), Error> {
        self.job.check()
    }
}

/// A program as the user gave it
#[derive(Debug, PartialEq)]
pub struct Script {
    pub text: String,
    /// None when it came as a text. Then the files that it uses are looked for from the project folder on.
    pub file: Option<PathBuf>,
    /// For a built program: everything comes from here, and nothing from the project.
    pub pack: Option<Arc<Pack>>,
}

/// One error, ready to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub msg: String,
    /// The name of the file, when it is not the one of the program itself
    pub file: Option<String>,
    /// Line and column, from 1
    pub place: Option<(usize, usize)>,
    /// The text of that line
    pub line: String,
    pub fix: Option<String>,
}

impl Problem {
    fn new(code: &'static str, msg: String, span: Option<Span>, fix: Option<String>, sources: &Sources) -> Problem {
        let file = span.and_then(|s| sources.other(s)).map(String::from);
        let line = span.map_or("", |s| sources.line(s)).to_string();
        Problem { code, msg, file, place: span.map(|s| sources.place(s)), line, fix }
    }
    pub fn error(error: Error, sources: &Sources) -> Problem {
        Problem::new(error.code, error.msg, error.span, None, sources)
    }
    /// Without a program
    pub fn alone(error: Error) -> Problem {
        Problem::error(error, &Sources::new(""))
    }
    fn diag(diag: Diag, sources: &Sources) -> Problem {
        Problem::new(diag.code, diag.msg, Some(diag.span), diag.fix.map(|f| f.text), sources)
    }
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    /// The parser or the checker refused it, and nothing ran.
    Refused(Vec<Problem>),
    Failed(Box<Problem>),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Failure {
        Failure::Failed(Box::new(problem))
    }
}

/// What came out of a run. `T` is its value in the form that the reader asked for.
#[derive(Debug)]
pub struct Report<T> {
    pub printed: Vec<String>,
    /// There were lines, and they went out as they were printed.
    pub live: bool,
    /// For an error: what is not taken back.
    pub stays: Stays,
    pub end: Result<(T, Vec<Change>), Failure>,
}

impl<T> Report<T> {
    fn refused(failure: Failure) -> Self {
        Report { printed: vec![], live: false, stays: Stays::default(), end: Err(failure) }
    }
    /// For an error in this program itself, a panic.
    pub fn broken(msg: String) -> Self {
        Report::refused(Problem::alone(Error::new("R009", format!("error inside of tanda: {msg}"))).into())
    }
}

/// Parser and checker. The files that the program uses are added to `sources`.
pub fn check(sources: &mut Sources, script: &Script, set: &Settings) -> Result<hir::Program, Vec<Diag>> {
    let tree = match &script.pack {
        Some(pack) => tanda_syntax::load(sources, &mut Packed(pack))?,
        None => tanda_syntax::load(sources, &mut Project::new(&set.root, script.file.as_deref()))?,
    };
    tanda_check::check_all(&tree, sources)
}

pub fn problems(diags: Vec<Diag>, sources: &Sources) -> Failure {
    Failure::Refused(diags.into_iter().map(|d| Problem::diag(d, sources)).collect())
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Mode {
    /// Nothing is written
    pub plan: bool,
    /// The program may read the standard input of this process. A server has its requests there.
    pub stdin: bool,
    /// Takes the lines of `print` as they come, when the run has no limit of time.
    pub live: Option<fn(&str)>,
    /// This is a program made by `tanda build`.
    pub built: bool,
}

/// Does what the program declares fit into what is allowed?
pub fn fits(needs: &[Need], set: &Settings) -> Result<(), Error> {
    LocalHost::new(options(set, Mode::default()))?.declare(needs)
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
        lib: allow(&set.lib),
        plan: mode.plan,
        seconds: set.seconds,
        args: set.args.clone(),
        stdin: mode.stdin,
        live: mode.live.filter(|_| set.seconds.is_none()),
        undo: !mode.built,
        ..Options::default()
    }
}

fn limits(set: &Settings) -> Limits {
    Limits { seconds: set.seconds, steps: set.steps.unwrap_or(u64::MAX), ..Limits::default() }
}

/// Runs a program. `view` turns its value into what is shown, before anything is written: a value that cannot be shown changes nothing.
pub fn run<T: Send>(script: &Script, set: &Settings, mode: Mode, job: &Job, view: fn(&Value) -> Result<T, Error>) -> Report<T> {
    let work = || {
        let mut sources = Sources::new(&*script.text);
        let program = match check(&mut sources, script, set) {
            Ok(program) => program,
            Err(diags) => return Report::refused(problems(diags, &sources)),
        };
        let host = match LocalHost::new(options(set, mode)) {
            Ok(host) => Arc::new(host),
            Err(error) => return Report::refused(Problem::error(error, &sources).into()),
        };
        let door = Door { host: &host, job, built: mode.built };
        let end = door
            .declare(&program.needs)
            .and_then(|()| job.begin(&host))
            .and_then(|()| tanda_vm::run(&program, &door, &limits(set)))
            .and_then(|value| view(&value))
            .and_then(|shown| job.last(|| host.commit()).map(|changes| (shown, changes)));
        let end = end.map_err(|error| failed(error, job, &sources));
        Report { printed: host.printed(), live: host.is_live(), stays: Stays::of(&host), end }
    };
    guarded(work).unwrap_or_else(|panic| {
        let back = job.undo().err().map(|e| format!("; {e}")).unwrap_or_default();
        Report::broken(panic + &back)
    })
}

/// Takes back the changes. When that does not work, the message says it.
fn failed(mut error: Error, job: &Job, sources: &Sources) -> Failure {
    if let Err(second) = job.undo() {
        error.msg.push_str(&format!("; {}", second.msg));
    }
    Problem::error(error, sources).into()
}

/// One test of a program: its name, what it printed and its error.
pub struct Tested {
    pub name: String,
    pub printed: Vec<String>,
    pub problem: Option<Problem>,
}

/// Runs the tests of a program one after the other. Each one starts with the files as they are, and its changes are taken back.
pub fn tests(script: &Script, set: &Settings, job: &Job) -> Result<Vec<Tested>, Failure> {
    let work = || {
        let mut sources = Sources::new(&*script.text);
        let program = check(&mut sources, script, set).map_err(|diags| problems(diags, &sources))?;
        let mut out = vec![];
        for (index, (name, _)) in program.tests.iter().enumerate() {
            let set_up = Options { hold: true, ..options(set, Mode::default()) };
            let host = Arc::new(LocalHost::new(set_up).map_err(|e| Problem::error(e, &sources))?);
            let door = Door { host: &host, job, built: false };
            let end = door
                .declare(&program.needs)
                .and_then(|()| job.begin(&host))
                .and_then(|()| tanda_vm::run_test(&program, index, &door, &limits(set)));
            let problem = match (end, job.undo()) {
                (Err(error), _) | (Ok(()), Err(error)) => Some(Problem::error(error, &sources)),
                (Ok(()), Ok(())) => None,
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
