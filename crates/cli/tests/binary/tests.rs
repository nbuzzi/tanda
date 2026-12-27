//! `tanda test`, for programs that need more than the user allowed, and for apps of several files.
use super::*;

/// One use of each kind, with what it declares and the option that the message has to name.
const USES: &[(&str, &str, &str)] = &[
    ("exec(\"git\")", "exec(\"git\", [\"--version\"])", "--allow-exec=git"),
    ("exec(\"git\")", "try_exec(\"git\", [\"--version\"])", "--allow-exec=git"),
    ("net(\"localhost\")", "get(\"http://localhost:1/\")", "--allow-net=localhost:1"),
    ("net(\"localhost\")", "request(\"PUT\", \"http://localhost:1/\", \"\", {})", "--allow-net=localhost:1"),
    ("net(\"localhost\")", "connect(\"localhost:1\")", "--allow-net=localhost:1"),
    ("net(\"localhost\")", "udp().send_to(\"localhost:1\", \"\")", "--allow-net=localhost:1"),
    ("listen(\"0\")", "listen(\"0\")", "--allow-listen=0"),
    ("listen(\"0\")", "listen_udp(\"0\")", "--allow-listen=0"),
    ("env(\"TANDA_TEST_VALUE\")", "env(\"TANDA_TEST_VALUE\")", "--allow-env=TANDA_TEST_VALUE"),
    ("read(\"../beside\")", "read(\"../beside/a\")", "/beside allows it"),
    ("read(\"../beside\")", "files(\"../beside/*\")", "--allow-read="),
    ("write(\"../beside\")", "write(\"../beside/b\", \"x\")", "/beside allows it"),
    ("write(\"../beside\")", "write(\"../beside/b\", \"x\"); save()", "/beside allows it"),
    ("window", "window(\"a\", 10, 10)", "--allow-window allows it"),
];

/// The project folder has a folder beside it.
fn beside() -> (TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "beside/a", "secret");
    let root = dir.path().join("p");
    std::fs::create_dir(&root).unwrap();
    (dir, root)
}

#[test]
fn what_a_test_does_not_use_need_not_be_allowed() {
    let (_dir, root) = beside();
    for (needs, used, _) in USES {
        let code = format!(
            "needs {needs}\nfn plain() -> Int {{ 2 }}\nfn other() {{ {used}; }}\ntest \"plain\" {{ assert plain() == 2 }}\nother()"
        );
        let out = tanda(&root, &["test", "-e", &code]);
        assert_eq!((out.code, out.out.as_str(), out.err.as_str()), (0, "1 passed, 0 failed\n", ""), "{code}");
        // The program itself does not start, as always.
        let run = tanda(&root, &["-e", &format!("print(\"began\"); {code}")]);
        assert!(run.code == 1 && run.out.is_empty() && run.err.starts_with("R011 needs "), "{code}\n{}{}", run.out, run.err);
        let plan = tanda(&root, &["--plan", "-e", &format!("print(\"began\"); {code}")]);
        assert_eq!((plan.code, plan.out, plan.err), (1, run.out, run.err), "{code}");
    }
}

#[test]
fn what_a_test_uses_has_to_be_allowed_also_inside_of_try() {
    let (dir, root) = beside();
    for (needs, used, option) in USES {
        for body in [
            format!("{used};"),
            "fn_used();".to_string(),
            format!("let r = try {{ {used} }};"),
            "match try { fn_used() } { Ok(_) => print(\"it worked\"), Err(e) => print(e) }".to_string(),
            format!("let r = try {{ {used} }}; assert false"),
            "[1, 2].par_map(|_| { let r = try { fn_used() }; 1 });".to_string(),
        ] {
            // There no window is allowed to anybody, so nothing is asked of the user.
            if *needs == "window" && body.contains("par_map") {
                continue;
            }
            let code = format!("needs {needs}\nfn fn_used() {{ {used}; }}\ntest \"uses\" {{ {body} }}");
            let out = tanda(&root, &["test", "-e", &code]);
            assert_eq!((out.code, out.err.as_str()), (1, ""), "{code}\n{}", out.out);
            assert!(out.out.starts_with("FAILED uses\n") && out.out.ends_with("\n0 passed, 1 failed\n"), "{code}\n{}", out.out);
            assert!(out.out.contains("\nR011 ") && out.out.contains(option) && !out.out.contains("it worked"), "{code}\n{}", out.out);
        }
    }
    assert!(!dir.path().join("beside/b").exists());
    assert_eq!(get(dir.path(), "beside/a"), "secret");
}

#[test]
fn an_option_allows_only_what_it_names() {
    let (dir, root) = beside();
    let code = "needs env(\"TANDA_TEST_VALUE\", \"PATH\"), read(\"../beside\"), write(\"x\")
        test \"one\" { assert env(\"TANDA_TEST_VALUE\") == Some(\"set\") }
        test \"two\" { env(\"PATH\"); }
        test \"three\" { assert read(\"../beside/a\") == \"secret\" }
        test \"four\" { let name = \"y\"; write(name, \"\"); }
        test \"five\" { write(\"x\", \"1\"); assert read(\"x\") == \"1\" }";
    let folder = dir.path().join("beside");
    let out = tanda(&root, &["test", "--allow-env=TANDA_TEST_VALUE", "--allow-read", folder.to_str().unwrap(), "-e", code]);
    assert!(out.out.starts_with("FAILED two\nR011 3:") && out.out.contains("--allow-env=PATH allows it\n"), "{}", out.out);
    // What the program does not declare, no option allows.
    assert!(out.out.contains("FAILED four\nR011 5:") && out.out.contains("add write(\"y\") to its needs"), "{}", out.out);
    assert!(out.out.ends_with("\n3 passed, 2 failed\n"), "{}", out.out);
    let out = tanda(&root, &["test", "--read-only", "-e", "needs write(\"x\")\ntest \"a\" { let r = try { write(\"x\", \"\") }; }"]);
    assert!(out.code == 1 && out.out.contains("the project is read only"), "{}", out.out);
}

/// `save()` is a border for changes, and not for what was refused before it.
#[test]
fn a_save_in_a_test_hides_no_refusal_and_writes_nothing() {
    let (dir, root) = beside();
    let save = "write(\"x\", \"1\"); save(); assert read(\"x\") == \"1\"";
    let code = format!(
        "needs write(\"x\", \"../beside\")\ntest \"good\" {{ {save} }}
        test \"before\" {{ let r = try {{ write(\"../beside/b\", \"\") }}; {save} }}
        test \"after\" {{ {save}; let r = try {{ write(\"../beside/b\", \"\"); save() }}; }}"
    );
    let out = tanda(&root, &["test", "-e", &code]).out;
    assert!(out.starts_with("FAILED before\nR011 ") && out.contains("\nFAILED after\nR011 "), "{out}");
    assert!(out.matches("/beside allows it").count() == 2 && out.ends_with("\n1 passed, 2 failed\n"), "{out}");
    assert!(!root.join("x").exists() && !dir.path().join("beside/b").exists());
}

/// No `needs` names a proxy, so a run starts without its permission, and a test is as that run.
#[test]
fn a_proxy_that_is_not_allowed_is_refused_in_a_test_as_in_a_run() {
    let dir = project();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let out = |args: &[&str]| {
        let mut command = command(dir.path(), args);
        for name in ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "NO_PROXY", "no_proxy"] {
            command.env_remove(name);
        }
        let done = command.env("HTTP_PROXY", format!("http://127.0.0.1:{port}")).output().unwrap();
        (done.status.code().unwrap(), String::from_utf8(done.stdout).unwrap() + &String::from_utf8(done.stderr).unwrap())
    };
    let program =
        |body: &str| format!("needs net(\"allowed.invalid\")\nfn page() -> Str {{ get(\"http://allowed.invalid/\").body }}\n{body}");
    let (allow, option) = ("--allow-net=allowed.invalid", format!("--allow-net=127.0.0.1:{port} allows it"));
    for args in [&["test", allow, "-e", &program("test \"a\" { page(); }")][..], &[allow, "-e", &program("page()")]] {
        let (code, text) = out(args);
        assert!(code == 1 && text.contains("R011 2:") && text.contains(&option), "{args:?} {text}");
    }
    let caught = "match try { page() } { Ok(_) => \"\", Err(_) => \"none\" }";
    assert_eq!(out(&[allow, "-e", &program(caught)]), (0, "none\n".into()));
    let test = program(&format!("test \"a\" {{ assert {caught} == \"none\" }}"));
    assert_eq!(out(&["test", allow, "-e", &test]), (0, "1 passed, 0 failed\n".into()));
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "nothing was sent to the proxy");
}

/// `needs exec` without names starts a run too, and there `try` catches the error.
#[test]
fn a_program_that_would_run_is_tested_as_it_runs() {
    let code = "needs exec\nfn version() -> Str { match try { exec(\"git\", [\"--version\"]).out } { Ok(v) => v, Err(_) => \"none\" } }
        test \"none\" { assert version() == \"none\" }\nversion()";
    let dir = project();
    assert_eq!(good(dir.path(), code), "none\n");
    assert_eq!(tanda(dir.path(), &["test", "-e", code]).out, "1 passed, 0 failed\n");
}

#[test]
fn the_server_goes_on_refusing_before_it_runs() {
    let dir = project();
    let mut session = Session::start(dir.path(), &["--allow-exec=git"]);
    for (needs, option) in
        [("exec(\"git\", \"cargo\")", "--allow-exec=cargo"), ("lib(\"m\")", "--allow-lib=m"), ("net(\"a.com\")", "--allow-net=a.com")]
    {
        for plan in [false, true] {
            let code = format!("needs {needs}, write(\"n\")\nprint(\"began\"); write(\"n\", \"\");");
            let (text, failed) = session.call("tanda", json!({"code": code, "plan": plan}));
            assert!(failed && text.starts_with("R011 needs ") && text.contains(option), "{text}");
        }
    }
    assert!(!dir.path().join("n").exists());
    assert_eq!(session.end(), 0);
}

/// An app: two files of functions with tests, a program that uses them, and one more in a folder that is not looked into.
fn app() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "lib/price.tanda", "fn total(n: Int) -> Int { n * 3 }\ntest \"total\" { assert total(2) == 6 }\n");
    put(root, "lib/shop.tanda", "use \"price.tanda\";\nneeds net(\"shop.example.com\")\nfn show(n: Int) -> Str { f\"{total(n)} USD\" }\nfn send() -> Str { get(\"https://shop.example.com/\") .body }\ntest \"show\" { assert show(1) == \"3 USD\" }\ntest \"same\" { assert total(1) == 3 }\n");
    put(root, "main.tanda", "use \"lib/shop.tanda\";\nneeds net(\"shop.example.com\")\nprint(show(2)); send()");
    put(root, ".old/bad.tanda", "let x: Int = \"\";");
    put(root, "notes.txt", "not a program");
    dir
}

#[test]
fn a_folder_and_several_files() {
    let dir = app();
    let root = dir.path();
    for args in [
        &["test", "."][..],
        &["test", "lib"],
        &["test", ".", "lib", "./main.tanda"],
        &["test", "lib/price.tanda", "lib/shop.tanda"],
        &["test", "main.tanda", "lib", "lib/price.tanda"],
    ] {
        let out = tanda(root, args);
        assert_eq!((out.code, out.out.as_str(), out.err.as_str()), (0, "3 passed, 0 failed\n", ""), "{args:?}");
    }
    // One file is shown as before.
    put(root, "lib/price.tanda", "fn total(n: Int) -> Int { n * 4 }\ntest \"total\" { assert total(2) == 6 }\n");
    let one = tanda(root, &["test", "lib/price.tanda"]).out;
    let line = "assert total(2) == 6: left is 8, right is 6\ntest \"total\" { assert total(2) == 6 }\n";
    assert_eq!(one, format!("FAILED total\nR005 2:23 {line}0 passed, 1 failed\n"));
    let all = tanda(root, &["test", "lib"]);
    assert_eq!(all.code, 1);
    assert!(
        all.out.starts_with(&format!(
            "FAILED lib/price.tanda: total\nlib/price.tanda: R005 2:23 {line}FAILED lib/shop.tanda: show\nlib/shop.tanda: R005 5:"
        )),
        "{}",
        all.out
    );
    assert!(all.out.ends_with("\n0 passed, 3 failed\n"), "{}", all.out);

    assert_eq!(tanda(root, &["test", "."]).out, all.out);

    // A file that is refused does not hide the others.
    put(root, "lib/a.tanda", "let x: Int = \"\";\n");
    put(root, "lib/price.tanda", "fn total(n: Int) -> Int { n * 3 }\ntest \"total\" { assert total(2) == 6 }\n");
    let out = tanda(root, &["test", "lib"]);
    assert_eq!((out.code, out.out.as_str()), (2, "3 passed, 0 failed, 1 file refused\n"));
    assert!(out.err.starts_with("lib/a.tanda: C023 1:"), "{}", out.err);
    let data: Json = serde_json::from_str(&tanda(root, &["test", "--json", "lib"]).out).unwrap();
    assert_eq!(
        (&data["ok"], &data["errors"][0]["file"], &data["tests"][0]["file"]),
        (&json!(false), &json!("lib/a.tanda"), &json!("lib/price.tanda"))
    );
    let data: Json = serde_json::from_str(&tanda(root, &["test", "--json", "lib/price.tanda"]).out).unwrap();
    assert_eq!(data, json!({"ok": true, "tests": [{"name": "total", "ok": true}]}));
}

#[test]
fn a_mistake_in_a_file_that_many_use_is_said_once() {
    let dir = app();
    put(dir.path(), "lib/price.tanda", "fn total(n: Int) -> Int { \"\" }\n");
    let out = tanda(dir.path(), &["test", "."]);
    assert_eq!((out.code, out.out.as_str()), (2, "0 passed, 0 failed, 3 files refused\n"));
    assert!(out.err.starts_with("lib/price.tanda: C") && out.err.matches("lib/price.tanda: ").count() == 1, "{}", out.err);
    let data: Json = serde_json::from_str(&tanda(dir.path(), &["test", "--json", "."]).out).unwrap();
    assert_eq!(data["errors"].as_array().map(Vec::len), Some(1), "{data}");
}

#[test]
fn a_wrong_file_is_said_before_anything_runs() {
    let dir = app();
    put(dir.path(), "empty/x.txt", "");
    let none = tanda(dir.path(), &["test", "lib", "none.tanda"]);
    assert!(none.code == 2 && none.out.is_empty() && none.err.starts_with("tanda: none.tanda: "), "{}", none.err);
    let empty = tanda(dir.path(), &["test", "empty"]);
    assert_eq!((empty.code, empty.err.as_str()), (2, "tanda: empty has no .tanda file\n"));
}
