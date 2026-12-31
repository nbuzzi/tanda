//! End-to-end tests for `import`, `@annotations`, live `web_serve`, `service_run`, and every file in `examples/`.
use super::{command, project, put, tanda};
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

pub fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap()
}

fn http_request(port: u16, method: &str, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to tanda web_serve");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = if body.is_empty() {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
    } else {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").expect("valid HTTP response");
    let status: u16 = head.lines().next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, body.to_string())
}

#[test]
fn the_tests_of_the_uploads_example_pass() {
    let out = tanda(repo_root(), &["test", "examples/uploads/app.tanda"]);
    assert_eq!(out.code, 0, "{}{}", out.out, out.err);
}

#[test]
fn every_example_checks_cleanly() {
    let mut count = 0;
    for folder in ["examples", "examples/games", "examples/tickets", "examples/shop", "examples/uploads"] {
        for entry in std::fs::read_dir(repo_root().join(folder)).expect("examples dir") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("tanda") {
                continue;
            }
            let dir = project();
            let out = tanda(dir.path(), &["check", "--root", repo_root().to_str().unwrap(), path.to_str().unwrap()]);
            assert_eq!((out.code, out.err.as_str()), (0, ""), "{}", path.display());
            count += 1;
        }
    }
    assert!(count >= 5, "expected at least 5 examples, found {count}");
}

#[test]
fn the_tickets_pass_their_tests() {
    let out = tanda(repo_root(), &["test", "examples/tickets/app.tanda", "examples/tickets/store.tanda", "examples/tickets/models.tanda"]);
    assert_eq!((out.out.as_str(), out.err.as_str()), ("10 passed, 0 failed\n", ""));
}

#[test]
fn the_shop_passes_its_tests() {
    let out = tanda(repo_root(), &["test", "examples/shop/app.tanda", "examples/shop/models.tanda"]);
    assert_eq!((out.out.as_str(), out.err.as_str()), ("5 passed, 0 failed\n", ""));
}

/// The rules of the games have tests of their own. In a test a window has no screen, and nothing is heard.
#[test]
fn the_games_pass_their_tests() {
    for name in ["meteors", "lanterns", "snow_road", "island_flight", "moon_garden", "star_run"] {
        let path = repo_root().join(format!("examples/games/{name}.tanda"));
        let dir = project();
        let out = tanda(dir.path(), &["test", "--allow-window", "--allow-sound", path.to_str().unwrap()]);
        assert!(out.code == 0 && out.out.contains(" passed, 0 failed"), "{name}: {} {}", out.out, out.err);
    }
}

#[test]
fn live_rest_api_example() {
    let example = repo_root().join("examples/rest_api.tanda");
    let dir = project();
    let mut child = command(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", example.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().expect("listening line").expect("read listening line");
    let port: u16 = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();

    let (status, body) = http_request(port, "GET", "/api/health", "");
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"ok": true, "service": "tanda-rest-example"}));

    let (status, body) = http_request(port, "GET", "/api/users/42", "");
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"id": 42, "name": "user-42"}));

    let (status, body) = http_request(port, "GET", "/api/users?page=2", "");
    assert_eq!((status, serde_json::from_str::<Json>(&body).unwrap()[0]["id"].clone()), (200, json!(4)));

    let (status, _) = http_request(port, "POST", "/api/users", r#"{"name":"Ada"}"#);
    assert_eq!(status, 401);
    let (status, _, body) = http_request_full(port, "POST", "/api/users", r#"{"name":"Ada"}"#, "Authorization: Bearer demo\r\n");
    assert_eq!(status, 201);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"id": 1, "name": "Ada"}));

    let (status, _) = http_request(port, "GET", "/missing", "");
    assert_eq!(status, 404);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn rest_server_isolates_handler_errors_and_rolls_back_writes() {
    let dir = project();
    let code = "\
needs listen, write
import web;

@get(\"/boom\")
fn boom() -> HttpResponse {
  write(\"should_not_exist.txt\", \"bad\");
  fail(\"kaboom\");
}

@get(\"/ok\")
fn ok() -> HttpResponse {
  http_json(200, {alive: true})
}

web_serve(\"127.0.0.1:0\")
";
    put(dir.path(), "srv.tanda", code);
    let mut child = command(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", "srv.tanda"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().unwrap().unwrap();
    let port: u16 = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();

    let (status, body) = http_request(port, "GET", "/boom", "");
    assert_eq!(status, 500);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"error": "internal error"}));
    assert!(!dir.path().join("should_not_exist.txt").exists(), "failed request must roll back pending writes");

    let (status, body) = http_request(port, "GET", "/ok", "");
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"alive": true}));

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn live_sockets_tcp_example() {
    let example = repo_root().join("examples/sockets_tcp.tanda");
    let dir = project();
    let out = tanda(dir.path(), &["--allow-listen=0", "--allow-net=127.0.0.1", example.to_str().unwrap()]);
    assert_eq!((out.code, out.err.as_str()), (0, ""));
    let v: Json = serde_json::from_str(&out.out).unwrap();
    assert!(v["port"].as_u64().unwrap() > 0);
    assert_eq!(v["received"], "ping");
    assert_eq!(v["reply"], "echo:ping");
}

#[test]
fn live_windows_service_example_console_fallback() {
    let example = repo_root().join("examples/windows_service.tanda");
    let dir = project();
    let out = tanda(dir.path(), &[example.to_str().unwrap()]);
    assert_eq!((out.code, out.err.as_str()), (0, ""));
    assert_eq!(out.out, "service tick\nservice stopped cleanly\n");
}

pub(super) fn http_request_full(
    port: u16,
    method: &str,
    path: &str,
    body: &str,
    extra_headers: &str,
) -> (u16, Vec<(String, String)>, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to tanda web_serve");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = if body.is_empty() {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra_headers}Connection: close\r\n\r\n")
    } else {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
            body.len()
        )
    };
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").expect("valid HTTP response");
    let mut lines = head.lines();
    let status: u16 = lines.next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    let headers = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))).collect();
    (status, headers, body.to_string())
}

pub fn header_val<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

pub fn ws_write_client_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8], mask: [u8; 4]) {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | opcode);
    match payload.len() {
        n @ 0..=125 => frame.push(0x80 | n as u8),
        n @ 126..=65535 => {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream.write_all(&frame).unwrap();
}

pub fn ws_read_server_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).unwrap();
    assert_eq!(head[1] & 0x80, 0, "server frame must not be masked");
    let opcode = head[0] & 0x0f;
    let len = match head[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            stream.read_exact(&mut b).unwrap();
            u16::from_be_bytes(b) as usize
        }
        127 => {
            let mut b = [0u8; 8];
            stream.read_exact(&mut b).unwrap();
            u64::from_be_bytes(b) as usize
        }
        n => n as usize,
    };
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).unwrap();
    (opcode, payload)
}

#[test]
fn live_web_fullstack_http_cors_query_and_websocket() {
    let example = repo_root().join("examples/web_fullstack.tanda");
    let dir = project();
    let mut child = command(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", example.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().expect("listening line").expect("read listening line");
    let port: u16 = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();

    // GET / -> HTML
    let (status, headers, body) = http_request_full(port, "GET", "/", "", "");
    assert_eq!(status, 200);
    assert_eq!(header_val(&headers, "content-type"), Some("text/html; charset=utf-8"));
    assert!(body.contains("/api/messages") && body.contains("/ws"), "{body}");

    // GET /api/messages?limit=3&tag=hello%20world -> JSON + decoded query + CORS
    let (status, headers, body) =
        http_request_full(port, "GET", "/api/messages?limit=3&tag=hello%20world", "", "Origin: https://example.com\r\n");
    assert_eq!(status, 200);
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    assert_eq!(
        serde_json::from_str::<Json>(&body).unwrap(),
        json!({"limit": 3, "tag": "hello world", "messages": ["welcome", "typed", "atomic"]})
    );

    // OPTIONS preflight
    let (status, headers, _) =
        http_request_full(port, "OPTIONS", "/api/messages", "", "Origin: https://example.com\r\nAccess-Control-Request-Method: POST\r\n");
    assert_eq!(status, 204);
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    assert!(header_val(&headers, "access-control-allow-methods").unwrap().contains("POST"));
    assert!(header_val(&headers, "allow").unwrap().contains("OPTIONS"));

    // POST /api/messages valid + invalid
    let (status, headers, body) = http_request_full(port, "POST", "/api/messages", r#"{"text":"hi"}"#, "Origin: https://example.com\r\n");
    assert_eq!(status, 201);
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"created": true, "text": "hi"}));

    let (status, _, _) = http_request_full(port, "POST", "/api/messages", r#"{"text":""}"#, "");
    assert_eq!(status, 400);

    // Non-upgrade GET /ws -> 426 Upgrade Required
    let (status, headers, _) = http_request_full(port, "GET", "/ws", "", "");
    assert_eq!(status, 426);
    assert_eq!(header_val(&headers, "upgrade"), Some("websocket"));

    // Live RFC 6455 WebSocket handshake + masked text + ping/pong + close
    let mut ws = TcpStream::connect(("127.0.0.1", port)).unwrap();
    ws.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    ws.write_all(req.as_bytes()).unwrap();
    let mut resp = Vec::new();
    let mut byte = [0u8; 1];
    while !resp.ends_with(b"\r\n\r\n") {
        ws.read_exact(&mut byte).unwrap();
        resp.push(byte[0]);
    }
    let head = String::from_utf8(resp).unwrap();
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    assert!(head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"), "{head}");

    // Send masked text frame
    ws_write_client_frame(&mut ws, 0x1, b"hola ws", [0x37, 0xfa, 0x21, 0x3d]);
    let (op, payload) = ws_read_server_frame(&mut ws);
    assert_eq!(op, 0x1);
    assert_eq!(String::from_utf8(payload).unwrap(), "echo: hola ws");

    // Send masked Ping frame -> expect Pong with identical payload
    ws_write_client_frame(&mut ws, 0x9, b"ping-1", [0x11, 0x22, 0x33, 0x44]);
    let (op, payload) = ws_read_server_frame(&mut ws);
    assert_eq!(op, 0xA);
    assert_eq!(payload, b"ping-1");

    // Send masked Close frame (1000) -> expect Close echo (1000)
    ws_write_client_frame(&mut ws, 0x8, &1000u16.to_be_bytes(), [0xaa, 0xbb, 0xcc, 0xdd]);
    let (op, payload) = ws_read_server_frame(&mut ws);
    assert_eq!(op, 0x8);
    assert_eq!(payload, 1000u16.to_be_bytes());

    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn live_windows_dll_example() {
    let example = repo_root().join("examples/windows_dll.tanda");
    let dir = project();
    let out = tanda(dir.path(), &["--allow-lib=kernel32", "--allow-lib=user32", example.to_str().unwrap()]);
    assert_eq!((out.code, out.err.as_str()), (0, ""));
    let v: Json = serde_json::from_str(&out.out).unwrap();
    assert!(v["pid"].as_u64().unwrap() > 0);
    assert!(v["screen_w"].as_i64().unwrap() > 0);
    assert!(v["screen_h"].as_i64().unwrap() > 0);
}

#[test]
fn live_web_ssr_app_example() {
    let example = repo_root().join("examples/web_ssr_app.tanda");
    let dir = project();
    let mut child = command(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", example.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().expect("listening line").expect("read listening line");
    let port: u16 = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();

    let (status, html) = http_request(port, "GET", "/", "");
    assert_eq!(status, 200);
    assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
    assert!(html.contains("Tanda SSR Studio"), "{html}");
    assert!(html.contains("data-tanda-action=\"/actions/inc\""), "{html}");
    assert!(html.contains("<span id=\"counter-value\" class=\"count\">0</span>"), "{html}");

    let (status, frag) = http_request(port, "POST", "/actions/inc", "{}");
    assert_eq!(status, 200);
    assert!(!frag.starts_with("<!DOCTYPE html>"), "action must return HTML fragment");
    assert!(frag.contains("<span id=\"counter-value\" class=\"count\">1</span>"), "{frag}");

    let (status, todo_frag) = http_request(port, "POST", "/actions/add", r#"{"title":"<script>xss</script>"}"#);
    assert_eq!(status, 200);
    assert!(todo_frag.contains("&lt;script&gt;xss&lt;/script&gt;"), "{todo_frag}");
    assert!(!todo_frag.contains("<script>xss</script>"), "must escape XSS");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn wasm_bundle_command_checks_and_emits_files() {
    let example = repo_root().join("examples/wasm_counter.tanda");
    let dir = project();
    let fake_wasm = dir.path().join("fake.wasm");
    std::fs::write(&fake_wasm, b"\0asm\x01\0\0\0").unwrap();
    let out_dir = dir.path().join("dist");

    let out =
        tanda(dir.path(), &["wasm", example.to_str().unwrap(), "-o", out_dir.to_str().unwrap(), "--runtime", fake_wasm.to_str().unwrap()]);
    assert_eq!((out.code, out.err.as_str()), (0, ""));
    for name in ["app.tanda", "tanda.wasm", "tanda-browser.js", "index.html"] {
        assert!(out_dir.join(name).is_file(), "missing {name}");
    }

    put(dir.path(), "bad.tanda", "let x: Int = \"oops\";");
    let bad_out = tanda(
        dir.path(),
        &["wasm", "bad.tanda", "-o", dir.path().join("bad-dist").to_str().unwrap(), "--runtime", fake_wasm.to_str().unwrap()],
    );
    assert_eq!(bad_out.code, 2);
    assert!(bad_out.err.contains("C023"), "{}", bad_out.err);
    assert!(!dir.path().join("bad-dist").exists());
}

pub(super) fn ws_connect(port: u16, path: &str, key: &str) -> TcpStream {
    let mut ws = TcpStream::connect(("127.0.0.1", port)).unwrap();
    ws.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    ws.write_all(req.as_bytes()).unwrap();
    let mut resp = Vec::new();
    let mut byte = [0u8; 1];
    while !resp.ends_with(b"\r\n\r\n") {
        ws.read_exact(&mut byte).unwrap();
        resp.push(byte[0]);
    }
    let head = String::from_utf8(resp).unwrap();
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    ws
}

#[test]
fn live_ws_chat_rooms_two_clients_concurrent_and_isolated() {
    let example = repo_root().join("examples/ws_chat_rooms.tanda");
    let dir = project();
    let mut child = command(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "0", example.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().expect("listening line").expect("read listening line");
    let port: u16 = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();

    // Connect two concurrent WebSocket clients.
    let mut a = ws_connect(port, "/chat", "dGhlIHNhbXBsZSBub25jZQ==");
    let mut b = ws_connect(port, "/chat", "x3JJHMbDL1EzLkh9GBhXDw==");

    // HTTP routes remain responsive while both WebSocket clients stay connected.
    let (status, body) = http_request(port, "GET", "/health", "");
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"ok": true}));

    // Client A joins "alpha", Client B joins "beta".
    ws_write_client_frame(&mut a, 0x1, b"join alpha", [1, 2, 3, 4]);
    let (op, payload) = ws_read_server_frame(&mut a);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "joined:alpha"));

    ws_write_client_frame(&mut b, 0x1, b"join beta", [5, 6, 7, 8]);
    let (op, payload) = ws_read_server_frame(&mut b);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "joined:beta"));

    // Broadcast to "alpha": A receives it, B (only in "beta") does not.
    ws_write_client_frame(&mut a, 0x1, b"say alpha only-alpha", [9, 10, 11, 12]);
    let (op, payload) = ws_read_server_frame(&mut a);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "[alpha] only-alpha"));

    // Ping/Pong barrier on B guarantees no stray "alpha" broadcast arrived on B.
    ws_write_client_frame(&mut b, 0x9, b"iso-1", [13, 14, 15, 16]);
    let (op, payload) = ws_read_server_frame(&mut b);
    assert_eq!((op, payload.as_slice()), (0xA, b"iso-1".as_slice()));

    // Client B joins "alpha" too and broadcasts: both A and B receive the message.
    ws_write_client_frame(&mut b, 0x1, b"join alpha", [17, 18, 19, 20]);
    let (op, payload) = ws_read_server_frame(&mut b);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "joined:alpha"));

    ws_write_client_frame(&mut b, 0x1, b"say alpha hello-both", [21, 22, 23, 24]);
    let (op_a, payload_a) = ws_read_server_frame(&mut a);
    let (op_b, payload_b) = ws_read_server_frame(&mut b);
    assert_eq!((op_a, String::from_utf8(payload_a).unwrap().as_str()), (0x1, "[alpha] hello-both"));
    assert_eq!((op_b, String::from_utf8(payload_b).unwrap().as_str()), (0x1, "[alpha] hello-both"));

    // Client A leaves "alpha": subsequent broadcasts reach B only.
    ws_write_client_frame(&mut a, 0x1, b"leave alpha", [25, 26, 27, 28]);
    let (op, payload) = ws_read_server_frame(&mut a);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "left:alpha"));

    ws_write_client_frame(&mut b, 0x1, b"say alpha after-leave", [29, 30, 31, 32]);
    let (op, payload) = ws_read_server_frame(&mut b);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "[alpha] after-leave"));

    // Ping/Pong barrier on A guarantees "after-leave" did not arrive on A.
    ws_write_client_frame(&mut a, 0x9, b"left-1", [33, 34, 35, 36]);
    let (op, payload) = ws_read_server_frame(&mut a);
    assert_eq!((op, payload.as_slice()), (0xA, b"left-1".as_slice()));

    // Disconnect Client A cleanly; Client B remains live and can still broadcast.
    ws_write_client_frame(&mut a, 0x8, &1000u16.to_be_bytes(), [37, 38, 39, 40]);
    let (op, payload) = ws_read_server_frame(&mut a);
    assert_eq!((op, payload.as_slice()), (0x8, &1000u16.to_be_bytes()[..]));
    drop(a);

    ws_write_client_frame(&mut b, 0x1, b"say alpha still-alive", [41, 42, 43, 44]);
    let (op, payload) = ws_read_server_frame(&mut b);
    assert_eq!((op, String::from_utf8(payload).unwrap().as_str()), (0x1, "[alpha] still-alive"));

    ws_write_client_frame(&mut b, 0x8, &1000u16.to_be_bytes(), [45, 46, 47, 48]);
    let (op, payload) = ws_read_server_frame(&mut b);
    assert_eq!((op, payload.as_slice()), (0x8, &1000u16.to_be_bytes()[..]));

    let _ = child.kill();
    let _ = child.wait();
}

/// Starts a server from this text and gives its port.
pub fn serve(dir: &Path, code: &str) -> (std::process::Child, u16) {
    put(dir, "srv.tanda", code);
    let mut child = command(dir, &["--allow-listen=127.0.0.1:0", "--seconds", "0", "srv.tanda"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let line = BufReader::new(child.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    let port = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
    (child, port)
}

/// Sends a body of any kind, with these headers.
pub fn sent(port: u16, method: &str, path: &str, headers: &str, body: &str) -> (u16, Vec<(String, String)>, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
    .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    let headers = head.lines().filter_map(|l| l.split_once(": ").map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))).collect();
    (status, headers, body.to_string())
}

#[test]
fn handlers_take_and_give_values_with_types() {
    let dir = project();
    let code = "\
needs listen
struct Order { id: Int, customer: Str }
struct NewOrder { customer: Str, cents: Option<Int>, gift: Bool }
fn signed_in(req: HttpRequest) -> Option<HttpResponse> {
  if req.headers.get(\"authorization\") == Some(\"Bearer demo\") { None } else { Some(http_json(401, {error: \"sign in first\"})) }
}
@get(\"/orders\") fn list(customer: Option<Str>, page: Int = 1) -> [Order] { [{id: page, customer: customer.or(\"all\")}] }
@get(\"/orders/:id\") fn one(id: Int) -> Option<Order> { if id == 1 { Some({id, customer: \"Ana\"}) } else { None } }
@post(\"/orders\") @status(201) @guard(\"signed_in\") fn add(new: NewOrder) -> NewOrder { new }
@delete(\"/orders/:id\") @guard(\"signed_in\") fn drop(id: Int) { }
@get(\"/ratio\") fn ratio(of: Float, exact: Bool) -> Float { if exact { of } else { 0.0 } }
web_serve(\"127.0.0.1:0\")
";
    let (mut child, port) = serve(dir.path(), code);
    let (json, form, key) =
        ("Content-Type: application/json\r\n", "Content-Type: application/x-www-form-urlencoded\r\n", "Authorization: Bearer demo\r\n");
    let ask = |method: &str, path: &str, headers: &str, body: &str| {
        let (status, _, body) = sent(port, method, path, headers, body);
        (status, body)
    };
    let is = |got: (u16, String), status: u16, body: &str| assert_eq!((got.0, got.1.as_str()), (status, body));

    is(ask("GET", "/orders", "", ""), 200, r#"[{"id":1,"customer":"all"}]"#);
    is(ask("GET", "/orders?page=3&customer=a%26b", "", ""), 200, r#"[{"id":3,"customer":"a&b"}]"#);
    is(ask("GET", "/orders?page=x", "", ""), 400, r#"{"error":"page: \"x\" is not a whole number"}"#);
    is(ask("GET", "/orders/1", "", ""), 200, r#"{"id":1,"customer":"Ana"}"#);
    is(ask("GET", "/orders/2", "", ""), 404, r#"{"error":"not found"}"#);
    is(ask("GET", "/orders/x", "", ""), 400, r#"{"error":"id: \"x\" is not a whole number"}"#);
    is(ask("GET", "/ratio?of=0.5&exact=true", "", ""), 200, "0.5");
    is(ask("GET", "/ratio?of=0.5", "", ""), 400, r#"{"error":"exact: the address has to say it, as in ?exact=value"}"#);

    // The guard comes before the body is read.
    is(ask("POST", "/orders", json, "not json"), 401, r#"{"error":"sign in first"}"#);
    let post = |kind: &str, body: &str| ask("POST", "/orders", &format!("{key}{kind}"), body);
    is(post(json, r#"{"customer":"Ana","cents":5,"gift":true}"#), 201, r#"{"customer":"Ana","cents":5,"gift":true}"#);
    is(post(json, r#"{"customer":"Ana","cents":"5","gift":true}"#), 400, r#"{"error":"cents: expected Int, found \"5\""}"#);
    is(post(json, ""), 400, r#"{"error":"the body is empty, and has to be JSON"}"#);
    is(post(form, "customer=caf%C3%A9+%26+t%C3%A9&cents=5&gift=on"), 201, r#"{"customer":"café & té","cents":5,"gift":true}"#);
    is(post(form, "customer=Ana&cents="), 201, r#"{"customer":"Ana","cents":null,"gift":false}"#);
    is(post(form, "customer=Ana&cents=five"), 400, r#"{"error":"cents: \"five\" is not a whole number"}"#);
    is(post(form, "cents=5"), 400, r#"{"error":"customer: it is missing"}"#);
    assert_eq!(post("Content-Type: text/plain\r\n", "{}").0, 415);
    is(ask("DELETE", "/orders/1", key, ""), 204, "");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn actions_work_without_a_script_and_not_from_other_sites() {
    let dir = project();
    let code = "\
needs listen
struct Added { title: Str, times: Int }
@page(\"/\", \"My <tasks>\") fn home() -> HtmlNode { el(\"form\", {\"on:submit\": \"/add\"}, []) }
@page(\"/own\") fn own() -> HtmlNode { el(\"html\", {\"lang\": \"es\"}, [el(\"body\", {:}, [text(\"hola\")])]) }
@action(\"/add\") fn add(new: Added) -> HtmlNode { text(f\"{new.title} {new.times + 1}\") }
web_serve(\"127.0.0.1:0\")
";
    let (mut child, port) = serve(dir.path(), code);
    let (_, _, home) = sent(port, "GET", "/", "", "");
    assert!(home.contains("<title>My &lt;tasks&gt;</title>") && home.contains(" action=\"/add\" method=\"post\">"), "{home}");
    let (_, _, own) = sent(port, "GET", "/own", "", "");
    assert!(own.starts_with("<!DOCTYPE html><html lang=\"es\"><body>hola<script>") && own.ends_with("</script></body></html>"), "{own}");

    // What the script sends: every value is a text.
    let script = "Content-Type: application/json\r\nX-Tanda-Action: 1\r\nSec-Fetch-Site: same-origin\r\n";
    let (status, _, part) = sent(port, "POST", "/add", script, r#"{"title":"a","times":"3"}"#);
    assert_eq!((status, part.as_str()), (200, "a 4"));

    // What a browser sends by itself: it is led back to the page.
    let form = "Content-Type: application/x-www-form-urlencoded\r\n";
    let to = |headers: &str| {
        let (status, all, _) = sent(port, "POST", "/add", &format!("{form}{headers}"), "title=a&times=3");
        (status, header_val(&all, "location").unwrap_or("").to_string())
    };
    assert_eq!(to(&format!("Referer: http://127.0.0.1:{port}/own?a=1#b\r\n")), (303, "/own?a=1".into()));
    assert_eq!(to(&format!("Referer: http://127.0.0.1:{port}//evil.example/x\r\n")), (303, "/evil.example/x".into()));
    assert_eq!(to("Referer: http://evil.example/x\r\n"), (303, "/".into()));
    assert_eq!(to(&format!("Origin: http://127.0.0.1:{port}\r\n")).0, 303);
    assert_eq!(to("Origin: http://evil.example\r\n").0, 403);
    assert_eq!(to("Origin: null\r\n").0, 403);
    assert_eq!(to("Sec-Fetch-Site: cross-site\r\n").0, 403);
    assert_eq!(to("Sec-Fetch-Site: same-site\r\n").0, 403);
    assert_eq!(to("Origin: null\r\n").0, 403);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn a_file_of_a_folder_is_served_and_nothing_beside_it() {
    let dir = project();
    put(dir.path(), "public/a.txt", "hello\n");
    put(dir.path(), "public/.env", "secret\n");
    put(dir.path(), "outside.txt", "outside\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(".env", dir.path().join("public/env")).unwrap();
    let code = "\
needs listen, read(\"public\")
@get(\"/files/{path...}\") fn file(path: Str) -> HttpResponse { http_file(\"public\", path) }
fn file_instead(req: HttpRequest) -> Option<HttpResponse> { Some(http_file(\"public\", \"a.txt\")) }
@get(\"/guarded\") @guard(\"file_instead\") fn guarded() -> Int { 1 }
web_serve(\"127.0.0.1:0\")
";
    let (mut child, port) = serve(dir.path(), code);
    let get = |path: &str| {
        let (status, _, body) = sent(port, "GET", path, "", "");
        (status, body)
    };
    assert_eq!(get("/files/a.txt"), (200, "hello\n".into()));
    assert_eq!(get("/guarded"), (200, "hello\n".into()), "a guard may answer with a file too");
    for path in ["/files/.env", "/files/env", "/files/..%2foutside.txt", "/files//outside.txt", "/files/missing"] {
        assert_eq!(get(path), (404, "Not Found\n".into()), "{path}");
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The handler waits for its client inside of a transaction, and what comes is a fault: the transaction has to be taken back.
#[test]
fn a_socket_that_dies_inside_of_a_transaction_leaves_the_database_free() {
    let dir = project();
    let code = "\
needs listen
needs write(\"t.db\")
@get(\"/count\") fn count() -> [Int] { sqlite(\"t.db\").query::<Int>(\"select count(*) from t\", ()) }
@ws(\"/tx\") fn tx(ws: WebSocket) {
  sqlite(\"t.db\").transaction(|tx| {
    tx.run(\"insert into t values (1)\")
    ws.send(\"in\")
    ws.recv()
  })
}
sqlite(\"t.db\").run(\"create table if not exists t(x int)\")
web_serve(\"127.0.0.1:0\")
";
    let (mut child, port) = serve(dir.path(), code);
    let mut ws = ws_connect(port, "/tx", "dGhlIHNhbXBsZSBub25jZQ==");
    assert_eq!(ws_read_server_frame(&mut ws), (1, b"in".to_vec()));
    ws_write_client_frame(&mut ws, 2, b"binary", [1, 2, 3, 4]);
    assert_eq!(ws_read_server_frame(&mut ws).0, 8);
    let mut http = TcpStream::connect(("127.0.0.1", port)).unwrap();
    http.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    http.write_all(b"GET /count HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    http.read_to_string(&mut answer).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert!(answer.ends_with("\r\n\r\n[0]"), "{answer}");
}
