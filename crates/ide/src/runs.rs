//! Plan, run, test and undo, with exactly the permissions that the person gave.
use crate::apart::{self, Apart, End, Order};
use crate::engine::{Going, Local, Open};
use crate::load::{compile_keeping, failed, refused, STACK};
use crate::needs::{self, Grant};
use crate::protocol::{limit, Fault};
use crate::session::Events;
use crate::{files, lock, paths};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tanda_core::{hir, Change, Error, Host, Need, Sources, Type, Value};
use tanda_host::{LocalHost, Programs};
use tanda_vm::Limits;

const TICK: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, PartialEq)]
pub enum How {
    Plan,
    Run,
    Test,
}

/// One run, as seen by whoever wants to stop it.
#[derive(Default)]
pub struct Job {
    stop: Arc<AtomicBool>,
    programs: Arc<Programs>,
    /// The host while the program runs. Locked during the last step.
    active: Mutex<Option<Arc<LocalHost>>>,
    /// The same, also after the run
    seen: Mutex<Option<Arc<LocalHost>>>,
    /// What the runs before that one started: of the tests of one program
    ran_before: Mutex<Vec<String>>,
    /// The last step is done: what had to be written is written.
    finished: AtomicBool,
    /// The process that runs the program, when it is not this one
    apart: Mutex<Option<Arc<Apart>>>,
}

impl Job {
    fn check(&self) -> Result<(), Error> {
        match self.stop.load(SeqCst) {
            true => Err(Error::new("R009", "stopped")),
            false => Ok(()),
        }
    }
    fn begin(&self, host: &Arc<LocalHost>) -> Result<(), Error> {
        let mut active = lock(&self.active);
        self.check()?;
        *active = Some(host.clone());
        if let Some(before) = lock(&self.seen).replace(host.clone()) {
            lock(&self.ran_before).extend(started(&before));
        }
        Ok(())
    }
    /// What must not be interrupted: `stop` waits for it, and after `stop` it is not done.
    fn last<T>(&self, f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        let mut active = lock(&self.active);
        self.check()?;
        let out = f();
        if out.is_ok() {
            self.finished.store(true, SeqCst);
            *active = None;
        }
        out
    }
    fn undo(&self) -> Result<(), Error> {
        lock(&self.active).take().map_or(Ok(()), |host| host.rollback(0))
    }
    /// From here on the program can do nothing, what it started has ended, and what it changed in files is taken back. Waits for a run that
    /// is already writing its files.
    pub fn stop(&self) -> Result<(), Error> {
        self.stop.store(true, SeqCst);
        // Before the files, which started programs could still write.
        self.programs.stop();
        let apart = lock(&self.apart).clone();
        if let Some(apart) = apart {
            return apart.stop();
        }
        let host = lock(&self.active).clone();
        if let Some(host) = host {
            let _ = host.stop();
        }
        self.undo()
    }
    /// From here on `stop` is its stop. An error when `stop` came first.
    fn attach(&self, apart: &Arc<Apart>) -> Result<(), Error> {
        let mut there = lock(&self.apart);
        self.check()?;
        *there = Some(apart.clone());
        Ok(())
    }
    /// The other process did not take the program, so `stop` is again about a run in this one.
    fn detach(&self) {
        *lock(&self.apart) = None;
    }
    pub(crate) fn finished(&self) -> bool {
        self.finished.load(SeqCst)
    }
    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(SeqCst)
    }
    pub(crate) fn programs(&self) -> Arc<Programs> {
        self.programs.clone()
    }
    /// The programs that the run started
    pub(crate) fn ran(&self) -> Vec<String> {
        let mut ran = lock(&self.seen).as_deref().map(started).unwrap_or_default();
        ran.extend(lock(&self.ran_before).iter().cloned());
        ran.sort();
        ran.dedup();
        ran
    }
}

/// What is printed, on its way to the window.
#[derive(Default)]
pub(crate) struct Paper {
    text: String,
    /// How much of `text` was sent
    sent: usize,
    full: bool,
    /// What the tests before this one printed
    before: usize,
}

impl Paper {
    pub(crate) fn line(&mut self, line: &str) {
        if self.full {
            return;
        }
        if self.before + self.text.len() + line.len() + 1 > limit("printedBytes") {
            self.full = true;
            self.text.push_str("... the rest is not shown: a program can print 1 MB here\n");
            return;
        }
        self.text.push_str(line);
        self.text.push('\n');
    }
}

/// What the program sees of the host: nothing after it was stopped. What it prints goes to the window.
struct Door<'a> {
    host: &'a LocalHost,
    job: &'a Job,
    paper: &'a Mutex<Paper>,
}

impl Host for Door<'_> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        self.job.check()?;
        self.host.call(name, args, types)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.host.declare(needs)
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
        lock(self.paper).line(line);
    }
}

/// Counts what the differences of one answer take.
pub(crate) fn changes(all: &[Change]) -> Vec<Json> {
    let mut left = limit("diffBytes");
    let whole = all.iter().map(|c| c.diff.len()).sum::<usize>() <= left;
    let one = |c: &Change| {
        let diff = Some(&c.diff).filter(|d| whole || d.len() <= left);
        left -= diff.map_or(0, |d| d.len());
        // `a.ts -> b.ts` is how the host writes a move.
        let (from, path) = match c.path.split_once(" -> ").filter(|_| c.kind == "move") {
            Some((from, to)) => (Some(from), to),
            None => (None, &*c.path),
        };
        let mut out = json!({"path": path, "kind": c.kind, "added": c.added, "removed": c.removed, "diff": diff});
        if let Some(from) = from {
            out["from"] = from.into();
        }
        out
    };
    all.iter().map(one).collect()
}

/// A question to the person, and who waits for the answer. `Some(true)`: for this folder.
pub struct Question {
    pub answer: Sender<Option<bool>>,
}

/// The place of the one program. It is free again when this goes away.
struct Turn<'a>(&'a Open, Arc<Job>);

impl<'a> Turn<'a> {
    fn take(open: &'a Open) -> Result<Turn<'a>, Fault> {
        let mut now = lock(&open.program);
        if now.is_some() {
            return Err(Fault::new("E_BUSY", "a program is running in this folder"));
        }
        if open.closed() {
            return Err(cancelled(&[]));
        }
        let job = Arc::new(Job::default());
        *now = Some(job.clone());
        Ok(Turn(open, job))
    }
}
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *lock(&self.0.program) = None;
    }
}

fn cancelled(ran: &[String]) -> Fault {
    Fault::new("E_CANCELLED", "it was stopped, and no file was changed").data(json!({"ran": ran}))
}

/// Does `f` on a thread with enough stack. This thread sends what is printed, and stops the job when nobody wants it any more.
pub(crate) fn guarded<T: Send>(
    stopped_outside: &dyn Fn() -> bool,
    job: &Job,
    paper: &Mutex<Paper>,
    say: impl Fn(Vec<&str>),
    f: impl FnOnce() -> T + Send,
) -> Result<T, Fault> {
    let flush = || {
        let part = {
            let mut paper = lock(paper);
            let part = paper.text[paper.sent..].to_string();
            paper.sent = paper.text.len();
            part
        };
        if !part.is_empty() {
            say(part.strip_suffix('\n').unwrap_or(&part).split('\n').collect());
        }
    };
    std::thread::scope(|scope| {
        let (send, receive) = channel::<()>();
        let work = move || {
            // Goes away with the thread, also after a panic.
            let _send = send;
            f()
        };
        let broken = |e: String| Fault::new("E_INTERNAL", format!("error inside of tanda: {e}"));
        let thread = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, work).map_err(|e| broken(e.to_string()))?;
        let mut stopped = false;
        while receive.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
            flush();
            if !stopped && stopped_outside() {
                stopped = true;
                let _ = job.stop();
            }
        }
        let end = thread.join();
        flush();
        end.map_err(|panic| {
            let back = job.stop().err().map(|e| format!("; {}", e.msg)).unwrap_or_default();
            let text = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
            broken(text.unwrap_or_default() + &back)
        })
    })
}

/// Everything that a run needs, after the person was asked.
pub(crate) struct Ready<'a> {
    pub(crate) program: &'a hir::Program,
    pub(crate) sources: &'a Sources<'a>,
    pub(crate) options: tanda_host::Options,
    pub(crate) limits: Limits,
    /// As code of the processor. Only in a process of its own.
    pub(crate) native: bool,
}

impl Ready<'_> {
    /// The statements of the program, or one of its tests.
    fn execute(&self, test: Option<usize>, host: &dyn Host) -> Result<Value, Error> {
        if self.native {
            use tanda_native::Start;
            let Limits { seconds, items, depth, bytes, steps, .. } = self.limits;
            let limits = tanda_native::Limits { seconds: seconds.unwrap_or(u64::MAX), items, depth, bytes, steps };
            let mut options = tanda_native::Options::default();
            // What the program may write into must not have a part in making its code.
            options.keep_out.push(self.options.root.clone());
            options.keep_out.extend(self.options.write.iter().cloned());
            return tanda_native::run(self.program, test.map_or(Start::Main, Start::Test), host, &limits, &options).0;
        }
        match test {
            None => tanda_vm::run(self.program, host, &self.limits),
            Some(index) => tanda_vm::run_test(self.program, index, host, &self.limits).map(|()| Value::Unit),
        }
    }
}

impl Local {
    pub fn program(&self, open: &Arc<Open>, input: &Json, going: &Going, how: How) -> Result<Json, Fault> {
        let wrong = |why: &str| Fault::new("E_INPUT", why);
        let tag = tag(input)?;
        let path = input["path"].as_str().ok_or_else(|| wrong("path is the name of the program"))?;
        if paths::parts(path)?.is_empty() {
            return Err(wrong("the folder is no program"));
        }
        let source = input["text"].as_str().ok_or_else(|| wrong("text is the program"))?;
        if source.len() > limit("fileBytes") {
            return Err(files::large("fileBytes"));
        }
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let turn = Turn::take(open)?;
        // `trust.forget` writes first and then stops what has its turn, so one of the two is seen here.
        if !self.known(open).trusted {
            return Err(Fault::new("E_TRUST", "this folder is not trusted any more"));
        }
        let job = &turn.1;
        let paper = Mutex::new(Paper::default());
        let began = Instant::now();
        let stopped = || going.stopped();
        let quiet = |_: Vec<&str>| {};
        let ended =
            |ok: bool, value: String, changes: Vec<Json>, problems: Vec<Json>, ran: Vec<String>, printed: String, since: Instant| {
                json!({
                    "ok": ok, "value": value, "printed": printed, "changes": changes, "problems": problems, "ran": ran,
                    "milliseconds": since.elapsed().as_millis() as u64,
                })
            };
        let not_run = |problems: Vec<Json>| match how {
            How::Test => json!({"tests": [], "problems": problems}),
            _ => ended(false, String::new(), vec![], problems, vec![], String::new(), began),
        };
        // A plan and the debugger stay with the interpreter.
        let wants = how != How::Plan && self.settings().native;

        let (compiled, sources, used, can) = guarded(&stopped, job, &paper, quiet, || {
            let (compiled, sources, used) = compile_keeping(&open.work, path, source);
            let can = wants && compiled.as_ref().is_ok_and(|(program, _)| cfg!(target_arch = "x86_64") && tanda_native::can_run(program));
            (compiled, sources, used, can)
        })?;
        let (program, lines) = match compiled {
            Ok(good) => good,
            Err(diags) => return Ok(self.seen(open, how, path, not_run(refused(&diags, &sources)))),
        };
        let wanted = match needs::wanted(&open.work, &program.needs, how == How::Plan) {
            Ok(wanted) => wanted,
            Err(error) => return Ok(self.seen(open, how, path, not_run(vec![failed(&error, &sources)]))),
        };
        self.permit(open, tag, path, &wanted, going)?;

        let mut options = needs::options(&open.work, &wanted, &program.needs, how == How::Plan);
        options.seconds = Some(self.settings().run_seconds);
        options.programs = Some(job.programs.clone());
        // Only a run serves side by side, as with the command.
        let workers = if how == How::Run { usize::try_from(self.settings().workers).unwrap_or(1) } else { 1 };
        let limits = Limits { seconds: options.seconds, stop: Some(job.stop.clone()), workers, ..Limits::default() };
        let seconds = self.settings().run_seconds;
        let ready = Ready { program: &program, sources: &sources, options, limits, native: false };
        let say = |lines: Vec<&str>| going.call.events.send("program.printed", json!({"tag": tag, "lines": lines}));
        let began = Instant::now();
        if can {
            let order = Order {
                folder: open.work.clone(),
                path: path.into(),
                text: source.into(),
                used,
                grants: wanted,
                seconds,
                tests: how == How::Test,
            };
            let events = &going.call.events;
            let apart = guarded(&stopped, job, &paper, say, || self.apart(job, &order, &paper, tag, events))?;
            if let Some((end, tested)) = apart {
                let printed = lock(&paper).text.clone();
                let lost = |how: String| {
                    let why = format!(
                        "the native code ended unexpectedly ({how}). What it wrote before it started a program can be taken back with undo"
                    );
                    failed(&Error::new("R009", why), &sources)
                };
                let ran_of = |done: &Json| serde_json::from_value::<Vec<String>>(done["ran"].clone()).unwrap_or_default();
                let mut answer = match end {
                    End::Stopped { ran } => return Err(cancelled(&ran)),
                    End::Done(done) if job.stopped() && (how == How::Test || done.get("ok").is_none()) => {
                        return Err(cancelled(&ran_of(&done)))
                    }
                    // The stop ended it before it could say anything, so nothing is known about what it did.
                    End::Died(_) if job.stopped() => {
                        let why = "it was stopped. What it wrote before it started a program can be taken back with undo";
                        return Err(Fault::new("E_CANCELLED", why).data(json!({"ran": []})));
                    }
                    End::Done(done) if how == How::Test => match done.get("tests") {
                        Some(tests) => json!({"tests": tests, "problems": []}),
                        None => json!({"tests": tested, "problems": [done["problem"]]}),
                    },
                    End::Died(how_it_ended) if how == How::Test => json!({"tests": tested, "problems": [lost(how_it_ended)]}),
                    End::Done(done) => match done.get("ok") {
                        Some(ok) => {
                            let list = ok[1].as_array().cloned().unwrap_or_default();
                            self.changed(open, &list, events);
                            let value = ok[0].as_str().unwrap_or_default().into();
                            ended(true, value, list, vec![], ran_of(&done), printed, began)
                        }
                        None => ended(false, String::new(), vec![], vec![done["problem"].clone()], ran_of(&done), printed, began),
                    },
                    End::Died(how_it_ended) => ended(false, String::new(), vec![], vec![lost(how_it_ended)], vec![], printed, began),
                };
                answer["native"] = true.into();
                return Ok(self.seen(open, how, path, answer));
            }
            // All guarantees hold in the interpreter too, and whoever asked for native code hears of it.
            lock(&paper).line("note: native code could not be started here, so the interpreter runs the program");
        }
        let answer = match how {
            How::Test => {
                let said = |test: &Json| going.call.events.send("program.tested", json!({"tag": tag, "test": test}));
                let tests = guarded(&stopped, job, &paper, say, || tests(&ready, job, &lines, &said))?;
                if job.check().is_err() {
                    return Err(cancelled(&tests.map(|t| t.1).unwrap_or_default()));
                }
                match tests {
                    Ok((tests, _)) => json!({"tests": tests, "problems": []}),
                    Err(problem) => json!({"tests": [], "problems": [problem]}),
                }
            }
            _ => {
                let (end, ran) = guarded(&stopped, job, &paper, say, || run(&ready, job, &paper))?;
                if end.is_err() && job.check().is_err() {
                    return Err(cancelled(&ran));
                }
                let printed = lock(&paper).text.clone();
                match end {
                    Ok((value, list)) => {
                        let list = changes(&list);
                        if how == How::Run {
                            self.changed(open, &list, &going.call.events);
                        }
                        ended(true, value, list, vec![], ran, printed, began)
                    }
                    Err(problem) => ended(false, String::new(), vec![], vec![problem], ran, printed, began),
                }
            }
        };
        Ok(self.seen(open, how, path, answer))
    }

    /// Runs it in a process of its own. None: there is no such process to be had, and nothing has run.
    fn apart(&self, job: &Job, order: &Order, paper: &Mutex<Paper>, tag: &str, events: &Events) -> Option<(End, Vec<Json>)> {
        let (apart, mut output) = Apart::start(self.tanda()?).ok()?;
        // A stop that came first ends the run, and `Drop` of the pipes ends the process.
        if job.attach(&apart).is_err() {
            apart.stop_unheard();
            return Some((End::Stopped { ran: vec![] }, vec![]));
        }
        if !apart.send(&mut output, order) {
            apart.stop_unheard();
            job.detach();
            return job.stopped().then(|| (End::Stopped { ran: vec![] }, vec![]));
        }
        let mut tested = vec![];
        let end = apart.read(output, |message| apart::pass_on(message, paper, tag, events, &mut tested));
        Some((end, tested))
    }

    /// Asks for what is not allowed yet, and waits for the answer.
    pub(crate) fn permit(&self, open: &Open, tag: &str, path: &str, wanted: &[Grant], going: &Going) -> Result<(), Fault> {
        if going.stopped() {
            return Err(cancelled(&[]));
        }
        let granted = self.known(open).granted;
        let missing: Vec<Grant> = wanted.iter().filter(|w| !granted.iter().any(|g| g.covers(w))).cloned().collect();
        if missing.is_empty() {
            return Ok(());
        }
        let (answer, receive) = channel();
        let token = open.questions.give(Question { answer })?;
        let events = &going.call.events;
        events.send("permissions.asked", json!({"tag": tag, "path": path, "permissions": needs::permissions(&missing), "token": token}));
        let answer = loop {
            match receive.recv_timeout(TICK) {
                Ok(answer) => break answer,
                Err(RecvTimeoutError::Timeout) if !going.stopped() => {}
                // Stopped, or too many other questions came
                Err(_) => {
                    let _ = open.questions.take(&token);
                    // An answer that came in this moment counts for nothing.
                    events.send("permissions.closed", json!({"tag": tag}));
                    return Err(cancelled(&[]));
                }
            }
        };
        match answer {
            None => Err(Fault::new("E_DENIED", "the person said no")),
            Some(false) => Ok(()),
            Some(true) => self.store.change(|state| {
                let folder = state.folder_mut(&open.place);
                // Not when the trust was taken away in the meantime.
                if folder.trusted {
                    folder.granted.retain(|g| !missing.iter().any(|m| m.covers(g)));
                    folder.granted.extend(missing);
                    folder.granted.sort();
                }
            }),
        }
    }

    /// Tells the window at once which files a run changed.
    fn changed(&self, open: &Open, list: &[Json], events: &Events) {
        let both = list.iter().flat_map(|c| [c["path"].as_str(), c["from"].as_str()]);
        let names: BTreeSet<&str> = both.flatten().filter(|p| paths::parts(p).is_ok()).collect();
        for name in &names {
            open.watch.own(&open.root.real.join(name.replace('/', std::path::MAIN_SEPARATOR_STR)));
        }
        if !names.is_empty() {
            events.send("files.changed", json!({"paths": names}));
        }
    }

    pub fn undo(&self, open: &Open, going: &Going) -> Result<Json, Fault> {
        let turn = Turn::take(open)?;
        let paper = Mutex::new(Paper::default());
        let out =
            guarded(&|| going.stopped(), &turn.1, &paper, |_| {}, || turn.1.last(|| Ok(tanda_host::undo(&open.work, &|| turn.1.check()))))?;
        let (done, unsaid) = out.unwrap_or_else(|e| (Err(e), tanda_host::Unsaid::default()));
        let taken = match done {
            Ok(taken) => {
                unsaid.said();
                taken
            }
            Err(e) => {
                unsaid.said();
                let code = match &*e.msg {
                    m if m.starts_with(tanda_host::NO_RUN) => "E_NOT_FOUND",
                    m if m.starts_with(tanda_host::STILL_RUNNING) => "E_BUSY",
                    m if m.contains(tanda_host::CHANGED) => "E_CHANGED",
                    _ if turn.1.check().is_err() => "E_CANCELLED",
                    _ => "E_IO",
                };
                return Err(Fault::new(code, e.msg));
            }
        };
        let list = changes(&taken.changes);
        self.changed(open, &list, &going.call.events);
        Ok(json!({ "changes": list }))
    }
}

pub fn tag(input: &Json) -> Result<&str, Fault> {
    let tag = input["tag"].as_str().filter(|t| t.chars().count() <= limit("tagCharacters"));
    tag.ok_or_else(|| Fault::new("E_INPUT", "tag is a text of at most 64 characters"))
}

type Done<T> = Result<T, Json>;

pub(crate) fn run(ready: &Ready, job: &Job, paper: &Mutex<Paper>) -> (Done<(String, Vec<Change>)>, Vec<String>) {
    let host = match LocalHost::new(ready.options.clone()) {
        Ok(host) => Arc::new(host),
        Err(error) => return (Err(failed(&error, ready.sources)), vec![]),
    };
    let door = Door { host: &host, job, paper };
    let end =
        door.declare(&ready.program.needs).and_then(|()| job.begin(&host)).and_then(|()| ready.execute(None, &door)).and_then(|value| {
            let shown = if matches!(value, Value::Unit) { String::new() } else { tanda_std::text(&value) };
            job.last(|| host.commit()).map(|changes| (shown, changes))
        });
    let end = end.map_err(|error| back(error, job, ready.sources));
    // Notes of the host about the run
    host.printed().iter().for_each(|line| lock(paper).line(line));
    (end, started(&host))
}

fn started(host: &LocalHost) -> Vec<String> {
    let mut ran = host.started();
    ran.sort();
    ran.dedup();
    ran
}

/// Takes back the changes. When that does not work, the message says it.
fn back(mut error: Error, job: &Job, sources: &Sources) -> Json {
    if let Err(second) = job.undo() {
        error.msg.push_str(&format!("; {}", second.msg));
    }
    failed(&error, sources)
}

/// One after the other, each with the files as they are. The changes of each one are taken back.
pub(crate) fn tests(ready: &Ready, job: &Job, lines: &[usize], said: &dyn Fn(&Json)) -> Done<(Vec<Json>, Vec<String>)> {
    let (mut out, mut ran, mut before) = (vec![], vec![], 0);
    for (index, (name, _)) in ready.program.tests.iter().enumerate() {
        let host = Arc::new(LocalHost::new(ready.options.clone()).map_err(|e| failed(&e, ready.sources))?);
        // What the tests print belongs to each of them, and all of it has the limit of one program.
        let own = Mutex::new(Paper { before, ..Paper::default() });
        let door = Door { host: &host, job, paper: &own };
        let end =
            door.declare(&ready.program.needs).and_then(|()| job.begin(&host)).and_then(|()| ready.execute(Some(index), &door).map(drop));
        let problem = match (end, job.undo()) {
            (Err(error), _) | (Ok(()), Err(error)) => Some(failed(&error, ready.sources)),
            (Ok(()), Ok(())) => None,
        };
        ran.extend(started(&host));
        if job.check().is_err() {
            break;
        }
        let printed = own.into_inner().unwrap_or_else(|broken| broken.into_inner()).text;
        before += printed.len();
        let line = lines.get(index).copied().unwrap_or(1);
        let test = json!({"name": name, "line": line, "ok": problem.is_none(), "printed": printed, "problem": problem});
        said(&test);
        out.push(test);
    }
    Ok((out, ran))
}
