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
    let f = Extern { lib: lib.into(), name: name.into(), params: params.to_vec(), result: Some(result), span: Default::default() };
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
