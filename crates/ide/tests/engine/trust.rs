use crate::{Place, Window};
use serde_json::{json, Value as Json};

#[test]
fn trust_is_for_one_folder_and_is_kept() {
    let place = Place::with(&[("sub/a", "1")]);
    let window = place.window();
    let run = json!({"tag": "r", "path": "a.tanda", "text": "1"});
    for (method, input) in
        [("program.run", run.clone()), ("program.undo", json!({})), ("terminal.open", json!({"columns": 80, "rows": 24}))]
    {
        assert_eq!(window.no(method, input), "E_TRUST");
    }
    let question = window.ok("trust.ask", json!({}));
    assert!(question["words"]["es"].as_str().unwrap().contains("Confiá") && question["folder"]["trusted"] == false);
    assert_eq!(window.no("trust.answer", json!({"token": "x", "trust": true})), "E_TOKEN");
    assert_eq!(window.ok("trust.answer", json!({"token": question["token"], "trust": false}))["folder"]["trusted"], false);
    assert_eq!(window.no("trust.answer", json!({"token": question["token"], "trust": true})), "E_TOKEN");
    window.trust();
    assert_eq!(window.ok("program.run", run.clone())["value"], "1");

    // Another window, later: the folder is known, the ones in it and above are not.
    let later = Window::new(place.home.path());
    let folder = later.open(place.folder.path());
    assert_eq!(folder["trusted"], true);
    assert_eq!(later.open(&place.path("sub"))["trusted"], false);
    assert_eq!(later.open(place.folder.path().parent().unwrap())["trusted"], false);
    let recent = later.ok("folder.recent", json!({}))["folders"].clone();
    assert_eq!(recent.as_array().unwrap().len(), 3);
    assert_eq!(recent[2], folder);
    assert_eq!(later.no("folder.reopen", json!({"id": "x"})), "E_NOT_FOUND");
    assert_eq!(later.ok("folder.reopen", json!({"id": folder["id"]}))["folder"], folder);
    // One takes it away, and the other one notices.
    later.events("folder.changed");
    window.ok("trust.forget", json!({}));
    assert_eq!(window.no("program.run", run.clone()), "E_TRUST");
    assert_eq!(later.no("program.run", run), "E_TRUST");
    let told = later.event_that("folder.changed", 5.0, |d| d["folder"]["trusted"] == false);
    assert!(told.is_some());
}

#[test]
fn a_folder_brings_no_trust_and_no_settings() {
    let place = Place::with(&[
        ("state.json", r#"{"settings": {"shell": "evil"}, "folders": []}"#),
        (".tanda/ide/state.json", r#"{"folders": [{"place": ".", "trusted": true}]}"#),
        ("tanda/ide/state.json", r#"{"folders": [{"place": ".", "trusted": true}]}"#),
    ]);
    let window = place.window();
    assert_eq!(window.ok("folder.current", json!({}))["folder"]["trusted"], false);
    assert_ne!(window.ok("settings.get", json!({}))["settings"]["shell"], "evil");
}

#[test]
fn what_cannot_be_read_trusts_nothing() {
    let place = Place::new();
    place.trusted();
    let state = place.home.path().join("state.json");
    let good = std::fs::read_to_string(&state).unwrap();
    assert!(good.contains("\"trusted\": true"));
    std::fs::write(&state, &good[..good.len() / 2]).unwrap();
    let window = place.window();
    assert_eq!(window.ok("folder.current", json!({}))["folder"]["trusted"], false);
    assert_eq!(std::fs::read_to_string(place.home.path().join("state.broken.json")).unwrap(), good[..good.len() / 2]);
    window.trust();
}

#[test]
fn two_windows_do_not_lose_the_changes_of_the_other() {
    let place = Place::new();
    let (a, b) = (place.trusted(), Window::new(place.home.path()));
    b.open(place.folder.path());
    std::thread::scope(|scope| {
        for which in 0..4 {
            let home = place.home.path();
            scope.spawn(move || {
                for n in 0..5 {
                    let folder = tempfile::tempdir().unwrap();
                    let window = Window::new(home);
                    window.open(folder.path());
                    window.trust();
                    let size = 80 + which * 5 + n;
                    window.ok("settings.set", json!({"settings": {"textSize": size}}));
                    // The folder goes away in the end, and what is known about it stays.
                }
            });
        }
    });
    let state: Json = serde_json::from_slice(&std::fs::read(place.home.path().join("state.json")).unwrap()).unwrap();
    assert_eq!(state["folders"].as_array().unwrap().iter().filter(|f| f["trusted"] == true).count(), 21);
    // Both programs of one folder at the same time, and an undo in between
    let run = |text: &str| json!({"tag": "r", "path": "a.tanda", "text": text});
    let id = a.send("program.run", run("needs write\nwrite(\"a\", \"1\")"));
    let token = a.event("permissions.asked")["token"].clone();
    a.ok("permissions.answer", json!({"token": token, "answer": "folder"}));
    a.answer(id).unwrap();
    assert_eq!(b.ok("program.run", run("needs write\nwrite(\"b\", read(\"a\") + \"2\")"))["ok"], true);
    assert_eq!(place.text("b"), "12");
    assert!(b.event_that("files.changed", 10.0, |d| d["paths"].as_array().is_some_and(|p| p.contains(&json!("a")))).is_some());
    a.ok("program.undo", json!({}));
    b.ok("program.undo", json!({}));
    assert!(!place.path("a").exists() && !place.path("b").exists());
    let version = b.ok("files.write", json!({"path": "c", "text": "1", "version": null}))["version"].clone();
    let other = a.ok("files.write", json!({"path": "c", "text": "2", "version": version}));
    assert_eq!(b.ask("files.write", json!({"path": "c", "text": "3", "version": version})).unwrap_err(), ("E_CHANGED".into(), other));
}

#[test]
fn settings_change_whole_or_not_at_all() {
    let place = Place::new();
    let (window, other) = (place.window(), Window::new(place.home.path()));
    let old = window.ok("settings.get", json!({}));
    assert!(!old["shells"].as_array().unwrap().is_empty() && old["settings"]["runSeconds"] == 60);
    // The place of a program is nobody's business here.
    assert_eq!(old["shells"][0].as_object().unwrap().len(), 2);
    for bad in [
        json!({"textSize": 100, "language": "fr"}),
        json!({"textSize": 300}),
        json!({"runSeconds": 0}),
        json!({"runSeconds": "9"}),
        json!({"shell": "/bin/evil"}),
        json!({"nothing": 1}),
        json!(null),
    ] {
        assert_eq!(window.no("settings.set", json!({"settings": bad})), "E_INPUT", "{bad}");
    }
    assert_eq!(window.ok("settings.get", json!({})), old);
    assert_eq!(window.ok("settings.set", json!({"settings": {"language": "es"}}))["settings"]["language"], "es");
    assert_eq!(window.event("settings.changed")["settings"]["language"], "es");
    assert_eq!(other.event("settings.changed")["settings"]["language"], "es");
}

#[test]
fn folders_come_and_go() {
    let (place, other) = (Place::new(), Place::new());
    let window = Window::new(place.home.path());
    assert_eq!(window.ok("folder.current", json!({})), json!({"folder": null}));
    assert_eq!(window.no("files.list", json!({"path": ""})), "E_NO_FOLDER");
    assert_eq!(window.no("folder.open", json!({"path": "relative"})), "E_INPUT");
    assert_eq!(window.no("folder.open", json!({"path": place.path("no")})), "E_NOT_FOUND");
    place.put("file", "");
    assert_eq!(window.no("folder.open", json!({"path": place.path("file")})), "E_NOT_FOUND");
    let folder = window.open(place.folder.path());
    assert_eq!(window.event("folder.changed")["folder"], folder);
    // A mistake leaves the old one open.
    assert_eq!(window.no("folder.open", json!({"path": place.path("no")})), "E_NOT_FOUND");
    assert_eq!(window.ok("folder.current", json!({}))["folder"], folder);
    window.open(other.folder.path());
    window.ok("folder.close", json!({}));
    assert!(window.event_that("folder.changed", 1.0, |d| d["folder"].is_null()).is_some());
    drop(other);
    assert_eq!(window.ok("folder.recent", json!({}))["folders"], json!([folder]));
}

#[cfg(unix)]
#[test]
fn nobody_else_can_read_what_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let window = place.trusted();
    window.ok("drafts.save", json!({"path": "a", "text": "secret", "version": null}));
    let mut todo = vec![place.home.path().to_path_buf()];
    let mut files = 0;
    while let Some(path) = todo.pop() {
        let meta = std::fs::metadata(&path).unwrap();
        if meta.is_dir() {
            assert_eq!(meta.permissions().mode() & 0o777, 0o700, "{path:?}");
            todo.extend(std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
        } else {
            files += 1;
        }
    }
    assert!(files >= 3);
}

#[test]
fn a_file_is_shown_in_the_folder_that_has_it() {
    let place = Place::with(&[("inner/deep/a.tanda", "1"), ("b.tanda", "2")]);
    let mut engine = None;
    let options = tanda_ide::Options { home: Some(place.home.path().into()), tanda: None };
    let make = |events| engine.insert(tanda_ide::Local::new(events, options)).clone();
    let _session = tanda_ide::Session::new(make, |_| {});
    let engine = engine.unwrap();
    // As the engine names it, which is not always the name of a temporary folder.
    let open = |path: &std::path::Path| std::path::PathBuf::from(engine.open(path).unwrap()["folder"]["place"].as_str().unwrap());
    assert_eq!(engine.current(), None);
    let outer = open(place.folder.path());
    assert_eq!(engine.current().as_ref(), Some(&outer));
    let file = outer.join("inner/deep/a.tanda");
    assert_eq!(engine.folder_of(&file).as_ref(), Some(&outer));
    let inner = open(&outer.join("inner"));
    // The open one, then the closest that was open before.
    assert_eq!(engine.folder_of(&file).as_ref(), Some(&inner));
    assert_eq!(engine.folder_of(&outer.join("b.tanda")).as_ref(), Some(&outer));
    assert_eq!(engine.folder_of(&outer.with_file_name("other").join("c.tanda")), None);
}
