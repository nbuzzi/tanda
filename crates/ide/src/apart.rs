//! A run of native code, in a process of its own: `tanda --ide-run`. Native code has no flag that stops it, and a fault in it ends the
//! process that it runs in, so neither may be the window's. The engine checks and asks as for every run, and hands over the program as it
//! checked it, with the files that it uses, and what the person allowed. The other process runs it as the engine would, writes the changes
//! of files with the same journal for undo, and says what it did. One message per line, in JSON.
//!
//! Stop is one line to it, and so is the end of its input, so it also ends when the engine does. It then takes back what it changed, as a
//! run inside of the engine does, and the process ends with all of its threads.
use crate::load::{compile_given, failed, Used};
use crate::needs::{self, Grant};
use crate::protocol::limit;
use crate::runs::{changes, guarded, run, tests, Job, Paper, Ready};
use crate::{lock, session::Events};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tanda_core::Error;
use tanda_vm::Limits;

/// The word that makes `tanda` this other process. A `tanda` that does not know it refuses it, so it cannot be taken for a file.
pub const WORD: &str = "--ide-run";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// So long a stop waits for it. A run that is writing finishes first, and may wait a minute for another one that writes.
const LONGEST: Duration = Duration::from_secs(90);

/// All that the other process needs. It reads no program from the disk: what runs is what was checked and asked about.
#[derive(Serialize, Deserialize)]
pub struct Order {
    pub folder: PathBuf,
    pub path: String,
    pub text: String,
    pub used: Vec<Used>,
    pub grants: Vec<Grant>,
    pub seconds: u64,
    pub tests: bool,
}

/// What it said at the end
pub enum End {
    /// `{"ok": [value, changes]}`, `{"problem": ...}` or `{"tests": [...]}`, and `ran`
    Done(Json),
    Stopped {
        ran: Vec<String>,
    },
    /// It is gone without a word about the run.
    Died(String),
}

/// The other process, as whoever wants to stop it sees it.
pub struct Apart {
    state: Mutex<State>,
    news: Condvar,
}

struct State {
    input: Option<ChildStdin>,
    child: Child,
    /// It has the program, so a stop has something to take back.
    sent: bool,
    over: bool,
    /// What it could not take back
    left: Option<Error>,
}

impl Apart {
    /// Starts it. Nothing of the program is there yet.
    pub fn start(tanda: &Path) -> io::Result<(Arc<Apart>, BufReader<ChildStdout>)> {
        let mut command = Command::new(tanda);
        command.arg(WORD).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
                                                                                          // Ctrl+C is for the engine, which then says what has to happen here.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("it has no pipes"));
        };
        let state = State { input: Some(input), child, sent: false, over: false, left: None };
        Ok((Arc::new(Apart { state: Mutex::new(state), news: Condvar::new() }), BufReader::new(output)))
    }

    /// Is it there, and the same `tanda` as this one? Then it gets the program.
    pub fn send(&self, output: &mut BufReader<ChildStdout>, order: &Order) -> bool {
        if next(output).is_none_or(|hello| hello["ready"] != VERSION) {
            return false;
        }
        let Ok(mut line) = serde_json::to_string(order) else { return false };
        line.push('\n');
        // Not while the lock is held: a stop has to be able to end this process while this waits.
        let Some(mut input) = lock(&self.state).input.take() else { return false };
        lock(&self.state).sent = true;
        let written = input.write_all(line.as_bytes()).and_then(|()| input.flush()).is_ok();
        lock(&self.state).input = Some(input);
        written
    }

    /// Reads what it says until it is gone. `said` gets what comes before the end.
    pub fn read(&self, mut output: BufReader<ChildStdout>, mut said: impl FnMut(&Json)) -> End {
        let mut end = None;
        while let Some(message) = next(&mut output) {
            if let Some(done) = message.get("done") {
                end.get_or_insert_with(|| End::Done(done.clone()));
            } else if let Some(stopped) = message.get("stopped") {
                if let Some(why) = stopped["left"].as_str() {
                    lock(&self.state).left = Some(Error::new("R010", why));
                }
                let ran = serde_json::from_value(stopped["ran"].clone()).unwrap_or_default();
                end.get_or_insert(End::Stopped { ran });
            } else {
                said(&message);
            }
        }
        let how = self.gone();
        end.unwrap_or(End::Died(how))
    }

    /// Waits for the process that closed its output, and ends it when it does not go.
    fn gone(&self) -> String {
        let until = Instant::now() + Duration::from_secs(limit("endSeconds") as u64);
        let how = loop {
            let mut state = lock(&self.state);
            match state.child.try_wait() {
                Ok(Some(status)) => break status.to_string(),
                Ok(None) if Instant::now() < until => drop(state),
                _ => {
                    let _ = state.child.kill();
                    break state.child.wait().map_or_else(|e| e.to_string(), |status| status.to_string());
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        lock(&self.state).over = true;
        self.news.notify_all();
        how
    }

    /// For one that did not take the program: it is ended at once, and waited for.
    pub fn stop_unheard(&self) {
        let _ = lock(&self.state).child.kill();
        self.gone();
    }

    /// Returns when it is gone. What it changed in files and did not save is taken back then, as far as the error does not name it.
    pub fn stop(&self) -> Result<(), Error> {
        let mut state = lock(&self.state);
        if !state.over {
            let told =
                state.sent && state.input.as_mut().is_some_and(|input| input.write_all(b"stop\n").and_then(|()| input.flush()).is_ok());
            if !told {
                // It has nothing yet, or does not listen any more.
                let _ = state.child.kill();
            }
            let (mut state_after, late) =
                self.news.wait_timeout_while(state, LONGEST, |state| !state.over).unwrap_or_else(|broken| broken.into_inner());
            if late.timed_out() {
                let _ = state_after.child.kill();
            }
            state = state_after;
        }
        state.left.clone().map_or(Ok(()), Err)
    }
}

fn next(output: &mut BufReader<ChildStdout>) -> Option<Json> {
    loop {
        let mut line = vec![];
        if output.read_until(b'\n', &mut line).ok()? == 0 {
            return None;
        }
        // A library that the program calls may write there too.
        if let Ok(message) = serde_json::from_slice(&line) {
            return Some(message);
        }
    }
}

fn tell(message: Json) {
    let mut out = io::stdout().lock();
    // On a line of its own, whatever a library that the program calls has written there before.
    // Nobody reading means that the engine is gone, and the end of the input says that too.
    let _ = writeln!(out, "\n{message}").and_then(|()| out.flush());
}

/// The other process: one run, and then it is over.
pub fn run_apart() {
    tell(json!({"ready": VERSION}));
    let mut line = String::new();
    if io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let order: Order = match serde_json::from_str(&line) {
        Ok(order) => order,
        Err(e) => return tell(json!({"done": {"problem": failed(&Error::new("R009", e.to_string()), &tanda_core::Sources::new(""))}})),
    };
    let job = Arc::new(Job::default());
    let ours = job.clone();
    // Any line is a stop, and so is the end of the input.
    let stopper = std::thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let left = ours.stop().err().map(|e| e.msg);
        // A run that wrote its files in this moment says so itself.
        if !ours.finished() {
            tell(json!({"stopped": {"ran": ours.ran(), "left": left}}));
            std::process::exit(0);
        }
    });
    let done = work(&order, &job);
    // Before the answer: `exit` drops nothing, and what the run started must not go on after it.
    job.programs().stop();
    tell(json!({ "done": done }));
    if job.stopped() {
        let _ = stopper.join();
    }
    std::process::exit(0);
}

fn work(order: &Order, job: &Job) -> Json {
    let paper = Mutex::new(Paper::default());
    let say = |lines: Vec<&str>| tell(json!({ "printed": lines }));
    let done = guarded(&|| false, job, &paper, say, || {
        let (compiled, sources) = compile_given(&order.path, &order.text, &order.used);
        let (program, lines) = match compiled {
            Ok(good) => good,
            // The engine accepted it, so this cannot be.
            Err(_) => return json!({"problem": failed(&Error::new("R009", "a mistake of tanda itself: the program changed"), &sources)}),
        };
        let mut options = needs::options(&order.folder, &order.grants, &program.needs, false);
        options.seconds = Some(order.seconds);
        options.programs = Some(job.programs());
        let limits = Limits { seconds: options.seconds, ..Limits::default() };
        let ready = Ready { program: &program, sources: &sources, options, limits, native: true };
        if order.tests {
            let said = |test: &Json| tell(json!({ "tested": test }));
            return match tests(&ready, job, &lines, &said) {
                Ok((tests, ran)) => json!({"tests": tests, "ran": ran}),
                Err(problem) => json!({ "problem": problem }),
            };
        }
        let (end, ran) = run(&ready, job, &paper);
        match end {
            Ok((value, list)) => json!({"ok": [value, changes(&list)], "ran": ran}),
            Err(problem) => json!({"problem": problem, "ran": ran}),
        }
    });
    done.unwrap_or_else(|fault| json!({"problem": failed(&Error::new("R009", fault.message), &tanda_core::Sources::new(""))}))
}

/// What the other process says while it runs, into what the window gets.
pub fn pass_on(message: &Json, paper: &Mutex<Paper>, tag: &str, events: &Events, tested: &mut Vec<Json>) {
    if let Some(lines) = message["printed"].as_array() {
        let mut paper = lock(paper);
        lines.iter().filter_map(Json::as_str).for_each(|line| paper.line(line));
    } else if let Some(test) = message.get("tested") {
        events.send("program.tested", json!({"tag": tag, "test": test}));
        tested.push(test.clone());
    }
}
