//! A server on a real port, asked by visitors who mean it badly. What needs no port is in `cases/web.txt`.
use super::ecosystem::{header_val, sent, serve, ws_read_server_frame, ws_write_client_frame};
use super::{project, tanda};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

struct Server(Child, u16, #[allow(dead_code)] tempfile::TempDir);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(code: &str) -> Server {
    let dir = project();
    let (child, port) = serve(dir.path(), &format!("needs listen\n{code}\nweb_serve(\"127.0.0.1:0\")\n"));
    Server(child, port, dir)
}

impl Server {
    fn open(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.1)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream
    }

    /// Everything that comes back until the server closes
    fn raw(&self, bytes: &[u8]) -> String {
        let mut stream = self.open();
        stream.write_all(bytes).unwrap();
        let mut all = vec![];
        let _ = stream.read_to_end(&mut all);
        String::from_utf8_lossy(&all).into_owned()
    }

    fn get(&self, path: &str) -> (u16, String) {
        let (status, _, body) = sent(self.1, "GET", path, "", "");
        (status, body)
    }
}

const SHOP: &str = "\
@controller(\"/\") @middleware(\"safe\") @filter(\"problem\") struct App {}
@controller(\"/admin\") @guard(\"signed_in\") @limit(\"body\", \"100 B\") struct Admin {}
fn safe(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse {
  let mut res = next(req);
  res.headers[\"X-Content-Type-Options\"] = \"nosniff\";
  res
}
fn problem(e: HttpError, req: HttpRequest) -> HttpResponse { http_json(e.status, {title: e.message}) }
fn signed_in(req: HttpRequest) -> Option<HttpResponse> {
  if req.headers.get(\"authorization\") == Some(\"Bearer demo\") { None } else { Some(http_json(401, {title: \"sign in\"})) }
}
@get(\"/ok\") fn ok() -> Str { \"ok\" }
@post(\"/admin/up\") fn up(x: Json) -> Int { 1 }
@get(\"/cookie\") fn cookie(req: HttpRequest) -> Str { req.headers.get(\"cookie\").or(\"\") }
@ws(\"/admin/live\") fn live(ws: WebSocket) { while let Some(m) = ws.recv() { if m == \"loop\" { while true { } } ws.send(m); } }
";

#[test]
fn what_stands_around_handlers_on_a_port() {
    let server = start(SHOP);
    let (status, headers, body) = sent(server.1, "GET", "/nope", "", "");
    assert_eq!((status, body.as_str()), (404, r#"{"title":"not found"}"#));
    assert_eq!(header_val(&headers, "x-content-type-options"), Some("nosniff"));
    let (status, headers, _) = sent(server.1, "PUT", "/ok", "", "");
    assert_eq!((status, header_val(&headers, "allow")), (405, Some("GET, HEAD")));
    assert_eq!(sent(server.1, "GET", "/cookie", "Cookie: a=1\r\nCookie: b=2\r\n", "").2, r#""a=1; b=2""#);
}

#[test]
fn a_body_is_refused_before_it_is_sent() {
    let server = start(SHOP);
    // Only the head is sent. The limit of the place counts, and not the usual one.
    let answer = server.raw(b"POST /admin/up HTTP/1.1\r\nHost: a\r\nContent-Length: 101\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 413 ") && answer.contains("limit of 100 bytes"), "{answer}");
    // Other ways to write the same path have the same limit.
    let answer = server.raw(b"POST /x/../%61dmin/up HTTP/1.1\r\nHost: a\r\nContent-Length: 101\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
    let answer = server.raw(b"POST /admin/up HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n65\r\n");
    assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
    let answer = server.raw(b"POST /else HTTP/1.1\r\nHost: a\r\nContent-Length: 1048577\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
    assert_eq!(server.get("/ok").0, 200);
}

fn upgrade(server: &Server, headers: &str) -> (TcpStream, String) {
    let mut ws = server.open();
    write!(ws, "GET /admin/live HTTP/1.1\r\nHost: a\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{headers}\r\n").unwrap();
    let (mut head, mut byte) = (vec![], [0u8; 1]);
    while !head.ends_with(b"\r\n\r\n") && ws.read(&mut byte).unwrap() == 1 {
        head.push(byte[0]);
    }
    (ws, String::from_utf8(head).unwrap())
}

#[test]
fn a_guard_is_asked_before_a_web_socket_opens() {
    let server = start(&SHOP.replace("\"100 B\")", "\"100 B\") @limit(\"time\", \"300 ms\")"));
    let (_, head) = upgrade(&server, "");
    assert!(head.starts_with("HTTP/1.1 401 ") && head.contains("Connection: close"), "{head}");
    let (mut ws, head) = upgrade(&server, "Authorization: Bearer demo\r\n");
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    ws_write_client_frame(&mut ws, 1, b"hi", [1, 2, 3, 4]);
    assert_eq!(ws_read_server_frame(&mut ws), (1, b"hi".to_vec()));
    // Longer than its time without a message does nothing to it. Working longer does.
    std::thread::sleep(Duration::from_millis(400));
    ws_write_client_frame(&mut ws, 1, b"there", [1, 2, 3, 4]);
    assert_eq!(ws_read_server_frame(&mut ws), (1, b"there".to_vec()));
    ws_write_client_frame(&mut ws, 1, b"loop", [1, 2, 3, 4]);
    assert_eq!(ws_read_server_frame(&mut ws), (8, 1011u16.to_be_bytes().to_vec()));
    assert_eq!(server.get("/ok").0, 200);
}

#[test]
fn a_handler_without_an_end_ends() {
    let server =
        start("@get(\"/loop\") @limit(\"time\", \"200 ms\") fn f() -> Int { while true { } 1 }\n@get(\"/ok\") fn ok() -> Int { 1 }");
    let began = Instant::now();
    assert_eq!(server.get("/loop"), (503, r#"{"error":"it took too long"}"#.into()));
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(server.get("/ok").0, 200);
}

/// Damaged requests get a refusal or an answer, never silence, and the server is there afterwards.
#[test]
fn nothing_that_is_sent_stops_the_server() {
    let server = start(SHOP);
    let good = b"POST /admin/up?a=b HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer demo\r\nContent-Type: application/json\r\nContent-Length: 7\r\n\r\n[1,2,3]";
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for _ in 0..300 {
        let mut bytes = good.to_vec();
        for _ in 0..=next(3) {
            let at = next(bytes.len());
            match next(4) {
                0 => bytes[at] = b"\r\n\0 :%{\"\xff/."[next(11)],
                1 => drop(bytes.remove(at)),
                2 => bytes.insert(at, next(256) as u8),
                _ => bytes[at] ^= 1 << next(8),
            }
        }
        let mut stream = server.open();
        stream.write_all(&bytes).unwrap();
        // Nothing more comes, so a request that waits for more is over at once.
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let _ = stream.read_to_end(&mut vec![]);
    }
    let deep = format!("{}{}", "[".repeat(45), "]".repeat(45));
    let (status, _, body) = sent(server.1, "POST", "/admin/up", "Authorization: Bearer demo\r\n", &deep);
    assert_eq!((status, body.as_str()), (200, "1"));
    assert_eq!(server.get("/ok").0, 200);
}

const SERVICES: &str = "\
struct Hits { by: Shared<{Str: Int}> }
struct User { name: Str }
@singleton fn hits() -> Hits { Hits { by: shared({:}) } }
@scoped fn user(req: HttpRequest, hits: Hits) -> Result<User, HttpError> {
  let Some(name) = req.headers.get(\"authorization\") else { return Err(HttpError { status: 401, code: \"\", message: \"sign in\" }) };
  hits.by.update_at(name, 0, |n| n + 1);
  Ok(User { name })
}
@post(\"/me\") fn me(user: User, body: [Int]) -> Str { user.name }
@get(\"/hits\") fn all(hits: Hits) -> {Str: Int} { hits.by.get() }
@ws(\"/admin/live\") fn live(ws: WebSocket, user: User, hits: Hits) {
  while let Some(m) = ws.recv() { hits.by.put(m, user.name.len()); ws.send(f\"{user.name} {m}\"); }
}
";

#[test]
fn services_live_as_long_as_the_server_or_the_request() {
    let server = start(SERVICES);
    // Who is not known does not learn what is wrong with the body.
    let (status, _, body) = sent(server.1, "POST", "/me", "", "bad");
    assert_eq!((status, body.as_str()), (401, r#"{"error":"sign in"}"#));
    assert_eq!(sent(server.1, "POST", "/me", "Authorization: ana\r\n", "bad").0, 400);
    assert_eq!(sent(server.1, "POST", "/me", "Authorization: ana\r\n", "[1]").2, r#""ana""#);

    // The same for a WebSocket: refused before it opens, and its services stay with it.
    let (_, head) = upgrade(&server, "");
    assert!(head.starts_with("HTTP/1.1 401 "), "{head}");
    let (mut ws, head) = upgrade(&server, "Authorization: bob\r\n");
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    for word in ["x", "y"] {
        ws_write_client_frame(&mut ws, 1, word.as_bytes(), [1, 2, 3, 4]);
        assert_eq!(ws_read_server_frame(&mut ws), (1, format!("bob {word}").into_bytes()));
    }
    assert_eq!(server.get("/hits").1, r#"{"ana":2,"bob":1,"x":3,"y":3}"#);
}

#[test]
fn a_server_without_one_of_its_services_does_not_begin() {
    let dir = project();
    let code = "needs listen\nstruct A { a: Int }\n@singleton fn a() -> Result<A, Str> { Err(\"no database\") }\n\
                @get(\"/b\") fn b() -> Int { 1 }\nweb_serve(\"127.0.0.1:0\")\n";
    super::put(dir.path(), "a.tanda", code);
    let out = super::tanda(dir.path(), &["--allow-listen=127.0.0.1:0", "--seconds", "5", "a.tanda"]);
    let text = out.out + &out.err;
    assert!(text.contains("R007") && text.contains("a gave Err(no database)") && !text.contains("listening"), "{text}");
}

/// In a browser there are fewer, because its stack is small, so this is no case that both have.
#[test]
fn updates_inside_of_updates_end_with_an_error() {
    let code = "fn deep(all: [Shared<Int>], i: Int) -> Int { if i == all.len() { i } else { all[i].update(|x| deep(all, i + 1)) } }\n\
                deep((0..2000).map(|i| shared(i)), 0)";
    let out = tanda(project().path(), &["-e", code]);
    assert!(out.code == 1 && out.err.contains("R009") && out.err.contains("more than 1000 calls inside of each other"), "{}", out.err);
}

/// Starts a server that may also use these. It has no limit of time of its own, as a server that stays.
fn start_allowed(dir: tempfile::TempDir, needs: &str, allows: &[&str], code: &str) -> Server {
    super::put(dir.path(), "srv.tanda", &format!("needs listen, {needs}\n{code}\nweb_serve(\"127.0.0.1:0\")\n"));
    let mut args = vec!["--allow-listen=127.0.0.1:0", "--seconds", "0"];
    args.extend(allows);
    args.push("srv.tanda");
    let mut child = super::command(dir.path(), &args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let port = line.trim().strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
    // What the server prints later is read, so that it never waits for room.
    std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    Server(child, port, dir)
}

const LATE: (u16, &str) = (503, r#"{"error":"it took too long"}"#);

fn is_late(server: &Server, path: &str) {
    let began = Instant::now();
    let (status, body) = server.get(path);
    assert_eq!((status, body.as_str()), LATE, "{path}");
    assert!(began.elapsed() < Duration::from_secs(4), "{path}: {:?}", began.elapsed());
}

/// The time of a request also counts while the handler waits, and nobody else has to wait longer for it.
#[test]
fn a_handler_that_waits_ends_with_its_time() {
    let server = start(
        "@get(\"/wait\") @limit(\"time\", \"300 ms\") fn w() -> Int { wait(60); 1 }\n\
         @get(\"/caught\") @limit(\"time\", \"300 ms\") fn c() -> Int { let r = try { wait(60); }; wait(60); 2 }\n\
         @get(\"/ok\") fn ok() -> Int { wait(0.01); 1 }",
    );
    is_late(&server, "/wait");
    is_late(&server, "/caught");
    assert_eq!(server.get("/ok"), (200, "1".into()));
}

#[test]
fn a_handler_that_waits_for_another_server_ends_with_its_time() {
    // It takes connections, because the system does that, and never answers.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = silent.local_addr().unwrap().to_string();
    let code = format!(
        "@get(\"/http\") @limit(\"time\", \"300 ms\") fn h() -> Str {{ get(\"http://{at}/\").body }}\n\
         @get(\"/caught\") @limit(\"time\", \"300 ms\") fn c() -> Str {{ match try {{ get(\"http://{at}/\").body }} {{ Ok(t) => t, Err(e) => e }} }}\n\
         @get(\"/read\") @limit(\"time\", \"300 ms\") fn r() -> Int {{ let c = connect(\"{at}\"); c.read(10).len() }}\n\
         @get(\"/ok\") fn ok() -> Int {{ 1 }}"
    );
    let allow = format!("--allow-net={at}");
    let server = start_allowed(project(), &format!("net(\"{at}\")"), &[&allow], &code);
    for path in ["/http", "/caught", "/read"] {
        is_late(&server, path);
    }
    assert_eq!(server.get("/ok").0, 200);
}

#[cfg(unix)]
#[test]
fn a_handler_that_waits_for_a_program_ends_with_its_time() {
    let code = "@get(\"/run\") @limit(\"time\", \"300 ms\") fn r() -> Str { exec(\"sleep\", [\"60\"]).out }\n\
                @get(\"/ok\") fn ok() -> Int { 1 }";
    let server = start_allowed(project(), "exec(\"sleep\")", &["--allow-exec=sleep"], code);
    is_late(&server, "/run");
    assert_eq!(server.get("/ok").0, 200);
}

/// A request that ran out of time in the middle of a transaction leaves the database as it was, and free for the next one. The time can end
/// inside of one operation, which is left in another way than between two.
#[test]
fn a_transaction_ends_with_the_time_of_its_request() {
    let code = "\
struct Store { db: Db }
@singleton fn store() -> Store {
  let db = sqlite(\"shop.db\");
  db.run(\"create table if not exists t(n integer)\");
  Store { db }
}
fn twice() -> Json { let mut a: Json = [1]; for i in 0..60 { a = [a, a]; } a }
@get(\"/between\") @limit(\"time\", \"300 ms\") fn b(s: Store) -> Int {
  s.db.transaction(|tx| { tx.run(\"insert into t values (1)\"); while true {} });
  1
}
@get(\"/inside\") @limit(\"time\", \"300 ms\") fn i(s: Store) -> Int {
  s.db.transaction(|tx| { tx.run(\"insert into t values (2)\"); let same = twice() == twice(); });
  1
}
@get(\"/waiting\") @limit(\"time\", \"300 ms\") fn w(s: Store) -> Int {
  s.db.transaction(|tx| { tx.run(\"insert into t values (3)\"); wait(60); });
  1
}
@get(\"/add\") fn add(s: Store) -> Int { s.db.transaction(|tx| { tx.run(\"insert into t values (4)\"); }); s.db.one(\"select sum(n) from t\").or(0) }
";
    let server = start_allowed(project(), "read, write", &[], code);
    let mut sum = 0;
    for path in ["/between", "/waiting", "/inside"] {
        is_late(&server, path);
        sum += 4;
        assert_eq!(server.get("/add"), (200, sum.to_string()), "after {path}");
    }
}

/// A `par_map` that runs on the thread of the server is left by unwinding when the time ends inside of one of its operations. What it had
/// set for itself must not stay: the answer still has to be written, and the time of later requests still counts.
#[test]
fn the_time_can_end_inside_of_a_par_map() {
    let server = start(
        "fn twice() -> Json { let mut a: Json = [1]; for i in 0..60 { a = [a, a]; } a }\n\
         @get(\"/map\") @limit(\"time\", \"300 ms\") fn m() -> Int { [1].par_map(|x| twice() == twice()).len() }\n\
         @controller(\"/c\") @limit(\"time\", \"300 ms\") struct Quick { n: Int }\n\
         @ws(\"/c/live\") fn live(ws: WebSocket) {\n\
           while let Some(t) = ws.recv() { let same = [1].par_map(|x| twice() == twice()); }\n\
         }\n\
         @get(\"/wait\") @limit(\"time\", \"300 ms\") fn w() -> Int { wait(60); 1 }",
    );
    is_late(&server, "/map");
    let mut ws = super::ecosystem::ws_connect(server.1, "/c/live", "dGhlIHNhbXBsZSBub25jZQ==");
    ws_write_client_frame(&mut ws, 1, b"go", [1, 2, 3, 4]);
    assert_eq!(ws_read_server_frame(&mut ws), (8, 1011u16.to_be_bytes().to_vec()));
    is_late(&server, "/wait");
}
