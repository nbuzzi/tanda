//! Runs programs: from the text to the committed changes, on a thread with enough stack, and so that a run can be stopped at any moment
//! without leaving files half changed.
use crate::args::{Grant, Settings};
use crate::pack::{Pack, Packed};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tanda_core::{clock, hir, Change, Diag, Error, Extern, Host, Need, Sources, Span, Type, Value};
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
    /// Closes what is open, and takes back what the run changed in files and did not save.
    fn undo(&self) -> Result<(), Error> {
        match lock(&self.active).take() {
            Some(host) => host.take_back().inspect_err(|e| *lock(&self.left) = Some(e.clone())),
            None => Ok(()),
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
        if !self.job.stopped() {
            self.host.print(line)
        }
    }
    fn going(&self) -> Result<(), Error> {
        self.job.check()?;
        self.host.going()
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
    /// For the errors of several programs together
    fn of(&mut self, file: &str) {
        self.file.get_or_insert_with(|| file.into());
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

impl Failure {
    /// The errors of the program itself get its name.
    pub fn of(&mut self, file: &str) {
        match self {
            Failure::Refused(all) => all.iter_mut().for_each(|p| p.of(file)),
            Failure::Failed(one) => one.of(file),
        }
    }
}

impl Tested {
    pub fn of(&mut self, file: &str) {
        self.file = Some(file.into());
        if let Some(problem) = &mut self.problem {
            problem.of(file);
        }
    }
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
        late: mode.late,
        undo: !mode.built,
        ..Options::default()
    }
}

fn limits(set: &Settings) -> Limits {
    Limits { seconds: set.seconds, steps: set.steps.unwrap_or(u64::MAX), ..Limits::default() }
}

/// Runs the statements of a program, or one of its tests, in the interpreter or as code of the processor.
fn execute(program: &hir::Program, test: Option<usize>, host: &dyn Host, set: &Settings) -> Result<Value, Error> {
    let limits = limits(set);
    if set.native && !uses_vm_only(program) {
        use tanda_native::Start;
        let Limits { seconds, items, depth, bytes, steps, .. } = limits;
        let limits = tanda_native::Limits { seconds: seconds.unwrap_or(u64::MAX), items, depth, bytes, steps };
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
    /// The file with the test, when several are tested
    pub file: Option<String>,
    pub name: String,
    pub printed: Vec<String>,
    pub problem: Option<Problem>,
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

/// True when a program uses features added on `main` that native code does not lower yet.
fn uses_vm_only(program: &hir::Program) -> bool {
    use tanda_core::hir::{Expr, ExprKind};
    use tanda_core::Type;
    fn ty_vm(ty: &Type) -> bool {
        match ty {
            Type::Ptr | Type::Open(_) => true,
            Type::List(a) | Type::Option(a) => ty_vm(a),
            Type::Map(a, b) | Type::Result(a, b) => ty_vm(a) || ty_vm(b),
            Type::Tuple(items) => items.iter().any(ty_vm),
            Type::Fn(params, ret) => params.iter().any(ty_vm) || ty_vm(ret),
            Type::Record(r) => r.fields.iter().any(|(_, t)| ty_vm(t)),
            Type::Enum(e) => e.variants.iter().any(|(_, ts)| ts.iter().any(ty_vm)),
            _ => false,
        }
    }
    fn expr_vm(e: &Expr) -> bool {
        if ty_vm(&e.ty) {
            return true;
        }
        use ExprKind::*;
        match &e.kind {
            Extern(_, _) => true,
            Builtin { id, args, .. } => {
                matches!(tanda_core::builtins::ALL[*id as usize].name, "save" | "listen" | "connect" | "web_serve" | "service_run")
                    || args.iter().any(expr_vm)
            }
            Const(_) | Local(_) | FuncRef(_) | Break(_) | Continue(_) | Return(None) => false,
            Lambda(l) => expr_vm(&l.body),
            Let { value: a, .. }
            | Unary(_, a)
            | IntToFloat(a)
            | RangeToList(a)
            | ToJson(a)
            | Field(a, _)
            | JsonField(a, _)
            | Propagate { value: a, .. }
            | Return(Some(a))
            | Try(a) => expr_vm(a),
            Binary(_, a, b) | Range { from: a, to: b, .. } | Index(a, b) | Slice(a, b) | While(a, b) | For { iter: a, body: b, .. } => {
                expr_vm(a) || expr_vm(b)
            }
            Block { items, .. } | Call(_, items) | List(items) | Tuple(items) | Record(items) | Variant(_, items) => {
                items.iter().any(expr_vm)
            }
            Assign { value, .. } => expr_vm(value),
            CallValue(f, args) => expr_vm(f) || args.iter().any(expr_vm),
            Map(pairs) => pairs.iter().any(|(k, v)| expr_vm(k) || expr_vm(v)),
            Update { base, fields } => expr_vm(base) || fields.iter().any(|(_, v)| expr_vm(v)),
            If(a, b, c) => expr_vm(a) || expr_vm(b) || c.as_ref().is_some_and(|c| expr_vm(c)),
            Match { value, arms } => expr_vm(value) || arms.iter().any(|a| a.guard.as_ref().is_some_and(expr_vm) || expr_vm(&a.body)),
            Assert { cond, msg, .. } => expr_vm(cond) || msg.as_ref().is_some_and(|m| expr_vm(m)),
            Interp(parts) => parts.iter().any(|p| matches!(p, hir::Part::Value(e, _) if expr_vm(e))),
        }
    }
    !program.externs.is_empty()
        || !program.routes.is_empty()
        || std::iter::once(&program.main).chain(&program.funcs).chain(program.tests.iter().map(|(_, f)| f)).any(|f| {
            ty_vm(&f.result)
                || f.types.iter().any(ty_vm)
                || expr_vm(&f.body)
                || f.requires.iter().any(expr_vm)
                || f.ensures.iter().any(expr_vm)
        })
}
