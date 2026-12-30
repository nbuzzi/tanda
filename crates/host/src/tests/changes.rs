//! Changes to files: all of them or none, exactly as asked, and back again.
use super::*;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

#[test]
fn nothing_is_written_before_the_commit() {
    let p = Project::new(&[("a.txt", "1\n2\n"), ("gone.txt", "x\ny\n"), ("from.txt", "same\n")]);
    p.ok("write", &["new/deep/b.txt", "b\n"]);
    p.ok("append", &["a.txt", "3\n"]);
    p.ok("remove", &["gone.txt"]);
    p.ok("rename", &["from.txt", "to.txt"]);
    p.ok("write", &["back.txt", "x"]);
    p.ok("remove", &["back.txt"]);
    assert_eq!(p.text("a.txt"), "1\n2\n3\n");
    assert_eq!(p.tree().len(), 3);
    let changes = p.commit();
    assert_eq!(changes, ["edit a.txt +1 -0", "delete gone.txt +0 -2", "create new/deep/b.txt +1 -0", "move from.txt -> to.txt +0 -0"]);
    assert_eq!(p.disk("a.txt"), "1\n2\n3\n");
    assert_eq!(p.disk("new/deep/b.txt"), "b\n");
    assert!(p.there("to.txt") && !p.there("from.txt") && !p.there("gone.txt") && !p.there("back.txt"));
    assert_eq!(p.commit(), [""; 0]);
}

#[test]
fn what_stays_the_same_is_not_a_change() {
    let p = Project::new(&[("a.txt", "a"), ("d/b.txt", "b")]);
    p.ok("write", &["a.txt", "x"]);
    p.ok("write", &["a.txt", "a"]);
    p.ok("rename", &["d", "e"]);
    p.ok("rename", &["e", "d"]);
    assert_eq!(p.commit(), [""; 0]);
    assert!(!p.there(".tanda"), "a run that writes nothing leaves nothing");
    assert_eq!(p.disk("d/b.txt"), "b");
}

#[test]
fn text_keeps_its_coding_and_line_ends() {
    let p = Project::new(&[("crlf.txt", "a\r\nb\r\n"), ("mixed.txt", "a\r\nb\nc\r\n"), ("lf.txt", "a\n")]);
    put(&p.root.join("bom.txt"), b"\xef\xbb\xbfa\r\n");
    put(&p.root.join("wide.txt"), &text::encode("a\r\n", text::Coding::Utf16Le));
    put(&p.root.join("latin.txt"), b"caf\xe9\n");
    p.ok("write", &["crlf.txt", "x\ny\r\nz"]);
    p.ok("append", &["mixed.txt", "d\n"]);
    p.ok("edit", &["mixed.txt", "a\nb", "a\nB"]);
    p.ok("write", &["lf.txt", "x\r\ny\n"]);
    p.ok("append", &["bom.txt", "b\n"]);
    p.ok("edit", &["wide.txt", "a\n", "ñ\n"]);
    for (name, more) in [("write", &["x"][..]), ("append", &["x"]), ("edit", &["caf", "x"]), ("edit_all", &["caf", "x"])] {
        p.fails("R004", "write_bytes", name, &[&["latin.txt"], more].concat());
    }
    p.ok("patch", &["--- a/crlf.txt\n+++ b/crlf.txt\n@@ -1,2 +1,2 @@\n x\n-y\n+Y\n"]);
    p.commit();
    assert_eq!(p.disk("crlf.txt"), "x\r\nY\r\nz");
    assert_eq!(p.disk("mixed.txt"), "a\r\nB\nc\r\nd\n");
    assert_eq!(p.disk("lf.txt"), "x\r\ny\n");
    assert_eq!(fs::read(p.root.join("bom.txt")).unwrap(), b"\xef\xbb\xbfa\r\nb\r\n");
    assert_eq!(fs::read(p.root.join("wide.txt")).unwrap(), text::encode("ñ\r\n", text::Coding::Utf16Le));
    assert_eq!(fs::read(p.root.join("latin.txt")).unwrap(), b"caf\xe9\n");
}

#[test]
fn edits() {
    let p = Project::new(&[("a.rs", "let a = 1;\nlet b = 1;\n")]);
    p.fails("R014", "2 times in a.rs, at lines 1, 2", "edit", &["a.rs", "= 1", "= 2"]);
    p.fails("R014", "\n1: let a = 1;", "edit", &["a.rs", "let a = 3;", ""]);
    p.fails("R010", "there is no", "edit", &["b.rs", "x", "y"]);
    p.ok("edit", &["a.rs", "a = 1", "a = 2"]);
    assert_eq!(p.ok("edit_all", &["a.rs", "let ", "const "]), Value::Int(2));
    p.fails("R014", "is not in", "edit_all", &["a.rs", "let ", ""]);
    assert_eq!(p.commit(), ["edit a.rs +2 -2"]);
    assert_eq!(p.disk("a.rs"), "const a = 2;\nconst b = 1;\n");
}

#[test]
fn patches_are_all_or_nothing() {
    let files = [("a.txt", "1\n2\n3\n"), ("b.txt", "b\n"), ("old name.txt", "o\n"), ("d.txt", "d\n")];
    let p = Project::new(&files);
    let good = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n 1\n-2\n+two\n 3\n\
        diff --git a/n/new.txt b/n/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/n/new.txt\n@@ -0,0 +1 @@\n+n\n\
        diff --git a/old name.txt b/x.txt\nrename from old name.txt\nrename to x.txt\n--- a/old name.txt\n+++ b/x.txt\n@@ -1 +1 @@\n-o\n+O\n\
        diff --git a/d.txt b/d.txt\ndeleted file mode 100644\n--- a/d.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-d\n";
    p.fails("R014", "b.txt: the hunk of line", "patch", &[&format!("{good}--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-c\n+d\n")]);
    assert_eq!(p.commit(), [""; 0]);
    assert_eq!(p.ok("patch", &[good]), Value::Int(4));
    assert_eq!(p.commit(), ["edit a.txt +1 -1", "delete d.txt +0 -1", "create n/new.txt +1 -0", "move old name.txt -> x.txt +1 -1"]);
    p.fails("R014", "exists already", "patch", &["--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1 @@\n+n\n"]);
    p.fails("R014", "there is no", "patch", &["--- a/zz\n+++ b/zz\n@@ -1 +1 @@\n-n\n+m\n"]);
    p.fails("R014", "more than what the patch deletes", "patch", &["--- a/a.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-1\n"]);
    p.fails("R014", "rename from", "patch", &["--- a/a.txt\n+++ b/q.txt\n@@ -1 +1 @@\n-1\n+2\n"]);
}

#[test]
fn our_diffs_can_be_applied() {
    let old = [("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"), ("gone.txt", "x"), ("m.txt", "m\nm\n")];
    let p = Project::with(&old, |o| o.plan = true);
    p.ok("edit", &["a.txt", "2\n", "two\n"]);
    p.ok("edit", &["a.txt", "8\n", ""]);
    p.ok("remove", &["gone.txt"]);
    p.ok("write", &["new.txt", "n\nn"]);
    let changes = p.host.commit().unwrap();
    let diff: String = changes.iter().map(|c| c.diff.as_str()).collect();
    assert_eq!(p.tree().len(), 3, "a plan writes nothing");
    assert!(!p.there(".tanda"));
    let q = Project::new(&old);
    q.ok("patch", &[&diff]);
    for c in &changes {
        assert_eq!(q.call("read", &[&c.path]).ok(), p.call("read", &[&c.path]).ok(), "{diff}");
    }
}

#[test]
fn removing_moving_and_copying() {
    let p = Project::new(&[("d/a", "a"), ("d/e/b", "b"), ("f", "f"), ("g", "g")]);
    fs::create_dir(p.root.join("empty")).unwrap();
    p.fails("R010", "not empty", "remove", &["d"]);
    p.fails("R010", "there is no", "remove", &["nope"]);
    p.fails("R010", "there is no", "remove_all", &["nope"]);
    p.fails("R010", "exists already", "rename", &["f", "g"]);
    p.fails("R010", "into itself", "rename", &["d", "d/x/y"]);
    p.fails("R010", "same file", "rename", &["f", "./f"]);
    p.fails("R010", "a file and not a folder", "rename", &["f", "g/f"]);
    p.fails("R010", "a file and not a folder", "write", &["g/f", ""]);
    p.fails("R010", "is a folder", "write", &["d", ""]);
    p.fails("R010", "only files", "copy", &["d", "h"]);
    p.fails("R010", "onto itself", "copy", &["f", "f"]);
    p.ok("remove", &["empty"]);
    p.ok("copy", &["f", "copies/f"]);
    p.ok("copy", &["f", "g"]);
    p.ok("write", &["f", "changed"]);
    p.ok("rename", &["d", "x/y"]);
    p.ok("copy", &["x/y/a", "a2"]);
    p.ok("write", &["d", "now a file"]);
    assert_eq!(p.ok("remove_all", &["x/y/e"]), Value::Int(1));
    assert_eq!(p.text("x/y/a"), "a");
    let changes = p.commit();
    assert_eq!(
        changes,
        [
            "create a2 +1 -0",
            "create copies/f +1 -0",
            "create d +1 -0",
            "delete d/e/b +0 -1",
            "delete empty +0 -0",
            "edit f +1 -1",
            "edit g +1 -1",
            "move d/a -> x/y/a +0 -0"
        ]
    );
    let text: Vec<String> = p.tree().into_iter().map(|(k, v)| format!("{k}={}", v.split_once(' ').map_or("", |v| v.1))).collect();
    assert_eq!(
        text,
        ["a2=\"a\"", "copies=", "copies/f=\"f\"", "d=\"now a file\"", "f=\"changed\"", "g=\"f\"", "x=", "x/y=", "x/y/a=\"a\""]
    );
}

#[cfg(unix)]
#[test]
fn rights_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new(&[("run.sh", "a"), ("moved.sh", "m"), ("copied.sh", "c"), ("locked", "l")]);
    let mode = |path: &str| fs::metadata(p.root.join(path)).unwrap().permissions().mode() & 0o777;
    let set = |path: &str, mode| fs::set_permissions(p.root.join(path), fs::Permissions::from_mode(mode)).unwrap();
    set("run.sh", 0o750);
    set("moved.sh", 0o711);
    set("copied.sh", 0o705);
    set("locked", 0o444);
    p.fails("R010", "permission denied", "write", &["locked", "x"]);
    p.ok("write", &["run.sh", "b"]);
    p.ok("write", &["new", "b"]);
    p.ok("rename", &["moved.sh", "x/m.sh"]);
    p.ok("append", &["x/m.sh", "more"]);
    p.ok("copy", &["copied.sh", "c2.sh"]);
    p.commit();
    assert_eq!([mode("run.sh"), mode("x/m.sh"), mode("c2.sh"), mode("copied.sh")], [0o750, 0o711, 0o705, 0o705]);
    assert_eq!(mode("new") & 0o111, 0);
    p.undo();
    assert_eq!([mode("run.sh"), mode("moved.sh"), mode("copied.sh"), mode("locked")], [0o750, 0o711, 0o705, 0o444]);
}

#[test]
fn what_someone_else_changed_is_not_overwritten() {
    type Do = (&'static str, &'static [&'static str]);
    type Files = &'static [(&'static str, &'static str)];
    let cases: [(&[Do], Files); 7] = [
        (&[("read", &["a"]), ("write", &["a", "mine"])], &[("a", "theirs")]),
        (&[("edit", &["a", "a", "b"])], &[("a", "x")]),
        (&[("write", &["new", "mine"])], &[("new", "theirs")]),
        (&[("remove", &["a"])], &[("a", "longer")]),
        (&[("rename", &["a", "c"])], &[("a", "longer")]),
        (&[("copy", &["a", "c"])], &[("a", "longer")]),
        (&[("remove_all", &["d"])], &[("d/new", "theirs")]),
    ];
    for (calls, theirs) in cases {
        let p = Project::new(&[("a", "a"), ("b", "b"), ("d/x", "x")]);
        p.ok("write", &["b", "mine"]);
        for (name, args) in calls {
            p.ok(name, args);
        }
        for (path, text) in theirs {
            put(&p.root.join(path), text.as_bytes());
        }
        let before = p.tree();
        let e = p.host.commit().unwrap_err();
        assert_eq!(e.code, "R010", "{calls:?}: {e}");
        assert_eq!(p.tree(), before, "{calls:?}");
    }
    // Between reading and writing it is noticed at once, and a file that was only read may change.
    let p = Project::new(&[("a", "a"), ("b", "b")]);
    p.ok("read", &["a"]);
    p.ok("read", &["b"]);
    put(&p.root.join("a"), b"theirs");
    p.fails("R010", "changed by someone else", "write", &["a", "mine"]);
    put(&p.root.join("b"), b"theirs");
    p.ok("write", &["c", "mine"]);
    assert_eq!(p.commit(), ["create c +1 -0"]);
}

/// Every place where the disk can fail, one after the other: the files are as before, and a second try works.
#[test]
fn a_commit_that_fails_in_the_middle_changes_nothing() {
    let work = |p: &Project| {
        p.ok("write", &["a.txt", "new"]);
        p.ok("write", &["n/e/w.txt", "new"]);
        p.ok("remove_all", &["gone"]);
        p.ok("rename", &["dir", "moved"]);
        p.ok("write", &["dir", "file now"]);
        p.ok("remove", &["file"]);
        p.ok("write", &["file/x.txt", "folder now"]);
        p.ok("copy", &["big.txt", "big2.txt"]);
    };
    let files = [("a.txt", "a"), ("gone/x", "x"), ("gone/y/z", "z"), ("dir/1", "1"), ("dir/s/2", "2"), ("file", "f"), ("big.txt", "b")];
    let mut failed = 0;
    loop {
        let p = Project::new(&files);
        let before = p.tree();
        work(&p);
        disk::trouble::LEFT.set(Some(failed));
        let done = p.host.commit();
        if disk::trouble::LEFT.take().is_some() {
            done.unwrap();
            let after = p.tree();
            assert!(after["file/x.txt"].contains("folder now"));
            p.undo();
            assert_eq!(p.tree(), before);
            break;
        }
        let e = done.unwrap_err();
        assert!(e.msg.contains("made to fail") && !e.msg.contains("not taken back"), "{failed}: {e}");
        assert_eq!(p.tree(), before, "after {failed} steps");
        assert_eq!(undo(&p.root, &|| Ok(())).unwrap_err().msg, "there is no run to take back");
        failed += 1;
    }
    assert!(failed > 20, "{failed}");
}

#[test]
fn savepoints_go_back_exactly() {
    let p = Project::new(&[("a", "a"), ("d/x", "x"), ("d/y", "y")]);
    p.ok("write", &["a", "1"]);
    p.ok("rename", &["d", "e"]);
    let here = p.host.savepoint();
    let see = |p: &Project| p.paths(".").iter().map(|f| format!("{f}={}", p.text(f))).collect::<Vec<_>>();
    let before = see(&p);
    p.ok("write", &["a", "2"]);
    let inner = p.host.savepoint();
    p.ok("remove_all", &["e"]);
    p.ok("write", &["e", "file"]);
    p.ok("write", &["n/m", "new"]);
    p.host.rollback(inner).unwrap();
    assert_eq!(p.text("a"), "2");
    assert_eq!(p.text("e/x"), "x");
    p.host.rollback(here).unwrap();
    assert_eq!(see(&p), before);
    assert_eq!(p.commit(), ["edit a +1 -1", "move d/x -> e/x +0 -0", "move d/y -> e/y +0 -0"]);
}

#[test]
fn undo_goes_back_run_by_run() {
    let mut p = Project::new(&[("a", "0\n"), ("d/x", "x\n")]);
    let first = p.tree();
    p.ok("write", &["a", "1\n"]);
    p.ok("rename", &["d", "e"]);
    p.commit();
    let second = p.tree();
    assert_eq!(fs::read_to_string(p.root.join(".tanda/undo/.gitignore")).unwrap(), "*\n");
    p.again(|_| {});
    p.ok("write", &["a", "2\n"]);
    p.ok("write", &["b", "b\n"]);
    p.commit();
    p.again(|_| {});
    p.ok("read", &["a"]);
    p.commit();
    assert_eq!(p.undo(), ["edit a +1 -1", "delete b +0 -1"]);
    assert_eq!(p.tree(), second);
    assert_eq!(p.undo(), ["edit a +1 -1", "create d/x +1 -0", "delete e/x +0 -1"]);
    assert_eq!(p.tree(), first);
    assert_eq!(undo(&p.root, &|| Ok(())).unwrap_err().msg, "there is no run to take back");
}

#[test]
fn undo_refuses_what_changed_since() {
    let p = Project::new(&[("a", "a"), ("b", "b"), ("c", "c")]);
    p.ok("write", &["a", "1"]);
    p.ok("write", &["b", "1"]);
    p.ok("remove", &["c"]);
    p.ok("write", &["n", "n"]);
    p.commit();
    let done = p.tree();
    for (path, text) in [("a", "edited"), ("n", "x"), ("c", "again")] {
        let old = fs::read(p.root.join(path)).ok();
        put(&p.root.join(path), text.as_bytes());
        let e = undo(&p.root, &|| Ok(())).unwrap_err();
        let named = e.msg.split_once("changed after the run: ").map(|(_, rest)| rest.split(';').next().unwrap());
        assert_eq!((e.code, named), ("R010", Some(path)), "{e}");
        // One that is new had no old contents.
        match path {
            "n" => assert!(!e.msg.contains("contents"), "{e}"),
            _ => assert_eq!(fs::read(place(&p, &e.msg, path)).unwrap(), path.as_bytes(), "{e}"),
        }
        assert_eq!(p.disk("b"), "1");
        match old {
            Some(old) => put(&p.root.join(path), &old),
            None => fs::remove_file(p.root.join(path)).unwrap(),
        }
    }
    assert_eq!(p.tree(), done);
    put(&p.root.join("a"), b"a"); // somebody put this one back already
    p.undo();
    assert_eq!((p.disk("a"), p.disk("b"), p.disk("c"), p.there("n")), ("a".into(), "b".into(), "c".into(), false));
}

#[test]
fn undo_after_a_crash() {
    let p = Project::new(&[("a", "a"), ("b", "b")]);
    let before = p.tree();
    p.ok("write", &["a", "1"]);
    p.ok("write", &["b", "1"]);
    p.commit();
    // As if the run was cut before it wrote b and before it ended.
    put(&p.root.join("b"), b"b");
    let run = fs::read_dir(p.root.join(".tanda/undo")).unwrap().map(|f| f.unwrap().path()).find(|f| f.is_dir()).unwrap();
    let journal = fs::read_to_string(run.join("journal.json")).unwrap();
    let cut = journal.replace("\"bytes\":2", "\"bytes\":null");
    assert_ne!(cut, journal);
    fs::write(run.join("journal.json"), cut).unwrap();
    assert_eq!(p.undo(), ["edit a +1 -1"]);
    assert_eq!(p.tree(), before);
}

#[test]
fn a_journal_from_somewhere_else_cannot_lead_out() {
    let p = Project::new(&[]);
    let run = p.root.join(".tanda/undo/00000000000000000001-1");
    put(&run.join("1"), b"evil");
    let entry = |path: &str| {
        let seal = serde_json::to_string(&disk::Seal::text(b"evil", None)).unwrap();
        format!(
            r#"{{"entries":[{{"path":{path:?},"before":{{"Kept":{{"number":1,"seal":{seal}}}}},"after":"Missing"}}],"later":[],"bytes":4,"dropped":false}}"#
        )
    };
    let outside = p.root.parent().unwrap().join("evil");
    for path in ["../evil", "x/../../evil", outside.to_str().unwrap(), ".tanda/undo/x"] {
        put(&run.join("journal.json"), entry(path).as_bytes());
        assert!(undo(&p.root, &|| Ok(())).unwrap_err().msg.contains("outside of the project"), "{path}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(p.dir.path(), p.root.join("way")).unwrap();
        put(&run.join("journal.json"), entry("way/evil").as_bytes());
        assert!(undo(&p.root, &|| Ok(())).is_err());
    }
    assert!(!outside.exists());
    put(&run.join("journal.json"), entry("fine").as_bytes());
    undo(&p.root, &|| Ok(())).unwrap();
    assert_eq!(p.disk("fine"), "evil");
}

#[test]
fn only_the_last_runs_are_kept() {
    let mut p = Project::new(&[]);
    let runs = |p: &Project| fs::read_dir(p.root.join(".tanda/undo")).unwrap().filter(|f| f.as_ref().unwrap().path().is_dir()).count();
    for i in 0..23 {
        p.ok("write", &["a", &i.to_string()]);
        p.commit();
        p.again(|_| {});
    }
    assert_eq!(runs(&p), 20);
    for i in (2..22).rev() {
        p.undo();
        assert_eq!(p.disk("a"), i.to_string());
    }
    assert!(undo(&p.root, &|| Ok(())).is_err());
}

#[test]
fn a_run_that_is_too_large_says_so() {
    let mut p = Project::new(&[("small", "s")]);
    p.ok("write", &["small", "t"]);
    p.commit();
    // Sparse where the disk can do that.
    fs::File::create(p.root.join("large")).unwrap().set_len(201 << 20).unwrap();
    p.again(|_| {});
    p.ok("remove", &["large"]);
    assert_eq!(p.commit(), ["delete large +0 -0"]);
    assert!(p.host.printed()[0].contains("undo cannot"));
    assert!(undo(&p.root, &|| Ok(())).unwrap_err().msg.contains("200 MB"));
    assert_eq!(p.disk("small"), "t");
}

/// Random calls against a plain model of files: what the program sees, savepoints, the disk after the commit, and undo.
#[test]
fn random_changes_agree_with_a_model() {
    type Model = BTreeMap<String, String>;
    let mut seed = 7u64;
    let mut pick = move |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let names = ["a", "b", "d", "d/a", "d/b", "d/e", "d/e/a", "f", "f/a", "f/g/h"];
    let files = |tree: &BTreeMap<String, String>| -> Model {
        tree.iter()
            .filter(|(_, v)| *v != "folder")
            .map(|(k, v)| (k.clone(), v.split_once(' ').unwrap().1.trim_matches('"').into()))
            .collect()
    };
    let mut writes = 0;
    let rounds = std::env::var("TANDA_TEST_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(300);
    for round in 0..rounds {
        let mut p = Project::new(&[("a", "0"), ("d/a", "1"), ("d/e/a", "2"), ("f/g/h", "3")]);
        let first = p.tree();
        let mut model = files(&first);
        let mut saved: Vec<(usize, Model)> = vec![];
        for step in 0..25 {
            let (x, y) = (names[pick(names.len())], names[pick(names.len())]);
            let under = |m: &Model, folder: &str| m.keys().filter(|k| k.starts_with(&format!("{folder}/"))).cloned().collect::<Vec<_>>();
            let text = format!("{round}.{step}");
            match pick(9) {
                0 | 1 => {
                    let done = p.call("write", &[x, &text]).is_ok();
                    if done {
                        model.insert(x.into(), text);
                    }
                }
                2 => {
                    if p.call("append", &[x, "+"]).is_ok() {
                        model.entry(x.into()).or_default().push('+');
                    }
                }
                3 | 4 => {
                    if p.call("rename", &[x, y]).is_ok() {
                        assert!(!model.contains_key(y));
                        for k in under(&model, x).into_iter().chain(model.contains_key(x).then(|| x.to_string())) {
                            let v = model.remove(&k).unwrap();
                            model.insert(format!("{y}{}", &k[x.len()..]), v);
                        }
                    }
                }
                5 => {
                    if p.call("copy", &[x, y]).is_ok() {
                        let v = model[x].clone();
                        model.insert(y.into(), v);
                    }
                }
                6 => {
                    let count = under(&model, x).len() + usize::from(model.contains_key(x));
                    if let Ok(n) = p.call("remove_all", &[x]) {
                        assert_eq!(n, Value::Int(count as i64));
                        under(&model, x).iter().for_each(|k| drop(model.remove(k)));
                        model.remove(x);
                    }
                }
                7 => saved.push((p.host.savepoint(), model.clone())),
                _ if pick(2) == 0 => {
                    if let Some((at, old)) = saved.pop() {
                        p.host.rollback(at).unwrap();
                        model = old;
                    }
                }
                // As before a program is started
                _ => {
                    p.host.change().flush(&|| Ok(())).unwrap();
                    p.host.change().started_ended();
                    assert_eq!(files(&p.tree()), model, "round {round}");
                }
            }
            let seen: Model = p.paths(".").into_iter().map(|f| (f.clone(), p.text(&f))).collect();
            assert_eq!(seen, model, "round {round} step {step}");
        }
        if round % 3 == 0 {
            p.host.rollback(0).unwrap();
            assert_eq!(p.tree(), first, "round {round}");
            continue;
        }
        let changes = p.host.commit().unwrap();
        assert_eq!(files(&p.tree()), model, "round {round}");
        writes += usize::from(!changes.is_empty());
        p.again(|_| {});
        if let Err(e) = undo(&p.root, &|| Ok(())) {
            assert_eq!(e.msg, "there is no run to take back");
        }
        assert_eq!(p.tree(), first, "round {round}");
    }
    assert!(writes > 150, "{writes}");
}

#[test]
fn without_diffs_the_lines_are_counted_all_the_same() {
    let files = [("a", "1\n2\n3\n"), ("gone", "x\ny"), ("wide", "\u{feff}a\r\nb\r\n"), ("bin", "\0")];
    let run = |diffs: bool, plan: bool| {
        let p = Project::with(&files, |o| (o.diffs, o.plan) = (diffs, plan));
        p.ok("edit", &["a", "2\n", "two\n2b\n"]);
        p.ok("remove", &["gone"]);
        p.ok("write", &["new", "n\nn"]);
        p.ok("append", &["wide", "c\n"]);
        p.host.call("write_bytes", &[Value::str("bin"), Value::Bytes(Arc::new(vec![0xff, b'\n']))], &[]).unwrap();
        let changes = p.host.commit().unwrap();
        (show(&changes), changes.iter().filter(|c| !c.diff.is_empty()).count())
    };
    let lines = ["edit a +2 -1", "edit bin +0 -0", "delete gone +0 -2", "create new +2 -0", "edit wide +1 -0"];
    for plan in [false, true] {
        assert_eq!(run(true, plan), (lines.map(String::from).to_vec(), 4));
        assert_eq!(run(false, plan), (lines.map(String::from).to_vec(), 0));
    }
}

#[test]
fn printed_lines_are_handed_over_once() {
    let p = Project::new(&[]);
    p.host.print("one");
    p.host.print("two");
    assert_eq!(p.host.printed(), ["one", "two"]);
    assert!(p.host.printed().is_empty());
    p.host.print("three");
    assert_eq!(p.host.printed(), ["three"]);
}

/// What the program has put at a path is not on the disk yet, so the disk may have lost the folder since: each further write looks.
#[test]
fn a_file_that_is_written_again_gets_the_folder_that_someone_else_removed() {
    type Do = (&'static str, &'static [&'static str]);
    let again: [Do; 4] = [
        ("write", &["d/new", "second"]),
        ("append", &["d/new", " and second"]),
        ("edit", &["d/new", "first", "second"]),
        ("edit_all", &["d/new", "first", "second"]),
    ];
    for (name, args) in again {
        let p = Project::new(&[("d/x", "x")]);
        p.ok("write", &["d/new", "first"]);
        fs::remove_dir_all(p.root.join("d")).unwrap();
        p.ok(name, args);
        assert_eq!(p.commit(), ["create d/new +1 -0"], "{name}");
        assert!(p.disk("d/new").contains("second"), "{name}");
    }
    let p = Project::new(&[("d/x", "x")]);
    p.ok("write", &["d/new", "first"]);
    fs::remove_dir_all(p.root.join("d")).unwrap();
    p.host.call("write_bytes", &[Value::str("d/new"), Value::Bytes(Arc::new(b"second".to_vec()))], &[]).unwrap();
    assert_eq!(p.commit(), ["create d/new +1 -0"]);
    assert_eq!(p.disk("d/new"), "second");
}

/// The tree notes how many names the paths of its changes have, one by one up to a number and together above it. Paths on both
/// sides of that number are found, also after a savepoint took them away again.
#[test]
fn changes_with_very_many_folders_above_them_are_found() {
    let p = Project::new(&[]);
    let own = p.root.components().count();
    let path = |names: usize| format!("{}/f", vec!["d"; names - 1].join("/"));
    // With the names of the project in front, these lie around 127 names.
    let all: Vec<String> = (110usize..140).step_by(3).map(|names| path(names.saturating_sub(own).max(2))).collect();
    for (i, file) in all.iter().enumerate() {
        assert_eq!(p.ok("exists", &[file]), Value::Bool(false), "{i}");
        p.ok("write", &[file, &i.to_string()]);
        assert_eq!(p.text(file), i.to_string());
    }
    let here = p.host.savepoint();
    for file in &all {
        p.ok("remove", &[file]);
        assert_eq!(p.ok("exists", &[file]), Value::Bool(false));
    }
    p.host.rollback(here).unwrap();
    for (i, file) in all.iter().enumerate() {
        assert_eq!(p.text(file), i.to_string());
        p.ok("append", &[file, "+"]);
    }
    assert_eq!(p.paths("d/**").len(), all.len());
    assert_eq!(p.commit().len(), all.len());
    for (i, file) in all.iter().enumerate() {
        assert_eq!(p.disk(file), format!("{i}+"));
    }
}

/// What happens to files when a program is started
fn starts(p: &Project) {
    p.host.change().flush(&|| Ok(())).unwrap();
    p.host.change().started_ended();
}

#[test]
fn an_error_takes_back_only_what_came_after_the_last_save() {
    let mut p = Project::new(&[("a", "0\n"), ("b", "0\n")]);
    let before = p.host.savepoint();
    p.ok("write", &["a", "1\n"]);
    p.ok("save", &[]);
    assert_eq!(p.disk("a"), "1\n");
    p.ok("write", &["a", "2\n"]);
    p.ok("write", &["b", "2\n"]);
    let inside = p.host.savepoint();
    p.ok("write", &["b", "3\n"]);
    p.host.rollback(inside).unwrap();
    assert_eq!((p.text("a"), p.text("b")), ("2\n".into(), "2\n".into()));
    // This one lies before the save.
    p.host.rollback(before).unwrap();
    assert_eq!((p.text("a"), p.text("b")), ("1\n".into(), "0\n".into()));
    p.ok("write", &["b", "4\n"]);
    p.host.take_back().unwrap();
    assert_eq!((p.disk("a"), p.disk("b")), ("1\n".into(), "0\n".into()));
    assert_eq!(show(&p.host.saved()), ["edit a +1 -1"]);
    p.again(|_| {});
    assert_eq!((p.disk("a"), p.disk("b")), ("1\n".into(), "0\n".into()));
}

#[test]
fn the_end_names_each_file_once() {
    let p = Project::new(&[("old", "x\n")]);
    p.ok("save", &[]);
    assert!(!p.there(".tanda"), "a save of nothing leaves nothing");
    p.ok("write", &["new", "1\n"]);
    p.ok("write", &["short", "1\n"]);
    p.ok("save", &[]);
    p.ok("append", &["new", "2\n"]);
    p.ok("remove", &["short"]);
    p.ok("remove", &["old"]);
    p.ok("save", &[]);
    p.ok("write", &["old", "y\n"]);
    p.ok("append", &["new", "3\n"]);
    assert_eq!(p.commit(), ["create new +3 -0", "edit old +1 -1"]);
}

#[test]
fn undo_goes_back_save_by_save() {
    let mut p = Project::new(&[("a", "0\n")]);
    for text in ["1\n", "2\n", "3\n"] {
        p.ok("write", &["a", text]);
        p.ok("save", &[]);
    }
    p.ok("write", &["a", "4\n"]);
    p.commit();
    p.again(|_| {});
    for text in ["3\n", "2\n", "1\n", "0\n"] {
        assert_eq!(p.undo(), ["edit a +1 -1"]);
        assert_eq!(p.disk("a"), text);
    }
    assert_eq!(undo(&p.root, &|| Ok(())).unwrap_err().msg, "there is no run to take back");
}

#[test]
fn many_saves_do_not_grow() {
    let p = Project::new(&[]);
    for i in 0..200 {
        p.ok("write", &["a", &format!("{i}\n")]);
        if i % 10 == 0 {
            starts(&p);
        }
        p.ok("save", &[]);
        p.ok("read", &["a"]);
    }
    let (events, nodes, used, seen) = p.host.tree().sizes();
    assert!(events == 0 && nodes == 0 && used <= 1 && seen <= 1, "{events} {nodes} {used} {seen}");
    assert!(fs::read_dir(p.root.join(".tanda/undo")).unwrap().count() <= 23);
    assert_eq!(show(&p.host.saved()), ["create a +200 -199"]);
    assert_eq!(p.tree().len(), 1, "no temporary file stays");
}

#[test]
fn a_save_that_fails_at_any_step_writes_nothing() {
    for failed in 0.. {
        let p = Project::new(&[("a", "0"), ("gone", "x"), ("d/from", "y")]);
        p.ok("write", &["a", "1"]);
        p.ok("save", &[]);
        let before = p.tree();
        p.ok("write", &["a", "2"]);
        p.ok("write", &["n/new", "2"]);
        p.ok("remove", &["gone"]);
        p.ok("rename", &["d/from", "d/to"]);
        disk::trouble::LEFT.set(Some(failed));
        let done = p.call("save", &[]);
        if disk::trouble::LEFT.take().is_some() {
            done.unwrap();
            p.undo();
            assert_eq!(p.tree(), before);
            assert!(failed > 5, "{failed}");
            break;
        }
        assert!(done.unwrap_err().msg.contains("made to fail"));
        assert_eq!(p.tree(), before, "after {failed} steps");
        // Nothing is lost: the changes are still pending.
        p.ok("save", &[]);
        assert_eq!((p.disk("a"), p.disk("n/new"), p.disk("d/to")), ("2".into(), "2".into(), "y".into()));
        assert!(!p.there("gone"));
    }
}

#[test]
fn a_save_does_not_overwrite_what_someone_else_wrote() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    p.ok("write", &["a", "1"]);
    p.ok("save", &[]);
    // Also after a save the file is one that the program knows.
    put(&p.root.join("a"), b"other");
    let start = p.host.savepoint();
    p.ok("write", &["b", "2"]);
    let e = p.call("append", &["a", "2"]).and_then(|_| p.call("save", &[])).unwrap_err();
    assert!(e.code == "R010" && e.msg.contains("a"), "{e}");
    assert_eq!((p.disk("a"), p.disk("b")), ("other".into(), "0".into()));
    // After a `try` a program that stays may look at it again.
    p.host.rollback(start).unwrap();
    assert_eq!(p.text("a"), "other");
    p.ok("append", &["a", "+"]);
    p.ok("save", &[]);
    assert_eq!(p.disk("a"), "other+");

    // The same for one that writes and never reads, when it writes
    put(&p.root.join("a"), b"once more");
    p.fails("R010", "a was changed", "write", &["a", "mine"]);
    p.host.rollback(p.host.savepoint()).unwrap();
    // and when it saves.
    let start = p.host.savepoint();
    p.ok("write", &["a", "mine"]);
    put(&p.root.join("a"), b"again");
    p.fails("R010", "a was changed", "save", &[]);
    assert_eq!((p.disk("a"), p.text("a")), ("again".into(), "again".into()));
    p.ok("save", &[]);
    p.host.rollback(start).unwrap();
    p.ok("write", &["a", "mine"]);
    p.ok("save", &[]);
    assert_eq!(p.disk("a"), "mine");
}

#[test]
fn a_savepoint_before_a_save_takes_back_little_changes_after_it() {
    let p = Project::new(&[("a", "0")]);
    (0..5).for_each(|i| drop(p.ok("write", &[&format!("{i}"), "x"])));
    let before = p.host.savepoint();
    p.ok("save", &[]);
    // Fewer changes than there were before the savepoint
    p.ok("write", &["a", "1"]);
    p.host.rollback(before).unwrap();
    assert_eq!((p.text("a"), p.disk("4")), ("0".into(), "x".into()));
}

#[test]
fn save_in_a_plan_a_test_and_when_nothing_may_be_written() {
    let mut p = Project::with(&[("a", "0\n")], |o| o.plan = true);
    let start = p.host.savepoint();
    p.ok("write", &["a", "1\n"]);
    p.ok("save", &[]);
    p.ok("write", &["a", "2\n"]);
    p.host.rollback(start).unwrap();
    assert_eq!((p.text("a"), p.disk("a")), ("1\n".into(), "0\n".into()));
    assert_eq!(p.commit(), ["edit a +1 -1"]);
    assert_eq!(p.disk("a"), "0\n");

    p.again(|o| o.hold = true);
    p.ok("write", &["a", "1\n"]);
    starts(&p);
    p.ok("write", &["b", "1\n"]);
    p.ok("save", &[]);
    p.ok("write", &["a", "2\n"]);
    starts(&p);
    p.host.rollback(start).unwrap();
    assert_eq!((p.text("a"), p.text("b")), ("1\n".into(), "1\n".into()));
    p.host.take_back().unwrap();
    assert_eq!((p.disk("a"), p.there("b")), ("0\n".into(), false));
    assert!(p.host.saved().is_empty());

    p.again(|o| o.read_only = true);
    p.ok("save", &[]);
    assert_eq!(p.commit(), [""; 0]);
}

#[test]
fn two_that_save_at_once_lose_nothing() {
    let p = Project::new(&[("n", "0")]);
    let count = || {
        let host = open(&p.root, |_| {});
        let mut added = 0;
        for _ in 0..60 {
            let start = host.savepoint();
            let turn = || -> Result<(), Error> {
                let n: u32 = string(&host.call("read", &[Value::str("n")], &[])?).parse().unwrap();
                host.call("write", &[Value::str("n"), Value::str((n + 1).to_string())], &[])?;
                host.call("save", &[], &[]).map(drop)
            };
            match turn() {
                Ok(()) => added += 1,
                Err(e) => {
                    assert!(e.code == "R010" && e.msg.contains("n was changed"), "{e}");
                    host.rollback(start).unwrap();
                }
            }
        }
        assert_eq!(host.printed(), [""; 0]);
        added
    };
    let added: u32 = std::thread::scope(|s| [s.spawn(count), s.spawn(count)].map(|t| t.join().unwrap()).iter().sum());
    assert_eq!(p.disk("n"), added.to_string());
    for left in (added.saturating_sub(20)..added).rev() {
        p.undo();
        assert_eq!(p.disk("n"), left.to_string());
    }
}

/// Somebody gives `n` of this folder other contents again and again, until `look` has had its time. With `aside`, the old file is moved
/// away first, as `rename` and many editors do, and not only replaced.
#[cfg(windows)]
fn while_replaced(folder: &Path, aside: bool, mut look: impl FnMut()) {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let over = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            let (n, new, old) = (folder.join("n"), folder.join("new"), folder.join("old"));
            while !over.load(Relaxed) {
                // Each step can fail while the file is open for a moment, and then the next round does it.
                let _ = fs::write(&new, "1");
                if aside {
                    let _ = fs::rename(&n, &old);
                }
                let _ = fs::rename(&new, &n);
            }
        });
        // Ends the other one also when `look` fails.
        struct Over<'a>(&'a AtomicBool);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.store(true, Relaxed);
            }
        }
        let _over = Over(&over);
        for _ in 0..400 {
            look();
        }
    });
}

/// While a file is replaced, Windows can give the place of the old one, which is deleted or has another name by then.
#[cfg(windows)]
#[test]
fn a_file_that_is_replaced_keeps_its_place() {
    let p = Project::new(&[("n", "0")]);
    for aside in [false, true] {
        while_replaced(&p.root, aside, || match p.call("stat", &["n"]) {
            Ok(stat) => assert_eq!(string(field(&stat, "path")), "n"),
            Err(e) => assert!(e.code != "R011", "{e}"),
        });
    }
}

/// The same through a junction: to a folder of the project it leads there, and one that leads out stays refused.
#[cfg(windows)]
#[test]
fn a_replaced_file_behind_a_junction_is_judged_by_where_it_is() {
    let p = Project::new(&[("real/n", "0")]);
    let outside = p.root.parent().unwrap().join("outside");
    put(&outside.join("n"), b"secret");
    for (name, to) in [("inner", p.root.join("real")), ("way", outside.clone())] {
        let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(p.root.join(name)).arg(to).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }
    for aside in [false, true] {
        while_replaced(&p.root.join("real"), aside, || match p.call("stat", &["inner/n"]) {
            Ok(stat) => assert_eq!(string(field(&stat, "path")), "real/n"),
            Err(e) => assert!(e.code != "R011", "{e}"),
        });
        while_replaced(&outside, aside, || {
            let e = p.call("read", &["way/n"]).expect_err("read what is outside");
            // Between the two steps of the other one there is no file, and that says nothing about what is in it.
            assert!(e.code == "R011" || aside && e.code == "R010", "{e}");
        });
    }
}

/// Someone who knows nothing of our lock, at every moment of a save
#[test]
fn what_someone_else_writes_during_a_save_is_never_lost() {
    use std::{cell::Cell, rc::Rc};
    for change in [&["write", "a", "mine"][..], &["remove", "a"], &["rename", "a", "b"]] {
        for replace in [false, true] {
            for at in 0.. {
                let p = Project::new(&[("a", "0")]);
                p.ok(change[0], &change[1..]);
                let (left, file) = (Rc::new(Cell::new(Some(at))), p.root.join("a"));
                let count = left.clone();
                disk::trouble::BEFORE.set(Some(Box::new(move || match count.get() {
                    Some(0) => {
                        if replace {
                            let _ = fs::remove_file(&file);
                        }
                        fs::write(&file, "other").unwrap();
                        count.set(None);
                    }
                    n => count.set(n.map(|n| n - 1)),
                })));
                let done = p.call("save", &[]);
                disk::trouble::BEFORE.set(None);
                if left.get().is_some() {
                    done.unwrap();
                    assert!(at > 1, "{at}");
                    break;
                }
                assert_eq!(p.disk("a"), "other", "{change:?} {at} {replace} {done:?}");
            }
        }
    }
}

#[test]
fn nobody_waits_for_ever_to_write() {
    let p = Project::with(&[("a", "0")], |o| o.seconds = Some(1));
    p.ok("write", &["a", "1"]);
    p.commit();
    let other = fs::File::options().write(true).open(p.root.join(".tanda/undo/lock")).unwrap();
    other.lock().unwrap();
    p.ok("write", &["a", "2"]);
    p.fails("R009", "more than 1 s", "save", &[]);
    assert_eq!(p.host.commit().unwrap_err().code, "R009");
    assert_eq!(p.disk("a"), "1");
    // A stop does not wait either.
    let host = open(&p.root, |o| o.seconds = None);
    std::thread::scope(|s| {
        let saves = s.spawn(|| host.call("write", &[Value::str("a"), Value::str("3")], &[]).and_then(|_| host.call("save", &[], &[])));
        std::thread::sleep(Duration::from_millis(50)); // when it comes before the save, the save is refused as well
        host.stop().unwrap();
        assert_eq!(saves.join().unwrap().unwrap_err().msg, "stopped");
    });
    let end = Instant::now() + Duration::from_millis(50);
    let going = || if Instant::now() < end { Ok(()) } else { Err(stopped()) };
    assert_eq!(crate::undo(&p.root, &going).0.unwrap_err().msg, "stopped");
    other.unlock().unwrap();
    p.undo();
    assert_eq!(p.disk("a"), "0");
}

/// Runs of before, which had the time in nanoseconds as their number
fn old_runs(root: &Path, first: u64, count: u64) {
    for number in first..first + count {
        put(&root.join(format!(".tanda/undo/{number:020}-1/journal.json")), br#"{"entries":[],"later":[],"bytes":0,"dropped":false}"#);
    }
}
fn numbers(root: &Path) -> Vec<u64> {
    let names = fs::read_dir(root.join(".tanda/undo")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
    let mut all: Vec<u64> = names.filter_map(|name| name.split_once('-')?.0.parse().ok()).collect();
    all.sort();
    all
}

#[test]
fn the_order_of_runs_does_not_come_from_the_clock() {
    let mut p = Project::new(&[("a", "0")]);
    // The clock was in the year 2100, and then somebody set it right.
    let future = 4_102_444_800_000_000_000;
    old_runs(&p.root, future, 25);
    for text in ["1", "2"] {
        p.ok("write", &["a", text]);
        p.commit();
        p.again(|_| {});
    }
    p.ok("write", &["a", "3"]);
    p.ok("save", &[]);
    p.ok("write", &["a", "4"]);
    p.commit();
    assert_eq!(numbers(&p.root), (future + 9..future + 29).collect::<Vec<_>>(), "the newest 20 are kept");
    for text in ["3", "2", "1", "0"] {
        p.undo();
        assert_eq!(p.disk("a"), text);
    }

    // A project from somewhere can have any number.
    old_runs(&p.root, u64::MAX - 1, 1);
    p.again(|_| {});
    p.ok("write", &["a", "5"]);
    p.commit();
    p.again(|_| {});
    p.ok("write", &["a", "6"]);
    let e = p.host.commit().unwrap_err();
    assert!(e.code == "R010" && e.msg.contains("used up"), "{e}");
    p.undo();
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn a_run_that_began_long_ago_can_be_taken_back() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap(); // a program is started
    let other = open(&p.root, |_| {});
    for i in 0..25 {
        other.call("write", &[Value::str("b"), Value::str(i.to_string())], &[]).unwrap();
        other.call("save", &[], &[]).unwrap();
    }
    let first = numbers(&p.root)[0];
    p.commit();
    assert!(numbers(&p.root).contains(&first), "a run does not remove itself");
}

/// What someone else does to `a` between a change and the `save()`
type Other = fn(&Path);

#[test]
fn a_program_goes_on_after_a_save_that_failed() {
    let others: [(&str, Other); 4] = [
        ("changed", |a| put(a, b"other")),
        ("removed", |a| fs::remove_file(a).unwrap()),
        ("replaced by a new file", |a| {
            put(&a.with_file_name("new"), b"newer");
            fs::rename(a.with_file_name("new"), a).unwrap();
        }),
        ("replaced by a folder", |a| {
            fs::remove_file(a).unwrap();
            fs::create_dir(a).unwrap();
        }),
    ];
    let changes: [&[&str]; 6] = [
        &["write", "a", "mine"],
        &["append", "a", "mine"],
        &["remove", "a"],
        &["rename", "a", "b"],
        &["copy", "a", "b"],
        &["edit", "a", "0", "1"],
    ];
    for saved_before in [false, true] {
        for (what, other) in others {
            for change in changes {
                let p = Project::new(&[("a", "0"), ("c", "0")]);
                if saved_before {
                    p.ok("write", &["first", ""]);
                    p.ok("save", &[]);
                }
                p.ok("write", &["c", "1"]);
                let outer = p.host.savepoint();
                p.ok(change[0], &change[1..]);
                other(&p.root.join("a"));
                let there = p.tree();
                // As `try { save() }` does it, with the changes from before the `try`
                let start = p.host.savepoint();
                p.fails("R010", "a was changed by another program", "save", &[]);
                p.host.rollback(start).unwrap();
                assert_eq!(p.tree(), there, "{what} {change:?}");
                assert_eq!(p.text("c"), "0", "{what} {change:?}: everything that was not saved is dropped");
                p.ok("save", &[]);
                assert_eq!(p.tree(), there);
                p.ok("write", &["later", "x"]);
                p.host.rollback(outer).unwrap();
                assert_eq!(p.ok("exists", &["later"]), Value::Bool(false), "an outer `try` takes back what came after the save");
                if what == "replaced by a folder" {
                    p.ok("remove", &["a"]);
                }
                p.ok("write", &["a", "next"]);
                p.ok("save", &[]);
                assert_eq!(p.disk("a"), "next", "{what} {change:?}");
            }
        }
    }
}

#[test]
fn files_that_belong_together_are_dropped_together() {
    for ends in [false, true] {
        let p = Project::new(&[("from", "100"), ("to", "100"), ("old", "x")]);
        p.ok("write", &["from", "90"]);
        p.ok("write", &["to", "110"]);
        p.ok("remove", &["old"]);
        put(&p.root.join("from"), b"50");
        let e = p.call("save", &[]).unwrap_err();
        assert_eq!(e.msg, "from was changed by another program; the changes of 3 files since the last save() are dropped");
        match ends {
            true => assert_eq!(p.commit(), [""; 0]),
            false => drop(p.ok("save", &[])),
        }
        assert_eq!((p.disk("from"), p.disk("to"), p.disk("old")), ("50".into(), "100".into(), "x".into()));
    }
}

/// Not only the files themselves can be in the way.
#[test]
fn a_changed_folder_is_no_trap() {
    let cases: [(&[&str], Other); 4] = [
        (&["write", "d/new", "1"], |root| fs::remove_dir_all(root.join("d")).unwrap()),
        (&["remove_all", "d"], |root| put(&root.join("d/more"), b"1")),
        (&["rename", "d", "e"], |root| put(&root.join("d/more"), b"1")),
        (&["write", "n/new", "1"], |root| put(&root.join("n"), b"a file")),
    ];
    for (change, other) in cases {
        let p = Project::new(&[("d/x", "0")]);
        p.ok(change[0], &change[1..]);
        other(&p.root);
        let there = p.tree();
        p.fails("R010", "changed by another program; the changes of", "save", &[]);
        assert_eq!(p.tree(), there, "{change:?}");
        p.ok("write", &["other", "1"]);
        p.ok("save", &[]);
        assert_eq!(p.disk("other"), "1");
    }
}

/// What was written for a started program belongs to the same turn.
#[test]
fn a_failed_save_also_takes_back_what_a_started_program_saw() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    p.ok("write", &["a", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    p.host.change().started_ended();
    assert_eq!(p.disk("a"), "1");
    p.ok("write", &["b", "1"]);
    put(&p.root.join("b"), b"other");
    p.fails("R010", "the changes of 2 files", "save", &[]);
    assert_eq!((p.disk("a"), p.disk("b")), ("0".into(), "other".into()));
    p.ok("save", &[]);
}

#[test]
fn a_change_is_refused_once_and_not_for_ever() {
    // Without any `save()` yet, and with a second `try` around the first
    for around in [false, true] {
        let p = Project::new(&[("a", "0")]);
        p.text("a");
        put(&p.root.join("a"), b"0 and more");
        let outer = p.host.savepoint();
        p.ok("write", &["b", "1"]);
        let inner = p.host.savepoint();
        p.fails("R010", "a was changed", "edit", &["a", "0", "1"]);
        p.host.rollback(inner).unwrap();
        if around {
            p.host.rollback(outer).unwrap();
        }
        p.ok("edit", &["a", "0", "1"]);
        p.ok("save", &[]);
        assert_eq!(p.disk("a"), "1 and more");
    }
    // The source of a copy that was taken back is a file like any other.
    let p = Project::new(&[("a", "0")]);
    let start = p.host.savepoint();
    p.ok("copy", &["a", "c"]);
    p.host.rollback(start).unwrap();
    put(&p.root.join("a"), b"changed");
    assert_eq!(p.text("a"), "changed");
}

/// Longer than what is read to count its lines
#[test]
fn undo_knows_large_files_that_were_moved_and_copied() {
    let big = "x".repeat(1_100_000);
    let p = Project::new(&[("a", &big)]);
    let first = p.tree();
    p.ok("copy", &["a", "c"]);
    p.ok("rename", &["a", "b"]);
    p.ok("save", &[]);
    let second = p.tree();
    p.ok("append", &["b", "x"]);
    p.ok("append", &["c", "x"]);
    p.ok("save", &[]);
    p.undo();
    assert!(p.tree() == second);
    p.undo();
    assert!(p.tree() == first);
}

#[test]
fn undo_after_a_crash_knows_what_a_started_program_changed() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    p.ok("save", &[]);
    p.ok("write", &["a", "2"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    put(&p.root.join("a"), b"2 and what the program did");
    p.host.change().started_ended();
    p.host.change().cut();
    p.undo();
    assert_eq!(p.disk("a"), "1");
}

#[test]
fn a_file_that_moves_between_saves_has_one_line() {
    let p = Project::new(&[("old", "1\n"), ("x", "x\n"), ("y", "y\n")]);
    let steps: [&[&str]; 9] = [
        &["write", "a", "1\n"],
        &["rename", "a", "b"],
        &["append", "b", "2\n"],
        &["rename", "b", "c"],
        &["rename", "old", "mid"],
        &["append", "mid", "2\n"],
        &["rename", "mid", "new"],
        &["rename", "x", "away"],
        &["rename", "away", "x"],
    ];
    for step in steps {
        p.ok(step[0], &step[1..]);
        p.ok("save", &[]);
    }
    p.ok("remove", &["y"]);
    p.ok("save", &[]);
    p.ok("rename", &["new", "y"]);
    // `y` had another file before, so it was edited and not only moved to.
    assert_eq!(p.commit(), ["create c +2 -0", "delete old +0 -0", "edit y +1 -1"]);
}

/// The lines of a run with many saves say which files were there before and which are there now.
#[test]
fn the_lines_of_many_saves_agree_with_the_disk() {
    let mut seed = 11u64;
    let mut pick = move |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let names = ["a", "b", "c", "d"];
    for round in 0..200 {
        let p = Project::new(&[("a", "0\n"), ("b", "0\n")]);
        let before = p.tree();
        for step in 0..12 {
            let (x, y) = (names[pick(4)], names[pick(4)]);
            let _ = match pick(6) {
                0 => p.call("write", &[x, &format!("{step}\n")]),
                1..=3 => p.call("rename", &[x, y]),
                4 => p.call("remove", &[x]),
                _ => p.call("save", &[]),
            };
        }
        p.ok("save", &[]);
        let (lines, after) = (p.commit(), p.tree());
        let mut now: Vec<String> = before.keys().cloned().collect();
        let mut named: Vec<&str> = vec![];
        for line in &lines {
            let words: Vec<&str> = line.split(' ').collect();
            let (gone, new) = match words[0] {
                "move" => (Some(words[1]), Some(words[3])),
                "delete" => (Some(words[1]), None),
                "create" => (None, Some(words[1])),
                _ => {
                    assert!(before.contains_key(words[1]) && after.contains_key(words[1]), "round {round}: {lines:?}");
                    named.push(words[1]);
                    continue;
                }
            };
            if let Some(gone) = gone {
                let at = now.iter().position(|n| n == gone).unwrap_or_else(|| panic!("round {round}: {lines:?}"));
                now.remove(at);
            }
            now.extend(new.map(String::from));
            named.extend(new);
        }
        now.sort();
        assert_eq!(now, after.keys().cloned().collect::<Vec<_>>(), "round {round}: {lines:?}");
        named.sort();
        assert!(named.windows(2).all(|two| two[0] != two[1]), "round {round}: {lines:?}");
    }
}

#[test]
fn what_a_crash_left_beside_a_file_is_not_in_the_way() {
    let p = Project::new(&[("a", "0")]);
    let next = disk::temp_for(&p.root.join("a")).unwrap();
    let (start, number) = next.file_name().unwrap().to_str().unwrap().rsplit_once('-').unwrap();
    let number: u64 = number.parse().unwrap();
    // In a container every run may have the same process number.
    (number..number + 500).for_each(|n| put(&p.root.join(format!("{start}-{n}")), b"left"));
    p.ok("write", &["a", "1"]);
    p.ok("save", &[]);
    assert_eq!(p.disk("a"), "1");
}

#[test]
#[cfg(unix)]
fn a_folder_comes_back_with_its_rights() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new(&[("d/in/x", "0")]);
    let rights = |path: &str| fs::metadata(p.root.join(path)).unwrap().permissions().mode() & 0o7777;
    fs::set_permissions(p.root.join("d/in"), fs::Permissions::from_mode(0o710)).unwrap();
    fs::set_permissions(p.root.join("d"), fs::Permissions::from_mode(0o700)).unwrap();
    p.ok("remove_all", &["d"]);
    p.ok("save", &[]);
    p.undo();
    assert_eq!((rights("d"), rights("d/in"), p.disk("d/in/x")), (0o700, 0o710, "0".into()));
    // Also when it is an error that takes it back
    p.ok("remove_all", &["d"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    p.host.rollback(0).unwrap();
    assert_eq!((rights("d"), rights("d/in")), (0o700, 0o710));
}

/// Opening a pipe waits for somebody at its other end.
#[test]
#[cfg(unix)]
fn a_pipe_in_the_place_of_a_file_does_not_halt_a_save() {
    let p = Project::new(&[]);
    p.ok("write", &["first", "1"]);
    p.ok("save", &[]);
    p.ok("write", &["a", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    let pipe = p.root.join("a");
    fs::remove_file(&pipe).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    p.host.change().started_ended();
    let (done, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        p.ok("save", &[]);
        done.send(p).unwrap();
    });
    end.recv_timeout(Duration::from_secs(60)).expect("it waits for the pipe");
}

/// As if the process was killed at each place of a `save()`, one after the other
#[test]
fn a_save_that_is_cut_anywhere_can_be_taken_back() {
    // Without the temporary files, which may stay
    let tree = |p: &Project| p.tree().into_iter().filter(|(name, _)| !name.contains(disk::TEMP)).collect::<BTreeMap<_, _>>();
    let mut mixed = 0;
    for at in 0.. {
        let mut p = Project::new(&[("a", "0"), ("gone", "x"), ("d/from", "y"), ("t/x", "z")]);
        let first = tree(&p);
        old_runs(&p.root, 1_700_000_000_000_000_000, 20);
        p.ok("write", &["a", "1"]);
        p.ok("save", &[]);
        let before = tree(&p);
        p.ok("write", &["a", "2"]);
        p.ok("write", &["n/new", "2"]);
        p.ok("remove", &["gone"]);
        p.ok("rename", &["d/from", "d/to"]);
        p.ok("remove_all", &["t"]);
        let mut left = at;
        disk::trouble::BEFORE.set(Some(Box::new(move || match left {
            0 => resume_unwind(Box::new("cut")),
            _ => left -= 1,
        })));
        let done = catch_unwind(AssertUnwindSafe(|| p.call("save", &[])));
        disk::trouble::BEFORE.set(None);
        if let Ok(done) = done {
            done.unwrap();
            assert!(at > 20 && mixed > 5, "{at} {mixed}");
            break;
        }
        p.host.change().cut();
        let after = tree(&p);
        for (path, texts) in [("a", "12"), ("n/new", "2"), ("gone", "x"), ("d/from", "y"), ("d/to", "y"), ("t/x", "z")] {
            assert!(!p.there(path) || (p.disk(path).len() == 1 && texts.contains(&p.disk(path))), "{path} cut at {at}");
        }
        assert!(p.there("a"), "cut at {at}");
        mixed += usize::from(after != before);
        // The next run works, and then everything can be taken back, one after the other.
        p.again(|_| {});
        p.ok("write", &["a", "3"]);
        p.ok("save", &[]);
        p.undo();
        assert_eq!(tree(&p), after, "cut at {at}");
        p.undo();
        // The one that was cut left nothing to take back, or it was this one.
        if tree(&p) != first {
            assert_eq!(tree(&p), before, "cut at {at}");
            p.undo();
        }
        assert_eq!(tree(&p), first, "cut at {at}");
    }
}

/// The files are on one disk and the project on another, which cannot link them and knows only every second second.
#[test]
fn copies_on_a_disk_that_rounds_times_are_good_copies() {
    let p = Project::new(&[("a", "0"), ("b", "1"), ("gone", "x")]);
    let first = p.tree();
    disk::trouble::OTHER_DISK.set(true);
    p.ok("write", &["a", "2"]);
    p.ok("remove", &["gone"]);
    p.ok("save", &[]);
    let second = p.tree();
    for (from, to) in [("a", "t"), ("b", "a"), ("t", "b")] {
        p.ok("rename", &[from, to]);
    }
    p.ok("save", &[]);
    assert_eq!((p.disk("a"), p.disk("b")), ("1".into(), "2".into()));
    p.undo();
    assert_eq!(p.tree(), second);
    p.undo();
    assert_eq!(p.tree(), first);
    disk::trouble::OTHER_DISK.set(false);
}

/// Ends the run at this place of what `f` does. Gives false when it came to its end before that.
fn cut_at(p: &Project, at: usize, f: impl FnOnce()) -> bool {
    let mut left = at;
    disk::trouble::BEFORE.set(Some(Box::new(move || match left {
        0 => resume_unwind(Box::new("cut")),
        _ => left -= 1,
    })));
    let done = catch_unwind(AssertUnwindSafe(f));
    disk::trouble::BEFORE.set(None);
    if let Err(why) = &done {
        assert_eq!(why.downcast_ref(), Some(&"cut"));
        p.host.change().cut();
    }
    done.is_err()
}

/// Without the temporary files, which may stay
fn whole(p: &Project) -> BTreeMap<String, String> {
    p.tree().into_iter().filter(|(name, _)| !name.contains(disk::TEMP)).collect()
}

/// Other saves, which push old runs out
fn saves(p: &mut Project, count: usize) -> Vec<String> {
    p.again(|_| {});
    for i in 0..count {
        p.ok("write", &["other", &format!("other {i}")]);
        p.ok("save", &[]);
    }
    p.host.printed()
}

type Steps = &'static [&'static [&'static str]];
const CHANGES: [Steps; 9] = [
    &[&["rename", "a", "b"]],
    &[&["rename", "d", "e"]],
    &[&["write", "a", "new"], &["remove", "d/x"]],
    &[&["remove", "a"], &["write", "a/in", "new"]],
    &[&["remove_all", "d"], &["write", "d", "new"]],
    &[&["rename", "a", "t"], &["rename", "c", "a"], &["rename", "t", "c"]],
    &[&["rename", "a", "t"], &["rename", "c", "a"], &["rename", "d/x", "c"], &["rename", "t", "d/x"]],
    &[&["rename", "d", "t"], &["rename", "g", "d"], &["rename", "t", "g"]],
    &[&["rename", "a", "n/b"], &["rename", "d/x", "a"], &["write", "d/x", "new"]],
];
/// All of one length, and `put` gives them one time.
const BEFORE: [(&str, &str); 5] =
    [("a", "text of a"), ("c", "text of c"), ("d/x", "text of x"), ("d/in/y", "text of y"), ("g/x", "text of g")];

#[test]
fn a_moved_file_is_always_under_one_of_its_names() {
    for (steps, moved) in [(CHANGES[0], &["a"][..]), (CHANGES[1], &["d/x", "d/in/y"])] {
        for at in 0.. {
            let p = Project::new(&BEFORE);
            steps.iter().for_each(|step| drop(p.ok(step[0], &step[1..])));
            let cut = cut_at(&p, at, || drop(p.ok("save", &[])));
            let now = whole(&p);
            for name in moved {
                let text = format!("{:?}", BEFORE.iter().find(|(n, _)| n == name).unwrap().1);
                assert!(now.values().any(|v| v.ends_with(&text)), "{name} is gone, cut at {at}: {now:?}");
            }
            if !cut {
                break;
            }
        }
    }
}

#[test]
fn a_run_that_was_cut_stays_until_undo_takes_it_back() {
    let mut stayed = 0;
    for steps in CHANGES {
        let end = {
            let p = Project::new(&BEFORE);
            steps.iter().for_each(|step| drop(p.ok(step[0], &step[1..])));
            p.commit();
            whole(&p)
        };
        for at in 0.. {
            let mut p = Project::new(&BEFORE);
            let first = whole(&p);
            steps.iter().for_each(|step| drop(p.ok(step[0], &step[1..])));
            if !cut_at(&p, at, || drop(p.ok("save", &[]))) {
                break;
            }
            let after = whole(&p);
            let said = saves(&mut p, 25);
            if after == end || after == first {
                assert_eq!(said, [""; 0], "{steps:?} cut at {at}");
                continue;
            }
            stayed += usize::from(!said.is_empty());
            let mut undone = 0;
            while whole(&p) != first {
                match undo(&p.root, &|| Ok(())) {
                    Ok(_) => undone += 1,
                    // Then every old text is still there.
                    Err(e) => {
                        assert_eq!(e.msg, "there is no run to take back");
                        let now = whole(&p);
                        let there = |text: &str| now.values().any(|v| v.ends_with(&format!("{text:?}")));
                        assert!(said.is_empty() && BEFORE.iter().all(|(_, text)| there(text)), "{steps:?} cut at {at}: {now:?}");
                        break;
                    }
                }
                // The first of the 25 is gone, so `other` stays.
                if undone == 20 {
                    fs::remove_file(p.root.join("other")).unwrap();
                }
            }
        }
    }
    assert!(stayed > 10, "{stayed}");
}

/// `a` and `c` belong together, and the run ends when only `a` is written.
fn cut_between(p: &Project, text: &str) {
    p.ok("write", &["a", text]);
    p.ok("write", &["c", text]);
    let (file, want) = (p.root.join("a"), text.to_string());
    disk::trouble::BEFORE.set(Some(Box::new(move || {
        if fs::read_to_string(&file).is_ok_and(|now| now == want) {
            resume_unwind(Box::new("cut"));
        }
    })));
    let done = catch_unwind(AssertUnwindSafe(|| p.call("save", &[])));
    disk::trouble::BEFORE.set(None);
    assert!(done.is_err() && p.disk("a") == text && p.disk("c") != text);
    p.host.change().cut();
}

#[test]
fn a_cut_run_survives_the_limit_of_bytes_and_later_changes_of_its_files() {
    let mut p = Project::new(&BEFORE);
    cut_between(&p, "new");
    for i in 0..3 {
        let run = format!(".tanda/undo/{:020}-1/journal.json", 4_102_444_800_000_000_000u64 + i);
        put(&p.root.join(run), br#"{"entries":[],"later":[],"bytes":150000000,"dropped":false}"#);
    }
    p.again(|_| {});
    for i in 0..10 {
        p.ok("write", &["a", &format!("{i}")]);
        p.ok("save", &[]);
    }
    let said = p.host.printed();
    assert!(said.len() == 1 && said[0].contains("1 run was cut") && said[0].contains("tanda undo"), "{said:?}");
    assert_eq!(numbers(&p.root).len(), 12, "one of the large ones, the 10 and the cut one");
    // It is said once, and not by each run.
    assert_eq!(saves(&mut p, 1), [""; 0]);
    for _ in 0..12 {
        undo(&p.root, &|| Ok(())).unwrap();
    }
    assert_eq!(p.disk("a"), "new");
    p.undo();
    assert_eq!((p.disk("a"), p.disk("c")), ("text of a".into(), "text of c".into()));
}

#[test]
fn undo_says_where_the_old_contents_of_a_cut_run_are() {
    let p = Project::new(&BEFORE);
    cut_between(&p, "new");
    put(&p.root.join("a"), b"by hand");
    let e = undo(&p.root, &|| Ok(())).unwrap_err();
    let (_, place) = e.msg.split_once("old contents are here: ").unwrap_or_else(|| panic!("{e}"));
    let (place, rest) = place.split_once(" (a)").unwrap();
    assert_eq!(p.disk(place), "text of a");
    assert!(rest.contains("copy") && rest.contains("delete"), "{e}");
}

#[test]
fn runs_that_are_cut_again_and_again_all_stay() {
    let mut p = Project::new(&BEFORE);
    for i in 0..30 {
        cut_between(&p, &format!("new {i}"));
        p.again(|_| {});
    }
    let said = saves(&mut p, 1);
    assert!(said.len() == 1 && said[0].contains("30 runs were cut") && said[0].contains(" KB"), "{said:?}");
    p.undo();
    for i in (0..30).rev() {
        assert_eq!(p.disk("a"), format!("new {i}"));
        p.undo();
    }
    assert_eq!(p.disk("a"), "text of a");
}

#[test]
fn an_undo_that_is_cut_loses_nothing() {
    for steps in CHANGES {
        for at in 0.. {
            let mut p = Project::new(&BEFORE);
            let first = whole(&p);
            steps.iter().for_each(|step| drop(p.ok(step[0], &step[1..])));
            p.commit();
            let written = whole(&p);
            if !cut_at(&p, at, || drop(p.undo())) {
                assert_eq!(whole(&p), first);
                assert!(at > 1, "{at}");
                break;
            }
            let after = whole(&p);
            if after == first || after == written {
                continue;
            }
            // Later runs do not push it out, and then it goes on.
            saves(&mut p, 25);
            (0..20).for_each(|_| drop(p.undo()));
            fs::remove_file(p.root.join("other")).unwrap();
            let _ = undo(&p.root, &|| Ok(()));
            assert_eq!(whole(&p), first, "{steps:?} cut at {at}: {after:?}");
        }
    }
}

/// Another file with the same length and time, in the same place on the disk when the system uses that again.
#[cfg(unix)]
fn replaced(path: &Path, text: &str) {
    use std::os::unix::fs::MetadataExt;
    let old = fs::metadata(path).unwrap();
    for _ in 0..200 {
        fs::remove_file(path).unwrap();
        put(path, text.as_bytes());
        fs::File::open(path).unwrap().set_modified(old.modified().unwrap()).unwrap();
        let new = fs::metadata(path).unwrap();
        assert_eq!((new.len(), new.mtime(), new.mtime_nsec()), (old.len(), old.mtime(), old.mtime_nsec()));
        if new.ino() == old.ino() {
            return;
        }
    }
}

/// A program has looked at these files, and not into them.
#[cfg(unix)]
#[test]
fn a_file_with_the_same_length_and_time_is_not_the_same_file() {
    for wait in [0, 2100] {
        for step in [&["remove", "a"][..], &["write", "a", "new"], &["rename", "a", "b"], &["copy", "a", "b"]] {
            for in_place in [false, true] {
                let p = Project::new(&BEFORE);
                std::thread::sleep(Duration::from_millis(wait)); // after 2 s the time of the last change is good enough
                p.ok(step[0], &step[1..]);
                match in_place {
                    false => replaced(&p.root.join("a"), "other one"),
                    true => put(&p.root.join("a"), b"other one"),
                }
                let e = p.host.commit().map(|_| panic!("{step:?} {wait} {in_place}")).unwrap_err();
                assert!(e.msg.contains("a was changed by someone else"), "{e}");
                assert_eq!(p.disk("a"), "other one");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn undo_does_not_take_another_file_for_its_own() {
    for steps in [CHANGES[0], CHANGES[2], CHANGES[5]] {
        let p = Project::new(&BEFORE);
        steps.iter().for_each(|step| drop(p.ok(step[0], &step[1..])));
        p.commit();
        let path = if p.root.join("a").exists() { "a" } else { "b" };
        let other = "x".repeat(p.disk(path).len());
        replaced(&p.root.join(path), &other);
        let before = whole(&p);
        let e = undo(&p.root, &|| Ok(())).unwrap_err();
        assert!(e.msg.contains(&format!("this changed after the run: {path}")), "{e}");
        assert_eq!(whole(&p), before);
    }
    // A cut run, where the file that it had not reached is another one now
    let mut p = Project::new(&BEFORE);
    cut_between(&p, "new");
    replaced(&p.root.join("c"), "other one");
    let said = saves(&mut p, 25);
    assert!(said.iter().any(|note| note.contains("1 run was cut")), "{said:?}");
    (0..20).for_each(|_| drop(p.undo()));
    let note = taken_back(&p).unwrap().unwrap();
    assert!(note.contains("this changed after the run: c. That run"), "{note}");
    assert_eq!(fs::read(place(&p, &note, "c")).unwrap(), b"text of c");
    assert_eq!((p.disk("a"), p.disk("c")), ("text of a".into(), "other one".into()));
}

#[cfg(unix)]
#[test]
fn a_link_to_somewhere_else_is_another_link() {
    use std::os::unix::fs::symlink;
    let mut p = Project::new(&[("a", "1"), ("c", "2")]);
    let link = p.root.join("l");
    symlink("a", &link).unwrap();
    p.ok("remove", &["l"]);
    fs::remove_file(&link).unwrap();
    symlink("c", &link).unwrap();
    assert_eq!(p.host.commit().unwrap_err().code, "R010");
    p.again(|_| {});
    p.ok("remove", &["l"]);
    p.commit();
    symlink("a", &link).unwrap();
    assert!(undo(&p.root, &|| Ok(())).unwrap_err().msg.contains("this changed after the run: l"));
    fs::remove_file(&link).unwrap();
    p.undo();
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("c"));
}

/// Nobody may read it, so nothing says what is in it.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_can_be_removed_and_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new(&[("a", "1"), ("c", "2")]);
    let rights = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    rights(&p.root.join("a"), 0o000);
    if fs::read(p.root.join("a")).is_ok() || disk::trouble::no_ids() {
        return; // root reads everything, and disks without numbers have no such rights
    }
    p.ok("remove", &["a"]);
    let start = p.host.savepoint();
    p.host.change().flush(&|| Ok(())).unwrap();
    p.host.rollback(start).unwrap();
    assert!(p.root.join("a").exists());
    p.commit();
    let e = undo(&p.root, &|| Ok(())).unwrap_err();
    let place = e.msg.split_once("its copy is ").unwrap_or_else(|| panic!("{e}")).1;
    assert!(p.root.join(place).exists() && !p.root.join("a").exists(), "{e}");
}

/// A run of before, whose journal has only length and time of a file
#[test]
fn an_old_journal_without_hashes_is_refused() {
    let p = Project::new(&[("b", "text of a")]);
    let run = p.root.join(".tanda/undo/00000000000000000001-1");
    put(&run.join("1"), b"text of a");
    let time = 1_600_000_000_000_000_000u64;
    let file = format!(r#"{{"File":{{"len":9,"time":{time},"hash":null}}}}"#);
    let entry = format!(r#"{{"path":"a","before":{{"Kept":{{"number":1,"seal":{file}}}}},"after":"Missing"}}"#);
    put(&run.join("journal.json"), format!(r#"{{"entries":[{entry}],"later":[],"bytes":9,"dropped":false}}"#).as_bytes());
    let e = undo(&p.root, &|| Ok(())).unwrap_err();
    assert!(e.msg.contains("nothing was taken back") && e.msg.contains(".tanda/undo/00000000000000000001-1/1"), "{e}");
    assert!(run.join("1").exists() && !p.root.join("a").exists());
}

/// Of files that were only moved we know length and time, and the time has to be exactly the same.
#[test]
fn a_change_of_the_same_length_in_the_same_second_is_noticed() {
    let p = Project::new(&[("a", "1"), ("b", "2")]);
    for (from, to) in [("a", "t"), ("b", "a"), ("t", "b")] {
        p.ok("rename", &[from, to]);
    }
    let (file, mut done) = (p.root.join("a"), false);
    disk::trouble::BEFORE.set(Some(Box::new(move || {
        if !std::mem::replace(&mut done, true) {
            std::thread::sleep(Duration::from_millis(50)); // for another time also where a clock is coarse
            fs::write(&file, "X").unwrap();
        }
    })));
    let end = p.call("save", &[]);
    disk::trouble::BEFORE.set(None);
    assert!(end.unwrap_err().msg.contains("a was changed by another program"));
    assert_eq!((p.disk("a"), p.disk("b")), ("X".into(), "2".into()));
}

/// The one that saves without a pause has to stand behind the one that waits.
#[test]
fn whoever_waits_to_write_has_a_turn() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    let p = Project::new(&[]);
    let (saves, end) = (AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|s| {
        s.spawn(|| {
            let host = open(&p.root, |_| {});
            while !end.load(SeqCst) {
                host.call("write", &[Value::str("busy"), Value::str(saves.load(SeqCst).to_string())], &[]).unwrap();
                host.call("save", &[], &[]).unwrap();
                saves.fetch_add(1, SeqCst);
            }
        });
        let mut waited = vec![];
        for i in 0..20 {
            let before = saves.load(SeqCst);
            while saves.load(SeqCst) == before {
                std::thread::yield_now();
            }
            p.ok("write", &["a", &i.to_string()]);
            let before = saves.load(SeqCst);
            p.ok("save", &[]);
            waited.push(saves.load(SeqCst) - before);
        }
        end.store(true, SeqCst);
        waited.sort();
        // Counted in saves of the other one, and not in time. The middle one, because a computer may be busy.
        assert!(waited[10] <= 4, "{waited:?}");
    });
}

#[test]
fn whoever_gives_up_waiting_blocks_nobody() {
    let p = Project::with(&[("a", "0")], |o| o.seconds = Some(1));
    p.ok("write", &["a", "1"]);
    p.ok("save", &[]);
    let file =
        |name: &str| fs::File::options().write(true).create(true).truncate(false).open(p.root.join(".tanda/undo").join(name)).unwrap();
    let first = file("lock");
    first.lock().unwrap();
    p.ok("write", &["a", "2"]);
    p.fails("R009", "more than 1 s", "save", &[]);
    first.unlock().unwrap();
    let next = file("next");
    next.try_lock().unwrap();
    // The one before in the line is halted: the limits count there too.
    let other = open(&p.root, |o| o.seconds = Some(1));
    other.call("write", &[Value::str("b"), Value::str("1")], &[]).unwrap();
    assert_eq!(other.commit().unwrap_err().code, "R009");
    // Taking back does not stand in the line.
    let other = open(&p.root, |_| {});
    next.unlock().unwrap();
    other.call("write", &[Value::str("a"), Value::str("3")], &[]).unwrap();
    other.change().flush(&|| Ok(())).unwrap();
    next.lock().unwrap();
    other.rollback(0).unwrap();
    assert_eq!(p.disk("a"), "1");
}

#[test]
fn taking_back_without_the_lock_says_so() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    let other = fs::File::options().write(true).open(p.root.join(".tanda/undo/lock")).unwrap();
    other.lock().unwrap();
    let e = p.host.rollback(0).expect_err("it says nothing");
    assert!(e.code == "R010" && e.msg.contains("taken back") && e.msg.contains("another run may still write"), "{e}");
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn a_program_that_saves_is_not_stuck_before_exec_either() {
    for changed_since in [false, true] {
        let p = Project::new(&[("a", "0"), ("b", "0")]);
        p.ok("write", &["first", "1"]);
        p.ok("save", &[]);
        p.ok("write", &["a", "1"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        p.host.change().started_ended();
        p.ok("write", &["b", "1"]);
        put(&p.root.join("b"), b"other");
        if changed_since {
            put(&p.root.join("a"), b"somebody else");
        }
        let start = p.host.savepoint();
        let flush = || p.host.change().flush(&|| Ok(()));
        let e = flush().unwrap_err();
        assert!(e.msg.starts_with("b was changed by another program; the changes of 2 files since the last save() are dropped"), "{e}");
        p.host.rollback(start).unwrap();
        assert_eq!((p.disk("b"), p.disk("first")), ("other".into(), "1".into()));
        match changed_since {
            false => assert_eq!(p.disk("a"), "0"),
            true => assert!(p.disk("a") == "somebody else" && e.msg.contains("not taken back: a (changed since)"), "{e}"),
        }
        flush().unwrap();
        p.ok("write", &["b", "2"]);
        p.ok("save", &[]);
        assert_eq!(p.disk("b"), "2");
    }
    // Without any `save()` nothing is dropped, and the end is an error too.
    let p = Project::new(&[("b", "0")]);
    p.ok("write", &["b", "1"]);
    put(&p.root.join("b"), b"other");
    let start = p.host.savepoint();
    for _ in 0..2 {
        let e = p.host.change().flush(&|| Ok(())).unwrap_err();
        assert!(e.msg.contains("b was changed by someone else"), "{e}");
        p.host.rollback(start).unwrap();
    }
    assert_eq!(p.host.commit().unwrap_err().code, "R010");
}

/// A program is started and ends, so what is pending is on the disk.
fn starts_one(host: &LocalHost) {
    host.change().flush(&|| Ok(())).unwrap();
    host.change().started_ended();
}
fn write(host: &LocalHost, path: &str, text: &str) {
    host.call("write", &[Value::str(path), Value::str(text)], &[]).unwrap();
}
fn taken_back(p: &Project) -> Result<Option<String>, String> {
    undo(&p.root, &|| Ok(())).map(|back| back.note).map_err(|e| e.msg)
}

#[test]
fn undo_goes_by_the_last_change_of_runs_that_overlap() {
    let p = Project::new(&[("x", "0"), ("y", "0"), ("old", "0")]);
    write(&p.host, "old", "1");
    p.commit();
    let (a, b) = (open(&p.root, |_| {}), open(&p.root, |_| {}));
    write(&a, "x", "a");
    starts_one(&a);
    write(&b, "y", "b");
    b.commit().unwrap();
    write(&a, "y", "a after b");
    a.commit().unwrap();
    for (x, y, old) in [("0", "b", "1"), ("0", "0", "1"), ("0", "0", "0")] {
        assert_eq!(taken_back(&p), Ok(None));
        assert_eq!((p.disk("x"), p.disk("y"), p.disk("old")), (x.into(), y.into(), old.into()));
    }
}

#[test]
fn undo_passes_over_a_run_only_for_another_run() {
    let p = Project::new(&[("x", "0"), ("y", "0"), ("z", "0")]);
    let (a, b) = (open(&p.root, |_| {}), open(&p.root, |_| {}));
    write(&a, "x", "a");
    starts_one(&a);
    write(&b, "x", "b");
    write(&b, "y", "b");
    b.commit().unwrap();
    write(&a, "z", "a");
    a.commit().unwrap();
    // A ended last, and B wrote `x` after it. So B goes first.
    let note = taken_back(&p).unwrap().unwrap();
    assert!(note.contains("passed over") && note.ends_with(": x, z"), "{note}");
    assert_eq!((p.disk("x"), p.disk("y"), p.disk("z")), ("a".into(), "0".into(), "a".into()));
    assert_eq!(taken_back(&p), Ok(None));
    assert_eq!((p.disk("x"), p.disk("z")), ("0".into(), "0".into()));
}

#[test]
fn undo_takes_back_no_older_run_after_a_change_by_hand() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    write(&p.host, "a", "1");
    p.ok("save", &[]);
    write(&p.host, "b", "1");
    p.ok("save", &[]);
    put(&p.root.join("b"), b"by hand");
    let e = taken_back(&p).unwrap_err();
    assert!(e.contains("this changed after the run: b"), "{e}");
    assert_eq!((p.disk("a"), p.disk("b")), ("1".into(), "by hand".into()));
}

#[test]
fn undo_refuses_runs_that_are_in_each_others_way() {
    let p = Project::new(&[("x", "0"), ("old", "0")]);
    let (a, b) = (open(&p.root, |_| {}), open(&p.root, |_| {}));
    write(&a, "x", "a");
    starts_one(&a);
    write(&b, "x", "b");
    b.commit().unwrap();
    write(&a, "x", "a again");
    a.commit().unwrap();
    let e = taken_back(&p).unwrap_err();
    assert!(e.contains("two runs changed this at the same time") && e.contains(": x"), "{e}");
    assert_eq!(p.disk("x"), "a again");
}

/// The run that would explain it is gone, or never did it.
#[test]
fn undo_refuses_what_nothing_explains() {
    for again in [false, true] {
        let mut p = Project::new(&[("x", "0"), ("z", "0")]);
        let (a, b) = (open(&p.root, |_| {}), open(&p.root, |_| {}));
        write(&a, "x", "a");
        starts_one(&a);
        write(&b, "x", "b");
        b.commit().unwrap();
        saves(&mut p, 25);
        write(&a, if again { "x" } else { "z" }, "a");
        a.commit().unwrap();
        let e = taken_back(&p).unwrap_err();
        assert!(e.contains(": x"), "{again} {e}");
        assert_eq!(kept(&p, &e).as_deref(), again.then_some("b"), "{e}");
        assert_eq!(p.disk("x"), if again { "a" } else { "b" });
    }
}

#[test]
fn a_cut_run_explains_only_what_it_did() {
    for by_hand in [false, true] {
        let p = Project::new(&[("a", "0"), ("c", "0"), ("z", "0")]);
        let (long, cut) = (open(&p.root, |_| {}), open(&p.root, |_| {}));
        write(&long, if by_hand { "c" } else { "a" }, "long");
        starts_one(&long);
        let cut = Project { host: cut, root: p.root.clone(), dir: tempfile::tempdir().unwrap() };
        cut_between(&cut, "cut");
        if by_hand {
            put(&p.root.join("c"), b"by hand"); // the cut run has it in its list, and did not come so far
        }
        write(&long, "z", "long");
        long.commit().unwrap();
        if by_hand {
            let e = taken_back(&p).unwrap_err();
            assert!(e.contains("this changed after the run: c"), "{e}");
            continue;
        }
        let note = taken_back(&p).unwrap().unwrap();
        assert!(note.ends_with(": a, z"), "{note}");
        assert_eq!((p.disk("a"), p.disk("c")), ("long".into(), "0".into()));
        assert_eq!(taken_back(&p), Ok(None));
        assert_eq!((p.disk("a"), p.disk("z")), ("0".into(), "0".into()));
    }
}

#[test]
fn a_run_that_was_too_large_is_the_last_one_by_its_last_change() {
    let p = Project::new(&[("x", "0"), ("y", "0")]);
    // Sparse where the disk can do that.
    fs::File::create(p.root.join("large")).unwrap().set_len(201 << 20).unwrap();
    let (a, b) = (open(&p.root, |_| {}), open(&p.root, |_| {}));
    write(&a, "x", "a");
    starts_one(&a);
    write(&b, "y", "b");
    b.commit().unwrap();
    a.call("remove", &[Value::str("large")], &[]).unwrap();
    a.commit().unwrap();
    assert!(taken_back(&p).unwrap_err().contains("200 MB"));
    assert_eq!(p.disk("y"), "b");
}

/// Writes these files, one after the other. Each run stays open, as with programs that are started in between.
fn in_turns(p: &Project, turns: &[(usize, &str)]) {
    let hosts: Vec<LocalHost> = (0..5).map(|_| open(&p.root, |_| {})).collect();
    for (i, (host, path)) in turns.iter().enumerate() {
        write(&hosts[*host], path, &format!("{host} {i}"));
        starts_one(&hosts[*host]);
    }
    hosts.iter().for_each(|host| drop(host.commit().unwrap()));
}

/// An older run that has nothing to do with it is not what was asked for.
#[test]
fn undo_goes_only_to_runs_that_are_in_the_way() {
    let circles: [&[(usize, &str)]; 3] = [
        &[(0, "x"), (1, "x"), (0, "x")],
        &[(0, "x"), (1, "x"), (1, "y"), (0, "y")],
        &[(0, "x"), (1, "y"), (2, "z"), (1, "x"), (2, "y"), (0, "z")],
    ];
    let chain: &[(usize, &str)] = &[(0, "x"), (1, "y"), (1, "x"), (2, "y"), (0, "w")];
    for (i, turns) in circles.into_iter().chain([chain]).enumerate() {
        for by_hand in [false, true] {
            let mut p = Project::new(&[("x", "0"), ("y", "0"), ("z", "0"), ("w", "0"), ("old", "0")]);
            p.ok("write", &["old", "1"]);
            p.commit();
            p.again(|_| {});
            in_turns(&p, turns);
            let last = turns.iter().rfind(|(_, path)| *path != "w").unwrap().1;
            if by_hand {
                put(&p.root.join(last), b"by hand");
            }
            let before = whole(&p);
            let end = taken_back(&p);
            if by_hand {
                let e = end.unwrap_err();
                assert!(e.contains(&format!("this changed after the run: {last}")), "{i} {e}");
                assert_eq!(whole(&p), before);
            } else if turns == chain {
                let note = end.unwrap().unwrap();
                assert!(note.contains("2 runs were passed over") && note.ends_with(": w, x, y"), "{note}");
                assert_eq!((p.disk("y"), p.disk("x")), ("1 1".into(), "1 2".into()));
                assert_eq!(taken_back(&p).map(|note| note.is_some()), Ok(true));
                assert_eq!((p.disk("y"), p.disk("x"), p.disk("w")), ("0".into(), "0 0".into(), "0 4".into()));
                assert_eq!(taken_back(&p), Ok(None));
                assert_eq!((p.disk("x"), p.disk("w"), p.disk("old")), ("0".into(), "0".into(), "1".into()));
            } else {
                let e = end.unwrap_err();
                assert!(e.contains("runs changed this at the same time"), "{i} {e}");
                assert_eq!(whole(&p), before);
            }
        }
    }
}

#[test]
fn a_run_that_is_too_large_says_what_was_cut_too() {
    let mut p = Project::new(&BEFORE);
    fs::File::create(p.root.join("large")).unwrap().set_len(201 << 20).unwrap();
    cut_between(&p, "new");
    p.again(|_| {});
    p.ok("remove", &["large"]);
    p.commit();
    let said = p.host.printed().join("\n");
    assert!(said.contains("undo cannot") && said.contains("1 run was cut"), "{said}");
}

/// Ends the save as soon as `when` holds.
fn cut_when(p: &Project, when: impl Fn(&Path) -> bool + 'static) {
    let root = p.root.clone();
    disk::trouble::BEFORE.set(Some(Box::new(move || {
        if when(&root) {
            resume_unwind(Box::new("cut"));
        }
    })));
    let done = catch_unwind(AssertUnwindSafe(|| p.call("save", &[])));
    disk::trouble::BEFORE.set(None);
    assert!(done.is_err());
    p.host.change().cut();
}

/// Both files have their new names, and one old name is gone.
#[test]
fn a_cut_run_stays_only_for_contents_that_are_nowhere_else() {
    let mut p = Project::new(&BEFORE);
    p.ok("rename", &["d", "e"]);
    cut_when(&p, |root| root.join("e").exists() && !(root.join("d/x").exists() && root.join("d/in/y").exists()));
    let there = |p: &Project| p.disk("e/x") == "text of x" && p.disk("e/in/y") == "text of y";
    assert!(there(&p));
    assert_eq!(saves(&mut p, 25), [""; 0]);
    assert!(there(&p) && numbers(&p.root).len() == 20);
}

#[test]
fn a_run_that_was_cut_before_it_changed_anything_is_forgotten() {
    let mut p = Project::new(&BEFORE);
    p.ok("write", &["c", "1"]);
    p.commit();
    p.again(|_| {});
    p.ok("rename", &["a", "b"]);
    cut_when(&p, |root| {
        fs::read_dir(root.join(".tanda/undo")).unwrap().flatten().filter(|f| f.path().join("journal.json").exists()).count() == 2
    });
    assert!(p.disk("a") == "text of a" && !p.root.join("b").exists());
    put(&p.root.join("a"), b"by hand");
    p.undo();
    assert_eq!((p.disk("a"), p.disk("c")), ("by hand".into(), "text of c".into()));
}

/// The run was cut between the new name and the old one, and then somebody deleted the old one.
#[test]
fn undo_says_where_moved_contents_are() {
    let p = Project::new(&BEFORE);
    p.ok("rename", &["a", "b"]);
    cut_when(&p, |root| root.join("b").exists());
    fs::remove_file(p.root.join("a")).unwrap();
    let e = undo(&p.root, &|| Ok(())).unwrap_err();
    assert!(e.msg.contains("what a had is in b") && !e.msg.contains("damaged"), "{e}");
    assert_eq!(p.disk("b"), "text of a");
}

/// Also where the disk has no numbers for its files, such as FAT: then all is read. The same tests again, in a process of their own.
#[test]
fn all_this_holds_on_a_disk_without_numbers_for_files() {
    if disk::trouble::no_ids() {
        return;
    }
    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    // Slow where files and folders are slow, and cut runs without numbers are looked at on the other systems.
    let slow = ["--skip", "an_undo_that_is_cut", "--skip", "a_run_that_was_cut_stays"];
    again.args(slow.iter().filter(|_| cfg!(windows)));
    let done = again.arg("tests::changes::").env("TANDA_TEST_NO_IDS", "1").output().unwrap();
    let out = String::from_utf8_lossy(&done.stdout);
    assert!(done.status.success() && out.contains("test result: ok"), "{out}");
}

/// The only one that really waits for the disk
#[test]
fn a_save_that_waits_for_the_disk_works() {
    disk::trouble::WAITS.set(true);
    for steps in CHANGES {
        let p = Project::new(&BEFORE);
        let first = whole(&p);
        steps.iter().for_each(|step| drop(p.ok(step[0], &step[1..])));
        p.ok("save", &[]);
        p.undo();
        assert_eq!(whole(&p), first, "{steps:?}");
    }
    disk::trouble::WAITS.set(false);
}

/// Nobody changed it, so nothing says that.
#[cfg(windows)]
fn undo_waits_for(p: &Project, name: &str) {
    let e = taken_back(p).unwrap_err();
    assert!(e.contains(&format!("{name} cannot be read: ")) && e.contains("run it again") && !e.contains("changed"), "{e}");
}

#[cfg(unix)]
#[test]
fn undo_says_when_a_file_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new(&[("one", "1"), ("two", "2")]);
    p.ok("write", &["one", "new"]);
    p.ok("write", &["two", "new"]);
    p.commit();
    let rights = |mode| fs::set_permissions(p.root.join("two"), fs::Permissions::from_mode(mode)).unwrap();
    rights(0o000);
    if fs::read(p.root.join("two")).is_ok() {
        return; // root reads everything
    }
    let e = taken_back(&p).unwrap_err();
    assert!(e.contains("two cannot be read: permission denied; the old contents are here: "), "{e}");
    assert!(!e.contains("changed") && !e.contains("Another program") && !e.contains("when it is free"), "{e}");
    assert_eq!((p.disk("one"), fs::read(place(&p, &e, "two")).unwrap()), ("new".into(), b"2".to_vec()));
    rights(0o644);
    p.undo();
    assert_eq!((p.disk("one"), p.disk("two")), ("1".into(), "2".into()));
}

#[cfg(windows)]
#[test]
fn undo_says_when_another_program_holds_a_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Project::new(&[("one", "1"), ("two", "2")]);
    p.ok("write", &["one", "new"]);
    p.ok("write", &["two", "new"]);
    p.commit();
    let other = fs::File::options().read(true).share_mode(0).open(p.root.join("two")).unwrap();
    undo_waits_for(&p, "two");
    assert_eq!(p.disk("one"), "new");
    drop(other);
    p.undo();
    assert_eq!((p.disk("one"), p.disk("two")), ("1".into(), "2".into()));
}

/// Whether the run is needed cannot be said now, so nothing is decided.
#[cfg(unix)]
#[test]
fn a_cut_run_with_a_file_that_cannot_be_read_is_looked_at_again() {
    use std::os::unix::fs::PermissionsExt;
    let mut p = Project::new(&BEFORE);
    p.ok("rename", &["a", "b"]);
    cut_when(&p, |root| root.join("b").exists());
    let rights = |p: &Project, mode| {
        // One file with two names
        fs::set_permissions(p.root.join("b"), fs::Permissions::from_mode(mode)).unwrap();
    };
    rights(&p, 0o000);
    if fs::read(p.root.join("b")).is_ok() {
        return;
    }
    assert_eq!(saves(&mut p, 25), [""; 0]);
    assert_eq!(numbers(&p.root).len(), 21);
    rights(&p, 0o644);
    assert_eq!(saves(&mut p, 1), [""; 0]);
    assert_eq!(numbers(&p.root).len(), 20);
}

/// The disk of Windows takes both for one name, so it needs a name in between.
#[cfg(windows)]
#[test]
fn upper_and_lower_case_change_in_two_steps() {
    let names = |p: &Project| {
        let mut all: Vec<String> = fs::read_dir(&p.root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.retain(|name| name != ".tanda");
        all.sort();
        all
    };
    let p = Project::new(&[("a0", "1"), ("d/x", "2")]);
    for (old, new) in [("a0", "A0"), ("d", "D")] {
        p.fails("R010", "to change only the case", "rename", &[old, new]);
        p.ok("rename", &[old, "between"]);
        p.ok("save", &[]);
        p.ok("rename", &["between", new]);
        p.ok("save", &[]);
    }
    assert_eq!(names(&p), ["A0", "D"]);
    assert_eq!((p.disk("A0"), p.disk("D/x")), ("1".into(), "2".into()));
    (0..4).for_each(|_| drop(p.undo()));
    assert_eq!(names(&p), ["a0", "d"]);
    assert_eq!((p.disk("a0"), p.disk("d/x")), ("1".into(), "2".into()));
}

/// The newest run can never be reached, so nothing is taken back for it, though 1 has nothing in its way.
#[test]
fn undo_does_nothing_when_the_way_to_the_newest_run_has_a_circle() {
    let one: &[(usize, &str)] = &[(0, "x"), (0, "y"), (2, "z"), (3, "z"), (2, "z"), (2, "y"), (1, "x"), (0, "w")];
    let two: &[(usize, &str)] = &[(0, "x"), (0, "y"), (4, "u"), (4, "y"), (2, "z"), (3, "z"), (2, "z"), (2, "u"), (1, "x"), (0, "w")];
    for turns in [one, two] {
        let p = Project::new(&[]);
        in_turns(&p, turns);
        let before = whole(&p);
        let e = taken_back(&p).unwrap_err();
        assert!(e.contains("two runs changed this at the same time") && e.ends_with(": z"), "{e}");
        assert_eq!(whole(&p), before);
    }
}

#[test]
fn undo_begins_with_the_newest_of_those_in_the_way() {
    let p = Project::new(&[]);
    in_turns(&p, &[(0, "x"), (0, "y"), (1, "x"), (2, "y"), (0, "w")]);
    for (x, y) in [("1 2", "0 1"), ("0 0", "0 1")] {
        let note = taken_back(&p).unwrap().unwrap();
        assert!(note.contains("1 newer run was passed over") && note.ends_with(": w, x, y"), "{note}");
        assert_eq!((p.disk("x"), p.disk("y")), (x.into(), y.into()));
    }
    assert_eq!(taken_back(&p), Ok(None));
    assert_eq!(whole(&p).len(), 0);
}

/// `late` is written for a program that is started before the first `save`, so nothing waited for it then.
fn with_a_program(p: &Project) {
    p.ok("write", &["a", "1"]);
    p.ok("write", &["late", "1"]);
    p.ok("rename", &["d/from", "d/to"]);
    p.host.change().flush(&|| Ok(())).unwrap();
}

#[test]
fn a_disk_that_cannot_write_makes_save_fail() {
    for good in 0.. {
        let p = Project::new(&[("a", "0"), ("b", "0"), ("d/from", "y")]);
        let before = p.tree();
        with_a_program(&p);
        p.ok("write", &["b", "1"]);
        disk::trouble::BAD.set(Some(good));
        let done = p.host.change().save(false, &|| Ok(()));
        let hit = disk::trouble::BAD.take().is_none();
        if let Ok(note) = done {
            // At the end only the list for undo can fail, when the disk has all files.
            assert_eq!(note.is_some_and(|note| note.contains("could not be completed: the disk is broken")), hit);
            assert_eq!((p.disk("late"), p.disk("b")), ("1".into(), "1".into()));
            p.undo();
            assert_eq!(p.tree(), before);
            assert!(good > 5, "{good}");
            if hit {
                continue;
            }
            break;
        }
        let e = done.unwrap_err();
        assert!(e.code == "R010" && e.msg.contains("the disk is broken") && !e.msg.contains("not taken back"), "{good}: {e}");
        // The program may go on, and whatever it does then is whole.
        p.ok("write", &["c", "1"]);
        p.ok("save", &[]);
        assert_eq!(p.disk("c"), "1");
        p.undo();
        assert_eq!(p.tree(), before, "after {good} files");
    }
}

/// A disk may say it only once, so what it could not write is not kept for the next `save`.
#[test]
fn what_the_disk_could_not_write_is_taken_back() {
    let p = Project::new(&[("a", "0"), ("d/from", "y")]);
    let before = p.tree();
    with_a_program(&p);
    disk::trouble::BAD.set(Some(0));
    let e = p.call("save", &[]).unwrap_err().msg;
    assert!(e.contains("cannot write a to the disk: the disk is broken") && e.contains("since the last save() are dropped"), "{e}");
    assert_eq!(p.tree(), before);
    p.ok("save", &[]);
    assert_eq!(p.tree(), before);
    assert_eq!(undo(&p.root, &|| Ok(())).unwrap_err().msg, "there is no run to take back");
}

#[test]
fn a_disk_that_cannot_write_makes_the_end_fail() {
    for good in 0.. {
        let p = Project::new(&[("a", "0"), ("b", "0"), ("d/from", "y")]);
        p.ok("write", &["a", "saved"]);
        p.ok("save", &[]);
        let before = p.tree();
        with_a_program(&p);
        p.ok("write", &["b", "1"]);
        disk::trouble::BAD.set(Some(good));
        let done = p.host.change().commit(true, &|| Ok(()));
        let hit = disk::trouble::BAD.take().is_none();
        if let Ok((_, note)) = done {
            assert_eq!(note.is_some_and(|note| note.contains("could not be completed: the disk is broken")), hit);
            assert_eq!(p.disk("b"), "1");
            assert!(good > 5, "{good}");
            if hit {
                continue;
            }
            break;
        }
        assert!(done.unwrap_err().msg.contains("the disk is broken"));
        assert_eq!(p.tree(), before, "after {good} files");
    }
}

/// The list of a run that is too large for undo is empty, but its files are waited for.
#[test]
fn a_disk_that_cannot_write_is_told_for_large_runs_too() {
    let p = Project::new(&[]);
    fs::File::create(p.root.join("large")).unwrap().set_len(201 << 20).unwrap();
    p.ok("remove", &["large"]);
    p.ok("write", &["late", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    disk::trouble::BAD.set(Some(0));
    let done = p.call("save", &[]);
    disk::trouble::BAD.set(None);
    assert!(done.unwrap_err().msg.contains("the disk is broken"));
    assert!(p.root.join("large").exists() && !p.root.join("late").exists());
}

#[test]
fn a_file_that_a_program_took_away_does_not_hold_up_save() {
    let p = Project::new(&[("a", "0"), ("d/from", "y")]);
    with_a_program(&p);
    fs::remove_file(p.root.join("late")).unwrap();
    fs::remove_file(p.root.join("a")).unwrap();
    fs::create_dir(p.root.join("a")).unwrap();
    p.ok("save", &[]);
}

/// Runs `work` with a disk that fails, and then sees that each file is as before, or that the message names it and `undo` brings it back.
/// Gives whether a disk that is `BROKEN` failed.
fn is_told(work: &dyn Fn(&Project) -> Result<(), Error>, at: &str) -> bool {
    let p = Project::new(&[("a", "0"), ("gone", "x"), ("d/from", "y"), ("t/x", "z")]);
    let before = p.tree();
    let mut done = work(&p);
    if let (Err(e), Err(more)) = (&mut done, p.host.take_back()) {
        e.msg.push_str(&format!("; {}", more.msg)); // as the end of a run does
    }
    let failed = disk::trouble::BROKEN.take() && disk::trouble::LEFT.get() == Some(0);
    disk::trouble::LEFT.set(None);
    disk::trouble::AGAIN.set(None);
    p.host.change().cut();
    let Err(e) = done else {
        assert_eq!((p.disk("a"), p.disk("n/new"), p.disk("d/to")), ("2".into(), "2".into(), "y".into()), "{at}");
        return failed;
    };
    let after = p.tree();
    let mut other: Vec<&String> = before.keys().chain(after.keys()).filter(|name| before.get(*name) != after.get(*name)).collect();
    other.dedup();
    for name in &other {
        let name = name.trim_end_matches('/');
        let outer = name.split('/').next().unwrap_or(name);
        assert!(e.msg.contains(name) || e.msg.contains(&format!("{outer} (")), "{at}: {name} is not named in {e}");
    }
    let temp = |name: &&&String| name.contains(".tanda-tmp-");
    if other.iter().any(|name| !temp(&name)) {
        assert!(e.msg.contains("not taken back: ") && e.msg.contains("`tanda undo`"), "{at}: {e}");
        // Another run comes before the user does it, and it does not throw the copies away.
        let next = open(&p.root, |_| {});
        next.call("write", &[Value::str("other"), Value::str("1")], &[]).unwrap();
        next.commit().unwrap();
        drop(next);
        undo(&p.root, &|| Ok(())).unwrap();
        undo(&p.root, &|| Ok(())).unwrap();
    }
    let mut last = p.tree();
    last.retain(|name, _| !name.contains(".tanda-tmp-"));
    assert_eq!(last, before, "{at}: {e}");
    true
}

fn work_in_two_parts(p: &Project, first: usize, again: Option<usize>, broken: bool) -> Result<(), Error> {
    p.ok("write", &["a", "1"]);
    p.ok("rename", &["d/from", "d/to"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    p.ok("write", &["a", "2"]);
    p.ok("write", &["n/new", "2"]);
    p.ok("remove", &["gone"]);
    p.ok("rename", &["t", "u"]);
    disk::trouble::AGAIN.set(again);
    disk::trouble::BROKEN.set(broken);
    disk::trouble::LEFT.set(Some(first));
    p.host.change().commit(true, &|| Ok(())).map(drop)
}

#[test]
fn a_disk_that_fails_from_one_step_on_is_told() {
    let steps = (0..).find(|first| !is_told(&|p| work_in_two_parts(p, *first, None, true), &format!("from {first} on")));
    assert!(steps > Some(8), "{steps:?}");
}

#[test]
fn a_disk_that_fails_again_while_taking_back_is_told() {
    for first in 0..10 {
        for again in 0..12 {
            is_told(&|p| work_in_two_parts(p, first, Some(again), false), &format!("{first} and {again}"));
        }
    }
}

/// A `save` that fails and cannot take back `a`, which has "1" now instead of "0".
fn save_that_stays_half(p: &Project) {
    stays_half(p, || p.call("save", &[]).map(drop));
}

fn stays_half(p: &Project, write: impl FnOnce() -> Result<(), Error>) {
    p.ok("write", &["a", "1"]);
    p.ok("write", &["b", "1"]);
    let left = p.root.clone();
    let failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = failed.clone();
    // From the moment in which `a` is there, the disk fails until the message is written.
    disk::trouble::BEFORE.set(Some(Box::new(move || {
        if !seen.get() && fs::read(left.join("a")).is_ok_and(|a| a == b"1") {
            seen.set(true);
            disk::trouble::AGAIN.set(Some(3)); // after the two temporary files and the mark, the first thing that is taken back
            disk::trouble::LEFT.set(Some(0));
        }
    })));
    let done = write();
    disk::trouble::BEFORE.set(None);
    disk::trouble::LEFT.set(None);
    disk::trouble::AGAIN.set(None);
    let e = done.unwrap_err().msg;
    assert!(e.contains("not taken back: a (made to fail)") && e.contains("`tanda undo` can try again"), "{e}");
    assert_eq!((p.disk("a"), p.disk("b")), ("1".into(), "0".into()));
}

fn undo_all(p: &Project) -> usize {
    (0..).find(|_| undo(&p.root, &|| Ok(())).map_err(|e| assert_eq!(e.msg, "there is no run to take back")).is_err()).unwrap()
}

#[test]
fn what_waits_for_undo_outlives_the_saves_of_a_program_that_goes_on() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    save_that_stays_half(&p);
    let _ = p.call("save", &[]); // refused once, because the disk has another `a` than the program knows
    for i in 0..25 {
        p.ok("write", &["other", &format!("other {i}")]);
        p.ok("save", &[]);
    }
    let said = p.host.printed();
    assert!(
        said.len() == 1 && said[0].contains("1 run could not be taken back") && said[0].contains("tanda undo tries it again"),
        "{said:?}"
    );
    assert_eq!(p.disk("a"), "1");
    // The good ones come first, and none of them takes `a` with it.
    for _ in 0..20 {
        assert_eq!(p.disk("a"), "1");
        undo(&p.root, &|| Ok(())).unwrap();
    }
    assert_eq!(undo_all(&p), 1);
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn what_waits_for_undo_outlives_the_runs_after_the_program() {
    let mut p = Project::new(&[("a", "0"), ("b", "0")]);
    save_that_stays_half(&p);
    p.host.change().cut();
    p.again(|_| {});
    let said = saves(&mut p, 25);
    assert!(said.len() == 1 && said[0].contains("1 run could not be taken back"), "{said:?}");
    assert_eq!((undo_all(&p), p.disk("a")), (21, "0".into()));
}

#[test]
fn undo_takes_a_later_save_of_the_same_file_first() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    save_that_stays_half(&p);
    let _ = p.call("save", &[]);
    assert_eq!(p.text("a"), "1");
    p.ok("write", &["a", "2"]);
    p.ok("save", &[]);
    p.host.change().cut();
    for now in ["1", "0"] {
        undo(&p.root, &|| Ok(())).unwrap();
        assert_eq!(p.disk("a"), now);
    }
    assert_eq!(undo_all(&p), 0);
}

/// One program was started, the next one in a `try` could not be because writing for it stayed half, and then comes a good `save`.
#[test]
fn a_run_with_a_part_that_waits_is_closed_as_two() {
    let p = Project::new(&[("a", "0"), ("b", "0"), ("c", "0")]);
    p.ok("write", &["c", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    let before = p.host.savepoint();
    stays_half(&p, || p.host.change().flush(&|| Ok(())));
    p.host.change().rollback(before).unwrap();
    p.ok("write", &["n", "1"]);
    p.ok("save", &[]);
    p.host.change().cut();
    let state = || (p.disk("a"), p.disk("c"), p.root.join("n").exists());
    assert_eq!(state(), ("1".into(), "1".into(), true));
    undo(&p.root, &|| Ok(())).unwrap();
    assert_eq!(state(), ("1".into(), "0".into(), false));
    undo(&p.root, &|| Ok(())).unwrap();
    assert_eq!(state(), ("0".into(), "0".into(), false));
    assert_eq!(undo_all(&p), 0);
}

#[test]
fn undo_says_where_the_copy_of_a_file_that_waits_is() {
    let mut p = Project::new(&[("a", "0"), ("b", "0")]);
    save_that_stays_half(&p);
    p.host.change().cut();
    p.again(|_| {});
    put(&p.root.join("a"), b"by hand");
    let e = undo(&p.root, &|| Ok(())).unwrap_err().msg;
    assert!(e.contains("this changed after the run: a") && e.contains("taken back only in part") && e.contains("(a)"), "{e}");
}

#[test]
fn what_a_started_program_changes_at_once_is_noticed() {
    for text in ["3", "longer"] {
        let p = Project::new(&[("a", "0")]);
        p.ok("write", &["a", "2"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        put(&p.root.join("a"), text.as_bytes());
        p.host.change().run.same_moment("a");
        p.host.change().started_ended();
        p.host.change().cut();
        p.undo();
        assert_eq!(p.disk("a"), "0", "{text}");
    }
}

/// Nobody can say whether it is still as the program left it.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_after_a_program_is_not_taken_back() {
    let rights = |p: &Project, mode| fs::set_permissions(p.root.join("d"), std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    for free in [true, false] {
        let p = Project::new(&[("d/a", "0")]);
        p.ok("write", &["d/a", "1"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        put(&p.root.join("d/a"), b"what the program did");
        rights(&p, 0o000);
        if fs::read(p.root.join("d/a")).is_ok() {
            return rights(&p, 0o755);
        }
        p.host.change().started_ended();
        if free {
            rights(&p, 0o755);
        }
        let (_, note) = p.host.change().commit(true, &|| Ok(())).unwrap();
        rights(&p, 0o755);
        let note = note.unwrap();
        assert!(note.contains("undo cannot take back d/a") && note.contains("permission denied"), "{note}");
        assert!(taken_back(&p).unwrap_err().contains("this changed after the run: d/a"));
    }
}

#[test]
fn closing_a_run_with_a_part_that_waits_can_fail_anywhere() {
    for cut in [false, true] {
        for at in 0.. {
            let p = Project::new(&[("a", "0"), ("b", "0"), ("c", "0")]);
            p.ok("write", &["c", "1"]);
            p.host.change().flush(&|| Ok(())).unwrap();
            let before = p.host.savepoint();
            stays_half(&p, || p.host.change().flush(&|| Ok(())));
            p.host.change().rollback(before).unwrap();
            p.ok("write", &["n", "1"]);
            let mut done = false;
            if cut {
                let mut left = at;
                disk::trouble::BEFORE.set(Some(Box::new(move || match left {
                    0 => resume_unwind(Box::new("cut")),
                    _ => left -= 1,
                })));
                done = catch_unwind(AssertUnwindSafe(|| p.call("save", &[]))).is_ok();
                disk::trouble::BEFORE.set(None);
            } else {
                disk::trouble::LEFT.set(Some(at));
                let _ = p.call("save", &[]);
                done |= disk::trouble::LEFT.take().is_some();
                let _ = p.host.take_back();
            }
            p.host.change().cut();
            undo_all(&p);
            assert_eq!((p.disk("a"), p.disk("c"), p.root.join("n").exists()), ("0".into(), "0".into(), false), "{cut} {at}");
            if done {
                assert!(at >= 5, "{at}");
                break;
            }
        }
    }
}

/// For a moment two folders have the part that waits, with the same changes. A run that was open already ends then, and somebody has put back the rest by hand.
#[test]
fn a_run_that_was_cut_while_it_was_divided_is_one_run() {
    for at in 0.. {
        let p = Project::new(&[("a", "0"), ("c", "0"), ("old", "0"), ("x", "0")]);
        let other = open(&p.root, |_| {});
        write(&other, "old", "1");
        starts_one(&other);
        p.ok("write", &["c", "1"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        let before = p.host.savepoint();
        // Twice, so that each folder has a change of it after one of the other.
        for text in ["1", "2"] {
            p.ok("write", &["a", text]);
            p.host.change().flush(&|| Ok(())).unwrap();
        }
        disk::trouble::LEFT.set(Some(1)); // after the mark
        let e = p.host.change().rollback(before).unwrap_err();
        assert!(e.msg.contains("not taken back: a (made to fail)") && disk::trouble::LEFT.get().is_none(), "{e}");
        p.ok("write", &["n", "1"]);
        let mut left = at;
        disk::trouble::BEFORE.set(Some(Box::new(move || match left {
            0 => resume_unwind(Box::new("cut")),
            _ => left -= 1,
        })));
        let done = catch_unwind(AssertUnwindSafe(|| p.call("save", &[]))).is_ok();
        disk::trouble::BEFORE.set(None);
        p.host.change().cut();
        put(&p.root.join("c"), b"0");
        let _ = fs::remove_file(p.root.join("n"));
        write(&other, "x", "1");
        other.commit().unwrap();
        let end = loop {
            match taken_back(&p) {
                Ok(note) => assert!(!note.iter().any(|note| note.contains("passed over")), "{at}: {note:?}"),
                Err(e) => break e,
            }
        };
        assert_eq!(
            (["a", "c", "old", "x"].map(|path| p.disk(path)), &*end),
            (["0"; 4].map(String::from), "there is no run to take back"),
            "{at}"
        );
        if done {
            assert!(at >= 5, "{at}");
            break;
        }
    }
}

/// Runs `f` while another program holds each file for so many tries. Gives how many were made.
fn while_held<T>(tries: usize, f: impl FnOnce() -> T) -> (T, usize) {
    disk::trouble::HELD.set(tries);
    let done = f();
    (done, tries - disk::trouble::HELD.replace(0))
}

/// As a virus scanner does with new files
#[test]
fn a_file_that_is_in_use_for_a_moment_is_waited_for() {
    for tries in 1..8 {
        let mut p = Project::new(&[("a", "0"), ("gone", "x"), ("d/from", "y"), ("t/x", "z")]);
        let before = p.tree();
        let held = |f: &dyn Fn()| assert_eq!(while_held(tries, f).1, tries);
        held(&|| assert_eq!(p.text("a"), "0"));
        held(&|| drop(p.ok("write", &["a", "1"])));
        held(&|| p.host.change().flush(&|| Ok(())).unwrap());
        p.ok("write", &["a", "2"]);
        p.ok("remove", &["gone"]);
        p.ok("rename", &["d/from", "d/to"]);
        p.ok("remove_all", &["t"]);
        held(&|| drop(p.ok("save", &[])));
        assert_eq!((p.disk("a"), p.disk("d/to")), ("2".into(), "y".into()));
        p.again(|_| {});
        held(&|| drop(p.undo()));
        assert_eq!(p.tree(), before);
    }
}

/// Half a second for all of them, and not for each file of a long run
#[test]
fn a_file_that_stays_in_use_is_waited_for_once() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    let read = |name: &str| while_held(usize::MAX, || p.call("read", &[name]).unwrap_err().msg);
    let (e, tries) = read("a");
    assert_eq!(e, "cannot read a: another program is using it");
    assert!(tries > 1, "{tries}");
    for name in ["a", "b", "a"] {
        assert_eq!(read(name).1, 1);
    }
    assert_eq!(p.text("a"), "0");
}

#[test]
fn a_stop_ends_the_wait_for_a_file() {
    let p = Project::new(&[("a", "0")]);
    p.host.interrupt();
    let (_, tries) = while_held(usize::MAX, || p.call("read", &["a"]).unwrap_err());
    assert!(tries <= 1, "{tries}");
}

/// Somebody who holds a file may be writing it, so before each try it is compared again.
#[test]
fn what_is_written_while_waiting_is_not_lost() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    let file = p.root.join("a");
    disk::trouble::WRITES.set(Some(Box::new(move || put(&file, b"theirs"))));
    let (done, _) = while_held(3, || p.call("save", &[]));
    assert!(disk::trouble::WRITES.take().is_none());
    assert!(done.unwrap_err().msg.contains("a was changed by another program"));
    assert_eq!(p.disk("a"), "theirs");
}

/// Nobody can say whether that run still goes on, so it is not taken for one that was cut.
#[test]
fn a_run_whose_lock_is_held_counts_as_running() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    p.ok("save", &[]);
    let (e, _) = while_held(usize::MAX, || undo(&p.root, &|| Ok(())).unwrap_err().msg);
    assert!(e.contains("another program is using it") || e.contains("still running"), "{e}");
    assert_eq!(p.disk("a"), "1");
    p.undo();
}

/// A program that opens and closes a file all the time without sharing it
#[cfg(windows)]
#[test]
fn a_file_that_a_scanner_opens_all_the_time_can_be_written() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let p = Project::new(&[("a", "0")]);
    let end = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !end.load(SeqCst) {
                let file = fs::File::options().read(true).share_mode(0).open(p.root.join("a"));
                std::thread::sleep(std::time::Duration::from_millis(15));
                drop(file);
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        });
        let done = catch_unwind(AssertUnwindSafe(|| {
            for i in 0..10 {
                p.ok("write", &["a", &i.to_string()]);
                p.ok("save", &[]);
            }
        }));
        end.store(true, SeqCst);
        done.unwrap();
    });
    assert_eq!(p.disk("a"), "9");
}

/// Cut while it was closed as two, a run is there twice for a moment. That must not take back twice.
#[test]
fn a_run_that_was_cut_while_it_was_closed_as_two_goes_back_once() {
    let mut twice = 0;
    for at in 0.. {
        let mut p = Project::new(&[("a", "0"), ("b", "0"), ("c", "0")]);
        p.ok("write", &["c", "1"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        let before = p.host.savepoint();
        stays_half(&p, || p.host.change().flush(&|| Ok(())));
        p.host.change().rollback(before).unwrap();
        p.ok("write", &["n", "1"]);
        let mut left = at;
        disk::trouble::BEFORE.set(Some(Box::new(move || match left {
            0 => resume_unwind(Box::new("cut")),
            _ => left -= 1,
        })));
        let done = catch_unwind(AssertUnwindSafe(|| p.call("save", &[]))).is_ok();
        disk::trouble::BEFORE.set(None);
        p.host.change().cut();
        let entries = |run: &u64| {
            let all = fs::read_dir(p.root.join(".tanda/undo")).unwrap().flatten().map(|f| f.path().join("journal.json"));
            let one = all.filter(|f| f.to_string_lossy().contains(&run.to_string())).find_map(|f| fs::read_to_string(f).ok());
            one.is_some_and(|text| text.contains(r#""path":"a""#))
        };
        twice += (numbers(&p.root).iter().filter(|run| entries(run)).count() > 1) as usize;
        p.again(|_| {});
        p.ok("write", &["a", "later"]);
        p.ok("save", &[]);
        p.undo();
        assert_eq!(p.disk("a"), "1", "{at}");
        for _ in 0..3 {
            if (p.disk("a"), p.disk("c"), p.root.join("n").exists()) != ("0".into(), "0".into(), false) {
                p.undo();
            }
        }
        assert_eq!((p.disk("a"), p.disk("c"), p.root.join("n").exists()), ("0".into(), "0".into(), false), "{at}");
        put(&p.root.join("a"), b"1"); // by hand, and by chance the same
        assert_eq!(undo(&p.root, &|| Ok(())).unwrap_err().msg, "there is no run to take back", "{at}");
        assert_eq!(p.disk("a"), "1", "{at}");
        if done {
            break;
        }
    }
    assert!(twice > 0);
}

/// Nothing deletes them, so each new one is told, with how many there are and what they measure.
#[test]
fn each_run_that_waits_is_told() {
    let mut p = Project::new(&[("a", "0"), ("b", "0")]);
    for n in 1..4 {
        put(&p.root.join("a"), b"0");
        save_that_stays_half(&p);
        p.host.change().cut();
        let said = saves(&mut p, 2);
        let runs = if n == 1 { "1 run could".to_string() } else { format!("{n} runs could") };
        assert!(said.len() == 1 && said[0].contains(&runs) && said[0].contains("(1 KB)"), "{said:?}");
    }
}

#[test]
fn temporary_files_that_stay_are_named_when_somebody_else_changed_a_file_too() {
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    p.ok("write", &["a", "1"]);
    p.ok("write", &["b", "1"]);
    let root = p.root.clone();
    let temp = |root: &Path| {
        let mut names = fs::read_dir(root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
        names.find(|name| name.starts_with(".tanda-tmp-"))
    };
    disk::trouble::BEFORE.set(Some(Box::new(move || {
        if temp(&root).is_some() {
            put(&root.join("b"), b"theirs");
            disk::trouble::BROKEN.set(true);
            disk::trouble::LEFT.set(Some(0));
        }
    })));
    let e = p.call("save", &[]).unwrap_err().msg;
    disk::trouble::BEFORE.set(None);
    disk::trouble::BROKEN.set(false);
    disk::trouble::LEFT.set(None);
    let stays = temp(&p.root).unwrap();
    assert!(e.contains("b was changed by another program") && e.contains(&stays) && e.contains("are dropped"), "{e}");
}

/// Changes `p` for a program that it starts. Then `other` does something to `p`, and the run fails, at its end or in a `save` after which
/// it goes on well. Gives what it said.
fn fails_after(p: &Project, goes_on: bool, other: &dyn Fn()) -> String {
    let run = open(&p.root, |_| {});
    write(&run, "p", "A");
    starts_one(&run);
    other();
    if !goes_on {
        return run.take_back().unwrap_err().msg;
    }
    write(&run, "q", "A");
    put(&p.root.join("q"), b"theirs");
    let e = run.call("save", &[], &[]).unwrap_err().msg;
    write(&run, "more", "A");
    run.commit().unwrap();
    e
}

fn another_writes(p: &Project, text: Option<&str>) {
    let run = open(&p.root, |_| {});
    match text {
        Some(text) => write(&run, "p", text),
        None => drop(run.call("remove", &[Value::str("p")], &[]).unwrap()),
    }
    run.commit().unwrap();
}

#[test]
fn what_a_run_had_before_another_one_changed_it_is_not_lost() {
    // The last one writes by chance what was there at first.
    for (first, other) in [(Some("0"), Some("B")), (Some("0"), None), (None, Some("B")), (None, None), (Some("0"), Some("0"))] {
        for goes_on in [false, true] {
            let at = format!("{first:?} {other:?} {goes_on}");
            let p = Project::new(&[]);
            first.iter().for_each(|text| put(&p.root.join("p"), text.as_bytes()));
            let now = || p.there("p").then(|| p.disk("p"));
            let e = match (goes_on, first == other) {
                // Then `p` is as before, and there is nothing to say.
                (false, true) => {
                    let run = open(&p.root, |_| {});
                    write(&run, "p", "A");
                    starts_one(&run);
                    another_writes(&p, other);
                    run.take_back().map_or_else(|e| e.msg, |_| String::new())
                }
                _ => fails_after(&p, goes_on, &|| another_writes(&p, other)),
            };
            if first != other {
                assert!(e.contains("p (changed since)") && e.contains("`tanda undo` can try again"), "{at}: {e}");
            }
            assert_eq!(now().as_deref(), other, "{at}");
            if goes_on {
                p.undo();
                assert_eq!((now().as_deref(), p.there("more")), (other, false), "{at}");
            }
            for then in [Some("A"), first] {
                p.undo();
                assert_eq!(now().as_deref(), then, "{at}");
            }
            assert_eq!(undo_all(&p), 0, "{at}");
        }
    }
}

/// The place of the old contents of `path`, from a message or a note
fn place(p: &Project, said: &str, path: &str) -> PathBuf {
    let (_, all) = said.split_once("old contents are here: ").unwrap_or_else(|| panic!("{said}"));
    let (before, _) = all.split_once(&format!(" ({path})")).unwrap_or_else(|| panic!("{said}"));
    p.root.join(before.rsplit(", ").next().unwrap())
}

#[test]
fn a_run_that_waits_for_a_file_that_somebody_changed_is_not_in_the_way() {
    for goes_on in [false, true] {
        let p = Project::new(&[("p", "0"), ("old", "0")]);
        write(&p.host, "old", "1");
        p.commit();
        let e = fails_after(&p, goes_on, &|| put(&p.root.join("p"), b"by hand"));
        assert!(e.contains("p (changed since)") && !e.contains("try again") && e.contains("`tanda undo` says where"), "{e}");
        if goes_on {
            assert_eq!((taken_back(&p), p.there("more")), (Ok(None), false));
        }
        let note = taken_back(&p).unwrap().unwrap();
        assert!(note.contains("this changed after the run: p"), "{note}");
        assert_eq!((p.disk("p"), p.disk("old")), ("by hand".into(), "0".into()));
        assert_eq!(fs::read(place(&p, &note, "p")).unwrap(), b"0");
        // With nothing else to take back it is an error, again and again.
        for _ in 0..2 {
            let e = taken_back(&p).unwrap_err();
            assert_eq!(fs::read(place(&p, &e, "p")).unwrap(), b"0", "{e}");
        }
        put(&p.root.join("p"), b"A");
        p.undo();
        assert_eq!((p.disk("p"), undo_all(&p)), ("0".into(), 0));
    }
    // A file that was not there before leaves nothing to keep.
    let p = Project::new(&[]);
    let e = fails_after(&p, false, &|| put(&p.root.join("p"), b"by hand"));
    assert!(e.contains("p (changed since)") && !e.contains("tanda undo"), "{e}");
    assert_eq!((undo_all(&p), p.disk("p")), (0, "by hand".into()));
}

/// The runs after it, which would lead back to what it left, were too many to be kept.
#[test]
fn a_run_that_waits_is_not_in_the_way_when_the_runs_after_it_are_gone() {
    let p = Project::new(&[("a", "0"), ("b", "0"), ("p", "0")]);
    fails_after(&p, false, &|| another_writes(&p, Some("B")));
    p.undo();
    assert_eq!(p.disk("p"), "A");
    save_that_stays_half(&p);
    let _ = p.call("save", &[]);
    for i in 0..25 {
        p.ok("write", &["a", &format!("text {i}")]);
        p.ok("save", &[]);
    }
    p.host.change().cut();
    (0..20).for_each(|_| drop(p.undo()));
    assert_eq!(p.disk("a"), "text 4");
    let note = taken_back(&p).unwrap().unwrap();
    assert_eq!((p.disk("p"), p.disk("a")), ("0".into(), "text 4".into()), "{note}");
    assert_eq!(fs::read(place(&p, &note, "a")).unwrap(), b"0");
    let e = taken_back(&p).unwrap_err();
    assert_eq!(fs::read(place(&p, &e, "a")).unwrap(), b"0");
}

#[test]
fn a_run_that_waits_with_a_damaged_copy_is_not_in_the_way() {
    let p = Project::new(&[("a", "0"), ("b", "0"), ("old", "0")]);
    p.ok("write", &["old", "1"]);
    p.ok("save", &[]);
    save_that_stays_half(&p);
    p.host.change().cut();
    let last = fs::read_dir(p.root.join(".tanda/undo")).unwrap().flatten().map(|f| f.path()).filter(|f| f.is_dir()).max().unwrap();
    let copies = fs::read_dir(last).unwrap().flatten().map(|f| f.path());
    copies.filter(|f| fs::read(f).is_ok_and(|text| text == b"0")).for_each(|copy| put(&copy, b"damaged"));
    let note = taken_back(&p).unwrap().unwrap();
    assert!(note.contains("the copy of a is damaged"), "{note}");
    assert_eq!((p.disk("old"), p.disk("a")), ("0".into(), "1".into()));
}

#[test]
fn undo_takes_back_what_it_can_of_a_run_that_waits() {
    let p = Project::new(&[("p", "0"), ("r", "0"), ("old", "0")]);
    write(&p.host, "old", "1");
    p.commit();
    let run = open(&p.root, |_| {});
    write(&run, "p", "A");
    write(&run, "r", "A");
    starts_one(&run);
    let other = open(&p.root, |_| {});
    write(&other, "r", "B");
    other.commit().unwrap();
    put(&p.root.join("p"), b"by hand");
    let e = run.take_back().unwrap_err().msg;
    assert!(
        e.contains("p (changed since)") && e.contains("r (changed since)") && e.contains("can try again") && e.contains("says where"),
        "{e}"
    );
    drop(run);
    taken_back(&p).unwrap();
    assert_eq!((p.disk("p"), p.disk("r"), p.disk("old")), ("by hand".into(), "A".into(), "1".into()));
    let note = taken_back(&p).unwrap().unwrap();
    assert_eq!((p.disk("p"), p.disk("r"), p.disk("old")), ("by hand".into(), "0".into(), "1".into()));
    assert_eq!(fs::read(place(&p, &note, "p")).unwrap(), b"0");
    taken_back(&p).unwrap();
    assert_eq!((p.disk("p"), p.disk("old")), ("by hand".into(), "0".into()));
    put(&p.root.join("p"), b"A");
    p.undo();
    assert_eq!((p.disk("p"), undo_all(&p)), ("0".into(), 0));
}

/// The program changes the file again, after somebody else did.
#[test]
fn a_good_change_after_one_that_waits_can_be_taken_back() {
    let p = Project::new(&[("p", "0"), ("q", "0")]);
    let run = open(&p.root, |_| {});
    write(&run, "p", "A");
    starts_one(&run);
    another_writes(&p, Some("B"));
    write(&run, "q", "A");
    put(&p.root.join("q"), b"theirs");
    run.call("save", &[], &[]).unwrap_err();
    assert_eq!(string(&run.call("read", &[Value::str("p")], &[]).unwrap()), "B");
    write(&run, "p", "2");
    run.commit().unwrap();
    for text in ["B", "A", "0"] {
        p.undo();
        assert_eq!(p.disk("p"), text);
    }
    assert_eq!(undo_all(&p), 0);
}

#[test]
fn what_could_not_be_taken_back_is_not_called_the_change_of_somebody_else() {
    let p = Project::new(&[("a", "0")]);
    let start = p.host.savepoint();
    p.ok("write", &["a", "1"]);
    p.host.change().flush(&|| Ok(())).unwrap();
    disk::trouble::BROKEN.set(true);
    disk::trouble::LEFT.set(Some(0));
    p.host.rollback(start).unwrap_err();
    disk::trouble::BROKEN.set(false);
    disk::trouble::LEFT.set(None);
    let mut said = vec![];
    for _ in 0..3 {
        said.extend(p.call("write", &["a", "2"]).and_then(|_| p.call("save", &[])).err().map(|e| e.msg));
    }
    let own = |e: &String| e.contains("a still has what could not be taken back") && !e.contains("else") && !e.contains("another");
    assert!(said.len() == 1 && said.iter().all(own), "{said:?}");
    assert_eq!(p.disk("a"), "2");
}

/// The disk fails for some time while a change is taken back, also for the journal. Nothing is lost by the runs that come later.
#[test]
fn a_disk_that_fails_for_a_while_loses_nothing() {
    let mut said_first = 0;
    for (begins, steps) in (0..4).flat_map(|begins| [1, 2, 3, 5, 8, 12, 18, 25].map(|steps| (begins, steps))) {
        for ends in [false, true] {
            let mut p = Project::new(&[("a", "0"), ("b", "0")]);
            p.ok("write", &["a", "1"]);
            p.ok("write", &["b", "1"]);
            let (root, mut wait, mut left, mut on) = (p.root.clone(), begins, steps, false);
            disk::trouble::BEFORE.set(Some(Box::new(move || {
                on |= fs::read(root.join("a")).is_ok_and(|a| a == b"1");
                if on && wait > 0 {
                    wait -= 1;
                } else if on {
                    disk::trouble::BROKEN.set(left > 0);
                    disk::trouble::LEFT.set((left > 0).then_some(0));
                    left = usize::saturating_sub(left, 1);
                }
            })));
            let done = p.call("save", &[]);
            disk::trouble::BEFORE.set(None);
            disk::trouble::BROKEN.set(false);
            disk::trouble::LEFT.set(None);
            let Err(Error { msg: e, .. }) = done else { continue };
            if e.contains("before anything else runs here") {
                said_first += 1;
                assert!(e.contains("old contents are in .tanda/undo/0") && !e.contains("try again"), "{e}");
            }
            if !e.contains("not taken back: ") {
                assert_eq!((p.disk("a"), p.disk("b")), ("0".into(), "0".into()), "{steps}: {e}");
                continue; // both are still pending
            }
            if ends {
                saves(&mut p, 25);
            } else {
                let _ = p.call("save", &[]);
                for i in 0..25 {
                    p.ok("write", &["other", &format!("other {i}")]);
                    p.ok("save", &[]);
                }
            }
            undo_all(&p);
            assert_eq!((p.disk("a"), p.disk("b")), ("0".into(), "0".into()), "{begins} {steps} {ends}: {e}");
        }
    }
    assert!(said_first > 0);
}

/// Whatever the rhythm of the other program is, some try comes in a moment in which the file is free.
#[test]
fn a_program_that_opens_a_file_again_and_again_does_not_keep_it() {
    use std::time::Duration;
    for (held, free) in [(30, 10), (30, 11), (10, 10), (20, 20), (15, 5), (50, 10)] {
        for begins in 0..held + free {
            disk::trouble::CLOCK.set(Some(Duration::ZERO));
            let done = disk::patient(|| {
                let now = disk::trouble::clock(Duration::ZERO).unwrap().as_millis() as u64 + begins;
                if now % (held + free) < held {
                    Err(std::io::Error::from_raw_os_error(32))
                } else {
                    Ok(())
                }
            });
            assert!(done.is_ok(), "{held} {free} {begins}");
        }
    }
    // One that never lets go is not waited for much longer than half a second.
    disk::trouble::CLOCK.set(Some(Duration::ZERO));
    disk::patient(|| Err::<(), _>(std::io::Error::from_raw_os_error(32))).unwrap_err();
    let end = disk::trouble::CLOCK.take().unwrap();
    assert!(end >= Duration::from_millis(500) && end < Duration::from_millis(520), "{end:?}");
}

/// The process ends at any moment while a change is taken back, and many runs come before anybody looks.
#[test]
fn a_run_that_is_cut_while_it_is_taken_back_loses_nothing() {
    for at in 0.. {
        let mut p = Project::new(&[("a", "0"), ("b", "0")]);
        p.ok("write", &["a", "1"]);
        p.ok("write", &["b", "1"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        let mut left = at;
        disk::trouble::BEFORE.set(Some(Box::new(move || match left {
            0 => resume_unwind(Box::new("cut")),
            _ => left -= 1,
        })));
        let done = catch_unwind(AssertUnwindSafe(|| p.host.rollback(0))).is_ok();
        disk::trouble::BEFORE.set(None);
        p.host.change().cut();
        let begun = p.disk("a") != p.disk("b");
        saves(&mut p, 25);
        let runs = undo_all(&p);
        if begun {
            assert_eq!((runs, p.disk("a"), p.disk("b")), (21, "0".into(), "0".into()), "{at}");
        }
        if done {
            assert!(at > 3 && runs == 20 && p.disk("a") == "0", "{at} {runs}");
            break;
        }
    }
}

/// Two runs that changed a file in turns are in each other's way. When one of them waits, what is older can still go.
#[test]
fn a_run_that_waits_in_a_circle_says_where_the_old_contents_are() {
    let p = Project::new(&[("p", "0"), ("q", "0")]);
    let run = open(&p.root, |_| {});
    write(&run, "p", "A");
    starts_one(&run);
    another_writes(&p, Some("B"));
    write(&run, "p", "C");
    starts_one(&run);
    disk::trouble::BROKEN.set(true);
    disk::trouble::LEFT.set(Some(0));
    run.take_back().unwrap_err();
    disk::trouble::BROKEN.set(false);
    disk::trouble::LEFT.set(None);
    drop(run);
    let e = taken_back(&p).unwrap_err();
    assert_eq!(fs::read(place(&p, &e, "p")).unwrap(), b"0", "{e}");
    assert_eq!(p.disk("p"), "C");
}

#[cfg(unix)]
#[test]
fn a_run_that_waits_for_a_file_that_nobody_may_read_is_not_in_the_way() {
    let rights = |p: &Project, mode| fs::set_permissions(p.root.join("a"), std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    let p = Project::new(&[("a", "0"), ("b", "0"), ("old", "0")]);
    p.ok("write", &["old", "1"]);
    p.ok("save", &[]);
    save_that_stays_half(&p);
    p.host.change().cut();
    rights(&p, 0o000);
    if fs::read(p.root.join("a")).is_ok() {
        return;
    }
    let note = taken_back(&p).unwrap().unwrap();
    assert!(note.contains("a cannot be read: permission denied"), "{note}");
    assert_eq!((p.disk("old"), fs::read(place(&p, &note, "a")).unwrap()), ("0".into(), b"0".to_vec()));
    rights(&p, 0o644);
    p.undo();
    assert_eq!((p.disk("a"), undo_all(&p)), ("0".into(), 0));
}

/// What somebody did by hand after the program that was started has ended is not the work of that program.
#[test]
fn undo_does_not_overwrite_an_edit_by_hand_after_a_save_that_failed() {
    for by_disk in [true, false] {
        for edited in [Some("by hand"), None] {
            let p = Project::new(&[("p", "0"), ("z", "0"), ("x", "0"), ("old", "0")]);
            p.ok("write", &["old", "1"]);
            p.ok("save", &[]);
            p.ok("write", &["p", "A"]);
            p.ok("write", &["z", "A"]);
            starts_one(&p.host);
            match edited {
                Some(text) => put(&p.root.join("p"), text.as_bytes()),
                None => fs::remove_file(p.root.join("p")).unwrap(),
            }
            let start = p.host.savepoint();
            p.ok("write", &["x", "A"]);
            if by_disk {
                disk::trouble::LEFT.set(Some(2));
            } else {
                put(&p.root.join("x"), b"theirs");
            }
            p.call("save", &[]).unwrap_err();
            assert_eq!(disk::trouble::LEFT.take(), None);
            if by_disk {
                p.host.rollback(start).unwrap();
            }
            p.ok("write", &["y", "1"]);
            p.ok("save", &[]);
            p.host.change().cut();
            let at = format!("{by_disk} {edited:?}");
            for _ in 0..3 {
                let _ = taken_back(&p);
                assert_eq!(p.there("p").then(|| p.disk("p")).as_deref(), edited, "{at}");
            }
        }
    }
}

/// A program changed our file, then we did, and that is taken back: what the program did is there again and still belongs to the run.
#[test]
fn what_a_program_did_before_a_change_that_failed_belongs_to_the_run() {
    for stranger in [false, true] {
        let p = Project::new(&[("p", "0")]);
        p.ok("write", &["p", "A"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        put(&p.root.join("p"), b"formatted");
        p.host.change().started_ended();
        if stranger {
            put(&p.root.join("p"), b"by hand");
        }
        let start = p.host.savepoint();
        p.ok("write", &["p", "2"]);
        starts_one(&p.host);
        p.host.rollback(start).unwrap();
        // And one that fails before it comes to `p`
        p.ok("write", &["p", "3"]);
        disk::trouble::LEFT.set(Some(3));
        p.host.change().flush(&|| Ok(())).unwrap_err();
        assert_eq!(disk::trouble::LEFT.take(), None);
        p.host.rollback(start).unwrap();
        p.commit();
        match stranger {
            false => assert_eq!((taken_back(&p), p.disk("p")), (Ok(None), "0".into())),
            true => assert!(taken_back(&p).unwrap_err().contains("changed after the run: p") && p.disk("p") == "by hand"),
        }
    }
}

/// Only what a file was in the moment in which the program ended can be of the program.
#[test]
fn a_file_that_was_in_use_after_a_program_is_looked_at_again() {
    for by_hand in [false, true] {
        let p = Project::new(&[("a", "0")]);
        p.ok("write", &["a", "1"]);
        p.host.change().flush(&|| Ok(())).unwrap();
        put(&p.root.join("a"), b"what the program did");
        while_held(1000, || p.host.change().started_ended());
        if by_hand {
            std::thread::sleep(std::time::Duration::from_millis(20)); // so that the change has another time
            put(&p.root.join("a"), b"by hand");
        }
        let (_, note) = p.host.change().commit(true, &|| Ok(())).unwrap();
        if by_hand || disk::trouble::no_ids() {
            assert!(note.unwrap().contains("undo cannot take back a"));
            assert!(taken_back(&p).unwrap_err().contains("this changed after the run: a"));
        } else {
            assert_eq!((note, taken_back(&p), p.disk("a")), (None, Ok(None), "0".into()));
        }
    }
}

#[test]
fn a_run_that_was_cut_is_not_in_the_way_either() {
    for complete in [false, true] {
        let mut p = Project::new(&[("a", "text of a"), ("c", "text of c"), ("old", "0"), ("d", "0")]);
        p.ok("write", &["old", "1"]);
        p.commit();
        p.again(|_| {});
        p.ok("write", &["d", "new"]);
        if complete {
            p.ok("write", &["a", "new"]);
            cut_when(&p, |root| fs::read(root.join("d")).unwrap() == b"new" && fs::read(root.join("a")).unwrap() == b"new");
        } else {
            p.host.change().flush(&|| Ok(())).unwrap();
            cut_between(&p, "new");
        }
        put(&p.root.join("a"), b"by hand");
        let note = taken_back(&p).unwrap().unwrap();
        assert_eq!((p.disk("a"), p.disk("d"), p.disk("old")), ("by hand".into(), "0".into(), "1".into()));
        assert_eq!(fs::read(place(&p, &note, "a")).unwrap(), b"text of a", "{note}");
        taken_back(&p).unwrap();
        assert_eq!((p.disk("a"), p.disk("old")), ("by hand".into(), "0".into()));
        // An older run looks at each of its own files as always.
        put(&p.root.join("a"), b"new");
        p.undo();
        assert_eq!((p.disk("a"), undo_all(&p)), ("text of a".into(), 0));
    }
}

/// A program that does nothing but end, well or not
fn ends(p: &Project, well: bool) -> Result<Value, Error> {
    match (cfg!(windows), well) {
        (true, _) => p.run("exec", "cmd", &["/d", "/c", if well { "exit 0" } else { "exit 1" }]),
        (false, true) => p.run("exec", "true", &[]),
        (false, false) => p.run("exec", "false", &[]),
    }
}

/// What somebody did by hand while no program was running is not the work of the next one, and not ours after a `try` that failed.
#[test]
fn undo_never_overwrites_an_edit_by_hand_between_two_programs() {
    let edits = [Some("by hand"), Some("B"), None];
    for second in ["ends well", "fails in a try", "is not there", "ends well in a try that fails"] {
        for (new, edited) in edits.iter().flat_map(|edited| [(false, *edited), (true, *edited)]) {
            if new && edited.is_none() {
                continue; // it is as before, and there is nothing to take back
            }
            let p = Project::new(if new { &[] } else { &[("p", "0")] });
            p.ok("write", &["p", "A"]);
            ends(&p, true).unwrap();
            // The clock of the disk goes on in steps, and a later change is seen by its time.
            std::thread::sleep(std::time::Duration::from_millis(20));
            match edited {
                Some(text) => put(&p.root.join("p"), text.as_bytes()),
                None => fs::remove_file(p.root.join("p")).unwrap(),
            }
            if second == "ends well" {
                ends(&p, true).unwrap();
            } else {
                let start = p.host.savepoint();
                p.ok("write", &["x", "A"]);
                match second {
                    "fails in a try" => drop(ends(&p, false).unwrap_err()),
                    "is not there" => drop(p.run("exec", "no-such-program", &[]).unwrap_err()),
                    _ => drop(ends(&p, true).unwrap()),
                }
                p.host.rollback(start).unwrap();
                assert!(!p.there("x"));
            }
            p.commit();
            let e = undo(&p.root, &|| Ok(())).err().unwrap_or_else(|| panic!("{second} {edited:?}: {:?}", p.tree()));
            assert!(e.msg.contains("this changed after the run: p"), "{e}");
            assert_eq!(p.there("p").then(|| p.disk("p")).as_deref(), edited, "{second}");
        }
    }
}

/// Before a program is started, somebody changed a file that the run had written.
#[test]
fn an_edit_by_hand_before_a_program_is_not_its_work() {
    for edited in [Some("by hand"), Some("AA"), None] {
        let p = Project::new(&[("p", "0")]);
        p.ok("write", &["p", "A"]);
        ends(&p, true).unwrap();
        match edited {
            Some(text) => put(&p.root.join("p"), text.as_bytes()),
            None => fs::remove_file(p.root.join("p")).unwrap(),
        }
        ends(&p, true).unwrap();
        let (_, note) = p.host.change().commit(true, &|| Ok(())).unwrap();
        assert!(note.unwrap().contains("somebody else changed p while the program ran"));
        let e = taken_back(&p).unwrap_err();
        assert!(e.contains("this changed after the run: p"), "{e}");
        assert_eq!(p.there("p").then(|| p.disk("p")).as_deref(), edited);
    }
}

/// What the program itself does is still of the run, one after the other, and so is a file that somebody only looked at or linked.
#[cfg(unix)]
#[test]
fn what_one_program_after_the_other_does_belongs_to_the_run() {
    let p = Project::new(&[("p", "0")]);
    p.ok("write", &["p", "A"]);
    for text in ["1", "2", "A", "3"] {
        p.run("exec", "sh", &["-c", &format!("printf {text} > p")]).unwrap();
        fs::hard_link(p.root.join("p"), p.root.join("other")).unwrap();
        fs::remove_file(p.root.join("other")).unwrap();
    }
    p.commit();
    assert_eq!((taken_back(&p), p.disk("p")), (Ok(None), "0".into()));
}

/// Windows says so when a program had the file and let go of it before anybody could ask who it was.
#[test]
fn a_change_that_is_denied_for_a_moment_is_tried_again() {
    let denied = |times| {
        disk::trouble::DENIED.set(times);
        let done = disk::patient(disk::trouble::held);
        (done.is_ok(), times - disk::trouble::DENIED.replace(0))
    };
    assert_eq!((denied(1), denied(3)), ((true, 1), (true, 3)));
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    let a = p.root.join("a");
    // At the change itself, when all is ready
    disk::trouble::BEFORE.set(Some(Box::new(move || {
        if a.with_file_name(".tanda").join("undo").exists() && disk::trouble::DENIED.get() == 0 {
            disk::trouble::DENIED.set(1);
        }
    })));
    let done = p.call("save", &[]);
    disk::trouble::BEFORE.set(None);
    disk::trouble::DENIED.set(0);
    done.unwrap();
    assert_eq!(p.disk("a"), "1");
    // One that is not allowed costs these tries once, and not at each file.
    assert_eq!((denied(100), denied(100), denied(100)), ((false, 4), (false, 1), (false, 1)));
    let e = disk::patient(|| Err::<(), _>(std::io::Error::from(std::io::ErrorKind::PermissionDenied))).unwrap_err();
    assert_eq!(store::reason(&e), "permission denied");
}

/// The everyday case, without any fault of the disk: a `try` takes back what was written for a program.
#[test]
fn a_try_that_fails_does_not_make_an_edit_by_hand_its_own() {
    for program in ["one that fails", "no-such-program"] {
        for edited in [Some("by hand"), None] {
            let p = Project::new(&[("p", "0")]);
            p.ok("write", &["p", "A"]);
            ends(&p, true).unwrap();
            match edited {
                Some(text) => put(&p.root.join("p"), text.as_bytes()),
                None => fs::remove_file(p.root.join("p")).unwrap(),
            }
            let start = p.host.savepoint();
            p.ok("write", &["x", "A"]);
            match program {
                "no-such-program" => p.run("exec", program, &[]).unwrap_err(),
                _ => ends(&p, false).unwrap_err(),
            };
            p.host.rollback(start).unwrap();
            assert!(!p.there("x"));
            let (_, note) = p.host.change().commit(true, &|| Ok(())).unwrap();
            assert!(note.unwrap().contains("somebody else changed p while the program ran"));
            assert!(taken_back(&p).unwrap_err().contains("this changed after the run: p"));
            assert_eq!(p.there("p").then(|| p.disk("p")).as_deref(), edited, "{program}");
        }
    }
}

/// What the host does around a program that is started, on every system. `work` is what the program does.
fn program(p: &Project, work: impl FnOnce()) {
    p.host.change().starts(&|| Ok(())).unwrap();
    work();
    p.host.change().started_ended();
}

/// The text of a file in the folder of the last run, by the name that undo gives.
fn kept(p: &Project, e: &str) -> Option<String> {
    let at = e.split("what they wrote is here: ").nth(1)?;
    Some(p.disk(at.split(" (").next().unwrap()))
}

/// The run changes a file again that somebody changed by hand since: undo must not go back behind that.
#[test]
fn undo_does_not_go_behind_an_edit_that_the_run_wrote_over() {
    for (old, again, reads) in [None, Some("0")]
        .iter()
        .flat_map(|old| [false, true].map(|again| (*old, again)))
        .flat_map(|(old, again)| ["never", "before", "after", "both"].map(|reads| (old, again, reads)))
    {
        for change in ["write", "append", "edit", "remove", "rename", "folder", "copy", "onto"] {
            // Without and with something to write before the second program
            for (edited, pending) in [(Some("A by hand"), false), (Some("A by hand"), true), (None, false), (None, true)] {
                if edited.is_none() && (matches!(change, "edit" | "remove" | "rename" | "copy") || ["after", "both"].contains(&reads)) {
                    continue;
                }
                if change == "copy" && reads != "before" {
                    continue; // it leaves the edit as it is
                }
                let at = format!("{old:?} {again} {reads} {change} {edited:?} {pending}");
                let p = Project::new(&old.map(|old| ("p", old)).into_iter().chain([("other", "0"), ("more", "0")]).collect::<Vec<_>>());
                p.ok("write", &["p", "A"]);
                program(&p, || ());
                if ["before", "both"].contains(&reads) {
                    p.ok("read", &["p"]);
                }
                match edited {
                    Some(text) => put(&p.root.join("p"), text.as_bytes()),
                    None => fs::remove_file(p.root.join("p")).unwrap(),
                }
                if pending {
                    p.ok("write", &["other", "1"]);
                }
                if again {
                    program(&p, || ());
                }
                if ["after", "both"].contains(&reads) {
                    p.ok("read", &["p"]);
                }
                let done = match change {
                    "write" | "append" => p.call(change, &["p", "C"]),
                    "edit" => p.call("edit", &["p", "A", "C"]),
                    "remove" => p.call("remove", &["p"]),
                    "rename" | "copy" => p.call(change, &["p", "q"]),
                    "onto" => p
                        .call("rename", &["more", "p"])
                        .or_else(|_| p.call("remove", &["p"]).and_then(|_| p.call("rename", &["more", "p"]))),
                    _ if edited.is_some() => p.call("remove", &["p"]).and_then(|_| p.call("write", &["p/x", "C"])),
                    _ => p.call("write", &["p/x", "C"]),
                };
                let done = done.and_then(|_| p.host.commit());
                if reads == "before" {
                    // It would change what it does not know.
                    assert!(done.unwrap_err().msg.contains("p was changed by someone else"), "{at}");
                    assert_eq!(p.there("p").then(|| p.disk("p")).as_deref(), edited, "{at}");
                    continue;
                }
                done.unwrap();
                let tree = p.tree();
                for _ in 0..2 {
                    let e = undo(&p.root, &|| Ok(())).err().unwrap_or_else(|| panic!("{at}: {:?}", p.tree())).msg;
                    assert!(e.contains("somebody else changed this during the run, and then the run changed it again: p"), "{at}: {e}");
                    assert_eq!((kept(&p, &e).as_deref(), p.tree()), (edited, tree.clone()), "{at}: {e}");
                }
            }
        }
    }
}

/// When the change that wrote over an edit is taken back in the run, the edit is there again.
#[test]
fn an_edit_that_the_run_wrote_over_comes_back_with_an_error() {
    for whole in [false, true] {
        let p = Project::new(&[("p", "0")]);
        p.ok("write", &["p", "A"]);
        program(&p, || ());
        put(&p.root.join("p"), b"by hand");
        program(&p, || ());
        let start = p.host.savepoint();
        p.ok("append", &["p", "C"]);
        program(&p, || ());
        assert_eq!(p.disk("p"), "by handC");
        let e = p.host.rollback(if whole { 0 } else { start });
        assert_eq!((e.is_err(), p.disk("p")), (whole, "by hand".into()));
        program(&p, || ());
        p.commit();
        if !whole {
            assert!(undo(&p.root, &|| Ok(())).err().unwrap().msg.contains("this changed after the run: p"));
        }
        assert_eq!(p.disk("p"), "by hand");
    }
}

/// What the run and its programs do to one file after the other is never taken for the work of somebody else.
#[test]
fn a_run_without_a_stranger_can_be_undone_whatever_it_does() {
    let file = |p: &Project| p.root.join("p");
    for by_program in ["nothing", "writes", "touches", "removes", "makes a folder"] {
        for change in ["write", "append", "remove", "rename", "folder"] {
            if change == "append" && by_program == "makes a folder" || change != "write" && by_program == "removes" {
                continue;
            }
            for twice in [false, true] {
                let at = format!("{by_program} {change} {twice}");
                let p = Project::new(&[("p", "0")]);
                p.ok("write", &["p", "A"]);
                program(&p, || match by_program {
                    "nothing" => {}
                    "writes" => put(&file(&p), b"by the program"),
                    "touches" => disk::touch(&file(&p)).unwrap(),
                    "removes" => fs::remove_file(file(&p)).unwrap(),
                    _ => {
                        fs::remove_file(file(&p)).unwrap();
                        fs::create_dir(file(&p)).unwrap();
                    }
                });
                if twice {
                    program(&p, || ());
                }
                let folder = file(&p).is_dir();
                match change {
                    "write" if folder => p.ok("write", &["p/x", "C"]),
                    "write" | "append" => p.ok(change, &["p", "C"]),
                    "rename" if folder => p.ok("write", &["p/y", "C"]),
                    "rename" => p.ok("rename", &["p", "q"]),
                    _ => p.ok("remove", &["p"]),
                };
                if change == "folder" {
                    program(&p, || ());
                    p.ok("write", &["p/x", "C"]);
                }
                program(&p, || ());
                p.commit();
                undo(&p.root, &|| Ok(())).unwrap_or_else(|e| panic!("{at}: {e}"));
                assert_eq!(p.disk("p"), "0", "{at}");
                assert!(!p.there("q"), "{at}");
            }
        }
    }
}

/// A sync client keeps length and time. A file that is only moved or removed is read for that.
#[test]
fn an_edit_with_the_same_length_and_time_is_kept_too() {
    for change in ["write", "remove", "rename"] {
        let p = Project::new(&[("p", "0")]);
        p.ok("write", &["p", "A"]);
        program(&p, || ());
        let path = p.root.join("p");
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        put(&path, b"B");
        fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        program(&p, || ());
        match change {
            "remove" => p.ok("remove", &["p"]),
            "rename" => p.ok("rename", &["p", "q"]),
            _ => p.ok("write", &["p", "C"]),
        };
        p.commit();
        let e = undo(&p.root, &|| Ok(())).err().unwrap_or_else(|| panic!("{change}")).msg;
        assert_eq!(kept(&p, &e).as_deref(), Some("B"), "{change}: {e}");
    }
}

/// The journal of a version before this one does not say it, and is read as before.
#[test]
fn an_old_journal_can_still_be_undone() {
    let p = Project::new(&[("p", "0")]);
    p.ok("write", &["p", "A"]);
    p.commit();
    let run = fs::read_dir(p.root.join(".tanda/undo")).unwrap().map(|f| f.unwrap().path()).find(|f| f.is_dir()).unwrap();
    let text = fs::read_to_string(run.join("journal.json")).unwrap();
    assert!(text.contains(",\"foreign\":false"), "{text}");
    fs::write(run.join("journal.json"), text.replace(",\"foreign\":false", "")).unwrap();
    p.undo();
    assert_eq!(p.disk("p"), "0");
}

/// Such a run can never go back, so it is only said once, and then the runs before it can be reached.
#[test]
fn a_run_that_wrote_over_an_edit_is_not_in_the_way_of_older_ones() {
    let mut p = Project::new(&[("p", "0"), ("old", "0"), ("older", "0")]);
    for file in ["older", "old"] {
        p.ok("write", &[file, "1"]);
        p.commit();
        p.again(|_| {});
    }
    p.ok("write", &["p", "A"]);
    program(&p, || ());
    put(&p.root.join("p"), b"by hand");
    program(&p, || ());
    p.ok("write", &["p", "C"]);
    p.commit();
    let e = taken_back(&p).unwrap_err();
    assert!(e.ends_with("; the next undo goes past that run") && p.disk("old") == "1", "{e}");
    for file in ["old", "older"] {
        let note = taken_back(&p).unwrap().unwrap();
        assert!(note.starts_with("note: a run was passed over, because somebody else changed this during the run"), "{note}");
        assert_eq!((kept(&p, &note).as_deref(), p.disk(file), p.disk("p")), (Some("by hand"), "0".into(), "C".into()));
    }
    let e = taken_back(&p).unwrap_err();
    assert_eq!((kept(&p, &e).as_deref(), p.disk("p")), (Some("by hand"), "C".into()), "{e}");
    // A run after it is taken back first, as always.
    p.again(|_| {});
    p.ok("write", &["p", "D"]);
    p.commit();
    taken_back(&p).unwrap();
    assert_eq!(p.disk("p"), "C");
}

/// A run fails after its own program changed a file, as a formatter does. Nobody else was there, so undo gives the text from before.
#[test]
fn what_a_program_made_of_a_file_can_be_undone_after_an_error() {
    for old in [Some("0"), None] {
        for saved in [false, true] {
            for by_hand in [false, true] {
                let at = format!("{old:?} {saved} {by_hand}");
                let mut p = Project::new(&old.map(|old| ("p", old)).into_iter().chain([("other", "0")]).collect::<Vec<_>>());
                if saved {
                    p.ok("write", &["other", "1"]);
                    p.ok("save", &[]);
                }
                p.ok("write", &["p", "A"]);
                program(&p, || put(&p.root.join("p"), b"formatted"));
                if by_hand {
                    put(&p.root.join("p"), b"by hand");
                }
                assert!(p.host.take_back().unwrap_err().msg.contains("p (changed since)"), "{at}");
                p.again(|_| {});
                let done = taken_back(&p);
                if by_hand {
                    // Of a new file there is no old text, so nothing waits.
                    let e = done.map(Option::unwrap_or_default).unwrap_or_else(|e| e);
                    let named = e.contains("this changed after the run: p") && e.contains("old contents are here: .tanda/undo/");
                    assert_eq!((named, p.disk("p")), (old.is_some(), "by hand".into()), "{at}: {e}");
                    continue;
                }
                assert_eq!((done, p.there("p").then(|| p.disk("p")).as_deref()), (Ok(None), old), "{at}");
                assert_eq!(p.disk("other"), if saved { "1" } else { "0" }, "{at}");
                assert_eq!((undo_all(&p), p.disk("other")), (usize::from(saved), "0".into()), "{at}");
            }
        }
    }
}

/// What the program read before the edit stays known through more than one program, and when a `try` catches the error.
#[test]
fn an_edit_is_not_overwritten_after_two_programs_or_in_a_try() {
    for programs in [1, 2, 3] {
        let p = Project::new(&[("p", "0")]);
        p.ok("write", &["p", "A"]);
        program(&p, || ());
        p.ok("read", &["p"]);
        put(&p.root.join("p"), b"by hand");
        (0..programs).for_each(|_| program(&p, || ()));
        let start = p.host.savepoint();
        p.fails("R010", "p was changed by someone else", "write", &["p", "C"]);
        p.host.rollback(start).unwrap();
        // Now the program knows it.
        assert_eq!(p.text("p"), "by hand");
        p.ok("append", &["p", " and more"]);
        p.commit();
        let e = taken_back(&p).unwrap_err();
        assert_eq!((kept(&p, &e).as_deref(), p.disk("p")), (Some("by hand"), "by hand and more".into()), "{e}");
    }
}

/// Writes `p`, somebody changes it by hand, and the run writes it again.
fn writes_over(p: &Project, last: &str) {
    p.ok("write", &["p", "A"]);
    program(p, || ());
    put(&p.root.join("p"), b"by hand");
    program(p, || ());
    p.ok("write", &["p", last]);
}

/// Everything in the folders of the runs that has this text
fn copies(p: &Project, text: &str) -> usize {
    let runs = fs::read_dir(p.root.join(".tanda/undo")).unwrap().map(|run| run.unwrap().path()).filter(|run| run.is_dir());
    let files = runs.flat_map(|run| fs::read_dir(run).unwrap().map(|file| file.unwrap().path()));
    files.filter(|file| fs::read(file).is_ok_and(|bytes| bytes == text.as_bytes())).count()
}

/// With a run that was killed, or that failed and could not take back all. Somebody has put the first text back, so nothing else is left to
/// do, but the copy of the edit is the only one.
#[test]
fn the_only_copy_of_an_edit_goes_only_by_the_limits() {
    for killed in [true, false] {
        for by_run in [true, false] {
            let at = format!("{killed} {by_run}");
            let mut p = Project::new(&[("p", "0"), ("old", "0")]);
            p.ok("write", &["old", "1"]);
            p.commit();
            p.again(|_| {});
            writes_over(&p, "C");
            program(&p, || ());
            if killed {
                p.host.change().cut();
            } else {
                put(&p.root.join("p"), b"second edit");
                program(&p, || ());
                p.host.take_back().unwrap_err();
            }
            p.again(|_| {});
            assert_eq!(copies(&p, "by hand"), 1, "{at}");
            put(&p.root.join("p"), b"0");
            if by_run {
                p.ok("write", &["more", "1"]);
                p.commit();
                p.again(|_| {});
                taken_back(&p).unwrap();
            }
            let note = taken_back(&p).unwrap().unwrap();
            assert_eq!((copies(&p, "by hand"), p.disk("p"), p.disk("old")), (1, "0".into(), "0".into()), "{at}: {note}");
            assert_eq!(fs::read(place(&p, &note, "p")).unwrap(), b"by hand", "{at}: {note}");
            let e = taken_back(&p).unwrap_err();
            assert_eq!((copies(&p, "by hand"), e.contains("by hand")), (1, false), "{at}: {e}");
            saves(&mut p, 21);
            assert_eq!(copies(&p, "by hand"), 0, "{at}");
        }
    }
}

/// What can never be put back is tried again each time, and is in nobody's way.
#[test]
fn a_run_that_cannot_be_put_back_is_not_in_the_way() {
    let mut p = Project::new(&[("p", "0"), ("old", "0"), ("older", "0"), ("q", "0")]);
    for file in ["older", "old"] {
        p.ok("write", &[file, "1"]);
        p.commit();
        p.again(|_| {});
    }
    p.ok("write", &["p", "A"]);
    p.ok("write", &["q", "A"]);
    p.ok("write", &["new/x", "A"]);
    program(&p, || {
        fs::remove_file(p.root.join("p")).unwrap();
        put(&p.root.join("p/x"), b"in a folder");
        put(&p.root.join("new/of the program"), b"stays");
    });
    p.commit();
    let e = taken_back(&p).unwrap_err();
    assert!(e.contains("p: the folder has files that were not there before") && p.disk("q") == "0", "{e}");
    for file in ["old", "older"] {
        let note = taken_back(&p).unwrap().unwrap();
        assert!(note.contains("a run was passed over, because p: the folder has files"), "{note}");
        assert_eq!(
            (fs::read(place(&p, &note, "p")).unwrap(), p.disk(file), p.disk("p/x")),
            (b"0".to_vec(), "0".into(), "in a folder".into())
        );
    }
    assert!(taken_back(&p).unwrap_err().contains("p: the folder has files"));
    fs::remove_dir_all(p.root.join("p")).unwrap();
    fs::create_dir(p.root.join("p")).unwrap();
    taken_back(&p).unwrap();
    assert_eq!((p.disk("p"), undo_all(&p)), ("0".into(), 0));
}

/// The contents can be by chance those that the older run left. Between the two somebody changed the file all the same.
#[test]
fn undo_goes_past_a_run_only_to_those_with_other_files() {
    for last in [Some("1"), None] {
        let mut p = Project::new(&[("p", "0"), ("old", "0")]);
        p.ok("write", &["old", "1"]);
        p.commit();
        p.again(|_| {});
        match last {
            Some(last) => p.ok("write", &["p", last]),
            None => p.ok("remove", &["p"]),
        };
        p.commit();
        p.again(|_| {});
        writes_over(&p, "1");
        if last.is_none() {
            p.ok("remove", &["p"]);
        }
        p.commit();
        let now = || p.there("p").then(|| p.disk("p"));
        assert_eq!((kept(&p, &taken_back(&p).unwrap_err()).as_deref(), now().as_deref()), (Some("by hand"), last));
        // The one before it is passed over as well, and the oldest one has another file.
        let note = taken_back(&p).unwrap().unwrap();
        assert_eq!((now().as_deref(), p.disk("old")), (last, "0".into()), "{note}");
        assert!(note.contains("this changed after the run: p; that was in .tanda/undo/"), "{note}");
        let e = taken_back(&p).unwrap_err();
        assert!(e.contains("this changed after the run: p; that was in .tanda/undo/") && e.contains("a run that was passed over"), "{e}");
        assert_eq!((kept(&p, &e).as_deref(), now().as_deref()), (Some("by hand"), last), "{e}");
    }
}

/// Undo goes past the run only when somebody could read why.
#[test]
fn a_refusal_that_nobody_read_is_said_again() {
    let mut p = Project::new(&[("p", "0"), ("old", "0")]);
    p.ok("write", &["old", "1"]);
    p.commit();
    p.again(|_| {});
    writes_over(&p, "C");
    p.commit();
    let going = || Ok(());
    for _ in 0..3 {
        let (done, unsaid) = crate::undo(&p.root, &going);
        assert_eq!((kept(&p, &done.unwrap_err().msg).as_deref(), p.disk("old")), (Some("by hand"), "1".into()));
        drop(unsaid);
    }
    let (_, unsaid) = crate::undo(&p.root, &going);
    unsaid.said();
    crate::undo(&p.root, &going).0.unwrap();
    assert_eq!(p.disk("old"), "0");
}

/// What a run that is passed over does not have to take back any more says nothing about older runs.
#[test]
fn a_file_that_is_back_is_not_in_the_way_of_older_runs() {
    for killed in [false, true] {
        let mut p = Project::new(&[("p", "0"), ("q", "0")]);
        p.ok("write", &["q", "1"]);
        p.commit();
        p.again(|_| {});
        p.ok("write", &["q", "2"]);
        p.ok("write", &["p", "2"]);
        program(&p, || {
            fs::remove_file(p.root.join("p")).unwrap();
            put(&p.root.join("p/x"), b"in a folder");
        });
        if killed {
            // As if it had not come to q
            p.host.change().cut();
            put(&p.root.join("q"), b"1");
        } else {
            p.commit();
        }
        let first = taken_back(&p).unwrap_err();
        assert_eq!(p.disk("q"), "1", "{killed}: {first}");
        // A run in between looks at it too.
        p.again(|_| {});
        p.ok("write", &["other", "1"]);
        p.commit();
        taken_back(&p).unwrap();
        let note = taken_back(&p).unwrap().unwrap();
        assert_eq!((p.disk("q"), p.disk("p/x")), ("0".into(), "in a folder".into()), "{killed}: {note}");
        assert_eq!(fs::read(place(&p, &note, "p")).unwrap(), b"0", "{killed}: {note}");
        assert!(taken_back(&p).unwrap_err().contains("p: the folder has files"), "{killed}");
    }
}

/// The copies of the run go when it is too large for undo, but what somebody else wrote is nowhere else.
#[test]
fn a_run_that_is_too_large_keeps_the_edits_that_it_wrote_over() {
    let limited = |limit: u64, edits: &[(&str, &str)], more: &str| {
        let mut p = Project::new(&[("old", "0"), ("large", more)]);
        p.ok("write", &["old", "1"]);
        p.commit();
        p.again(|_| {});
        for (path, _) in edits {
            p.ok("write", &[path, "A"]);
        }
        program(&p, || ());
        for (path, text) in edits {
            put(&p.root.join(path), text.as_bytes());
        }
        program(&p, || ());
        for (path, _) in edits {
            p.ok("write", &[path, "C"]);
        }
        p.ok("remove", &["large"]);
        crate::disk::trouble::LIMIT.set(Some(limit));
        p.commit();
        crate::disk::trouble::LIMIT.set(None);
        let note = p.host.printed().join("\n");
        let e = taken_back(&p).unwrap_err();
        assert!(note.contains("undo cannot take them back") && e.contains("200 MB"), "{note}\n{e}");
        assert_eq!((p.disk("old"), copies(&p, more)), ("1".into(), 0));
        (p, note, e)
    };
    let large = "x".repeat(100);
    let (mut p, note, e) = limited(20, &[("p", "by hand")], &large);
    for text in [&note, &e] {
        assert_eq!(kept(&p, text).as_deref(), Some("by hand"), "{text}");
    }
    assert!(!note.contains("no copy"), "{note}");
    saves(&mut p, 19);
    assert_eq!(copies(&p, "by hand"), 1);
    saves(&mut p, 1);
    assert_eq!(copies(&p, "by hand"), 0);

    // One fits and the other does not, at the limit and one over it.
    let (p, note, _) = limited(20, &[("a", &"y".repeat(20)), ("b", "z")], &large);
    assert_eq!((copies(&p, &"y".repeat(20)), copies(&p, "z")), (1, 0));
    assert!(note.contains("there is no copy of what somebody else wrote into b"), "{note}");
    let (p, note, e) = limited(20, &[("\u{e4}", &"y".repeat(21))], &large);
    assert_eq!((copies(&p, &"y".repeat(21)), kept(&p, &e)), (0, None), "{e}");
    assert!(note.contains("there is no copy of what somebody else wrote into \u{e4}"), "{note}");
    let (_, note, _) = limited(20, &[], &large);
    assert!(!note.contains("somebody else"), "{note}");
}

/// A run that is there only for the copy of an edit takes no place from those that can be taken back, and goes when it was said.
#[test]
fn copies_of_edits_push_out_no_good_run() {
    let mut p = Project::new(&[("p", "0")]);
    saves(&mut p, 20);
    p.again(|_| {});
    writes_over(&p, "C");
    program(&p, || ());
    p.host.change().cut();
    put(&p.root.join("p"), b"0");
    p.again(|_| {});
    let count = |p: &Project| fs::read_dir(p.root.join(".tanda/undo")).unwrap().filter(|run| run.as_ref().unwrap().path().is_dir()).count();
    saves(&mut p, 1);
    assert_eq!((count(&p), copies(&p, "by hand")), (21, 1));
    // The first of them writes what is there already, which is no run.
    saves(&mut p, 19);
    assert_eq!((count(&p), copies(&p, "by hand")), (21, 1));
    saves(&mut p, 1);
    assert_eq!((count(&p), copies(&p, "by hand")), (20, 0));
}

/// The user may not read this file. Gives false when that has no effect, as for root.
#[cfg(unix)]
fn forbid(p: &Project, path: &str, yes: bool) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p.root.join(path), fs::Permissions::from_mode(if yes { 0o000 } else { 0o644 })).unwrap();
    fs::read(p.root.join(path)).is_err()
}

/// A whole run waits once, because it can be another program that lets go. Then it is in the way of older runs only where they have the
/// same file, and it can still be taken back when the file can be read.
#[cfg(unix)]
#[test]
fn a_run_with_a_file_that_nobody_may_read_is_in_the_way_once() {
    let project = || {
        let mut p = Project::new(&[("old", "0"), ("p", "0"), ("q", "0")]);
        for files in [&["old"][..], &["p"], &["p", "q"]] {
            for file in files {
                let text = if files.len() == 2 { "2" } else { "1" };
                p.ok("write", &[file, text]);
            }
            p.commit();
            p.again(|_| {});
        }
        p
    };
    let p = project();
    if !forbid(&p, "p", true) {
        return;
    }
    let going = || Ok(());
    for _ in 0..2 {
        // Nobody could read it.
        let e = crate::undo(&p.root, &going).0.unwrap_err().msg;
        assert!(e.contains("p cannot be read: permission denied; the old contents are here: "), "{e}");
        assert!(e.contains("; if that stays so, the next undo goes past that run") && !e.contains("free"), "{e}");
        assert_eq!((fs::read(place(&p, &e, "p")).unwrap(), p.disk("old"), p.disk("q")), (b"1".to_vec(), "1".into(), "2".into()));
    }
    taken_back(&p).unwrap_err();
    let note = taken_back(&p).unwrap().unwrap();
    assert_eq!((p.disk("old"), p.disk("q")), ("0".into(), "2".into()), "{note}");
    assert_eq!(note.matches("a run was passed over").count(), 2, "{note}");
    assert!(note.contains("p cannot be read: permission denied") && note.contains("this changed after the run: p; that was in"), "{note}");
    let all: Vec<&str> = note.split("old contents are here: ").skip(1).collect();
    let texts: Vec<String> = all.iter().map(|text| p.disk(text.split(" (").next().unwrap())).collect();
    assert_eq!(texts, ["0", "1"], "{note}");
    forbid(&p, "p", false);
    p.undo();
    assert_eq!((p.disk("p"), p.disk("q")), ("1".into(), "0".into()));
    p.undo();
    assert_eq!((p.disk("p"), undo_all(&p)), ("0".into(), 0));

    // The mark is about that file only: an edit after the run is refused each time.
    let p = project();
    forbid(&p, "p", true);
    taken_back(&p).unwrap_err();
    forbid(&p, "p", false);
    put(&p.root.join("p"), b"by hand");
    for _ in 0..3 {
        let e = taken_back(&p).unwrap_err();
        assert!(e.contains("this changed after the run: p; the old contents are here: ") && !e.contains("the next undo"), "{e}");
        assert_eq!((fs::read(place(&p, &e, "p")).unwrap(), p.disk("old")), (b"1".to_vec(), "1".into()), "{e}");
    }
}

/// The run that went aside changed p after the older one, whatever is in it now.
#[cfg(unix)]
#[test]
fn a_half_run_and_an_older_one_with_a_file_that_nobody_may_read_are_not_in_the_way() {
    let mut p = Project::new(&[("old", "0"), ("p", "0"), ("z", "0")]);
    p.ok("write", &["old", "1"]);
    p.commit();
    p.again(|_| {});
    for text in ["1", "2"] {
        p.ok("write", &["p", text]);
        p.ok("write", &["z", text]);
        p.ok("save", &[]);
    }
    // Half taken back, as when another program held p
    let runs = fs::read_dir(p.root.join(".tanda/undo")).unwrap().map(|run| run.unwrap().path());
    let run = runs.filter(|run| run.is_dir()).max().unwrap();
    let journal = fs::read_to_string(run.join("journal.json")).unwrap();
    put(&run.join("journal.json"), journal.replace("\"undoing\":false", "\"undoing\":true").as_bytes());
    if !forbid(&p, "p", true) {
        return;
    }
    let note = taken_back(&p).unwrap().unwrap();
    assert_eq!((p.disk("old"), note.matches("a run was passed over").count()), ("0".into(), 2), "{note}");
    forbid(&p, "p", false);
    p.undo();
    p.undo();
    assert_eq!((p.disk("p"), p.disk("z"), undo_all(&p)), ("0".into(), "0".into(), 0));
}

/// Another program lets go of it, so it is waited for as often as it takes.
#[test]
fn a_file_that_is_in_use_stays_in_the_way() {
    let mut p = Project::new(&[("old", "0"), ("p", "0")]);
    for file in ["old", "p"] {
        p.ok("write", &[file, "1"]);
        p.commit();
        p.again(|_| {});
    }
    // The lock and the journal are free, and only the file is not.
    for _ in 0..3 {
        disk::trouble::HELD_AT.set(Some(p.root.join("p")));
        let e = taken_back(&p).unwrap_err();
        disk::trouble::HELD_AT.set(None);
        assert!(e.contains("p cannot be read: another program is using it: run it again when it is free"), "{e}");
        assert_eq!((fs::read(place(&p, &e, "p")).unwrap(), p.disk("old")), (b"0".to_vec(), "1".into()), "{e}");
    }
    p.undo();
    assert_eq!((p.disk("p"), p.disk("old")), ("0".into(), "1".into()));
}
