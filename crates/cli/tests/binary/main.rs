//! The real command, as an agent or a client of the MCP server uses it.
#[cfg(any(all(windows, target_arch = "x86_64"), target_os = "linux"))]
mod bodies;
mod build;
mod cases;
mod ecosystem;
#[cfg(unix)]
mod ends;
mod files;
mod jobs;
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
mod libraries;
mod logs;
mod memory;
mod migrations;
mod security;
mod server;
mod signin;
mod slow_clients;
mod tests;
mod tokens;
mod uploads;
mod views;
mod workers;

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

/// Never on Windows, where a window would open on the screen of whoever runs the tests.
#[cfg(unix)]
#[test]
fn a_window_needs_a_screen() {
    let dir = project();
    let code = "needs window\nwindow(\"a\", 10, 10).show()";
    let mut command = command(dir.path(), &["--allow-window", "-e", code]);
    let out = command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").output().unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.starts_with("R012 2:1 there is no screen for a window: "), "{text}");
}

/// No window opens here: the name is looked at before.
#[test]
fn a_renderer_that_is_not_there_is_an_error_and_not_another_one() {
    let dir = project();
    let run = |args: &[&str], renderer: &str| {
        let out = command(dir.path(), args).env("TANDA_RENDERER", renderer).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap())
    };
    let code = "needs window\ngl_show(gl_open(\"a\", 64, 64))";
    let (status, text) = run(&["--allow-window", "-e", code], "dx13");
    assert!(status == Some(1) && text.starts_with("R012 2:9 TANDA_RENDERER can be gl") && text.contains("\"dx13\""), "{text}");
    if !cfg!(windows) {
        let (status, text) = run(&["--allow-window", "-e", code], "dx12");
        assert!(status == Some(1) && text.starts_with("R012 2:9 DirectX 12 is only on Windows"), "{text}");
    }
    // Who may not open a window hears of that, and a `test` opens none, whatever draws.
    let (_, text) = run(&["-e", code], "dx13");
    assert!(text.starts_with("R011"), "{text}");
    put(dir.path(), "game.tanda", "needs window\ntest \"a\" { let w = gl_open(\"a\", 64, 64); assert(gl_show(w) == 0.0); }\n");
    let (status, text) = run(&["test", "--allow-window", "game.tanda"], "dx13");
    assert_eq!(status, Some(0), "{text}");
}

/// Never on Windows, where it would be heard by whoever runs the tests.
#[cfg(all(unix, not(target_vendor = "apple")))]
#[test]
fn a_program_goes_on_without_sound() {
    let dir = project();
    let empty = tempfile::tempdir().unwrap();
    let run = |code: &str, options: &[&str]| {
        let mut command = command(dir.path(), &[options, &["--allow-sound", "-e", code]].concat());
        for name in ["PULSE_SERVER", "PULSE_RUNTIME_PATH", "PULSE_COOKIE"] {
            command.env_remove(name);
        }
        // Where a server would be found
        let out = command.env("XDG_RUNTIME_DIR", empty.path()).env("HOME", empty.path()).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
    };
    let begin = "needs sound\nlet p = tone(\"sine\", 440, 0.05).play(1);\n";
    let note = "note: nothing was heard: ";
    let (code, out, err) = run(&format!("{begin}p.finish(); \"done\""), &[]);
    assert!(code == Some(0) && err.is_empty() && out.starts_with(note) && out.ends_with("\ndone\n"), "{out}{err}");
    assert_eq!(out.lines().count(), 2, "only once: {out}");
    // After an error too, and it is not the error.
    let (code, out, err) = run(&format!("{begin}fail(\"no\")"), &[]);
    assert!(code == Some(1) && out.starts_with(note) && err.starts_with("R008 3:1 no"), "{out}{err}");
    let (code, _, err) = run(&format!("{begin}tone(\"sine\", 440, 9).play(1).finish()"), &["--seconds", "1"]);
    assert!(code == Some(1) && err.starts_with("R009") && err.contains("more than 1 s"), "{err}");
}

/// A server for sound that hangs: nobody accepts, and the queue in front of it is full, so that even `connect` does not come back.
#[cfg(target_os = "linux")]
#[test]
fn a_server_for_sound_that_hangs_holds_no_program() {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    let (dir, run) = (project(), tempfile::tempdir().unwrap());
    let socket = run.path().join("native");
    let listener = UnixListener::bind(&socket).unwrap();
    // SAFETY: no pointer, and the socket is open. It makes the queue as short as it can be.
    assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
    let _first = UnixStream::connect(&socket).unwrap();
    let code = "needs sound\nfor i in 0..6 { tone(\"sine\", 440, 0.3).play(1).finish(); }\n\"done\"";
    let mut command = command(dir.path(), &["--allow-sound", "--seconds", "100", "-e", code]);
    let out = command.env_remove("PULSE_COOKIE").env("PULSE_SERVER", format!("unix:{}", socket.display())).output().unwrap();
    let (text, err) = (String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap());
    assert!(out.status.success() && err.is_empty(), "{text}{err}");
    // Which of the two comes first depends on the computer.
    let why = ["the system for sound does not answer", "there is no sound on this computer"];
    assert!(why.iter().any(|why| text.starts_with(&format!("note: nothing was heard: {why}"))) && text.ends_with("\ndone\n"), "{text}");
}

/// Everything with a sound that plays. What makes one is a case in `effects.txt`.
#[test]
fn no_sound_changes_inside_of_par_map() {
    let dir = project();
    let calls = ["p.volume(0.5);", "p.side(1.0);", "p.stop();", "let x = p.is_playing();", "p.finish();", "p.close();"];
    for call in calls.into_iter().chain(["s.play(1);", "s.play_loop(1);"]) {
        let begin = "needs sound\ntest \"a\" {\n  let s = tone(\"sine\", 440, 1);\n  let p = s.play(1);\n  p.volume(1);";
        put(dir.path(), "a.tanda", &format!("{begin}\n  print([1, 2].par_map(|n| {{ {call} n }}));\n}}\n"));
        let Out { code, out, err } = tanda(dir.path(), &["test", "a.tanda"]);
        let why = out.lines().find(|line| line.starts_with("R011 6:")).unwrap_or_default();
        assert!(code == 1 && why.contains("no sound can be played inside of par_map"), "{call}: {out}{err}");
    }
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

/// The value of the program is written before its files, so when that takes too long nothing has changed.
#[test]
fn time_is_limited_for_the_value_too() {
    let dir = project();
    let source = "needs write\nwrite(\"a\", \"b\"); let mut a: Json = [1]; for i in 0..60 { a = [a, a]; } a";
    // As JSON it is refused for its size, which may be sooner.
    for (more, want) in [(&[][..], "it took more than 1 s to write the value"), (&["--json"], "R009")] {
        let start = Instant::now();
        let out = tanda(dir.path(), &[more, &["--seconds", "1", "-e", source]].concat());
        let text = out.out + &out.err;
        assert!(out.code == 1 && text.contains(want), "{text:.300}");
        assert!(start.elapsed() < Duration::from_secs(20) && !dir.path().join("a").exists(), "{:?}", start.elapsed());
    }
}

/// What was saved stays, and what came after it is not written.
#[test]
fn a_value_that_takes_too_long_comes_after_save() {
    let dir = project();
    let source = "needs write\nwrite(\"a\", \"1\"); save(); write(\"b\", \"1\"); let mut a: Json = [1]; for i in 0..60 { a = [a, a]; } a";
    let out = tanda(dir.path(), &["--seconds", "1", "-e", source]);
    assert!(out.code == 1 && out.err.contains("to write the value") && out.err.contains("already saved"), "{} {}", out.out, out.err);
    assert!(dir.path().join("a").exists() && !dir.path().join("b").exists());
    assert_eq!(tanda(dir.path(), &["undo"]).code, 0);
    assert!(!dir.path().join("a").exists());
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

/// A run that wrote over an edit of somebody else, after one with another file
fn run_over_an_edit(root: &Path) {
    use tanda_core::{Effect, Host, Need, Value};
    put(root, "old", "0");
    assert_eq!(tanda(root, &["-e", "needs write(\"old\")\nwrite(\"old\", \"1\");"]).code, 0);
    let options = tanda_host::Options { root: root.into(), exec: tanda_host::Allow::All, ..Default::default() };
    let host = tanda_host::LocalHost::new(options).unwrap();
    host.declare(&[Effect::Write, Effect::Exec].map(|effect| Need { effect, scope: vec![] })).unwrap();
    let write = |text: &str| host.call("write", &[Value::str("p"), Value::str(text)], &[]).unwrap();
    let program =
        || host.call("exec", &[Value::str(env!("CARGO_BIN_EXE_tanda")), Value::list(vec![Value::str("--version")])], &[]).unwrap();
    write("A");
    program();
    put(root, "p", "by hand");
    program();
    write("C");
    host.commit().unwrap();
}

/// Undo goes past a run only after somebody could read why. A pipe that nobody reads would not do here: a program that another test is
/// starting in this moment still has its other end.
#[cfg(target_os = "linux")]
#[test]
fn a_refusal_that_could_not_be_written_is_said_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run_over_an_edit(root);
    let full = || std::fs::File::options().write(true).open("/dev/full").unwrap();
    for json in [false, true] {
        let args: &[&str] = if json { &["undo", "--json"] } else { &["undo"] };
        let mut undo = command(root, args);
        let undo = if json { undo.stdout(full()) } else { undo.stderr(full()) };
        assert_eq!((undo.status().unwrap().code(), get(root, "old").as_str()), (Some(1), "1"));
    }
    let mut server = command(root, &["mcp"]).stdin(Stdio::piped()).stdout(full()).spawn().unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "tanda_undo", "arguments": {}}});
    writeln!(server.stdin.take().unwrap(), "{call}").unwrap();
    server.wait().unwrap();

    let said = tanda(root, &["undo"]);
    assert!(said.code == 1 && said.err.contains("the next undo goes past that run"), "{}", said.err);
    assert_eq!(get(root, "old"), "1");
    let done = tanda(root, &["undo"]);
    assert_eq!((done.code, get(root, "old").as_str(), get(root, "p").as_str()), (0, "0", "C"), "{}", done.err);
}

#[test]
fn a_refusal_is_said_once_by_the_server() {
    let dir = tempfile::tempdir().unwrap();
    run_over_an_edit(dir.path());
    let mut session = Session::start(dir.path(), &[]);
    let (text, failed) = session.call("tanda_undo", json!({}));
    assert!(failed && text.contains("the next undo goes past that run"), "{text}");
    // That is noted after the answer went out, so a call right behind it may come too early.
    let end = Instant::now() + Duration::from_secs(60);
    while session.call("tanda_undo", json!({})).1 {
        assert!(Instant::now() < end);
    }
    assert_eq!(get(dir.path(), "old"), "0");
    assert_eq!(session.end(), 0);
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
    let (text, failed) = session.call("tanda", json!({"code": "needs net\nget(\"https://api.github.com/\").status"}));
    let wanted = "R011 2:1 cannot reach api.github.com: the user has not allowed it; the option --allow-net=api.github.com:443 allows it\n";
    assert!(failed && text.starts_with(wanted), "{text}");
    assert_eq!(
        session.call("tanda", json!({"code": "1", "root": "/"})),
        ("tanda has no argument root; it takes: code, plan, trace".into(), true)
    );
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

/// Two processes that know nothing of each other
#[test]
fn two_runs_at_once_lose_nothing() {
    let dir = project();
    put(dir.path(), "n", "0\n");
    let code = "needs write\nlet mut done = 0;\nfor _ in 1..=60 { match try { write(\"n\", f\"{read(\"n\").trim().int() + 1}\\n\"); save() } { Ok(_) => { done += 1; } Err(_) => {} } }\ndone";
    let start = || command(dir.path(), &["-e", code]).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
    let both = [start(), start()].map(|child| String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap());
    let sum: u32 = both.iter().map(|out| out.lines().next().unwrap().parse::<u32>().unwrap_or_else(|_| panic!("{out}"))).sum();
    assert_eq!(get(dir.path(), "n"), format!("{sum}\n"), "{both:?}");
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
        for name in ["-INT", "-TERM", "-HUP"] {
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

    /// Every way to wait for others, without a limit of time and with every way to stop it. `N` is the port of a listener that does nothing.
    #[test]
    fn a_run_that_waits_for_others_can_be_stopped() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port().to_string();
        let line = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 5}});
        for waits in [
            "listen(\"0\").accept().read(1)",
            "connect(\"127.0.0.1:N\").read(1)",
            "let s = connect(\"127.0.0.1:N\"); loop { s.write(\"x\".repeat(1000000)); }",
            "listen_udp(\"0\").receive().1",
            "[1, 2].par_map(|i| if i == 1 { listen(\"0\").accept().read(1) } else { listen_udp(\"0\").receive().1 })",
        ] {
            let waits = waits.replace('N', &port);
            let code = format!("needs write, exec, listen, net\nwrite(\"x\", \"1\"); exec(\"touch\", [\"started\"]);\n{waits}");
            let options = ["--allow-exec", "--allow-listen", "--allow-net", "--seconds", "0"];
            for name in ["-INT", "-TERM"] {
                let dir = project();
                let child = command(dir.path(), &[&options[..], &["-e", &code]].concat()).stderr(Stdio::piped()).spawn().unwrap();
                wait_for(&dir.path().join("started"));
                signal(&child, name);
                let (code, text) = end(child);
                assert_eq!(code, Some(130), "{waits}: {text}");
                assert!(!dir.path().join("x").exists(), "{waits}");
            }
            let dir = project();
            let mut session = Session::start(dir.path(), &options);
            session.send(5, "tools/call", json!({"name": "tanda", "arguments": {"code": code}}));
            wait_for(&dir.path().join("started"));
            writeln!(session.child.stdin.as_mut().unwrap(), "{line}").unwrap();
            assert_eq!(session.call("tanda", json!({"code": "1"})), ("1".into(), false), "{waits}");
            // The server only ends when no run is left.
            assert_eq!(session.end(), 0, "{waits}");
            assert!(!dir.path().join("x").exists(), "{waits}");
        }
    }

    /// What was saved stays, and the rest is taken back, whatever the program waits for.
    #[test]
    fn a_server_that_saved_is_stopped() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        for waits in ["listen(\"0\").accept().read(1)".into(), format!("connect(\"127.0.0.1:{port}\").read(1)")] {
            let dir = project();
            let code = format!("needs write, exec, listen, net\nwrite(\"kept\", \"1\"); save(); write(\"x\", \"1\"); exec(\"touch\", [\"started\"]);\n{waits}");
            let args = ["--allow-exec", "--allow-listen", "--allow-net", "--seconds", "0", "-e", &code];
            let child = command(dir.path(), &args).stderr(Stdio::piped()).spawn().unwrap();
            wait_for(&dir.path().join("started"));
            signal(&child, "-TERM");
            let (code, text) = end(child);
            assert!(code == Some(130) && text.contains("already saved, and not taken back:\n+ kept +1"), "{waits}: {code:?} {text}");
            assert!(dir.path().join("kept").exists() && !dir.path().join("x").exists(), "{waits}");
        }
    }

    /// Whoever sends and sends must not hold up the end of the process.
    #[test]
    fn many_others_do_not_hold_up_a_stop() {
        use std::io::{BufRead, BufReader};
        let dir = project();
        let code = "needs listen\nlet l = listen(\"0\"); print(l.port()); let mut all: [Tcp] = [];
for i in 0..30 { let s = l.accept(); if i < 15 { all += [s]; } else { s.close(); } }
print(\"all\"); l.accept()";
        let args = ["--allow-listen", "--seconds", "0", "-e", code];
        let mut child = command(dir.path(), &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let port: u16 = lines.next().unwrap().unwrap().parse().unwrap();
        let send = |_| {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            std::thread::spawn(move || {
                while s.write(&[b'x'; 100]).is_ok() {
                    std::thread::sleep(Duration::from_millis(1))
                }
            })
        };
        let all: Vec<_> = (0..30).map(send).collect();
        assert_eq!(lines.next().unwrap().unwrap(), "all");
        let start = Instant::now();
        signal(&child, "-TERM");
        assert_eq!(end(child).0, Some(130));
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        all.into_iter().for_each(|sends| sends.join().unwrap());
    }

    /// The accept loop of a server, and clients that never end their line
    #[cfg(target_os = "linux")]
    #[test]
    fn lines_without_end_leave_no_memory_behind() {
        use std::io::{BufRead, BufReader, Read};
        let dir = project();
        let code = "needs listen\nlet l = listen(\"0\"); print(l.port());
loop { let s = l.accept(); match try { s.read_line() } { Ok(_) => s.write(\"a line\"), Err(e) => s.write(e) }; s.close(); }";
        let args = ["--allow-listen", "--seconds", "0", "-e", code];
        let mut child = command(dir.path(), &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let port: u16 = lines.next().unwrap().unwrap().parse().unwrap();
        let long = vec![b'x'; (1 << 20) + 1];
        let visit = || {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(&long).unwrap();
            let mut said = String::new();
            s.read_to_string(&mut said).unwrap();
            assert_eq!(said, "the other side sent more than 1 MB without the end of a line");
        };
        let peak = || {
            let text = std::fs::read_to_string(format!("/proc/{}/status", child.id())).unwrap();
            let line = text.lines().find_map(|line| line.strip_prefix("VmHWM:")).unwrap();
            line.trim().trim_end_matches(" kB").parse::<usize>().unwrap()
        };
        (0..20).for_each(|_| visit());
        let first = peak();
        (0..1000).for_each(|_| visit());
        let more = peak() - first;
        println!("{first} kB, and {more} kB more");
        assert!(more < 8 << 10, "{first} kB, and after a thousand clients {more} kB more");
        signal(&child, "-TERM");
        assert_eq!(end(child).0, Some(130));
    }

    /// The run takes back its files by itself when its wait ends, or the stop does it. Whoever does, what stays is told.
    #[test]
    fn a_stop_says_what_could_not_be_taken_back() {
        let code = "needs write, exec, listen\nwrite(\"x\", \"1\"); exec(\"touch\", [\"started\"]); listen(\"0\").accept()";
        for _ in 0..8 {
            let dir = project();
            let args = ["--allow-exec", "--allow-listen", "--seconds", "0", "-e", code];
            let child = command(dir.path(), &args).stderr(Stdio::piped()).spawn().unwrap();
            wait_for(&dir.path().join("started"));
            std::thread::sleep(Duration::from_millis(50));
            std::fs::write(dir.path().join("x"), "another").unwrap();
            signal(&child, "-INT");
            let (code, text) = end(child);
            assert!(code == Some(130) && text.starts_with("tanda: stopped; ") && text.contains('x'), "{code:?} {text}");
            assert_eq!(get(dir.path(), "x"), "another");
        }
    }

    /// The program could catch an error that only came from the stop, and say so after it was stopped.
    #[test]
    fn a_program_says_nothing_after_it_was_stopped() {
        let code = "needs write, exec, listen\nlet l = listen(\"0\"); exec(\"touch\", [\"started\"]);
loop { match try { l.accept() } { Ok(s) => s.close(), Err(e) => print(e) } }";
        for _ in 0..8 {
            let dir = project();
            let args = ["--allow-exec", "--allow-listen", "--seconds", "0", "-e", code];
            let child = command(dir.path(), &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            wait_for(&dir.path().join("started"));
            signal(&child, "-INT");
            let out = child.wait_with_output().unwrap();
            let text = String::from_utf8_lossy(&out.stderr);
            assert!(text.starts_with("tanda: stopped") && !text.contains("R0"), "{text}");
            assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stdout)), (Some(130), "".into()));
        }
    }

    /// The server of the page about the network, in both languages
    #[test]
    fn the_server_of_the_website_stays() {
        use std::net::TcpStream;
        let pages = [
            include_str!("../../../../site/src/content/docs/programs-and-network.mdx"),
            include_str!("../../../../site/src/content/docs/es/programs-and-network.mdx"),
        ];
        for page in pages {
            let page = page.replace("\r\n", "\n");
            let code = page.split_once("title=\"visits.tanda\"\n").unwrap().1.split_once("```").unwrap().0;
            // Any free port, and it says which
            let first = "let server = listen(\"8080\");\n";
            assert!(code.contains(first));
            let code = code.replace(first, &format!("{first}print(server.port());\n")).replace("\"8080\"", "\"0\"");
            let dir = project();
            let args = ["--allow-listen=0", "--seconds", "0", "-e", &code];
            let mut child = command(dir.path(), &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let port: u16 = lines.next().unwrap().unwrap().parse().unwrap();
            let visit = |name: &[u8]| {
                let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                s.write_all(name).unwrap();
                let mut answer = String::new();
                BufReader::new(s).read_line(&mut answer).unwrap();
                answer
            };
            assert_eq!(visit(b"Ana\n"), "hello Ana, visit 1\n");
            assert_eq!(get(dir.path(), "visits.txt"), "Ana\n");
            // One that sends no text gets no answer, and the server goes on.
            assert_eq!(visit(b"\xff\n"), "");
            assert!(lines.next().unwrap().unwrap().contains("not text"));
            assert_eq!(visit("Ñandú\n".as_bytes()), "hello Ñandú, visit 2\n");
            signal(&child, "-TERM");
            assert_eq!(end(child).0, Some(130));
            assert_eq!(get(dir.path(), "visits.txt"), "Ana\nÑandú\n");
        }
    }

    fn end(child: Child) -> (Option<i32>, String) {
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8(out.stderr).unwrap())
    }
    fn stays(dir: &Path, code: &str) -> Child {
        let args = ["--allow-exec", "--seconds", "0", "-e", code];
        command(dir, &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }

    #[test]
    fn a_stop_says_what_stays() {
        let dir = project();
        let code =
            "needs write, exec\nwrite(\"a\", \"1\\n\"); save(); write(\"x\", \"1\\n\"); exec(\"touch\", [\"started\"]); loop { wait(100) }";
        let child = stays(dir.path(), code);
        wait_for(&dir.path().join("started"));
        signal(&child, "-TERM");
        let text = "tanda: stopped\nalready ran: touch; what it did is not taken back\nalready saved, and not taken back:\n+ a +1\n";
        assert_eq!(end(child), (Some(130), text.into()));
        assert!(!dir.path().join("x").exists() && get(dir.path(), "a") == "1\n");
    }

    #[test]
    fn a_stop_ends_the_programs_that_were_started() {
        let dir = project();
        let child = stays(dir.path(), "needs exec\nexec(\"sh\", [\"-c\", \"sleep 600 & echo $! > new; mv new pid; wait\"])");
        wait_for(&dir.path().join("pid"));
        signal(&child, "-INT");
        assert_eq!(end(child).0, Some(130));
        ends(&get(dir.path(), "pid"));
    }

    /// Waits until the process with this number is gone.
    fn ends(pid: &str) {
        let alive = || {
            let state = Command::new("ps").args(["-o", "stat=", "-p", pid.trim()]).output().unwrap().stdout;
            !state.is_empty() && !state.starts_with(b"Z")
        };
        let start = Instant::now();
        while alive() {
            assert!(start.elapsed() < Duration::from_secs(20), "{pid} still runs");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Only the program itself: what it started in turn is beyond what Linux offers for this.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_program_ends_with_a_run_that_is_killed() {
        let dir = project();
        let mut child = stays(dir.path(), "needs exec\nexec(\"sh\", [\"-c\", \"echo $$ > new; mv new pid; exec sleep 600\"])");
        wait_for(&dir.path().join("pid"));
        child.kill().unwrap();
        child.wait().unwrap();
        ends(&get(dir.path(), "pid"));
    }

    /// `timeout` and a terminal that closes may send the same stop to the process and to its group.
    #[test]
    fn two_stops_at_the_same_moment_are_one() {
        for _ in 0..10 {
            let dir = project();
            let child = stays(dir.path(), CODE);
            wait_for(&dir.path().join("started"));
            for name in ["-TERM", "-INT", "-HUP", "-TERM"] {
                // It may have ended already.
                let _ = Command::new("kill").args([name, &child.id().to_string()]).stderr(Stdio::null()).status();
            }
            let (code, err) = end(child);
            assert!(code == Some(130) && err.starts_with("tanda: stopped, no file was changed"), "{code:?} {err}");
            assert!(!dir.path().join("x").exists());
        }
    }

    /// A shell starts `tanda ... &` of a script so that Ctrl+C does not reach it.
    #[test]
    fn signals_that_were_ignored_at_the_start_stay_ignored() {
        for name in ["INT", "TERM", "HUP"] {
            let dir = project();
            let code = "needs write\nwrite(\"up\", \"\"); save(); while !exists(\"go\") { wait(0.01); }\n7";
            let mut quiet = Command::new("sh");
            quiet.args(["-c", &format!("trap '' {name}; exec \"$0\" \"$@\""), env!("CARGO_BIN_EXE_tanda"), "--seconds", "0", "-e", code]);
            let child = quiet.current_dir(dir.path()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            wait_for(&dir.path().join("up"));
            signal(&child, &format!("-{name}"));
            std::thread::sleep(Duration::from_millis(300)); // it would end in this time, and a slow computer only finds less
            std::fs::write(dir.path().join("go"), "").unwrap();
            let out = child.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{name}: {}", String::from_utf8_lossy(&out.stderr));
            assert!(String::from_utf8_lossy(&out.stdout).starts_with("7\n"));
        }
    }

    /// Each file may only have so many bytes, so writing stops in the middle, as on a full disk.
    #[test]
    fn a_disk_that_is_full_changes_nothing() {
        let dir = project();
        put(dir.path(), "a", "old");
        let code = "needs write\nwrite(\"b\", \"1\"); write(\"a\", \"x\".repeat(1000000));\nmatch try { save() } { Ok(_) => { print(\"?\"); } Err(e) => { print(e); } }\nwrite(\"a\", \"new\"); save(); 7";
        let mut small = Command::new("sh");
        small.args(["-c", "trap '' XFSZ; ulimit -f 200; exec \"$0\" \"$@\"", env!("CARGO_BIN_EXE_tanda"), "-e", code]);
        let out = small.current_dir(dir.path()).stdin(Stdio::null()).output().unwrap();
        let (text, err) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && text.contains("cannot write a: ") && text.contains("\n7\n"), "{text}{err}");
        // What was pending beside it was not lost.
        assert_eq!((get(dir.path(), "a"), get(dir.path(), "b")), ("new".into(), "1".into()));
        let left = std::fs::read_dir(dir.path()).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains("tmp"));
        assert_eq!(left.count(), 0);
        assert_eq!(tanda(dir.path(), &["undo"]).code, 0);
        assert_eq!(get(dir.path(), "a"), "old");
    }

    #[test]
    fn without_a_limit_of_time_lines_come_out_at_once() {
        use std::io::{BufRead, BufReader};
        let dir = project();
        let mut child = stays(dir.path(), "print(\"one\"); loop { wait(100) }");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        assert_eq!(line, "one\n");
        signal(&child, "-TERM");
        assert_eq!(end(child), (Some(130), "tanda: stopped, no file was changed\n".into()));
    }

    /// Nobody reads, so the first stop cannot even say its line.
    #[test]
    fn the_second_stop_ends_at_once() {
        let dir = project();
        let tanda = env!("CARGO_BIN_EXE_tanda");
        let script = format!("exec '{tanda}' --seconds 0 -e 'write(\"up\", \"\"); save(); loop {{ print(\"x\".repeat(1000)) }}' 2>&1");
        let script = script.replace("-e '", "-e 'needs write\n");
        let mut child = Command::new("sh").current_dir(dir.path()).args(["-c", &script]).stdout(Stdio::piped()).spawn().unwrap();
        wait_for(&dir.path().join("up"));
        std::thread::sleep(Duration::from_millis(200)); // for the pipe to be full; without that the test still holds
        let start = Instant::now();
        let status = loop {
            signal(&child, "-INT");
            std::thread::sleep(Duration::from_millis(20));
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
        };
        assert_eq!(status.code(), Some(130));
    }

    #[test]
    fn a_cancelled_loop_without_a_limit_ends() {
        let dir = project();
        let mut session = Session::start(dir.path(), &["--seconds", "0"]);
        let code = "needs write\nwrite(\"up\", \"\"); save(); loop { }";
        session.send(5, "tools/call", json!({"name": "tanda", "arguments": {"code": code}}));
        wait_for(&dir.path().join("up"));
        let line = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 5}});
        writeln!(session.child.stdin.as_mut().unwrap(), "{line}").unwrap();
        // The end of the input waits for every call.
        assert_eq!(session.end(), 0);
    }

    /// The only copy of a file moves from one name to the other, and the run is killed at any moment.
    #[test]
    fn a_killed_run_loses_no_file() {
        let dir = project();
        let text = "the only copy\n".repeat(20000);
        put(dir.path(), "d/a", &text);
        let code = "needs write\nloop { if exists(\"d\") { rename(\"d\", \"e\"); } else { rename(\"e\", \"d\"); } save(); write(\"up\", \"\"); save(); remove(\"up\"); }";
        for round in 0..12 {
            let _ = std::fs::remove_file(dir.path().join("up"));
            let mut child = stays(dir.path(), code);
            wait_for(&dir.path().join("up"));
            std::thread::sleep(Duration::from_millis(round * 5));
            child.kill().unwrap();
            child.wait().unwrap();
            let there = |name: &str| std::fs::read_to_string(dir.path().join(name)).is_ok_and(|now| now == text);
            assert!(there("d/a") || there("e/a"), "round {round}");
            let more = "needs write\nfor i in 1..=25 { write(\"other\", f\"{i}\"); save(); }\nif exists(\"d/a\") && exists(\"e/a\") { remove_all(\"e\"); }\nfor f in [\"d\", \"e\"] { if exists(f) && !exists(f\"{f}/a\") { remove_all(f); } }";
            let done = tanda(dir.path(), &["-e", more]);
            assert_eq!(done.code, 0, "{}", done.err);
            assert!(there("d/a") || there("e/a"), "round {round}, after more saves");
        }
    }

    /// B writes while the program that A started still runs.
    #[test]
    fn undo_of_two_runs_that_overlap() {
        let dir = project();
        put(dir.path(), "x", "0\n");
        let code = "needs write, exec\nwrite(\"x\", \"a\\n\"); exec(\"sh\", [\"-c\", \"touch started; until [ -e go ]; do sleep 0.02; done\"]); write(\"z\", \"a\");";
        let mut a = stays(dir.path(), code);
        wait_for(&dir.path().join("started"));
        assert_eq!(tanda(dir.path(), &["-e", "needs write\nwrite(\"x\", \"b\\n\"); write(\"y\", \"b\");"]).code, 0);
        put(dir.path(), "go", "");
        assert!(a.wait().unwrap().success());
        let first = tanda(dir.path(), &["undo", "--json"]);
        assert!(first.code == 0 && first.out.contains("\"note\":\"note: 1 newer run was passed over"), "{} {}", first.out, first.err);
        assert_eq!((get(dir.path(), "x"), dir.path().join("y").exists()), ("a\n".into(), false));
        let second = tanda(dir.path(), &["undo"]);
        assert_eq!(second.code, 0, "{}", second.err);
        assert_eq!((get(dir.path(), "x"), dir.path().join("z").exists()), ("0\n".into(), false));
    }

    /// Two files that only change together, and the run is killed at any moment.
    #[test]
    fn a_killed_run_leaves_whole_files_and_undo_works() {
        let dir = project();
        let code = "needs write\nlet mut n = 0;\nloop { n += 1; let text = f\"{n}\\n\".repeat(5000); write(\"one\", text); write(\"two\", text); save(); }";
        let same = |text: &str| text.lines().count() == 5000 && text.lines().all(|line| Some(line) == text.lines().next());
        for round in 0..12 {
            let _ = std::fs::remove_file(dir.path().join("one"));
            let _ = std::fs::remove_file(dir.path().join("two"));
            let _ = std::fs::remove_dir_all(dir.path().join(".tanda"));
            let mut child = stays(dir.path(), code);
            wait_for(&dir.path().join("two"));
            std::thread::sleep(Duration::from_millis(round * 7));
            child.kill().unwrap();
            child.wait().unwrap();
            for name in ["one", "two"] {
                assert!(same(&get(dir.path(), name)), "{name} is half written");
            }
            let undo = tanda(dir.path(), &["undo"]);
            assert_eq!(undo.code, 0, "{}", undo.err);
            let text = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default();
            assert_eq!(text("one"), text("two"), "after undo");
        }
    }
}

/// The variables of the real environment. A connection to the proxy would wait in its listener.
/// A proxy speaks HTTP, so `connect` goes to its target itself, and the proxy hears nothing of it.
#[test]
fn connections_do_not_go_through_a_proxy() {
    let (proxy, server) = (std::net::TcpListener::bind("127.0.0.1:0").unwrap(), std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    let port = |of: &std::net::TcpListener| of.local_addr().unwrap().port();
    let (dir, code) = (project(), format!("needs net\nlet s = connect(\"127.0.0.1:{}\"); s.read_line()", port(&server)));
    let mut command = command(dir.path(), &[&format!("--allow-net=127.0.0.1:{}", port(&server)), "-e", &code]);
    command.env_remove("NO_PROXY").env_remove("no_proxy");
    for name in ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY", "http_proxy"] {
        command.env(name, format!("http://127.0.0.1:{}", port(&proxy)));
    }
    let child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    server.accept().unwrap().0.write_all(b"direct\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!((String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)), ("direct\n".into(), "".into()));
    proxy.set_nonblocking(true).unwrap();
    assert_eq!(proxy.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn a_proxy_of_the_environment_has_to_be_allowed() {
    let dir = project();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let names = ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "NO_PROXY", "no_proxy"];
    for name in &names[..6] {
        let mut command =
            command(dir.path(), &["--allow-net=allowed.invalid", "-e", "needs net(\"allowed.invalid\")\nget(\"http://allowed.invalid/\")"]);
        for other in names {
            command.env_remove(other);
        }
        let out = command.env(name, format!("http://ana:secret@127.0.0.1:{port}")).output().unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.starts_with("R011 2:1 cannot reach allowed.invalid through the proxy") && !err.contains("secret"), "{name}: {err}");
        assert!(err.contains(&format!("the option --allow-net=127.0.0.1:{port} allows it")), "{name}: {err}");
        assert!(listener.accept().is_err(), "{name}: nothing was sent");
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

/// What a run touched, by name, when that is asked for.
#[test]
fn a_trace_says_what_a_run_touched() {
    let dir = project();
    let root = dir.path();
    put(root, "secret.txt", "hidden contents\n");
    let code = "needs write(\"out\"), env(\"TANDA_TRACED\")\nlet v = env(\"TANDA_TRACED\");\nwrite(\"out/a\", read(\"secret.txt\"));\nsearch(\"src/*.rs\", \"one\").len()";
    let plain = tanda(root, &["--allow-env=TANDA_TRACED", "-e", code]);
    assert!(plain.code == 0 && !plain.out.contains("trace") && plain.err.is_empty(), "{}{}", plain.out, plain.err);

    let traced = tanda(root, &["--trace", "--allow-env=TANDA_TRACED", "-e", code]);
    let without_time = traced.err.rsplit_once("trace: ").unwrap();
    assert_eq!(without_time.0, "trace: read secret.txt, src/a.rs, src/b.rs, src/lib.rs\ntrace: env TANDA_TRACED\n", "{}", traced.err);
    assert!(without_time.1.trim_end().ends_with(" ms"), "{}", traced.err);

    let json: Json =
        serde_json::from_str(&tanda(root, &["--json", "--trace", "-e", "needs write\nwrite(\"b\", read(\"secret.txt\"));"]).out).unwrap();
    assert_eq!(json["trace"]["read"], json!(["secret.txt"]));
    assert_eq!(json["trace"]["wrote"], json!(["b"]));
    assert_eq!((&json["trace"]["ran"], &json["trace"]["reached"], &json["trace"]["env"]), (&json!([]), &json!([]), &json!([])));
    assert!(json["trace"]["ms"].is_u64() && !json.to_string().contains("hidden"), "{json}");
    let plain: Json = serde_json::from_str(&tanda(root, &["--json", "-e", "1"]).out).unwrap();
    assert!(plain.get("trace").is_none(), "{plain}");

    // A plan and a failed run wrote nothing.
    for (options, code) in [(&["--plan"][..], "needs write\nwrite(\"c\", \"1\");"), (&[][..], "needs write\nwrite(\"c\", \"1\"); [1][3]")] {
        let mut args = vec!["--json", "--trace"];
        args.extend(options);
        args.extend(["-e", code]);
        let json: Json = serde_json::from_str(&tanda(root, &args).out).unwrap();
        assert_eq!(json["trace"]["wrote"], json!([]), "{json}");
    }

    let mut session = Session::start(root, &[]);
    let (text, _) = session.call("tanda", json!({"code": "read(\"secret.txt\").len()", "trace": true}));
    assert!(text.starts_with("16\ntrace: read secret.txt\ntrace: ") && text.ends_with(" ms"), "{text}");
    assert_eq!(session.call("tanda", json!({"code": "1"})), ("1".into(), false));
    assert!(session.call("tanda", json!({"code": "1", "trace": 1})).1);
    assert_eq!(session.end(), 0);
}

/// Files that somebody else changes while a run goes on are named beside its result.
#[test]
fn a_run_names_what_others_changed_under_it() {
    let dir = project();
    let root = dir.path().to_path_buf();
    let code = "needs write\nlet port = read(\"a.json\");\nwrite(\"ready\", \"\"); save();\nwhile !exists(\"go\") { wait(0.02); }\nwrite(\"out\", port);";
    let note = "note: changed by someone else during the run, after it was read: a.json; what was written may come from the old contents";
    let other = std::thread::spawn({
        let root = root.clone();
        move || {
            let end = Instant::now() + Duration::from_secs(60);
            while !root.join("ready").exists() {
                assert!(Instant::now() < end);
                std::thread::sleep(Duration::from_millis(5));
            }
            put(&root, "a.json", "{}");
            put(&root, "go", "");
        }
    });
    let out = tanda(&root, &["--json", "-e", code]);
    other.join().unwrap();
    let json: Json = serde_json::from_str(&out.out).unwrap();
    assert_eq!((&json["ok"], &json["printed"]), (&json!(true), &json!([note])), "{}", out.out);
}
