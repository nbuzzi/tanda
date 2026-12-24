//! `use "lib/a.tanda";`
use crate::{load, parse};
use std::collections::HashMap;
use tanda_core::ast::{Program, Stmt};
use tanda_core::Sources;

/// The first text is the program.
fn read(texts: &[(&str, &str)]) -> Result<Program, String> {
    let files: HashMap<&str, &str> = texts[1..].iter().copied().collect();
    let mut sources = Sources::new(texts[0].1);
    let found = load(&mut sources, &mut |path: &str| files.get(path).map(|t| t.to_string()));
    found.map_err(|errors| errors.iter().map(|e| sources.render(e)).collect::<Vec<_>>().join("\n"))
}
fn wrong(texts: &[(&str, &str)]) -> String {
    read(texts).expect_err("an error")
}
fn names(p: &Program) -> Vec<&str> {
    let types = p.structs.iter().map(|s| &s.name).chain(p.enums.iter().map(|e| &e.name));
    p.consts.iter().map(|c| &c.name).chain(types).chain(p.funcs.iter().map(|f| &f.name)).map(|n| n.text.as_str()).collect()
}

#[test]
fn takes_in_what_another_file_declares() {
    let lib = "const A = 1;\nstruct S { x: Int }\nenum E { One }\nfn f() { }\nneeds write(\"x\")\ntest \"t\" { }";
    let p = read(&[("", "use \"lib/a.tanda\";\nconst B = 2;\nf()"), ("lib/a.tanda", lib)]).unwrap();
    assert_eq!(names(&p), ["B", "A", "S", "E", "f"]);
    assert!(p.tests.is_empty() && p.needs.len() == 1 && p.main.tail.is_some());
    // The places of the program are those in its own text.
    assert_eq!((p.main.span.start, p.main.span.end), (0, 35));
    assert_eq!(p.consts[1].name.span.start, 36 + 6);
}

#[test]
fn paths_begin_at_the_file_that_uses_them() {
    let texts = [
        ("", "use \"./lib//a.tanda\"\nuse \"lib/deep/../a.tanda\";\npub use 'lib/a.tanda';\na()"),
        ("lib/a.tanda", "use \"deep/b.tanda\";\nfn a() { b() }"),
        ("lib/deep/b.tanda", "use \"../../c.tanda\";\nfn b() { c() }"),
        ("c.tanda", "\u{feff}fn c() { }"),
    ];
    assert_eq!(names(&read(&texts).unwrap()), ["a", "b", "c"]);
}

#[test]
fn a_file_is_there_once() {
    let texts = [
        ("", "use \"a.tanda\"; use \"b.tanda\"; use \"c.tanda\""),
        ("a.tanda", "use \"c.tanda\"; fn a() { }"),
        ("b.tanda", "use \"c.tanda\"; use \"a.tanda\"; fn b() { }"),
        ("c.tanda", "fn c() { }"),
    ];
    assert_eq!(names(&read(&texts).unwrap()), ["a", "c", "b"]);
}

#[test]
fn a_circle_is_shown() {
    let texts = [("", "use \"a.tanda\";"), ("a.tanda", "\nuse \"b.tanda\";"), ("b.tanda", "use \"a.tanda\";")];
    assert_eq!(wrong(&texts), "b.tanda: P010 1:5 files use each other in a circle: a.tanda -> b.tanda -> a.tanda");
    assert!(wrong(&[("", "use \"a.tanda\";"), ("a.tanda", "use \"a.tanda\";")]).ends_with("a.tanda -> a.tanda"));
    // A long one, and one that is long and no circle
    let chain = |last: &str| {
        let next = |i: usize| if i == 2999 { last.to_string() } else { format!("use \"{}\";", i + 1) };
        let texts: HashMap<String, String> = (0..3000).map(|i| (i.to_string(), next(i))).collect();
        let mut sources = Sources::new("use \"0\"; 1");
        let found = load(&mut sources, &mut |path: &str| texts.get(path).cloned());
        found.map(|_| ()).map_err(|e| sources.render(&e[0]))
    };
    assert_eq!(chain(""), Ok(()));
    assert_eq!(chain("use \"0\";").unwrap_err(), "2999: P010 1:5 files use each other in a circle: 0 -> 1 -> 2 -> ... -> 2999 -> 0");
}

#[test]
fn paths_that_cannot_be_used() {
    let file = ("lib/a.tanda", "fn a() { }");
    let one = |path: &str| wrong(&[("", &format!("use {path};")), file]);
    let away = "has to begin at the file that has the `use`, and stay inside of the project";
    assert_eq!(one("\"\""), "P010 1:5 the path \"\" is empty");
    assert_eq!(one("\"/lib/a.tanda\""), format!("P010 1:5 the path \"/lib/a.tanda\" {away}"));
    assert!(one("\"C:/a.tanda\"").contains(away) && one("\"https://x.org/a.tanda\"").contains(away));
    assert_eq!(one("\"lib/../../a.tanda\""), "P010 1:5 the path \"lib/../../a.tanda\" leads out of the project");
    let back = "P010 1:5 the path \"lib\\\\a.tanda\" has to be written with `/`, did you mean \"lib/a.tanda\"? fix: \"lib/a.tanda\"";
    assert_eq!(one("\"lib\\\\a.tanda\""), back);
    assert_eq!(one("r\"lib\\a.tanda\""), back);
}

#[test]
fn a_missing_file_names_the_one_that_was_meant() {
    let file = ("lib/a.tanda", "fn a() { }");
    assert_eq!(wrong(&[("", "use \"b.tanda\"; 1"), file]), "P010 1:5 there is no file \"b.tanda\"");
    assert!(wrong(&[("", "use \"lib/a\";"), file]).ends_with("did you mean \"lib/a.tanda\"? fix: \"lib/a.tanda\""));
    // Written from the project and not from the file
    let texts = [("", "use \"lib/b.tanda\";"), ("lib/b.tanda", "use \"lib/a.tanda\";"), file];
    assert_eq!(wrong(&texts), "lib/b.tanda: P010 1:5 there is no file \"lib/a.tanda\", did you mean \"a.tanda\"? fix: \"a.tanda\"");
    let texts = [("", "use \"lib/b.tanda\";"), ("lib/b.tanda", "use \"c.tanda\";")];
    assert_eq!(wrong(&texts), "lib/b.tanda: P010 1:5 there is no file \"c.tanda\" in lib");
    // Every wrong file is said at once, with what is wrong inside of the others.
    let texts = [("", "use \"x.tanda\";\nuse \"lib/a.tanda\";\nlet = 1;"), ("lib/a.tanda", "\n\nfn a( { }")];
    let all = wrong(&texts);
    assert!(all.starts_with("P010 1:5") && all.contains("\nP001 3:5") && all.contains("\nlib/a.tanda: P001 3:7"), "{all}");
}

#[test]
fn a_used_file_only_declares() {
    let one = |text: &str| wrong(&[("", "use \"a.tanda\";"), ("a.tanda", text)]);
    let msg = "a file that is used has declarations only: put this into a `fn`";
    assert_eq!(one("fn f() { }\nlet x = 1;\nx"), format!("a.tanda: P009 2:1 {msg}"));
    assert_eq!(one("fn f() { }\nf()"), format!("a.tanda: P009 2:1 {msg}"));
    assert!(one("fn f() { }\nfn main() { }").starts_with("a.tanda: P009 2:4 a file that is used has declarations only, and `fn main()`"));
    assert!(read(&[("", "use \"a.tanda\"; 1"), ("a.tanda", "fn main(x: Int) { }")]).is_ok());
    assert!(read(&[("", "use \"a.tanda\"; 1"), ("a.tanda", "")]).is_ok());
}

#[test]
fn errors_count_the_lines_of_their_file() {
    let texts = [("", "\n\nuse \"a.tanda\";"), ("a.tanda", "fn a() {\n  f(1,\n    2;\n}")];
    assert_eq!(wrong(&texts), "a.tanda: P002 3:6 expected `,` or `)`, found `;`. The `(` is from line 2 fix: )");
    // What is not closed in one file does not reach into the next one.
    let texts = [("", "use \"a.tanda\"; use \"b.tanda\";"), ("a.tanda", "fn a() { \"x }"), ("b.tanda", "fn b() { }")];
    let all = wrong(&texts);
    assert!(all.starts_with("a.tanda: P003 1:10") && all.lines().count() == 1, "{all}");
}

#[test]
fn a_function_of_another_file_goes_before_a_habit() {
    let main = "use \"a.tanda\";\n1.into()";
    let method = |lib: &str| format!("{:?}", read(&[("", main), ("a.tanda", lib)]).unwrap().main.tail).contains("into");
    assert!(method("fn into(x: Int) -> Int { x + 1 }") && !method("fn other(x: Int) -> Int { x + 1 }"));
}

#[test]
fn stands_outside_of_blocks_and_is_still_a_name() {
    let texts = [("", "fn f() { use \"a.tanda\"; }"), ("a.tanda", "")];
    assert_eq!(wrong(&texts), "P009 1:10 `use` of a file stands outside of functions and blocks");
    // Programs of before
    assert!(parse("use std::fs;\nuse std::fs::{self, File}\n1").is_ok());
    let two = parse("let use = 1;\nuse\n\"a.tanda\"").unwrap();
    assert!(matches!(&two.main.stmts[..], [Stmt::Let { .. }, Stmt::Expr(_)]) && two.main.tail.is_some());
    let e = parse("use \"a.tanda\";\n1").unwrap_err();
    assert_eq!((e.len(), e[0].code), (1, "P010"));
}

#[test]
fn loading_again_begins_anew() {
    let mut sources = Sources::new("use \"a\"; 1");
    for _ in 0..2 {
        assert!(load(&mut sources, &mut |_: &str| Some("fn a() { }".to_string())).is_ok());
        assert_eq!(sources.count(), 2);
    }
}

/// Every beginning of a program as the file that is used: the errors stay in it, and are those that it has alone.
#[test]
fn broken_files_keep_their_errors() {
    let sample = include_str!("sample.tanda");
    for end in (0..=sample.len()).filter(|i| sample.is_char_boundary(*i)).step_by(7) {
        let text = &sample[..end];
        let mut sources = Sources::new("use \"a\"; 1");
        let found = load(&mut sources, &mut |_: &str| Some(text.to_string())).err().unwrap_or_default();
        assert!(found.iter().all(|e| sources.other(e.span) == Some("a")), "{text}\n{found:?}");
        let shown: Vec<String> = found.iter().filter(|e| e.code != "P009").map(|e| sources.render(e)).collect();
        let alone: Vec<String> = parse(text).err().unwrap_or_default().iter().map(|e| format!("a: {}", e.render(text))).collect();
        assert_eq!(shown, alone, "{text}");
    }
}
