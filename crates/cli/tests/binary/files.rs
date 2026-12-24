//! Programs that use other files: `use "lib/a.tanda";`
use super::{get, good, project, put, tanda, tanda_in, Session};
use serde_json::{json, Value as Json};
use tempfile::TempDir;

const VEC: &str = "struct Vec2 { x: Float, y: Float }

fn norm(v: Vec2) -> Float
  requires v.x >= 0.0
{
  (v.x * v.x + v.y * v.y).sqrt()
}

fn at(xs: [Int], i: Int) -> Int {
  xs[i]
}

test \"norm\" { assert norm({x: 3.0, y: 4.0}) == 5.0 }
";

fn with_library() -> TempDir {
    let dir = project();
    put(dir.path(), "lib/vec.tanda", VEC);
    put(dir.path(), "app/main.tanda", "use \"../lib/vec.tanda\";\nnorm({x: 3.0, y: 4.0})\n");
    dir
}

#[test]
fn from_a_file_a_text_and_the_standard_input() {
    let dir = with_library();
    let root = dir.path();
    assert_eq!(tanda(root, &["app/main.tanda"]).out, "5.0\n");
    let code = "use \"lib/vec.tanda\";\nnorm({x: 3.0, y: 4.0})";
    assert_eq!(good(root, code), "5.0\n");
    assert_eq!(tanda_in(root, &["-"], code).out, "5.0\n");
    // The folder of the project counts, and not the one of the command.
    let (path, app) = (root.to_str().unwrap(), root.join("app"));
    assert_eq!(tanda(&app, &["--root", path, "-e", code]).out, "5.0\n");
    assert_eq!(tanda(&app, &["--root", path, "main.tanda"]).out, "5.0\n");
    let outside = tanda(&app, &["main.tanda"]);
    assert!(outside.code == 2 && outside.err.starts_with("P010 1:5 the path \"../lib/vec.tanda\" leads out"), "{}", outside.err);
    let outside = tanda(&app, &["../lib/../app/main.tanda", "--root", "../lib"]);
    assert!(outside.code == 2 && outside.err.contains("outside of the project"), "{}", outside.err);
}

/// A type with the name of a builtin one goes first in all files of the program.
#[test]
fn a_type_that_has_the_name_of_a_builtin_one() {
    let dir = project();
    let root = dir.path();
    put(root, "lib/game.tanda", "struct Input { left: Bool }\nfn turn(i: Input) -> Str { if i.left { \"left\" } else { \"right\" } }");
    let code = "use \"lib/game.tanda\";\nlet lines = input();\nlet now = Input { left: lines.read_line() == Some(\"l\") };\n(turn(now), now, lines, lines.read_line())";
    assert_eq!(tanda_in(root, &["-e", code], "l\nñ").out, "[\"left\",{\"left\":true},\"<Input>\",\"ñ\"]\n");
    let out = tanda(root, &["check", "-e", "use \"lib/game.tanda\";\nturn(input())"]);
    let wants =
        "C023 2:6 expected Input, found Input: this Input comes from a builtin, and the program has its own type Input in line 1 of lib/game.tanda\nturn(input())\n";
    assert_eq!((out.code, out.err.as_str()), (2, wants));
    // The type of the program is also what a file means that it uses.
    put(root, "lib/lines.tanda", "fn first(i: Input) -> Option<Str> {\n  i.read_line()\n}\nfn mine() -> Option<Str> { first(input()) }\n");
    assert_eq!(tanda_in(root, &["-e", "use \"lib/lines.tanda\";\nmine()"], "a\n").out, "a\n");
    let out = tanda(root, &["check", "-e", "use \"lib/lines.tanda\";\nstruct Input { x: Int }\n1"]);
    let own = "this Input is the program's own type in line 2 of the main file, and not the one of the builtins";
    let from = "this Input comes from a builtin, and the program has its own type Input in line 2 of the main file";
    assert!(out.err.starts_with(&format!("lib/lines.tanda: C021 2:5 Input has no method \"read_line\": {own}\n")), "{}", out.err);
    assert!(out.err.contains(from), "{}", out.err);
}

#[test]
fn errors_of_the_other_file() {
    let dir = with_library();
    let root = dir.path();
    let code = "use \"lib/vec.tanda\";\nat([1], 4)";
    let out = tanda(root, &["-e", code]);
    assert_eq!((out.code, out.err.as_str()), (1, "lib/vec.tanda: R002 10:3 no item 4 in a list of 1\nxs[i]\n"));
    let out: Json = serde_json::from_str(&tanda(root, &["--json", "-e", code]).out).unwrap();
    assert_eq!((&out["errors"][0]["file"], &out["errors"][0]["line"]), (&json!("lib/vec.tanda"), &json!(10)));
    let own = tanda(root, &["--json", "-e", "use \"lib/vec.tanda\";\n[1][4]"]).out;
    assert!(own.contains("\"R002\"") && !own.contains("\"file\""), "{own}");

    put(root, "lib/bad.tanda", "fn f() -> Int {\r\n  \"no\"\r\n}\r\n");
    let out = tanda(root, &["check", "-e", "use \"lib/bad.tanda\"; f()"]);
    assert_eq!((out.code, out.err.as_str()), (2, "lib/bad.tanda: C023 2:3 expected Int, found Str\n\"no\"\n"));
}

#[test]
fn tests_run_with_their_own_file() {
    let dir = with_library();
    let root = dir.path();
    assert_eq!(tanda(root, &["test", "lib/vec.tanda"]).out, "1 passed, 0 failed\n");
    put(root, "t.tanda", "use \"lib/vec.tanda\";\ntest \"mine\" { assert norm({x: -1.0, y: 0.0}) == 1.0 }");
    let out = tanda(root, &["test", "t.tanda"]);
    assert!(out.code == 1 && out.out.starts_with("FAILED mine\nlib/vec.tanda: R006 4:12 "), "{}", out.out);
    assert!(out.out.ends_with("0 passed, 1 failed\n"), "{}", out.out);
}

#[test]
fn repairs_only_the_file_that_was_named() {
    let dir = with_library();
    let root = dir.path();
    let lib = "needs write(\"out\")\nconst size = 1;\nfn save() { write(\"out/a\", f\"{siez}\"); }\n";
    put(root, "lib/io.tanda", lib);
    put(root, "p.tanda", "use \"lib/oi.tanda\";\nsave();\n");
    let out = tanda(root, &["check", "--fix", "p.tanda"]);
    assert!(out.code == 2 && out.err.contains("lib/io.tanda: C010 3:31 no name \"siez\""), "{}", out.err);
    assert_eq!(get(root, "lib/io.tanda"), lib);
    let fixed = "needs write(\"out\")\nuse \"lib/io.tanda\";\nsave();\n";
    assert_eq!(get(root, "p.tanda"), fixed);
    assert_eq!(tanda(root, &["check", "--fix", "lib/io.tanda"]).code, 0);
    assert_eq!(tanda(root, &["p.tanda"]).out, "+ out/a +1\n");
}

#[test]
fn a_file_by_two_names_is_one() {
    let dir = with_library();
    let root = dir.path();
    put(root, "lib/two.tanda", "use \"../lib/./vec.tanda\";\nfn two() -> Vec2 { {x: 1.0, y: 0.0} }");
    assert_eq!(good(root, "use \"lib/vec.tanda\"; use \"lib/two.tanda\"; norm(two())"), "1.0\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("vec.tanda", root.join("lib/same.tanda")).unwrap();
        assert_eq!(good(root, "use \"lib/vec.tanda\"; use \"lib/same.tanda\"; norm({x: 1.0, y: 0.0})"), "1.0\n");
    }
    // The program itself is in the circle too, also under another name.
    put(root, "a.tanda", "use \"b.tanda\"; fn a() { }");
    put(root, "b.tanda", "use \"./a.tanda\"; fn b() { }");
    let out = tanda(root, &["check", "a.tanda"]);
    assert!(out.err.starts_with("b.tanda: P010 1:5 files use each other in a circle: a.tanda -> b.tanda -> a.tanda"), "{}", out.err);
}

#[test]
fn the_server_only_uses_files_of_the_project() {
    let dir = with_library();
    let other = tempfile::tempdir().unwrap();
    put(other.path(), "x.tanda", "const SECRET = 1;");
    let folder = other.path().to_str().unwrap().replace('\\', "/");
    // Being allowed to read a folder does not make it a part of the project.
    let mut session = Session::start(dir.path(), &["--allow-read", other.path().to_str().unwrap()]);
    assert_eq!(session.call("tanda", json!({"code": "use \"lib/vec.tanda\";\nnorm({x: 3.0, y: 4.0})"})), ("5.0".into(), false));
    for path in ["../x.tanda".to_string(), format!("{folder}/x.tanda")] {
        let (text, failed) = session.call("tanda", json!({"code": format!("use \"{path}\"; SECRET")}));
        assert!(failed && text.starts_with("P010 1:5 the path"), "{text}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(other.path(), dir.path().join("link")).unwrap();
        let (text, failed) = session.call("tanda", json!({"code": "use \"link/x.tanda\"; SECRET"}));
        assert!(failed && text.starts_with("P010 1:5 cannot use \"link/x.tanda\": a link leads out of the project"), "{text}");
    }
    assert_eq!(session.end(), 0);
}
