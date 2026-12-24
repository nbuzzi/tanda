//! The language server, as a program of its own: a text that breaks it does not break the engine. It gets messages and nothing else.
use crate::lock;
use crate::protocol::Fault;
use serde_json::Value as Json;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

struct Server {
    number: u64,
    input: Option<Box<dyn Write + Send>>,
    child: Option<Child>,
}

pub enum Said {
    Message(Json),
    /// It died.
    Ended,
}

/// At most one runs.
#[derive(Default)]
pub struct Language {
    now: Arc<Mutex<Option<Server>>>,
    count: Mutex<u64>,
}

impl Language {
    /// Starts it, or starts it again. Without the program `tanda` it runs on a thread.
    pub fn start(&self, tanda: Option<&Path>, home: &Path, tell: impl Fn(Said) + Send + 'static) -> Result<(), Fault> {
        self.stop();
        let broken = |e: io::Error| Fault::new("E_IO", format!("the language server does not start: {e}"));
        let mut count = lock(&self.count);
        *count += 1;
        let number = *count;
        let (input, output, child): (Box<dyn Write + Send>, Box<dyn Read + Send>, _) = match tanda {
            Some(tanda) => {
                let mut command = Command::new(tanda);
                // Not in the folder: it has nothing to look for there.
                command.arg("lsp").current_dir(home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
                let mut child = command.spawn().map_err(broken)?;
                let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
                    return Err(broken(io::Error::other("it has no pipes")));
                };
                (Box::new(input), Box::new(output), Some(child))
            }
            None => {
                let (ours, input) = io::pipe().map_err(broken)?;
                let (output, theirs) = io::pipe().map_err(broken)?;
                let work = move || {
                    // A panic ends only this thread, and with it the pipes.
                    let _ = tanda_lsp::serve(ours, theirs);
                };
                std::thread::Builder::new().stack_size(64 << 20).spawn(work).map_err(broken)?;
                (Box::new(input), Box::new(output), None)
            }
        };
        *lock(&self.now) = Some(Server { number, input: Some(input), child });
        let now = self.now.clone();
        let listen = move || {
            let mut output = BufReader::new(output);
            while let Ok(Some(message)) = read(&mut output) {
                // An old one has nothing to say any more.
                if lock(&now).as_ref().is_none_or(|s| s.number != number) {
                    return;
                }
                tell(Said::Message(message));
            }
            let mut now = lock(&now);
            if now.as_ref().is_some_and(|s| s.number == number) {
                let ended = now.take();
                drop(now);
                end(ended);
                tell(Said::Ended);
            }
        };
        std::thread::Builder::new().spawn(listen).map(drop).map_err(broken)
    }

    /// Calls of this come one after the other.
    pub fn send(&self, message: &Json) -> Result<(), Fault> {
        let gone = || Fault::new("E_ENDED", "the language server does not run");
        // Not under the lock: a server that does not read must not keep `stop` waiting.
        let (number, mut input) = {
            let mut now = lock(&self.now);
            let server = now.as_mut().ok_or_else(gone)?;
            (server.number, server.input.take().ok_or_else(gone)?)
        };
        let text = message.to_string();
        let sent = write!(input, "Content-Length: {}\r\n\r\n{text}", text.len()).and_then(|()| input.flush());
        if let Some(server) = lock(&self.now).as_mut().filter(|s| s.number == number) {
            server.input = Some(input);
        }
        sent.map_err(|_| gone())
    }

    pub fn stop(&self) {
        let old = lock(&self.now).take();
        end(old);
    }
}

impl Drop for Language {
    fn drop(&mut self) {
        self.stop();
    }
}

fn end(server: Option<Server>) {
    if let Some(mut child) = server.and_then(|s| s.child) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// None at the end.
fn read(output: &mut impl BufRead) -> io::Result<Option<Json>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if output.by_ref().take(8192).read_line(&mut line)? == 0 {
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
    let most = crate::protocol::limit("lineBytes") as u64;
    let length = length.filter(|n| *n <= most).ok_or(io::ErrorKind::InvalidData)?;
    let mut bytes = vec![];
    output.by_ref().take(length).read_to_end(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}
