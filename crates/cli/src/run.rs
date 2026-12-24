//! Runs programs: from the text to the committed changes, on a thread with enough stack, and so that a run can be stopped at any moment
//! without leaving files half changed.
use crate::args::{Grant, Settings};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tanda_core::foreign::Closing;
use tanda_core::{clock, hir, Change, Diag, End, Error, Extern, Host, Need, Sources, Span, Type, Value};
use tanda_host::{Allow, LocalHost, Options, Project, TakenBack};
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
    /// What the run could not take back by itself. A stop that comes at that moment has to say it, because the run says nothing any more.
    left: Mutex<Option<Error>>,
}

/// What stays after a run that failed or was stopped.
#[derive(Debug, Default, PartialEq)]
pub struct Stays {
    /// Programs that were started and libraries that were called
    pub ran: Vec<String>,
    /// Libraries that did not come back in time after a stop, so that nobody could close them
    pub not_closed: Vec<String>,
    /// What the program wrote with `save()`
    pub saved: Vec<Change>,
}

impl Stays {
    fn of(host: &LocalHost) -> Stays {
        let mut ran = host.started();
        ran.sort();
        Stays { ran, not_closed: host.not_closed(), saved: host.saved() }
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
            Some(host) => host.take_back().inspect_err(|e| *lock(&self.left) = Some(e.clone())),
            None => Ok(()),
        }
    }
    /// From here on the program can do nothing outside of itself. The programs that it started are stopped, and what it changed in files
    /// and did not save is taken back. Waits for a run that is already writing its files.
    pub fn stop(&self) -> Result<(), Error> {
        self.tell();
        match lock(&self.active).take() {
            Some(host) => host.stop(),
            None => lock(&self.left).take().map_or(Ok(()), Err),
        }
    }
    /// Only the beginning of `stop`: from here on the run comes to its end by itself.
    fn tell(&self) {
        self.stopped.store(true, SeqCst);
        // The last step may be waiting for another run, and nobody else can tell it.
        if let Some(host) = lock(&self.seen).as_deref() {
            host.interrupt();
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
        // All together, so that they need the time of the slowest one and not of all.
        jobs.values().for_each(|job| job.tell());
        for job in jobs.values() {
            if let Err(error) = job.stop() {
                eprintln!("{error}");
            }
            let line = crate::output::not_closed(&job.stays());
            if !line.is_empty() {
                eprintln!("{line}");
            }
        }
        crate::leave()
    }
}

/// What the program sees of the host: nothing after the run was stopped.
struct Door<'a>(&'a dyn Host, &'a Job);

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
    fn going(&self) -> Result<(), Error> {
        self.1.check()
    }
    /// Also after a stop, or its libraries would never be closed.
    fn end(&self, closing: &[Arc<Closing>], how: End) {
        self.0.end(closing, how)
    }
}

/// A program as the user gave it
#[derive(Debug, PartialEq)]
pub struct Script {
    pub text: String,
    /// None when it came as a text. Then the files that it uses are looked for from the project folder on.
    pub file: Option<PathBuf>,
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
    /// Takes the lines of `print` as they come, when the run has no limit of time.
    pub live: Option<fn(&str)>,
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
        let door = Door(&*host, job);
        // Data whose parts are shared is small in memory and can be very long as a text.
        let until = set.seconds.and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
        let late = || Error::new("R009", format!("it took more than {} s to write the value of the program", set.seconds.unwrap_or(0)));
        let end = door
            .declare(&program.needs)
            .and_then(|()| job.begin(&host))
            .and_then(|()| tanda_vm::run(&program, &door, &limits(set)))
            .and_then(|value| clock::within(until, || view(&value)).unwrap_or_else(|clock::Over| Err(late())))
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
            let door = Door(&*host, job);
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
pub fn undo(set: &Settings, job: &Job) -> Result<TakenBack, Error> {
    job.last(|| tanda_host::undo(&set.root, &|| job.check()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use tanda_core::Effect;

    /// Notes how it ended, and knows nothing else.
    #[derive(Default)]
    struct Ends(Mutex<Vec<(usize, End)>>);
    impl Host for Ends {
        fn call(&self, _: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
            Ok(Value::Unit)
        }
        fn declare(&self, _: &[Need]) -> Result<(), Error> {
            Ok(())
        }
        fn savepoint(&self) -> usize {
            0
        }
        fn rollback(&self, _: usize) -> Result<(), Error> {
            Ok(())
        }
        fn commit(&self) -> Result<Vec<Change>, Error> {
            Ok(vec![])
        }
        fn print(&self, _: &str) {}
        fn end(&self, closing: &[Arc<Closing>], how: End) {
            lock(&self.0).push((closing.len(), how));
        }
    }

    #[test]
    fn a_stopped_run_is_told_that_it_is_over() {
        let source = "needs lib\nextern \"./a\" { closing fn a_ends(); }\n1";
        let program = tanda_check::check(&tanda_syntax::parse(source).unwrap(), source).unwrap();
        let (host, job) = (Ends::default(), Job::default());
        let door = Door(&host, &job);
        tanda_vm::run(&program, &door, &Limits::default()).unwrap();
        job.stop().unwrap();
        assert!(door.call("exists", &[], &[]).is_err());
        door.end(&program.closing, End::Failed);
        assert_eq!(*lock(&host.0), [(1, End::Good), (1, End::Failed)]);
    }

    /// The run ends its wait and takes back its files before the stop comes to it.
    #[cfg(unix)]
    #[test]
    fn a_stop_says_what_the_run_could_not_take_back() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options { root: dir.path().into(), exec: Allow::All, ..Options::default() };
        let host = Arc::new(LocalHost::new(options).unwrap());
        host.declare(&[Effect::Write, Effect::Exec].map(|effect| Need { effect, scope: vec![] })).unwrap();
        let job = Job::default();
        job.begin(&host).unwrap();
        host.call("write", &[Value::str("x"), Value::str("1")], &[]).unwrap();
        // It finds the change on the disk.
        host.call("exec", &[Value::str("true"), Value::list(vec![])], &[]).unwrap();
        std::fs::write(dir.path().join("x"), "another").unwrap();
        let told = job.undo().unwrap_err();
        assert!(told.msg.contains('x'), "{told}");
        assert_eq!(job.stop(), Err(told));
        assert_eq!(job.stop(), Ok(()));
    }
}
