//! HTTP against a small server in the test.
use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

/// Answers each request with what `answer` makes of its first line, headers and body.
pub(super) fn serve(answer: impl Fn(&str, &str, &str) -> String + Send + 'static) -> u16 {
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

pub(super) fn reply(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{headers}\r\n{body}", body.len())
}

fn map(headers: &[(&str, &str)]) -> Value {
    Value::Map(Arc::new(headers.iter().map(|(k, v)| (tanda_core::value::Key(Value::str(k)), Value::str(v))).collect()))
}

fn post(p: &Project, url: &str, body: &str, headers: &[(&str, &str)]) -> Result<Value, Error> {
    p.host.call("post", &[Value::str(url), Value::str(body), map(headers)], &[])
}

fn request(p: &Project, method: &str, url: &str, body: &str, headers: &[(&str, &str)]) -> Result<Value, Error> {
    p.host.call("request", &[Value::str(method), Value::str(url), Value::str(body), map(headers)], &[])
}

fn status(resp: &Value) -> i64 {
    let Value::Int(status) = field(resp, "status") else { panic!("{resp:?}") };
    *status
}

fn body(resp: &Value) -> String {
    string(field(resp, "body"))
}

/// Gives every connection to `talk`, each in a thread of its own, when the head of its request is read.
fn raw(talk: impl Fn(&str, &mut TcpStream) -> std::io::Result<()> + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let talk = Arc::new(talk);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, talk) = (stream.unwrap(), talk.clone());
            std::thread::spawn(move || {
                let (mut seen, mut one) = (vec![], [0]);
                while !seen.ends_with(b"\r\n\r\n") && stream.read(&mut one).is_ok_and(|n| n == 1) {
                    seen.push(one[0]);
                }
                let _ = talk(String::from_utf8_lossy(&seen).lines().next().unwrap_or(""), &mut stream);
            });
        }
    });
    port
}

const METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// A port where nobody answers. As long as the first value lives, it is the end of a connection, so that no other test gets it.
fn closed_port() -> ((TcpListener, TcpStream), u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let port = stream.local_addr().unwrap().port();
    ((listener, stream), port)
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
    p.fails("R013", "larger than", "get", &[&url("/large")]);
    p.fails("R011", "localhost", "get", &[&format!("http://localhost:{port}/ok")]);
    p.fails("R013", "not http or https", "get", &["file:///etc/passwd"]);
    assert_eq!(post(&p, &url("/ok"), "", &[("Host", "evil.com")]).unwrap_err().code, "R013");
    assert_eq!(post(&p, &url("/ok"), "", &[("X", "a\r\nY: b")]).unwrap_err().code, "R013");
    let (_taken, closed) = closed_port();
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
    let body = |v: Value| body(&v);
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

/// A proxy that plays all servers itself, and the heads that it read: those of CONNECT, and what came through.
fn proxy() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heads = Arc::new(Mutex::new(vec![]));
    let seen = heads.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            for reply in ["HTTP/1.1 200 OK\r\n\r\n".to_string(), reply("200 OK", "", "through")] {
                let (mut head, mut one) = (vec![], [0]);
                while !head.ends_with(b"\r\n\r\n") && head.len() < 2000 && stream.read(&mut one).is_ok_and(|n| n == 1) {
                    head.push(one[0]);
                    // This is TLS, which it does not speak.
                    if head[0] == 0x16 {
                        break;
                    }
                }
                seen.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
                if head.first().is_none_or(|b| *b == 0x16) || stream.write_all(reply.as_bytes()).is_err() {
                    break;
                }
            }
        }
    });
    (port, heads)
}

/// The project gets these variables, and the ones of the process stay as they are.
fn behind(net: &[&str], set: &[(&str, &str)]) -> Project {
    let p = Project::with(&[], |o| o.net = Allow::These(net.iter().map(|n| n.to_string()).collect()));
    let ways = crate::proxy::Ways::new(|name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()));
    assert!(p.host.ways.set(ways).is_ok());
    p
}

#[test]
fn a_proxy_that_is_not_allowed_gets_nothing() {
    let (port, heads) = proxy();
    let address = format!("http://ana:secret@127.0.0.1:{port}");
    let direct = serve(|_, _, _| reply("302 Found", "Location: http://allowed.invalid/x\r\n", ""));
    for name in ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        for net in [&["allowed.invalid"][..], &["allowed.invalid", "127.0.0.1:1"]] {
            let p = behind(net, &[(name, &address)]);
            for url in ["http://allowed.invalid/", "https://allowed.invalid/"] {
                let want = format!(
                    "cannot reach allowed.invalid through the proxy 127.0.0.1:{port} of {name}: the user has not allowed it; \
                     the option --allow-net=127.0.0.1:{port} allows it"
                );
                for e in [
                    p.call("get", &[url]).unwrap_err(),
                    post(&p, url, "x", &[]).unwrap_err(),
                    request(&p, "PUT", url, "x", &[]).unwrap_err(),
                ] {
                    assert_eq!((e.code, &e.msg), ("R011", &want));
                }
            }
        }
    }
    // The first address is reached without it, and the second one, where that leads, is not.
    let own = format!("127.0.0.1:{direct}");
    let p = behind(&["allowed.invalid", &own], &[("http_proxy", &address), ("no_proxy", "x.com, 127.0.0.1")]);
    let e = p.call("get", &[&format!("http://{own}/")]).unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("leads elsewhere: cannot reach allowed.invalid through the proxy"), "{e}");
    assert!(!e.msg.contains("secret") && !e.msg.contains("ana"), "{e}");
    assert_eq!(*heads.lock().unwrap(), Vec::<String>::new());
}

#[test]
fn a_proxy_that_is_allowed_is_used() {
    let (port, heads) = proxy();
    let (address, own) = (format!("http://ana:secret@127.0.0.1:{port}"), format!("127.0.0.1:{port}"));
    let p = behind(&["allowed.invalid", &own], &[("http_proxy", &address)]);
    assert_eq!(body(&p.ok("get", &["http://allowed.invalid/x"])), "through");
    let seen = std::mem::take(&mut *heads.lock().unwrap());
    assert!(seen.len() == 2 && seen[0].starts_with("CONNECT allowed.invalid:80 ") && seen[1].starts_with("GET /x "), "{seen:?}");
    assert!(seen[0].to_lowercase().contains("proxy-authorization: basic ") && !seen[1].to_lowercase().contains("proxy-auth"), "{seen:?}");
    let e = p.call("get", &["https://allowed.invalid/x"]).unwrap_err();
    assert!(e.code == "R013" && !e.msg.contains("secret"), "{e}");
    let seen = std::mem::take(&mut *heads.lock().unwrap());
    assert!(seen[0].starts_with("CONNECT allowed.invalid:443 "), "{seen:?}");
    // It widens nothing: the address itself has to be allowed too.
    p.fails("R011", "cannot reach other.invalid: the user", "get", &["http://other.invalid/"]);
    assert_eq!(heads.lock().unwrap().len(), 0);
}

#[test]
fn a_proxy_that_does_not_answer_is_named() {
    let get = |port: u16, seconds: u64, url: &str| {
        let own = format!("127.0.0.1:{port}");
        let mut p = behind(&[], &[]);
        p.again(|o| (o.seconds, o.net) = (Some(seconds), Allow::These(vec!["allowed.invalid".into(), own.clone()])));
        let address = format!("http://ana:secret@{own}");
        assert!(p.host.ways.set(crate::proxy::Ways::new(|name| (name == "HTTP_PROXY").then(|| address.clone()))).is_ok());
        let e = p.call("get", &[url]).unwrap_err();
        assert!(e.code == "R013" && !e.msg.contains("secret") && !e.msg.contains("ana"), "{e}");
        let start = format!("GET {url}: ");
        e.msg.strip_prefix(&start).unwrap_or_else(|| panic!("{e}")).replace(&own, "HERE")
    };
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let refuses = raw(|_, s| s.write_all(b"HTTP/1.1 407 X\r\n\r\n"));
    let hangs_up = raw(|_, _| Ok(()));
    // On a busy computer a second can be over before the proxy had its turn, and then another name is right. With more time it has to be
    // this one.
    let in_time = |port: u16, url: &str, start: &str| {
        let mut said = vec![];
        for seconds in [1, 5, 25] {
            said.push(get(port, seconds, url));
            if said.last().is_some_and(|said| said.starts_with(start)) {
                return;
            }
        }
        panic!("{said:?}");
    };
    for url in ["http://allowed.invalid/", "https://allowed.invalid/"] {
        assert_eq!(get(closed, 60, url), "the proxy HERE of HTTP_PROXY: the connection was refused, nothing answers there");
        in_time(silent.local_addr().unwrap().port(), url, "the proxy HERE of HTTP_PROXY: timeout");
        let said = get(refuses, 60, url);
        assert!(said.starts_with("the proxy HERE of HTTP_PROXY: ") && said.contains("407"), "{said}");
        let said = get(hangs_up, 60, url);
        assert!(said.contains("the proxy HERE of HTTP_PROXY: "), "{said}");
    }
    // Here the proxy did its part, and what is behind it is silent.
    let behind_it = raw(|_, s| {
        s.write_all(b"HTTP/1.1 200 OK\r\n\r\n")?;
        std::thread::sleep(Duration::from_secs(100));
        Ok(())
    });
    in_time(behind_it, "http://allowed.invalid/", "through the proxy HERE of HTTP_PROXY: timeout");
}

#[test]
fn a_silent_server_does_not_hold_the_program() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let p = Project::with(&[], |o| o.seconds = Some(1));
    let start = Instant::now();
    p.fails("R013", "time", "get", &[&format!("http://127.0.0.1:{port}/")]);
    // Without the limit of the program a request has 30 s.
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

#[test]
fn a_plan_does_not_send_anything() {
    let p = Project::with(&[], |o| o.plan = true);
    assert!(post(&p, "http://127.0.0.1:1/", "", &[]).unwrap_err().msg.contains("only a plan"));
}

#[test]
fn a_plan_refuses_what_may_change_something() {
    let port = serve(|_, _, _| reply("200 OK", "", ""));
    let p = Project::with(&[], |o| o.plan = true);
    for method in METHODS {
        let answer = request(&p, method, &format!("http://127.0.0.1:{port}/"), "", &[]);
        match method {
            "GET" | "HEAD" | "OPTIONS" => assert_eq!(status(&answer.unwrap()), 200, "{method}"),
            _ => {
                let e = answer.unwrap_err();
                assert!(e.code == "R011" && e.msg.contains(&format!("a {method}: this is only a plan")), "{e}");
            }
        }
    }
}

#[test]
fn request_sends_each_method() {
    let port = serve(|line, head, body| match line.starts_with("HEAD") {
        true => "HTTP/1.1 200 OK\r\ncontent-length: 99\r\nconnection: close\r\n\r\n".into(),
        false => reply("200 OK", "", &format!("{line}|{}|{body}", head.to_lowercase())),
    });
    let p = Project::new(&[]);
    let url = format!("http://127.0.0.1:{port}/x");
    for method in METHODS {
        let resp = request(&p, method, &url, "", &[("X-Key", "k")]).unwrap();
        if method == "HEAD" {
            assert_eq!((status(&resp), body(&resp)), (200, String::new()));
            continue;
        }
        let sent = body(&resp);
        assert!(sent.starts_with(&format!("{method} /x HTTP/1.1|")) && sent.contains("x-key: k\r\n"), "{sent}");
        assert!(!sent.contains("content-type") && !sent.contains("transfer-encoding"), "nothing is sent, so it has no type: {sent}");
        assert_eq!(sent.contains("content-length: 0\r\n"), ["POST", "PUT", "PATCH"].contains(&method), "{sent}");
        let sent = body(&request(&p, method, &url, "ñ", &[]).unwrap());
        assert!(sent.ends_with("|ñ") && sent.contains("content-type: text/plain; charset=utf-8\r\n"), "{sent}");
        let sent = body(&request(&p, method, &url, "{}", &[("Content-Type", "application/json")]).unwrap());
        assert!(sent.ends_with("|{}") && sent.contains("content-type: application/json\r\n") && !sent.contains("text/plain"), "{sent}");
    }
    let e = request(&p, "HEAD", &url, "x", &[]).unwrap_err();
    assert!(e.code == "R013" && e.msg.contains("HEAD sends no body"), "{e}");
    for bad in ["", "get", "GET ", "FETCH", "CONNECT", "TRACE", "GÉT", "GET / HTTP/1.1\r\nX: y"] {
        let e = request(&p, bad, &url, "", &[]).unwrap_err();
        assert!(e.code == "R013" && e.msg.contains("GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS") && !e.msg.contains('\n'), "{e}");
    }
    assert_eq!(request(&p, "PUT", &url, "", &[("Content-Length", "5")]).unwrap_err().code, "R013");
}

#[test]
fn any_status_is_an_answer_of_request() {
    let port = serve(|line, _, _| {
        let code = line.split(' ').nth(1).unwrap_or("").trim_start_matches('/').to_string();
        match &*code {
            "204" | "304" => format!("HTTP/1.1 {code} X\r\nconnection: close\r\n\r\n"),
            _ => reply(&format!("{code} X"), "X-Why: that\r\n", "said"),
        }
    });
    let p = Project::new(&[]);
    // A redirection that does not say where to is an answer as well.
    for code in [200, 201, 204, 300, 301, 304, 400, 401, 404, 409, 418, 429, 500, 503, 599] {
        for method in ["GET", "DELETE"] {
            let resp = request(&p, method, &format!("http://127.0.0.1:{port}/{code}"), "", &[]).unwrap();
            assert_eq!(status(&resp), code);
            assert_eq!(body(&resp), if [204, 304].contains(&code) { "" } else { "said" });
        }
    }
    p.fails("R013", "status 404: said", "get", &[&format!("http://127.0.0.1:{port}/404")]);
    assert!(post(&p, &format!("http://127.0.0.1:{port}/500"), "", &[]).unwrap_err().msg.contains("status 500: said"));
    let (_taken, closed) = closed_port();
    let e = request(&p, "DELETE", &format!("http://127.0.0.1:{closed}/"), "", &[]).unwrap_err();
    assert!(e.code == "R013" && e.msg.starts_with("DELETE http://127.0.0.1") && e.msg.contains("refused"), "{e}");
}

#[test]
fn an_answer_that_is_not_text_says_its_status() {
    let port = raw(|_, s| s.write_all(b"HTTP/1.1 404 X\r\ncontent-type: image/png\r\ncontent-length: 2\r\n\r\n\xff\xfe"));
    let e = request(&Project::new(&[]), "GET", &format!("http://127.0.0.1:{port}/"), "", &[]).unwrap_err();
    assert!(e.code == "R013" && e.msg.contains("status 404") && e.msg.contains("not text (image/png)"), "{e}");
}

/// RFC 9110, section 15.4
#[test]
fn a_redirection_keeps_the_method_or_becomes_get() {
    let port = serve(|line, head, body| match line.split(' ').nth(1).unwrap_or("") {
        "/end" if line.starts_with("HEAD") => "HTTP/1.1 200 OK\r\nx-method: HEAD\r\nconnection: close\r\n\r\n".into(),
        "/end" => reply("200 OK", "", &format!("{line}|{}|{body}", head.to_lowercase())),
        code => reply(&format!("{} X", &code[1..]), "Location: /end\r\n", ""),
    });
    let p = Project::new(&[]);
    for code in [301, 302, 303, 307, 308] {
        for method in METHODS {
            let given = if method == "HEAD" { "" } else { "data" };
            let headers = [("Content-Type", "text/csv"), ("Content-Language", "es"), ("X-Key", "k")];
            let resp = request(&p, method, &format!("http://127.0.0.1:{port}/{code}"), given, &headers).unwrap();
            assert_eq!(status(&resp), 200, "{method} {code}");
            if method == "HEAD" {
                let Value::Map(headers) = field(&resp, "headers") else { panic!() };
                assert!(headers.contains_key(&tanda_core::value::Key(Value::str("x-method"))), "HEAD stays HEAD after {code}");
                continue;
            }
            let becomes_get = code == 303 || method == "POST" && code < 303;
            let sent = body(&resp);
            let now = if becomes_get { "GET" } else { method };
            assert!(sent.starts_with(&format!("{now} /end ")) && sent.contains("x-key: k"), "{method} {code}: {sent}");
            assert_eq!(sent.ends_with("|data"), !becomes_get, "{method} {code}: {sent}");
            assert_eq!(sent.contains("content-"), !becomes_get, "{method} {code}: {sent}");
        }
    }
}

#[test]
fn a_redirected_request_stays_where_it_may_go() {
    let other = serve(|line, head, body| reply("200 OK", "", &format!("{line}|{}|{body}", head.to_lowercase())));
    let port = serve(move |line, _, _| {
        let host = if line.contains("/evil") { "localhost" } else { "127.0.0.1" };
        reply("307 X", &format!("Location: http://{host}:{other}/end\r\n"), "")
    });
    let p = Project::with(&[], |o| o.net = Allow::These(vec!["127.0.0.1".into()]));
    let send =
        |path: &str| request(&p, "PUT", &format!("http://127.0.0.1:{port}{path}"), "data", &[("Authorization", "key"), ("X-Key", "k")]);
    let sent = body(&send("/far").unwrap());
    assert!(sent.starts_with("PUT /end") && sent.ends_with("|data") && sent.contains("content-type"), "{sent}");
    assert!(!sent.contains("authorization") && !sent.contains("x-key"), "another host does not get the headers: {sent}");
    let e = send("/evil").unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("/evil leads elsewhere: cannot reach localhost"), "{e}");
}

#[test]
fn an_address_without_a_host_says_so() {
    let p = Project::with(&[], |o| o.net = Allow::Nothing);
    for bad in [
        "http:///healthz",
        "http://",
        "https:///",
        "http:/healthz",
        "http:healthz",
        "http://?a=b",
        "http://#x",
        "http://:80/",
        " HTTP:///x",
        "http:/\t//x",
    ] {
        p.fails("R013", "has no host", "get", &[bad]);
        let e = request(&p, "GET", bad, "", &[]).unwrap_err();
        assert!(e.code == "R013" && e.msg.contains("has no host"), "{bad:?}: {e}");
    }
    p.fails("R011", "cannot reach healthz", "get", &["http://healthz/"]);
}

#[test]
fn what_is_not_allowed_names_its_option() {
    let p = Project::with(&[], |o| (o.net, o.exec, o.env) = (Allow::Nothing, Allow::Nothing, Allow::Nothing));
    let ends = |e: Error, option: &str| {
        assert!(e.code == "R011" && e.msg.ends_with(&format!("; the option {option} allows it")) && !e.msg.contains('\n'), "{option}: {e}")
    };
    ends(p.call("get", &["https://api.github.com/x"]).unwrap_err(), "--allow-net=api.github.com:443");
    ends(p.call("get", &["http://localhost:8080/x"]).unwrap_err(), "--allow-net=localhost:8080");
    ends(p.call("get", &["http://[::1]/x"]).unwrap_err(), "--allow-net=[::1]:80");
    ends(p.call("env", &["HOME"]).unwrap_err(), "--allow-env=HOME");
    ends(p.run("exec", "git", &[]).unwrap_err(), "--allow-exec=git");
    ends(p.run("exec", "./my tool", &[]).unwrap_err(), "\"--allow-exec=./my tool\"");
    // A comma separates names, so this one cannot be allowed alone.
    // No option names this one, and the one that allows everything is never proposed.
    assert!(!p.run("exec", "a,b", &[]).unwrap_err().msg.contains("--allow"));
    for (effect, scope, option) in [
        (Effect::Net, "https://API.x.com/v1", "--allow-net=api.x.com:443"),
        (Effect::Net, "*.x.com", "--allow-net=*.x.com"),
        (Effect::Exec, "git", "--allow-exec=git"),
        (Effect::Env, "HOME", "--allow-env=HOME"),
    ] {
        ends(p.host.declare(&[need(effect, &[scope])]).unwrap_err(), option);
        // What the message says is true.
        if let Some(name) = option.split_once('=').map(|(_, name)| Allow::These(vec![name.into()])) {
            let p = Project::with(&[], |o| {
                (o.net, o.exec, o.env) = match effect {
                    Effect::Net => (name, Allow::Nothing, Allow::Nothing),
                    Effect::Exec => (Allow::Nothing, name, Allow::Nothing),
                    _ => (Allow::Nothing, Allow::Nothing, name),
                }
            });
            p.host.declare(&[need(effect, &[scope])]).unwrap();
        }
    }
}

// ---- Servers that mean harm, or are broken

#[test]
fn hostile_answers_end_with_an_error() {
    let port = raw(|line, s| {
        let ok = "HTTP/1.1 200 OK\r\n";
        match line.split(' ').nth(1).unwrap_or("") {
            "/long-header" => write!(s, "{ok}x: {}\r\n\r\n", "a".repeat(1 << 20)),
            "/endless-header" => loop {
                s.write_all(&[b'a'; 4096])?;
            },
            "/many-headers" => write!(s, "{ok}{}\r\n", "x: 1\r\n".repeat(5000)),
            "/endless" => {
                write!(s, "{ok}\r\n")?;
                loop {
                    s.write_all(&[b'a'; 4096])?;
                }
            }
            "/endless-chunks" => {
                write!(s, "{ok}transfer-encoding: chunked\r\n\r\n")?;
                loop {
                    s.write_all(b"4\r\naaaa\r\n")?;
                }
            }
            "/huge-length" => write!(s, "{ok}content-length: 18446744073709551615\r\n\r\nabc"),
            "/bad-chunk" => write!(s, "{ok}transfer-encoding: chunked\r\n\r\nzz\r\nabc\r\n0\r\n\r\n"),
            "/cut-chunk" => write!(s, "{ok}transfer-encoding: chunked\r\n\r\nff\r\nabc"),
            "/no-last-chunk" => write!(s, "{ok}transfer-encoding: chunked\r\n\r\n3\r\nabc\r\n"),
            "/cut" => write!(s, "{ok}content-length: 10\r\n\r\nabc"),
            "/two-lengths" => write!(s, "{ok}content-length: 3\r\ncontent-length: 5\r\n\r\nabcde"),
            "/bad-gzip" => write!(s, "{ok}content-encoding: gzip\r\ncontent-length: 3\r\n\r\nabc"),
            "/not-http" => write!(s, "220 mail ready\r\n\r\n"),
            _ => Ok(()),
        }
    });
    let p = Project::with(&[], |o| (o.file_bytes, o.seconds) = (100_000, Some(600)));
    for (path, code) in [
        ("long-header", "R013"),
        ("endless-header", "R013"),
        ("many-headers", "R013"),
        ("endless", "R013"),
        ("endless-chunks", "R013"),
        ("huge-length", "R013"),
        ("bad-chunk", "R013"),
        ("cut-chunk", "R013"),
        ("no-last-chunk", "R013"),
        ("cut", "R013"),
        ("two-lengths", "R013"),
        ("bad-gzip", "R013"),
        ("not-http", "R013"),
        ("nothing", "R013"),
    ] {
        let url = format!("http://127.0.0.1:{port}/{path}");
        for method in ["GET", "PUT"] {
            let e = request(&p, method, &url, "", &[]).err().unwrap_or_else(|| panic!("{method} {path} should fail"));
            assert!(e.code == code && e.msg.contains(&url) && e.msg.len() < 400 && !e.msg.contains('\n'), "{method} {path}: {e}");
            // On a busy computer it may take a while, but it never waits for the time limit.
            assert!(!e.msg.contains("timeout"), "{method} {path}: {e}");
        }
    }
}

#[test]
fn a_loop_of_redirections_ends() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let port = serve(move |line, _, _| {
        seen.fetch_add(1, Ordering::SeqCst);
        reply("308 X", &format!("Location: {}\r\n", if line.contains("/a") { "/b" } else { "/a" }), "")
    });
    let e = request(&Project::new(&[]), "PUT", &format!("http://127.0.0.1:{port}/a"), "x", &[]).unwrap_err();
    assert!(e.code == "R013" && e.msg.contains("more than 10 redirections"), "{e}");
    assert_eq!(count.load(Ordering::SeqCst), 11);
}

#[test]
fn a_slow_server_does_not_get_more_time() {
    let port = raw(|line, s| {
        // For a minute, which is far more than the second that the program has.
        let drip = |s: &mut TcpStream| {
            (0..1200).try_for_each(|_| {
                std::thread::sleep(Duration::from_millis(50));
                s.write_all(b"a")
            })
        };
        match line.split(' ').nth(1).unwrap_or("") {
            "/head" => {
                write!(s, "HTTP/1.1 200 OK\r\nx: ")?;
                drip(s)
            }
            "/body" => {
                write!(s, "HTTP/1.1 200 OK\r\n\r\n")?;
                drip(s)
            }
            // Each answer is in time, and all of them together are not: the 11 that are allowed take more than 3 s.
            _ => {
                std::thread::sleep(Duration::from_millis(300));
                write!(s, "HTTP/1.1 302 X\r\nlocation: /again\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            }
        }
    });
    for path in ["head", "body", "again"] {
        let p = Project::with(&[], |o| o.seconds = Some(1));
        let start = Instant::now();
        let e = request(&p, "GET", &format!("http://127.0.0.1:{port}/{path}"), "", &[]).unwrap_err();
        assert!(e.code == "R013" && e.msg.contains("time"), "{path}: {e}");
        assert!(start.elapsed() < Duration::from_secs(20), "{path}: {:?}", start.elapsed());
    }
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
