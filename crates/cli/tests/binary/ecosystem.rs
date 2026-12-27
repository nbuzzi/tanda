//! End-to-end tests for `import`, `@annotations`, live `web_serve`, `service_run`, and every file in `examples/`.
use super::{command, project, put, tanda};
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

fn repo_root() -> &'static Path {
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
fn every_example_checks_cleanly() {
    let examples = repo_root().join("examples");
    let mut count = 0;
    for entry in std::fs::read_dir(&examples).expect("examples dir") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("tanda") {
            continue;
        }
        let dir = project();
        let out = tanda(dir.path(), &["check", path.to_str().unwrap()]);
        assert_eq!((out.code, out.err.as_str()), (0, ""), "{}", path.display());
        count += 1;
    }
    assert!(count >= 5, "expected at least 5 examples, found {count}");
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
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"id": "42", "name": "user-42"}));

    let (status, body) = http_request(port, "POST", "/api/users", r#"{"name":"Ada"}"#);
    assert_eq!(status, 201);
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"created": true, "user": {"name": "Ada"}}));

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
    assert_eq!(serde_json::from_str::<Json>(&body).unwrap(), json!({"error": "kaboom"}));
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
