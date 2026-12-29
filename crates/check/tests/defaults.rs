//! Parameters that a call may leave out.
mod common;
use common::{error, gives, ok, value};
use tanda_core::hir::ExprKind;
use tanda_core::Value;

#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let e = error(source);
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

const HI: &str = "fn hi(name: Str, times: Int = 2, end: Str = \"!\") -> Str { name.repeat(times) + end }\n";

#[test]
fn what_is_left_out_has_its_value() {
    for (source, want) in [
        ("hi(\"a\")", "\"aa!\""),
        ("hi(\"a\", 3)", "\"aaa!\""),
        ("hi(\"a\", 1, \"ñ\")", "\"añ\""),
        ("\"a\".hi()", "\"aa!\""),
        ("\"a\".hi(1)", "\"a!\""),
        ("[\"a\", \"b\"].map(|x| hi(x))", "[\"aa!\", \"bb!\"]"),
        ("hi(hi(\"a\", 1))", "\"a!a!!\""),
    ] {
        assert_eq!(value(&format!("{HI}{source}")), want, "{source}");
    }
    for (source, want) in [
        ("fn f(a: Int = 1, b: Int = 2) -> Int { a * 10 + b }\n(f(), f(3), f(3, 4))", "(12, 32, 34)"),
        // Whatever a `const` may be, with the conversions of the place
        ("const N = 3;\nfn f(a: Float = 1, b: [Int] = [N, -N * 2], c: Option<Str> = None, d: Json = {a: 1}) -> Str { f\"{a} {b.len()} {c.is_none()} {d.a}\" }\nf()", "\"1.0 2 true 1\""),
        ("enum E { A, B(Int) }\nstruct R { x: Int }\nfn f(e: E = E::B(4), r: R = R { x: 5 }) -> Int { match e { E::A => 0, E::B(n) => n + r.x } }\nf()", "9"),
        ("fn f(xs: [Int] = [], m: {Str: Int} = {:}) -> Int { xs.len() + m.len() }\nf()", "0"),
        // Before the constant and the function, and with itself
        ("fn f(n: Int = N) -> Int { if n == 0 { f(1) } else { n + g() } }\nfn g(k: Int = N) -> Int { k }\nconst N = 5;\nf(0)", "6"),
        // A parameter that changes belongs to its call.
        ("fn f(xs: [Int] = [1]) -> Int { let mut ys = xs; ys.push(2); ys.len() }\nf() + f()", "4"),
        ("fn f(n: Int = 0) -> Int requires n > 0 { n }\nf()", "R006"),
    ] {
        let got = value(source);
        assert!(got == want || got.starts_with("R006") && want == "R006", "{got} and not {want}\n{source}");
    }
}

#[test]
fn a_value_that_is_left_out_is_a_constant_in_the_call() {
    let p = ok(&format!("{HI}hi(\"a\")"));
    let ExprKind::Call(0, args) = &p.main.body.kind else { panic!("{:?}", p.main.body) };
    assert!(matches!(&args[1].kind, ExprKind::Const(Value::Int(2))) && args.len() == 3);
    assert_eq!(p.funcs[0].params, 3);
}

#[test]
fn as_a_value_a_function_has_all_its_parameters() {
    let f = "fn f(a: Int, b: Int = 2) -> Int { a + b }\n";
    assert_eq!(value(&format!("{f}let g = f; g(1, 5)")), "6");
    assert_eq!(gives(&format!("{f}f")), "fn(Int, Int) -> Int");
    has(&format!("{f}let g = f; g(1)"), &["C022"]);
    assert_eq!(value(&format!("{f}[1, 2].fold(0, f)")), "3");
    has(&format!("{f}[1, 2].map(f)"), &["C0"]);
    assert_eq!(value(&format!("{f}[1, 2].map(|x| f(x))")), "[3, 4]");
}

#[test]
fn refused() {
    has(&format!("{HI}hi()"), &["C022", "hi takes 1 to 3 arguments (name: Str, times: Int = 2, end: Str = \"!\"), found 0"]);
    has(&format!("{HI}hi(\"a\", 1, \"b\", 2)"), &["C022", "found 4"]);
    has(&format!("{HI}hi(\"a\", time: 3)"), &["C022", "hi has no parameter \"time\"", "fix: times"]);
    has(&format!("{HI}hi(times: 3)"), &["C022", "hi needs name: Str"]);
    has(&format!("{HI}hi(\"a\", name: \"b\")"), &["C022", "hi gets name twice"]);
    has(&format!("{HI}hi(name: \"a\", 3)"), &["C022", "the arguments after name: need names too"]);
    has("fn f(a: Int = \"x\") { }", &["C023", "expected Int, found Str"]);
    has("fn g() -> Int { 1 }\nfn f(a: Int = g()) { }", &["C023", "the value of a parameter is a literal"]);
    has("fn g(k: Int = 3) -> Int { k }\nfn f(a: Int = g()) { }", &["C023", "literal"]);
    has("fn g(k: Int = 3) -> Int { k }\nconst A = g();", &["C023", "a const is a literal"]);
    has("fn f(a: Int, b: Int = a) { }", &["C010", "a"]);
    has("let n = 1;\nfn f(b: Int = n) { }", &["C010", "n"]);
    has("fn f(a: Int = 1 / 0) { }", &["C023", "division by zero"]);
    has("fn f(a: fn(Int) -> Int = |x| x) { }", &["C023", "literal"]);
    has("fn main(a: Int = 1) { }", &["C022", "main takes no arguments"]);
    // One mistake is one message, also when the value is used.
    has("fn f(a: Int = nope) -> Int { a }\nf() + f()", &["C010", "nope"]);
}
