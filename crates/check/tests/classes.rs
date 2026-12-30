//! Classes. What is accepted becomes a tree that the second checker takes, and what is refused says what to write.
mod common;
use common::{error, fixed, ok};

/// Every program that the cases of the command line run is also looked at here, after the classes are gone from it.
#[test]
fn what_the_cases_run_is_sound() {
    let text = include_str!("../../cli/tests/binary/cases/classes.txt").replace("\r\n", "\n");
    let mut seen = 0;
    for case in text.strip_prefix("=== ").expect("a case").split("\n=== ") {
        let (_, rest) = case.split_once('\n').expect("a program");
        let Some((source, _)) = rest.split_once("\n--- 0") else { continue };
        // Routes and services are for the host of the command line.
        if !source.contains('@') {
            ok(source);
            seen += 1;
        }
    }
    assert!(seen > 8, "{seen}");
}

#[test]
fn the_fixes_can_be_applied() {
    let base = "class A() { fn area(self) -> Int { 1 } }\n";
    for (wrong, right) in [
        ("class B(): A() { fn area(self) -> Int { 2 } }", "class B(): A() { override fn area(self) -> Int { 2 } }"),
        ("class B(): A() { override fn aera(self) -> Int { 2 } }", "class B(): A() { override fn area(self) -> Int { 2 } }"),
    ] {
        assert_eq!(fixed(&format!("{base}{wrong}")), format!("{base}{right}"));
    }
    let literal = "class P(x: Int, y: Str) { }\nlet p = P { y: \"a\", x: 1 };";
    assert_eq!(fixed(literal), "class P(x: Int, y: Str) { }\nlet p = P(1, \"a\");");
}

#[test]
fn a_program_without_classes_is_the_same() {
    // The words of classes are names everywhere else.
    ok("fn private(class: Int) -> Int { class }\nlet override = private(1);\nlet abstract = 2;\nlet super = override + abstract;\nsuper");
}

#[test]
fn one_mistake_in_an_inherited_method_is_one_message() {
    let e = error("class A() { fn f(self) -> Int { \"no\" } }\nclass B(): A() { }\nclass C(): B() { }\nC().f()");
    assert!(e.starts_with("C023") && !e.contains('^') && !e.contains('!'), "{e}");
    let e = error("class A() { fn f(self) -> Int { nothing } }\nclass B(): A() { }\nB().f()");
    assert!(e.starts_with("C010"), "{e}");
    let e = error("class A(x: Int) requires y > 0 { }\nclass B(): A(1) { }");
    assert!(e.starts_with("C010"), "{e}");
    // What looks at the conditions again after a method does not say it a second time.
    let e = error("class A(n: Int) requires n > \"x\" { fn f(mut self) { self.n += 1; } }\nclass B(): A(1) { }");
    assert!(e.starts_with("C023"), "{e}");
    let e = error("class A(x: Nope) { fn f(self) -> Int { 1 } }\nclass B(): A(1) { }");
    assert!(e.starts_with("C010"), "{e}");
}

#[test]
fn hierarchies_have_a_limit() {
    let chain = |n: usize| {
        (1..n).fold("class C0() { fn f(self) -> Int { 1 } }\n".to_string(), |s, i| format!("{s}class C{i}(): C{}() {{ }}\n", i - 1))
    };
    ok(&format!("{}C31().f()", chain(32)));
    assert!(error(&chain(40)).starts_with("C023"));
    let many: String = (0..150).map(|i| format!("fn m{i}(self) -> Int {{ {i} }}\n")).collect();
    let subs: String = (0..100).map(|i| format!("class S{i}(): Big() {{ }}\n")).collect();
    assert!(error(&format!("class Big() {{ {many} }}\n{subs}")).starts_with("C023"));
}
