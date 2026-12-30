//! Plan, run, test and undo, with exactly the permissions that the person gave.
use crate::engine::{Going, Local, Open};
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
use tanda_core::{hir, Change, Diag, Error, Host, Need, Span, Type, Value};
use tanda_host::{LocalHost, Programs};
use tanda_vm::Limits;

/// For what calls itself for nested programs and values. It is only reserved.
const STACK: usize = 256 << 20;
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
        Ok(())
    }
    /// What must not be interrupted: `stop` waits for it, and after `stop` it is not done.
    fn last<T>(&self, f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        let mut active = lock(&self.active);
        self.check()?;
        let out = f();
        if out.is_ok() {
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
        let host = lock(&self.active).clone();
        if let Some(host) = host {
            let _ = host.stop();
        }
        self.undo()
    }
}

/// What is printed, on its way to the window.
#[derive(Default)]
struct Paper {
    text: String,
    /// How much of `text` was sent
    sent: usize,
    full: bool,
    /// What the tests before this one printed
    before: usize,
}

impl Paper {
    fn line(&mut self, line: &str) {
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

fn problem(code: &str, msg: &str, span: Option<Span>, fix: Option<&str>, source: &str) -> Json {
    let place = span.map(|s| s.place(source));
    json!({"code": code, "message": msg, "line": place.map(|p| p.0), "column": place.map(|p| p.1), "fix": fix})
}
fn failed(error: &Error, source: &str) -> Json {
    problem(error.code, &error.msg, error.span, None, source)
}
fn refused(diags: &[Diag], source: &str) -> Vec<Json> {
    diags.iter().map(|d| problem(d.code, &d.msg, Some(d.span), d.fix.as_ref().map(|f| &*f.text), source)).collect()
}

/// The program, and the line of each test.
fn compile(source: &str) -> Result<(hir::Program, Vec<usize>), Vec<Diag>> {
    let tree = tanda_syntax::parse(source)?;
    let lines = tree.tests.iter().map(|t| t.span.place(source).0).collect();
    Ok((tanda_check::check(&tree, source)?, lines))
}

/// Counts what the differences of one answer take.
fn changes(all: &[Change]) -> Vec<Json> {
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
fn guarded<T: Send>(
    going: &Going,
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
            if !stopped && going.stopped() {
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
struct Ready<'a> {
    program: &'a hir::Program,
    source: &'a str,
    options: tanda_host::Options,
    limits: Limits,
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

        let (program, lines) = match guarded(going, job, &paper, quiet, || compile(source))? {
            Ok(good) => good,
            Err(diags) => return Ok(self.seen(open, how, path, not_run(refused(&diags, source)))),
        };
        let wanted = match needs::wanted(&open.work, &program.needs, how == How::Plan) {
            Ok(wanted) => wanted,
            Err(error) => return Ok(self.seen(open, how, path, not_run(vec![failed(&error, source)]))),
        };
        self.permit(open, tag, path, &wanted, going)?;

        let mut options = needs::options(&open.work, &wanted, &program.needs, how == How::Plan);
        options.seconds = Some(self.settings().run_seconds);
        options.programs = Some(job.programs.clone());
        let limits = Limits { seconds: options.seconds, stop: Some(job.stop.clone()), ..Limits::default() };
        let ready = Ready { program: &program, source, options, limits };
        let say = |lines: Vec<&str>| going.call.events.send("program.printed", json!({"tag": tag, "lines": lines}));
        let began = Instant::now();
        let answer = match how {
            How::Test => {
                let tests = guarded(going, job, &paper, say, || tests(&ready, job, &lines, tag, &going.call.events))?;
                if job.check().is_err() {
                    return Err(cancelled(&tests.map(|t| t.1).unwrap_or_default()));
                }
                match tests {
                    Ok((tests, _)) => json!({"tests": tests, "problems": []}),
                    Err(problem) => json!({"tests": [], "problems": [problem]}),
                }
            }
            _ => {
                let (end, ran) = guarded(going, job, &paper, say, || run(&ready, job, &paper))?;
                if end.is_err() && job.check().is_err() {
                    return Err(cancelled(&ran));
                }
                let printed = lock(&paper).text.clone();
                match end {
                    Ok((value, list)) => {
                        if how == How::Run {
                            self.changed(open, &list, &going.call.events);
                        }
                        ended(true, value, changes(&list), vec![], ran, printed, began)
                    }
                    Err(problem) => ended(false, String::new(), vec![], vec![problem], ran, printed, began),
                }
            }
        };
        Ok(self.seen(open, how, path, answer))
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
    fn changed(&self, open: &Open, list: &[Change], events: &Events) {
        let names: BTreeSet<&str> = list.iter().flat_map(|c| c.path.split(" -> ")).filter(|p| paths::parts(p).is_ok()).collect();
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
        let out = guarded(going, &turn.1, &paper, |_| {}, || turn.1.last(|| Ok(tanda_host::undo(&open.work, &|| turn.1.check()))))?;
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
        self.changed(open, &taken.changes, &going.call.events);
        Ok(json!({"changes": changes(&taken.changes)}))
    }
}

pub fn tag(input: &Json) -> Result<&str, Fault> {
    let tag = input["tag"].as_str().filter(|t| t.chars().count() <= limit("tagCharacters"));
    tag.ok_or_else(|| Fault::new("E_INPUT", "tag is a text of at most 64 characters"))
}

type Done<T> = Result<T, Json>;

fn run(ready: &Ready, job: &Job, paper: &Mutex<Paper>) -> (Done<(String, Vec<Change>)>, Vec<String>) {
    let host = match LocalHost::new(ready.options.clone()) {
        Ok(host) => Arc::new(host),
        Err(error) => return (Err(failed(&error, ready.source)), vec![]),
    };
    let door = Door { host: &host, job, paper };
    let end = door
        .declare(&ready.program.needs)
        .and_then(|()| job.begin(&host))
        .and_then(|()| tanda_vm::run(ready.program, &door, &ready.limits))
        .and_then(|value| {
            let shown = if matches!(value, Value::Unit) { String::new() } else { tanda_std::text(&value) };
            job.last(|| host.commit()).map(|changes| (shown, changes))
        });
    let end = end.map_err(|error| back(error, job, ready.source));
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
fn back(mut error: Error, job: &Job, source: &str) -> Json {
    if let Err(second) = job.undo() {
        error.msg.push_str(&format!("; {}", second.msg));
    }
    failed(&error, source)
}

/// One after the other, each with the files as they are. The changes of each one are taken back.
fn tests(ready: &Ready, job: &Job, lines: &[usize], tag: &str, events: &Events) -> Done<(Vec<Json>, Vec<String>)> {
    let (mut out, mut ran, mut before) = (vec![], vec![], 0);
    for (index, (name, _)) in ready.program.tests.iter().enumerate() {
        let host = Arc::new(LocalHost::new(ready.options.clone()).map_err(|e| failed(&e, ready.source))?);
        // What the tests print belongs to each of them, and all of it has the limit of one program.
        let own = Mutex::new(Paper { before, ..Paper::default() });
        let door = Door { host: &host, job, paper: &own };
        let end = door
            .declare(&ready.program.needs)
            .and_then(|()| job.begin(&host))
            .and_then(|()| tanda_vm::run_test(ready.program, index, &door, &ready.limits));
        let problem = match (end, job.undo()) {
            (Err(error), _) | (Ok(()), Err(error)) => Some(failed(&error, ready.source)),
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
        events.send("program.tested", json!({"tag": tag, "test": test}));
        out.push(test);
    }
    Ok((out, ran))
}
