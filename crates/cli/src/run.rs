//! Runs programs: from the text to the committed changes, on a thread with enough stack, and so that a run can be stopped at any moment
//! without leaving files half changed.
use crate::args::{Grant, Settings};
pub use crate::report::{Failure, Problem, Report, Tested};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tanda_core::{clock, hir, Change, Diag, Error, Extern, Host, Need, Sources, Span, Type, Value};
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
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.1.check()?;
        self.0.foreign(function, args)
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

/// A program as the user gave it
#[derive(Debug, PartialEq)]
pub struct Script {
    pub text: String,
    /// None when it came as a text. Then the files that it uses are looked for from the project folder on.
    pub file: Option<PathBuf>,
}

/// Parser and checker. The files that the program uses are added to `sources`.
pub fn check(sources: &mut Sources, script: &Script, set: &Settings) -> Result<hir::Program, Vec<Diag>> {
    let tree = tanda_syntax::load(sources, &mut Project::new(&set.root, script.file.as_deref()))?;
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
        let door = Door(&host, job);
        // Data whose parts are shared is small in memory and can be very long as a text.
        let until = Instant::now().checked_add(Duration::from_secs(set.seconds));
        let late = || Error::new("R009", format!("it took more than {} s to write the value of the program", set.seconds));
        let end = door
            .declare(&program.needs)
            .and_then(|()| job.begin(&host))
            .and_then(|()| tanda_vm::run(&program, &door, &limits(set)))
            .and_then(|value| clock::within(until, || view(&value)).unwrap_or_else(|clock::Over| Err(late())))
            .and_then(|shown| job.last(|| host.commit()).map(|changes| (shown, changes)));
        let end = end.map_err(|error| failed(error, job, &sources));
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
fn failed(mut error: Error, job: &Job, sources: &Sources) -> Failure {
    if let Err(second) = job.undo() {
        error.msg.push_str(&format!("; {}", second.msg));
    }
    Problem::error(error, sources).into()
}

/// Runs the tests of a program one after the other. Each one starts with the files as they are, and its changes are taken back.
pub fn tests(script: &Script, set: &Settings, job: &Job) -> Result<Vec<Tested>, Failure> {
    let work = || {
        let mut sources = Sources::new(&*script.text);
        let program = check(&mut sources, script, set).map_err(|diags| problems(diags, &sources))?;
        let mut out = vec![];
        for (index, (name, _)) in program.tests.iter().enumerate() {
            let host = Arc::new(LocalHost::new(options(set, Mode::default())).map_err(|e| Problem::error(e, &sources))?);
            let door = Door(&host, job);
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
