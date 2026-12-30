//! Type parameters: what is accepted has to be sound and to run, and what is refused is said where it was written.
mod common;
use common::{error, errors, fixed, gives, ok, value};

const DATA: &str = "struct Page<T> { items: [T], total: Int }\nenum Found<T> { One(T), Many([T]), Nothing }\n";

#[track_caller]
fn is(source: &str, want: &str) {
    assert_eq!(value(&format!("{DATA}{source}")), want, "{source}");
}

#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let e = error(source);
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

#[test]
fn types_are_found() {
    is("fn id<T>(x: T) -> T { x } (id(1), id(\"a\"), id([1.5]))", "(1, \"a\", [1.5])");
    is("fn swap<A, B>(p: (A, B)) -> (B, A) { (p.1, p.0) } swap((1, \"a\")).0", "\"a\"");
    is("fn first<T>(xs: [T]) -> Option<T> { xs.get(0) } first([]).is_none()", "true");
    // Lambdas come last, so the other arguments say what they get.
    is("fn twice<T>(f: fn(T) -> T, x: T) -> T { f(f(x)) } twice(|n| n * n, 3)", "81");
    is("fn apply<A, B>(x: A, f: fn(A) -> B) -> B { f(x) } apply(\"abc\", |s| s.len())", "3");
    is("fn len<T>(xs: [T]) -> Int { xs.len() } len(0..5)", "5");
    // As a method, and as a value
    is("fn end<T>(xs: [T]) -> T { xs[-1] } [1, 2].end() + [[3], [4]].map(end).sum()", "9");
}

#[test]
fn types_are_written() {
    is("fn none<T>() -> Option<T> { None } none::<Int>().is_none()", "true");
    is(
        "fn load<T: Data>(s: Str) -> T { s.json::<T>() } load::<Page<Str>>(\"{\\\"items\\\": [\\\"q\\\"], \\\"total\\\": 1}\").items[0]",
        "\"q\"",
    );
    is(
        "fn load<T: Data>(s: Str) -> T { s.json::<T>() } let p: Page<Float> = load(\"{\\\"items\\\": [1], \\\"total\\\": 1}\"); p.items[0]",
        "1.0",
    );
    is("let p: Page<Int> = Page { items: [], total: 0 }; p.items.len()", "0");
    has("fn f<T: Data>(s: Str) -> [T] { s.json::<[T]>() }\nlet x = f(\"[]\"); x.len()", &["C024", "the type T of f", "f::<Int>(...)"]);
    has("fn f<T>(x: T) -> T { x }\nf::<Int, Str>(1)", &["C022", "f takes 1 type (T), found 2"]);
    has("fn f(x: Int) -> Int { x }\nf::<Int>(1)", &["C022", "f takes no types"]);
    has("struct P<T> { a: T }\nfn f(p: P) -> Int { 1 }\nf(P { a: 1 })", &["C022", "P takes 1 type, found 0", "P<T>"]);
}

#[test]
fn structs_and_enums() {
    is("let p = Page { items: [1, 2], total: 2 }; Page { total: 5, ..p }.total", "5");
    is("match Found::Many([1, 2]) { Found::One(n) => n, Found::Many(ns) => ns.sum(), Found::Nothing => 0 }", "3");
    is("fn f(e: Found<Int>) -> Int { match e { Found::One(n) => n, _ => 0 } } f(Found::Nothing) + f(Found::One(4))", "4");
    is("let xs: [Found<Str>] = [Found::Nothing, Found::One(\"a\")]; xs.len()", "2");
    is("Page { items: [Page { items: [1], total: 1 }], total: 1 }.items[0].items[0]", "1");
    is("fn wrap<T>(x: T) -> Page<Found<T>> { Page { items: [Found::One(x)], total: 1 } } wrap(\"z\") == wrap(\"z\")", "true");
    is("let Page { items, .. } = Page { items: [7], total: 1 }; items[0]", "7");
    is("let p: Page<Int> = {total: 1, items: [3]}; p.items[0]", "3");
    assert_eq!(gives(&format!("{DATA}Page {{ items: [Found::One(1)], total: 1 }}")), "Page<Found<Int>>");
    has(&format!("{DATA}let p: Page<Int> = Page {{ items: [\"a\"], total: 1 }}; p"), &["C023", "expected Page<Int>, found Page<Str>"]);
    has(&format!("{DATA}match Found::One(1) {{ Found::One(n) => n, Found::Nothing => 0 }}"), &["C040", "Found::Many"]);
    has("struct Node<T> { v: T, next: Option<Node<T>> }\n1", &["C023", "contains itself"]);
    has("struct A<T, T> { v: T }\n1", &["C011", "T is there twice"]);
    has("struct R { a: Int }\nfn f<R>(x: R) -> R { x }\nf(1)", &["C011", "R is a type already"]);
}

/// The body is checked once, and an error in it is said there, whatever the calls are.
#[test]
fn a_type_parameter_fits_only_itself() {
    has("fn f<T>(x: T) -> Int { x }\nf(1)", &["C023", "expected Int, found T"]);
    has("fn f<T>(x: T) -> T { 1 }\nf(1)", &["C023", "expected T, found Int"]);
    has("fn f<A, B>(a: A, b: B) -> A { b }\nf(1, 1)", &["C023", "expected A, found B"]);
    has("fn f<T>(x: T) -> Int { x.len() }\nf(\"a\")", &["C021", "T has no method \"len\"", "T can be any type"]);
    has("fn f<T>(x: T) -> Int { x.size }\nf({size: 1})", &["C020", "T has no field"]);
    // Also when nobody calls it
    has("fn f<T>(x: T) -> Int { x }\n1", &["C023"]);
    has("fn f<T>(a: T, b: T) -> T { a }\nf(1, \"a\")", &["C023", "expected Int, found Str"]);
}

#[test]
fn bounds() {
    for (wrong, right) in [
        ("fn f<T>(xs: [T]) -> [T] { xs.sort() }\nf([1])", "fn f<T: Ordered>("),
        ("fn f<T>(a: T, b: T) -> Bool { a < b }\nf(1, 2)", "fn f<T: Ordered>("),
        ("fn f<T: Data>(a: T, b: T) -> Bool { a < b }\nf(1, 2)", "fn f<T: Ordered + Data>("),
        ("fn f<T>(a: T) -> T { a + a }\nf(1)", "fn f<T: Number>("),
        ("fn f<T>(a: T) -> T { let mut b = a; b += a; b }\nf(1)", "fn f<T: Number>("),
        ("fn f<T>(xs: [T]) -> T { xs.sum() }\nf([1])", "fn f<T: Number>("),
        ("fn f<K, V>(k: K, v: V) -> {K: V} { {(k): v} }\nf(1, 2)", "fn f<K: Key, V>("),
        ("fn f<T>(x: T) -> Str { x.to_json() }\nf(1)", "fn f<T: Data>("),
        ("fn f<T>(x: T) -> Json { {v: x} }\nf(1)", "fn f<T: Data>("),
        ("fn f<T>(xs: [T]) -> Str { xs.csv() }\nf([{a: 1}])", "fn f<T: Row>("),
        ("fn g<T: Ordered>(x: T) -> T { x }\nfn f<T>(x: T) -> T { g(x) }\nf(1)", "fn f<T: Ordered>("),
        ("struct M<K: Key> { m: {K: Int} }\nfn f<K>(m: M<K>) -> Int { m.m.len() }\nf(M { m: {1: 1} })", "fn f<K: Key>("),
    ] {
        let now = fixed(wrong);
        assert!(now.contains(right), "{now}");
    }
    has("fn f<T: Ordered>(x: T) -> T { x }\nf({a: 1})", &["C023", "{a: Int} is not Ordered, which f asks of T"]);
    has("fn f<T: Row>(x: T) -> T { x }\nf(1)", &["C023", "Int is not Row"]);
    has("fn f<T: Odered>(x: T) -> T { x }\nf(1)", &["C010", "no bound \"Odered\"", "fix: Ordered"]);
    // A bound also fills in a type that an empty list leaves open.
    is("fn top<T: Ordered>(xs: [T]) -> Option<T> { let mut b = None; for x in xs { b = match b { Some(y) if y > x => Some(y), _ => Some(x) }; } b } top([]).is_none()", "true");
}

#[test]
fn numbers() {
    let add = "fn add<T: Number>(a: T, b: T) -> T { let mut s = a; s += b; -s * 2 - 1 }\n";
    is(&format!("{add}add(1, 2)"), "-7");
    is(&format!("{add}add(1.5, 2)"), "-8.0");
    is("fn mean<T: Number>(xs: [T]) -> Float { xs.sum().float() / xs.len().float() } (mean([1, 2]), mean([1.5, 2.5]))", "(1.5, 2.0)");
    is("fn f<T: Number>(x: T) -> Float { x } (f(1), f(2.5))", "(1.0, 2.5)");
    is("fn zeros<T: Number>(x: T) -> [T] { [0, 0, x] } zeros(1.5)", "[0.0, 0.0, 1.5]");
    has("fn f<T: Number>(a: T, n: Int) -> T { a * n }\nf(3.0, 2)", &["C023", "* does not work on T and Int"]);
    is("fn f<T: Number>(a: T) -> Str { f\"{a:>6.2}\" } f(3.0)", "\"  3.00\"");
}

/// Every value can be compared and shown, but functions cannot. That is found where the function is used.
#[test]
fn functions_as_types() {
    let same = "fn same<T>(a: T, b: T) -> Bool { a == b }\n";
    has(&format!("{same}same(|x: Int| x, |x: Int| x)"), &["C023", "same cannot take fn(Int) -> Int for T: it compares it"]);
    has(
        "fn show<T>(a: T) -> Str { f\"{a}\" }\nfn outer<T>(a: T) -> Str { show([a]) }\nouter(|x: Int| x)",
        &["C023", "it shows it as text"],
    );
    is("fn hold<T>(a: T) -> [T] { [a] } (hold(|x: Int| x + 1)[0])(1)", "2");
}

#[test]
fn uses_become_functions() {
    let p = ok("fn id<T>(x: T) -> T { x }\nfn two(x: Int) -> Int { id(id(x)) + 1 }\n(two(1), id(\"a\"), id(2), id(\"b\"))");
    let names: Vec<&str> = p.funcs.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["two", "id<Str>", "id<Int>"]);
    assert_eq!(p.generics.len(), 1);
    // Calls of each other, with the same types
    is("fn even<T>(xs: [T]) -> Bool { xs.is_empty() || odd(xs.skip(1)) } fn odd<T>(xs: [T]) -> Bool { !xs.is_empty() && even(xs.skip(1)) } even([1, 2])", "true");
    has(
        "fn f<T>(x: T, n: Int) -> Int { if n == 0 { 0 } else { f([x], n - 1) } }\nf(1, 3)",
        &["C023", "f would need a new function for each call without end"],
    );
    has("fn f<T>(x: T, n: Int) -> Int { if n == 0 { 0 } else { f((x, x), n - 1) } }\nf(1, 3)", &["C023", "without end"]);
}

#[test]
fn contracts_defaults_and_effects() {
    is("fn pick<T: Ordered>(a: T, b: T) -> T requires a != b ensures result >= a { if a > b { a } else { b } } pick(1, 2)", "2");
    is("fn f<T>(x: T, rest: [T] = [], how: Found<T> = Found::Nothing) -> Int { rest.len() + match how { Found::Nothing => 1, _ => 2 } } f(1)", "1");
    has("fn save<T: Data>(x: T) { write(\"a.json\", x.to_json()); }\nsave(1)", &["C060", "needs write(\"a.json\")"]);
    has("@get(\"/a\")\nfn f<T>(x: T) -> T { x }\n1", &["C023", "@get f"]);
    // One mistake gives one message.
    assert_eq!(errors("fn f<T>(x: Tt) -> T { x }\nf(1)").len(), 1);
}

/// A type with fields of its own type parameter holds that type twice, as an argument and as a field. Counted by its arguments alone, it
/// grew by one part a call while all other work doubled, and the check never ended.
#[test]
fn a_type_that_holds_itself_twice_is_refused_in_time() {
    for made in [
        "struct W<T> { v: T }\nfn g<T>(x: T) -> W<T> { W { v: x } }",
        "class W<T>(v: T) { }\nfn g<T>(x: T) -> W<T> { W(x) }",
        "enum W<T> { A(T), B }\nfn g<T>(x: T) -> W<T> { W::A(x) }",
    ] {
        has(
            &format!("{made}\nfn f<X>(x: X, n: Int) -> Int {{ if n == 0 {{ 0 }} else {{ f(g(x), n - 1) }} }}\nf(1, 3)"),
            &["C023", "without end"],
        );
    }
}

/// Nothing grows here, but each struct holds the next one twice: a generic function made a copy that walked all of the 2^20 parts, again and again.
#[test]
fn a_type_with_too_many_parts_is_refused_in_time() {
    let structs: String = (0..20).map(|i| format!("struct A{i} {{ x: A{}, y: A{} }}\n", i + 1, i + 1)).collect();
    let used = "struct A20 { v: Int }\nfn id<T>(x: T) -> T { x }\nfn f(a: A0) -> A0 { id(a) }\n1";
    has(&(structs + used), &["C023", "id takes a type with too many parts"]);
}
