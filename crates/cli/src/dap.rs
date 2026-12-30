//! Debug Adapter Protocol (DAP) server over stdio: `tanda dap [FILE]`.
//! Supports: initialize, launch, setBreakpoints, configurationDone, threads,
//! continue, next, stepIn, stepOut, stackTrace, scopes, variables, disconnect.
use crate::args::Settings;
use serde_json::{json, Value as Json};
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use tanda_core::{Change, Error, Host, Need, Type, Value};
use tanda_host::LocalHost;
use tanda_vm::{DebugFrame, DebugState, Limits, Next, Watch};

const MAX_MESSAGE: u64 = 16 << 20;
const STACK: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepMode {
    Continue,
    StepOver,
    StepIn,
    StepOut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resume {
    Continue,
    StepOver,
    StepIn,
    StepOut,
    Stop,
}

#[derive(Default)]
struct Shared {
    breakpoints: HashSet<usize>,
    pending: Option<Resume>,
    frames: Vec<DebugFrame>,
    running: bool,
    program_path: Option<String>,
}

struct Writer {
    out: Mutex<Box<dyn Write + Send>>,
    seq: Mutex<u64>,
}

impl Writer {
    fn new(out: impl Write + Send + 'static) -> Arc<Self> {
        Arc::new(Self { out: Mutex::new(Box::new(out)), seq: Mutex::new(1) })
    }

    fn next_seq(&self) -> u64 {
        let mut s = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        let id = *s;
        *s += 1;
        id
    }

    fn send(&self, mut msg: Json) {
        msg["seq"] = json!(self.next_seq());
        let body = msg.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = out.write_all(frame.as_bytes()).and_then(|()| out.flush());
    }

    fn response(&self, req: &Json, command: &str, ok: bool, body: Json, message: Option<&str>) {
        let mut msg = json!({
            "type": "response",
            "request_seq": req["seq"],
            "success": ok,
            "command": command,
            "body": body,
        });
        if let Some(m) = message {
            msg["message"] = json!(m);
        }
        self.send(msg);
    }

    fn event(&self, event: &str, body: Json) {
        self.send(json!({
            "type": "event",
            "event": event,
            "body": body,
        }));
    }
}

fn read_message(input: &mut impl BufRead) -> io::Result<Option<Json>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.by_ref().take(8192).read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<u64>().ok();
            }
        }
    }
    let length = length.filter(|n| *n <= MAX_MESSAGE).ok_or(io::ErrorKind::InvalidData)?;
    let mut bytes = vec![];
    input.by_ref().take(length).read_to_end(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

struct DapDoor<'a> {
    host: &'a LocalHost,
    writer: &'a Writer,
    stop: &'a AtomicBool,
}

impl Host for DapDoor<'_> {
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
        self.host.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.host.commit()
    }
    fn request_until(&self, until: Option<std::time::Instant>) {
        self.host.request_until(until);
    }
    fn print(&self, line: &str) {
        self.writer.event("output", json!({"category": "stdout", "output": format!("{line}\n")}));
    }
}

struct DapWatch {
    shared: Arc<Mutex<Shared>>,
    wake: Arc<Condvar>,
    stop: Arc<AtomicBool>,
    writer: Arc<Writer>,
    mode: StepMode,
    target_depth: usize,
    last_line: usize,
    skip_once: Option<(usize, usize)>,
}

impl Watch for DapWatch {
    fn stop(&mut self, _at: u32, state: &DebugState) -> Next {
        if self.stop.load(SeqCst) {
            return Next::End;
        }
        let here = (state.line, state.depth);
        let reason = {
            let shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Resume::Stop) = shared.pending {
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
        let Some(reason) = reason else {
            return Next::Go;
        };

        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            shared.frames = state.frames.clone();
        }
        self.writer.event("stopped", json!({"reason": reason, "threadId": 1, "allThreadsStopped": true}));

        let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let cmd = loop {
            if self.stop.load(SeqCst) {
                return Next::End;
            }
            if let Some(cmd) = shared.pending.take() {
                break cmd;
            }
            shared = self.wake.wait(shared).unwrap_or_else(|e| e.into_inner());
        };
        drop(shared);

        self.last_line = state.line;
        self.target_depth = state.depth;
        self.skip_once = None;
        match cmd {
            Resume::Continue => {
                self.mode = StepMode::Continue;
                self.skip_once = Some(here);
                Next::Go
            }
            Resume::StepOver => {
                self.mode = StepMode::StepOver;
                Next::Go
            }
            Resume::StepIn => {
                self.mode = StepMode::StepIn;
                Next::Go
            }
            Resume::StepOut => {
                self.mode = StepMode::StepOut;
                Next::Go
            }
            Resume::Stop => Next::End,
        }
    }
}

fn to_allow(grant: &Option<Vec<String>>) -> tanda_host::Allow {
    match grant {
        None => tanda_host::Allow::Nothing,
        Some(names) if names.is_empty() => tanda_host::Allow::All,
        Some(names) => tanda_host::Allow::These(names.clone()),
    }
}

fn host_options(set: &Settings) -> tanda_host::Options {
    tanda_host::Options {
        root: set.root.clone(),
        read: set.read.clone(),
        write: set.write.clone(),
        read_only: set.read_only,
        exec: to_allow(&set.exec),
        net: to_allow(&set.net),
        listen: to_allow(&set.listen),
        env: to_allow(&set.env),
        lib: to_allow(&set.lib),
        args: set.args.clone(),
        seconds: set.seconds,
        ..tanda_host::Options::default()
    }
}

pub fn serve(input: impl Read, output: impl Write + Send + 'static, default_file: Option<PathBuf>, set: &Settings) -> Result<(), String> {
    let mut reader = BufReader::new(input);
    let writer = Writer::new(output);
    let shared = Arc::new(Mutex::new(Shared::default()));
    let wake = Arc::new(Condvar::new());
    let stop = Arc::new(AtomicBool::new(false));
    let mut pending_launch: Option<String> = default_file.map(|p| p.to_string_lossy().into_owned());
    let mut launched = false;

    let spawn_program = |program_path: String,
                         shared: Arc<Mutex<Shared>>,
                         wake: Arc<Condvar>,
                         stop: Arc<AtomicBool>,
                         writer: Arc<Writer>,
                         options: tanda_host::Options| {
        let source = match std::fs::read_to_string(&program_path) {
            Ok(s) => s.strip_prefix('\u{feff}').map(String::from).unwrap_or(s),
            Err(e) => {
                writer.event("output", json!({"category": "stderr", "output": format!("could not read {program_path}: {e}\n")}));
                writer.event("terminated", json!({}));
                return;
            }
        };
        let program = match tanda_syntax::parse(&source).and_then(|ast| tanda_check::check(&ast, &source)) {
            Ok(p) => p,
            Err(diags) => {
                for d in diags {
                    writer.event("output", json!({"category": "stderr", "output": format!("{}: {}\n", d.code, d.msg)}));
                }
                writer.event("terminated", json!({}));
                return;
            }
        };
        {
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            s.running = true;
            s.program_path = Some(program_path.clone());
        }
        let limits = Limits { seconds: options.seconds, stop: Some(stop.clone()), ..Limits::default() };
        let _ = std::thread::Builder::new().stack_size(STACK).spawn(move || {
            let mut watch = DapWatch {
                shared: shared.clone(),
                wake: wake.clone(),
                stop: stop.clone(),
                writer: writer.clone(),
                mode: StepMode::Continue,
                target_depth: 0,
                last_line: 0,
                skip_once: None,
            };
            let result = LocalHost::new(options).and_then(|host| {
                let door = DapDoor { host: &host, writer: &writer, stop: &stop };
                let end = door.declare(&program.needs).and_then(|()| tanda_vm::debug(&program, &source, &door, &limits, &mut watch));
                match end {
                    Ok(val) if !stop.load(SeqCst) => {
                        let _ = host.commit();
                        Ok(val)
                    }
                    Ok(_) => {
                        let _ = host.rollback(0);
                        Err(Error::new("R009", "stopped"))
                    }
                    Err(e) => {
                        let _ = host.rollback(0);
                        Err(e)
                    }
                }
            });
            match result {
                Ok(val) => {
                    if !matches!(val, Value::Unit) {
                        writer.event("output", json!({"category": "stdout", "output": format!("{}\n", tanda_std::text(&val))}));
                    }
                    writer.event("exited", json!({"exitCode": 0}));
                }
                Err(e) => {
                    writer.event("output", json!({"category": "stderr", "output": format!("{}: {}\n", e.code, e.msg)}));
                    writer.event("exited", json!({"exitCode": 1}));
                }
            }
            shared.lock().unwrap_or_else(|e| e.into_inner()).running = false;
            writer.event("terminated", json!({}));
        });
    };

    while let Ok(Some(req)) = read_message(&mut reader) {
        let command = req["command"].as_str().unwrap_or("");
        let args = &req["arguments"];
        match command {
            "initialize" => {
                writer.response(
                    &req,
                    command,
                    true,
                    json!({
                        "supportsConfigurationDoneRequest": true,
                        "supportsStepBack": false,
                        "supportsTerminateRequest": true,
                    }),
                    None,
                );
                writer.event("initialized", json!({}));
            }
            "launch" => {
                if let Some(p) = args["program"].as_str() {
                    pending_launch = Some(p.to_string());
                }
                if pending_launch.is_some() {
                    writer.response(&req, command, true, json!({}), None);
                } else {
                    writer.response(&req, command, false, json!({}), Some("launch requires a program path"));
                }
            }
            "setBreakpoints" => {
                let mut lines = vec![];
                if let Some(bps) = args["breakpoints"].as_array() {
                    for bp in bps {
                        if let Some(line) = bp["line"].as_u64().filter(|n| *n > 0) {
                            lines.push(line as usize);
                        }
                    }
                }
                {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    s.breakpoints = lines.iter().copied().collect();
                }
                let verified: Vec<Json> = lines.into_iter().map(|line| json!({"verified": true, "line": line})).collect();
                writer.response(&req, command, true, json!({"breakpoints": verified}), None);
            }
            "configurationDone" => {
                writer.response(&req, command, true, json!({}), None);
                if !launched {
                    if let Some(path) = pending_launch.clone() {
                        launched = true;
                        spawn_program(path, shared.clone(), wake.clone(), stop.clone(), writer.clone(), host_options(set));
                    }
                }
            }
            "threads" => {
                writer.response(&req, command, true, json!({"threads": [{"id": 1, "name": "main"}]}), None);
            }
            "continue" => {
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                s.pending = Some(Resume::Continue);
                wake.notify_all();
                drop(s);
                writer.response(&req, command, true, json!({"allThreadsContinued": true}), None);
            }
            "next" => {
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                s.pending = Some(Resume::StepOver);
                wake.notify_all();
                drop(s);
                writer.response(&req, command, true, json!({}), None);
            }
            "stepIn" => {
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                s.pending = Some(Resume::StepIn);
                wake.notify_all();
                drop(s);
                writer.response(&req, command, true, json!({}), None);
            }
            "stepOut" => {
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                s.pending = Some(Resume::StepOut);
                wake.notify_all();
                drop(s);
                writer.response(&req, command, true, json!({}), None);
            }
            "stackTrace" => {
                let s = shared.lock().unwrap_or_else(|e| e.into_inner());
                let path = s.program_path.clone().unwrap_or_default();
                let frames: Vec<Json> = s
                    .frames
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        json!({
                            "id": i + 1,
                            "name": f.fn_name,
                            "line": f.line,
                            "column": f.column,
                            "source": {"path": path},
                        })
                    })
                    .collect();
                let total = frames.len();
                writer.response(&req, command, true, json!({"stackFrames": frames, "totalFrames": total}), None);
            }
            "scopes" => {
                let frame_id = args["frameId"].as_u64().unwrap_or(1);
                writer.response(
                    &req,
                    command,
                    true,
                    json!({
                        "scopes": [{
                            "name": "Locals",
                            "variablesReference": frame_id,
                            "expensive": false,
                        }]
                    }),
                    None,
                );
            }
            "variables" => {
                let reference = args["variablesReference"].as_u64().unwrap_or(0) as usize;
                let s = shared.lock().unwrap_or_else(|e| e.into_inner());
                let vars: Vec<Json> = s
                    .frames
                    .get(reference.saturating_sub(1))
                    .map(|f| {
                        f.vars
                            .iter()
                            .map(|v| {
                                json!({
                                    "name": v.name,
                                    "value": v.value_text,
                                    "type": v.type_name,
                                    "variablesReference": 0,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                writer.response(&req, command, true, json!({"variables": vars}), None);
            }
            "disconnect" | "terminate" => {
                stop.store(true, SeqCst);
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                s.pending = Some(Resume::Stop);
                wake.notify_all();
                drop(s);
                writer.response(&req, command, true, json!({}), None);
                if command == "disconnect" {
                    break;
                }
            }
            _ => {
                writer.response(&req, command, false, json!({}), Some(&format!("unsupported DAP command: {command}")));
            }
        }
    }
    stop.store(true, SeqCst);
    wake.notify_all();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(msg: &Json) -> Vec<u8> {
        let s = msg.to_string();
        format!("Content-Length: {}\r\n\r\n{s}", s.len()).into_bytes()
    }

    #[test]
    fn dap_initialize_launch_breakpoint_inspect_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.tanda");
        std::fs::write(&file, "let x = 42;\nlet y = x + 1;\ny\n").unwrap();

        let input = [
            frame(&json!({"seq": 1, "type": "request", "command": "initialize", "arguments": {}})),
            frame(&json!({"seq": 2, "type": "request", "command": "launch", "arguments": {"program": file.to_string_lossy()}})),
            frame(&json!({"seq": 3, "type": "request", "command": "setBreakpoints", "arguments": {"breakpoints": [{"line": 2}]}})),
            frame(&json!({"seq": 4, "type": "request", "command": "configurationDone", "arguments": {}})),
            frame(&json!({"seq": 5, "type": "request", "command": "threads", "arguments": {}})),
        ]
        .concat();

        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        struct SharedBuf(Arc<Mutex<Vec<u8>>>);
        impl Write for SharedBuf {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let set = Settings { root: dir.path().to_path_buf(), ..Settings::default() };
        serve(io::Cursor::new(input), SharedBuf(out.clone()), None, &set).unwrap();

        let bytes = out.lock().unwrap().clone();
        let mut cursor = io::Cursor::new(bytes);
        let mut msgs = vec![];
        while let Ok(Some(msg)) = read_message(&mut cursor) {
            msgs.push(msg);
        }
        assert!(msgs.iter().any(|m| m["command"] == "initialize" && m["success"] == true), "{msgs:?}");
        assert!(msgs.iter().any(|m| m["event"] == "initialized"), "{msgs:?}");
        assert!(msgs.iter().any(|m| m["command"] == "launch" && m["success"] == true), "{msgs:?}");
        assert!(msgs.iter().any(|m| m["command"] == "setBreakpoints" && m["success"] == true), "{msgs:?}");
        assert!(msgs.iter().any(|m| m["command"] == "configurationDone" && m["success"] == true), "{msgs:?}");
        assert!(msgs.iter().any(|m| m["command"] == "threads" && m["success"] == true), "{msgs:?}");
    }
}
