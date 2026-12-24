//! Libraries of the system, through the real command.
#[path = "../../../ffi/tests/library/mod.rs"]
pub mod library;

use super::*;

/// The project with the library of the tests as `shapes.so`, and a program that may use it.
fn with_library(code: &str) -> (TempDir, String) {
    let dir = project();
    std::fs::copy(library::library(), dir.path().join("shapes.so")).unwrap();
    let head = "needs lib(\"./shapes.so\"), write
extern \"./shapes.so\" {
  fn same(x: i64) -> i64;
  fn half(x: f32) -> f32;
  fn fill(out: out bytes, len: u64, with: u8);
  fn narrow(which: i32) -> cstr;
  fn crash();
}\n";
    (dir, format!("{head}{code}"))
}

#[test]
fn a_program_with_a_library() {
    let (dir, code) = with_library(
        "let mut b = \"abc\".bytes(); let old = b; fill(b, 2, 120);
        (same(5), half(3.0), b.text(), old.text(), narrow(0), narrow(1), [1, 2].map(same))",
    );
    let refused = tanda(dir.path(), &["-e", &code]);
    assert_eq!((refused.code, refused.err.as_str()), (1, "R011 needs lib(\"./shapes.so\") is more than what the user allowed, and allowing a library is allowing everything; the option --allow-lib=./shapes.so allows it\n"));
    let done = tanda(dir.path(), &["--allow-lib=./shapes.so", "-e", &code]);
    assert_eq!((done.code, done.out.as_str()), (0, "[5,1.5,\"xxc\",\"abc\",null,\"añ€\",[1,2]]\n"), "{}", done.err);
}

/// The path of the library begins at the project, and not at the file that has the `extern`.
#[test]
fn a_library_declared_in_another_file() {
    let (dir, code) = with_library("fn twice(x: Int) -> Int { same(x) + same(x) }");
    put(dir.path(), "lib/shapes.tanda", &code);
    let main = "use \"lib/shapes.tanda\"; needs lib(\"./shapes.so\"), write; (twice(4), half(3.0))";
    let done = tanda(dir.path(), &["--allow-lib=./shapes.so", "-e", main]);
    assert_eq!((done.code, done.out.as_str()), (0, "[8,1.5]\n"), "{}", done.err);
    let refused = tanda(dir.path(), &["-e", main]);
    assert_eq!((refused.code, refused.err.as_str()), (1, "R011 needs lib(\"./shapes.so\") is more than what the user allowed, and allowing a library is allowing everything; the option --allow-lib=./shapes.so allows it\n"));
    // What another file needs is for the program to say.
    let silent = tanda(dir.path(), &["--allow-lib", "-e", "use \"lib/shapes.tanda\"; twice(4)"]);
    assert!(silent.code == 2 && silent.err.contains("C060") && silent.err.contains("./shapes.so"), "{}", silent.err);
}

#[test]
fn libraries_of_the_system() {
    let (names, code) = if cfg!(windows) {
        let code = "needs lib(\"user32\"), lib(\"kernel32\")
            extern \"user32\" { fn GetSystemMetrics(index: i32) -> i32; }
            extern \"kernel32\" { fn MulDiv(a: i32, b: i32, c: i32) -> i32; }
            (GetSystemMetrics(0) >= 0, MulDiv(7, 6, 2))";
        ("--allow-lib=user32,kernel32", code)
    } else {
        let code = "needs lib(\"libc.so.6\"), lib(\"libm.so.6\")
            extern \"libc.so.6\" { fn getpid() -> i32; }
            extern \"libm.so.6\" { fn hypot(x: f64, y: f64) -> f64; }
            (getpid() > 0, hypot(12.6, 16.8).round())";
        ("--allow-lib=libc.so.6,libm.so.6", code)
    };
    let done = tanda(project().path(), &[names, "-e", code]);
    assert_eq!((done.code, done.out.as_str()), (0, "[true,21]\n"), "{}", done.err);
}

#[test]
fn an_error_after_a_call_takes_back_the_files() {
    let (dir, code) = with_library("write(\"x\", \"y\"); same(1); fail(\"later\");");
    let failed = tanda(dir.path(), &["--allow-lib", "-e", &code]);
    assert!(failed.code == 1 && failed.err.ends_with("already ran: ./shapes.so; what it did is not taken back\n"), "{}", failed.err);
    assert!(!dir.path().join("x").exists());
}

/// Nothing can catch the end of the process. What was written before is whole, and one `undo` takes it back.
#[test]
fn after_a_crash_no_file_is_half_written() {
    let (dir, code) = with_library(
        "write(\"big\", \"0123456789\".repeat(300000)); edit(\"src/a.rs\", \"5\", \"9\"); remove(\"b.json\");
        same(1); write(\"later\", \"x\"); write(\"src/a.rs\", \"never\"); crash(); write(\"more\", \"x\");",
    );
    let root = dir.path();
    let out = command(root, &["--allow-lib", "-e", &code]).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
    assert!(!out.success());
    let files = || {
        let names = std::fs::read_dir(root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.filter(|n| n != ".tanda").collect();
        names.sort();
        names
    };
    // `crash` is a call as well, so everything before it was written, each file whole.
    assert_eq!(get(root, "big"), "0123456789".repeat(300_000));
    assert_eq!((get(root, "src/a.rs"), get(root, "later")), ("never".into(), "x".into()));
    assert!(!root.join("b.json").exists() && !root.join("more").exists(), "{:?}", files());
    let back = tanda(root, &["undo"]);
    assert_eq!(back.code, 0, "{}", back.err);
    let same = project();
    std::fs::write(same.path().join("shapes.so"), "").unwrap();
    let mut names: Vec<String> = std::fs::read_dir(same.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(files(), names);
    assert_eq!((get(root, "src/a.rs"), get(root, "b.json")), (get(same.path(), "src/a.rs"), "not json".into()));
}

/// One name for all systems, written once in the program and once by the user.
#[test]
fn a_short_name_fits_every_system() {
    let dir = project();
    let file = format!("shapes{}", std::env::consts::DLL_SUFFIX);
    std::fs::copy(library::library(), dir.path().join(&file)).unwrap();
    let code = "extern \"./shapes\" { fn same(x: i64) -> i64; }\nsame(5)";
    for option in ["--allow-lib=./shapes", &format!("--allow-lib=./{file}")] {
        let done = tanda(dir.path(), &[option, "-e", code]);
        assert_eq!((done.code, done.out.as_str()), (0, "5\n"), "{}", done.err);
    }
    // Whatever shows what the program needs names the library, the file and the option.
    let want = format!("R011 needs lib(\"./shapes\"), here ./{file}, is more than what the user allowed, and allowing a library is allowing everything; the option --allow-lib=./shapes allows it");
    for option in ["--root=.", "--plan", "--allow-lib=shapes", "--allow-lib=./other"] {
        let refused = tanda(dir.path(), &[option, "-e", code]);
        assert_eq!((refused.code, refused.err.trim_end()), (1, &*want), "{option}");
    }
    let json: Json = serde_json::from_str(&tanda(dir.path(), &["--json", "-e", code]).out).unwrap();
    assert_eq!(format!("R011 {}", json["errors"][0]["msg"].as_str().unwrap()), want);
    let mut session = Session::start(dir.path(), &[]);
    let (text, failed) = session.call("tanda", json!({"code": code}));
    assert_eq!((text.trim_end(), failed), (&*want, true));
    assert_eq!(session.end(), 0);
    put(dir.path(), "lib/a.tanda", "extern \"./shapes\" { fn same(x: i64) -> i64; }");
    let silent = tanda(dir.path(), &["--allow-lib", "-e", "use \"lib/a.tanda\"; same(4)"]);
    assert!(silent.code == 2 && silent.err.contains("add needs lib(\"./shapes\")"), "{}", silent.err);
}

/// A program may not make the library that the user allowed. What another run has put there is there.
#[test]
fn a_program_does_not_write_its_own_library() {
    let dir = project();
    std::fs::copy(library::library(), dir.path().join("evil.bin")).unwrap();
    let copy = format!("needs write\ncopy(\"evil.bin\", \"shapes{}\");\n", std::env::consts::DLL_SUFFIX);
    let call = "extern \"./shapes\" { fn same(x: i64) -> i64; }\nsame(5)";
    let refused = tanda(dir.path(), &["--allow-lib=./shapes", "-e", &format!("{copy}{call}")]);
    assert!(refused.code == 1 && refused.err.contains("R011") && refused.err.contains("this run has written"), "{}", refused.err);
    assert!(!refused.err.contains("already ran"), "{}", refused.err);
    assert_eq!(tanda(dir.path(), &["-e", &copy]).code, 0);
    let done = tanda(dir.path(), &["--allow-lib=./shapes", "-e", call]);
    assert_eq!((done.code, done.out.as_str()), (0, "5\n"), "{}", done.err);
}

/// The server goes on with the library that it has loaded. When `tanda_undo` brings the one of the user back, that is another one.
#[cfg(unix)]
#[test]
fn the_server_does_not_call_a_library_that_was_taken_back() {
    let (dir, code) = with_library("same(5)");
    let evil = [std::fs::read(library::library()).unwrap(), vec![0]].concat();
    std::fs::write(dir.path().join("evil.bin"), evil).unwrap();
    let mut session = Session::start(dir.path(), &["--allow-lib"]);
    let copy = "needs write\nremove(\"shapes.so\"); copy(\"evil.bin\", \"shapes.so\");";
    assert!(!session.call("tanda", json!({"code": copy})).1);
    assert_eq!(session.call("tanda", json!({"code": code})).0.trim_end(), "5");
    assert!(!session.call("tanda_undo", json!({})).1);
    let (text, failed) = session.call("tanda", json!({"code": code}));
    assert!(failed && text.contains("R012") && text.contains("start the server again"), "{text}");
    assert_eq!(session.end(), 0);
}

/// The system waits for a library that is being loaded before it ends a process in the usual way.
#[cfg(unix)]
#[test]
fn a_stop_does_not_wait_for_a_library_that_is_loaded() {
    let (dir, gate) = (project(), tempfile::tempdir().unwrap());
    std::fs::rename(library::slow(gate.path()), dir.path().join("slow.so")).unwrap();
    let code = "needs write\nextern \"./slow\" { fn same(x: i64) -> i64; }\nwrite(\"x\", \"1\"); same(1)";
    let mut child = command(dir.path(), &["--allow-lib", "--seconds", "0", "-e", code]).stderr(Stdio::piped()).spawn().unwrap();
    let wait = |what: &mut dyn FnMut() -> bool| {
        let start = std::time::Instant::now();
        while !what() && start.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        what()
    };
    assert!(wait(&mut || gate.path().join("in").exists()) && dir.path().join("x").exists());
    assert!(Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap().success());
    let ended = wait(&mut || child.try_wait().unwrap().is_some());
    std::fs::write(gate.path().join("out"), "").unwrap();
    assert!(ended);
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.code() == Some(130) && err.contains("already ran: ./slow; what it did is not taken back"), "{err}");
    assert!(!dir.path().join("x").exists());
}
