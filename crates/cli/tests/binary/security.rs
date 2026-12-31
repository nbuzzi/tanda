//! What a web server of Tanda protects by itself, tried with the real command: sessions, cookies, requests from other sites, and answers
//! that say too much.
use super::ecosystem::{header_val, http_request_full, repo_root};
use super::{command, project, put, tanda};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A server that ends with the test, and what it printed.
pub struct Server {
    child: Child,
    pub port: u16,
    lines: Arc<Mutex<Vec<String>>>,
    /// Standard error, when `logged` asked for it
    logs: Arc<Mutex<Vec<String>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    pub fn start(dir: &Path, file: &str) -> Server {
        Server::with(dir, &[file], &[])
    }

    pub fn with(dir: &Path, options: &[&str], env: &[(&str, &str)]) -> Server {
        Server::spawned(dir, options, env, Stdio::inherit())
    }

    /// One whose standard error is kept for `logs`
    pub fn logged(dir: &Path, options: &[&str]) -> Server {
        let mut server = Server::spawned(dir, options, &[], Stdio::piped());
        let err = BufReader::new(server.child.stderr.take().unwrap()).lines();
        let kept = server.logs.clone();
        std::thread::spawn(move || err.map_while(Result::ok).for_each(|line| kept.lock().unwrap().push(line)));
        server
    }

    pub fn logs(&self) -> Vec<String> {
        self.logs.lock().unwrap().clone()
    }

    /// The first line of standard error with this text, once it is there
    pub fn logged_line(&self, word: &str) -> String {
        for _ in 0..100 {
            if let Some(line) = self.logs().into_iter().find(|line| line.contains(word)) {
                return line;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{word:?} was not logged: {:?}", self.logs())
    }

    fn spawned(dir: &Path, options: &[&str], env: &[(&str, &str)], err: Stdio) -> Server {
        let mut child = command(dir, &[&["--allow-listen=127.0.0.1:0", "--seconds", "0"], options].concat())
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(err)
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = out.next().unwrap().unwrap();
        let port = line.strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        let kept = lines.clone();
        std::thread::spawn(move || out.map_while(Result::ok).for_each(|line| kept.lock().unwrap().push(line)));
        Server { child, port, lines, logs: Arc::default() }
    }

    /// A server with these functions
    pub fn of(dir: &Path, code: &str) -> Server {
        put(dir, "srv.tanda", &format!("needs listen\nimport web;\n{code}\nweb_serve(\"127.0.0.1:0\")\n"));
        Server::start(dir, "srv.tanda")
    }

    /// What it printed, once a line with this text is there
    pub fn printed(&self, word: &str) -> String {
        for _ in 0..100 {
            let all = self.lines.lock().unwrap().join("\n");
            if all.contains(word) {
                return all;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{word:?} was not printed: {}", self.lines.lock().unwrap().join("\n"))
    }

    pub fn ask(&self, method: &str, path: &str, headers: &str) -> (u16, Vec<(String, String)>, String) {
        http_request_full(self.port, method, path, "", headers)
    }

    fn form(&self, path: &str, body: &str, headers: &str) -> (u16, Vec<(String, String)>, String) {
        self.post("application/x-www-form-urlencoded", path, body, headers)
    }

    pub fn json(&self, path: &str, body: &str) -> (u16, Vec<(String, String)>, String) {
        self.post("application/json", path, body, "")
    }

    fn post(&self, kind: &str, path: &str, body: &str, headers: &str) -> (u16, Vec<(String, String)>, String) {
        let kind = format!("Content-Type: {kind}\r\nContent-Length: {}\r\n", body.len());
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let port = self.port;
        write!(stream, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{kind}{headers}\r\n{body}").unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let headers = head.lines().skip(1).filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.to_lowercase(), v.to_string())).collect();
        (head[9..12].parse().unwrap(), headers, body.to_string())
    }
}

/// The cookie to send back, from an answer that sets the session
fn cookie(headers: &[(String, String)]) -> String {
    let set = header_val(headers, "set-cookie").expect("a cookie");
    assert!(set.ends_with("; Path=/; Max-Age=2592000; Secure; HttpOnly; SameSite=Lax"), "{set}");
    let pair = set.split(';').next().unwrap();
    assert_eq!(pair.strip_prefix("__Host-session=").expect(set).len(), 43, "{set}");
    format!("Cookie: {pair}\r\n")
}

#[test]
fn people_sign_up_and_in_and_out() {
    let dir = project();
    let example = repo_root().join("examples/web_login.tanda");
    let server = Server::start(dir.path(), example.to_str().unwrap());
    let ana = "name=ana&password=correct+horse+battery";

    assert_eq!(server.form("/signup", "name=ana&password=short", "").0, 400);
    assert_eq!(server.form("/signup", ana, "").0, 303);
    assert_eq!(server.form("/signup", ana, "").0, 409);
    let kept = std::fs::read_to_string(dir.path().join("users.json")).unwrap();
    assert!(kept.contains("$argon2id$v=19$m=19456,t=2,p=1$") && !kept.contains("horse"), "{kept}");

    // The same words for a wrong password and for a name that is not there
    let wrong = server.form("/signin", "name=ana&password=wrong", "");
    let nobody = server.form("/signin", "name=eva&password=wrong", "");
    assert_eq!((wrong.0, &wrong.2), (401, &nobody.2));
    assert_eq!(header_val(&wrong.1, "set-cookie"), None);

    let (status, headers, _) = server.form("/signin", ana, "");
    assert_eq!((status, header_val(&headers, "location")), (303, Some("/me")));
    assert_eq!(header_val(&headers, "cache-control"), Some("no-store"));
    let first = cookie(&headers);
    let (status, _, body) = server.ask("GET", "/me", &first);
    assert!(status == 200 && body.contains("Hello ana"), "{body}");
    assert_eq!(server.ask("GET", "/me", "").0, 303);
    assert_eq!(server.ask("GET", "/me", "Cookie: __Host-session=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\r\n").0, 303);

    // Signing in again gives another session, and the one before is over.
    let second = cookie(&server.form("/signin", ana, &first).1);
    assert_ne!(first, second);
    assert_eq!((server.ask("GET", "/me", &first).0, server.ask("GET", "/me", &second).0), (303, 200));

    let (status, headers, _) = server.form("/signout", "", &second);
    assert_eq!(status, 303);
    assert!(header_val(&headers, "set-cookie").unwrap().starts_with("__Host-session=; Path=/; Max-Age=0;"));
    assert_eq!(server.ask("GET", "/me", &second).0, 303);

    // Three tries are used up. Two more, and then nobody gets in with this name, also not with the right password.
    assert_eq!([1, 2, 3].map(|_| server.form("/signin", ana, "").0), [303, 303, 429]);
}

#[test]
fn a_page_of_another_site_changes_nothing() {
    let dir = project();
    let code = "@post(\"/pay\") fn pay() -> Str { \"paid\" }\n@get(\"/look\") fn look() -> Str { \"seen\" }\n@ws(\"/ws\") fn sock(ws: WebSocket) { ws.send(\"hi\"); }";
    let server = Server::of(dir.path(), code);
    let evil = "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n";
    assert_eq!(server.ask("POST", "/pay", "").0, 200, "a program that is no browser says nothing about a site");
    assert_eq!(server.form("/pay", "", evil).0, 403);
    assert_eq!(server.form("/pay", "", "Origin: https://evil.example\r\n").0, 403);
    assert_eq!(server.form("/pay", "", "Origin: null\r\n").0, 403);
    let own = format!("Origin: http://127.0.0.1:{}\r\n", server.port);
    assert_eq!(server.form("/pay", "", &own).0, 200);
    // It may ask for an answer, and its browser does not let it read one.
    let (status, headers, _) = server.ask("GET", "/look", evil);
    assert_eq!((status, header_val(&headers, "access-control-allow-origin")), (200, None));
    let (status, headers, _) = server.ask("OPTIONS", "/pay", evil);
    assert_eq!((status, header_val(&headers, "allow")), (204, Some("POST, OPTIONS")));
    assert!(headers.iter().all(|(name, _)| !name.starts_with("access-control")), "{headers:?}");

    let upgrade =
        "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n";
    let first = |headers: &str| {
        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(stream, "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{upgrade}{headers}\r\n", server.port).unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        line
    };
    assert!(first("Origin: https://evil.example\r\n").contains(" 403 "));
    assert!(first(&own).contains(" 101 "));
    assert!(first("").contains(" 101 "));

    // Once, however often it is tried.
    let printed = server.printed("403");
    let said: Vec<&str> = printed.lines().filter(|line| line.contains("403")).collect();
    assert_eq!(said, ["403 a page of another site was refused: web_allow_origin(\"https://evil.example\") lets its pages in"]);
}

#[test]
fn a_site_that_was_named_gets_in() {
    let dir = project();
    let code = "@post(\"/pay\") fn pay() -> Str { \"paid\" }\nweb_allow_origin(\"https://App.example\");";
    let server = Server::of(dir.path(), code);
    let (status, headers, _) = server.form("/pay", "", "Sec-Fetch-Site: cross-site\r\nOrigin: https://app.example\r\nCookie: a=b\r\n");
    assert_eq!((status, header_val(&headers, "access-control-allow-origin")), (200, Some("https://app.example")));
    assert_eq!((header_val(&headers, "access-control-allow-credentials"), header_val(&headers, "vary")), (Some("true"), Some("Origin")));
    assert_eq!(server.form("/pay", "", "Origin: https://app.example.evil.example\r\n").0, 403);
    let out = tanda(dir.path(), &["-e", "web_allow_origin(\"app.example\")"]);
    assert!(out.code != 0 && out.err.contains("R001") && out.err.contains("is no origin"), "{}", out.err);
}

#[test]
fn an_error_says_nothing_to_the_visitor() {
    let dir = project();
    let code = "@get(\"/a\") fn a(name: Str) -> Str { fail(f\"no such file /srv/private/{name}\") }\n\
                @get(\"/b\") fn b(v: Str) -> HttpResponse { http_response(200, \"x\", {\"X-A\": v}) }";
    let server = Server::of(dir.path(), code);
    // The line end in the name would make a line of its own in the output.
    let (status, _, body) = server.ask("GET", "/a?name=x%0a500%20forged", "");
    assert_eq!((status, body.as_str()), (500, "{\"error\":\"internal error\"}"));
    assert!(server.printed("private").contains("no such file /srv/private/x\\n500 forged"));
    let (status, headers, body) = server.ask("GET", "/b?v=a%0d%0aSet-Cookie:%20a=b", "");
    assert_eq!((status, header_val(&headers, "set-cookie"), body.as_str()), (500, None, "{\"error\":\"internal error\"}"));
}

#[test]
fn answers_carry_the_usual_headers() {
    let dir = project();
    let code = "@page(\"/\", \"T\") fn home() -> HtmlNode { el(\"p\", {:}, [text(\"hi\")]) }\n\
                @get(\"/raw\") fn raw() -> HttpResponse { http_html(200, \"<p>hi\") }\n\
                @get(\"/own\") fn own() -> HttpResponse { http_response(200, \"<p>\", {\"content-type\": \"text/html\", \"content-security-policy\": \"default-src 'none'\"}) }\n\
                @get(\"/two\") fn two() -> HttpResponse { http_text(200, \"x\").http_set_cookie(\"a\", \"1\", 60).http_set_cookie(\"b\", \"2\", 0).http_set_cookie(\"a\", \"3\", 60) }\n\
                @get(\"/read\") fn read_them(req: HttpRequest) -> {Str: Str} { req.http_cookies() }";
    let server = Server::of(dir.path(), code);
    let policy = |path| server.ask("GET", path, "").1;
    let home = policy("/");
    assert!(header_val(&home, "content-security-policy").unwrap().starts_with("script-src 'self' 'wasm-unsafe-eval' 'sha256-"));
    assert_eq!(header_val(&home, "x-content-type-options"), Some("nosniff"));
    assert_eq!(header_val(&home, "referrer-policy"), Some("strict-origin-when-cross-origin"));
    let raw = "object-src 'none'; base-uri 'none'; frame-ancestors 'self'";
    assert_eq!(header_val(&policy("/raw"), "content-security-policy"), Some(raw));
    assert_eq!(header_val(&policy("/own"), "content-security-policy"), Some("default-src 'none'"));
    // A refusal has them too.
    assert_eq!(header_val(&policy("/missing"), "x-content-type-options"), Some("nosniff"));

    let two = policy("/two");
    let mut set: Vec<&str> = two.iter().filter(|(name, _)| name == "set-cookie").map(|(_, value)| value.as_str()).collect();
    set.sort();
    let rest = "Secure; HttpOnly; SameSite=Lax";
    assert_eq!(set, [format!("a=3; Path=/; Max-Age=60; {rest}"), format!("b=2; Path=/; Max-Age=0; {rest}")]);
    assert_eq!(server.ask("GET", "/read", "Cookie: a=1; b=\"2\"; a=3; bad\r\n").2, "{\"a\":\"1\",\"b\":\"2\"}");
}

#[test]
fn secrets_from_a_program() {
    let dir = project();
    let run = |code: &str| tanda(dir.path(), &["-e", code]);
    let out = run("let a = random_token(); (a.len(), a == random_token(), random_bytes(5).len(), random_bytes(0).len())");
    assert_eq!((out.out.trim(), out.code), ("[43,false,5,0]", 0));
    let out = run("(hmac_sha256(\"Jefe\", \"what do ya want for nothing?\"), same_secret(\"a\", \"a\"), same_secret(\"a\", \"b\"))");
    assert_eq!(out.out.trim(), "[\"5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843\",true,false]");
    for (code, word) in [
        ("random_bytes(-1)", "0 to 1048576"),
        ("hmac_sha256(\"\", \"a\")", "the key is empty"),
        ("password_hash(\"\")", "the password is empty"),
        ("password_check(\"a\", \"plain\")", "not a hash"),
        ("rate_limit(\"a\", 0, 1)", "from 1 on"),
        ("http_text(200, \"\").http_set_cookie(\"a\", \"b; Domain=x\", 1)", "visible ASCII"),
        ("http_text(200, \"\").http_set_cookie(\"a\", \"b\", -1)", "0 takes it away"),
    ] {
        let out = run(code);
        assert!(out.code != 0 && out.err.contains("R001") && out.err.contains(word), "{code}: {}", out.err);
    }
}

const KEEPS: &str = r#"
@post("/in") fn sign_in(req: HttpRequest) -> HttpResponse { session_start(req, http_text(200, "in"), {"user": req.query["u"]}, 600) }
@get("/me") fn me(req: HttpRequest) -> HttpResponse {
    match session(req) { Some(s) => http_text(200, s["user"]), None => http_text(401, "no") }
}
@post("/out") fn sign_out(req: HttpRequest) -> HttpResponse { session_end(req, http_text(200, "out")) }
"#;

fn keeps(dir: &Path, options: &[&str]) -> Server {
    let code =
        format!("needs listen, write(\"data\")\nimport web;\n{KEEPS}\nsession_file(\"data/sessions\")\nweb_serve(\"127.0.0.1:0\")\n");
    put(dir, "srv.tanda", &code);
    Server::with(dir, &[options, &["srv.tanda"]].concat(), &[])
}

#[test]
fn sessions_with_a_file_outlive_the_server() {
    let dir = project();
    std::fs::create_dir(dir.path().join("data")).unwrap();
    let server = keeps(dir.path(), &["--workers", "4"]);
    let sign_in = |server: &Server, user: &str| cookie(&server.ask("POST", &format!("/in?u={user}"), "").1);
    // Many at once, and requests that only look beside them.
    let all: Vec<(String, String)> = std::thread::scope(|scope| {
        let server = &server;
        let threads: Vec<_> = (0..16)
            .map(|i| {
                scope.spawn(move || {
                    let user = format!("u{i}");
                    let with = sign_in(server, &user);
                    assert_eq!(server.ask("GET", "/me", &with).2, user);
                    (user, with)
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(server.ask("POST", "/out", &all[0].1).0, 200);
    // Killed, and not asked to end.
    drop(server);
    let server = keeps(dir.path(), &[]);
    assert_eq!(server.ask("GET", "/me", &all[0].1).0, 401);
    for (user, with) in &all[1..] {
        assert_eq!(&server.ask("GET", "/me", with).2, user);
    }
    // A second server does not take the file of one that runs.
    let second = tanda(dir.path(), &["--allow-listen=127.0.0.1:0", "srv.tanda"]);
    assert!(second.code != 0 && second.err.contains("another program keeps its sessions"), "{}", second.err);
    drop(server);

    std::fs::write(dir.path().join("data/sessions"), "tanda sessions 1\nnot a line\n").unwrap();
    let damaged = tanda(dir.path(), &["--allow-listen=127.0.0.1:0", "srv.tanda"]);
    assert!(damaged.code != 0 && damaged.err.contains("R004") && damaged.err.contains("damaged in line 2"), "{}", damaged.err);
}

#[test]
fn the_file_of_sessions_needs_the_right_to_write() {
    let dir = project();
    std::fs::create_dir(dir.path().join("data")).unwrap();
    let refused = |args: &[&str], code: &str, word: &str| {
        let out = tanda(dir.path(), &[args, &["-e", code]].concat());
        assert!(out.code != 0 && out.err.contains(word), "{code}\n{}", out.err);
    };
    refused(&[], "session_file(\"data/sessions\")", "C060");
    refused(&["--read-only"], "needs write(\"data\")\nsession_file(\"data/sessions\")", "R011");
    refused(&[], "needs write\nsession_file(\"../outside\")", "R011");
    refused(&[], "needs write(\"data\")\nsession_file(\"data/a\")\nsession_file(\"data/b\")", "in another file already");
    refused(&[], "needs write(\"data\")\nwrite(\"data/a\", \"x\")\nsession_file(\"data/a\")", "has written this file");
    refused(&[], "needs write(\"data\")\nsession_file(\"data\")", "no plain file");
    // A plan writes nothing, and nothing is there after it.
    let out = tanda(dir.path(), &["--plan", "-e", "needs write(\"data\")\nsession_file(\"data/planned\")"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(std::fs::read_dir(dir.path().join("data")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with("planned")));
}

/// Also a folder that the program gives out as it is, with the file in it: the file has who is signed in.
#[test]
fn the_file_of_sessions_is_not_given_out() {
    let dir = project();
    put(dir.path(), "public/a.txt", "a");
    let code = r#"needs listen, write("public")
import web;
@get("/{name}") fn file(name: Str) -> HttpResponse { http_file("public", name) }
session_file("public/sessions")
web_serve("127.0.0.1:0")
"#;
    put(dir.path(), "srv.tanda", code);
    let server = Server::start(dir.path(), "srv.tanda");
    assert_eq!(server.ask("GET", "/a.txt", "").2, "a");
    for name in ["sessions", "sessions.lock", "SESSIONS"] {
        assert_eq!(server.ask("GET", &format!("/{name}"), "").0, 404, "{name}");
    }
}
