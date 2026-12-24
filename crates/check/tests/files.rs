//! Programs of several files
mod common;

use tanda_core::{hir, Sources};

/// The first text is the program. The errors come as they are shown.
fn check(texts: &[(&str, &str)]) -> Result<hir::Program, String> {
    let mut sources = Sources::new(texts[0].1);
    let mut find = |path: &str| texts[1..].iter().find(|(name, _)| *name == path).map(|(_, text)| text.to_string());
    let found = tanda_syntax::load(&mut sources, &mut find).and_then(|tree| tanda_check::check_all(&tree, &sources));
    match found {
        Ok(p) => {
            common::sound(&p, sources.text());
            Ok(p)
        }
        Err(errors) => Err(errors.iter().map(|e| sources.render(e)).collect::<Vec<_>>().join("\n")),
    }
}
/// The errors of a program that uses one file `lib/a.tanda`
fn wrong(main: &str, lib: &str) -> String {
    check(&[("", &format!("use \"lib/a.tanda\";\n{main}")), ("lib/a.tanda", lib)]).expect_err("an error")
}
fn fine(main: &str, lib: &str) -> hir::Program {
    check(&[("", &format!("use \"lib/a.tanda\";\n{main}")), ("lib/a.tanda", lib)]).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn files_share_types_and_constants() {
    let texts = [
        ("", "use \"a.tanda\"; use \"b.tanda\";\nconst TWO = ONE + ONE;\nlet s: Shape = make(TWO); area(s)"),
        ("types.tanda", "enum Shape { Dot, Box(Size) }\nstruct Size { w: Int }\nconst ONE = 1;"),
        ("a.tanda", "use \"types.tanda\";\nfn make(w: Int) -> Shape\n  requires w >= ONE\n  ensures result != Shape::Dot\n{ Shape::Box({w: w}) }"),
        ("b.tanda", "use \"types.tanda\";\nfn area(s: Shape) -> Int { match s { Shape::Dot => 0, Shape::Box(x) => x.w * LIMIT } }\nconst LIMIT = ONE * 10;"),
    ];
    let p = check(&texts).unwrap();
    assert_eq!((p.main.result.to_string(), p.funcs.len(), p.funcs[0].requires.len()), ("Int".into(), 2, 1));
}

#[test]
fn a_name_of_two_files_says_both_places() {
    assert_eq!(wrong("\nfn f() { }", "\nconst f = 1;"), "C011 3:4 f is defined twice, also in line 2 of lib/a.tanda");
    assert_eq!(wrong("1", "fn f() { }\nfn f() { }"), "lib/a.tanda: C011 2:4 f is defined twice, first in line 1");
    let texts = [("", "use \"a\"; use \"b\";"), ("a", "\nfn f() { }"), ("b", "struct f { }")];
    assert_eq!(check(&texts).unwrap_err(), "b: C011 1:8 f is defined twice, first in line 2 of a");
}

#[test]
fn errors_of_a_used_file_have_its_name() {
    assert_eq!(
        wrong("f()", "\nfn f() -> Int { siez }\nconst size = 1;"),
        "lib/a.tanda: C010 2:17 no name \"siez\", did you mean \"size\"? fix: size"
    );
    let both = wrong("let x: Int = \"\";", "const A: Int = 1.5;");
    assert!(both.starts_with("C023 2:14") && both.contains("\nlib/a.tanda: C023 1:16"), "{both}");
    // Constants that need each other
    let circle = wrong("const A = B;", "const B = A;");
    assert!(circle.contains("needs its own value"), "{circle}");
    // A `main` with parameters is no program.
    assert_eq!(fine("", "fn main(x: Int) { }").main.result.to_string(), "()");
}

#[test]
fn the_program_declares_what_its_files_do() {
    let lib = "fn save(t: Str) { write(\"out/a\", t); }";
    assert_eq!(
        wrong("save(\"x\")", lib),
        "C060 1:5 lib/a.tanda uses write, and the program does not say so: add needs write(\"out/a\") fix: needs write(\"out/a\")\n"
    );
    fine("needs write(\"out\")\nsave(\"x\")", lib);
    // What nobody calls is not done.
    fine("1", lib);
    // Its own `needs` gives nothing, and its words are the repair.
    let lib = "needs write(\"out\")\nfn save(p: Str) { write(p, \"\"); }";
    assert!(wrong("save(\"x\")", lib).ends_with("add needs write(\"out\") fix: needs write(\"out\")\n"));
    assert!(wrong("1", lib).starts_with("C060 1:5 lib/a.tanda uses write"));
    fine("needs write(\"out\")\nsave(\"x\")", lib);
    fine("needs write\nsave(\"x\")", lib);
    assert_eq!(
        wrong("needs write(\"in\")\n1", lib),
        "C060 1:5 lib/a.tanda needs more: out is not in needs write(\"in\") fix: write(\"in\", \"out\")"
    );
    let all = "needs write\nfn save(p: Str) { write(p, \"\"); }";
    assert_eq!(
        wrong("needs write(\"in\")\n1", all),
        "C060 1:5 lib/a.tanda needs more: write without a limit is not in needs write(\"in\") fix: write"
    );
    // More than it declares itself
    let more = "needs write(\"a\")\nfn save() { write(\"b\", \"\"); }";
    assert!(wrong("save()", more).ends_with("needs write(\"a\", \"b\")\n"));
}

#[test]
fn needs_of_every_kind_are_compared() {
    let one = |needs: &str, declared: &str| {
        let main = format!("use \"a\";\nneeds {declared}\n1");
        check(&[("", &main), ("a", &format!("needs {needs}"))]).is_ok()
    };
    assert!(one("exec(\"git\"), net(\"x.org\"), env(\"HOME\")", "exec, net(\"X.org\", \"y.org\"), env(\"HOME\")"));
    assert!(one("write(\"out/**\")", "write(\"out\")") && !one("write(\"out/**\")", "write(\"in\")"));
    assert!(
        !one("exec(\"git\")", "exec(\"npm\")") && !one("net(\"*.x.org\")", "net(\"x.org\")") && one("net(\"*.x.org\")", "net(\"*.x.org\")")
    );
    assert!(one("net(\"x.org:8080\")", "net(\"x.org:8080\")") && !one("env(\"A\")", "env(\"B\")"));
    // Reading in the project is always there, and everything else of `read` is not.
    assert!(one("read(\"data\")", "env(\"A\")") && !one("read(\"../data\")", "env(\"A\")") && !one("read", "env(\"A\")"));
    assert!(!one("read(\"/etc\")", "env(\"A\")") && one("read(\"/etc\")", "read(\"/etc\")"));
    let e = wrong("1", "needs wirte(\"a\")");
    assert!(e.starts_with("lib/a.tanda: C010 1:7 needs has no \"wirte\""), "{e}");
}

#[test]
fn a_contract_knows_what_another_file_touches() {
    let e = wrong("fn g(x: Int)\n  requires seen()\n{ }", "fn seen() -> Bool { exists(\"a\") }");
    assert!(e.starts_with("C061 3:12 a contract may not call seen"), "{e}");
}

#[test]
fn the_library_of_a_used_file_is_declared_by_the_program() {
    let lib = "extern \"./engine\" { fn start(); }\nfn go() { start() }";
    let want = "C060 1:5 lib/a.tanda uses lib, and the program does not say so: add needs lib(\"./engine\") fix: needs lib(\"./engine\")\n";
    assert_eq!(wrong("go()", lib), want);
    // The place that counts is the `extern`, and not the call.
    assert!(wrong("start()", lib).contains("C060") && wrong("start()", lib).contains("lib(\"./engine\")"));
    let said = format!("needs lib(\"./engine\")\n{lib}");
    assert_eq!(wrong("go()", &said), want);
    let wide = format!("needs lib\n{lib}");
    assert!(wrong("extern \"./engine\" { fn stop(); }\ngo()", &wide).contains("add needs lib fix"));
    assert!(wrong("extern \"./other\" { fn stop(); }\ngo(); stop()", lib).contains("lib(\"./engine\")"));
    let whole = format!("needs lib(\"./engine{}\")\ngo()", std::env::consts::DLL_SUFFIX);
    for main in ["needs lib(\"./engine\")\ngo()", "needs lib\ngo()", &whole] {
        fine(main, lib);
    }
    // The host would refuse these, so it is said before anything runs.
    let other = if cfg!(windows) { "./engine.so" } else { "./engine.dll" };
    for name in [other, "./Engine", "engine"] {
        assert!(wrong(&format!("needs lib(\"{name}\")\ngo()"), lib).contains("C060"), "{name}");
    }
    // The program names the same library itself.
    let two = wrong("extern \"./engine\" { closing fn stop(); }\n1", "extern \"./engine\" { closing fn end(); }");
    assert!(
        two.contains("C011 2:32") && two.contains("two functions that close it") && two.contains("also in line 1 of lib/a.tanda"),
        "{two}"
    );
    let both = fine("extern \"./engine\" { fn stop(); }\ngo()", &said);
    assert_eq!(both.needs[0].scope, ["./engine"]);
}
