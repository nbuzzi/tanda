//! A folder from somebody who means harm.
use crate::Place;
use serde_json::{json, Value as Json};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// A link to a folder. On Windows a junction, which needs no special right.
pub fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        let done = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }
}

fn calls(path: &str) -> Vec<(&'static str, Json)> {
    vec![
        ("files.list", json!({"path": path})),
        ("files.read", json!({"path": path})),
        ("files.write", json!({"path": path, "text": "x", "version": null})),
        ("files.create", json!({"path": path, "kind": "file"})),
        ("files.create", json!({"path": path, "kind": "folder"})),
        ("files.rename", json!({"from": path, "to": "x"})),
        ("files.rename", json!({"from": "inside.txt", "to": path})),
        ("files.remove", json!({"path": path})),
        ("files.remove", json!({"path": path, "forever": true})),
    ]
}

#[test]
fn texts_that_are_no_path_in_the_folder() {
    let place = Place::with(&[("inside.txt", "1"), ("sub/x", "1")]);
    let window = place.window();
    let whole = place.path("inside.txt").to_string_lossy().into_owned();
    let mut bad = vec!["..", "../x", "sub/../../x", "sub/..", ".", "./inside.txt", "/etc/passwd", "sub//x", "sub/", "/", "a\0b"];
    if cfg!(windows) {
        bad.extend([
            "..\\x",
            "sub\\x",
            "C:",
            "C:x",
            "C:/Windows/win.ini",
            "D:/x",
            "\\\\server\\share\\x",
            "//server/share/x",
            "\\\\?\\C:\\x",
            "\\\\.\\pipe\\x",
            "nul",
            "NUL.txt",
            "sub/con",
            "COM1",
            "lpt9.log",
            "aux ",
            "CONIN$",
            "inside.txt:stream",
            "inside.txt::$DATA",
            "inside.txt.",
            "inside.txt ",
            "a*b",
            "a?b",
            "a|b",
            "a\u{1}b",
        ]);
        bad.push(&whole);
    }
    for path in bad {
        for (method, input) in calls(path) {
            assert_eq!(window.no(method, input), "E_PATH", "{method} {path:?}");
        }
    }
    assert_eq!((place.text("inside.txt"), std::fs::read_dir(place.folder.path()).unwrap().count()), ("1".into(), 2));
}

#[test]
fn links_that_lead_out() {
    let outside = Place::with(&[("secret.txt", "key"), ("deep/more.txt", "key")]);
    let place = Place::with(&[("inside.txt", "1"), ("real/a.txt", "2")]);
    link(outside.folder.path(), &place.path("out"));
    link(&place.path("real"), &place.path("good"));
    link(&place.path("out").join("deep"), &place.path("chain"));
    let window = place.window();
    let list = window.ok("files.list", json!({"path": ""}));
    let of = |name: &str| list["entries"].as_array().unwrap().iter().find(|e| e["name"] == name).cloned().unwrap();
    assert_eq!(of("out"), json!({"name": "out", "path": "out", "kind": "link", "to": "outside", "quiet": false}));
    assert_eq!((&of("good")["to"], &of("chain")["to"]), (&json!("folder"), &json!("outside")));
    for path in ["out/secret.txt", "out/deep/more.txt", "chain/more.txt", "out/new.txt", "chain/new/new.txt"] {
        for (method, input) in calls(path).into_iter().skip(1) {
            assert_eq!(window.no(method, input), "E_OUTSIDE", "{method} {path}");
        }
    }
    assert_eq!(window.no("files.list", json!({"path": "out"})), "E_OUTSIDE");
    assert_eq!(window.no("files.list", json!({"path": "out/deep"})), "E_OUTSIDE");
    // One that stays inside works, and search does not go through links.
    assert_eq!(window.ok("files.read", json!({"path": "good/a.txt"}))["text"], "2");
    window.ok("files.create", json!({"path": "good/b.txt", "kind": "file"}));
    assert!(place.path("real/b.txt").exists());
    assert_eq!(window.ok("search.run", json!({"tag": "s", "text": "key", "ignored": true}))["hits"], 0);
    assert_eq!(window.ok("search.run", json!({"tag": "s", "text": "2", "ignored": true}))["hits"], 1);
    // Removing and renaming mean the link.
    window.ok("files.rename", json!({"from": "out", "to": "out2"}));
    window.ok("files.remove", json!({"path": "out2", "forever": true}));
    let kept = window.ok("files.remove", json!({"path": "chain"}))["restore"].clone();
    window.ok("files.restore", json!({"restore": kept}));
    window.ok("files.remove", json!({"path": "good"}));
    assert_eq!(
        (outside.text("secret.txt"), outside.text("deep/more.txt"), place.text("real/a.txt")),
        ("key".into(), "key".into(), "2".into())
    );
    assert_eq!(std::fs::read_dir(outside.folder.path()).unwrap().count(), 2);
}

/// One that is always exchanged between inside and outside. Whatever comes, it is never the secret, and nothing is written there.
#[test]
fn a_link_that_changes_all_the_time() {
    let outside = Place::with(&[("a.txt", "secret")]);
    let place = Place::with(&[("real/a.txt", "good"), ("other/x", "")]);
    link(outside.folder.path(), &place.path("out"));
    let window = place.window();
    let (stop, turns) = (AtomicBool::new(false), std::sync::atomic::AtomicUsize::new(0));
    let (mut good, mut refused) = (0, 0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (real, out, at, old) = (place.path("real"), place.path("out"), place.path("at"), place.path("old"));
            while !stop.load(SeqCst) {
                // On Windows a folder that is open cannot be renamed, so this fails now and then.
                for from in [&real, &out] {
                    if std::fs::rename(from, &at).is_ok() {
                        while std::fs::rename(&at, &old).is_err() {}
                        while std::fs::rename(&old, from).is_err() {}
                        turns.fetch_add(1, SeqCst);
                    }
                }
            }
        });
        let end = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < end {
            match window.ask("files.read", json!({"path": "at/a.txt"})) {
                Ok(file) => {
                    assert_eq!(file["text"], "good");
                    good += 1;
                }
                Err(_) => refused += 1,
            }
            let _ = window.ask("files.rename", json!({"from": "at/a.txt", "to": "at/b.txt"}));
            let _ = window.ask("files.rename", json!({"from": "at/b.txt", "to": "at/a.txt"}));
            let _ = window.ask("files.remove", json!({"path": "at/a2.txt", "forever": true}));
            let _ = window.ask("files.write", json!({"path": "at/written.txt", "text": "x", "version": null}));
        }
        stop.store(true, SeqCst);
    });
    assert!(turns.load(SeqCst) > 20 && refused > 0, "{} turns, {good} read, {refused} refused", turns.load(SeqCst));
    assert_eq!(std::fs::read_dir(outside.folder.path()).unwrap().count(), 1);
    assert_eq!(outside.text("a.txt"), "secret");
}

#[test]
fn the_notes_of_undo_belong_to_undo() {
    let place = Place::with(&[(".tanda/undo/1/journal", "x"), (".tanda/notes.txt", "mine"), ("a", "1")]);
    let window = place.window();
    assert_eq!(window.ok("files.read", json!({"path": ".tanda/undo/1/journal"}))["text"], "x");
    let mut paths = vec![".tanda", ".tanda/undo", ".tanda/undo/1", ".tanda/undo/1/journal"];
    if cfg!(windows) {
        paths.push(".TANDA/Undo");
    }
    for path in paths {
        assert_eq!(window.no("files.remove", json!({"path": path})), "E_IO", "{path}");
        assert_eq!(window.no("files.rename", json!({"from": path, "to": "x"})), "E_IO", "{path}");
    }
    for path in [".tanda/undo/2", ".tanda/undo/1/journal"] {
        assert_eq!(window.no("files.create", json!({"path": path, "kind": "file"})), "E_IO", "{path}");
        assert_eq!(window.no("files.rename", json!({"from": "a", "to": path})), "E_IO", "{path}");
        assert_eq!(window.no("files.write", json!({"path": path, "text": "", "version": null})), "E_IO", "{path}");
    }
    window.ok("files.remove", json!({"path": ".tanda/notes.txt"}));
}

#[cfg(unix)]
#[test]
fn pipes_and_devices_do_not_hold_anybody() {
    let place = Place::with(&[("sub/a.txt", "hit")]);
    for name in ["pipe", "sub/.gitignore"] {
        let made = std::process::Command::new("mkfifo").arg(place.path(name)).status().unwrap();
        assert!(made.success());
    }
    std::os::unix::fs::symlink("/dev/zero", place.path(".gitignore")).unwrap();
    std::os::unix::fs::symlink("loop", place.path("loop")).unwrap();
    std::os::unix::fs::symlink("nothing", place.path("dangling")).unwrap();
    let window = place.window();
    let list = window.ok("files.list", json!({"path": ""}));
    let of = |name: &str| list["entries"].as_array().unwrap().iter().find(|e| e["name"] == name).cloned().unwrap();
    assert_eq!(
        (&of("pipe")["kind"], &of(".gitignore")["to"], &of("dangling")["to"]),
        (&json!("other"), &json!("outside"), &json!("nothing"))
    );
    assert_eq!(window.no("files.read", json!({"path": "pipe"})), "E_NOT_TEXT");
    assert_eq!(window.no("files.read", json!({"path": ".gitignore"})), "E_OUTSIDE");
    assert_eq!(window.no("files.read", json!({"path": "loop"})), "E_IO");
    assert_eq!(window.no("files.read", json!({"path": "dangling"})), "E_NOT_FOUND");
    assert_eq!(window.ok("search.run", json!({"tag": "s", "text": "hit"}))["hits"], 1);
    // A name that is no text
    use std::os::unix::ffi::OsStrExt;
    std::fs::write(place.folder.path().join(std::ffi::OsStr::from_bytes(b"a\xff")), "").unwrap();
    let list = window.ok("files.list", json!({"path": ""}));
    assert!(list["entries"].as_array().unwrap().iter().any(|e| e["name"] == "a\u{fffd}" && e["kind"] == "other"));
}

/// Links in files, with a whole path, with `..`, and to a place that is not there yet.
#[cfg(unix)]
#[test]
fn other_forms_of_links() {
    use std::os::unix::fs::symlink;
    let outside = Place::with(&[("secret.txt", "key")]);
    let place = Place::with(&[("a.txt", "1"), ("sub/b.txt", "2")]);
    let name = place.folder.path().file_name().unwrap().to_owned();
    symlink("../a.txt", place.path("sub/up")).unwrap();
    symlink(place.path("a.txt"), place.path("sub/whole")).unwrap();
    symlink(Path::new("../..").join(&name).join("a.txt"), place.path("sub/round")).unwrap();
    symlink("../../../../../../../../etc/passwd", place.path("sub/far")).unwrap();
    symlink(outside.path("secret.txt"), place.path("sub/secret")).unwrap();
    symlink(outside.path("new.txt"), place.path("sub/new")).unwrap();
    symlink("/proc/self/root/etc/passwd", place.path("sub/magic")).unwrap();
    let window = place.window();
    for path in ["sub/up", "sub/whole", "sub/round"] {
        assert_eq!(window.ok("files.read", json!({"path": path}))["text"], "1", "{path}");
    }
    for path in ["sub/far", "sub/secret", "sub/magic"] {
        assert_eq!(window.no("files.read", json!({"path": path})), "E_OUTSIDE", "{path}");
    }
    assert_eq!(window.no("files.write", json!({"path": "sub/new", "text": "x", "version": null})), "E_OUTSIDE");
    assert!(!outside.path("new.txt").exists());
    // Writing goes through a good link, and the link stays.
    let version = window.ok("files.read", json!({"path": "sub/up"}))["version"].clone();
    window.ok("files.write", json!({"path": "sub/up", "text": "new", "version": version}));
    assert_eq!(place.text("a.txt"), "new");
    assert!(std::fs::symlink_metadata(place.path("sub/up")).unwrap().is_symlink());
}

/// Only where the disk gives short names.
#[cfg(windows)]
#[test]
fn short_names_mean_the_same_file() {
    let place = Place::with(&[("a long name.txt", "1"), (".tanda/undo/x", "1")]);
    let short = |dir: &Path, long: &str| -> Option<String> {
        let out = std::process::Command::new("cmd").args(["/C", "dir", "/X", "/A"]).arg(dir).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let line = text.lines().find(|l| l.ends_with(long))?;
        line.split_whitespace().find(|w| w.contains('~')).map(String::from)
    };
    let window = place.window();
    if let Some(name) = short(place.folder.path(), "a long name.txt") {
        let file = window.ok("files.read", json!({"path": name}));
        window.ok("files.write", json!({"path": name, "text": "2", "version": file["version"]}));
        assert_eq!(place.text("a long name.txt"), "2");
        assert_eq!(std::fs::read_dir(place.folder.path()).unwrap().count(), 2);
        let name = short(place.folder.path(), ".tanda").unwrap();
        assert_eq!(window.no("files.remove", json!({"path": name})), "E_IO");
        assert_eq!(window.no("files.create", json!({"path": format!("{name}/undo/y"), "kind": "file"})), "E_IO");
    } else {
        eprintln!("this disk has no short names: not tried");
    }
}

/// A link to another computer is not even looked at: that would send the name of the user there.
#[cfg(windows)]
#[test]
fn links_to_other_computers_and_devices() {
    let place = Place::with(&[("a.txt", "1")]);
    let made = std::os::windows::fs::symlink_dir(r"\\192.0.2.1\share", place.path("far"));
    if made.is_err() {
        return eprintln!("this user may not make links: not tried");
    }
    std::os::windows::fs::symlink_file(r"\\.\pipe\something", place.path("pipe")).unwrap();
    std::os::windows::fs::symlink_file(r"..\..\..\..\..\..\..\..\Windows\win.ini", place.path("up")).unwrap();
    let window = place.window();
    let began = std::time::Instant::now();
    let list = window.ok("files.list", json!({"path": ""}));
    assert!(list["entries"].as_array().unwrap().iter().filter(|e| e["kind"] == "link").all(|e| e["to"] == "outside"), "{list}");
    for path in ["far/x", "pipe", "up"] {
        assert_eq!(window.no("files.read", json!({"path": path})), "E_OUTSIDE", "{path}");
    }
    assert!(began.elapsed().as_secs() < 3);
}
