//! Functions of libraries: who may call them, and the files around a call.
#[path = "../../../ffi/tests/library/mod.rs"]
mod library;

use super::*;
use tanda_core::CType;

/// The project has the library of the tests as a file.
fn with_library(change: impl FnOnce(&mut Options)) -> Project {
    let p = Project::with(&[("a", "0")], change);
    fs::copy(library::library(), p.root.join("shapes.so")).unwrap();
    p
}

fn call(p: &Project, lib: &str, name: &str, params: &[CType], result: CType, args: &mut [Value]) -> Result<Value, Error> {
    let f = Extern {
        lib: lib.into(),
        name: name.into(),
        params: params.to_vec(),
        result: Some(result),
        closing: None,
        span: Default::default(),
    };
    p.host.foreign(&f, args)
}

fn same(p: &Project, lib: &str) -> Result<Value, Error> {
    call(p, lib, "same", &[CType::I64], CType::I64, &mut [Value::Int(7)])
}

fn there(p: &Project, path: &str) -> bool {
    let path = Value::str(p.root.join(path).to_str().unwrap());
    call(p, "./shapes.so", "there", &[CType::Cstr], CType::Bool, &mut [path]).unwrap() == Value::Bool(true)
}

#[test]
fn only_what_is_allowed_and_declared() {
    let these = |names: &[&str]| Allow::These(names.iter().map(|n| n.to_string()).collect());
    let p = with_library(|o| o.lib = these(&["./shapes.so", "other"]));
    assert_eq!(same(&p, "./shapes.so").unwrap(), Value::Int(7));
    // A path is allowed as it is written, and a name is never a file of the project.
    let whole = p.root.join("shapes.so");
    for name in ["shapes.so", "././shapes.so", whole.to_str().unwrap(), "", "."] {
        let e = same(&p, name).unwrap_err();
        assert!(e.code == "R011" && e.msg.contains("allowing a library is allowing everything"), "{name}: {e}");
    }
    assert_eq!(same(&p, "other").unwrap_err().code, "R012");
    assert_eq!(p.host.started(), ["./shapes.so"]);

    p.host.declare(&[need(Effect::Lib, &["other"])]).unwrap();
    assert_eq!(
        &*same(&p, "./shapes.so").unwrap_err().msg,
        "./shapes.so is not in what the program declares: add lib(\"./shapes.so\") to its needs"
    );
    p.host.declare(&[]).unwrap();
    assert_eq!(
        &*same(&p, "./shapes.so").unwrap_err().msg,
        "./shapes.so is not declared: the program has to begin with needs lib(\"./shapes.so\")"
    );
    let e = p.host.declare(&[need(Effect::Lib, &["third"])]).unwrap_err();
    assert_eq!((e.code, &*e.msg), ("R011", "needs lib(\"third\") is more than what the user allowed, and allowing a library is allowing everything; the option --allow-lib=third allows it"));
    let e = p.host.declare(&[need(Effect::Lib, &[]), need(Effect::Exec, &["x"])]);
    assert!(e.is_ok(), "without names it is whatever the user allowed: {e:?}");
    assert_eq!(same(&p, "shapes.so").unwrap_err().code, "R011");

    let p = with_library(|o| o.lib = Allow::Nothing);
    assert_eq!(same(&p, "./shapes.so").unwrap_err().code, "R011");
    assert!(p.host.started().is_empty());
}

#[cfg(windows)]
#[test]
fn names_of_windows() {
    let p = Project::with(&[], |o| o.lib = Allow::These(vec!["KERNEL32.dll".into()]));
    for name in ["kernel32", "Kernel32", "kernel32.DLL"] {
        call(&p, name, "GetTickCount", &[], CType::U32, &mut []).unwrap();
    }
    p.host.declare(&[need(Effect::Lib, &["kernel32"])]).unwrap();
    call(&p, "kernel32.dll", "GetTickCount", &[], CType::U32, &mut []).unwrap();
    for name in ["kernel32.", "kernel32 ", "kernel32.dll.", "kernel32.dll "] {
        assert_eq!(call(&p, name, "GetTickCount", &[], CType::U32, &mut []).unwrap_err().code, "R011", "{name:?}");
    }
}

/// Windows drops dots and spaces at the end of a name, and would open another file than the one that was named.
#[cfg(windows)]
#[test]
fn no_library_ends_in_a_dot_or_space() {
    let names = ["./shapes.dll.", "./shapes.dll ", "./shapes.dll. .", ".\\shapes.dll.", "./shapes.", "sub./shapes.dll", "sub /shapes.dll"];
    let project = |allow: Allow| {
        let p = Project::with(&[], |o| o.lib = allow);
        put(&p.root.join("shapes.dll"), &bytes());
        put(&p.root.join("sub/shapes.dll"), &bytes());
        p
    };
    let refused = |p: &Project, code: &str| {
        for name in names {
            let e = same(p, name).unwrap_err();
            assert!(e.code == code && (code == "R011" || e.msg.contains("dot or space")), "{name:?}: {e}");
        }
    };
    let p = project(Allow::All);
    refused(&p, "R012");
    for name in ["shapes.dll.", "shapes.dll ", "sub./shapes.dll"] {
        p.fails("R010", "dot or space", "write", &[name, "MZ"]);
    }
    // Also when the run has written the file that Windows would open
    let mut evil = bytes();
    evil.push(0);
    for path in ["shapes.dll", "sub/shapes.dll"] {
        p.host.call("write_bytes", &[Value::str(path), Value::Bytes(Arc::new(evil.clone()))], &[]).unwrap();
    }
    refused(&p, "R012");
    assert_eq!(same(&p, "./shapes.dll").unwrap_err().code, "R011");
    refused(&project(Allow::These(vec!["./shapes".into(), "sub/shapes".into()])), "R011");
}

#[test]
fn a_library_sees_pending_files_and_a_failed_run_takes_them_back() {
    let p = with_library(|_| {});
    p.ok("write", &["new", "n"]);
    p.ok("remove", &["a"]);
    assert!(there(&p, "new") && !there(&p, "a"));
    p.ok("write", &["later", "n"]);
    assert!(!p.there("later"));
    p.host.rollback(0).unwrap();
    assert_eq!((p.disk("a"), p.there("new"), p.there("later")), ("0".into(), false, false));
    p.ok("write", &["a", "1"]);
    assert!(there(&p, "a"));
    p.commit();
    p.undo();
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn a_library_is_not_called_when_the_files_cannot_be_written() {
    let p = with_library(|_| {});
    p.ok("write", &["a", "1"]);
    put(&p.root.join("a"), b"theirs");
    assert_eq!(same(&p, "./shapes.so").unwrap_err().code, "R010");
}

#[test]
fn a_plan_calls_nothing() {
    let p = with_library(|o| o.plan = true);
    p.ok("write", &["a", "1"]);
    let e = same(&p, "./shapes.so").unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("only a plan"), "{e}");
    assert_eq!((p.disk("a"), p.host.started().len()), ("0".into(), 0));
}

#[test]
fn not_after_the_time_is_over() {
    let p = with_library(|o| o.seconds = Some(0));
    assert_eq!(same(&p, "./shapes.so").unwrap_err().code, "R009");
}

/// `shapes` with the ending of this system
fn here(name: &str) -> String {
    format!("{name}{}", std::env::consts::DLL_SUFFIX)
}

fn bytes() -> Vec<u8> {
    fs::read(library::library()).unwrap()
}

#[test]
fn a_path_without_an_ending_is_one_file() {
    let these = |names: &[&str]| Allow::These(names.iter().map(|n| n.to_string()).collect());
    let file = here("shapes");
    let with = |allowed: &[&str]| {
        let p = Project::with(&[], |o| o.lib = these(allowed));
        for path in [&*file, "sub/shapes.x", "sub.x/plain"] {
            put(&p.root.join(path), &bytes());
        }
        put(&p.root.join("sub.x").join(&file), &bytes());
        p
    };
    let long = format!("./{file}");
    for allowed in ["./shapes", &long] {
        let p = with(&[allowed]);
        for name in ["./shapes", &long] {
            assert_eq!(same(&p, name).unwrap(), Value::Int(7), "{allowed} {name}");
        }
        let other = if cfg!(windows) { "./shapes.so" } else { "./shapes.dll" };
        for name in [&*file, "shapes", "./Shapes", "././shapes", "sub/../shapes", other, "./shapes.", "./"] {
            assert_eq!(same(&p, name).unwrap_err().code, "R011", "{allowed} {name}");
        }
    }
    // A name of the system is no file of the project, whichever side says it.
    let p = with(&["shapes"]);
    assert_eq!(same(&p, "./shapes").unwrap_err().code, "R011");
    assert_eq!(same(&p, "shapes").unwrap_err().code, "R012");
    // With a dot it is the file as it is written. A dot in a folder is none in the name.
    let p = with(&["sub/shapes.x", "sub.x/shapes", "sub.x/plain"]);
    assert_eq!(same(&p, "sub/shapes.x").unwrap(), Value::Int(7));
    assert_eq!(same(&p, "sub.x/shapes").unwrap(), Value::Int(7));
    let e = same(&p, "sub.x/plain").unwrap_err();
    assert!(e.code == "R012" && e.msg.contains(&here("sub.x/plain")), "{e}");
    // The message says which file it would be.
    let p = with(&["./other"]);
    let e = same(&p, "./shapes").unwrap_err();
    let want = format!("cannot load the library {long}: the user has not allowed it, and allowing a library is allowing everything; the option --allow-lib=./shapes allows it");
    assert_eq!((e.code, e.msg), ("R011", want));
}

#[test]
fn a_library_that_is_not_there_says_what_is() {
    let p = Project::new(&[]);
    let msg = |lib: &str| {
        let e = same(&p, lib).unwrap_err();
        assert_eq!(e.code, "R012", "{e}");
        e.msg
    };
    let file = here("shapes");
    assert_eq!(msg("./shapes"), format!("there is no ./{file}"));
    put(&p.root.join(format!("lib{file}")), &bytes());
    assert_eq!(
        msg("./shapes"),
        format!("there is no ./{file}, but there is ./lib{file}: rename it, because a library is never searched for")
    );
    put(&p.root.join(here("engine")), &bytes());
    let other = if cfg!(windows) { "./engine.so" } else { "./engine.dll" };
    assert_eq!(
        msg(other),
        format!("there is no {other}, but there is ./{}: write ./engine, which is the right file on every system", here("engine"))
    );
}

/// Every way of a run to put a file where the user has allowed one
#[test]
fn a_library_that_the_run_has_written_is_not_called() {
    let file = here("shapes");
    let evil = {
        let mut evil = bytes();
        evil.push(0);
        evil
    };
    let project = || {
        let p = Project::new(&[("notes", "n")]);
        put(&p.root.join(&file), &bytes());
        put(&p.root.join("store/evil.bin"), &evil);
        put(&p.root.join("bad").join(&file), &evil);
        p
    };
    #[track_caller]
    fn refused(p: &Project, lib: &str) {
        let e = same(p, lib).unwrap_err();
        assert!(e.code == "R011" && e.msg.contains("this run has written"), "{lib}: {e}");
    }
    let write = |p: &Project, to: &str| p.host.call("write_bytes", &[Value::str(to), Value::Bytes(Arc::new(evil.clone()))], &[]).unwrap();

    let p = project();
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));
    let p = if cfg!(windows) {
        // Nobody can change a library there that is loaded. So the rest is about one that is not.
        let e = p.host.call("write_bytes", &[Value::str(&*file), Value::Bytes(Arc::new(evil.clone()))], &[]).unwrap_err();
        assert!(e.code == "R010" && e.msg.contains(&file) && e.msg.contains("is loaded as a library"), "{e}");
        assert!(fs::read(p.root.join(&file)).unwrap() == bytes());
        let p = project();
        write(&p, &file);
        p
    } else {
        // It is loaded already, and still the file is another one now.
        write(&p, &file);
        p
    };
    refused(&p, "./shapes");
    refused(&p, &format!("./{file}"));
    refused(&p, p.root.join("shapes").to_str().unwrap());
    refused(&p, "store/../shapes");
    if cfg!(windows) {
        refused(&p, "./SHAPES");
        refused(&p, ".\\shapes");
    }
    // Once it is taken back, it is the one that was there.
    p.host.rollback(0).unwrap();
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));

    let p = project();
    p.ok("copy", &["store/evil.bin", &file]);
    refused(&p, "./shapes");

    let p = project();
    p.ok("remove", &[&file]);
    p.ok("rename", &["store/evil.bin", &file]);
    refused(&p, "./shapes");

    // The folder comes with everything in it.
    let p = project();
    p.ok("rename", &["bad", "new"]);
    refused(&p, "new/shapes");
    let p = project();
    p.ok("rename", &["bad", "a/b/new"]);
    same(&p, "./shapes").unwrap();
    refused(&p, "a/b/new/shapes");

    // `save` ends nothing here, nor does what comes after it.
    let p = project();
    p.ok("copy", &["store/evil.bin", "new/shapes.x"]);
    p.ok("save", &[]);
    p.ok("write", &["notes", "2"]);
    p.ok("save", &[]);
    p.host.rollback(0).unwrap();
    refused(&p, "new/shapes.x");
    // In a test nothing is final, and it is there all the same.
    let p = Project::with(&[], |o| o.hold = true);
    write(&p, "new/shapes.x");
    p.ok("save", &[]);
    refused(&p, "new/shapes.x");

    // With text, in steps: in the end the file begins as a library does.
    let p = Project::new(&[("b.x", "Z")]);
    p.ok("write", &["a.x", "\x7fEL"]);
    p.ok("append", &["a.x", "F"]);
    refused(&p, "./a.x");
    p.ok("edit", &["b.x", "Z", "\x7fELF"]);
    refused(&p, "./b.x");
    p.ok("patch", &["--- /dev/null\n+++ b/c.x\n@@ -0,0 +1 @@\n+\x7fELF\n"]);
    refused(&p, "./c.x");

    // The library may load what stands beside it.
    let p = project();
    write(&p, &here("Helper"));
    let e = same(&p, "./shapes").unwrap_err();
    assert!(e.code == "R011" && e.msg.contains(&format!("written {} beside", here("Helper"))) && e.msg.contains("beside"), "{e}");
    // Other files do no harm, and neither does a library in another folder.
    let p = project();
    p.ok("write", &["notes", "2"]);
    write(&p, "else/helper.x");
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));
    // What a run before this one has written is there, as the user sees it.
    let mut p = project();
    write(&p, &file);
    p.commit();
    p.again(|_| {});
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));
}

#[cfg(unix)]
#[test]
fn a_link_hides_no_library_that_the_run_has_written() {
    let p = Project::new(&[]);
    let evil = Value::Bytes(Arc::new(bytes()));
    std::os::unix::fs::symlink("data/real.x", p.root.join("shapes.so")).unwrap();
    std::os::unix::fs::symlink("data", p.root.join("folder")).unwrap();
    put(&p.root.join("data/real.x"), &bytes());
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));
    p.host.call("write_bytes", &[Value::str("data/other.x"), evil.clone()], &[]).unwrap();
    // Beside the file that the link leads to, where it is looked for as well
    for lib in ["./shapes", "folder/other.x", "folder/real.x"] {
        assert_eq!(same(&p, lib).unwrap_err().code, "R011", "{lib}");
    }
    p.host.rollback(0).unwrap();
    // The link goes away, and a folder of the program takes its place.
    p.ok("remove", &["folder"]);
    p.host.call("write_bytes", &[Value::str("folder/real.x"), evil], &[]).unwrap();
    assert_eq!(same(&p, "folder/real.x").unwrap_err().code, "R011");
    assert_eq!(same(&p, "data/real.x").unwrap(), Value::Int(7));
}

#[cfg(windows)]
#[test]
fn a_junction_hides_no_library_that_the_run_has_written() {
    let p = Project::new(&[]);
    let outside = p.dir.path().join("out");
    for path in [p.root.join("data/real.x"), p.root.join("store/sub/real.x"), outside.join("theirs.x")] {
        put(&path, &bytes());
    }
    p.junction("folder", &p.root.join("data"));
    p.junction("deep", &p.root.join("store/sub"));
    p.junction("way", &outside);
    let write = |path: &str| p.host.call("write_bytes", &[Value::str(path), Value::Bytes(Arc::new(bytes()))], &[]);
    let refused = |libs: &[&str]| {
        for lib in libs {
            let e = same(&p, lib).unwrap_err();
            assert!(e.code == "R011" && e.msg.contains("this run has written"), "{lib}: {e}");
        }
    };
    // Written in the folder and called through the junction, and the other way round. `real.x` stands beside it.
    write("data/other.x").unwrap();
    refused(&["folder/other.x", "FOLDER\\Other.X", "data/other.x", "folder/real.x"]);
    p.host.rollback(0).unwrap();
    write("folder/new.x").unwrap();
    refused(&["data/new.x", "folder/new.x", "data/real.x"]);
    p.host.rollback(0).unwrap();
    assert_eq!(same(&p, "folder/real.x").unwrap(), Value::Int(7));

    // `deep/..` is `store`, where nothing is. Windows would take the one of the project, which the run has written.
    write("mine.x").unwrap();
    let e = same(&p, "deep/../mine.x").unwrap_err();
    assert!(e.code == "R012" && e.msg.contains("there is no"), "{e}");
    refused(&["mine.x/../mine.x", "./mine.x"]);

    // Out of the project the run writes nothing. A folder of its own in the place of the junction is its own.
    assert_eq!(write("way/theirs.x").unwrap_err().code, "R011");
    assert_eq!(same(&p, "way/theirs.x").unwrap(), Value::Int(7));
    p.ok("remove_all", &["way"]);
    write("way/theirs.x").unwrap();
    refused(&["way/theirs.x"]);
    assert!(fs::read(outside.join("theirs.x")).unwrap() == bytes());
}

/// The same functions in a file that is another one
fn others() -> Vec<u8> {
    [bytes(), vec![0]].concat()
}

/// The runs of a server share the process, and what one of them has written is not what the user allowed for the others.
#[test]
fn a_library_of_a_run_that_has_not_ended_is_not_called_by_others() {
    let file = here("shapes");
    let p = Project::new(&[]);
    put(&p.root.join(&file), &bytes());
    let write = |host: &LocalHost, path: &str| {
        host.call("write_bytes", &[Value::str(path), Value::Bytes(Arc::new(others()))], &[]).unwrap();
        host.change().flush(&|| Ok(())).unwrap();
    };
    let refused = |other: &Project| {
        let e = same(other, "./shapes").unwrap_err();
        assert!(e.code == "R011" && e.msg.contains("another run that has not ended"), "{e}");
    };
    let other = Project { host: open(&p.root, |_| {}), root: p.root.clone(), dir: tempfile::tempdir().unwrap() };
    // A run that says nothing about libraries can write one too.
    p.host.declare(&[need(Effect::Write, &[])]).unwrap();
    write(&p.host, &file);
    refused(&other);
    p.host.rollback(0).unwrap();
    write(&p.host, &here("helper"));
    refused(&other);
    p.host.take_back().unwrap();
    assert_eq!(same(&other, "./shapes").unwrap(), Value::Int(7));

    // After its end it is a run before this one. What `save` wrote counts until then.
    for ends in [true, false] {
        let p = Project::new(&[]);
        put(&p.root.join(&file), &bytes());
        let other = Project { host: open(&p.root, |_| {}), root: p.root.clone(), dir: tempfile::tempdir().unwrap() };
        write(&p.host, &file);
        p.ok("save", &[]);
        refused(&other);
        match ends {
            true => drop(p.host.commit().unwrap()),
            false => drop(p.host),
        }
        assert_eq!(same(&other, "./shapes").unwrap(), Value::Int(7));
    }
}

/// A system keeps a library in memory under its path, whatever the file is later.
#[test]
fn a_library_that_was_replaced_is_not_the_one_in_memory() {
    let mut p = Project::new(&[]);
    let (file, away) = (p.root.join(here("shapes")), p.root.join("away.x"));
    put(&file, &bytes());
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));
    fs::rename(&file, &away).unwrap();
    put(&file, &others());
    p.again(|_| {});
    let e = same(&p, "./shapes").unwrap_err();
    assert!(e.code == "R012" && e.msg.contains("was replaced after it was loaded: start the server again"), "{e}");
    // The same contents are the same library, also with another time.
    put(&file, &bytes());
    p.again(|_| {});
    assert_eq!(same(&p, "./shapes").unwrap(), Value::Int(7));
}

/// There are more names for a file than anybody can compare. What counts is which file is opened.
#[test]
fn a_library_that_the_run_has_written_has_no_other_name() {
    let p = Project::new(&[("else/a", "")]);
    p.host.call("write_bytes", &[Value::str("made/a.x"), Value::Bytes(Arc::new(bytes()))], &[]).unwrap();
    p.host.change().flush(&|| Ok(())).unwrap();
    fs::hard_link(p.root.join("made/a.x"), p.root.join("else/b.x")).unwrap();
    let mut names = vec!["else/b.x".to_string()];
    if cfg!(windows) {
        let path = p.root.join("made/a.x").to_str().unwrap().replace('\\', "/").replacen(':', "$", 1);
        // Only where this user may open the disk under that name
        let shares = ["//localhost/", "//127.0.0.1/", "//LOCALHOST/"].map(|computer| format!("{computer}{path}"));
        names.extend(shares.into_iter().filter(|name| Path::new(name).exists()));
    }
    for name in names {
        let e = same(&p, &name).unwrap_err();
        assert!(e.code == "R011" && e.msg.contains("this run has written"), "{name}: {e}");
        // Also when it is the only one that the user allows
        let only = Project {
            host: open(&p.root, |o| o.lib = Allow::These(vec![name.clone()])),
            root: p.root.clone(),
            dir: tempfile::tempdir().unwrap(),
        };
        let e = same(&only, &name).unwrap_err();
        assert!(e.code == "R011" && e.msg.contains("another run that has not ended"), "{name}: {e}");
    }
}

#[test]
fn what_a_system_could_load() {
    let dir = tempfile::tempdir().unwrap();
    let is = |name: &str, bytes: &[u8]| {
        put(&dir.path().join(name), bytes);
        crate::disk::is_library(&dir.path().join(name))
    };
    let windows = |at: u32, mark: &[u8]| {
        let mut file = vec![0; 0x3C];
        file[..2].copy_from_slice(b"MZ");
        file.extend(at.to_le_bytes());
        file.resize(0x80, 0);
        [file, mark.to_vec()].concat()
    };
    assert!(is("a", &windows(0x80, b"PE\0\0")) && is("b", b"\x7fELF") && is("c", &[0xCF, 0xFA, 0xED, 0xFE, 1]));
    assert!(is("own", &bytes()));
    // A text about MZ, a place that is not there, and what else begins like that
    let text = "MZ is how a program of Windows begins. ".repeat(9);
    for (i, no) in [&b""[..], b"M", b"MZ", text.as_bytes(), &windows(0x80, b"PE"), &windows(0x80, b"NE\0\0"), &windows(u32::MAX, b"PE\0\0")]
        .iter()
        .enumerate()
    {
        assert!(!is(&format!("no{i}"), no), "{i}");
    }
    // What cannot be read may be anything.
    assert!(crate::disk::is_library(&dir.path().join("not there")) && crate::disk::is_library(dir.path()));
}

/// A second run in the same project
fn beside(p: &Project) -> Project {
    Project { host: open(&p.root, |o| o.seconds = None), root: p.root.clone(), dir: tempfile::tempdir().unwrap() }
}

fn write_library(host: &LocalHost, path: &str) -> Result<Value, Error> {
    host.call("write_bytes", &[Value::str(path), Value::Bytes(Arc::new(others()))], &[])?;
    host.change().flush(&|| host.left().map(drop))?;
    Ok(Value::Unit)
}

/// The code of a library runs while it is loaded, and can take as long as it likes. Only who writes in its place waits for that. The
/// system lets no new thread begin meanwhile, so all of them are there before, and have done everything once.
#[test]
fn a_library_that_takes_long_to_load_holds_up_nobody() {
    use std::sync::mpsc::{channel, TryRecvError};
    type Work = fn(&Project, &str) -> Result<Value, Error>;
    let write: Work = |p, path| write_library(&p.host, path);
    let p = Project::with(&[], |o| o.seconds = None);
    let gate = tempfile::tempdir().unwrap();
    put(&p.root.join("slow/slow.x"), &fs::read(library::slow(gate.path())).unwrap());
    put(&p.root.join("second/shapes.x"), &bytes());
    put(&p.root.join("n"), b"0");
    let early = beside(&p);
    write_library(&early.host, "early/a.x").unwrap();
    // One that wrote a library before, one that writes nothing of the kind, and some that write one now and end in every way
    let others = |p: &Project, early: Project, folder: &str| {
        drop(early.host.commit().unwrap());
        drop(early);
        let plain = beside(p);
        plain.ok("write", &[&format!("{folder}/plain"), "1"]);
        plain.host.commit().unwrap();
        drop(plain);
        for end in 0..3 {
            let now = beside(p);
            write_library(&now.host, &format!("{folder}/{end}.x")).unwrap();
            match end {
                0 => drop(now.host.commit().unwrap()),
                1 => now.host.take_back().unwrap(),
                _ => {}
            }
        }
    };
    let (ready, is_ready) = channel();
    let (says, said) = channel();
    let (asks, asked) = channel::<(Arc<Project>, Work, &str)>();
    let (answers, answered) = channel();
    let (p, gate) = (&p, gate.path());
    std::thread::scope(|scope| {
        let writer_ready = ready.clone();
        scope.spawn(move || {
            others(p, beside(p), "warm-writer");
            writer_ready.send(()).unwrap();
            // Not `recv`: the first wait of a thread is something that needs the system too.
            until("no more is asked", || {
                let (late, work, path) = match asked.try_recv() {
                    Ok(next) => next,
                    Err(e) => return e == TryRecvError::Disconnected,
                };
                answers.send(work(&late, path)).unwrap();
                false
            });
        });
        scope.spawn(move || {
            others(p, beside(p), "warm-others");
            ready.send(()).unwrap();
            until("the library begins", || gate.join("in").exists());
            others(p, early, "now");
            says.send("others").unwrap();
            // Over it, and beside it: they wait, until they are stopped.
            for path in ["slow/slow.x", "slow/helper.x"] {
                let late = Arc::new(beside(p));
                asks.send((late.clone(), write, path)).unwrap();
                if cfg!(windows) && path == "slow/slow.x" {
                    // The system holds the file, now and as long as the process lives, so there is nothing to wait for.
                    until("it is refused", || {
                        answered.try_recv().is_ok_and(|end| {
                            let e = end.unwrap_err();
                            assert!(e.code == "R010" && e.msg.contains("is being loaded as a library in this process"), "{e}");
                            true
                        })
                    });
                    continue;
                }
                until("it waits", || {
                    let early = answered.try_recv();
                    assert!(early.is_err(), "{path}: {early:?}");
                    crate::written::waiting(&p.root)
                });
                // Whoever comes while it waits does not wait behind it.
                let text = beside(p);
                text.ok("write", &["text", path]);
                text.host.commit().unwrap();
                late.host.stop().unwrap();
                until("it was stopped", || match answered.try_recv() {
                    Ok(end) => end.unwrap_err().code == "R009",
                    Err(_) => false,
                });
            }
            assert!(!p.root.join("slow/helper.x").exists());
            says.send("late").unwrap();
            // A second library waits for the first one, as long as the run may take, or until it is stopped.
            let short = open(&p.root, |o| o.seconds = Some(1));
            let short = Project { host: short, root: p.root.clone(), dir: tempfile::tempdir().unwrap() };
            assert_eq!(same(&short, "second/shapes.x").unwrap_err().code, "R009");
            let second = Arc::new(beside(p));
            asks.send((second.clone(), same, "second/shapes.x")).unwrap();
            second.host.stop().unwrap();
            until("it was stopped", || answered.try_recv().is_ok_and(|end| end.unwrap_err().code == "R009"));
            says.send("second").unwrap();
            // What it knew when it began to wait may not be true any more when it goes on.
            let old = Arc::new(beside(p));
            old.ok("edit", &["n", "0", "1"]);
            asks.send((old.clone(), write, "slow/last.x")).unwrap();
            until("it waits", || crate::written::waiting(&p.root));
            let other = beside(p);
            other.ok("write", &["n", "2"]);
            other.host.commit().unwrap();
            // Its code runs already, and none of its functions is called after a stop.
            assert_eq!((p.host.started(), second.host.started()), (vec!["slow/slow.x".to_string()], vec![]));
            p.host.stop().unwrap();
            says.send("old").unwrap();
            until("it goes on", || {
                answered.try_recv().is_ok_and(|end| {
                    let e = end.unwrap_err();
                    assert!(e.code == "R010" && e.msg.starts_with("n was changed by someone else"), "{e}");
                    true
                })
            });
            assert!(p.disk("n") == "2" && !p.root.join("slow/last.x").exists());
        });
        is_ready.recv().and(is_ready.recv()).unwrap();
        let loading = scope.spawn(|| same(p, "slow/slow.x"));
        // A failure of this test is a wait, so the library goes on whatever happens.
        let long = std::time::Duration::from_secs(40);
        let said = [(); 4].map(|()| said.recv_timeout(long));
        put(&gate.join("out"), b"");
        assert_eq!(said, [Ok("others"), Ok("late"), Ok("second"), Ok("old")]);
        assert_eq!(loading.join().unwrap().unwrap_err().code, "R009");
    });
    // It is loaded, and a run that did not do that itself still says that it called it.
    let next = beside(p);
    assert_eq!((same(&next, "slow/slow.x").unwrap(), next.host.started().len()), (Value::Int(7), 1));
    // Now nobody loads it any more.
    write_library(&beside(p).host, "slow/helper.x").unwrap();
}

/// Whatever writes waits in the same way, and then looks at everything again. Here nothing is really loaded.
#[test]
fn a_save_waits_for_a_library_like_the_end_of_a_run() {
    type Work = fn(&Project) -> Result<(), Error>;
    let save: Work = |p| p.call("save", &[]).map(drop);
    let commit: Work = |p| p.host.commit().map(drop);
    let p = Project::with(&[], |o| o.seconds = None);
    put(&p.root.join("slow/slow.x"), &bytes());
    let wait = |work: Work, meanwhile: &dyn Fn(&Project)| {
        put(&p.root.join("n"), b"0");
        let _ = fs::remove_file(p.root.join("slow/new.x"));
        let run = beside(&p);
        run.ok("write", &["first", "1"]);
        run.ok("save", &[]);
        run.ok("edit", &["n", "0", "1"]);
        run.host.call("write_bytes", &[Value::str("slow/new.x"), Value::Bytes(Arc::new(bytes()))], &[]).unwrap();
        let Ok(loading) = crate::written::load(0, &[p.root.join("slow/slow.x")]) else { panic!() };
        let end = std::thread::scope(|scope| {
            let end = scope.spawn(|| work(&run));
            until("it waits", || crate::written::waiting(&p.root));
            let other = beside(&p);
            other.ok("write", &["text", "1"]);
            other.host.commit().unwrap();
            assert!(!end.is_finished());
            meanwhile(&run);
            drop(loading);
            end.join().unwrap()
        });
        let names = fs::read_dir(p.root.join("slow")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        assert_eq!(names, if end.is_ok() { vec!["new.x", "slow.x"] } else { vec!["slow.x"] }, "no temporary files");
        (run, end)
    };
    let changes = |_: &Project| {
        let other = beside(&p);
        other.ok("write", &["n", "2"]);
        other.host.commit().unwrap();
    };
    // Good: what is saved is there, and nobody loads it before the run has ended.
    let (run, end) = wait(save, &|_| {});
    end.unwrap();
    assert_eq!((p.disk("n"), same(&beside(&p), "slow/new.x").unwrap_err().code), ("1".into(), "R011"));
    run.host.take_back().unwrap();
    assert!(p.disk("n") == "1" && same(&beside(&p), "slow/slow.x").is_ok());
    // Somebody changed a file meanwhile: all since the last `save` is dropped, no library stays noted, and the run goes on.
    let (run, end) = wait(save, &changes);
    let e = end.unwrap_err();
    assert_eq!(e.msg, "n was changed by another program; the changes of 2 files since the last save() are dropped");
    assert!(p.disk("n") == "2" && same(&beside(&p), "slow/slow.x").is_ok());
    run.ok("edit", &["n", "2", "3"]);
    run.ok("save", &[]);
    assert_eq!(p.disk("n"), "3");
    // The end of a run says it in its own way.
    let (_run, end) = wait(commit, &changes);
    assert!(end.unwrap_err().msg.starts_with("n was changed by someone else") && p.disk("n") == "2");
    // Stopped while it waits
    for work in [save, commit] {
        let (_run, end) = wait(work, &|run| run.host.stop().unwrap());
        assert_eq!((end.unwrap_err().code, p.disk("n"), p.disk("first")), ("R009", "0".into(), "1".into()));
        assert!(same(&beside(&p), "slow/slow.x").is_ok());
    }
}

/// One file is written, the next one fails, and somebody has changed the first, so it stays.
#[test]
fn a_library_that_could_not_be_taken_back_is_not_called() {
    let mut stayed = 0;
    for failed in 0..30 {
        let p = Project::new(&[]);
        let file = p.root.join("a/shapes.x");
        for path in ["a/shapes.x", "b/c"] {
            p.host.call("write_bytes", &[Value::str(path), Value::Bytes(Arc::new(bytes()))], &[]).unwrap();
        }
        let first = file.clone();
        let changes = move || {
            if fs::metadata(&first).is_ok_and(|m| m.len() == bytes().len() as u64) {
                fs::OpenOptions::new().append(true).open(&first).and_then(|mut f| std::io::Write::write_all(&mut f, b"0")).unwrap();
            }
        };
        crate::disk::trouble::LEFT.set(Some(failed));
        crate::disk::trouble::BEFORE.set(Some(Box::new(changes)));
        let saved = p.call("save", &[]);
        crate::disk::trouble::BEFORE.set(None);
        if crate::disk::trouble::LEFT.take().is_some() {
            assert!(stayed > 0);
            return;
        }
        if saved.is_err() && file.exists() {
            stayed += 1;
            let e = same(&p, "a/shapes.x").unwrap_err();
            assert!(e.code == "R011" && e.msg.contains("this run has written"), "{failed}: {e}");
        }
    }
    panic!("it never works");
}

/// The last call has to be possible, whatever has happened to the file.
#[test]
fn a_library_whose_file_is_gone() {
    use tanda_core::foreign::Closing;
    let mut p = Project::new(&[]);
    let (file, away) = (p.root.join("shapes.x"), p.root.join("away.x"));
    put(&file, &bytes());
    let closing = Arc::new(Closing::new("./shapes.x", "nothing", Default::default()));
    let call = |p: &Project, name: &str| {
        let f = Extern {
            lib: "./shapes.x".into(),
            name: name.into(),
            params: vec![],
            result: None,
            closing: Some(closing.clone()),
            span: Default::default(),
        };
        p.host.foreign(&f, &mut [])
    };
    let removed = |p: &Project| {
        let e = call(p, "stack").unwrap_err();
        assert!(e.code == "R012" && e.msg.contains("was removed after it was loaded"), "{e}");
    };
    call(&p, "stack").unwrap();
    // Somebody else takes it away, which nobody tells this run, and then the run changes files.
    fs::rename(&file, &away).unwrap();
    p.ok("write", &["a", "1"]);
    removed(&p);
    assert!(closing.is_owed());
    call(&p, "nothing").unwrap();
    assert!(!closing.is_owed());
    // The same with another one in its place
    put(&file, &others());
    p.ok("write", &["a", "2"]);
    assert_eq!(call(&p, "stack").unwrap_err().code, "R012");
    call(&p, "nothing").unwrap();
    // A run that has not called it finds nothing.
    fs::remove_file(&file).unwrap();
    p.again(|_| {});
    removed(&p);
    assert_eq!(call(&p, "nothing").unwrap_err().code, "R012");
}

/// The files are written before the libraries are closed. When that does not work they are closed all the same, and the run fails.
#[test]
fn an_error_at_the_end_of_a_program_is_not_lost() {
    use tanda_core::{foreign::Closing, End};
    let begin = |saves: bool| {
        let p = with_library(|_| {});
        fs::copy(library::library(), p.root.join(here("shapes"))).unwrap();
        let closing = Arc::new(Closing::new("./shapes", "nothing", Default::default()));
        let f = Extern { name: "stack".into(), closing: Some(closing.clone()), ..closing.function() };
        if saves {
            p.ok("save", &[]);
        }
        // Refused before it enters the library, which stays free
        p.host.foreign(&f, &mut [Value::Int(1)]).unwrap_err();
        assert!(p.host.not_closed().is_empty());
        p.host.foreign(&f, &mut []).unwrap();
        assert_eq!(p.host.not_closed(), ["./shapes"]);
        p.ok("edit", &["a", "0", "1"]);
        p.ok("write", &["b", "1"]);
        (p, closing)
    };
    let is_closed = |p: &Project, closing: &Closing| p.host.not_closed().is_empty() && !closing.is_owed();
    for saves in [false, true] {
        let (p, closing) = begin(saves);
        p.host.end(&[], End::Good);
        assert!(is_closed(&p, &closing) && p.disk("a") == "1");
        p.host.commit().unwrap();

        // As `tanda test` ends, and as a program does
        for test in [false, true] {
            let (p, closing) = begin(saves);
            put(&p.root.join("a"), b"2");
            p.host.end(&[], End::Good);
            assert!(is_closed(&p, &closing));
            let e = if test { p.host.take_back().unwrap_err() } else { p.host.commit().unwrap_err() };
            assert!(e.code == "R010" && e.msg.contains("a was changed by"), "{e}");
            p.host.take_back().unwrap();
            assert!(p.disk("a") == "2" && !p.root.join("b").exists());
        }

        let (p, closing) = begin(saves);
        p.host.end(&[], End::Failed);
        assert!(is_closed(&p, &closing) && p.disk("a") == "0");
        p.host.take_back().unwrap();

        // Nothing is written after a stop, and the library is closed.
        let (p, closing) = begin(saves);
        p.host.interrupt();
        p.host.end(&[], End::Good);
        assert!(is_closed(&p, &closing) && p.disk("a") == "0");
        p.host.stop().unwrap();
    }
}

/// Its length and its time are what they were.
#[cfg(unix)]
#[test]
fn a_library_that_was_changed_in_its_place() {
    use std::io::{Seek, SeekFrom, Write};
    let mut p = Project::new(&[]);
    let file = p.root.join("shapes.x");
    put(&file, &others());
    let time = fs::metadata(&file).unwrap().modified().unwrap();
    let change = |to: u8| {
        let mut f = fs::OpenOptions::new().write(true).open(&file).unwrap();
        f.seek(SeekFrom::End(-1)).and_then(|_| f.write_all(&[to])).unwrap();
        f.set_modified(time).unwrap();
    };
    let mut again = || {
        p.again(|_| {});
        same(&p, "./shapes.x").map_err(|e| e.code)
    };
    assert_eq!(again(), Ok(Value::Int(7)));
    // At once, when the clock of the disk may not have moved
    change(1);
    assert_eq!(again(), Err("R012"));
    change(0);
    // And when the last change is so old that its time is enough
    std::thread::sleep(std::time::Duration::from_millis(2100));
    assert_eq!((again(), again()), (Ok(Value::Int(7)), Ok(Value::Int(7))));
    change(1);
    assert_eq!(again(), Err("R012"));
}

/// Another program lets go of a file at some time, and this process never does.
#[test]
fn nobody_waits_for_a_loaded_library() {
    use crate::disk::{self, trouble::HELD};
    let p = with_library(|_| {});
    let (lib, other) = (p.root.join(here("shapes")), p.root.join("other"));
    fs::copy(library::library(), &lib).unwrap();
    put(&other, b"1");
    let open = |path: &Path| disk::patient(|| disk::open_once(path, fs::File::options().read(true))).map(drop);
    type Does<'a> = &'a dyn Fn(&Path) -> std::io::Result<()>;
    let does: [(&str, Does); 3] = [
        ("open", &open),
        ("rename", &|path| disk::patient(|| disk::rename(&other, path))),
        ("remove", &|path| disk::patient(|| disk::remove(path))),
    ];
    let tries = |f: Does| {
        HELD.set(5);
        let done = f(&lib);
        (done, 5 - HELD.replace(0))
    };
    same(&p, "./shapes").unwrap();
    for (name, f) in does {
        let (done, tried) = tries(f);
        let e = done.unwrap_err();
        assert!(tried == 1 && !disk::in_use(&e) && e.to_string().contains("loaded as a library"), "{name}: {tried} {e}");
    }
    HELD.set(5);
    open(&other).unwrap();
    assert_eq!(HELD.get(), 0);
}

/// What a program can do about it is in the message, and works.
#[cfg(windows)]
#[test]
fn a_loaded_library_cannot_be_changed_on_windows() {
    let p = Project::new(&[]);
    put(&p.root.join("shapes.dll"), &bytes());
    put(&p.root.join("other.bin"), &others());
    same(&p, "./shapes").unwrap();
    let new = Value::Bytes(Arc::new(others()));
    for (name, args) in [("write_bytes", [Value::str("shapes.dll"), new]), ("copy", [Value::str("other.bin"), Value::str("shapes.dll")])] {
        let e = p.host.call(name, &args, &[]).unwrap_err();
        let want = "shapes.dll is loaded as a library in this process, so it cannot be changed: start the server again, or remove it and write a new one";
        assert_eq!((e.code, &*e.msg), ("R010", want), "{name}");
    }
    p.ok("remove", &["shapes.dll"]);
    p.ok("copy", &["other.bin", "shapes.dll"]);
    p.commit();
    assert!(fs::read(p.root.join("shapes.dll")).unwrap() == others());
}
