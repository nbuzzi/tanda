//! What a server does with a body that is no text: no function of the program sees bytes other than those that were sent.
use super::{command, project, put};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::time::Duration;

const APP: &str = "needs listen\nimport web;
fn seen(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse { print(\"saw\", req.path); next(req) }
@middleware(\"seen\")\n@post(\"/text\")\nfn as_text(req: HttpRequest) -> Str { req.body.bytes().hex() }
@middleware(\"seen\")\n@post(\"/raw\")\nfn raw(data: Bytes) -> Str { data.hex() }
@middleware(\"seen\")\n@post(\"/both\")\nfn both(req: HttpRequest, data: Bytes) -> Str { data.hex() + \" \" + req.method }
web_serve(\"127.0.0.1:0\");\n";

struct Server {
    child: Child,
    port: u16,
    out: BufReader<std::process::ChildStdout>,
}

impl Server {
    fn start(dir: &std::path::Path) -> Server {
        put(dir, "srv.tanda", APP);
        let args = ["--allow-listen=127.0.0.1:0", "--seconds", "0", "srv.tanda"];
        let mut child = command(dir, &args).stdout(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let port = line.trim_end().strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
        Server { child, port, out }
    }
    /// The status and the body of the answer
    fn post(&self, path: &str, kind: &str, body: &[u8]) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").expect(&text);
        (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_string())
    }
    /// What the program printed. A line may come after the answer, and one that is not written yet is lost
    /// with a process that is killed: so so many lines are waited for first.
    fn end(mut self, lines: usize) -> String {
        let mut said = String::new();
        for _ in 0..lines {
            self.out.read_line(&mut said).unwrap();
        }
        self.child.kill().unwrap();
        self.out.read_to_string(&mut said).unwrap();
        self.child.wait().unwrap();
        said
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

const BINARY: &[u8] = &[0xff, 0xfe, 0x00, 0x01];
const OCTETS: &str = "application/octet-stream";

#[test]
fn a_body_that_is_no_text_is_not_changed_into_one() {
    let dir = project();
    let server = Server::start(dir.path());
    let refused = (400, "{\"error\":\"the body is not UTF-8\"}".to_string());
    assert_eq!(server.post("/text", OCTETS, BINARY), refused);
    assert_eq!(server.post("/text", "text/plain", BINARY), refused);
    // Where no handler is, it is the path that is wrong.
    assert_eq!(server.post("/nowhere", OCTETS, BINARY).0, 404);
    assert_eq!(server.post("/text", OCTETS, "é".as_bytes()), (200, "\"c3a9\"".to_string()));
    assert_eq!(server.end(1), "saw /text\n");
}

#[test]
fn a_parameter_of_bytes_is_the_body_as_it_was_sent() {
    let dir = project();
    let server = Server::start(dir.path());
    assert_eq!(server.post("/raw", OCTETS, BINARY), (200, "\"fffe0001\"".to_string()));
    assert_eq!(server.post("/raw", "image/png", b"ab"), (200, "\"6162\"".to_string()));
    assert_eq!(server.post("/raw", OCTETS, b""), (200, "\"\"".to_string()));
    // The rest of the request is there as usual.
    assert_eq!(server.post("/both", OCTETS, BINARY), (200, "\"fffe0001 POST\"".to_string()));
    assert_eq!(server.end(4), "saw /raw\nsaw /raw\nsaw /raw\nsaw /both\n");
}
