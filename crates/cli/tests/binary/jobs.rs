//! Functions with `@every`: in a `test` with `web_tick`, and in a server with the real command.
use super::security::Server;
use super::{project, put, tanda};
use std::time::{Duration, Instant};

fn passes(code: &str, tests: usize) {
    let dir = project();
    put(dir.path(), "a.tanda", code);
    let out = tanda(dir.path(), &["test", "a.tanda"]);
    assert_eq!((out.code, out.out), (0, format!("{tests} passed, 0 failed\n")), "{}", out.err);
}

const COUNT: &str = r#"
import web;
struct Log { lines: Shared<[Str]> }
@singleton fn log_of() -> Log { Log { lines: shared([]) } }
@get("/lines") fn lines(log: Log) -> [Str] { log.lines.get() }
fn seen() -> Str { web_ask("GET", "/lines", "", {:}).body }
"#;

#[test]
fn web_tick_runs_each_job_as_often_as_a_server_would() {
    let jobs = r#"
@every("30 s") fn half(log: Log) { log.lines.push("h") }
@every("1 min") fn whole(log: Log) { log.lines.push("m") }
test "in the order of their times, and as declared at the same time" {
    web_tick(0); web_tick(29); assert(seen() == "[]");
    web_tick(1); assert(seen() == "[\"h\"]");
    web_tick(60);
    assert(seen() == "[\"h\",\"h\",\"m\",\"h\"]", seen());
}
test "each test begins at the beginning" { web_tick(59); assert(seen() == "[\"h\"]") }
"#;
    passes(&[COUNT, jobs].concat(), 2);
}

/// The checker numbers the functions anew when it makes those of generic ones.
#[test]
fn a_job_is_the_function_that_has_the_annotation() {
    let jobs = r#"
fn first<T>(items: [T]) -> T { items[0] }
fn twice<T>(x: T) -> [T] { [x, x] }
@every("1 s") fn job(log: Log) { log.lines.push(first(twice("job"))) }
fn other() -> Str { "other" }
@every("2 s") fn second(log: Log) { log.lines.push(first(["second"])) }
test "both" { web_tick(2); assert(seen() == "[\"job\",\"job\",\"second\"]", seen()) }
"#;
    passes(&[COUNT, jobs].concat(), 1);
}

#[test]
fn a_job_that_fails_is_said_and_takes_nothing_else_with_it() {
    let jobs = r#"
@every("1 s") fn bad(log: Log) -> Result<(), Str> { log.lines.push("bad"); Err("no\ndisk") }
@every("1 s") fn worse(log: Log) { log.lines.push("worse"); let none: [Int] = []; print(none[3]) }
@every("1 s") fn good(log: Log) { log.lines.push("good") }
test "all run, and the error names the first" {
    match try { web_tick(2) } {
        Ok(_) => fail("nothing was said"),
        Err(why) => assert(why.contains("job bad: it gave Err(no\\ndisk)") && !why.contains("\n"), why),
    }
    assert(seen() == "[\"bad\",\"worse\",\"good\",\"bad\",\"worse\",\"good\"]", seen());
}
"#;
    passes(&[COUNT, jobs].concat(), 1);
}

/// As in the lines of `log_info`: nobody who chose a part of the message can show it in another order than it has.
#[test]
fn a_job_that_fails_cannot_turn_the_text_around() {
    let jobs = "
@every(\"1 s\") fn bad() -> Result<(), Str> { Err(\"a\u{202e}b\u{2067}c\u{200f}d\") }
test \"escaped\" {
    let why = match try { web_tick(1) } { Ok(_) => \"\", Err(why) => why };
    assert(why.contains(r\"a\\u{202e}b\\u{2067}c\\u{200f}d\"), why);
}
";
    passes(&[COUNT, jobs].concat(), 1);
}

#[test]
fn a_job_has_the_services_that_a_test_puts_there() {
    let jobs = r#"
struct Name { text: Str }
@singleton fn name() -> Name { Name { text: "real" } }
struct Stamp { text: Str }
@scoped fn stamp(n: Name, log: Log) -> Stamp { log.lines.push("made"); Stamp { text: n.text } }
@every("1 s") fn say(s: Stamp, again: Stamp, log: Log) { log.lines.push(s.text) }
test "a @scoped one is made once for each run" {
    web_use(Name { text: "fake" });
    web_tick(2);
    assert(seen() == "[\"made\",\"fake\",\"made\",\"fake\"]", seen());
}
"#;
    passes(&[COUNT, jobs].concat(), 1);
}

#[test]
fn web_tick_has_limits() {
    let jobs = r#"
@every("100 ms") fn often() {}
test "limits" {
    assert((try { web_tick(-1) }).is_err());
    assert((try { web_tick(40000000) }).is_err());
}
"#;
    passes(&[COUNT, jobs].concat(), 1);
    // A limit ends the test, as every R009 does.
    let dir = project();
    put(dir.path(), "a.tanda", &[COUNT, "@every(\"100 ms\") fn often() {}\ntest \"a year\" { web_tick(31622400) }\n"].concat());
    let out = tanda(dir.path(), &["test", "a.tanda"]);
    assert!(out.code != 0 && out.out.contains("R009") && out.out.contains("more than 10000 times"), "{}{}", out.out, out.err);
}

fn number(server: &Server, path: &str) -> i64 {
    server.ask("GET", path, "").2.parse().unwrap()
}

/// Asks again and again until the answer is this large.
fn reaches(server: &Server, path: &str, least: i64) {
    let end = Instant::now() + Duration::from_secs(30);
    while number(server, path) < least {
        assert!(Instant::now() < end, "{path} stays below {least}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

const RUNS: &str = r#"
struct Runs { n: Shared<Int> }
@singleton fn runs() -> Runs { Runs { n: shared(0) } }
@get("/runs") fn count(r: Runs) -> Int { r.n.get() }
"#;

#[test]
fn a_server_runs_its_jobs_and_outlives_those_that_fail() {
    let dir = project();
    let jobs = r#"
@every("200 ms") fn tick(r: Runs) { r.n.update(|n| n + 1); }
@every("200 ms") fn broken() { write("made.txt", "x"); fail("boom\nforged line") }
@every("200 ms") fn keeps() { write("good.txt", "x"); save() }
@get("/files") fn files() -> [Bool] { [exists("made.txt"), exists("good.txt")] }
"#;
    let code = ["needs listen, write\nimport web;\n", RUNS, jobs, "web_serve(\"127.0.0.1:0\")\n"].concat();
    put(dir.path(), "srv.tanda", &code);
    let server = Server::start(dir.path(), "srv.tanda");
    reaches(&server, "/runs", 4);
    let printed = server.printed("job broken");
    // What a failed job wrote is taken back, and what one saved stays.
    assert_eq!(server.ask("GET", "/files", "").2, "[false,true]");
    assert!(printed.lines().any(|line| line.starts_with("R008 job broken: ") && line.contains("boom\\nforged line")), "{printed}");
    assert!(!printed.lines().any(|line| line.starts_with("forged")), "{printed}");
}

#[test]
fn runs_that_were_missed_are_not_made_up_for() {
    let dir = project();
    let jobs = r#"@every("100 ms") fn slow(r: Runs) { wait(0.4); r.n.update(|n| n + 1); }"#;
    let began = Instant::now();
    let server = Server::of(dir.path(), &[RUNS, jobs].concat());
    reaches(&server, "/runs", 3);
    let runs = number(&server, "/runs");
    // One run takes 0.4 s, and requests are answered between two of them.
    assert!(runs as u128 <= began.elapsed().as_millis() / 400 + 1, "{runs} runs in {:?}", began.elapsed());
}

#[test]
fn requests_side_by_side_do_not_keep_a_job_waiting_forever() {
    let dir = project();
    let code = r#"
@every("100 ms") fn tick(r: Runs) { r.n.update(|n| n + 1); }
@get("/slow") fn slow() -> Int { wait(0.1); 1 }
"#;
    put(dir.path(), "srv.tanda", &format!("needs listen\nimport web;\n{RUNS}{code}\nweb_serve(\"127.0.0.1:0\")\n"));
    let server = Server::with(dir.path(), &["--workers", "4", "srv.tanda"], &[]);
    server.printed("can run beside others");
    std::thread::scope(|scope| {
        let server = &server;
        let until = Instant::now() + Duration::from_secs(3);
        for _ in 0..8 {
            scope.spawn(move || {
                while Instant::now() < until {
                    assert_eq!(server.ask("GET", "/slow", "").2, "1");
                }
            });
        }
    });
    assert!(number(&server, "/runs") >= 5, "{}", number(&server, "/runs"));
}
