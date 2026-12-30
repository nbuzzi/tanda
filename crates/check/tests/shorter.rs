//! Shorter ways to write: `??`, arguments with names, fields with a value, other names for types, conditions after `let`.
mod common;
use common::{error, errors, fixed, ok, value};

#[track_caller]
fn is(source: &str, want: &str) {
    assert_eq!(value(source), want, "{source}");
}

#[track_caller]
fn no(source: &str, all: &[&str]) {
    let said = error(source);
    for part in all {
        assert!(said.contains(part), "{said:?} lacks {part:?}\n{source}");
    }
}

#[test]
fn a_value_or_another() {
    is("let x: Int? = None; x ?? 3", "3");
    is("let x = Some(2); x ?? fail(\"not this one\")", "2");
    is("let x: Result<Int, Str> = Err(\"a\"); x ?? 5", "5");
    is("let x: Int? = None; let y = Some(1); x ?? y", "Some(1)");
    is("let x: Int? = None; let y: Int? = None; x ?? y ?? 4", "4");
    is("let xs: [Int] = []; xs.first() ?? 0 + 1", "1");
    is("fn f(x: Int?) -> Int { let n = x ?? return -1; n * 2 }\nf(Some(4)) + f(None)", "7");
    is("let mut n = 0; for x in [Some(1), None, Some(3)] { n += x ?? continue; } n", "4");
    is("let x: Int?? = Some(None); x ?? Some(1)", "None");
    is("let x: Float? = None; x ?? 1", "1.0");
    is("let r: [Str]? = None; r ?? []", "[]");
    no("let x = 1; x ?? 2", &["C023", "Int always has a value"]);
    no("let x: Int? = None; x ?? \"a\"", &["C023", "expected Int, found Str"]);
}

const AREA: &str = "fn area(w: Int, h: Int = 2, unit: Str = \"m\") -> Str { f\"{w}x{h}{unit}\" }\n";

#[test]
fn arguments_with_names() {
    is(&format!("{AREA}area(3, unit: \"cm\")"), "\"3x2cm\"");
    is(&format!("{AREA}area(h: 5, w: 1)"), "\"1x5m\"");
    is(&format!("{AREA}area(1, h = 5)"), "\"1x5m\"");
    is(&format!("{AREA}3.area(unit: \"k\")"), "\"3x2k\"");
    is("fn put(xs: [Int], x: Int, at: Int = 0) -> [Int] { xs[..at] + [x] + xs[at..] }\nput([1, 2], at: 1, x: 9)", "[1, 9, 2]");
    is("fn both<A, B>(a: A, b: B) -> (A, B) { (a, b) }\nboth(b: 1, a: \"x\")", "(\"x\", 1)");
    // In the order in which they are written
    is("fn d(a: Int, b: Int) -> Int { a - b }\nlet mut xs = [1, 5]; d(b: xs.pop() ?? 0, a: xs.pop() ?? 0)", "-4");
    is("struct C { n: Int fn add(mut self, a: Int, b: Int = 1) -> Int { self.n += a * 10 + b; self.n } }\nlet mut c = C { n: 0 }; c.add(b: 2, a: 1) + c.n", "24");
    no(&format!("{AREA}area(1, size: 3)"), &["C022", "area has no parameter \"size\"", "w, h, unit"]);
    no("len(x: 3)", &["C0"]);
    no("[1].map(f: |x| x)", &["C022"]);
    no("print(x: 3)", &["C022"]);
    no("let f = |x: Int| x; f(x: 3)", &["C022"]);
}

#[test]
fn a_field_with_a_value() {
    const P: &str = "struct P { x: Int, y: Int = 3, tags: [Str] = [], of: Int? = None }\n";
    ok(&format!("{P}P {{ x: 1 }}"));
    is(&format!("{P}let p: P = {{x: 1, y: 2}}; p.y + (P {{ x: 1 }}).y"), "5");
    is(&format!("{P}let p = \"{{\\\"x\\\": 7}}\".json::<P>(); (p.x, p.y, p.tags, p.of)"), "(7, 3, [], None)");
    is(&format!("{P}let p = P {{ x: 1, y: 9 }}; (P {{ x: 2, ..p }}).y"), "9");
    is("struct B<T> { items: [T] = [], n: Int = 0 }\nlet b: B<Str> = B {}; b.items.len() + b.n", "0");
    no("struct P { x: Int = \"a\" }\n1", &["C023", "expected Int, found Str"]);
    no("struct P { x: Int, y: Int = 1 }\nP { y: 1 }", &["C023", "P needs x: Int"]);
    no("struct P { x: Int = \"a\".len() }\n1", &["C023", "a literal"]);
}

#[test]
fn another_name_for_a_type() {
    is("type V = (Int, Int);\nfn add(a: V, b: V) -> V { (a.0 + b.0, a.1 + b.1) }\nadd((1, 2), (3, 4))", "(4, 6)");
    is("type Rows<T> = [T];\nfn n<T>(r: Rows<T>) -> Int { r.len() }\nlet r: Rows<Str> = [\"a\"]; n(r) + n([1, 2])", "3");
    is("type Page<T> = {items: [T], n: Int};\nlet p: Page<Int> = {items: [1], n: 1}; p.items", "[1]");
    is("struct P { x: Int fn new() -> P => P { x: 3 } }\ntype Q = P;\nlet q: Q = Q { x: 1 }; q.x + Q::new().x", "4");
    is("type Id = Int;\nlet m: {Id: Str} = {1: \"a\"}; m[1]", "\"a\"");
    no("type A = [B];\ntype B = (Int, A);\n1", &["C023", "contains itself"]);
    no("type A = Nope;\n1", &["C010", "no type \"Nope\""]);
    no("type Rows<T> = [T];\nlet r: Rows<Int, Int> = []; r", &["C022", "Rows takes 1 type, found 2"]);
    assert!(!errors("type Int = Str;\n1").is_empty());
    assert!(!errors("type A = Int;\nstruct A { x: Int }\n1").is_empty());
}

#[test]
fn conditions_after_a_pattern() {
    is("let x = Some(3); if let Some(a) = x && a > 2 { a } else { 0 }", "3");
    is("let x = Some(1); if let Some(a) = x && a > 2 { a } else { 0 }", "0");
    is("let mut s = [3, 0, 5]; let mut n = 0; while let Some(x) = s.pop() && x > 0 { n += x; } n", "5");
    is("if let Some(a) = Some(1) && let Some(b) = Some(a + 1) && b > 1 { a + b } else { 0 }", "3");
    is("let ok = false; if ok && let Some(b) = Some(2) { b } else { 9 }", "9");
    is("if let Some(x) = Some(1) && let Some(x) = Some(x + 1) { x } else { 0 }", "2");
    is("let mut xs = [1, 2]; let mut n = 0; while xs.len() > 0 && let Some(x) = xs.pop() { n += x; } n", "3");
    is("let x: Int? = None; if true && let None = x { 1 } else { 2 }", "1");
    is("fn f(a: Int?, b: Int?) -> Int { if let Some(x) = a && let Some(y) = b { return x + y; } 0 }\nf(Some(1), Some(2)) + f(None, Some(1))", "3");
}

#[test]
fn a_case_without_its_enum() {
    const C: &str = "enum C { Off, On(Int) }\nfn f(c: C) -> Int { match c { Off => 0, On(n) => n } }\n";
    is(&format!("{C}f(Off) + f(On(4)) + f(C.On(2)) + f(C::Off)"), "6");
    is(&format!("{C}let c: C = On(1); c == On(1)"), "true");
    is(&format!("{C}[On(1), Off].map(f).sum()"), "1");
    // The type that is asked for says which one.
    is("enum A { Left, Up }\nenum B { Up, Down }\nfn f(b: B) -> Int { match b { B::Up => 1, _ => 2 } }\nf(Up)", "1");
    no("enum A { Up }\nenum B { Up }\nlet x = Up; x", &["C010"]);
    // A name of the program comes first.
    is("enum A { Up }\nconst Up = 3;\nUp + 1", "4");
}

#[test]
fn the_rest() {
    is("let xs = [1, 2]; [..xs, 3, ..xs.map(x => x * 2)]", "[1, 2, 3, 2, 4]");
    is("let f = (a: Int, b: Int) => a * b; f(2, 3)", "6");
    is("fn double(x: Int) -> Int => x * 2;\ndouble(4)", "8");
    is("struct R { w: Int fn twice(self) -> Int => self.w * 2; fn name(self) -> Str => \"r\" }\n(R { w: 2 }).twice()", "4");
    ok("print(1, \"a\", [2]); print(); print(None ?? 2)");
}

#[test]
fn fixes() {
    assert_eq!(
        fixed("fn hi(name: Str, times: Int = 2) -> Str { name.repeat(times) }\nhi(\"a\", time: 3)").lines().last(),
        Some("hi(\"a\", times: 3)")
    );
}
