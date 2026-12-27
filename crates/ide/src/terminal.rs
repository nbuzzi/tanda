//! Terminals. The shell is one that the engine found on this computer, never one that a page or a folder names. When a terminal ends,
//! everything ends that was started in it.
use crate::lock;
use crate::protocol::{limit, Fault};
use crate::session::Events;
use serde::Serialize;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

#[cfg(unix)]
#[path = "pty_unix.rs"]
mod pty;
#[cfg(windows)]
#[path = "pty_windows.rs"]
mod pty;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shell {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub program: PathBuf,
    #[serde(skip)]
    pub args: Vec<&'static str>,
}

/// The shells of this computer. The first one is the usual one.
pub fn shells() -> Vec<Shell> {
    let mut out: Vec<Shell> = vec![];
    let mut add = |id: &str, name: &str, program: PathBuf, args: &[&'static str]| {
        if program.is_absolute() && program.is_file() && !out.iter().any(|s| s.id == id) {
            out.push(Shell { id: id.into(), name: name.into(), program, args: args.into() });
        }
    };
    if cfg!(windows) {
        let under = |variable: &str, rest: &str| std::env::var_os(variable).map(|v| PathBuf::from(v).join(rest)).unwrap_or_default();
        for place in ["ProgramFiles", "ProgramW6432"] {
            add("pwsh", "PowerShell", under(place, r"PowerShell\7\pwsh.exe"), &["-NoLogo"]);
        }
        add("pwsh", "PowerShell", under("LOCALAPPDATA", r"Microsoft\WindowsApps\pwsh.exe"), &["-NoLogo"]);
        add("powershell", "Windows PowerShell", under("SystemRoot", r"System32\WindowsPowerShell\v1.0\powershell.exe"), &["-NoLogo"]);
        add("cmd", "Command Prompt", under("SystemRoot", r"System32\cmd.exe"), &[]);
        for place in ["ProgramFiles", "ProgramW6432"] {
            add("git-bash", "Git Bash", under(place, r"Git\bin\bash.exe"), &["--login", "-i"]);
        }
        return out;
    }
    let own = std::env::var_os("SHELL").map(PathBuf::from);
    let list = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let listed = list.lines().map(str::trim).filter(|l| l.starts_with('/')).map(PathBuf::from);
    let usual = ["/bin/bash", "/bin/zsh", "/bin/sh"].into_iter().map(PathBuf::from);
    for program in own.into_iter().chain(listed).chain(usual) {
        let Some(id) = program.file_stem().and_then(|n| n.to_str()).map(String::from) else { continue };
        // These are in the list for people who may not have a shell.
        if ["nologin", "false", "true", "git-shell", "screen", "tmux"].contains(&&*id) {
            continue;
        }
        add(&id, &id, program, &[]);
    }
    out
}

struct Terminal {
    pty: Arc<pty::Pty>,
    /// Calls of `write` come one after the other, and one can wait for a program that does not read.
    input: Mutex<Box<dyn Write + Send>>,
    flow: Arc<Flow>,
}

/// How much was sent that the screen has not drawn yet
#[derive(Default)]
struct Flow {
    state: Mutex<(u64, bool)>,
    changed: Condvar,
}

impl Flow {
    /// Waits until there is room. After `stop` there always is.
    fn wait(&self) {
        let most = limit("terminalUnreadBytes") as u64;
        let mut state = lock(&self.state);
        while state.0 >= most && !state.1 {
            state = self.changed.wait(state).unwrap_or_else(|broken| broken.into_inner());
        }
    }
    fn add(&self, bytes: u64) {
        lock(&self.state).0 += bytes;
    }
    fn taken(&self, bytes: u64) {
        let mut state = lock(&self.state);
        state.0 = state.0.saturating_sub(bytes);
        self.changed.notify_all();
    }
    fn stop(&self) {
        lock(&self.state).1 = true;
        self.changed.notify_all();
    }
    fn stopped(&self) -> bool {
        lock(&self.state).1
    }
}

#[derive(Default)]
pub struct Terminals {
    open: Arc<Mutex<HashMap<String, Arc<Terminal>>>>,
    count: Mutex<u64>,
}

fn size(input: &Json, name: &str) -> Result<u16, Fault> {
    let size = input[name].as_u64().filter(|n| (1..=1000).contains(n));
    size.map(|n| n as u16).ok_or_else(|| Fault::new("E_INPUT", format!("{name} is a number from 1 to 1000")))
}

impl Terminals {
    /// `place` was checked by the caller, and is held open meanwhile.
    pub fn open(&self, shell: &Shell, place: &Path, input: &Json, events: &Events) -> Result<Json, Fault> {
        let (columns, rows) = (size(input, "columns")?, size(input, "rows")?);
        let mut count = lock(&self.count);
        if lock(&self.open).len() >= limit("terminals") {
            return Err(Fault::new("E_BUSY", "too many terminals are open"));
        }
        *count += 1;
        let id = format!("terminal-{count}");
        let started = pty::start(shell, place, columns, rows);
        let (pty, output, writer) = started.map_err(|e| Fault::new("E_IO", format!("the shell {} does not start: {e}", shell.name)))?;
        let (pty, flow) = (Arc::new(pty), Arc::new(Flow::default()));
        let terminal = Terminal { pty: pty.clone(), input: Mutex::new(Box::new(writer)), flow: flow.clone() };
        lock(&self.open).insert(id.clone(), Arc::new(terminal));
        let (all, events, name) = (self.open.clone(), events.clone(), id.clone());
        let work = move || {
            // Its own thread, because on Windows the output ends only after the end of the shell was noticed.
            let waiter = std::thread::spawn({
                let pty = pty.clone();
                move || pty.wait()
            });
            relay(output, &flow, |text, bytes| events.send("terminal.data", json!({"terminal": name, "text": text, "bytes": bytes})));
            let code = waiter.join().ok().flatten();
            let stopped = flow.stopped();
            // Whoever finds it gone can rely on this having been told.
            let mut all = lock(&all);
            all.remove(&name);
            events.send("terminal.ended", json!({"terminal": name, "code": if stopped { None } else { code }}));
        };
        if let Err(e) = std::thread::Builder::new().spawn(work) {
            self.close(&id)?;
            lock(&self.open).remove(&id);
            return Err(Fault::new("E_IO", e.to_string()));
        }
        Ok(json!({"terminal": id}))
    }

    fn get(&self, input: &Json) -> Result<Arc<Terminal>, Fault> {
        let id = input["terminal"].as_str().ok_or_else(|| Fault::new("E_INPUT", "terminal is the id of one"))?;
        lock(&self.open).get(id).cloned().ok_or_else(|| Fault::new("E_NOT_FOUND", "this terminal has ended"))
    }

    pub fn write(&self, input: &Json) -> Result<Json, Fault> {
        let terminal = self.get(input)?;
        let text = input["text"].as_str().ok_or_else(|| Fault::new("E_INPUT", "text is what to write"))?;
        if text.len() > limit("terminalInputBytes") {
            return Err(crate::files::large("terminalInputBytes"));
        }
        let mut writer = lock(&terminal.input);
        writer
            .write_all(text.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|_| Fault::new("E_NOT_FOUND", "this terminal has ended"))?;
        Ok(json!({}))
    }

    pub fn resize(&self, input: &Json) -> Result<Json, Fault> {
        let terminal = self.get(input)?;
        terminal.pty.resize(size(input, "columns")?, size(input, "rows")?).map_err(|e| Fault::new("E_IO", e.to_string()))?;
        Ok(json!({}))
    }

    pub fn taken(&self, input: &Json) -> Result<Json, Fault> {
        let bytes = input["bytes"].as_u64().ok_or_else(|| Fault::new("E_INPUT", "bytes is a number"))?;
        self.get(input)?.flow.taken(bytes);
        Ok(json!({}))
    }

    /// Stops what runs in it. `terminal.ended` follows.
    pub fn close(&self, id: &str) -> Result<Json, Fault> {
        let terminal = self.get(&json!({"terminal": id}))?;
        terminal.flow.stop();
        terminal.pty.stop();
        Ok(json!({}))
    }

    /// Stops all of them, and waits a moment for their ends to be told.
    pub fn stop(&self) {
        let ids: Vec<String> = lock(&self.open).keys().cloned().collect();
        ids.iter().for_each(|id| drop(self.close(id)));
        for _ in 0..200 {
            if !ids.iter().any(|id| lock(&self.open).contains_key(id)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

/// From the terminal to the window, in texts that do not end inside of a character.
fn relay(mut output: impl Read, flow: &Flow, mut send: impl FnMut(&str, u64)) {
    let mut buffer = vec![0; 1 << 16];
    let mut rest = vec![];
    loop {
        flow.wait();
        let got = match output.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            // How a pty on Linux says that nobody has the other side any more
            Err(_) => break,
        };
        if flow.stopped() {
            // What comes now is read, so that nobody waits for it, and not shown.
            continue;
        }
        rest.extend_from_slice(&buffer[..got]);
        let whole = whole(&rest);
        if whole == 0 {
            continue;
        }
        let text = String::from_utf8_lossy(&rest[..whole]).into_owned();
        rest.drain(..whole);
        flow.add(whole as u64);
        send(&text, whole as u64);
    }
    if !rest.is_empty() && !flow.stopped() {
        send(&String::from_utf8_lossy(&rest), rest.len() as u64);
    }
}

/// The length without a character at the end that is not complete.
fn whole(bytes: &[u8]) -> usize {
    let from = bytes.len().saturating_sub(3);
    for at in (from..bytes.len()).rev() {
        let need = match bytes[at] {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            0x80..=0xBF => continue,
            _ => return bytes.len(),
        };
        return if at + need > bytes.len() { at } else { bytes.len() };
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_are_not_cut() {
        for (bytes, at) in [("añ".as_bytes(), 3), (b"a\xc3", 1), (b"\xf0\x9f\x98", 0), (b"a\xff", 2), (b"\x80\x80\x80\x80", 4), (b"", 0)] {
            assert_eq!(whole(bytes), at, "{bytes:?}");
        }
        struct Slow(Vec<u8>);
        impl Read for Slow {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                out[0] = self.0.remove(0);
                Ok(1)
            }
        }
        let (mut all, mut sum) = (vec![], 0);
        relay(Slow("año 😀".into()), &Flow::default(), |text, bytes| {
            all.push(text.to_string());
            sum += bytes;
        });
        assert_eq!((all.concat(), all.len(), sum), ("año 😀".into(), 5, 9));
    }

    #[test]
    fn there_is_a_shell() {
        let all = shells();
        assert!(!all.is_empty() && all.iter().all(|s| s.program.is_absolute() && !s.id.is_empty()), "{all:?}");
    }
}
