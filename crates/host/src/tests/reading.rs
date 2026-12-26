//! Reading, globs, search, and the limits for paths.
use super::*;

#[test]
fn reads_text_and_refuses_the_rest() {
    let p = Project::new(&[("a.txt", "uno\r\ndos\n"), ("src/main.rs", "x")]);
    put(&p.root.join("bom.txt"), b"\xef\xbb\xbfhola");
    put(&p.root.join("wide.txt"), &text::encode("ñandú\r\n", text::Coding::Utf16Le));
    put(&p.root.join("latin.txt"), b"caf\xe9");
    assert_eq!(p.text("a.txt"), "uno\r\ndos\n");
    assert_eq!(p.text("bom.txt"), "hola");
    assert_eq!(p.text("./src/../wide.txt"), "ñandú\r\n");
    p.fails("R004", "read_bytes", "read", &["latin.txt"]);
    assert_eq!(p.ok("read_bytes", &["latin.txt"]), Value::Bytes(Arc::new(b"caf\xe9".to_vec())));
    p.fails("R010", "did you mean \"src/main.rs\"", "read", &["src/mian.rs"]);
    p.fails("R010", "is a folder", "read", &["src"]);
    p.fails("R010", "there is no", "read", &["a.txt/b"]);
    p.fails("R010", "empty", "read", &[""]);
    assert_eq!(p.ok("exists", &["src"]), Value::Bool(true));
    assert_eq!(p.ok("exists", &["a.txt/b"]), Value::Bool(false));
}

#[test]
fn large_files_are_refused() {
    let p = Project::with(&[("a.txt", "123456"), ("b.txt", "12345")], |o| o.file_bytes = 5);
    for (name, args) in [("read", &["a.txt"][..]), ("read_bytes", &["a.txt"]), ("edit", &["a.txt", "1", "2"]), ("append", &["a.txt", "7"])]
    {
        p.fails("R010", "a.txt is larger than 0 MB, the limit for one file", name, args);
    }
    assert_eq!(p.text("b.txt"), "12345");
    // `try` goes on after it, so nothing of the file is remembered.
    std::fs::write(p.root.join("a.txt"), "small").unwrap();
    assert_eq!(p.text("a.txt"), "small");
    p.ok("write", &["a.txt", "new"]);
    assert_eq!(p.commit().len(), 1);
    assert_eq!(p.disk("a.txt"), "new");

    // `search` reads for itself. With 40 files it uses more than one thread.
    let large = "x".repeat(10_001);
    let mut files: Vec<(String, &str)> = (0..40).map(|i| (format!("f{i}.txt"), "x")).collect();
    files.push(("large.txt".into(), &large));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (&**p, *t)).collect();
    let p = Project::with(&files, |o| o.file_bytes = 10_000);
    p.fails("R010", "large.txt is larger than 0 MB, the limit for one file: leave it out of the glob", "search", &["*", "x"]);
    let Value::List(hits) = p.ok("search", &["f*", "x"]) else { panic!() };
    assert_eq!(hits.len(), 40);
}

#[test]
fn stat_gives_a_file() {
    let p = Project::new(&[("src/a.b.rs", "")]);
    fs::write(p.root.join("src/a.b.rs"), "12345").unwrap(); // with the time of now
    let f = p.ok("stat", &["src/a.b.rs"]);
    let shown: Vec<String> = ["path", "name", "ext", "size", "dir"].iter().map(|n| format!("{:?}", field(&f, n))).collect();
    assert_eq!(shown, ["\"src/a.b.rs\"", "\"a.b.rs\"", "\"rs\"", "5", "false"]);
    let Value::Int(modified) = field(&f, "modified") else { panic!() };
    assert!((disk::now() / 1_000_000_000) as i64 - modified < 100);
    assert_eq!(*field(&p.ok("stat", &["src"]), "dir"), Value::Bool(true));
    p.fails("R010", "there is no", "stat", &["nope"]);
}

const FILES: &[(&str, &str)] = &[
    (".gitignore", "target/\n*.log\n!keep.log\n/only-top\n"),
    (".git/config", "x"),
    (".github/ci.yml", "x"),
    ("a-b.rs", "x"),
    ("a/b.rs", "x"),
    ("a/.gitignore", "local.*\n"),
    ("a/local.rs", "x"),
    ("a/only-top", "x"),
    ("app/[id]/page.tsx", "x"),
    ("keep.log", "x"),
    ("only-top", "x"),
    ("other.log", "x"),
    ("src/deep/er/c.rs", "x"),
    ("src/lib.rs", "x"),
    ("src/lib.ts", "x"),
    ("target/debug/x.rs", "x"),
];

#[test]
fn globs() {
    let p = Project::new(FILES);
    assert_eq!(p.paths("**/*.rs"), ["a-b.rs", "a/b.rs", "src/deep/er/c.rs", "src/lib.rs"]);
    assert_eq!(p.paths("*.rs"), ["a-b.rs"]);
    assert_eq!(p.paths("src/*.{rs,ts}"), ["src/lib.rs", "src/lib.ts"]);
    assert_eq!(p.paths("{a,src}/**/*.rs"), ["a/b.rs", "src/deep/er/c.rs", "src/lib.rs"]);
    assert_eq!(p.paths("src/**"), ["src/deep/er/c.rs", "src/lib.rs", "src/lib.ts"]);
    assert_eq!(p.paths("src"), p.paths("src/**"));
    assert_eq!(p.paths("./src/"), p.paths("src/**"));
    assert_eq!(p.paths("src/lib.rs"), ["src/lib.rs"]);
    assert_eq!(p.paths("src/l?b.rs"), ["src/lib.rs"]);
    assert_eq!(p.paths("*.log"), ["keep.log"]);
    assert_eq!(p.paths("app/[id]/*.tsx"), ["app/[id]/page.tsx"]);
    assert_eq!(p.paths("[ab]-*.rs"), ["a-b.rs"]);
    assert_eq!(p.paths("target"), ["target/debug/x.rs"], "what is named is not ignored");
    assert_eq!(p.paths("*.nope"), [""; 0]);
    let all = p.paths(".");
    assert_eq!(all, p.paths("**"));
    assert!(all.contains(&".github/ci.yml".into()) && all.contains(&"a/only-top".into()));
    assert!(!all.iter().any(|f| f.starts_with(".git/") || f.starts_with("target") || f == "only-top" || f == "a/local.rs"), "{all:?}");
    p.fails("R010", "did you mean \"src\"", "files", &["scr/**"]);
    p.fails("R010", "empty", "files", &[""]);
    p.fails("R004", "bad glob", "files", &["src/{a"]);
    p.fails("R004", "..", "files", &["*/../x"]);
    p.fails("R010", "not a folder", "files", &["a-b.rs/*"]);
}

#[test]
fn globs_agree_with_git() {
    let p = Project::new(FILES);
    fs::remove_dir_all(p.root.join(".git")).unwrap();
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&p.root).output().unwrap();
    git(&["init", "-q"]);
    let listed = String::from_utf8(git(&["-c", "core.quotepath=off", "ls-files", "-co", "--exclude-standard"]).stdout).unwrap();
    let mut listed: Vec<&str> = listed.lines().collect();
    listed.sort();
    assert_eq!(p.paths("."), listed);
}

#[test]
fn files_and_search_see_what_is_pending() {
    let p = Project::new(&[
        ("src/a.rs", "one\n"),
        ("src/b.rs", "two\n"),
        ("old/x.rs", "three\n"),
        ("old/y/z.rs", "four\n"),
        ("bin", "a\0one\n"),
    ]);
    p.ok("write", &["src/new/c.rs", "one\r\nand one\n"]);
    p.ok("remove", &["src/a.rs"]);
    p.ok("rename", &["old", "now"]);
    p.ok("edit", &["now/x.rs", "three", "one"]);
    p.ok("write", &[".gitignore", "*.tmp\n"]);
    p.ok("write", &["x.tmp", "one"]);
    assert_eq!(p.paths("**/*.rs"), ["now/x.rs", "now/y/z.rs", "src/b.rs", "src/new/c.rs"]);
    assert_eq!(p.paths("now"), ["now/x.rs", "now/y/z.rs"]);
    let Value::List(hits) = p.ok("search", &[".", "one"]) else { panic!() };
    let hits: Vec<String> = hits.iter().map(|h| format!("{:?}:{:?}:{:?}", field(h, "path"), field(h, "line"), field(h, "text"))).collect();
    assert_eq!(hits, ["\"now/x.rs\":1:\"one\"", "\"src/new/c.rs\":1:\"one\"", "\"src/new/c.rs\":2:\"and one\""]);
    p.fails("R010", "there is no", "files", &["old/*"]);
    assert_eq!(p.ok("exists", &["old/x.rs"]), Value::Bool(false));
    assert_eq!(p.text("now/y/z.rs"), "four\n");
    assert_eq!(p.tree().len(), 8, "nothing is on the disk yet");
}

#[test]
fn search_works_line_by_line() {
    let text = "alpha\n\n  beta = 1\r\nend beta\nlast";
    let p = Project::new(&[("t.txt", text)]);
    put(&p.root.join("latin.txt"), b"caf\xe9 beta\n");
    put(&p.root.join("wide.txt"), &text::encode("x\nbeta", text::Coding::Utf16Be));
    let lines = |regex: &str| -> Vec<i64> {
        let Value::List(hits) = p.ok("search", &["t.txt", regex]) else { panic!() };
        hits.iter().map(|h| if let Value::Int(n) = field(h, "line") { *n } else { panic!() }).collect()
    };
    assert_eq!(lines("beta"), [3, 4]);
    assert_eq!(lines("^$"), [2]);
    assert_eq!(lines("1$"), [3], "CRLF is not part of the line");
    assert_eq!(lines(r"^\s+beta"), [3]);
    assert_eq!(lines(r"\A.*t\z"), [5]);
    assert_eq!(lines(r"a\s+b"), [0; 0], "a line break does not fit");
    assert_eq!(lines(r"[^x]*"), [1, 2, 3, 4, 5]);
    assert_eq!(lines("(?i)LAST"), [5]);
    // The fast way and the careful one find the same.
    for regex in ["a", "^", "$", r"\s", "a$|^e", r"\bbeta\b", "[^a]$", ".", ""] {
        let wanted: Vec<i64> =
            text.lines().zip(1..).filter(|(l, _)| regex::Regex::new(regex).unwrap().is_match(l)).map(|(_, n)| n).collect();
        assert_eq!(lines(regex), wanted, "{regex:?}");
    }
    let Value::List(hits) = p.ok("search", &["*.txt", "beta"]) else { panic!() };
    assert_eq!(hits.len(), 4);
    p.fails("R004", "bad regex", "search", &["t.txt", "("]);
}

#[test]
fn search_has_a_limit_and_an_order() {
    let many = "x\n".repeat(101);
    let files: Vec<(String, &str)> = (0..100).map(|i| (format!("d{}/f{i:03}", i % 7), &*many)).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (&**p, *t)).collect();
    let p = Project::new(&files);
    p.fails("R009", "narrower", "search", &[".", "x"]);
    let Value::List(hits) = p.ok("search", &["d[0-5]/*", "x"]) else { panic!() };
    let places: Vec<(String, String)> = hits.iter().map(|h| (string(field(h, "path")), format!("{:04?}", field(h, "line")))).collect();
    let line = |t: &str| t.parse::<i64>().unwrap();
    assert!(places.windows(2).all(|w| (&w[0].0, line(&w[0].1)) < (&w[1].0, line(&w[1].1))));
    assert_eq!(places.len(), p.paths("d[0-5]/*").len() * 101);
}

#[test]
fn nothing_outside_without_permission() {
    let p = Project::new(&[("in.txt", "in")]);
    put(&p.dir.path().join("secret.txt"), b"secret");
    let outside = p.root.parent().unwrap().join("secret.txt");
    let outside = outside.to_str().unwrap();
    for path in ["../secret.txt", "x/../../secret.txt", outside, "../p2/x"] {
        for (name, more) in [
            ("read", None),
            ("exists", None),
            ("stat", None),
            ("files", None),
            ("write", Some("x")),
            ("append", Some("x")),
            ("remove", None),
            ("remove_all", None),
        ] {
            let args: Vec<&str> = std::iter::once(path).chain(more).collect();
            p.fails("R011", "outside", name, &args);
        }
        p.fails("R011", "outside", "copy", &[path, "x"]);
        p.fails("R011", "outside", "copy", &["in.txt", path]);
        p.fails("R011", "outside", "rename", &["in.txt", path]);
        p.fails("R011", "outside", "patch", &[&format!("--- /dev/null\n+++ {path}\n@@ -0,0 +1 @@\n+x\n")]);
    }
    p.fails("R011", "outside", "files", &["../*"]);
    assert_eq!(p.text("../p/in.txt"), "in", "back inside is fine");
    assert_eq!(p.text(p.root.join("in.txt").to_str().unwrap()), "in");
}

#[test]
fn folders_outside_that_the_user_allows() {
    let mut p = Project::new(&[]);
    put(&p.dir.path().join("lib/a.txt"), b"a");
    put(&p.dir.path().join("library/a.txt"), b"a");
    p.again(|o| o.read = vec!["../lib".into()]);
    assert_eq!(p.text("../lib/a.txt"), "a");
    assert_eq!(p.paths("../lib/*").len(), 1);
    p.fails("R011", "outside", "read", &["../library/a.txt"]);
    p.fails("R011", "outside", "write", &["../lib/a.txt", "b"]);
    p.host.declare(&[need(Effect::Write, &[])]).unwrap();
    p.fails("R011", "needs read(", "read", &["../lib/a.txt"]);
    p.again(|o| o.write = vec!["../lib".into()]);
    p.ok("write", &["../lib/a.txt", "b"]);
    p.ok("write", &["in.txt", "b"]);
    p.fails("R011", "has to stay", "remove_all", &["../lib"]);
    assert_eq!(p.commit().len(), 2);
    assert_eq!(fs::read(p.dir.path().join("lib/a.txt")).unwrap(), b"b");
    let e = undo(&p.root, &|| Ok(())).unwrap_err();
    assert!(e.msg.contains("outside of the project"), "{e}");
    assert!(p.there("in.txt"), "undo is all or nothing");
}

#[test]
fn a_program_only_gets_what_it_declares() {
    let p = Project::with(&[("a.txt", "a"), ("out/x", "x")], |o| {
        o.exec = Allow::These(vec!["git".into()]);
        o.env = Allow::These(vec!["PATH".into()]);
        o.net = Allow::These(vec!["*.example.com".into()]);
    });
    p.host.declare(&[]).unwrap();
    assert_eq!(p.text("a.txt"), "a");
    p.fails("R011", "needs write(\"a.txt\")", "write", &["a.txt", "b"]);
    p.fails("R011", "needs env(\"PATH\")", "env", &["PATH"]);
    assert_eq!(p.run("exec", "git", &[]).unwrap_err().code, "R011");
    p.fails("R011", "needs net(\"a.example.com\")", "get", &["https://a.example.com/"]);

    p.host.declare(&[need(Effect::Write, &["out"]), need(Effect::Write, &["b/**", "c.txt"])]).unwrap();
    for good in ["out/x", "out/new/y", "b/z", "c.txt"] {
        p.ok("write", &[good, "1"]);
    }
    for bad in ["outer", "a.txt", "out/../a.txt", "b2/x", "c.txt2"] {
        p.fails("R011", "add write(", "write", &[bad, "1"]);
    }
    p.fails("R011", "add write(", "rename", &["a.txt", "out/a.txt"]);
    p.ok("copy", &["a.txt", "out/a.txt"]);

    for (effect, scope) in [
        (Effect::Exec, "npm"),
        (Effect::Env, "HOME"),
        (Effect::Net, "example.com"),
        (Effect::Net, "evil.com"),
        (Effect::Write, ".."),
        (Effect::Read, "/"),
        (Effect::Write, "src/*.rs"),
    ] {
        assert_eq!(p.host.declare(&[need(effect, &[scope])]).unwrap_err().code, "R011", "{scope}");
    }
    p.host.declare(&[need(Effect::Exec, &["git"]), need(Effect::Net, &["a.example.com"]), need(Effect::Env, &["PATH"])]).unwrap();
    assert!(matches!(p.ok("env", &["PATH"]), Value::Some(_)));
    p.fails("R011", "HOME", "env", &["HOME"]);
}

#[test]
fn read_only_and_our_own_notes() {
    let p = Project::with(&[("a.txt", "a")], |o| o.read_only = true);
    p.fails("R011", "read only", "write", &["a.txt", "b"]);
    p.fails("R011", "read only", "remove", &["a.txt"]);
    let p = Project::new(&[("a.txt", "a")]);
    for path in [".tanda/undo/x", ".TANDA/undo", ".tanda"] {
        p.fails("R011", "tanda undo", "write", &[path, "x"]);
        p.fails("R011", "tanda undo", "remove_all", &[path]);
    }
    p.fails("R011", "has to stay", "remove_all", &["."]);
    p.ok("write", &[".tanda/notes.txt", "mine"]);
}

#[test]
fn environment() {
    let p = Project::new(&[]);
    assert!(matches!(p.ok("env", &["PATH"]), Value::Some(_)));
    for name in ["TANDA_SURELY_NOT_SET", "", "a=b"] {
        assert_eq!(p.ok("env", &[name]), Value::None);
    }
}

#[cfg(unix)]
#[test]
fn links_do_not_lead_out() {
    use std::os::unix::fs::symlink;
    let p = Project::new(&[("real/a.txt", "a")]);
    let outside = p.dir.path().join("out");
    put(&outside.join("s.txt"), b"secret");
    symlink(&outside, p.root.join("way")).unwrap();
    symlink(outside.join("s.txt"), p.root.join("s.txt")).unwrap();
    symlink("real", p.root.join("inner")).unwrap();
    symlink("real/a.txt", p.root.join("b.txt")).unwrap();
    symlink("nowhere", p.root.join("lost")).unwrap();
    for path in ["way/s.txt", "s.txt", "inner/../way/s.txt"] {
        p.fails("R011", "outside", "read", &[path]);
        p.fails("R011", "outside", "write", &[path, "x"]);
    }
    p.fails("R011", "outside", "write", &["way/new.txt", "x"]);
    p.fails("R011", "outside", "files", &["way/*"]);
    assert_eq!(p.ok("exists", &["lost"]), Value::Bool(false));
    p.fails("R010", "leads nowhere", "write", &["lost", "x"]);
    assert_eq!(p.paths("**"), ["b.txt", "real/a.txt"]);
    assert_eq!(p.text("inner/a.txt"), "a");

    // A link inside stays one, and its file changes. Deleting a link does not touch what it leads to.
    p.ok("write", &["b.txt", "changed"]);
    p.ok("remove", &["s.txt"]);
    assert_eq!(p.ok("remove_all", &["way"]), Value::Int(1));
    p.fails("R010", "cannot be moved", "rename", &["inner", "x"]);
    p.ok("write", &["way/new.txt", "ours"]);
    p.fails("R010", "there is no", "read", &["way/s.txt"]);
    assert_eq!(p.paths("way"), ["way/new.txt"]);
    let before = p.tree();
    p.commit();
    assert_eq!(p.disk("real/a.txt"), "changed");
    assert!(p.root.join("b.txt").is_symlink() && !p.there("s.txt"));
    assert_eq!(p.disk("way/new.txt"), "ours");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    p.undo();
    assert_eq!(p.tree(), before);
}

#[cfg(unix)]
#[test]
fn a_link_made_in_the_meantime_is_noticed() {
    let p = Project::new(&[("d/a.txt", "a")]);
    let outside = p.dir.path().join("out");
    put(&outside.join("a.txt"), b"a");
    p.ok("write", &["d/a.txt", "b"]);
    fs::rename(p.root.join("d"), p.root.join("d2")).unwrap();
    std::os::unix::fs::symlink(&outside, p.root.join("d")).unwrap();
    assert_eq!(p.host.commit().unwrap_err().code, "R010");
    assert_eq!(fs::read(outside.join("a.txt")).unwrap(), b"a");
    // The notes do not go through a link either.
    let p = Project::new(&[]);
    std::os::unix::fs::symlink(&outside, p.root.join(".tanda")).unwrap();
    p.ok("write", &["a.txt", "b"]);
    assert!(p.host.commit().unwrap_err().msg.contains(".tanda/undo"));
    assert!(!p.there("a.txt"));
}

#[cfg(windows)]
#[test]
fn junctions_and_names_of_windows() {
    let p = Project::new(&[("Real/A.txt", "a")]);
    let outside = p.dir.path().join("out");
    put(&outside.join("s.txt"), b"secret");
    let junction = |name: &str, to: &Path| {
        let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(p.root.join(name)).arg(to).output().unwrap();
        assert!(done.status.success());
    };
    junction("way", &outside);
    junction("inner", &p.root.join("Real"));
    p.fails("R011", "outside", "read", &["way/s.txt"]);
    p.fails("R011", "outside", "write", &["way\\new.txt", "x"]);
    assert_eq!(p.text("inner/a.txt"), "a");
    assert_eq!(p.text("real\\a.TXT"), "a");
    p.fails("R010", "hidden stream", "write", &["a.txt:hidden", "x"]);
    p.fails("R010", "device", "write", &["nul", "x"]);
    p.fails("R010", "device", "read", &["Real/con.txt"]);
    p.fails("R010", "form", "read", &["\\\\?\\C:\\x"]);
    assert_eq!(p.ok("remove_all", &["way"]), Value::Int(1));
    p.ok("write", &["REAL/a.txt", "b"]);
    assert_eq!(p.commit().len(), 2);
    assert_eq!(p.disk("Real/A.txt"), "b");
    assert!(outside.join("s.txt").exists() && !p.there("way"));
}

/// To ask for a file of another computer sends something there, so it is refused before. The name of the folder shows whether somebody
/// looked: then it is as the disk writes it.
#[cfg(windows)]
#[test]
fn a_share_is_not_asked_without_permission() {
    let mut p = Project::new(&[("Real/a.txt", "a")]);
    let there = |path: &Path| format!("//localhost/{}", path.to_str().unwrap().replacen(':', "$", 1).replace('\\', "/"));
    let wrong = there(&p.root.join("rEAL"));
    // Two of these would take 20 s each, because nobody has these addresses.
    let begin = Instant::now();
    p.fails("R011", "//192.0.2.1/x/y: it is outside", "exists", &["//192.0.2.1/x/y"]);
    p.fails("R011", "//192.0.2.1/x/y: it is outside", "write", &["//192.0.2.1/x/y", ""]);
    assert!(p.host.declare(&[need(Effect::Read, &["//192.0.2.1/x/y"])]).is_err());
    assert!(begin.elapsed() < Duration::from_secs(10), "{:?}", begin.elapsed());
    p.fails("R011", "/rEAL/a.txt: it is outside", "read", &[&format!("{wrong}/a.txt")]);
    p.fails("R011", "/rEAL/a.txt: it is outside", "rename", &[&format!("{wrong}/a.txt"), "b"]);
    // Some computers share their disks with nobody.
    if fs::metadata(&wrong).is_ok() {
        p.again(|o| o.read = vec![wrong.clone().into()]);
        assert_eq!(p.text(&format!("{wrong}/A.txt")), "a");
        let root = there(&p.root);
        let host = open(Path::new(&root), |_| {});
        assert_eq!(host.call("read", &[Value::str(format!("{root}/Real/a.txt"))], &[]), Ok(Value::str("a")));
    }
}

#[test]
fn the_standard_input() {
    use std::io::Cursor;
    let p = Project::with(&[], |o| o.file_bytes = 1 << 20);
    let read = |bytes: &[u8]| p.host.input_text(Cursor::new(bytes.to_vec()));
    assert_eq!(read(b""), Ok(Value::str("")));
    assert_eq!(read("\u{feff}añ\r\n".as_bytes()), Ok(Value::str("añ\r\n")));
    assert_eq!(read(&vec![b'x'; 1 << 20]).map(|v| string(&v).len()), Ok(1 << 20));
    assert_eq!(read(&vec![b'x'; (1 << 20) + 1]).unwrap_err().to_string(), "R010 the standard input has more than 1 MB");
    assert_eq!(read(b"\xff\xff").unwrap_err().code, "R004");

    /// Never gives anything and never ends
    struct Silent;
    impl std::io::Read for Silent {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_secs(600));
            Ok(0)
        }
    }
    let p = Project::with(&[], |o| o.seconds = Some(1));
    let begin = Instant::now();
    let error = p.host.input_text(Silent).unwrap_err();
    assert!(error.code == "R009" && begin.elapsed() < Duration::from_secs(30), "{error}");
}
