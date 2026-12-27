use crate::{Place, Window};
use serde_json::{json, Value as Json};
use std::time::{Duration, Instant};

fn read(window: &Window, path: &str) -> Json {
    window.ok("files.read", json!({"path": path}))
}
fn names(list: &Json) -> Vec<String> {
    list["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().into()).collect()
}

#[test]
fn a_text_keeps_its_ends_of_lines_and_its_mark() {
    let place = Place::with(&[("a.csv", "\u{feff}id\r\n1\r\nmixed\n")]);
    let window = place.window();
    let file = read(&window, "a.csv");
    assert_eq!((&file["text"], &file["mark"], &file["writable"]), (&json!("id\r\n1\r\nmixed\n"), &json!(true), &json!(true)));
    let new = window.ok("files.write", json!({"path": "a.csv", "text": "id\r\n2\r\n", "mark": true, "version": file["version"]}));
    assert_eq!(place.text("a.csv"), "\u{feff}id\r\n2\r\n");
    assert_eq!(read(&window, "a.csv")["version"], new["version"]);
    // Nothing else is left behind.
    assert_eq!(names(&window.ok("files.list", json!({"path": ""}))), ["a.csv"]);
}

#[test]
fn what_somebody_else_changed_is_not_overwritten() {
    let place = Place::with(&[("a.json", "[1]"), ("b", "1")]);
    let window = place.window();
    let old = read(&window, "a.json")["version"].clone();
    place.put("a.json", "[2]");
    let now = read(&window, "a.json")["version"].clone();
    let write = |version: &Json| window.ask("files.write", json!({"path": "a.json", "text": "[3]", "version": version}));
    assert_eq!(write(&old), Err(("E_CHANGED".into(), json!({"version": now}))));
    assert_eq!(write(&Json::Null).unwrap_err().0, "E_EXISTS");
    assert_eq!(place.text("a.json"), "[2]");
    std::fs::remove_file(place.path("a.json")).unwrap();
    assert_eq!(write(&now), Err(("E_CHANGED".into(), json!({"version": null}))));
    write(&Json::Null).unwrap();
    assert_eq!(place.text("a.json"), "[3]");
    assert_eq!(window.no("files.write", json!({"path": "b", "text": "x"})), "E_INPUT");
}

#[test]
fn what_cannot_be_edited_says_why() {
    let place = Place::with(&[("dir/a", "")]);
    place.put("logo.png", b"\x89PNG\r\n\x1a\n\0\0");
    place.put("utf16.txt", b"\xff\xfea\0");
    place.put("latin.txt", b"a\xf1o");
    place.put("zero", b"a\0b");
    let large = vec![b'a'; 10_485_760];
    place.put("largest.txt", &large);
    place.put("large.txt", [&large[..], b"a"].concat());
    let window = place.window();
    for (path, code) in [
        ("logo.png", "E_NOT_TEXT"),
        ("utf16.txt", "E_NOT_TEXT"),
        ("latin.txt", "E_NOT_TEXT"),
        ("zero", "E_NOT_TEXT"),
        ("dir", "E_NOT_TEXT"),
        ("large.txt", "E_TOO_LARGE"),
        ("no", "E_NOT_FOUND"),
        ("no/a", "E_NOT_FOUND"),
        ("logo.png/a", "E_NOT_FOUND"),
    ] {
        assert_eq!(window.no("files.read", json!({"path": path})), code, "{path}");
    }
    assert_eq!(read(&window, "largest.txt")["text"].as_str().unwrap().len(), large.len());
    let text = String::from_utf8(large).unwrap() + "a";
    let error = window.ask("files.write", json!({"path": "new", "text": text, "version": null})).unwrap_err();
    assert_eq!(error, ("E_TOO_LARGE".into(), json!({"limit": "fileBytes", "most": 10_485_760})));
    assert_eq!(window.no("files.write", json!({"path": "dir", "text": "", "version": null})), "E_EXISTS");
}

#[test]
fn a_file_that_can_only_be_read_stays_as_it_is() {
    let place = Place::with(&[("a", "1")]);
    let mut rights = std::fs::metadata(place.path("a")).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(place.path("a"), rights.clone()).unwrap();
    // Root may write everything.
    if std::fs::OpenOptions::new().write(true).open(place.path("a")).is_err() {
        let window = place.window();
        let file = read(&window, "a");
        assert_eq!(file["writable"], false);
        assert_eq!(window.no("files.write", json!({"path": "a", "text": "2", "version": file["version"]})), "E_IO");
        assert_eq!(place.text("a"), "1");
    }
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    std::fs::set_permissions(place.path("a"), rights).unwrap();
}

#[cfg(unix)]
#[test]
fn a_saved_file_keeps_its_rights() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::with(&[("run.sh", "1")]);
    std::fs::set_permissions(place.path("run.sh"), PermissionsExt::from_mode(0o750)).unwrap();
    let window = place.window();
    let version = read(&window, "run.sh")["version"].clone();
    window.ok("files.write", json!({"path": "run.sh", "text": "2", "version": version}));
    assert_eq!(std::fs::metadata(place.path("run.sh")).unwrap().permissions().mode() & 0o777, 0o750);
}

#[test]
fn the_list_says_what_git_ignores() {
    let place = Place::with(&[
        (".git/config", ""),
        (".git/info/exclude", "own.txt\n"),
        (".gitignore", "\u{feff}dist/\n*.log\n!keep.log\n"),
        ("dist/out.js", ""),
        ("src/.gitignore", "gen.ts\n"),
        ("src/gen.ts", ""),
        ("src/B.ts", "12345"),
        ("src/a.ts", ""),
        ("x.log", ""),
        ("keep.log", ""),
        ("own.txt", ""),
        (".env", ""),
    ]);
    let window = place.window();
    let quiet = |path: &str| -> Vec<(String, bool)> {
        let list = window.ok("files.list", json!({"path": path}));
        list["entries"].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().into(), e["quiet"] == true)).collect()
    };
    let expect = |all: &[(&str, bool)]| all.iter().map(|(n, q)| (n.to_string(), *q)).collect::<Vec<_>>();
    let top =
        [(".git", true), ("dist", true), ("src", false), (".env", true), (".gitignore", true), ("keep.log", false), ("own.txt", true)];
    assert_eq!(quiet(""), expect(&[&top[..], &[("x.log", true)]].concat()));
    assert_eq!(quiet("src"), expect(&[(".gitignore", true), ("a.ts", false), ("B.ts", false), ("gen.ts", true)]));
    // All in it is ignored too.
    assert_eq!(quiet("dist"), expect(&[("out.js", true)]));
    let entry = window.ok("files.list", json!({"path": "src"}))["entries"][2].clone();
    assert_eq!(entry, json!({"name": "B.ts", "path": "src/B.ts", "kind": "file", "quiet": false, "size": 5}));
    // A folder inside of a repository knows the rules above it.
    let below = Window::new(place.home.path());
    below.open(&place.path("src"));
    assert_eq!(names(&below.ok("files.list", json!({"path": ""}))).len(), 4);
    place.put("src/y.log", "");
    let list = below.ok("files.list", json!({"path": ""}));
    assert!(list["entries"].as_array().unwrap().iter().any(|e| e["name"] == "y.log" && e["quiet"] == true));
}

#[test]
fn create_rename_remove_and_bring_back() {
    let place = Place::with(&[("a.csv", "1"), ("dir/sub/b.csv", "2"), ("dir/c.csv", "3")]);
    let window = place.window();
    window.ok("files.create", json!({"path": "new/deep/x.tanda", "kind": "file"}));
    assert_eq!(place.text("new/deep/x.tanda"), "");
    for (path, kind, code) in
        [("a.csv", "file", "E_EXISTS"), ("dir", "folder", "E_EXISTS"), ("a.csv/x", "file", "E_EXISTS"), ("y", "pipe", "E_INPUT")]
    {
        assert_eq!(window.no("files.create", json!({"path": path, "kind": kind})), code, "{path}");
    }
    let rename = |from: &str, to: &str| window.ask("files.rename", json!({"from": from, "to": to})).map_err(|e| e.0);
    assert_eq!(rename("a.csv", "dir"), Err("E_EXISTS".into()));
    assert_eq!(rename("dir", "a.csv"), Err("E_EXISTS".into()));
    assert_eq!(rename("dir", "dir/sub/x"), Err("E_INPUT".into()));
    assert_eq!(rename("no", "x"), Err("E_NOT_FOUND".into()));
    assert_eq!(rename("", "x"), Err("E_INPUT".into()));
    rename("dir", "moved/there").unwrap();
    rename("a.csv", "A.csv").unwrap();
    assert_eq!((place.text("moved/there/sub/b.csv"), place.text("A.csv")), ("2".into(), "1".into()));
    assert!(names(&window.ok("files.list", json!({"path": ""}))).contains(&"A.csv".into()));

    let kept = window.ok("files.remove", json!({"path": "moved"}))["restore"].clone();
    assert!(!place.path("moved").exists());
    place.put("moved", "in the way");
    assert_eq!(window.no("files.restore", json!({"restore": kept})), "E_EXISTS");
    window.ok("files.remove", json!({"path": "moved", "forever": true}));
    assert_eq!(window.ok("files.restore", json!({"restore": kept}))["path"], "moved");
    assert_eq!(place.text("moved/there/sub/b.csv"), "2");
    assert_eq!(window.no("files.restore", json!({"restore": kept})), "E_NOT_FOUND");
    assert_eq!(window.no("files.remove", json!({"path": "no"})), "E_NOT_FOUND");
    assert_eq!(window.no("files.remove", json!({"path": ""})), "E_INPUT");

    // Until the folder is closed
    window.ok("files.remove", json!({"path": "moved"}));
    let left = || std::fs::read_dir(place.home.path().join("removed")).unwrap().count();
    assert_eq!(left(), 1);
    window.ok("folder.close", json!({}));
    assert_eq!(left(), 0);
}

#[test]
fn too_much_is_only_removed_forever() {
    let place = Place::with(&[("big/a", "")]);
    let file = std::fs::File::create(place.path("big/b")).unwrap();
    file.set_len(209_715_201).unwrap();
    drop(file);
    let window = place.window();
    assert_eq!(
        window.ask("files.remove", json!({"path": "big"})).unwrap_err(),
        ("E_TOO_LARGE".into(), json!({"limit": "removedBytes", "most": 209_715_200}))
    );
    assert!(place.path("big/b").exists());
    assert_eq!(window.ok("files.remove", json!({"path": "big", "forever": true})), json!({"restore": null}));
    assert!(!place.path("big").exists());
}

#[test]
fn changes_from_outside_are_told_and_own_ones_are_not() {
    let place = Place::with(&[("a.csv", "1"), ("src/b.ts", "1"), (".git/x", ""), (".gitignore", "out/\n"), ("out/c", "")]);
    let window = place.window();
    let told = |name: &str| {
        let has = |d: &Json| d["paths"].is_null() || d["paths"].as_array().unwrap().iter().any(|p| p == name);
        window.event_that("files.changed", 10.0, has).unwrap_or_else(|| panic!("{name} was not told"));
    };
    // The watcher needs a moment to begin.
    let until = Instant::now() + Duration::from_secs(20);
    let mut n = 0;
    while window.event_that("files.changed", 0.3, |_| true).is_none() {
        assert!(Instant::now() < until);
        n += 1;
        place.put("a.csv", format!("{n}"));
    }
    std::thread::sleep(Duration::from_millis(700));
    window.events("files.changed");

    let version = read(&window, "a.csv")["version"].clone();
    window.ok("files.write", json!({"path": "a.csv", "text": "own", "version": version}));
    window.ok("files.create", json!({"path": "own.txt", "kind": "file"}));
    window.ok("files.rename", json!({"from": "own.txt", "to": "own2.txt"}));
    window.ok("files.remove", json!({"path": "own2.txt"}));
    place.put(".git/x", "2");
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(window.events("files.changed"), Vec::<Json>::new());

    place.put("src/b.ts", "2");
    told("src/b.ts");
    place.put("fresh/deep/d.ts", "1");
    told("fresh/deep/d.ts");
    std::thread::sleep(Duration::from_millis(700));
    place.put("fresh/deep/d.ts", "2 and more");
    told("fresh/deep/d.ts");
    std::fs::rename(place.path("fresh"), place.path("other")).unwrap();
    told("other");
    std::thread::sleep(Duration::from_millis(700));
    place.put("other/deep/d.ts", "3 and still more");
    told("other/deep/d.ts");
    std::fs::remove_file(place.path("a.csv")).unwrap();
    told("a.csv");
    // One that Git ignores, once somebody looks at it
    window.ok("files.list", json!({"path": "out"}));
    std::thread::sleep(Duration::from_millis(300));
    place.put("out/c", "new");
    told("out/c");

    for n in 0..1500 {
        std::fs::write(place.path(&format!("src/{n}")), "").unwrap();
    }
    let mut seen = 0;
    while seen < 1500 {
        let paths = window.event("files.changed")["paths"].clone();
        match paths.as_array() {
            None => break,
            Some(list) => seen += list.len(),
        }
    }
}

#[test]
fn thousands_of_files() {
    let place = Place::new();
    for n in 0..10_001 {
        std::fs::write(place.path(&format!("{n}.txt")), if n % 1000 == 0 { "needle\n" } else { "hay\n" }).unwrap();
    }
    let window = place.window();
    let list = window.ok("files.list", json!({"path": ""}));
    assert_eq!((list["entries"].as_array().unwrap().len(), &list["more"]), (10_000, &json!(true)));
    let found = window.ok("search.run", json!({"tag": "s", "text": "needle"}));
    assert_eq!(found, json!({"files": 11, "hits": 11, "more": false}));
    assert_eq!(window.events("search.found").len(), 11);
    let all = window.ok("search.run", json!({"tag": "s", "text": "a", "include": ["*.txt"]}));
    assert_eq!(all, json!({"files": 9990, "hits": 9990, "more": false}));
    let all = window.ok("search.run", json!({"tag": "s", "text": ".", "regex": true}));
    assert_eq!(all, json!({"files": 10_000, "hits": 10_000, "more": true}));
}

#[test]
fn search_finds_places_as_javascript_counts_them() {
    let place = Place::with(&[
        (".gitignore", "dist\n"),
        ("dist/a.ts", "price"),
        ("a.ts", "// 😀 año price, Price\r\nconst x = priced;\n"),
        ("b.json", "\u{feff}price"),
        (".github/ci.yml", "price"),
        ("docs/a.md", "price"),
    ]);
    place.put("c.bin", b"price\0");
    place.put("d.txt", b"price\xff");
    let window = place.window();
    let run = |more: Json| {
        let mut input = json!({"tag": "s1", "text": "price"});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let end = window.ok("search.run", input);
        let found: Vec<Json> = window
            .events("search.found")
            .iter()
            .flat_map(|e| {
                assert_eq!(e["tag"], "s1");
                e["found"].as_array().unwrap().clone()
            })
            .collect();
        (end, found)
    };
    let (end, found) = run(json!({}));
    assert_eq!(end, json!({"files": 4, "hits": 5, "more": false}));
    let first = json!({"path": "a.ts", "line": 1, "text": "// 😀 año price, Price", "marks": [[10, 15], [17, 22]]});
    assert_eq!((found[1].clone(), &found[2]["line"], &found[3]["marks"]), (first, &json!(2), &json!([[0, 5]])));
    assert_eq!(run(json!({"case": true, "word": true})).0["hits"], 4);
    assert_eq!(run(json!({"case": true, "word": true, "include": ["*.ts"]})).1[0]["marks"], json!([[10, 15]]));
    assert_eq!(run(json!({"exclude": ["docs", "*.ts"]})).0["files"], 2);
    assert_eq!(run(json!({"ignored": true})).0["files"], 5);
    assert_eq!(run(json!({"text": "^pri.e$", "regex": true})).0["hits"], 3);
    for bad in ["(", "a)|(b", "(?=a)"] {
        let error = window.ask("search.run", json!({"tag": "s", "text": bad, "regex": true})).unwrap_err();
        assert_eq!(error, ("E_INPUT".into(), json!({"reason": "pattern"})), "{bad}");
    }
    assert_eq!(run(json!({"text": "(", "regex": false})).0["hits"], 0);
    assert_eq!(window.no("search.run", json!({"tag": "s", "text": "a".repeat(1001)})), "E_TOO_LARGE");
}

#[test]
fn a_search_can_be_stopped() {
    let place = Place::new();
    for n in 0..3000 {
        std::fs::write(place.path(&format!("{n}")), "x".repeat(20_000)).unwrap();
    }
    let window = place.window();
    let id = window.send("search.run", json!({"tag": "s", "text": "(a|b|x)*y", "regex": true}));
    window.cancel(id);
    assert_eq!(window.answer(id).unwrap_err().0, "E_CANCELLED");
}

#[test]
fn drafts_live_longer_than_the_window() {
    let place = Place::with(&[("a.tanda", "1")]);
    let window = place.window();
    let version = read(&window, "a.tanda")["version"].clone();
    let draft = json!({"path": "a.tanda", "text": "1 + ñ\r\n", "mark": false, "version": version});
    window.ok("drafts.save", draft.clone());
    window.ok("drafts.save", json!({"path": "new.tanda", "text": "x", "mark": true, "version": null}));
    assert_eq!(window.no("drafts.save", json!({"path": "../x", "text": "x", "version": null})), "E_PATH");
    drop(window); // Without an end, as after a crash
    let window = place.window();
    let list = window.ok("drafts.list", json!({}))["drafts"].clone();
    assert_eq!(list, json!([draft, {"path": "new.tanda", "text": "x", "mark": true, "version": null}]));
    // Saved and dropped without waiting in between: they keep their order.
    for n in 0..20 {
        window.send("drafts.save", json!({"path": "a.tanda", "text": format!("{n}"), "mark": false, "version": null}));
        window.send("drafts.drop", json!({"path": "a.tanda"}));
    }
    assert_eq!(window.ok("drafts.list", json!({}))["drafts"].as_array().unwrap().len(), 1);
    // Those of another folder are not here, and nothing is in the project.
    let other = Place::new();
    window.open(other.folder.path());
    assert_eq!(window.ok("drafts.list", json!({}))["drafts"], json!([]));
    assert_eq!(std::fs::read_dir(place.folder.path()).unwrap().count(), 1);
}
