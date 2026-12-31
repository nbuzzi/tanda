//! Forms with files on a real port: what arrives, and what a visitor who means it badly gets.
use super::{command, project, put, tanda};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::process::{Child, Stdio};
use std::time::Duration;

const APP: &str = r#"needs listen
import web;
struct Doc { title: Str, file: Upload }
struct Two { note: Option<Str>, one: Option<Upload>, many: [Upload] }

fn about(u: Upload) -> Str { f"{u.name}|{u.type}|{u.data.hex()}" }
fn signed(req: HttpRequest) -> Option<HttpResponse> {
  if req.headers.get("authorization") == Some("Bearer k") { None } else { Some(http_text(401, "sign in")) }
}

@post("/one") fn one(file: Upload) -> Str { about(file) }
@post("/maybe") fn maybe(file: Option<Upload>) -> Str { match file { Some(u) => about(u), None => "none" } }
@post("/doc") fn doc(new: Doc) -> Str { new.title + " " + about(new.file) }
@post("/two") fn two(new: Two) -> Str {
  let one = match new.one { Some(u) => u.name, None => "-" };
  f"{new.note.or("-")} {one} {new.many.map(|u| u.name).join(",")}"
}
@post("/form") fn form(new: Result<Doc, Form>) -> HttpResponse {
  match new { Ok(d) => http_text(200, d.file.name), Err(f) => http_json(422, f) }
}
@post("/safe")
@guard("signed")
fn safe(file: Upload) -> Str { file.name }
@post("/small")
@limit("body", "1 KB")
@limit("file", "10 B")
@limit("parts", "2")
@limit("part header", "100 B")
fn small(file: Upload) -> Str { file.name }
@action("/act") fn act(new: Doc) -> HtmlNode { el("p", {}, [text(new.file.name)]) }
web_serve("127.0.0.1:0");
"#;

struct Server {
    child: Child,
    port: u16,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(how: &[&str]) -> Server {
    let dir = project();
    put(dir.path(), "srv.tanda", APP);
    let args = [how, &["--allow-listen=127.0.0.1:0", "--seconds", "0", "srv.tanda"]].concat();
    let mut child = command(dir.path(), &args).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port = line.trim_end().strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
    Server { child, port, _dir: dir }
}

impl Server {
    fn open(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream
    }

    /// The status and the body of the answer. A server that refuses early may close before all is sent.
    fn raw(&self, bytes: &[u8]) -> (u16, String) {
        let mut stream = self.open();
        let _ = stream.write_all(bytes);
        let mut all = vec![];
        let _ = stream.read_to_end(&mut all);
        let text = String::from_utf8_lossy(&all).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").expect(&text);
        (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_string())
    }

    fn send(&self, path: &str, headers: &str, kind: &str, body: &[u8]) -> (u16, String) {
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n{headers}Content-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        self.raw(&[head.as_bytes(), body].concat())
    }

    fn post(&self, path: &str, parts: &[Vec<u8>]) -> (u16, String) {
        self.send(path, "", KIND, &body(parts))
    }
}

const KIND: &str = "multipart/form-data; boundary=XyZ";

fn part(disposition: &str, data: &[u8]) -> Vec<u8> {
    [format!("--XyZ\r\nContent-Disposition: form-data; {disposition}\r\n\r\n").as_bytes(), data, b"\r\n"].concat()
}

fn text(name: &str, value: &str) -> Vec<u8> {
    part(&format!("name=\"{name}\""), value.as_bytes())
}

fn file(name: &str, chosen: &str, data: &[u8]) -> Vec<u8> {
    part(&format!("name=\"{name}\"; filename=\"{chosen}\""), data)
}

fn body(parts: &[Vec<u8>]) -> Vec<u8> {
    [parts.concat(), b"--XyZ--\r\n".to_vec()].concat()
}

const BINARY: &[u8] = &[0xff, 0xfe, 0x00, b'\r', b'\n'];

#[test]
fn files_arrive_as_they_were_sent() {
    let server = start(&[]);
    let ok = |answer: &str| (200, format!("\"{answer}\""));
    let kept = "a.bin|application/octet-stream|fffe000d0a";
    assert_eq!(server.post("/one", &[file("file", "a.bin", BINARY)]), ok(kept));
    // Where the client says a path, only its last name is left.
    assert_eq!(server.post("/one", &[file("file", "../../a.bin", BINARY)]), ok(kept));
    assert_eq!(server.post("/maybe", &[file("file", "", b"")]), ok("none"));
    assert_eq!(server.post("/maybe", &[]), ok("none"));
    assert_eq!(server.post("/doc", &[text("title", "é"), file("file", "a.bin", BINARY)]), ok(&format!("é {kept}")));
    let two = [file("many", "a", b"1"), file("many", "b", b"2"), text("note", "n"), file("one", "c", b"")];
    assert_eq!(server.post("/two", &two), ok("n c a,b"));
    assert_eq!(server.post("/two", &[]), ok("- - "));
    // What is sent in pieces is the same.
    let sent = body(&[file("file", "a.bin", BINARY)]);
    let head = format!("POST /one HTTP/1.1\r\nHost: a\r\nConnection: close\r\nContent-Type: {KIND}\r\nTransfer-Encoding: chunked\r\n\r\n");
    let chunks: Vec<u8> = sent.chunks(3).flat_map(|c| [format!("{:x}\r\n", c.len()).as_bytes(), c, b"\r\n"].concat()).collect();
    assert_eq!(server.raw(&[head.as_bytes(), &chunks, b"0\r\n\r\n"].concat()), ok(kept));
}

#[test]
fn what_does_not_fit_is_refused() {
    let server = start(&[]);
    let says = |path: &str, parts: &[Vec<u8>], status: u16, why: &str| {
        let (got, body) = server.post(path, parts);
        assert!(got == status && body.contains(why), "{path}: {got} {body}, expected {status} {why}");
    };
    says("/one", &[], 400, "file: it is missing");
    says("/one", &[file("file", "", b"")], 400, "it is missing");
    says("/one", &[file("file", "a", b""), file("file", "b", b"")], 400, "more than one file");
    says("/one", &[text("file", "passwd")], 400, "has to be a file");
    says("/doc", &[file("title", "a", b""), file("file", "b", b"")], 400, "title: it is a file");
    says("/two", &[file("note", "a", b"")], 400, "note: it is a file");
    says("/doc", &[text("file", "x")], 400, "title: it is missing");
    says("/doc", &[part("name=\"title\"", &[0xff]), file("file", "b", b"")], 400, "is not UTF-8");
    // A handler with a Form gets what is wrong with each field, and the texts that were sent. Never a file.
    let (status, form) = server.post("/form", &[text("title", "t"), text("file", "x")]);
    assert_eq!(status, 422);
    assert_eq!(form, r#"{"values":{"title":"t","file":"x"},"errors":{"file":"it is a text, and has to be a file"}}"#);
    // Kinds of bodies that have no files
    for (kind, sent) in [("application/json", "{\"file\":{}}"), ("application/x-www-form-urlencoded", "file=a"), ("text/plain", "a")] {
        let (status, body) = server.send("/one", "", kind, sent.as_bytes());
        assert!(status == 415 && body.contains("has to be multipart/form-data"), "{kind}: {status} {body}");
    }
}

#[test]
fn what_is_broken_is_answered_and_the_server_goes_on() {
    let server = start(&[]);
    let good = body(&[file("file", "a", b"data")]);
    for (kind, sent) in [
        ("multipart/form-data", good.clone()),
        ("multipart/form-data; boundary=other", good.clone()),
        (KIND, good[..good.len() - 8].to_vec()),
        (KIND, b"--XyZ\r\n\r\n".to_vec()),
        (KIND, b"\xff\xfe".to_vec()),
        (KIND, vec![]),
    ] {
        let (status, answer) = server.send("/one", "", kind, &sent);
        assert_eq!(status, 400, "{kind} {sent:?} {answer}");
    }
    // A visitor who says more than is sent, and goes away
    let mut stream = server.open();
    write!(stream, "POST /one HTTP/1.1\r\nHost: a\r\nContent-Type: {KIND}\r\nContent-Length: 5000\r\n\r\n--XyZ\r\n").unwrap();
    stream.shutdown(Shutdown::Both).unwrap();
    assert_eq!(server.post("/one", &[file("file", "a", b"")]).0, 200);
}

#[test]
fn the_limits_and_those_of_a_route() {
    let server = start(&[]);
    let status = |parts: &[Vec<u8>]| server.post("/small", parts).0;
    assert_eq!(status(&[file("file", "a", b"1234567890")]), 200);
    assert_eq!(status(&[file("file", "a", b"12345678901")]), 413);
    assert_eq!(status(&[file("file", "a", b""), text("x", "")]), 200);
    assert_eq!(status(&[file("file", "a", b""), text("x", ""), text("y", "")]), 413);
    assert_eq!(status(&[file("file", &"a".repeat(100), b"")]), 413);
    // The whole body, refused before it is read
    let head = format!("POST /small HTTP/1.1\r\nHost: a\r\nContent-Type: {KIND}\r\nContent-Length: 1025\r\n\r\n");
    assert_eq!(server.raw(head.as_bytes()).0, 413);
    let head = format!("POST /one HTTP/1.1\r\nHost: a\r\nContent-Type: {KIND}\r\nContent-Length: 1048577\r\n\r\n");
    assert_eq!(server.raw(head.as_bytes()).0, 413);
    let head = format!("POST /one HTTP/1.1\r\nHost: a\r\nContent-Type: {KIND}\r\nTransfer-Encoding: chunked\r\n\r\n100001\r\n");
    assert_eq!(server.raw(head.as_bytes()).0, 413);
    // The usual limits: 100 parts, and 8 KB of headers for each
    let many: Vec<Vec<u8>> = std::iter::once(file("file", "a", b"")).chain((0..100).map(|_| text("x", ""))).collect();
    assert_eq!(server.post("/one", &many[..100]).0, 200);
    assert_eq!(server.post("/one", &many).0, 413);
    assert_eq!(server.post("/one", &[file("file", &"a".repeat(8100), b"")]).0, 200);
    assert_eq!(server.post("/one", &[file("file", &"a".repeat(8200), b"")]).0, 413);
}

#[test]
fn other_sites_and_strangers_are_refused_as_for_every_post() {
    let server = start(&[]);
    let sent = body(&[file("file", "a", b"")]);
    let other = "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n";
    assert_eq!(server.send("/one", other, KIND, &sent).0, 403);
    assert_eq!(server.send("/one", "Sec-Fetch-Site: same-origin\r\n", KIND, &sent).0, 200);
    // Who may not come in is not told what is wrong with the body.
    assert_eq!(server.send("/safe", "", KIND, b"broken"), (401, "sign in".to_string()));
    assert_eq!(server.send("/safe", "Authorization: Bearer k\r\n", KIND, b"broken").0, 400);
    assert_eq!(server.send("/safe", "Authorization: Bearer k\r\n", KIND, &sent).0, 200);
}

#[test]
fn an_action_takes_a_form_with_and_without_the_script() {
    let server = start(&[]);
    let sent = body(&[text("title", "t"), file("file", "<b>.txt", b"")]);
    assert_eq!(server.send("/act", "X-Tanda-Action: 1\r\n", KIND, &sent), (200, "<p>_b_.txt</p>".to_string()));
    // A browser without the script loads the page again.
    assert_eq!(server.send("/act", "", KIND, &sent).0, 303);
}

/// With --native and --llvm a program with routes runs in the interpreter, and answers the same.
#[test]
fn native_runs_answer_the_same() {
    for how in [&["--native"][..], &["--llvm"][..]] {
        let server = start(how);
        assert_eq!(server.post("/one", &[file("file", "../x", b"hi")]), (200, "\"x|application/octet-stream|6869\"".to_string()));
        assert_eq!(server.post("/small", &[file("file", "x", b"12345678901")]).0, 413);
    }
}

#[test]
fn test_blocks_send_bytes() {
    let dir = project();
    let code = r#"@post("/one") fn one(file: Upload) -> Str { f"{file.name} {file.data.len()}" }
test "an upload" {
  let body = "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"/etc/a\"\r\n\r\n".bytes() + [255, 0].bytes() + "\r\n--x--".bytes();
  let res = web_ask("POST", "/one", body, {"content-type": "multipart/form-data; boundary=x"});
  assert_eq!(res.body, "\"a 2\"");
}
"#;
    put(dir.path(), "up.tanda", code);
    let out = tanda(dir.path(), &["test", "up.tanda"]);
    assert_eq!(out.code, 0, "{}{}", out.out, out.err);
}
