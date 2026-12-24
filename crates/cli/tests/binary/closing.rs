//! Libraries that have a `closing fn`: it is called at every end of a run.
use super::libraries::library::engine;
use super::*;
use tanda_core::{Error, Host};
use tanda_host::{Allow, LocalHost, Options};

const HEAD: &str = "needs write
extern \"./engine\" {
  fn engine_open(log: cstr, name: cstr);
  fn engine_block();
  fn engine_version() -> i32;
  closing fn engine_close();
}
";

/// A project with the library under these names
fn with_engines(names: &[&str]) -> TempDir {
    let dir = project();
    for name in names {
        std::fs::copy(engine(), dir.path().join(format!("{name}{}", std::env::consts::DLL_SUFFIX))).unwrap();
    }
    dir
}
fn run(dir: &TempDir, options: &[&str], code: &str) -> Out {
    let code = format!("{HEAD}{code}");
    tanda(dir.path(), &[&["--allow-lib"], options, &["-e", &code]].concat())
}
/// What the libraries have noted since the last time
fn log(dir: &TempDir) -> String {
    let log = std::fs::read_to_string(dir.path().join("log")).unwrap_or_default();
    let _ = std::fs::remove_file(dir.path().join("log"));
    log
}
fn until(what: &str, mut is: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(40), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn it_is_called_at_every_end() {
    let dir = with_engines(&["engine"]);
    let there = || dir.path().join("f").exists();
    // Files are written before it after a good end, and taken back after it otherwise.
    let done = run(&dir, &[], "engine_open(\"log\", \"a\"); write(\"f\", \"1\"); 5");
    assert_eq!((done.code, done.out.as_str(), log(&dir).as_str()), (0, "5\n+ f +1\n", "open a\nclose a, f is 1\n"), "{}", done.err);
    assert_eq!(get(dir.path(), "f"), "1");
    std::fs::remove_file(dir.path().join("f")).unwrap();
    for (options, end, code) in [
        (&["--seconds", "60"][..], "fail(\"later\")", "R008"),
        (&["--seconds", "1"], "loop { }", "R009"),
        (&["--steps", "1000"], "loop { }", "R009"),
    ] {
        let failed = run(&dir, options, &format!("write(\"f\", \"1\"); engine_open(\"log\", \"a\"); write(\"f\", \"2\"); {end}"));
        assert!(failed.code == 1 && failed.err.starts_with(code) && !failed.err.contains("not closed"), "{}", failed.err);
        assert_eq!((log(&dir).as_str(), there()), ("open a\nclose a, f is 1\n", false), "{end}");
    }
    // The program closes it itself, and then nothing is owed until the next call.
    let done = run(&dir, &[], "engine_open(\"log\", \"a\"); engine_close(); write(\"f\", \"1\");");
    assert_eq!((done.code, log(&dir).as_str()), (0, "open a\nclose a, f is -\n"), "{}", done.err);
    let done = run(&dir, &[], "engine_open(\"log\", \"a\"); engine_close(); engine_open(\"log\", \"b\");");
    assert_eq!((done.code, log(&dir).as_str()), (0, "open a\nclose a, f is 1\nopen b\nclose b, f is 1\n"), "{}", done.err);
    // Never called, and only a plan
    assert_eq!(run(&dir, &[], "1").out, "1\n");
    assert_eq!(run(&dir, &["--plan"], "engine_open(\"log\", \"a\");").code, 1);
    // Refused before it begins. Then it is of nobody, and another call goes on as usual.
    assert_eq!(run(&dir, &[], "engine_open(\"lo\\u{0}g\", \"a\");").code, 1);
    assert_eq!(log(&dir), "");
}

#[test]
fn the_first_library_is_closed_last() {
    let dir = with_engines(&["a", "b"]);
    let code = "needs write
        extern \"./a\" { fn engine_open(log: cstr, name: cstr); closing fn engine_close(); }
        extern \"./b\" { fn other_open(log: cstr, name: cstr); closing fn other_close(); }
        other_open(\"log\", \"b\"); engine_open(\"log\", \"a\"); other_open(\"log\", \"b\");";
    let done = tanda(dir.path(), &["--allow-lib", "-e", code]);
    assert_eq!((done.code, log(&dir).as_str()), (0, "open b\nopen a\nopen b\nclose a, f is -\nclose b, f is -\n"), "{}", done.err);
}

/// Each test is a run.
#[test]
fn it_is_called_after_each_test() {
    let dir = with_engines(&["engine"]);
    let code = "test \"one\" { write(\"f\", \"1\"); engine_open(\"log\", \"one\"); }
        test \"two\" { engine_open(\"log\", \"two\"); assert!(false); }
        test \"three\" { assert!(!exists(\"f\")); }";
    put(dir.path(), "t.tanda", &format!("{HEAD}{code}"));
    let done = tanda(dir.path(), &["test", "--allow-lib", "t.tanda"]);
    assert!(done.code == 1 && done.out.contains("2 passed, 1 failed"), "{}{}", done.out, done.err);
    assert_eq!(log(&dir), "open one\nclose one, f is 1\nopen two\nclose two, f is -\n");
}

#[cfg(unix)]
mod stops {
    use super::*;

    /// Runs it until there is the file `begun`, stops it, and gives the code and what it says.
    fn stopped(dir: &TempDir, code: &str, begun: &str, options: &[&str]) -> (Option<i32>, String) {
        let code = format!("{HEAD}{code}");
        let args = [&["--allow-lib", "--seconds", "0"], options, &["-e", &code]].concat();
        let mut child = command(dir.path(), &args).stderr(Stdio::piped()).spawn().unwrap();
        until("it begins", || dir.path().join(begun).exists());
        assert!(Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap().success());
        until("it ends", || child.try_wait().unwrap().is_some());
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8(out.stderr).unwrap())
    }

    #[test]
    fn it_is_called_after_a_stop() {
        let dir = with_engines(&["engine"]);
        let code = "write(\"f\", \"1\"); engine_open(\"log\", \"a\"); loop { wait(100) }";
        let (code, err) = stopped(&dir, code, "log", &[]);
        assert_eq!((code, log(&dir).as_str()), (Some(130), "open a\nclose a, f is 1\n"), "{err}");
        assert!(!dir.path().join("f").exists() && !err.contains("not closed") && err.contains("already ran: ./engine"), "{err}");
    }

    /// The function that runs is never disturbed from another thread, and nobody waits for it for long.
    #[test]
    fn one_that_does_not_come_back_is_not_closed() {
        let dir = with_engines(&["engine"]);
        let begin = "write(\"f\", \"1\"); engine_open(\"log\", \"a\");";
        let is_told = |end: &str, options: &[&str]| {
            let (code, err) = stopped(&dir, &format!("{begin} {end}"), "log.in", options);
            assert_eq!((code, log(&dir).as_str()), (Some(130), "open a\n"), "{end}: {err}");
            assert!(!dir.path().join("f").exists() && err.contains("\nnot closed: ./engine\n"), "{end}: {err}");
            std::fs::remove_file(dir.path().join("log.in")).unwrap();
        };
        is_told("engine_block();", &[]);
        is_told("engine_block();", &["--json"]);
        // So is one that hangs while it is closed.
        put(dir.path(), "log.hang", "");
        ["", "engine_close();", "fail(\"x\")"].iter().for_each(|end| is_told(end, &[]));
    }

    /// All runs of a server are told first, and then it waits once.
    #[test]
    fn a_server_that_is_stopped_closes_all() {
        let dir = with_engines(&["a", "b", "c"]);
        let mut session = Session::start(dir.path(), &["--allow-lib", "--seconds", "0"]);
        for (id, name) in [(5, "a"), (6, "b"), (7, "c")] {
            let code =
                format!("{HEAD}engine_open(\"log.{name}\", \"{name}\"); loop {{ wait(100) }}").replace("./engine", &format!("./{name}"));
            session.send(id, "tools/call", json!({"name": "tanda", "arguments": {"code": code}}));
        }
        let logs = ["log.a", "log.b", "log.c"].map(|name| dir.path().join(name));
        until("all have begun", || logs.iter().all(|log| log.exists()));
        assert!(Command::new("kill").args(["-TERM", &session.child.id().to_string()]).status().unwrap().success());
        assert_eq!(session.child.wait().unwrap().code(), Some(130));
        for log in logs {
            assert!(std::fs::read_to_string(&log).unwrap().contains("\nclose "), "{log:?}");
        }
    }
}

/// From its first call to its closing it belongs to one run.
#[test]
fn a_server_has_one_run_for_each_library() {
    let dir = with_engines(&["engine", "other"]);
    let mut session = Session::start(dir.path(), &["--allow-lib"]);
    let code = |code: &str| json!({"code": format!("{HEAD}{code}")});
    let blocks = code("write(\"f\", \"1\"); engine_open(\"log\", \"a\"); engine_block();");
    session.send(5, "tools/call", json!({"name": "tanda", "arguments": blocks}));
    until("it is in the library", || dir.path().join("log.in").exists());
    let same = "engine_version()";
    let without = json!({"code": "extern \"./engine\" { fn engine_version() -> i32; } engine_version()"});
    for code in [code(same), code("engine_close();"), without.clone()] {
        let (text, failed) = session.call("tanda", code);
        assert!(failed && text.contains("R012") && text.contains("another program is using ./engine"), "{text}");
        assert!(!text.contains("already ran"), "{text}");
    }
    // Another library is free.
    let other = json!({"code": format!("{HEAD}{same}").replace("./engine", "./other")});
    assert_eq!(session.call("tanda", other), ("3".into(), false));
    // The client does not want it any more. Its files are taken back, and the library is closed when it comes back.
    let line = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 5}});
    writeln!(session.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    until("its files are taken back", || !dir.path().join("f").exists());
    assert!(session.call("tanda", code(same)).0.contains("another program is using ./engine"));
    assert_eq!(get(dir.path(), "log"), "open a\n");
    put(dir.path(), "log.go", "");
    until("it is free again", || session.call("tanda", code(same)) == ("3".into(), false));
    assert_eq!(log(&dir), "open a\nclose a, f is -\n");
    assert_eq!(session.call("tanda", without), ("3".into(), false));
    assert_eq!(session.end(), 0);
}

/// One checked program that runs twice at once: neither closes the library of the other, and each one closes its own.
#[test]
fn two_runs_of_one_program() {
    let text = format!("{HEAD}engine_open(args()[0], \"x\"); if args().len() > 1 {{ engine_block(); }}");
    let program = tanda_check::check(&tanda_syntax::parse(&text).unwrap(), &text).unwrap();
    let run = |dir: &TempDir, more: &[&str]| -> Result<(), Error> {
        let log = dir.path().join("log").to_str().unwrap().to_string();
        let args = std::iter::once(log).chain(more.iter().map(|s| s.to_string())).collect();
        let host = LocalHost::new(Options { root: dir.path().into(), lib: Allow::All, args, ..Options::default() })?;
        host.declare(&program.needs)?;
        tanda_vm::run(&program, &host, &tanda_vm::Limits::default()).map(drop)
    };
    let (one, two) = (with_engines(&["engine"]), with_engines(&["engine"]));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| run(&one, &["block"]));
        until("it is in the library", || one.path().join("log.in").exists());
        // The same library is taken, and the one of another project is another one.
        let e = run(&one, &[]).unwrap_err();
        assert_eq!((e.code, &*e.msg), ("R012", "another program is using ./engine"));
        run(&two, &[]).unwrap();
        assert_eq!((get(one.path(), "log"), log(&two)), ("open x\n".into(), "open x\nclose x, f is -\n".into()));
        put(one.path(), "log.go", "");
        first.join().unwrap().unwrap();
    });
    assert_eq!(log(&one), "open x\nclose x, f is -\n");
}
