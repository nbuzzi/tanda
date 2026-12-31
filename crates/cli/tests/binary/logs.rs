//! `log_info` and its kin, with the real command.
use super::security::Server;
use super::{project, put, tanda};

/// Standard error without the times
fn written(err: &str) -> Vec<String> {
    err.lines()
        .map(|line| {
            let (time, rest) = line.split_once(' ').expect(line);
            assert!(time.len() == 24 && time.starts_with("20") && time.ends_with('Z'), "{line}");
            rest.to_string()
        })
        .collect()
}

#[test]
fn lines_have_a_level_and_go_to_standard_error() {
    let dir = project();
    let code = r#"log_debug("no"); log_info("a"); log_warn("b"); log_error("c"); log_level("warn"); log_info("no"); log_warn("d");
log_level("debug"); log_debug("e"); log_level("off"); log_error("no"); print("out")"#;
    let out = tanda(dir.path(), &["-e", code]);
    assert_eq!((out.code, out.out.as_str()), (0, "out\n"), "{}", out.err);
    assert_eq!(written(&out.err), ["INFO a", "WARN b", "ERROR c", "WARN d", "DEBUG e"]);
    let out = tanda(dir.path(), &["-e", "log_level(\"loud\")"]);
    assert!(out.code != 0 && out.err.contains("R001") && out.err.contains("debug, info, warn, error, off"), "{}", out.err);
    // A text that looks like a path is no reason to ask for anything.
    let out = tanda(dir.path(), &["-e", "log_info(\"../../etc\")"]);
    assert_eq!((out.code, written(&out.err)), (0, vec!["INFO ../../etc".to_string()]));
}

#[test]
fn a_function_of_the_program_keeps_its_name() {
    let dir = project();
    put(dir.path(), "a.tanda", "fn log_info(a: Int, b: Int) -> Int { a + b }\nfn session_file() -> Int { 1 }\nfn web_tick() -> Int { 2 }\nprint(log_info(1, 2) + session_file() + web_tick())");
    let out = tanda(dir.path(), &["a.tanda"]);
    assert_eq!((out.code, out.out.as_str(), out.err.as_str()), (0, "6\n", ""));
}

#[test]
fn what_a_visitor_sends_cannot_begin_a_line() {
    let dir = project();
    let code = r#"@get("/") fn home(req: HttpRequest) -> Str { log_info(f"asked by {req.query["name"]}"); "ok" }"#;
    put(dir.path(), "srv.tanda", &format!("needs listen\nimport web;\n{code}\nweb_serve(\"127.0.0.1:0\")\n"));
    let server = Server::logged(dir.path(), &["srv.tanda"]);
    let name = "a%0A2000-01-01T00:00:00.000Z%20ERROR%20forged%0D%1B%5B2J%E2%80%A8x%E2%80%AEy";
    assert_eq!(server.ask("GET", &format!("/?name={name}"), "").2, "\"ok\"");
    let line = server.logged_line("asked by");
    assert!(line.ends_with("INFO asked by a\\n2000-01-01T00:00:00.000Z ERROR forged\\r\\u{1b}[2J\\u{2028}x\\u{202e}y"), "{line:?}");
    assert!(!server.logs().iter().any(|line| line.starts_with("2000-")), "{:?}", server.logs());
}
