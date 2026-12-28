//! Libraries of the system, through the real command.
#[path = "../../../ffi/tests/library/mod.rs"]
mod library;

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

/// The case that began it: functions that touch nothing, beside others that need a library.
#[test]
fn tests_beside_a_library() {
    let (dir, code) = with_library("fn twice(x: Int) -> Int { x * 2 }\nfn called() -> Int { same(5) }\n");
    put(dir.path(), "lib/shapes.tanda", &format!("{code}test \"plain\" {{ assert twice(2) == 4 }}\n"));
    assert_eq!(tanda(dir.path(), &["test", "lib/shapes.tanda"]).out, "1 passed, 0 failed\n");
    let main = "use \"lib/shapes.tanda\"; needs lib(\"./shapes.so\"), write
        test \"plain\" { assert twice(3) == 6 }
        test \"calls\" { assert called() == 5 }
        test \"tries\" { assert (try { called() }) == Ok(5) }
        test \"hides\" { let r = try { called() }; write(\"x\", \"\"); }";
    let refused = tanda(dir.path(), &["test", "-e", main]);
    let msg = "cannot load the library ./shapes.so: the user has not allowed it, and allowing a library is allowing everything; the option --allow-lib=./shapes.so allows it\n";
    assert_eq!((refused.code, refused.out.matches(msg).count()), (1, 3), "{}{}", refused.out, refused.err);
    assert!(refused.out.ends_with("1 passed, 3 failed\n"), "{}", refused.out);
    let allowed = tanda(dir.path(), &["test", "--allow-lib=./shapes.so", "-e", main]);
    assert_eq!((allowed.code, allowed.out.as_str()), (0, "4 passed, 0 failed\n"), "{}", allowed.err);
}

/// The library lies beside the built program, and not where it is started.
#[test]
fn a_built_program_with_its_own_library() {
    let (dir, code) = with_library("[same(5), same(args().len())]");
    put(dir.path(), "app.tanda", &code);
    let without = tanda(dir.path(), &["build", "app.tanda"]);
    assert!(without.code == 1 && without.err.contains("--allow-lib=./shapes.so allows it"), "{}", without.err);
    let done = tanda(dir.path(), &["build", "app.tanda", "--allow-lib=./shapes.so", "--own-folder"]);
    assert_eq!(done.code, 0, "{}", done.err);
    let app = |folder: &Path, args: &[&str]| {
        let out =
            Command::new(dir.path().join("app").with_extension(std::env::consts::EXE_EXTENSION)).current_dir(folder).args(args).output();
        let out = out.unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap())
    };
    let other = tempfile::tempdir().unwrap();
    assert_eq!(app(other.path(), &["a"]), (Some(0), "5\n1\n".into()));
    let needs = app(other.path(), &["--tanda-needs"]).1;
    assert!(needs.contains("lib: ./shapes.so\n") && needs.ends_with("A library can do everything that you can.\n"), "{needs}");
}
