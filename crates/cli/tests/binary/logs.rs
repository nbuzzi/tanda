//! `log_info` and its kin, with the real command.
use super::ecosystem::http_request_full;
use super::security::Server;
use super::{command, project, put, tanda};
use std::io::{BufRead, BufReader, Lines};
use std::process::{Child, ChildStderr, ChildStdout, Stdio};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// Standard error without the times
fn written(err: &str) -> Vec<String> {
    err.lines()
        .map(|line| {
            let (time, rest) = line.split_once(' ').expect(line);
            assert!(time.len() == 24 && time.starts_with("20") && time.ends_with('Z'), "{line}");
            rest.to_string()
        })
        .collect()
}

#[test]
fn lines_have_a_level_and_go_to_standard_error() {
    let dir = project();
    let code = r#"log_debug("no"); log_info("a"); log_warn("b"); log_error("c"); log_level("warn"); log_info("no"); log_warn("d");
log_level("debug"); log_debug("e"); log_level("off"); log_error("no"); print("out")"#;
    let out = tanda(dir.path(), &["-e", code]);
    assert_eq!((out.code, out.out.as_str()), (0, "out\n"), "{}", out.err);
    assert_eq!(written(&out.err), ["INFO a", "WARN b", "ERROR c", "WARN d", "DEBUG e"]);
    let out = tanda(dir.path(), &["-e", "log_level(\"loud\")"]);
    assert!(out.code != 0 && out.err.contains("R001") && out.err.contains("debug, info, warn, error, off"), "{}", out.err);
    // A text that looks like a path is no reason to ask for anything.
    let out = tanda(dir.path(), &["-e", "log_info(\"../../etc\")"]);
    assert_eq!((out.code, written(&out.err)), (0, vec!["INFO ../../etc".to_string()]));
}

#[test]
fn a_function_of_the_program_keeps_its_name() {
    let dir = project();
    put(dir.path(), "a.tanda", "fn log_info(a: Int, b: Int) -> Int { a + b }\nfn session_file() -> Int { 1 }\nfn web_tick() -> Int { 2 }\nprint(log_info(1, 2) + session_file() + web_tick())");
    let out = tanda(dir.path(), &["a.tanda"]);
    assert_eq!((out.code, out.out.as_str(), out.err.as_str()), (0, "6\n", ""));
}

#[test]
fn what_a_visitor_sends_cannot_begin_a_line() {
    let dir = project();
    let code = r#"@get("/") fn home(req: HttpRequest) -> Str { log_info(f"asked by {req.query["name"]}"); "ok" }"#;
    put(dir.path(), "srv.tanda", &format!("needs listen\nimport web;\n{code}\nweb_serve(\"127.0.0.1:0\")\n"));
    let server = Server::logged(dir.path(), &["srv.tanda"]);
    let name = "a%0A2000-01-01T00:00:00.000Z%20ERROR%20forged%0D%1B%5B2J%E2%80%A8x%E2%80%AEy";
    assert_eq!(server.ask("GET", &format!("/?name={name}"), "").2, "\"ok\"");
    let line = server.logged_line("asked by");
    assert!(line.ends_with("INFO asked by a\\n2000-01-01T00:00:00.000Z ERROR forged\\r\\u{1b}[2J\\u{2028}x\\u{202e}y"), "{line:?}");
    assert!(!server.logs().iter().any(|line| line.starts_with("2000-")), "{:?}", server.logs());
}

/// A server whose two outputs are pipes that the test reads only when it wants to
struct Unread {
    child: Child,
    port: u16,
    out: Option<Lines<BufReader<ChildStdout>>>,
    err: Option<Lines<BufReader<ChildStderr>>>,
}

impl Drop for Unread {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Unread {
    /// Its one route does `what` with a long `text`, and answers.
    fn start(dir: &std::path::Path, what: &str) -> Unread {
        let code = format!(
            "needs listen\nimport web;\n@get(\"/{{n}}\") fn home(n: Int) -> Int {{ let text = \"x\".repeat(16000); {what}; n }}\nweb_serve(\"127.0.0.1:0\")\n"
        );
        put(dir, "srv.tanda", &code);
        let mut child = command(dir, &["--allow-listen=127.0.0.1:0", "--seconds", "0", "srv.tanda"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = out.next().unwrap().unwrap();
        let port = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
        let err = BufReader::new(child.stderr.take().unwrap()).lines();
        Unread { child, port, out: Some(out), err: Some(err) }
    }

    /// So many requests, and each one is answered
    fn ask(&self, times: usize) {
        for n in 0..times {
            assert_eq!(http_request_full(self.port, "GET", &format!("/{n}"), "", "").2, n.to_string());
        }
    }

    /// A stop ends it, also when nobody reads.
    #[cfg(unix)]
    fn stops(&mut self) {
        assert!(std::process::Command::new("kill").args(["-TERM", &self.child.id().to_string()]).status().unwrap().success());
        let end = std::time::Instant::now() + Duration::from_secs(15);
        while self.child.try_wait().unwrap().is_none() {
            assert!(std::time::Instant::now() < end, "it did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The lines as they come, on a thread that the test can give up on
fn read(lines: impl Iterator<Item = std::io::Result<String>> + Send + 'static) -> Receiver<String> {
    let (give, take) = std::sync::mpsc::channel();
    std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|line| give.send(line)));
    take
}

#[test]
fn a_server_does_not_wait_for_who_reads_its_logs() {
    for what in ["log_info(text)", "print(text)"] {
        let dir = project();
        let mut server = Unread::start(dir.path(), what);
        server.ask(40);
        #[cfg(unix)]
        server.stops();
        let _ = &mut server;
    }
}

#[test]
fn lines_that_nobody_could_take_are_counted() {
    for what in ["log_info(f\"{n} {text}\")", "print(f\"{n} {text}\")"] {
        let dir = project();
        let mut server = Unread::start(dir.path(), what);
        // More than the pipe and the buffer hold
        server.ask(200);
        let err = read(server.err.take().unwrap());
        let out = read(server.out.take().unwrap());
        let until_quiet =
            |from: &Receiver<String>| std::iter::from_fn(|| from.recv_timeout(Duration::from_secs(3)).ok()).collect::<Vec<_>>();
        let logged = what.starts_with("log");
        let lines = if logged { &err } else { &out };
        let mut got = until_quiet(lines);
        let notes = if logged { got.clone() } else { until_quiet(&err) };
        got.retain(|line| line.contains("xxxx"));
        let gone: usize = notes
            .iter()
            .filter(|line| line.contains("left out"))
            .map(|note| note.split_whitespace().find_map(|word| word.parse::<usize>().ok()).expect(note))
            .sum();
        assert!(gone > 0, "how many are gone was not said: {} lines came", got.len());
        assert_eq!(got.len() + gone, 200);
        // Writing works again.
        server.ask(1);
        let next = lines.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(next.contains("0 xxxx"), "{}", &next[..next.len().min(80)]);
    }
}
