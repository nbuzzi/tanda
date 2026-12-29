//! A run that writes says which of the files that it read somebody else changed meanwhile.
use super::*;

/// Somebody else, with other contents of the same length, which only a look at the file itself can tell.
fn change(p: &Project, path: &str, text: &str) {
    fs::write(p.root.join(path), text).unwrap();
}

/// Commits, and gives the notes about files that somebody else changed.
#[track_caller]
fn notes(p: &Project) -> Vec<String> {
    p.commit();
    p.host.printed().into_iter().filter(|line| line.starts_with("note: changed by")).collect()
}

fn note(names: &str) -> String {
    format!("note: changed by someone else during the run, after it was read: {names}; what was written may come from the old contents")
}

#[test]
fn a_file_that_was_only_read_and_changed_is_named() {
    let p = Project::new(&[("a", "1"), ("b", "2"), ("c", "3")]);
    p.text("a");
    p.text("b");
    p.ok("edit", &["c", "3", "4"]);
    change(&p, "a", "9");
    assert_eq!(notes(&p), [note("a")]);
}

#[test]
fn a_file_that_is_gone_is_named_too() {
    let p = Project::new(&[("a", "1")]);
    p.text("a");
    fs::remove_file(p.root.join("a")).unwrap();
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), [note("a")]);
}

#[test]
fn a_file_that_the_search_showed_is_named() {
    let p = Project::new(&[("a", "find me"), ("b", "nothing")]);
    p.ok("search", &["*", "find"]);
    change(&p, "a", "find no");
    change(&p, "b", "another");
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), [note("a")]);
}

#[test]
fn many_names_are_cut() {
    let names: Vec<String> = (10..25).map(|i| format!("f{i}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "1")).collect();
    let p = Project::new(&files);
    for name in &names {
        p.text(name);
        change(&p, name, "2");
    }
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), [note(&format!("{} and 5 more", names[..10].join(", ")))]);
}

#[test]
fn a_change_between_two_reads_is_seen() {
    let p = Project::new(&[("a", "1")]);
    p.text("a");
    change(&p, "a", "2");
    p.text("a");
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), [note("a")]);
}

#[test]
fn a_change_before_a_save_and_one_after_it_are_each_said_once() {
    let p = Project::new(&[("a", "1"), ("b", "1")]);
    p.text("a");
    change(&p, "a", "2");
    p.ok("write", &["out", "x"]);
    p.ok("save", &[]);
    assert_eq!(p.host.printed(), [note("a")]);
    p.text("b");
    change(&p, "b", "2");
    p.ok("write", &["out", "y"]);
    assert_eq!(notes(&p), [note("b")]);
}

#[cfg(unix)]
#[test]
fn a_change_before_a_program_is_started_is_seen() {
    let p = Project::new(&[("a", "1")]);
    p.text("a");
    change(&p, "a", "2");
    p.run("exec", "true", &[]).unwrap();
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), [note("a")]);
}

#[test]
fn what_nobody_else_did_is_not_said() {
    // Nothing changed, and the same contents written again are no change.
    let p = Project::new(&[("a", "1"), ("b", "1")]);
    p.text("a");
    p.text("b");
    change(&p, "b", "1");
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), Vec::<String>::new());

    // A run that writes nothing
    let p = Project::new(&[("a", "1")]);
    p.text("a");
    change(&p, "a", "2");
    assert_eq!(notes(&p), Vec::<String>::new());

    // What the program writes itself, also before and after a `save`, and what a program that it started changes
    let p = Project::new(&[("a", "1"), ("b", "1")]);
    p.text("a");
    p.ok("write", &["a", "2"]);
    p.ok("save", &[]);
    p.ok("write", &["c", "3"]);
    p.ok("save", &[]);
    p.text("a");
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn what_a_started_program_changes_is_not_said() {
    let p = Project::new(&[("b", "1")]);
    p.text("b");
    p.run("exec", "sh", &["-c", "echo changed > b"]).unwrap();
    p.text("b");
    p.ok("write", &["out", "x"]);
    assert_eq!(notes(&p), Vec::<String>::new());
}

#[test]
fn accesses_are_names_and_only_when_asked_for() {
    let mut p = Project::new(&[("a", "1"), ("b", "2")]);
    p.text("a");
    assert_eq!(p.host.accesses(), Accesses::default());
    p.again(|o| o.trace = true);
    p.text("a");
    p.ok("write", &["new", "x"]);
    p.ok("write", &["b", "3"]);
    p.ok("edit", &["b", "3", "4"]);
    p.ok("env", &["TANDA_NOT_THERE"]);
    let _ = p.call("get", &["http://127.0.0.1:1/private/path?token=abc"]);
    let _ = p.call("connect", &["127.0.0.1:2"]);
    let seen = p.host.accesses();
    assert_eq!(seen.read.iter().collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(seen.env.iter().collect::<Vec<_>>(), ["TANDA_NOT_THERE"]);
    assert_eq!(seen.reached.iter().collect::<Vec<_>>(), ["127.0.0.1:1", "127.0.0.1:2"]);
}
