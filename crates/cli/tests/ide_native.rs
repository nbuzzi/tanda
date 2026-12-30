//! The IDE's setting for native code, with the real `tanda ide-server`, which starts `tanda` again for each such run.
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// What the machine has no code for runs in the interpreter, and these tests are about the other one.
const NATIVE: bool = cfg!(target_arch = "x86_64");

struct Window {
    server: Child,
    input: ChildStdin,
    lines: Receiver<Json>,
    next: u64,
    /// What came while something else was waited for
    kept: Vec<Json>,
    home: TempDir,
    folder: TempDir,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

impl Window {
    /// A trusted folder with these files, and the setting for native code on or as it comes.
    fn new(files: &[(&str, &str)], native: bool) -> Window {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        files.iter().for_each(|(name, text)| std::fs::write(folder.path().join(name), text).unwrap());
        let mut server = Command::new(env!("CARGO_BIN_EXE_tanda"))
            .arg("ide-server")
            .current_dir(folder.path())
            .envs([("APPDATA", home.path()), ("XDG_CONFIG_HOME", home.path()), ("HOME", home.path())])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = server.stdin.take().unwrap();
        let output = BufReader::new(server.stdout.take().unwrap());
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let _ = send.send(serde_json::from_str(&line).unwrap());
            }
        });
        let mut window = Window { server, input, lines, next: 0, kept: vec![], home, folder };
        window.ok("hello", json!({"protocols": [1]}));
        window.ok("folder.open", json!({"path": window.folder.path()}));
        let token = window.ok("trust.ask", json!({}))["token"].clone();
        window.ok("trust.answer", json!({"token": token, "trust": true}));
        if native {
            window.ok("settings.set", json!({"settings": {"native": true}}));
        }
        window
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn send(&mut self, method: &str, params: Json) -> u64 {
        self.next += 1;
        writeln!(self.input, "{}", json!({"id": self.next, "method": method, "params": params})).unwrap();
        self.next
    }

    fn cancel(&mut self, id: u64) {
        writeln!(self.input, "{}", json!({"method": "cancel", "params": {"id": id}})).unwrap();
    }

    /// The first message that fits, also one that came before.
    fn wait(&mut self, what: &str, fits: impl Fn(&Json) -> bool) -> Json {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(at) = self.kept.iter().position(&fits) {
                return self.kept.remove(at);
            }
            let line = self.lines.recv_timeout(until.saturating_duration_since(Instant::now()));
            self.kept.push(line.unwrap_or_else(|_| panic!("no {what}: {:?}", self.kept)));
        }
    }

    fn answer(&mut self, id: u64) -> Result<Json, Json> {
        let answer = self.wait("answer", |line| line["id"] == id);
        match answer.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(answer["result"].clone()),
        }
    }

    fn ok(&mut self, method: &str, params: Json) -> Json {
        let id = self.send(method, params);
        self.answer(id).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    fn event(&mut self, name: &str) -> Json {
        self.wait(name, |line| line["event"] == name)["data"].clone()
    }

    fn printed(&mut self, part: &str) {
        self.wait(part, |line| line["event"] == "program.printed" && line["data"]["lines"].to_string().contains(part));
    }

    /// Answers the question of the run that was sent, and gives its result.
    fn allow(&mut self, id: u64) -> Result<Json, Json> {
        let token = self.event("permissions.asked")["token"].clone();
        self.ok("permissions.answer", json!({"token": token, "answer": "folder"}));
        self.answer(id)
    }
}

fn program(text: &str) -> Json {
    json!({"tag": "r", "path": "main.tanda", "text": text})
}

fn native(result: &Json) -> bool {
    result["native"] == true
}

/// Writes a file that is only in memory, says so, and never ends.
const ENDLESS: &str =
    "needs write\nwrite(\"a.txt\", \"x\");\nprint(\"in the loop\");\nlet mut n = 0;\nwhile true { n = (n + 1) % 1000; }\n";

#[test]
fn native_is_off_until_the_person_turns_it_on() {
    let mut window = Window::new(&[], false);
    assert_eq!(window.ok("settings.get", json!({}))["settings"]["native"], false);
    let ran = window.ok("program.run", program("print(1 + 1);\n"));
    assert_eq!((&ran["ok"], &ran["printed"], native(&ran)), (&json!(true), &json!("2\n"), false), "{ran}");
    window.ok("settings.set", json!({"settings": {"native": true}}));
    let ran = window.ok("program.run", program("print(1 + 1);\n"));
    assert_eq!((&ran["ok"], &ran["printed"], native(&ran)), (&json!(true), &json!("2\n"), NATIVE), "{ran}");
    // It is kept, outside of the folder.
    assert_eq!(window.ok("settings.get", json!({}))["settings"]["native"], true);
    assert!(
        std::fs::read_dir(window.home.path()).unwrap().next().is_some()
            && std::fs::read_dir(window.folder.path()).unwrap().next().is_none()
    );
}

#[test]
fn a_native_run_asks_changes_files_and_can_be_undone() {
    let mut window = Window::new(&[("a.txt", "old")], true);
    let text = "needs write\nwrite(\"a.txt\", \"new\");\nprint(\"wrote\");\n42\n";
    // A plan stays with the interpreter.
    let id = window.send("program.plan", program(text));
    let plan = window.allow(id).unwrap();
    assert_eq!((&plan["ok"], native(&plan)), (&json!(true), false), "{plan}");
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "old");
    let ran = window.ok("program.run", program(text));
    assert_eq!(
        (&ran["ok"], &ran["value"], &ran["printed"], native(&ran)),
        (&json!(true), &json!("42"), &json!("wrote\n"), NATIVE),
        "{ran}"
    );
    assert_eq!((&ran["changes"][0]["path"], &ran["changes"][0]["kind"]), (&json!("a.txt"), &json!("edit")), "{ran}");
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "new");
    window.ok("program.undo", json!({}));
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "old");
}

#[test]
fn a_no_runs_no_native_code() {
    let mut window = Window::new(&[], true);
    let id = window.send("program.run", program("needs write\nwrite(\"a.txt\", \"x\");\n"));
    let token = window.event("permissions.asked")["token"].clone();
    window.ok("permissions.answer", json!({"token": token, "answer": "no"}));
    assert_eq!(window.answer(id).unwrap_err()["code"], "E_DENIED");
    assert!(!window.path("a.txt").exists());
}

#[test]
fn what_runs_as_native_code_is_what_was_asked_about() {
    let mut window = Window::new(&[("part.tanda", "fn part() -> Int { 1 }\n")], true);
    let text = "use \"part.tanda\";\nneeds write\nwrite(\"a.txt\", \"x\");\nprint(part());\n";
    let id = window.send("program.run", program(text));
    let token = window.event("permissions.asked")["token"].clone();
    // The file that is used changes while the person reads the question.
    std::fs::write(window.path("part.tanda"), "fn part() -> Int { 2 }\n").unwrap();
    window.ok("permissions.answer", json!({"token": token, "answer": "once"}));
    let ran = window.answer(id).unwrap();
    assert_eq!((&ran["printed"], native(&ran)), (&json!("1\n"), NATIVE), "{ran}");
}

#[test]
fn a_native_run_that_fails_changes_no_file_and_says_where() {
    let mut window = Window::new(&[], true);
    let id = window.send("program.run", program("needs write\nwrite(\"a.txt\", \"x\");\nlet all = [1];\nprint(all[5]);\n"));
    let ran = window.allow(id).unwrap();
    assert_eq!((&ran["ok"], native(&ran), &ran["problems"][0]["line"]), (&json!(false), NATIVE, &json!(4)), "{ran}");
    assert!(!window.path("a.txt").exists());
}

#[test]
fn stop_and_taking_trust_away_end_native_code_that_never_ends() {
    for trust in [false, true] {
        let mut window = Window::new(&[], true);
        let id = window.send("program.run", program(ENDLESS));
        let token = window.event("permissions.asked")["token"].clone();
        window.ok("permissions.answer", json!({"token": token, "answer": "folder"}));
        window.printed("in the loop");
        let began = Instant::now();
        match trust {
            false => window.cancel(id),
            true => {
                window.ok("trust.forget", json!({}));
            }
        }
        assert_eq!(window.answer(id).unwrap_err()["code"], "E_CANCELLED");
        // Much sooner than the limit of time of a run, which is 60 s.
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
        assert!(!window.path("a.txt").exists());
        if !trust {
            let ran = window.ok("program.run", program("1\n"));
            assert_eq!((&ran["value"], native(&ran)), (&json!("1"), NATIVE), "{ran}");
        }
    }
}

#[test]
fn native_code_has_the_time_limit_of_the_settings() {
    let mut window = Window::new(&[], true);
    window.ok("settings.set", json!({"settings": {"runSeconds": 1}}));
    let ran = window.ok("program.run", program("let mut n = 0;\nwhile true { n = (n + 1) % 1000; }\n"));
    assert_eq!((&ran["ok"], &ran["problems"][0]["code"], native(&ran)), (&json!(false), &json!("R009"), NATIVE), "{ran}");
}

#[test]
fn the_tests_of_a_program_run_as_native_code_and_change_nothing() {
    let mut window = Window::new(&[], true);
    let text = "needs write\nfn two() -> Int { 2 }\ntest \"good\" { write(\"a.txt\", \"x\"); print(\"here\"); assert(two() == 2) }\n\
                test \"bad\" { assert(two() == 3) }\n";
    let id = window.send("program.test", program(text));
    let done = window.allow(id).unwrap();
    let tests = &done["tests"];
    assert_eq!((&tests[0]["name"], &tests[0]["ok"], &tests[0]["printed"]), (&json!("good"), &json!(true), &json!("here\n")), "{done}");
    assert_eq!((&tests[1]["ok"], &tests[1]["problem"]["code"], native(&done)), (&json!(false), &json!("R005"), NATIVE), "{done}");
    assert_eq!(window.event("program.tested")["test"], tests[0]);
    assert!(!window.path("a.txt").exists());
}

#[test]
fn what_native_code_cannot_run_yet_runs_in_the_interpreter() {
    let mut window = Window::new(&[], true);
    let ran = window.ok("program.run", program("let total = shared(1);\nprint(total.get());\n"));
    assert_eq!((&ran["ok"], &ran["printed"], native(&ran)), (&json!(true), &json!("1\n"), false), "{ran}");
}

/// The program that is started ends the process that runs the native code, as a fault in that code would.
#[cfg(all(unix, target_arch = "x86_64"))]
#[test]
fn native_code_that_crashes_does_not_take_the_window_along() {
    let mut window = Window::new(&[("a.txt", "old")], true);
    let text = "needs write, exec(\"sh\")\nwrite(\"a.txt\", \"new\");\nexec(\"sh\", [\"-c\", \"kill -9 $PPID\"]);\n";
    let id = window.send("program.run", program(text));
    let ran = window.allow(id).unwrap();
    assert_eq!((&ran["ok"], native(&ran)), (&json!(false), true), "{ran}");
    assert!(ran["problems"][0]["message"].as_str().unwrap().contains("ended unexpectedly"), "{ran}");
    // As after a `tanda` that was killed: what it wrote before it started a program is in the journal.
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "new");
    window.ok("program.undo", json!({}));
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "old");
}

/// The processes that run native code for a server that was started in this folder
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn running(folder: &std::path::Path) -> usize {
    let folder = folder.canonicalize().unwrap();
    let is = |process: &std::path::Path| {
        let words = std::fs::read(process.join("cmdline")).unwrap_or_default();
        words.split(|byte| *byte == 0).any(|word| word == b"--ide-run")
            && std::fs::read_link(process.join("cwd")).is_ok_and(|at| at == folder)
    };
    std::fs::read_dir("/proc").unwrap().filter_map(Result::ok).filter(|entry| is(&entry.path())).count()
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_code_ends_when_the_server_is_killed() {
    let mut window = Window::new(&[], true);
    let id = window.send("program.run", program(ENDLESS));
    let token = window.event("permissions.asked")["token"].clone();
    window.ok("permissions.answer", json!({"token": token, "answer": "folder"}));
    let _ = id;
    window.printed("in the loop");
    assert_eq!(running(window.folder.path()), 1);
    window.server.kill().unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while running(window.folder.path()) > 0 {
        assert!(Instant::now() < until, "it is still there");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!window.path("a.txt").exists());
}

/// Stop ends what the other process started, and takes back what was already on the disk for it.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn stop_ends_the_programs_of_native_code_and_takes_back_what_they_saw() {
    let mut window = Window::new(&[("a.txt", "old")], true);
    let text = "needs write, exec(\"sh\")\nwrite(\"a.txt\", \"new\");\nexec(\"sh\", [\"-c\", \"echo $$ > pid; sleep 40\"]);\n";
    let id = window.send("program.run", program(text));
    let token = window.event("permissions.asked")["token"].clone();
    window.ok("permissions.answer", json!({"token": token, "answer": "once"}));
    let started = || std::fs::read_to_string(window.path("pid")).ok().filter(|text| text.ends_with('\n'));
    let until = Instant::now() + Duration::from_secs(20);
    while started().is_none() {
        assert!(Instant::now() < until, "it did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid = started().unwrap().trim().to_string();
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "new");
    window.cancel(id);
    let error = window.answer(id).unwrap_err();
    assert_eq!((&error["code"], &error["data"]["ran"]), (&json!("E_CANCELLED"), &json!(["sh"])), "{error}");
    assert_eq!(std::fs::read_to_string(window.path("a.txt")).unwrap(), "old");
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    assert!(state.is_empty() || state.contains(") Z "), "it still runs: {state}");
}

/// As with the interpreter: nothing that a run started is still there when its answer is.
#[cfg(all(unix, target_arch = "x86_64"))]
#[test]
fn what_native_code_left_running_is_ended_before_the_answer() {
    let mut window = Window::new(&[], true);
    let text = "needs write, exec(\"sh\")\nexec(\"sh\", [\"-c\", \"(while :; do echo . >> log; sleep 0.01; done) >/dev/null 2>&1 & sleep 0.2\"]);\n";
    let id = window.send("program.run", program(text));
    let ran = window.allow(id).unwrap();
    assert_eq!((&ran["ok"], native(&ran)), (&json!(true), true), "{ran}");
    let size = || std::fs::metadata(window.path("log")).unwrap().len();
    let at_the_answer = size();
    std::thread::sleep(Duration::from_millis(300));
    assert!(at_the_answer > 0 && size() == at_the_answer, "{at_the_answer} {}", size());
}

#[test]
fn stopping_native_tests_names_what_the_tests_before_started() {
    let (shell, flag) = if cfg!(windows) { ("cmd", "/c") } else { ("sh", "-c") };
    let mut window = Window::new(&[], true);
    let text = format!(
        "needs exec(\"{shell}\")\ntest \"one\" {{ exec(\"{shell}\", [\"{flag}\", \"exit 0\"]); }}\n\
         test \"two\" {{ let mut n = 0; while true {{ n = (n + 1) % 1000; }} }}\n"
    );
    let id = window.send("program.test", program(&text));
    let token = window.event("permissions.asked")["token"].clone();
    window.ok("permissions.answer", json!({"token": token, "answer": "once"}));
    window.event("program.tested");
    // The second one is running now.
    std::thread::sleep(Duration::from_millis(500));
    window.cancel(id);
    let error = window.answer(id).unwrap_err();
    assert_eq!((&error["code"], &error["data"]["ran"]), (&json!("E_CANCELLED"), &json!([shell])), "{error}");
}

/// A line that something else began on the output must not take a message with it.
#[test]
fn each_message_of_the_other_process_begins_a_line() {
    let out = Command::new(env!("CARGO_BIN_EXE_tanda")).arg("--ide-run").stdin(Stdio::null()).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("\n{\"ready\""), "{text:?}");
}
