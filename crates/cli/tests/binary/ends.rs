//! How a web server ends after a stop: it answers what it has, takes nobody new, and does not let anybody hold it up.
use super::{command, project, put};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const APP: &str = "needs listen\nimport web;
@get(\"/fast\")\nfn fast() -> Str { \"fast\" }
@get(\"/slow\")\nfn slow() -> Str { print(\"in\"); wait(1.0); \"slow\" }
@get(\"/never\")\nfn never() -> Str { print(\"in\"); wait(60.0); \"never\" }
@page(\"/parts\")\nfn parts() -> HtmlNode { el(\"main\", {}, [later(|| part(\"one\"), text(\"...\")), later(|| part(\"two\"), text(\"...\"))]) }
fn part(name: Str) -> HtmlNode { print(\"in\"); wait(0.5); text(\"part \" + name) }
@post(\"/echo\")\nfn echo(req: HttpRequest) -> Str { req.body }
@ws(\"/chat\")\nfn chat(ws: WebSocket) { print(\"in\"); loop { match ws.recv() { Some(m) => ws.send(m), None => break } } }
web_serve(\"127.0.0.1:0\");\nprint(\"after\")\n";

struct Server {
    child: Child,
    port: u16,
    out: BufReader<std::process::ChildStdout>,
}

impl Server {
    fn start(dir: &std::path::Path) -> Server {
        put(dir, "srv.tanda", APP);
        let args = ["--allow-listen=127.0.0.1:0", "--seconds", "0", "srv.tanda"];
        let mut child = command(dir, &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut server = Server { port: 0, out: BufReader::new(child.stdout.take().unwrap()), child };
        let line = server.line();
        server.port = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
        server
    }
    fn line(&mut self) -> String {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        line.trim_end().to_string()
    }
    fn open(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream
    }
    fn stop(&self) -> Instant {
        assert!(Command::new("kill").args(["-TERM", &self.child.id().to_string()]).status().unwrap().success());
        Instant::now()
    }
    /// It ended like every program that was stopped, and nothing after `web_serve` ran.
    fn ended(mut self) {
        let mut rest = String::new();
        self.out.read_to_string(&mut rest).unwrap();
        let out = self.child.wait_with_output().unwrap();
        let said = String::from_utf8(out.stderr).unwrap();
        assert_eq!((out.status.code(), said.as_str(), rest.as_str()), (Some(130), "tanda: stopped, no file was changed\n", ""));
    }
}

fn ask(stream: &mut TcpStream, path: &str) {
    write!(stream, "GET {path} HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
}
/// One answer, and then the end of the connection
fn last_answer(mut stream: TcpStream) -> String {
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    text
}
fn is_last(text: &str, body: &str) {
    let lower = text.to_lowercase();
    assert!(
        text.starts_with("HTTP/1.1 200 ") && text.ends_with(&format!("\"{body}\"")) && lower.contains("\r\nconnection: close\r\n"),
        "{text}"
    );
}

#[test]
fn a_server_answers_what_it_has_before_it_ends() {
    let dir = project();
    let mut server = Server::start(dir.path());
    let mut first = server.open();
    ask(&mut first, "/slow");
    assert_eq!(server.line(), "in");
    // These two come while it is busy: one waits in a connection of its own, and the other in the queue of the system.
    let mut second = server.open();
    ask(&mut second, "/fast");
    server.stop();
    std::thread::sleep(Duration::from_millis(100));
    let mut third = server.open();
    ask(&mut third, "/fast");
    is_last(&last_answer(first), "slow");
    is_last(&last_answer(second), "fast");
    is_last(&last_answer(third), "fast");
    server.ended();
}

#[test]
fn a_request_that_is_half_here_is_waited_for() {
    let dir = project();
    let server = Server::start(dir.path());
    let mut stream = server.open();
    stream.write_all(b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 10\r\n\r\n01234").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    server.stop();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(TcpStream::connect(("127.0.0.1", server.port)).is_err(), "it still takes others");
    stream.write_all(b"56789").unwrap();
    is_last(&last_answer(stream), "0123456789");
    server.ended();
}

/// The parts of a page that come later are a part of the answer.
#[test]
fn a_page_whose_parts_come_later_gets_all_of_them() {
    let dir = project();
    let mut server = Server::start(dir.path());
    let mut stream = server.open();
    ask(&mut stream, "/parts");
    assert_eq!(server.line(), "in");
    server.stop();
    assert_eq!(server.line(), "in");
    let page = last_answer(stream);
    assert!(page.contains("part one") && page.contains("part two") && page.ends_with("</html>\r\n0\r\n\r\n"), "{page}");
    server.ended();
}

/// A proxy keeps connections, and may send a request just when the server learns that it has to end.
#[test]
fn a_connection_that_is_kept_gets_one_more_answer() {
    let dir = project();
    let server = Server::start(dir.path());
    let (mut kept, quiet) = (server.open(), server.open());
    ask(&mut kept, "/fast");
    let mut answer = [0; 1000];
    let n = kept.read(&mut answer).unwrap();
    assert!(answer[..n].ends_with(b"\"fast\"") && !answer[..n].to_ascii_lowercase().windows(17).any(|w| w == b"connection: close"));
    let start = server.stop();
    std::thread::sleep(Duration::from_millis(150));
    ask(&mut kept, "/fast");
    is_last(&last_answer(kept), "fast");
    assert_eq!(last_answer(quiet), "");
    server.ended();
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

#[test]
fn a_server_without_visitors_ends_at_once() {
    let dir = project();
    let server = Server::start(dir.path());
    let start = server.stop();
    server.ended();
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}

#[test]
fn an_open_websocket_does_not_hold_up_the_end() {
    let dir = project();
    let mut server = Server::start(dir.path());
    let mut stream = server.open();
    let hello = "GET /chat HTTP/1.1\r\nHost: a\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    stream.write_all(hello.as_bytes()).unwrap();
    assert_eq!(server.line(), "in");
    let start = server.stop();
    server.ended();
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

/// Docker kills after 10 s, and until then the files have to be back.
#[test]
fn an_answer_that_never_comes_is_cut() {
    let dir = project();
    let mut server = Server::start(dir.path());
    let mut stream = server.open();
    ask(&mut stream, "/never");
    assert_eq!(server.line(), "in");
    let start = server.stop();
    server.ended();
    let took = start.elapsed();
    assert!(took > Duration::from_secs(7) && took < Duration::from_secs(10), "{took:?}");
}

#[test]
fn a_second_stop_does_not_wait_for_the_answers() {
    let dir = project();
    let mut server = Server::start(dir.path());
    let mut stream = server.open();
    ask(&mut stream, "/never");
    assert_eq!(server.line(), "in");
    let start = server.stop();
    // Stops less than 1 s apart count as one, and a busy computer may notice the first one late.
    std::thread::sleep(Duration::from_millis(2500));
    server.stop();
    assert_eq!(server.child.wait().unwrap().code(), Some(130));
    // Without the second stop it would end only when the answer is cut, after more than 7 s.
    assert!(start.elapsed() < Duration::from_secs(6), "{:?}", start.elapsed());
}
