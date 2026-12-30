//! `web_serve` against clients that are slow, silent or many. What one of them does must not reach the others.
use super::ecosystem::{serve, ws_connect, ws_read_server_frame, ws_write_client_frame};
use super::{project, TempDir};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Child;
use std::time::{Duration, Instant};

const APP: &str = "\
needs listen
@get(\"/health\") fn health() -> {ok: Bool} { {ok: true} }
@get(\"/big\") fn big() -> Str { \"x\".repeat(8000000) }
@get(\"/huge\") fn huge() -> Str { \"x\".repeat(80000000) }
@ws(\"/room\") fn room(ws: WebSocket) {
  ws.join(\"r\")
  ws.send(\"in\")
  while let Some(message) = ws.recv() { ws.broadcast(\"r\", message); }
}
@ws(\"/pour\") fn pour(ws: WebSocket) {
  let piece = \"y\".repeat(65536)
  for _ in 0..200 { ws.send(piece); }
  ws.close()
}
@ws(\"/farewell\") fn farewell(ws: WebSocket) {
  ws.join(\"f\")
  ws.broadcast(\"f\", \"z\".repeat(16000000))
  ws.close()
}
web_serve(\"127.0.0.1:0\")
";

struct Server {
    child: Child,
    port: u16,
    _dir: TempDir,
}

impl Server {
    fn new() -> Server {
        let dir = project();
        let (child, port) = serve(dir.path(), APP);
        Server { child, port, _dir: dir }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream.set_write_timeout(Some(Duration::from_secs(20))).unwrap();
        stream
    }

    /// The server answers somebody else within this time.
    fn answers(&self, within: Duration) {
        let begun = Instant::now();
        let mut stream = self.connect();
        stream.set_read_timeout(Some(within)).unwrap();
        stream.write_all(b"GET /health HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
        let mut all = String::new();
        stream.read_to_string(&mut all).unwrap_or_else(|error| panic!("no answer after {:?}: {error}", begun.elapsed()));
        assert!(all.ends_with("{\"ok\":true}"), "{all}");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The status line and the body of the next answer on a connection that stays open.
fn answer(reader: &mut BufReader<TcpStream>) -> (String, Vec<u8>) {
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (status.trim_end().to_string(), body)
}

#[test]
fn one_who_does_not_read_holds_up_nobody() {
    let server = Server::new();
    let mut deaf = server.connect();
    deaf.write_all(b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n".repeat(3).as_slice()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    server.answers(Duration::from_secs(5));
    // And when it reads after all, everything is there, one answer after the other.
    let mut reader = BufReader::new(deaf);
    for _ in 0..3 {
        let (status, body) = answer(&mut reader);
        assert_eq!((status.as_str(), body.len()), ("HTTP/1.1 200 OK", 8_000_002));
    }
}

#[test]
fn a_request_that_never_ends_is_cut() {
    let server = Server::new();
    let mut slow = server.connect();
    slow.write_all(b"GET /health HTTP/1.1\r\nHost: a\r\nX-Slow: ").unwrap();
    slow.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let begun = Instant::now();
    let mut got = Vec::new();
    // One byte every half second, well inside of the time that silence may take. It stops shortly before the 30 s are over: a byte that
    // meets the closed connection resets it, and the reset can throw the 408 away before it is read.
    loop {
        if begun.elapsed() < Duration::from_secs(28) {
            let _ = slow.write_all(b"a");
        }
        let mut buffer = [0; 1024];
        match slow.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buffer[..n]),
            Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        assert!(begun.elapsed() < Duration::from_secs(50), "still open after {:?}", begun.elapsed());
    }
    let got = String::from_utf8_lossy(&got);
    assert!(got.starts_with("HTTP/1.1 408 "), "{got:?}");
}

/// This process needs a file descriptor for each connection. Where the system gives fewer, this is not tried.
#[cfg(target_os = "linux")]
#[test]
fn many_silent_connections_lock_nobody_out() {
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let files = limits.lines().find_map(|line| line.strip_prefix("Max open files")).unwrap();
    if files.split_whitespace().next().unwrap().parse::<u64>().unwrap_or(u64::MAX) < 2000 {
        eprintln!("not tried: the limit of open files is under 2000");
        return;
    }
    let server = Server::new();
    let silent: Vec<TcpStream> = (0..1100).map(|_| server.connect()).collect();
    for _ in 0..3 {
        server.answers(Duration::from_secs(2));
    }
    drop(silent);
}

#[test]
fn a_member_of_a_room_that_does_not_read_is_let_go() {
    let server = Server::new();
    let mut deaf = ws_connect(server.port, "/room", "dGhlIHNhbXBsZSBub25jZQ==");
    assert_eq!(ws_read_server_frame(&mut deaf), (1, b"in".to_vec()));
    let mut talker = ws_connect(server.port, "/room", "dGhlIHNhbXBsZSBub25jZQ==");
    talker.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(ws_read_server_frame(&mut talker), (1, b"in".to_vec()));
    let message = vec![b'm'; 60_000];
    for _ in 0..500 {
        ws_write_client_frame(&mut talker, 1, &message, [1, 2, 3, 4]);
        assert_eq!(ws_read_server_frame(&mut talker), (1, message.clone()));
    }
    server.answers(Duration::from_secs(5));
}

#[test]
fn who_reads_gets_all_that_a_socket_pours_out() {
    let server = Server::new();
    let mut ws = ws_connect(server.port, "/pour", "dGhlIHNhbXBsZSBub25jZQ==");
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..200 {
        let (opcode, data) = ws_read_server_frame(&mut ws);
        assert_eq!((opcode, data.len()), (1, 65536));
    }
    assert_eq!(ws_read_server_frame(&mut ws), (8, vec![3, 232]));
    server.answers(Duration::from_secs(5));
}

#[test]
fn what_was_sent_before_a_close_still_arrives() {
    let server = Server::new();
    let mut ws = ws_connect(server.port, "/farewell", "dGhlIHNhbXBsZSBub25jZQ==");
    std::thread::sleep(Duration::from_millis(500));
    let (opcode, data) = ws_read_server_frame(&mut ws);
    assert_eq!((opcode, data.len()), (1, 16_000_000));
    assert_eq!(ws_read_server_frame(&mut ws), (8, vec![3, 232]));
}

/// What may wait for slow connections has a limit, but one answer that is larger than that still arrives.
#[test]
fn an_answer_larger_than_the_backlog_arrives() {
    let server = Server::new();
    let mut stream = server.connect();
    stream.write_all(b"GET /huge HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let (status, body) = answer(&mut BufReader::new(stream));
    assert_eq!((status.as_str(), body.len()), ("HTTP/1.1 200 OK", 80_000_002));
}

/// 24 times 16 MB that nobody reads must not all be kept.
#[test]
fn what_waits_for_deaf_websockets_has_a_limit() {
    let server = Server::new();
    let deaf: Vec<TcpStream> = (0..24).map(|_| ws_connect(server.port, "/farewell", "dGhlIHNhbXBsZSBub25jZQ==")).collect();
    std::thread::sleep(Duration::from_millis(1000));
    let whole = deaf
        .into_iter()
        .filter(|ws| {
            let mut ws = ws;
            let mut got = 0;
            let mut buffer = vec![0; 1 << 16];
            while let Ok(n @ 1..) = ws.read(&mut buffer) {
                got += n;
                if got >= 16_000_000 {
                    break;
                }
            }
            got >= 16_000_000
        })
        .count();
    assert!((1..24).contains(&whole), "{whole} of 24 got everything");
}
