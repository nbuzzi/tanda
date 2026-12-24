//! `Options::late`: a program may declare more than the user allowed, and gets nothing more by it.
use super::*;

/// The user allowed one name of each kind, and the program declares one more.
fn project() -> Project {
    let p = Project::with(&[("a.txt", "a")], |o| {
        let one = |name: &str| Allow::These(vec![name.into()]);
        (o.exec, o.env, o.net, o.lib) = (one("git"), one("PATH"), one("a.example.com"), one("good"));
        o.late = true;
    });
    put(&p.dir.path().join("lib/a.txt"), b"secret");
    put(&p.dir.path().join("one.txt"), b"secret");
    p
}

#[test]
fn what_is_declared_is_not_allowed_by_it() {
    let p = project();
    p.host
        .declare(&[
            need(Effect::Exec, &["git", "cargo"]),
            need(Effect::Env, &["PATH", "HOME"]),
            need(Effect::Net, &["a.example.com", "localhost"]),
            need(Effect::Lib, &["good", "./other.so"]),
            need(Effect::Read, &["../lib", "../one.txt"]),
            need(Effect::Write, &[".", "../lib", "../one.txt"]),
        ])
        .unwrap();
    assert_eq!(p.host.refused(), None, "to declare is not to use");
    assert!(matches!(p.ok("env", &["PATH"]), Value::Some(_)));
    p.ok("write", &["b.txt", "b"]);
    assert_eq!(p.host.refused(), None);

    p.fails("R011", "cannot read the variable HOME: the user has not allowed it; the option --allow-env=HOME allows it", "env", &["HOME"]);
    let first = p.host.refused().unwrap();
    assert!(first.msg.contains("--allow-env=HOME"), "{first}");
    for name in ["exec", "try_exec"] {
        let e = p.run(name, "cargo", &["--version"]).unwrap_err();
        assert_eq!((e.code, &*e.msg), ("R011", "cannot run cargo: the user has not allowed it; the option --allow-exec=cargo allows it"));
    }
    let list = Value::list(vec![]);
    let e = p.host.call("exec_in", &[Value::str("cargo"), list, Value::str("")], &[]).unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("--allow-exec=cargo"), "{e}");
    p.fails(
        "R011",
        "cannot reach localhost:1: the user has not allowed it; the option --allow-net=localhost:1",
        "get",
        &["http://localhost:1/"],
    );
    let empty = Value::Map(Arc::default());
    let e = p.host.call("post", &[Value::str("http://localhost/"), Value::str(""), empty.clone()], &[]).unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("--allow-net=localhost"), "{e}");
    let e = p.host.call("request", &[Value::str("PUT"), Value::str("http://localhost/"), Value::str(""), empty], &[]).unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("--allow-net=localhost"), "{e}");
    let f = Extern { lib: "./other.so".into(), name: "f".into(), params: vec![], result: None, span: Default::default() };
    let e = p.host.foreign(&f, &mut []).unwrap_err();
    assert!(e.code == "R011" && e.msg.ends_with("allowing everything; the option --allow-lib=./other.so allows it"), "{e}");

    let lib = paths::shown(&p.root, &dunce::canonicalize(p.dir.path().join("lib")).unwrap());
    let one = paths::shown(&p.root, &dunce::canonicalize(p.dir.path().join("one.txt")).unwrap());
    for (name, args) in [
        ("read", &["../lib/a.txt"][..]),
        ("read_bytes", &["../lib/a.txt"]),
        ("exists", &["../lib/a.txt"]),
        ("stat", &["../lib/a.txt"]),
        ("search", &["../lib/a.txt", "x"]),
        ("copy", &["../lib/a.txt", "x"]),
    ] {
        p.fails("R011", "outside of what the user allowed", name, args);
        p.fails("R011", &format!("--allow-read={lib}"), name, args);
    }
    p.fails("R011", "or the same with its folder", "files", &["../lib/*"]);
    p.fails("R011", &format!("--allow-read={one}"), "read", &["../one.txt"]);
    for (name, args) in [
        ("write", &["../lib/a.txt", "x"][..]),
        ("append", &["../lib/a.txt", "x"]),
        ("edit", &["../lib/a.txt", "s", "x"]),
        ("remove", &["../lib/a.txt"]),
        ("remove_all", &["../lib/new"]),
        ("rename", &["../lib/a.txt", "x"]),
        ("rename", &["a.txt", "../lib/x"]),
        ("copy", &["a.txt", "../lib/x"]),
    ] {
        p.fails("R011", &format!("--allow-write={lib}"), name, args);
    }
    p.fails("R011", &format!("--allow-write={one}"), "patch", &["--- /dev/null\n+++ ../one.txt\n@@ -0,0 +1 @@\n+x\n"]);
    assert_eq!(fs::read(p.dir.path().join("lib/a.txt")).unwrap(), b"secret");
    assert_eq!(fs::read(p.dir.path().join("one.txt")).unwrap(), b"secret");
    assert!(p.host.started().is_empty());
    assert_eq!(p.host.refused(), Some(first), "the first one is kept");
}

#[test]
fn what_is_not_declared_by_its_name_is_as_in_a_run() {
    let p = project();
    p.host.declare(&all_needs()).unwrap();
    let e = p.run("exec", "cargo", &[]).unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("--allow-exec=cargo"), "{e}");
    p.fails("R011", "--allow-read=", "read", &["../lib/a.txt"]);
    // A program with this `needs` starts without the option, and may catch the error there too.
    assert_eq!(p.host.refused(), None);
    p.host.declare(&[]).unwrap();
    p.fails("R011", "needs env(\"PATH\")", "env", &["PATH"]);
    p.fails("R011", "needs write(\"a.txt\")", "write", &["a.txt", "x"]);
    assert_eq!(p.host.refused(), None);
    // What is wrong in `needs` itself is said before anything runs.
    assert_eq!(p.host.declare(&[need(Effect::Write, &["src/*.rs"])]).unwrap_err().code, "R011");
    assert_eq!(p.host.declare(&[need(Effect::Net, &["a b"])]).unwrap_err().code, "R011");
}

#[test]
fn a_project_that_is_read_only_stays_so() {
    let mut p = Project::new(&[("a.txt", "a")]);
    p.again(|o| (o.read_only, o.late) = (true, true));
    p.host.declare(&[need(Effect::Write, &["a.txt"])]).unwrap();
    p.fails("R011", "read only", "write", &["a.txt", "b"]);
    assert!(p.host.refused().is_some_and(|e| e.msg.contains("read only")));
    assert_eq!(p.disk("a.txt"), "a");
}

#[cfg(unix)]
#[test]
fn a_link_does_not_lead_around_it() {
    let p = project();
    std::os::unix::fs::symlink(p.dir.path().join("lib/a.txt"), p.root.join("link.txt")).unwrap();
    p.host.declare(&[need(Effect::Read, &["../lib"])]).unwrap();
    let e = p.call("read", &["link.txt"]).unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("--allow-read="), "{e}");
    assert!(p.host.refused().is_some());
}
