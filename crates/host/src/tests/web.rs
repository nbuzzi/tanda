//! HTTP against a small server in the test.
use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

/// Answers each request with what `answer` makes of its first line, headers and body.
fn serve(answer: impl Fn(&str, &str, &str) -> String + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream: TcpStream = stream.unwrap();
            let mut seen = vec![];
            let mut buf = [0; 4096];
            let (head, length) = loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).into_owned();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text.to_lowercase().split("content-length: ").nth(1).and_then(|t| t.lines().next()?.parse::<usize>().ok());
                    break (end + 4, length.unwrap_or(0));
                }
                if n == 0 {
                    break (0, 0);
                }
            };
            while seen.len() < head + length {
                let n = stream.read(&mut buf).unwrap();
                seen.extend_from_slice(&buf[..n]);
            }
            let text = String::from_utf8_lossy(&seen).into_owned();
            let reply = answer(text.lines().next().unwrap_or(""), &text[..head], &text[head..]);
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    port
}

fn reply(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{headers}\r\n{body}", body.len())
}

fn post(p: &Project, url: &str, body: &str, headers: &[(&str, &str)]) -> Result<Value, Error> {
    let map = headers.iter().map(|(k, v)| (tanda_core::value::Key(Value::str(k)), Value::str(v))).collect();
    p.host.call("post", &[Value::str(url), Value::str(body), Value::Map(Arc::new(map))], &[])
}

#[test]
fn get_and_post() {
    let port = serve(|line, head, body| match line.split(' ').nth(1).unwrap_or("") {
        "/ok" => reply("200 OK", "X-One: 1\r\nX-One: 2\r\n", "hola ñ"),
        "/echo" => reply("201 Created", "", &format!("{line}|{}|{body}", head.to_lowercase())),
        "/latin" => "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n\u{80}".into(),
        "/gone" => reply("404 Not Found", "", "{\"message\":\"no such thing\"}"),
        "/large" => reply("200 OK", "", &"x".repeat(2000)),
        _ => reply("500 Error", "", ""),
    });
    let p = Project::with(&[], |o| {
        o.net = Allow::These(vec!["127.0.0.1".into()]);
        o.file_bytes = 1000;
    });
    let url = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let resp = p.ok("get", &[&url("/ok")]);
    assert_eq!((field(&resp, "status"), string(field(&resp, "body"))), (&Value::Int(200), "hola ñ".into()));
    let Value::Map(headers) = field(&resp, "headers") else { panic!() };
    assert_eq!(headers[&tanda_core::value::Key(Value::str("x-one"))], Value::str("1, 2"));
    let resp = post(&p, &url("/echo"), "{\"a\":\"ñ\"}", &[("Authorization", "Bearer k"), ("Content-Type", "application/json")]).unwrap();
    let body = string(field(&resp, "body"));
    assert!(body.starts_with("POST /echo HTTP/1.1|") && body.ends_with("|{\"a\":\"ñ\"}"), "{body}");
    assert!(
        body.contains("authorization: bearer k\r\n")
            && body.contains("content-type: application/json\r\n")
            && body.contains("user-agent: tanda/"),
        "{body}"
    );
    p.fails("R013", "status 404: {\"message\":\"no such thing\"}", "get", &[&url("/gone")]);
    p.fails("R009", "larger than", "get", &[&url("/large")]);
    p.fails("R011", "localhost", "get", &[&format!("http://localhost:{port}/ok")]);
    p.fails("R013", "not http or https", "get", &["file:///etc/passwd"]);
    assert_eq!(post(&p, &url("/ok"), "", &[("Host", "evil.com")]).unwrap_err().code, "R013");
    assert_eq!(post(&p, &url("/ok"), "", &[("X", "a\r\nY: b")]).unwrap_err().code, "R013");
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    p.fails("R013", "GET http://127.0.0.1", "get", &[&format!("http://127.0.0.1:{closed}/")]);
}

#[test]
fn redirections_stay_where_they_may_go() {
    let other = serve(|line, head, body| reply("200 OK", "", &format!("{line}|{}|{body}", head.to_lowercase())));
    let port = serve(move |line, _, _| {
        let to = match line.split(' ').nth(1).unwrap_or("") {
            "/near" => "/far".to_string(),
            "/far" => format!("http://127.0.0.1:{other}/end"),
            "/evil" => format!("http://localhost:{other}/end"),
            "/file" => "file:///etc/passwd".into(),
            _ => "/round".into(),
        };
        let status = if line.starts_with("POST /far") { "307 Temporary Redirect" } else { "302 Found" };
        reply(status, &format!("Location: {to}\r\n"), "")
    });
    let p = Project::with(&[], |o| o.net = Allow::These(vec!["127.0.0.1".into()]));
    let url = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let body = |v: Value| string(field(&v, "body"));
    assert!(body(p.ok("get", &[&url("/near")])).starts_with("GET /end"));
    let sent = body(post(&p, &url("/far"), "data", &[("Authorization", "key"), ("Content-Type", "text/csv")]).unwrap());
    assert!(sent.starts_with("POST /end") && sent.ends_with("|data") && sent.contains("text/csv"), "{sent}");
    assert!(!sent.contains("authorization"), "another host does not get the key: {sent}");
    let sent = body(post(&p, &url("/near"), "data", &[]).unwrap());
    assert!(sent.starts_with("GET /end") && sent.ends_with('|'), "{sent}");
    p.fails("R011", "localhost", "get", &[&url("/evil")]);
    p.fails("R013", "not http", "get", &[&url("/file")]);
    p.fails("R013", "redirections", "get", &[&url("/round")]);
}

#[test]
fn a_silent_server_does_not_hold_the_program() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let p = Project::with(&[], |o| o.seconds = 1);
    let start = Instant::now();
    p.fails("R013", "time", "get", &[&format!("http://127.0.0.1:{port}/")]);
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn a_plan_does_not_send_anything() {
    let p = Project::with(&[], |o| o.plan = true);
    assert!(post(&p, "http://127.0.0.1:1/", "", &[]).unwrap_err().msg.contains("only a plan"));
}

/// Needs the internet: cargo test -p tanda-host -- --ignored
#[test]
#[ignore]
fn https() {
    let p = Project::new(&[]);
    let resp = p.ok("get", &["https://example.com/"]);
    assert!(string(field(&resp, "body")).contains("Example Domain"));
    p.fails("R013", "certificate", "get", &["https://self-signed.badssl.com/"]);
}
