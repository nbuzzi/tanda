//! The limit on all that a run holds. Without it a program that keeps adding ends the process, and with it a server.
use super::{command, project, put, tanda};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use std::time::Duration;

/// 3,000 texts of 100,000 bytes: each one is small, and together they are 300 MB.
const HOARD: &str = "let mut all: [Str] = []; for i in 0..3000 { all.push(\"a\".repeat(100000)); } all.len()";

#[test]
fn a_run_that_holds_too_much_ends_with_a_message() {
    let dir = project();
    let code = format!("needs write(\"out.txt\")\nwrite(\"out.txt\", \"x\");\n{HOARD}");
    let out = tanda(dir.path(), &["--memory", "64", "-e", &code]);
    assert_eq!(out.code, 1, "{}{}", out.out, out.err);
    assert!(out.err.starts_with("R009 ") && out.err.contains("more than 64 MB of memory"), "{}", out.err);
    assert!(!dir.path().join("out.txt").exists());
    // 0 is no limit, and what does not come near the limit is not bothered.
    let out = tanda(dir.path(), &["--memory=0", "-e", HOARD]);
    assert_eq!((out.code, out.out.trim()), (0, "3000"), "{}", out.err);
    let out = tanda(dir.path(), &["--memory", "64", "-e", "let mut n = 0; for i in 0..3000 { n += \"a\".repeat(100000).len(); } n"]);
    assert_eq!((out.code, out.out.trim()), (0, "300000000"), "{}", out.err);
}

fn ask(port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    all
}

/// The request that holds too much is answered with 500, and the server goes on.
#[test]
fn a_server_outlives_a_request_that_holds_too_much() {
    let dir = project();
    let code = format!("needs listen\n@get(\"/hoard\") fn hoard() -> Int {{ {HOARD} }}\n@get(\"/ok\") fn fine() -> Int {{ 1 }}\nweb_serve(\"127.0.0.1:0\")\n");
    put(dir.path(), "srv.tanda", &code);
    let mut child = command(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", "--memory", "64", "srv.tanda"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // It stays open until the end: the server writes there what went wrong.
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().unwrap().unwrap();
    let port = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
    for _ in 0..2 {
        let answer = ask(port, "/hoard");
        // The visitor only learns that something went wrong, and the output of the server says what.
        assert!(answer.starts_with("HTTP/1.1 500 ") && !answer.contains("memory"), "{answer}");
        let said = lines.next().unwrap().unwrap();
        assert!(said.contains("more than 64 MB of memory"), "{said}");
        assert!(ask(port, "/ok").starts_with("HTTP/1.1 200 "));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Statements one after the other have no turns of loops and no calls, and can hold as much.
#[test]
fn a_run_without_loops_is_limited_too() {
    let dir = project();
    let copies: String = (0..20).map(|i| format!("let a{i} = s.upper();\n")).collect();
    let code = format!("let s = \"a\".repeat(20000000);\n{copies}s.len()");
    let out = tanda(dir.path(), &["--memory", "64", "-e", &code]);
    assert_eq!(out.code, 1, "{}{}", out.out, out.err);
    assert!(out.err.starts_with("R009 ") && out.err.contains("more than 64 MB of memory"), "{}", out.err);
}
