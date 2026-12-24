//! The real command, as an agent or a client of the MCP server uses it.
mod cases;

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const FILES: &[(&str, &str)] = &[
    ("sizes.csv", "name,size,owner\na,5000,ann\nb,10,\nc,7000,\n"),
    ("src/a.rs", "const MAX: u32 = 5;\nfn one() { old_name() }\n"),
    ("src/b.rs", "fn two() { old_name() }\n"),
    ("src/lib.rs", "const MAX: Int = 5;\n"),
    ("servers.json", r#"[{"host":"x","port":80},{"host":"y","port":81,"tags":["t"],"extra":1}]"#),
    ("config.json", r#"{"server":{"port":8080},"hosts":["h1","h2"]}"#),
    ("deps.json", r#"[{"name":"big","size":2000},{"name":"small","size":1},{"name":"huge","size":9000,"tag":"x"}]"#),
    ("a.json", r#"{"server":{"port":81}}"#),
    ("b.json", "not json"),
];

fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in FILES {
        put(dir.path(), path, text);
    }
    std::fs::write(dir.path().join("binary.dat"), [0, 159, 146, 150]).unwrap();
    dir
}
fn put(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}
fn get(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

struct Out {
    code: i32,
    out: String,
    err: String,
}
fn tanda(root: &Path, args: &[&str]) -> Out {
    tanda_in(root, args, "")
}
fn tanda_in(root: &Path, args: &[&str], input: &str) -> Out {
    let mut child = command(root, args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // It may end without reading its input.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    Out { code: out.status.code().unwrap(), out: text(out.stdout), err: text(out.stderr) }
}
fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tanda"));
    command.current_dir(root).args(args).env("TANDA_TEST_VALUE", "set").env("LC_ALL", "C").env_remove("TANDA_TEST_NONE");
    command
}
/// Runs a program that ends well, and gives what it showed.
fn good(root: &Path, code: &str) -> String {
    let out = tanda(root, &["-e", code]);
    assert_eq!((out.code, out.err.as_str()), (0, ""), "{code}\n{}", out.out);
    out.out
}

#[test]
fn shows_results() {
    let dir = project();
    let root = dir.path();
    assert_eq!(good(root, "1 + 2"), "3\n");
    assert_eq!(good(root, "\"text\""), "text\n");
    assert_eq!(good(root, "let x = 1;"), "ok\n");
    assert_eq!(good(root, "print(\"a\"); print(2); [1.5, 2.0]"), "a\n2\n1.5\n2.0\n");
    assert_eq!(good(root, "[{a: 1, b: \"x\\ty\"}, {a: 2, b: \"\"}]"), "a\tb\n1\tx\\ty\n2\t\n");
    assert_eq!(good(root, "{\"k\": 1}"), "k\t1\n");
    assert_eq!(good(root, "(1, Some(\"x\"))"), "[1,\"x\"]\n");
    assert_eq!(good(root, "read(\"src/b.rs\")"), "fn two() { old_name() }\n");
    assert_eq!(good(root, "(0..1000).map(|i| i)").lines().last(), Some("... 800 more lines (--all, or take/skip)"));
    assert_eq!(tanda(root, &["--all", "-e", "(0..1000).map(|i| i)"]).out.lines().count(), 1000);
}

#[test]
fn reads_programs_from_everywhere() {
    let dir = project();
    put(dir.path(), "p.tanda", "\u{feff}let x = 20;\r\nx + 1\r\n");
    assert_eq!(tanda(dir.path(), &["p.tanda"]).out, "21\n");
    assert_eq!(tanda_in(dir.path(), &["-"], "1 + 1").out, "2\n");
    let none = tanda(dir.path(), &["none.tanda"]);
    assert_eq!(none.code, 2);
    assert!(none.err.starts_with("tanda: none.tanda: "), "{}", none.err);
    // The folder of the project is not the one of the program
    let other = tempfile::tempdir().unwrap();
    put(other.path(), "q.tanda", "exists(\"sizes.csv\")");
    let root = dir.path().to_str().unwrap();
    assert_eq!(tanda(other.path(), &["--root", root, "q.tanda"]).out, "true\n");
    assert_eq!(tanda(other.path(), &["--root", "nowhere", "q.tanda"]).code, 2);
}

#[test]
fn arguments_and_standard_input() {
    let dir = project();
    let root = dir.path();
    assert_eq!(good(root, "args()"), "[]\n");
    let out = tanda(root, &["-e", "args()", "--json", "--", "a b", "--plan", "", "ñ"]);
    assert_eq!(out.out, "{\"ok\":true,\"value\":[\"a b\",\"--plan\",\"\",\"ñ\"],\"printed\":[],\"changes\":[]}\n");
    put(root, "sum.tanda", "stdin().lines().map(|l| l.int() * args()[0].int()).sum()");
    assert_eq!(tanda_in(root, &["sum.tanda", "--", "10"], "1\n2\n").out, "30\n");
    // Asked for twice it is the same text, and an empty one is not an error.
    assert_eq!(tanda_in(root, &["-e", "stdin() + stdin()"], "x").out, "xx\n");
    assert_eq!(tanda_in(root, &["-e", "stdin().len()"], "").out, "0\n");
    // Here the input was the program.
    let taken = tanda_in(root, &["-"], "stdin()");
    assert!(taken.code == 1 && taken.err.starts_with("R010 1:1 this program has no standard input"), "{}", taken.err);
    // A program that uses the names for itself is not disturbed.
    assert_eq!(good(root, "fn args() -> Int { 3 }\nlet stdin = 4; args() + stdin"), "7\n");
    put(root, "t.tanda", "test \"a\" { assert args() == [\"q\"] }");
    assert_eq!(tanda(root, &["test", "t.tanda", "--", "q"]).code, 0);
    let extra = tanda(root, &["p.tanda", "x.csv"]);
    assert_eq!(
        (extra.code, extra.err.as_str()),
        (2, "tanda: too many arguments: x.csv. What is for the program stands after --, and args() gives it\n")
    );
}

#[test]
fn errors_have_codes_places_and_lines() {
    let dir = project();
    let root = dir.path();
    let failed = tanda(root, &["-e", "print(\"before\");\n  let x = [1][5];"]);
    assert_eq!((failed.code, failed.out.as_str()), (1, "before\n"));
    assert!(failed.err.starts_with("R002 2:"), "{}", failed.err);
    assert!(failed.err.ends_with("\nlet x = [1][5];\n"), "{}", failed.err);
    let refused = tanda(root, &["-e", "print(\"never\");\nlet a: Int = \"x\";\nnothing"]);
    assert_eq!((refused.code, refused.out.as_str()), (2, ""));
    assert!(refused.err.contains("C023 2:") && refused.err.contains("C010 3:1"), "{}", refused.err);
    let broken = tanda(root, &["-e", "let = ;"]);
    assert_eq!((broken.code, &broken.err[..1]), (2, "P"));
    let json: Json = serde_json::from_str(&tanda(root, &["--json", "-e", "[1][5]"]).out).unwrap();
    assert_eq!((&json["ok"], &json["errors"][0]["code"], &json["errors"][0]["line"]), (&json!(false), &json!("R002"), &json!(1)));
    let usage = tanda(root, &["--jsn", "x"]);
    assert_eq!((usage.code, usage.err.as_str()), (2, "tanda: unknown option --jsn, did you mean --json?\n"));
}

#[test]
fn json_output() {
    let dir = project();
    let code = "needs write(\"n.txt\")\nwrite(\"n.txt\", \"a\\nb\\n\"); print(\"p\"); {a: [1, 2], b: 0.5}";
    let json: Json = serde_json::from_str(&tanda(dir.path(), &["--json", "-e", code]).out).unwrap();
    let change = json!({"path": "n.txt", "kind": "create", "added": 2, "removed": 0});
    assert_eq!(json, json!({"ok": true, "value": {"a": [1, 2], "b": 0.5}, "printed": ["p"], "changes": [change]}));
}

#[test]
fn files_change_together_and_come_back() {
    let dir = project();
    let root = dir.path();
    let code = "needs write\nedit(\"src/a.rs\", \"= 5\", \"= 9\");\nwrite(\"new.txt\", \"1\\n2\\n\");\nremove(\"b.json\");";
    let plan = tanda(root, &["plan", "-e", code]);
    assert!(plan.code == 0 && plan.out.contains("-const MAX: u32 = 5;\n+const MAX: u32 = 9;\n"), "{}{}", plan.out, plan.err);
    assert!(!root.join("new.txt").exists());

    let failed = tanda(root, &["-e", &format!("{code} fail(\"no\");")]);
    assert_eq!(failed.code, 1);
    assert!(!root.join("new.txt").exists() && get(root, "src/a.rs").contains("= 5"));

    let mut lines: Vec<String> = good(root, code).lines().map(String::from).collect();
    lines.sort();
    assert_eq!(lines, ["+ new.txt +2", "- b.json -1", "~ src/a.rs +1 -1"]);
    assert_eq!(get(root, "new.txt"), "1\n2\n");
    let undone = tanda(root, &["undo"]);
    assert_eq!((undone.code, undone.out.lines().count()), (0, 3), "{}{}", undone.out, undone.err);
    assert!(!root.join("new.txt").exists() && get(root, "src/a.rs").contains("= 5") && get(root, "b.json") == "not json");
}

#[test]
fn nothing_is_allowed_unless_it_is_said() {
    let dir = project();
    let root = dir.path();
    let code = "needs exec(\"git\")\nexec(\"git\", [\"--version\"]).out";
    let refused = tanda(root, &["-e", code]);
    assert!(refused.code == 1 && refused.err.starts_with("R011"), "{}", refused.err);
    let allowed = tanda(root, &["--allow-exec=git", "-e", code]);
    assert!(allowed.code == 0 && allowed.out.starts_with("git version"), "{}", allowed.err);
    let write = "needs write\nwrite(\"x\", \"y\");";
    assert_eq!(tanda(root, &["--read-only", "-e", write]).code, 1);
    let other = tempfile::tempdir().unwrap();
    let path = other.path().to_str().unwrap().replace('\\', "/");
    let outside = format!("needs write\nwrite(\"{path}/x\", \"y\");");
    assert_eq!(tanda(root, &["-e", &outside]).code, 1);
    let allowed = tanda(root, &["--allow-write", &path, "-e", &outside]);
    assert_eq!((allowed.code, get(other.path(), "x").as_str()), (0, "y"), "{}", allowed.err);
}

#[test]
fn an_error_after_a_program_ran_takes_back_the_files() {
    let dir = project();
    let root = dir.path();
    let code = "needs write, exec\nwrite(\"x\", \"y\"); exec(\"git\", [\"--version\"]); fail(\"later\");";
    let failed = tanda(root, &["--allow-exec", "-e", code]);
    assert_eq!(failed.code, 1);
    assert!(failed.err.starts_with("R008") && failed.err.ends_with("already ran: git; what it did is not taken back\n"), "{}", failed.err);
    assert!(!root.join("x").exists());
}

#[test]
fn checks_and_repairs() {
    let dir = project();
    let root = dir.path();
    let code = "write(\"x.txt\", \"y\");\n";
    put(root, "p.tanda", &format!("\u{feff}{code}"));
    let refused = tanda(root, &["check", "p.tanda"]);
    assert!(
        refused.code == 2 && refused.err.starts_with("C060") && refused.err.contains(" fix: needs write(\"x.txt\")"),
        "{}",
        refused.err
    );
    assert_eq!(get(root, "p.tanda"), format!("\u{feff}{code}"));
    let fixed = tanda(root, &["check", "--fix", "p.tanda"]);
    assert_eq!((fixed.code, fixed.out.as_str()), (0, "ok\n"), "{}", fixed.err);
    let text = get(root, "p.tanda");
    assert!(text.starts_with("\u{feff}needs write(\"x.txt\")") && text.ends_with(code), "{text}");
    assert_eq!(tanda(root, &["check", "--json", "p.tanda"]).out, "{\"ok\":true}\n");
    assert!(!root.join("x.txt").exists());
}

#[test]
fn runs_tests() {
    let dir = project();
    let root = dir.path();
    let code = "needs write\nprint(\"never\");\ntest \"good\" { write(\"t\", \"1\"); assert exists(\"t\") }\ntest \"bad\" { print(\"seen\"); assert 1 + 1 == 3 }";
    let out = tanda(root, &["test", "-e", code]);
    assert_eq!(out.code, 1);
    assert!(out.out.starts_with("FAILED bad\nseen\nR005 4:") && out.out.ends_with("\n1 passed, 1 failed\n"), "{}{}", out.out, out.err);
    assert!(!root.join("t").exists());
}

#[test]
fn runs_one_test() {
    let dir = project();
    let root = dir.path();
    let code = "test \"one, two\" { print(1) }\ntest \"bad\" { assert false }\ntest \"last\" { fail(\"no\") }";
    let out = tanda(root, &["test", "--only", "one, two", "-e", code]);
    assert_eq!((out.code, out.out.as_str()), (0, "1 passed, 0 failed\n"), "{}", out.err);
    let out = tanda(root, &["--json", "test", "--only=bad", "--only=one, two", "-e", code]);
    let json: Json = serde_json::from_str(&out.out).unwrap();
    assert_eq!((out.code, &json["tests"][0]["name"], &json["tests"][1]["name"]), (1, &json!("one, two"), &json!("bad")));
    let none = tanda(root, &["test", "--only", "lost", "-e", code]);
    assert_eq!((none.code, none.err.as_str()), (2, "tanda: no test \"lost\", did you mean \"last\"?\n"));
}

#[test]
fn errors_can_begin_with_the_file() {
    let dir = project();
    let root = dir.path();
    put(root, "my files/a.tanda", "let x: Int = 1;\nx.nothing()\n");
    put(root, "my files/b.tanda", "test \"t\" { assert 1 == 2 }\n[1][5]\n");
    let err = |args: &[&str]| tanda(root, &[&["--file-names"], args].concat()).err;
    for args in [&["check", "my files/a.tanda"][..], &["my files/a.tanda"], &["plan", "my files/a.tanda"], &["test", "my files/a.tanda"]] {
        assert!(err(args).starts_with("my files/a.tanda:2:3: C0"), "{args:?} {}", err(args));
    }
    assert!(err(&["my files/b.tanda"]).starts_with("my files/b.tanda:2:1: R002 "), "{}", err(&["my files/b.tanda"]));
    let tests = tanda(root, &["--file-names", "test", "my files/b.tanda"]).out;
    assert!(tests.starts_with("FAILED t\nmy files/b.tanda:1:"), "{tests}");
}

#[test]
fn formats() {
    let dir = project();
    let root = dir.path();
    put(root, "p.tanda", "\u{feff}let x=1;\r\n\r\n\r\nx+1 // sum\r\n");
    let bad = tanda(root, &["fmt", "--check", "p.tanda"]);
    assert_eq!((bad.code, bad.out.as_str(), bad.err.as_str()), (1, "", "not formatted; tanda fmt FILE does it\n"));
    assert_eq!(tanda(root, &["fmt", "p.tanda"]).out, "formatted p.tanda\n");
    assert_eq!(get(root, "p.tanda"), "\u{feff}let x = 1;\r\n\r\nx + 1 // sum\r\n");
    for args in [&["fmt", "p.tanda"][..], &["fmt", "p.tanda", "--check"]] {
        let out = tanda(root, args);
        assert_eq!((out.code, out.out.as_str()), (0, "ok\n"));
    }
    assert_eq!(tanda_in(root, &["fmt", "-"], "f( 1,2 )").out, "f(1, 2)\n");
    assert_eq!(tanda(root, &["fmt", "--json", "-e", "1+1"]).out, "{\"ok\":true,\"formatted\":false,\"text\":\"1 + 1\\n\"}\n");
    put(root, "q.tanda", "let x=;");
    let refused = tanda(root, &["fmt", "q.tanda"]);
    assert!(refused.code == 2 && refused.err.starts_with("P0"), "{}", refused.err);
    assert_eq!(get(root, "q.tanda"), "let x=;");
}

#[test]
fn time_is_limited() {
    let dir = project();
    let start = Instant::now();
    let out = tanda(dir.path(), &["--seconds", "1", "-e", "let mut x = 0; loop { x = (x + 1) % 7; }"]);
    assert!(out.code == 1 && out.err.starts_with("R009"), "{}", out.err);
    assert!(start.elapsed() < Duration::from_secs(8));
}

/// Nothing that a program contains may end the process without an answer.
#[test]
fn deep_programs_do_not_crash() {
    let dir = project();
    for (open, middle, close) in
        [("(", "1", ")"), ("[", "", "]"), ("-", "1", ""), ("{", "1", "}"), ("f(", "1", ")"), ("if true {", "", "}")]
    {
        let code = format!("{}{middle}{}", open.repeat(20000), close.repeat(20000));
        let out = tanda_in(dir.path(), &["-"], &code);
        assert!((0..=2).contains(&out.code), "{open}: {} {}", out.code, out.err);
    }
    let out = tanda_in(dir.path(), &["-"], &"[".repeat(200));
    let wanted = "P006 1:200 this is nested more than 200 deep, use a `let` or a function for a part of it\n";
    assert!(out.code == 2 && out.err.starts_with(wanted), "{}", out.err);
    let out = tanda(dir.path(), &["-e", "fn f(n: Int) -> Int { f(n + 1) + 1 }\nf(0)"]);
    assert!(out.code == 1 && out.err.starts_with("R009"), "{}", out.err);
}

// ---- The texts for agents

/// The programs of a text, with whether they may run here: what needs the network or programs is only checked.
fn programs() -> Vec<String> {
    let guide = include_str!("../../../../GUIDE.md").replace("\r\n", "\n");
    let mut all: Vec<String> = guide.split("```tanda\n").skip(1).map(|part| part.split("\n```").next().unwrap().to_string()).collect();
    assert!(all.len() >= 6);
    // In the description of the tool, the examples are the paragraphs between the first and the list of rules.
    let tool = include_str!("../../src/tool.txt").replace("\r\n", "\n");
    let examples = tool.split("\n\n").skip(1).take_while(|part| !part.starts_with("- ")).map(String::from);
    let before = all.len();
    all.extend(examples);
    assert!(all.len() >= before + 2);
    all
}

#[test]
fn every_example_works() {
    for code in programs() {
        let dir = project();
        put(dir.path(), "p.tanda", &code);
        let checked = tanda(dir.path(), &["check", "p.tanda"]);
        assert_eq!((checked.code, checked.err.as_str()), (0, ""), "{code}");
        if !code.contains("needs exec") && !code.contains("exec(") {
            let out = tanda(dir.path(), &["p.tanda"]);
            assert_eq!((out.code, out.err.as_str()), (0, ""), "{code}");
            assert_eq!(tanda(dir.path(), &["test", "p.tanda"]).code, 0, "{code}");
        }
    }
}

#[test]
fn the_guide_is_short() {
    let dir = tempfile::tempdir().unwrap();
    let out = tanda(dir.path(), &["guide"]).out;
    assert!(out.starts_with("# tanda"));
    // About 3.6 characters are one token.
    assert!(out.len() < 9000, "{} characters", out.len());
}

// ---- MCP

struct Session {
    child: Child,
    out: BufReader<ChildStdout>,
}
impl Session {
    fn start(root: &Path, options: &[&str]) -> Session {
        let mut args = vec!["mcp"];
        args.extend(options);
        let mut child = command(root, &args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut session = Session { child, out };
        session.send(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
        );
        assert_eq!(session.next()["result"]["protocolVersion"], "2025-06-18");
        session
    }
    fn send(&mut self, id: i64, method: &str, params: Json) {
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    }
    fn next(&mut self) -> Json {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    /// The text of the answer, and whether it is an error.
    fn call(&mut self, name: &str, args: Json) -> (String, bool) {
        self.send(9, "tools/call", json!({"name": name, "arguments": args}));
        let answer = self.next();
        assert_eq!(answer["id"], 9);
        let result = &answer["result"];
        assert_eq!(result["content"].as_array().unwrap().len(), 1);
        (result["content"][0]["text"].as_str().unwrap().to_string(), result["isError"] == true)
    }
    fn end(mut self) -> i32 {
        drop(self.child.stdin.take());
        self.child.wait().unwrap().code().unwrap_or(-1)
    }
}

#[test]
fn a_session() {
    let dir = project();
    let root = dir.path();
    let mut session = Session::start(root, &["--allow-exec=git"]);
    session.send(2, "tools/list", json!({}));
    let tools = session.next()["result"]["tools"].clone();
    assert_eq!(tools.as_array().unwrap().len(), 2);
    assert!(tools[0]["description"].as_str().unwrap().contains("exec git"));

    assert_eq!(session.call("tanda", json!({"code": "[1, 2]"})), ("1\n2".into(), false));
    let code = "needs write(\"n\")\nwrite(\"n\", \"x\\n\");";
    let (plan, _) = session.call("tanda", json!({"code": code, "plan": true}));
    assert!(plan.contains("+x") && !root.join("n").exists(), "{plan}");
    assert_eq!(session.call("tanda", json!({"code": code})), ("+ n +1".into(), false));
    assert_eq!(session.call("tanda_undo", json!({})), ("- n -1".into(), false));
    assert!(!root.join("n").exists());

    let (text, failed) = session.call("tanda", json!({"code": "print(1);\n[1][5]"}));
    assert!(failed && text.starts_with("1\nR002 2:"), "{text}");
    let (text, failed) = session.call("tanda", json!({"code": "let x: Int = \"\";"}));
    assert!(failed && text.starts_with("C023 1:"), "{text}");
    assert_eq!(session.call("tanda", json!({"code": "1", "root": "/"})), ("tanda has no argument root; it takes: code, plan".into(), true));
    assert!(session.call("tanda", json!({"plan": true})).1);
    assert!(session.call("tanda", json!({"code": "1", "plan": "yes"})).1);
    assert!(session.call("tanda_undo", json!({"x": 1})).1);
    assert_eq!(session.end(), 0);
}

#[test]
fn a_long_run_does_not_block_and_the_end_of_the_input_waits_for_it() {
    let dir = project();
    let mut session = Session::start(dir.path(), &["--seconds", "2"]);
    let code = "needs write\nwrite(\"x\", \"1\"); loop { }";
    session.send(5, "tools/call", json!({"name": "tanda", "arguments": {"code": code}}));
    session.send(6, "ping", json!({}));
    assert_eq!(session.next()["id"], 6);
    drop(session.child.stdin.take());
    let answer = session.next();
    assert_eq!((&answer["id"], &answer["result"]["isError"]), (&json!(5), &json!(true)));
    assert_eq!(session.end(), 0);
    assert!(!dir.path().join("x").exists());
}

#[cfg(unix)]
mod signals {
    use super::*;

    fn signal(child: &Child, name: &str) {
        assert!(Command::new("kill").args([name, &child.id().to_string()]).status().unwrap().success());
    }
    fn wait_for(path: &Path) {
        let start = Instant::now();
        while !path.exists() {
            assert!(start.elapsed() < Duration::from_secs(20), "{} never came", path.display());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// Its change is on disk because a program was started, and then it goes on.
    const CODE: &str = "needs write, exec\nwrite(\"x\", \"1\"); exec(\"touch\", [\"started\"]); loop { }";

    #[test]
    fn a_stopped_run_takes_back_its_files() {
        for name in ["-INT", "-TERM"] {
            let dir = project();
            let child = command(dir.path(), &["--allow-exec", "-e", CODE]).stderr(Stdio::piped()).spawn().unwrap();
            wait_for(&dir.path().join("started"));
            assert!(dir.path().join("x").exists());
            signal(&child, name);
            let out = child.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(130), "{}", String::from_utf8_lossy(&out.stderr));
            assert!(!dir.path().join("x").exists());
        }
    }

    #[test]
    fn a_stopped_server_takes_back_its_files() {
        let dir = project();
        let mut session = Session::start(dir.path(), &["--allow-exec"]);
        session.send(5, "tools/call", json!({"name": "tanda", "arguments": {"code": CODE}}));
        wait_for(&dir.path().join("started"));
        signal(&session.child, "-TERM");
        assert_eq!(session.child.wait().unwrap().code(), Some(130));
        assert!(!dir.path().join("x").exists());
    }

    #[test]
    fn a_cancelled_call_takes_back_its_files() {
        let dir = project();
        let mut session = Session::start(dir.path(), &["--allow-exec", "--seconds", "20"]);
        session.send(5, "tools/call", json!({"name": "tanda", "arguments": {"code": CODE}}));
        wait_for(&dir.path().join("started"));
        let line = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 5}});
        writeln!(session.child.stdin.as_mut().unwrap(), "{line}").unwrap();
        let start = Instant::now();
        while dir.path().join("x").exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(session.call("tanda", json!({"code": "1"})), ("1".into(), false));
        signal(&session.child, "-TERM");
        session.child.wait().unwrap();
    }
}

#[test]
fn ide_server_answers_and_ends_with_its_input() {
    let dir = project();
    let mut child = command(dir.path(), &["ide-server"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut input, mut lines) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()).lines());
    let mut ask = |message: Json| -> Json {
        writeln!(input, "{message}").unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    let hello = ask(json!({"id": 1, "method": "hello", "params": {"protocols": [1]}}));
    assert_eq!(hello["result"]["tanda"], env!("CARGO_PKG_VERSION"));
    let texts = ask(json!({"id": 2, "method": "texts.get", "params": {"language": "es"}}));
    assert_eq!(texts["result"]["texts"]["error.E_CANCELLED"], "Detenido.");
    drop(input);
    assert!(lines.next().is_none());
    assert_eq!(child.wait().unwrap().code(), Some(0));
}
