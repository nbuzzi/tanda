//! `--workers`: requests whose handlers change nothing run beside others. These tests ask many at once, and try to see something that one at
//! a time would not show. docs/decisions/060-handlers-side-by-side.md says what runs beside what.
use super::ecosystem::sent;
use super::{command, project, put};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

struct Server {
    child: Child,
    port: u16,
    /// The line after `listening`, which says what the threads are used for
    said: String,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_with(needs: &str, options: &[&str], code: &str) -> Server {
    let dir = project();
    put(dir.path(), "srv.tanda", &format!("needs listen{needs}\n{code}\nweb_serve(\"127.0.0.1:0\")\n"));
    let mut args = vec!["--allow-listen=127.0.0.1:0", "--seconds", "0"];
    args.extend(options);
    args.push("srv.tanda");
    let mut child = command(dir.path(), &args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let port = line.trim().strip_prefix("listening http://127.0.0.1:").expect(&line).parse().unwrap();
    let mut said = String::new();
    if options.contains(&"--workers") {
        out.read_line(&mut said).unwrap();
    }
    // What the server prints later is read, so that it never waits for room.
    thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    Server { child, port, said: said.trim().to_string(), _dir: dir }
}

fn start(code: &str) -> Server {
    start_with("", &["--workers", "4"], code)
}

impl Server {
    /// With more patience than `sent` has: a busy computer works on many of these at once.
    fn get(&self, path: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        (head.split_whitespace().nth(1).unwrap().parse().unwrap(), body.to_string())
    }

    /// Asks for each of these paths at the same moment, and gives the answers in the order of the paths.
    fn at_once(&self, paths: &[&str]) -> Vec<(u16, String)> {
        thread::scope(|scope| {
            let all: Vec<_> = paths.iter().map(|path| scope.spawn(move || self.get(path))).collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        })
    }
}

fn ok(body: &str) -> (u16, String) {
    (200, body.to_string())
}

const WAITS: &str = "@get(\"/slow\") fn slow() -> Int { wait(1.5); 1 }\n@get(\"/quick\") fn quick() -> Int { 2 }";

#[test]
fn a_handler_that_waits_holds_up_nobody() {
    let server = start(WAITS);
    assert_eq!(server.said, "4 workers: 2 of 2 routes can run beside others");
    thread::scope(|scope| {
        let slow = scope.spawn(|| server.get("/slow"));
        thread::sleep(Duration::from_millis(300));
        let began = Instant::now();
        assert_eq!(server.get("/quick"), ok("2"));
        assert!(began.elapsed() < Duration::from_millis(900), "{:?}", began.elapsed());
        assert_eq!(slow.join().unwrap(), ok("1"));
    });
    let began = Instant::now();
    assert_eq!(server.at_once(&["/slow"; 4]), vec![ok("1"); 4]);
    assert!(began.elapsed() < Duration::from_millis(4500), "{:?}", began.elapsed());
}

/// Without the option nothing is another way: one after the other, and not a line more.
#[test]
fn without_workers_one_request_runs_at_a_time() {
    let server = start_with("", &[], WAITS);
    let began = Instant::now();
    assert_eq!(server.at_once(&["/slow"; 2]), vec![ok("1"); 2]);
    assert!(began.elapsed() >= Duration::from_secs(3), "{:?}", began.elapsed());
}

/// What must not run beside others: each route here is one of the ways to change something that another request sees. The last two only
/// look, and stand there to show that the count is not simply zero.
#[test]
fn what_changes_something_runs_alone() {
    let code = "\
struct Hits { n: Shared<Int> }
struct Store { db: Db }
struct Signed { key: Str }
@singleton fn hits() -> Hits { Hits { n: shared(0) } }
@singleton fn store() -> Store { Store { db: sqlite(\":memory:\") } }
@scoped fn signed(hits: Hits) -> Signed { hits.n.update(|n| n + 1); Signed { key: \"k\" } }
fn call(f: fn() -> Int) -> Int { f() }
fn note() -> Int { write(\"n.txt\", \"x\"); 1 }
@get(\"/shared\") fn a(h: Hits) -> Int { h.n.get() }
@get(\"/write\") fn b() -> Int { write(\"f.txt\", \"x\"); 1 }
@get(\"/db\") fn c(s: Store) -> Int { s.db.one::<Int>(\"select 1\").or(0) }
@get(\"/limit\") fn d() -> Bool { rate_limit(\"k\", 1, 60) }
@get(\"/session\") fn e(req: HttpRequest) -> HttpResponse { session_start(req, http_text(200, \"\"), {\"user\": \"a\"}, 60) }
@get(\"/value\") fn f() -> Int { call(note) }
@get(\"/lambda\") fn g() -> Int { call(|| { write(\"g.txt\", \"x\"); 1 }) }
@get(\"/deep\") fn h() -> Int { note() }
@get(\"/scoped\") fn i(who: Signed) -> Str { who.key }
@get(\"/cached\") fn j() -> Str { render_html(html_cached(\"k\", 60, || text(\"t\"))) }
@get(\"/looks\") fn k() -> Int { files(\"*\").len() + [1, 2].par_map(|x| x).len() }
@get(\"/plain\") fn l() -> Int { 1 }
";
    let server = start_with(", write", &["--workers", "4"], code);
    // Any call of a value may be one of the two functions that write, so /looks with its par_map is alone too.
    assert_eq!(server.said, "4 workers: 1 of 12 routes can run beside others");
}

/// Each thing that stands around a handler, and what is behind a service, on its own: one that writes keeps its route alone. All of them
/// are called by their names and by nothing else, so no rule about function values does it for them.
#[test]
fn what_stands_around_a_handler_counts_too() {
    let write = "write(\"n.txt\", \"x\");";
    let around = [
        ("guard", format!("fn part(req: HttpRequest) -> Option<HttpResponse> {{ {write} None }}"), "@guard(\"part\")"),
        (
            "filter",
            format!("fn part(e: HttpError, req: HttpRequest) -> HttpResponse {{ {write} http_text(500, \"no\") }}"),
            "@filter(\"part\")",
        ),
        (
            "interceptor",
            format!("fn part(req: HttpRequest, next: fn() -> HttpResponse) -> HttpResponse {{ {write} http_text(200, \"\") }}"),
            "@interceptor(\"part\")",
        ),
    ];
    for (what, part, mark) in around {
        let code = format!("{part}\n@get(\"/a\") {mark} fn a() -> Int {{ 1 }}\n@get(\"/b\") fn b() -> Int {{ 2 }}");
        let server = start_with(", write", &["--workers", "4"], &code);
        assert_eq!(server.said, "4 workers: 1 of 2 routes can run beside others", "{what}");
    }
    let code = format!(
        "struct Low {{ n: Int }}\nstruct High {{ low: Int }}\n@scoped fn low() -> Low {{ {write} Low {{ n: 1 }} }}\n\
         @scoped fn high(low: Low) -> High {{ High {{ low: low.n }} }}\n\
         @get(\"/a\") fn a(h: High) -> Int {{ h.low }}\n@get(\"/b\") fn b() -> Int {{ 2 }}"
    );
    let server = start_with(", write", &["--workers", "4"], &code);
    assert_eq!(server.said, "4 workers: 1 of 2 routes can run beside others", "a service behind a service");
    let code = format!(
        "@check(\"c\") struct A {{ @min(1) n: Int }}\nfn c(a: A) -> {{Str: Str}} {{ {write} {{:}} }}\nstruct B {{ all: [A] }}\nstruct D {{ @min(1) n: Int }}\n\
         @post(\"/a\") fn a(b: B) -> Int {{ 1 }}\n@post(\"/b\") fn b(d: D) -> Int {{ 2 }}\n\
         @get(\"/c\") fn e() -> Int {{ mistakes(D {{ n: 1 }}).len() }}"
    );
    let server = start_with(", write", &["--workers", "4"], &code);
    assert_eq!(server.said, "4 workers: 1 of 3 routes can run beside others", "a function of @check, and one that may ask it");
}

/// A function that is only known when it runs, such as `next` of a middleware, may be any function that the program holds as a value. When
/// all of those only look, the route runs beside others.
#[test]
fn a_middleware_runs_beside_others_when_all_that_it_may_call_only_looks() {
    let code = "\
@controller(\"/\") @middleware(\"mark\") struct App {}
fn mark(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse {
  let mut res = next(req);
  res.headers[\"X-Seen\"] = \"yes\";
  res
}
@get(\"/a\") fn a() -> Int { [1, 2].map(|x| x * 2).len() }
";
    let server = start(code);
    assert_eq!(server.said, "4 workers: 1 of 1 routes can run beside others");
    assert_eq!(server.get("/a"), ok("2"));
    let server = start(&format!("{code}@get(\"/n\") fn n() -> Int {{ let f = |x| shared(x).get(); f(1) }}"));
    assert_eq!(server.said, "4 workers: 0 of 2 routes can run beside others");
}

const COUNTER: &str = "\
struct Hits { n: Shared<Int> }
@singleton fn hits() -> Hits { Hits { n: shared(0) } }
@get(\"/add\") fn add(h: Hits) -> Int { let before = h.n.get(); wait(0.01); h.n.set(before + 1); before + 1 }
@get(\"/look\") fn look() -> Int { wait(0.02); 0 }
@get(\"/total\") fn total(h: Hits) -> Int { h.n.get() }
";

/// `set(get() + 1)` with a wait between: any other request in that moment would lose a change.
#[test]
fn a_counter_loses_nothing() {
    let server = start(COUNTER);
    let paths: Vec<&str> = (0..60).map(|i| if i % 3 == 0 { "/look" } else { "/add" }).collect();
    let answers = server.at_once(&paths);
    let mut counted: Vec<u32> = answers.iter().zip(&paths).filter(|(_, p)| **p == "/add").map(|(a, _)| a.1.parse().unwrap()).collect();
    counted.sort_unstable();
    assert_eq!(counted, (1..=40).collect::<Vec<_>>());
    assert_eq!(server.get("/total"), ok("40"));
}

/// A request that only looks reads a file twice, with a wait between, while others write it and some of those fail after writing. It sees
/// the same text both times, and never what a failed request wrote.
#[test]
fn a_reader_never_sees_a_change_that_is_half_done_or_taken_back() {
    let code = "\
write(\"n.txt\", \"ok 0\");
@get(\"/read\") fn r() -> Str { let a = read(\"n.txt\"); wait(0.02); let b = read(\"n.txt\"); assert(a == b); b }
@get(\"/add\") fn a() -> Int { let n = read(\"n.txt\").split(\" \")[1].parse_int() + 1; write(\"n.txt\", f\"ok {n}\"); n }
@get(\"/fail\") fn f() -> Int { write(\"n.txt\", \"half\"); wait(0.02); fail(\"no\"); 1 }
";
    let code = code.replace("parse_int()", "int().unwrap()");
    let server = start_with(", write", &["--workers", "4"], &code);
    assert_eq!(server.said, "4 workers: 1 of 3 routes can run beside others");
    let paths: Vec<&str> = (0..60).map(|i| ["/read", "/add", "/read", "/fail"][i % 4]).collect();
    for ((status, body), path) in server.at_once(&paths).into_iter().zip(&paths) {
        match *path {
            "/fail" => assert_eq!(status, 500, "{body}"),
            "/read" => assert!(status == 200 && body.starts_with("\"ok "), "{status} {body}"),
            _ => assert_eq!(status, 200, "{body}"),
        }
    }
    assert_eq!(server.get("/read"), ok("\"ok 15\""));
}

/// A handler with a database counts on nobody writing between its `select` and its `update`, also without a transaction, and a
/// transaction that fails is taken back while others are asked.
#[test]
fn databases_are_used_by_one_request_at_a_time() {
    let code = "\
struct Store { db: Db }
@singleton fn store() -> Store {
  let db = sqlite(\"shop.db\");
  db.run(\"create table t(n integer)\");
  db.run(\"insert into t values (0)\");
  Store { db }
}
@get(\"/add\") fn add(s: Store) -> Int {
  let n = s.db.one::<Int>(\"select n from t\").or(0);
  wait(0.005);
  s.db.run(\"update t set n = @n\", {n: n + 1});
  n + 1
}
@get(\"/broken\") fn broken(s: Store) -> Int { s.db.transaction(|tx| { tx.run(\"update t set n = 1000\"); fail(\"no\") }); 1 }
@get(\"/total\") fn total(s: Store) -> Int { s.db.one(\"select n from t\").or(0) }
@get(\"/look\") fn look() -> Int { wait(0.01); 0 }
";
    let server = start_with(", read, write", &["--workers", "4"], code);
    let paths: Vec<&str> = (0..60).map(|i| ["/add", "/broken", "/look"][i % 3]).collect();
    server.at_once(&paths);
    assert_eq!(server.get("/total"), ok("20"));
}

/// Who is signed in is read beside others, and each request gets its own session.
#[test]
fn each_request_reads_its_own_session() {
    let code = "\
@get(\"/in/:name\") fn sign_in(req: HttpRequest, name: Str) -> HttpResponse { session_start(req, http_text(200, \"\"), {\"user\": name}, 60) }
@get(\"/who\") fn who(req: HttpRequest) -> Str { let s = session(req); wait(0.02); s.and_then(|s| s.get(\"user\")).or(\"nobody\") }
@get(\"/out\") fn sign_out(req: HttpRequest) -> HttpResponse { session_end(req, http_text(200, \"\")) }
";
    let server = start(code);
    assert_eq!(server.said, "4 workers: 1 of 3 routes can run beside others");
    let names = ["ana", "bob", "cy", "dee", "eve", "fay"];
    let cookies: Vec<String> = names
        .iter()
        .map(|name| {
            let (_, headers, _) = sent(server.port, "GET", &format!("/in/{name}"), "", "");
            let cookie = super::ecosystem::header_val(&headers, "set-cookie").unwrap();
            format!("Cookie: {}\r\n", cookie.split(';').next().unwrap())
        })
        .collect();
    thread::scope(|scope| {
        for round in 0..48 {
            let (name, cookie, port) = (names[round % 6], &cookies[round % 6], server.port);
            scope.spawn(move || assert_eq!(sent(port, "GET", "/who", cookie, "").2, format!("\"{name}\"")));
        }
    });
    sent(server.port, "GET", "/out", &cookies[0], "");
    assert_eq!(sent(server.port, "GET", "/who", &cookies[0], "").2, "\"nobody\"");
}

/// Each thread has the time of its own request, also when others begin and end meanwhile, and in a `par_map` of it.
#[test]
fn each_request_has_its_own_time() {
    let code = "\
@get(\"/short\") @limit(\"time\", \"300 ms\") fn short() -> Int { wait(60); 1 }
@get(\"/spin\") @limit(\"time\", \"300 ms\") fn spin() -> Int { while true { } 1 }
@get(\"/map\") @limit(\"time\", \"300 ms\") fn map() -> Int { [0, 1].par_map(|x| { wait(if x == 0 { 0.05 } else { 60.0 }); x }).len() }
@get(\"/long\") fn long() -> Int { wait(1.5); 2 }
@get(\"/later\") @limit(\"time\", \"5 s\") fn later() -> Int { wait(0.3); [1].par_map(|x| { wait(0.5); x }).len() }
";
    let server = start_with("", &["--workers", "8"], code);
    let late = (503, r#"{"error":"it took too long"}"#.to_string());
    let paths = ["/long", "/short", "/later", "/spin", "/long", "/map", "/short", "/later"];
    let began = Instant::now();
    for (answer, path) in server.at_once(&paths).into_iter().zip(paths) {
        let right = match path {
            "/long" => ok("2"),
            "/later" => ok("1"),
            _ => late.clone(),
        };
        assert_eq!(answer, right, "{path}");
    }
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
}

/// The limit of memory is of the whole process. A request that hoards gets R009, and the server answers others afterwards.
#[test]
fn a_request_over_the_limit_of_memory_ends_and_the_server_goes_on() {
    let code = "\
@get(\"/hoard\") fn hoard() -> Int { let mut all = [\"x\".repeat(1000000)]; while true { all.push(all[0].upper()); } all.len() }
@get(\"/ok\") fn fine() -> Int { 1 }
";
    let server = start_with("", &["--workers", "4", "--memory", "200"], code);
    for (status, _) in server.at_once(&["/hoard"; 3]) {
        assert_eq!(status, 500);
    }
    assert_eq!(server.at_once(&["/ok"; 8]), vec![ok("1"); 8]);
}

/// Requests that one connection sends at once are answered in their order, also when some run on threads and some alone, and when there
/// are more of them than threads.
#[test]
fn one_connection_is_answered_in_its_order() {
    let server = start(COUNTER);
    let paths = ["/add", "/look", "/total", "/look", "/add", "/total"].repeat(10);
    let mut all = String::new();
    for (at, path) in paths.iter().enumerate() {
        let close = if at + 1 == paths.len() { "Connection: close\r\n" } else { "" };
        all.push_str(&format!("GET {path} HTTP/1.1\r\nHost: a\r\n{close}\r\n"));
    }
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    stream.write_all(all.as_bytes()).unwrap();
    let mut answers = String::new();
    stream.read_to_string(&mut answers).unwrap();
    let bodies: Vec<&str> = answers.split("HTTP/1.1 200 ").skip(1).map(|one| one.split("\r\n\r\n").nth(1).unwrap_or("")).collect();
    let mut count = 0;
    let right: Vec<String> = paths
        .iter()
        .map(|path| {
            count += i32::from(*path == "/add");
            if *path == "/look" {
                "0".to_string()
            } else {
                count.to_string()
            }
        })
        .collect();
    assert_eq!(bodies, right);
}

/// Far more visitors than threads, and some who hang up before their answer.
#[test]
fn many_wait_their_turn_and_some_leave() {
    let server = start("@get(\"/a/:n\") fn a(n: Int) -> Int { wait(0.02); n }");
    for _ in 0..40 {
        let mut gone = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        gone.write_all(b"GET /a/1 HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    }
    thread::scope(|scope| {
        for n in 0..100 {
            let server = &server;
            scope.spawn(move || assert_eq!(server.get(&format!("/a/{n}")), ok(&n.to_string())));
        }
    });
}

/// Requests that only look never stop coming. One that has to run alone still gets its turn, because none begins beside what waits.
#[test]
fn what_runs_alone_is_not_starved() {
    let server = start_with(
        ", write",
        &["--workers", "4"],
        "@get(\"/look\") fn look() -> Int { wait(0.1); 1 }\n@get(\"/write\") fn w() -> Int { write(\"f\", \"\"); 2 }",
    );
    let over = AtomicBool::new(false);
    thread::scope(|scope| {
        for at in 0..6 {
            let (server, over) = (&server, &over);
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(at * 17));
                let began = Instant::now();
                while !over.load(Ordering::Relaxed) && began.elapsed() < Duration::from_secs(8) {
                    server.get("/look");
                }
            });
        }
        thread::sleep(Duration::from_millis(500));
        let began = Instant::now();
        assert_eq!(server.get("/write"), ok("2"));
        over.store(true, Ordering::Relaxed);
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
    });
}

#[test]
fn a_program_with_web_sockets_is_served_one_at_a_time() {
    let server = start("@ws(\"/live\") fn live(ws: WebSocket) { }\n@get(\"/a\") fn a() -> Int { 1 }");
    assert_eq!(server.said, "workers are not used: the program has @ws routes");
    assert_eq!(server.get("/a"), ok("1"));
}

/// A stop while threads work: what was asked is answered, also what still waits for its turn.
#[cfg(unix)]
#[test]
fn a_stop_waits_for_what_the_threads_work_on() {
    let mut server = start("@get(\"/a\") fn a() -> Int { wait(1.0); 1 }");
    let port = server.port;
    let asked: Vec<_> = (0..6).map(|_| thread::spawn(move || sent(port, "GET", "/a", "", "").0)).collect();
    thread::sleep(Duration::from_millis(400));
    let pid = server.child.id().to_string();
    assert!(std::process::Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    for one in asked {
        assert_eq!(one.join().unwrap(), 200);
    }
    assert_eq!(server.child.wait().unwrap().code(), Some(130));
}
