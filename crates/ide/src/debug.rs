//! Interactive debugger session for the IDE, driven by `tanda_vm::debug` and `Watch`.
use crate::engine::{Going, Local, Open};
use crate::load::{compile, failed, refused, STACK};
use crate::needs;
use crate::protocol::{limit, Fault};
use crate::runs::tag;
use crate::session::Events;
use crate::{files, lock, paths};
use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;
use tanda_core::{Change, Error, Host, Need, Type, Value};
use tanda_host::{LocalHost, Programs};
use tanda_vm::{DebugState, Limits, Next, Watch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Continue,
    StepOver,
    StepIn,
    StepOut,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepMode {
    Continue,
    StepOver,
    StepIn,
    StepOut,
}

#[derive(Default)]
struct Shared {
    breakpoints: HashSet<usize>,
    pending: Option<Command>,
    running: bool,
    stopped: bool,
}

#[derive(Default)]
pub struct Debugger {
    shared: Arc<Mutex<Shared>>,
    wake: Arc<Condvar>,
    stop_flag: Arc<AtomicBool>,
    programs: Mutex<Option<Arc<Programs>>>,
}

impl Debugger {
    pub fn set_breakpoints(&self, lines: Vec<usize>) -> Vec<usize> {
        let mut sorted: Vec<usize> = lines.into_iter().filter(|n| *n > 0).collect();
        sorted.sort_unstable();
        sorted.dedup();
        lock(&self.shared).breakpoints = sorted.iter().copied().collect();
        sorted
    }

    pub fn command(&self, cmd: Command) -> bool {
        if cmd == Command::Stop {
            self.stop_flag.store(true, SeqCst);
            if let Some(programs) = lock(&self.programs).clone() {
                programs.stop();
            }
        }
        let mut shared = lock(&self.shared);
        let was = shared.running;
        if was {
            shared.pending = Some(cmd);
            self.wake.notify_all();
        }
        was
    }

    pub fn running(&self) -> bool {
        lock(&self.shared).running
    }

    fn begin(&self, programs: Arc<Programs>) -> bool {
        let mut shared = lock(&self.shared);
        if shared.running {
            return false;
        }
        shared.running = true;
        shared.stopped = false;
        shared.pending = None;
        self.stop_flag.store(false, SeqCst);
        *lock(&self.programs) = Some(programs);
        true
    }

    fn finish(&self) {
        let mut shared = lock(&self.shared);
        shared.running = false;
        shared.stopped = false;
        shared.pending = None;
        *lock(&self.programs) = None;
        self.wake.notify_all();
    }
}

struct Paper {
    text: String,
    full: bool,
}

impl Paper {
    fn line(&mut self, line: &str) {
        if self.full {
            return;
        }
        if self.text.len() + line.len() + 1 > limit("printedBytes") {
            self.full = true;
            self.text.push_str("... the rest is not shown: a program can print 1 MB here\n");
            return;
        }
        self.text.push_str(line);
        self.text.push('\n');
    }
}

struct DebugDoor<'a> {
    host: &'a LocalHost,
    stop: &'a AtomicBool,
    paper: &'a Mutex<Paper>,
    tag: &'a str,
    events: &'a Events,
}

impl Host for DebugDoor<'_> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        if self.stop.load(SeqCst) {
            return Err(Error::new("R009", "stopped"));
        }
        self.host.call(name, args, types)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.host.declare(needs)
    }
    fn savepoint(&self) -> usize {
        self.host.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        if self.stop.load(SeqCst) {
            return Err(Error::new("R009", "stopped"));
        }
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
        self.events.send("program.printed", json!({"tag": self.tag, "lines": [line]}));
    }
}

struct IdeWatch {
    tag: String,
    path: String,
    events: Events,
    shared: Arc<Mutex<Shared>>,
    wake: Arc<Condvar>,
    stop_flag: Arc<AtomicBool>,
    mode: StepMode,
    target_depth: usize,
    last_line: usize,
    skip_once: Option<(usize, usize)>,
}

impl Watch for IdeWatch {
    fn stop(&mut self, _at: u32, state: &DebugState) -> Next {
        if self.stop_flag.load(SeqCst) {
            return Next::End;
        }
        let here = (state.line, state.depth);
        let pause_reason = {
            let shared = lock(&self.shared);
            if let Some(Command::Stop) = shared.pending {
                return Next::End;
            }
            match self.mode {
                StepMode::Continue => {
                    if self.skip_once == Some(here) {
                        None
                    } else {
                        self.skip_once = None;
                        shared.breakpoints.contains(&state.line).then_some("breakpoint")
                    }
                }
                StepMode::StepIn => (state.line != self.last_line || state.depth != self.target_depth).then_some("step"),
                StepMode::StepOver => (state.depth <= self.target_depth
                    && (state.line != self.last_line || state.depth < self.target_depth))
                    .then_some("step"),
                StepMode::StepOut => (state.depth < self.target_depth).then_some("step"),
            }
        };
        let Some(reason) = pause_reason else {
            return Next::Go;
        };

        let frames: Vec<Json> = state
            .frames
            .iter()
            .map(|f| {
                let vars: Vec<Json> =
                    f.vars.iter().map(|v| json!({"name": v.name, "typeName": v.type_name, "valueText": v.value_text})).collect();
                json!({"fnName": f.fn_name, "line": f.line, "column": f.column, "vars": vars})
            })
            .collect();
        self.events.send(
            "debug.stopped",
            json!({
                "tag": self.tag,
                "path": self.path,
                "line": state.line,
                "column": state.column,
                "depth": state.depth,
                "reason": reason,
                "frames": frames,
            }),
        );

        let mut shared = lock(&self.shared);
        shared.stopped = true;
        let cmd = loop {
            if self.stop_flag.load(SeqCst) {
                shared.stopped = false;
                return Next::End;
            }
            if let Some(cmd) = shared.pending.take() {
                shared.stopped = false;
                break cmd;
            }
            shared = self.wake.wait(shared).unwrap_or_else(|e| e.into_inner());
        };
        drop(shared);

        self.last_line = state.line;
        self.target_depth = state.depth;
        self.skip_once = None;
        match cmd {
            Command::Continue => {
                self.mode = StepMode::Continue;
                self.skip_once = Some(here);
                Next::Go
            }
            Command::StepOver => {
                self.mode = StepMode::StepOver;
                Next::Go
            }
            Command::StepIn => {
                self.mode = StepMode::StepIn;
                Next::Go
            }
            Command::StepOut => {
                self.mode = StepMode::StepOut;
                Next::Go
            }
            Command::Stop => Next::End,
        }
    }
}

fn parse_lines(input: &Json) -> Result<Vec<usize>, Fault> {
    let Some(arr) = input.get("lines").or_else(|| input.get("breakpoints")) else {
        return Ok(vec![]);
    };
    let arr = arr.as_array().ok_or_else(|| Fault::new("E_INPUT", "breakpoints must be a list of line numbers"))?;
    let mut lines = Vec::with_capacity(arr.len());
    for item in arr {
        let n = item.as_u64().ok_or_else(|| Fault::new("E_INPUT", "line numbers must be positive integers"))?;
        if n > 0 {
            lines.push(n as usize);
        }
    }
    Ok(lines)
}

impl Local {
    pub fn debug_start(&self, open: &Arc<Open>, input: &Json, going: &Going) -> Result<Json, Fault> {
        let wrong = |why: &str| Fault::new("E_INPUT", why);
        let tag = tag(input)?.to_string();
        let path = input["path"].as_str().ok_or_else(|| wrong("path is the name of the program"))?.to_string();
        if paths::parts(&path)?.is_empty() {
            return Err(wrong("the folder is no program"));
        }
        let source = input["text"].as_str().ok_or_else(|| wrong("text is the program"))?;
        if source.len() > limit("fileBytes") {
            return Err(files::large("fileBytes"));
        }
        let source = source.strip_prefix('\u{feff}').unwrap_or(source).to_string();
        let lines = parse_lines(input)?;

        if lock(&open.program).is_some() || open.debugger.running() {
            return Err(Fault::new("E_BUSY", "a program is already running in this folder"));
        }
        if !self.known(open).trusted {
            return Err(Fault::new("E_TRUST", "this folder is not trusted any more"));
        }

        let check = || {
            let (compiled, sources) = compile(&open.work, &path, &source);
            (compiled.map(|c| c.0), sources)
        };
        // A thread of its own: a deeply nested program needs more than a worker has.
        let (compiled, sources) = std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, check);
            thread.ok().and_then(|t| t.join().ok())
        })
        .ok_or_else(|| Fault::new("E_INTERNAL", "error inside of tanda: the program cannot be checked"))?;
        let program = match compiled {
            Ok(p) => p,
            Err(diags) => {
                let problems = refused(&diags, &sources);
                going.call.events.send(
                    "debug.ended",
                    json!({"tag": tag, "path": path, "ok": false, "value": "", "printed": "", "problems": problems, "milliseconds": 0}),
                );
                return Ok(json!({"ok": false, "problems": problems}));
            }
        };

        let wanted = match needs::wanted(&open.work, &program.needs, false) {
            Ok(w) => w,
            Err(err) => {
                let problems = vec![failed(&err, &sources)];
                going.call.events.send(
                    "debug.ended",
                    json!({"tag": tag, "path": path, "ok": false, "value": "", "printed": "", "problems": problems, "milliseconds": 0}),
                );
                return Ok(json!({"ok": false, "problems": problems}));
            }
        };
        self.permit(open, &tag, &path, &wanted, going)?;

        let programs = Arc::new(Programs::default());
        if !open.debugger.begin(programs.clone()) {
            return Err(Fault::new("E_BUSY", "a debug session is already running"));
        }
        open.debugger.set_breakpoints(lines);

        let mut options = needs::options(&open.work, &wanted, &program.needs, false);
        options.seconds = Some(self.settings().run_seconds);
        options.programs = Some(programs);

        let events = going.call.events.clone();
        let open_bg = open.clone();
        let tag_bg = tag.clone();
        let sources = sources.owned();
        let path_bg = path.clone();
        std::thread::Builder::new()
            .name("tanda-debug".into())
            .stack_size(STACK)
            .spawn(move || {
                let began = Instant::now();
                let paper = Mutex::new(Paper { text: String::new(), full: false });
                let limits = Limits {
                    seconds: options.seconds,
                    stop: Some(open_bg.debugger.stop_flag.clone()),
                    ..Limits::default()
                };
                let mut watch = IdeWatch {
                    tag: tag_bg.clone(),
                    path: path_bg.clone(),
                    events: events.clone(),
                    shared: open_bg.debugger.shared.clone(),
                    wake: open_bg.debugger.wake.clone(),
                    stop_flag: open_bg.debugger.stop_flag.clone(),
                    mode: StepMode::Continue,
                    target_depth: 0,
                    last_line: 0,
                    skip_once: None,
                };
                let result = LocalHost::new(options).and_then(|host| {
                    let door = DebugDoor {
                        host: &host,
                        stop: &open_bg.debugger.stop_flag,
                        paper: &paper,
                        tag: &tag_bg,
                        events: &events,
                    };
                    let end = door
                        .declare(&program.needs)
                        .and_then(|()| tanda_vm::debug(&program, sources.main(), &door, &limits, &mut watch))
                        .and_then(|val| {
                            let shown = if matches!(val, Value::Unit) { String::new() } else { tanda_std::text(&val) };
                            if open_bg.debugger.stop_flag.load(SeqCst) {
                                Err(Error::new("R009", "stopped"))
                            } else {
                                host.commit().map(|changes| (shown, changes))
                            }
                        });
                    if end.is_err() {
                        let _ = host.rollback(0);
                    }
                    host.printed().iter().for_each(|line| lock(&paper).line(line));
                    end
                });
                let printed = lock(&paper).text.clone();
                let ms = began.elapsed().as_millis() as u64;
                open_bg.debugger.finish();
                match result {
                    Ok((value, list)) => {
                        let names: BTreeSet<&str> =
                            list.iter().flat_map(|c| c.path.split(" -> ")).filter(|p| paths::parts(p).is_ok()).collect();
                        for name in &names {
                            open_bg.watch.own(&open_bg.root.real.join(name.replace('/', std::path::MAIN_SEPARATOR_STR)));
                        }
                        if !names.is_empty() {
                            events.send("files.changed", json!({"paths": names}));
                        }
                        events.send(
                            "debug.ended",
                            json!({"tag": tag_bg, "path": path_bg, "ok": true, "value": value, "printed": printed, "problems": [], "milliseconds": ms}),
                        );
                    }
                    Err(error) => {
                        events.send(
                            "debug.ended",
                            json!({"tag": tag_bg, "path": path_bg, "ok": false, "value": "", "printed": printed, "problems": [failed(&error, &sources)], "milliseconds": ms}),
                        );
                    }
                }
            })
            .map_err(|e| Fault::new("E_IO", format!("could not start debugger thread: {e}")))?;

        Ok(json!({"ok": true, "tag": tag}))
    }

    pub fn debug_breakpoints(&self, open: &Open, input: &Json) -> Result<Json, Fault> {
        let lines = parse_lines(input)?;
        let saved = open.debugger.set_breakpoints(lines);
        Ok(json!({"lines": saved}))
    }

    pub fn debug_command(&self, open: &Open, cmd: Command) -> Result<Json, Fault> {
        let active = open.debugger.command(cmd);
        Ok(json!({"ok": active}))
    }
}
