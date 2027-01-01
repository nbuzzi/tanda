//! Runs programs: from the text to the committed changes, on a thread with enough stack, and so that a run can be stopped at any moment
//! without leaving files half changed.
use crate::args::{Grant, Settings};
use crate::pack::{Pack, Packed};
pub use crate::report::{Failure, Problem, Report, Stays, Tested, Trace};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tanda_core::{clock, hir, Change, Diag, Error, Extern, Host, Need, Sources, Type, Value, Watched};
use tanda_host::outlet::{self, Stream};
use tanda_host::{Allow, LocalHost, Options, Project, TakenBack, Unsaid};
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
    unsaid: Mutex<Unsaid>,
    /// For `tanda --watch`
    watched: Option<Arc<Watched>>,
    /// Is a server answering, and was it asked to finish?
    serving: AtomicBool,
    closing: AtomicBool,
}

/// So long a server may take to answer what it has after a stop. Docker kills after 10 s, and Windows gives 5 s to a console that closes, and 3 s to a window.
const FINISH: Duration = Duration::from_secs(if cfg!(windows) { 2 } else { 8 });
/// Nobody wakes the two that wait for each other at the end of a server: they look this often.
const LOOK: Duration = Duration::from_millis(5);

fn stays_of(host: &LocalHost) -> Stays {
    let mut ran = host.started();
    ran.sort();
    Stays { ran, saved: host.saved() }
}

impl Job {
    pub fn watched(watched: Arc<Watched>) -> Job {
        Job { watched: Some(watched), ..Job::default() }
    }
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
    /// Closes what is open, and takes back what the run changed in files and did not save.
    fn undo(&self) -> Result<(), Error> {
        match lock(&self.active).take() {
            Some(host) => host.take_back().inspect_err(|e| *lock(&self.left) = Some(e.clone())),
            None => Ok(()),
        }
    }
    /// Lets a server answer what it has. Then, and at once without a server, `stop` can come.
    pub fn finish(&self) {
        self.closing.store(true, SeqCst);
        let end = Instant::now() + FINISH;
        while self.serving.load(SeqCst) && Instant::now() < end {
            std::thread::sleep(LOOK);
        }
    }
    fn serves(&self, on: bool) {
        // A server does not wait for who reads its output, also not when it has ended and says how.
        if on {
            outlet::begin();
        }
        self.serving.store(on, SeqCst);
        // What stands after the server in the program does not run any more, as with every other stop.
        while !on && self.closing.load(SeqCst) && !self.stopped() {
            std::thread::sleep(LOOK);
        }
    }
    /// From here on the program can do nothing outside of itself. The programs that it started are stopped, and what it changed in files
    /// and did not save is taken back. Waits for a run that is already writing its files.
    pub fn stop(&self) -> Result<(), Error> {
        self.stopped.store(true, SeqCst);
        // The last step may be waiting for another run or for the other side of a connection, and nobody else can tell it.
        if let Some(host) = lock(&self.seen).as_deref() {
            host.interrupt();
        }
        match lock(&self.active).take() {
            Some(host) => host.stop(),
            None => lock(&self.left).take().map_or(Ok(()), Err),
        }
    }
    /// Its result was shown, all of it. One that was stopped shows nothing.
    pub fn shown(&self) {
        if !self.stopped() {
            std::mem::take(&mut *lock(&self.unsaid)).said();
        }
    }
    /// What it leaves behind, after `stop`
    pub fn stays(&self) -> Stays {
        lock(&self.seen).as_deref().map(stays_of).unwrap_or_default()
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
                outlet::say(Stream::Err, format!("{error}\n").into_bytes());
            }
        }
        outlet::drain();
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
    fn request_until(&self, until: Option<std::time::Instant>) {
        self.host.request_until(until);
    }
    fn print(&self, line: &str) {
        if !self.job.stopped() {
            self.host.print(line)
        }
    }
    fn wait_any(&self, open: &[Value], longest: std::time::Duration) {
        self.host.wait_any(open, longest);
    }
    fn readable(&self, open: &[Value]) -> Option<Vec<bool>> {
        self.job.check().ok().and_then(|()| self.host.readable(open))
    }
    fn read_now(&self, open: &Value, max: usize) -> Option<Result<Option<Vec<u8>>, Error>> {
        self.job.check().err().map(Err).or_else(|| self.host.read_now(open, max))
    }
    fn write_now(&self, open: &Value, bytes: &[u8]) -> Option<Result<usize, Error>> {
        self.job.check().err().map(Err).or_else(|| self.host.write_now(open, bytes))
    }
    fn going(&self) -> Result<(), Error> {
        self.job.check()?;
        self.host.going()
    }
    fn watched(&self) -> Option<&Watched> {
        self.job.watched.as_deref()
    }
    fn serves(&self, on: bool) {
        self.job.serves(on);
    }
    fn closing(&self) -> bool {
        self.job.closing.load(SeqCst)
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

/// Parser and checker on the large stack provided by `guarded`. The files that the program uses are added to `sources`.
pub fn check(sources: &mut Sources, script: &Script, set: &Settings) -> Result<hir::Program, Vec<Diag>> {
    let tree = match &script.pack {
        Some(pack) => tanda_syntax::load(sources, &mut Packed(pack))?,
        None => tanda_syntax::load(sources, &mut Project::new(&set.root, script.file.as_deref()))?,
    };
    tanda_check::check_here(&tree, sources)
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
    /// What the user has not allowed is refused when it is used, and not because the program declares it
    pub late: bool,
    /// This is a program made by `tanda build`.
    pub built: bool,
    /// The lines of `log_info` and its kin go with those of `print`, to who asked for the run, and not to standard error.
    pub log_collected: bool,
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
        listen: allow(&set.listen),
        env: allow(&set.env),
        lib: allow(&set.lib),
        window: set.window,
        sound: set.sound,
        plan: mode.plan,
        // Only a plan shows them.
        diffs: mode.plan,
        seconds: set.seconds,
        args: set.args.clone(),
        stdin: mode.stdin,
        live: mode.live.filter(|_| set.seconds.is_none()),
        log_stderr: !mode.log_collected,
        late: mode.late,
        undo: !mode.built,
        trace: set.trace,
        ..Options::default()
    }
}

pub(crate) fn limits(set: &Settings) -> Limits {
    Limits {
        seconds: set.seconds,
        steps: set.steps.unwrap_or(u64::MAX),
        workers: set.workers,
        memory: set.memory.map(|mb| usize::try_from(mb).unwrap_or(usize::MAX)),
        ..Limits::default()
    }
}

/// Runs the statements of a program, or one of its tests, in the interpreter or as code of the processor.
fn execute(program: &hir::Program, test: Option<usize>, host: &dyn Host, set: &Settings) -> Result<Value, Error> {
    let limits = limits(set);
    if set.native && tanda_native::can_run(program) {
        use tanda_native::Start;
        let Limits { seconds, items, depth, bytes, steps, .. } = limits;
        let limits = tanda_native::Limits { seconds: seconds.unwrap_or(u64::MAX), items, depth, bytes, steps };
        return tanda_native::run(program, test.map_or(Start::Main, Start::Test), host, &limits, &native_options(set)).0;
    }
    if set.llvm {
        note("--llvm cannot run this program yet (it has routes or Shared): it runs in the interpreter");
    }
    match test {
        None => tanda_vm::run(program, host, &limits),
        Some(index) => tanda_vm::run_test(program, index, host, &limits).map(|()| Value::Unit),
    }
}

/// In a debug build `TANDA_NATIVE` can ask for the interpreter of the IR, or for no memory from the n-th request on: `interpreter`,
/// `memory=17`, or both with a comma.
pub(crate) fn native_options(set: &Settings) -> tanda_native::Options {
    let mut options = tanda_native::Options::default();
    // What the program may write into must not have a part in making its code.
    options.keep_out.push(set.root.clone());
    options.keep_out.extend(set.write.iter().cloned());
    if set.llvm || set.llvm_auto {
        options.cache = tanda_core::made_code::folder();
        options.release = set.release;
        options.wraps = set.wrap_overflow;
    }
    // It falls back by itself, and says nothing.
    if set.llvm_auto {
        options.engine = tanda_native::Engine::Auto;
    }
    if set.code.is_some() {
        (options.engine, options.built, options.release) = (tanda_native::Engine::Built, set.code.clone(), set.release);
        options.wraps = set.wrap_overflow;
    } else if set.llvm {
        if tanda_native::llvm::SUPPORTED {
            options.engine = tanda_native::Engine::Llvm;
        } else {
            note("--llvm is only for Linux and Windows on x86-64: it runs as with --native");
        }
    }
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

/// Says once on the error output that the run is not what was asked for.
fn note(text: &str) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, SeqCst) {
        outlet::say(Stream::Err, format!("note: {text}\n").into_bytes());
    }
}

/// Runs a program. `view` turns its value into what is shown, before anything is written: a value that cannot be shown changes nothing.
pub fn run<T: Send>(script: &Script, set: &Settings, mode: Mode, job: &Job, view: fn(&Value) -> Result<T, Error>) -> Report<T> {
    let work = || {
        let begun = Instant::now();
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
        // Data whose parts are shared is small in memory and can be very long as a text.
        let until = set.seconds.and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
        let late = || Error::new("R009", format!("it took more than {} s to write the value of the program", set.seconds.unwrap_or(0)));
        let end = door
            .declare(&program.needs)
            .and_then(|()| job.begin(&host))
            .and_then(|()| execute(&program, None, &door, set))
            .and_then(|value| clock::within(until, || view(&value)).unwrap_or_else(|clock::Over| Err(late())))
            .and_then(|shown| job.last(|| host.commit()).map(|changes| (shown, changes)));
        let end = end.map_err(|error| failed(error, job, &sources));
        let stays = stays_of(&host);
        let trace = set.trace.then(|| trace(&host, &stays, &end, mode.plan, begun.elapsed()));
        Report { printed: host.printed(), live: host.is_live(), stays, trace, end }
    };
    guarded(work).unwrap_or_else(|panic| {
        let back = job.undo().err().map(|e| format!("; {e}")).unwrap_or_default();
        Report::broken(panic + &back)
    })
}

/// What the run did. `wrote` is what stays written: the changes at the end, or after an error what `save()` wrote.
fn trace<T>(host: &LocalHost, stays: &Stays, end: &Result<(T, Vec<Change>), Failure>, plan: bool, took: Duration) -> Trace {
    let seen = host.accesses();
    let wrote = match end {
        Ok(_) if plan => &[][..],
        Ok((_, changes)) => changes,
        Err(_) => &stays.saved,
    };
    Trace {
        read: seen.read.into_iter().collect(),
        wrote: wrote.iter().map(|change| change.path.clone()).collect(),
        ran: stays.ran.clone(),
        reached: seen.reached.into_iter().collect(),
        env: seen.env.into_iter().collect(),
        ms: took.as_millis().try_into().unwrap_or(u64::MAX),
    }
}

/// Takes back the changes. When that does not work, the message says it.
fn failed(mut error: Error, job: &Job, sources: &Sources) -> Failure {
    if let Err(second) = job.undo() {
        error.msg.push_str(&format!("; {}", second.msg));
    }
    Problem::error(error, sources).into()
}

/// Runs the tests of a program one after the other. Each one starts with the files as they are, and its changes are taken back.
/// The program may declare more than the user allowed, because a test may need none of it. A test that uses it fails, also when a `try`
/// catches the error: without the option the program would not run at all, so what the test found out would mean nothing.
pub fn tests(script: &Script, set: &Settings, job: &Job) -> Result<Vec<Tested>, Failure> {
    let work = || {
        let mut sources = Sources::new(&*script.text);
        let program = check(&mut sources, script, set).map_err(|diags| problems(diags, &sources))?;
        let mut out = vec![];
        for (index, (name, _)) in program.tests.iter().enumerate() {
            let set_up = Options { hold: true, ..options(set, Mode { late: true, ..Mode::default() }) };
            let host = Arc::new(LocalHost::new(set_up).map_err(|e| Problem::error(e, &sources))?);
            let door = Door { host: &host, job, built: false };
            let end =
                door.declare(&program.needs).and_then(|()| job.begin(&host)).and_then(|()| execute(&program, Some(index), &door, set));
            // What the test itself says about it has a place.
            let end = match (end, host.refused()) {
                (Err(error), Some(refused)) if error.msg.contains(&refused.msg) => Err(error),
                (_, Some(refused)) => Err(refused),
                (end, None) => end,
            };
            let problem = match (end, job.undo()) {
                (Err(error), _) | (Ok(_), Err(error)) => Some(Problem::error(error, &sources)),
                (Ok(_), Ok(())) => None,
            };
            out.push(Tested { file: None, name: name.clone(), printed: host.printed(), problem });
        }
        Ok(out)
    };
    guarded(work).unwrap_or_else(|panic| {
        let _ = job.undo();
        Report::<()>::broken(panic).end.map(|_| vec![])
    })
}

/// Takes back the last run that wrote files. `job.shown` has to follow when the result was shown.
pub fn undo(set: &Settings, job: &Job) -> Result<TakenBack, Error> {
    job.last(|| {
        let (done, unsaid) = tanda_host::undo(&set.root, &|| job.check());
        *lock(&job.unsaid) = unsaid;
        done
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tanda_core::Effect;

    /// The run ends its wait and takes back its files before the stop comes to it.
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
