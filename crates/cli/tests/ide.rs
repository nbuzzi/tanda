//! `tanda ide-server` as a program of its own: broken and huge messages, and what is left when somebody dies.
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<Json>,
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tanda"));
    command.args(args).env("APPDATA", home).env("XDG_CONFIG_HOME", home).env("HOME", home);
    command
}

impl Server {
    fn new(home: &Path) -> Server {
        let mut child = command(home, &["ide-server"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let _ = send.send(serde_json::from_str(&line).expect("each line is JSON"));
            }
        });
        let mut server = Server { input: child.stdin.take(), child, lines };
        server.ask(json!({"id": 1, "method": "hello", "params": {"protocols": [1]}}));
        server
    }
    /// With this folder open and trusted
    fn trusted(home: &Path, folder: &Path) -> Server {
        let mut server = Server::new(home);
        server.ask(json!({"id": 2, "method": "folder.open", "params": {"path": folder}}));
        let token = server.ask(json!({"id": 3, "method": "trust.ask"}))["result"]["token"].clone();
        server.ask(json!({"id": 4, "method": "trust.answer", "params": {"token": token, "trust": true}}));
        server
    }
    fn write(&mut self, bytes: &[u8]) {
        let input = self.input.as_mut().unwrap();
        input.write_all(bytes).unwrap();
        input.write_all(b"\n").unwrap();
    }
    fn until(&self, what: &str, fits: impl Fn(&Json) -> bool) -> Json {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let line =
                self.lines.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("not there: {what}"));
            if fits(&line) {
                return line;
            }
        }
    }
    fn ask(&mut self, message: Json) -> Json {
        self.write(message.to_string().as_bytes());
        self.until("the answer", |line| line.get("id") == Some(&message["id"]))
    }
    fn code(&mut self) -> Option<i32> {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the server does not end");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn soon(what: &str, f: impl Fn() -> bool) {
    // Long, because a machine that builds and tests other things at once can take that long to end a process.
    let end = Instant::now() + Duration::from_secs(120);
    while !f() {
        assert!(Instant::now() < end, "still not: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// (id, parent, name) of all processes
fn processes() -> Vec<(u32, u32, String)> {
    let (name, args) = match cfg!(windows) {
        true => {
            let script = "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId) $($_.ParentProcessId) $($_.Name)\" }";
            ("powershell", vec!["-NoProfile", "-Command", script])
        }
        false => ("ps", vec!["-A", "-o", "pid=,ppid=,comm="]),
    };
    let out = Command::new(name).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let one = |line: &str| {
        let mut parts = line.split_whitespace();
        Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.collect::<Vec<_>>().join(" ")))
    };
    text.lines().filter_map(one).filter(|(_, _, name)| !name.contains("defunct")).collect()
}
fn alive(id: u32) -> bool {
    processes().iter().any(|p| p.0 == id)
}

/// Starts a run that changed a file and waits for a program, which started another one. Gives the id of that one.
fn long_run(server: &mut Server, folder: &Path) -> u32 {
    let (name, args) = if cfg!(windows) {
        let script = "$p = Start-Process ping -ArgumentList '-n 90 127.0.0.1' -WindowStyle Hidden -PassThru; Set-Content pid.txt $p.Id; Start-Sleep 90";
        std::fs::write(folder.join("wait.ps1"), script).unwrap();
        ("powershell", r#"["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "wait.ps1"]"#)
    } else {
        ("sh", r#"["-c", "setsid sleep 90 & echo $! > pid.txt; wait"]"#)
    };
    let text = format!("needs write, exec(\"{name}\")\nwrite(\"a.json\", \"[2]\");\nexec(\"{name}\", {args});");
    server
        .write(json!({"id": 50, "method": "program.run", "params": {"tag": "r", "path": "a.tanda", "text": text}}).to_string().as_bytes());
    let token = server.until("the question", |l| l["event"] == "permissions.asked")["data"]["token"].clone();
    server.ask(json!({"id": 51, "method": "permissions.answer", "params": {"token": token, "answer": "once"}}));
    let read = || std::fs::read_to_string(folder.join("pid.txt")).ok()?.trim().trim_start_matches('\u{feff}').parse().ok();
    soon("the program runs", || read().is_some());
    assert_eq!(std::fs::read_to_string(folder.join("a.json")).unwrap(), "[2]");
    read().unwrap()
}

fn places() -> (TempDir, TempDir) {
    let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(folder.path().join("a.json"), "[1]").unwrap();
    (home, folder)
}

#[test]
fn broken_and_huge_messages_do_not_end_it() {
    let (home, folder) = places();
    let mut server = Server::trusted(home.path(), folder.path());
    let deep = "[".repeat(200_000);
    let odd: [&[u8]; 9] = [
        b"{",
        b"[]",
        b"null",
        b"7",
        b"\xff\xfe\x00",
        b"{\"id\":\"x\",\"method\":\"texts.get\"}",
        b"{\"id\":-1,\"method\":\"texts.get\"}",
        b"{\"id\":1.5}",
        deep.as_bytes(),
    ];
    for message in odd {
        server.write(message);
        let answer = server.until("an error", |l| l.get("error").is_some());
        assert_eq!(
            (&answer["id"], &answer["error"]["code"]),
            (&Json::Null, &json!("E_INPUT")),
            "{:?}",
            String::from_utf8_lossy(&message[..message.len().min(60)])
        );
    }
    server.write(&vec![b'x'; 67_108_865]);
    let answer = server.until("an error", |l| l.get("error").is_some());
    assert_eq!((&answer["id"], &answer["error"]["code"]), (&Json::Null, &json!("E_TOO_LARGE")));
    // The largest file, with signs that JSON writes as six
    let text = "\u{1}".repeat(10_485_760);
    let written = server.ask(json!({"id": 10, "method": "files.write", "params": {"path": "big.txt", "text": text, "version": null}}));
    let read = server.ask(json!({"id": 11, "method": "files.read", "params": {"path": "big.txt"}}));
    assert_eq!(read["result"]["version"], written["result"]["version"]);
    assert!(read["result"]["text"] == text);
    assert_eq!(server.ask(json!({"id": 12, "method": "folder.close"}))["result"], json!({}));
    server.input = None;
    assert_eq!(server.code(), Some(0));
}

#[test]
fn when_the_window_is_gone_a_run_is_taken_back() {
    let (home, folder) = places();
    let mut server = Server::trusted(home.path(), folder.path());
    let second = long_run(&mut server, folder.path());
    server.input = None;
    assert_eq!(server.code(), Some(0));
    assert_eq!(std::fs::read_to_string(folder.path().join("a.json")).unwrap(), "[1]");
    soon("the second program is gone", || !alive(second));
}

#[test]
fn when_the_server_is_killed_its_programs_go_too() {
    let (home, folder) = places();
    let mut server = Server::trusted(home.path(), folder.path());
    server.ask(json!({"id": 20, "method": "drafts.save", "params": {"path": "a.tanda", "text": "draft", "version": null}}));
    let second = long_run(&mut server, folder.path());
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    soon("the second program is gone", || !alive(second));
    // The next one has the drafts and the trust, and can take back what the dead one had written.
    let mut next = Server::new(home.path());
    let opened = next.ask(json!({"id": 2, "method": "folder.open", "params": {"path": folder.path()}}));
    assert_eq!(opened["result"]["folder"]["trusted"], true);
    assert_eq!(next.ask(json!({"id": 3, "method": "drafts.list"}))["result"]["drafts"][0]["text"], "draft");
    let undone = next.ask(json!({"id": 4, "method": "program.undo"}));
    assert_eq!(undone["result"]["changes"][0]["path"], "a.json", "{undone}");
    assert_eq!(std::fs::read_to_string(folder.path().join("a.json")).unwrap(), "[1]");
}

#[test]
fn a_language_server_that_dies_can_be_started_again() {
    let (home, folder) = places();
    let mut server = Server::new(home.path());
    server.ask(json!({"id": 2, "method": "folder.open", "params": {"path": folder.path()}}));
    for id in [10, 20] {
        assert_eq!(server.ask(json!({"id": id, "method": "language.start"}))["result"], json!({}));
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}});
        server.ask(json!({"id": id + 1, "method": "language.send", "params": {"message": hello}}));
        server.until("its answer", |l| l["event"] == "language.message" && l["data"]["message"]["id"] == 1);
        let own = server.child.id();
        let ours: Vec<u32> = processes().iter().filter(|p| p.1 == own && p.2.starts_with("tanda")).map(|p| p.0).collect();
        assert_eq!(ours.len(), 1, "it is a process of its own");
        let done = match cfg!(windows) {
            true => Command::new("taskkill").args(["/F", "/PID", &ours[0].to_string()]).output(),
            false => Command::new("kill").args(["-9", &ours[0].to_string()]).output(),
        };
        assert!(done.unwrap().status.success());
        server.until("its end", |l| l["event"] == "language.ended");
        let refused = server.ask(json!({"id": id + 2, "method": "language.send", "params": {"message": {}}}));
        assert_eq!(refused["error"]["code"], "E_ENDED");
    }
    assert!(server.ask(json!({"id": 30, "method": "files.list", "params": {"path": ""}}))["result"]["entries"].is_array());
}

#[test]
fn an_agent_reads_what_is_open() {
    let (home, folder) = places();
    let mut server = Server::trusted(home.path(), folder.path());
    let ask = |args: Json| -> Json {
        let mut child = command(home.path(), &["mcp", "--ide"])
            .current_dir(folder.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "ide", "arguments": args}});
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}});
        let list = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"});
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{hello}\n{call}\n{list}").unwrap();
        drop(input);
        let out = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
        let of = |id: u64| out.lines().filter_map(|l| serde_json::from_str::<Json>(l).ok()).find(|l| l["id"] == id).unwrap();
        assert!(of(3)["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "ide"));
        of(2)["result"].clone()
    };
    let refused = ask(json!({"what": "open"}));
    assert_eq!(refused["isError"], true, "{refused}");
    server.ask(json!({"id": 10, "method": "settings.set", "params": {"settings": {"agents": true}}}));
    server.ask(json!({"id": 11, "method": "agents.look", "params": {"path": "a.json", "line": 4, "column": 2}}));
    soon("it is written", || ask(json!({"what": "open"}))["content"][0]["text"].as_str().is_some_and(|t| t.contains("\"line\":4")));
    assert_eq!(ask(json!({"what": "run"}))["content"][0]["text"], "nothing yet");
    assert_eq!(ask(json!({"what": "keys"}))["isError"], true);
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    assert_eq!(ask(json!({"what": "open"}))["isError"], true, "the file of a dead window counts as nothing");
}
