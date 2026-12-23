//! Programs as they are written, through the parser and the checker.
mod common;
use common::Memory;
use tanda_core::Error;
use tanda_vm::{run, run_test, Limits};

fn compiled(source: &str) -> tanda_core::hir::Program {
    let tree = tanda_syntax::parse(source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    tanda_check::check(&tree, source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"))
}

/// The result as text, or the error with the part of the program where it happened.
fn show(source: &str) -> String {
    match run(&compiled(source), &Memory::default(), &Limits::default()) {
        Ok(value) => tanda_std::text(&value),
        Err(Error { code, msg, span }) => {
            let at = span.map_or("nowhere", |s| &source[s.start as usize..s.end as usize]);
            format!("{code} {msg} | {at}")
        }
    }
}

#[test]
fn programs_with_a_value() {
    for (source, want) in [
        ("fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } } fib(20)", "6765"),
        ("let mut n = 27; let mut steps = 0; while n != 1 { n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 }; steps += 1; } steps", "111"),
        ("let mut m: {Str: Int} = {:}; for w in \"a b a\".words() { m[w] = m.get(w).or(0) + 1; } m", r#"{"a":2,"b":1}"#),
        ("let xs = [1, 2, 3, 4]; (xs[1..], xs[..2], xs[1..=2], xs[-1], \"añb\"[1..])", r#"[[2,3,4],[1,2],[2,3],4,"ñb"]"#),
        ("[3, 1, 2].filter(|x| x > 1).map(|x| x * 10).sort()", "[20,30]"),
        ("(1..=4).fold(\"\", |acc, n| acc + f\"{n},\")", "1,2,3,4,"),
        ("let n = 10; let add = |x: Int| x + n; [1, 2].map(add).sum()", "23"),
        ("struct P { x: Int, y: Int } let mut p = P { x: 1, y: 2 }; let q = p; p.x += 5; [p, P { ..q, y: 9 }]", r#"[{"x":6,"y":2},{"x":1,"y":9}]"#),
        ("struct A { rows: [[Int]] } let mut a = A { rows: [[1], [2]] }; a.rows[1].push(7); a.rows[0][0] = 5; a.rows", "[[5],[2,7]]"),
        ("let mut j = \"{\\\"a\\\": {\\\"b\\\": 1}}\".json(); j.a.b = 2; j.a.set(\"c\", [1]); j.to_json()", r#"{"a":{"b":2,"c":[1]}}"#),
        ("fn half(n: Int) -> Option<Int> { if n % 2 == 0 { Some(n / 2) } else { None } } fn quarter(n: Int) -> Option<Int> { half(half(n)?) } (quarter(12).or(0), quarter(6).or(-1))", "[3,-1]"),
        ("match try { [1][3] } { Ok(n) => f\"{n}\", Err(e) => e }", "no item 3 in a list of 1"),
        ("let mut out: [Int] = []; for i in 0..10 { if i == 3 { continue; } if i > 5 { break; } out.push(i); } out", "[0,1,2,4,5]"),
        ("(0..1000).par_map(|x| x * x).sum()", "332833500"),
        ("enum Shape { Circle(Int), Box(Int, Int) } [Shape::Circle(2), Shape::Box(2, 3)].map(|s| match s { Shape::Circle(r) => r, Shape::Box(a, b) => a * b })", "[2,6]"),
        ("match 7 { 0 => \"zero\", 1..=6 => \"small\", n if n % 2 == 1 => f\"odd {n}\", _ => \"big\" }", "odd 7"),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

#[test]
fn errors_point_at_the_expression() {
    for (source, want) in [
        ("let a = 5; let b = 0; 1 + a / b", "R001 5 / 0: division by zero | a / b"),
        ("let xs = [1]; print(xs[4]);", "R002 no item 4 in a list of 1 | xs[4]"),
        ("let j = \"{\\\"size\\\": 1}\".json(); j.sise.int()", "R003 no field \"sise\" in {size} | j.sise"),
        ("fn f(n: Int) -> Int requires n > 0 { n } f(-1)", "R006 requires of f does not hold: left is -1, right is 0 | n > 0"),
        ("fail(\"stop\")", "R008 stop | fail(\"stop\")"),
        ("[1, 2].map(|x| 1 / (x - 2))", "R001 1 / 0: division by zero | 1 / (x - 2)"),
        ("fn f(n: Int) -> Int { f(n + 1) } f(0)", "R009 more than 1000 calls inside of each other | f(n + 1)"),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

#[test]
fn an_expression_as_deep_as_the_parser_allows() {
    let source = format!("let one = 1; {}", vec!["one"; 190].join(" + "));
    assert_eq!(show(&source), "190");
}

#[test]
fn tests_of_a_program() {
    let program = compiled("fn two() -> Int { 2 } test \"good\" { assert two() == 2 } test \"bad\" { assert two() + 1 == 2 }");
    let test = |i| run_test(&program, i, &Memory::default(), &Limits::default()).map_err(|e| e.to_string());
    assert_eq!(test(0), Ok(()));
    assert_eq!(test(1), Err("R005 assert two() + 1 == 2: left is 3, right is 2".into()));
}

/// However well the deep part is hidden: what goes through data calls itself for each level.
#[test]
fn data_is_never_deeper_than_its_limit() {
    for (source, at) in [
        ("let mut j: Json = 1; for i in 0..300 { j = [[0], j, [0], [0], [0], [0]]; } 1", "[[0], j, [0], [0], [0], [0]]"),
        ("struct S { j: Json } let mut s = S { j: 1 }; for i in 0..300 { let new: Json = [s.j]; s.j = new; } 1", "[s.j]"),
        ("struct S { j: Json } let mut s = S { j: {a: 1} }; for i in 0..300 { s.j[\"a\"] = s.j; } 1", "s.j[\"a\"]"),
        ("let mut j: Json = {:}; for i in 0..300 { let old = j; j.set(\"b\", 1); j.set(\"a\", [old]); } 1", "j.set(\"a\", [old])"),
        ("let one: Json = 1; let mut rows: [Json] = [one]; for i in 0..300 { let j: Json = rows; rows = [j]; } 1", "rows"),
    ] {
        assert_eq!(show(source), format!("R009 data nested more than 256 levels | {at}"), "{source}");
    }
    // 256 levels are fine, and the same part many times is not counted again and again.
    assert_eq!(show("let mut j: Json = 1; for i in 0..255 { j = [[0], j]; } 1"), "1");
    assert_eq!(show("let mut j: Json = 1; for i in 0..200 { j = [j, j]; } 1"), "1");
    assert_eq!(show("let mut j: Json = 1; for i in 0..255 { j = [j]; } let mut k: Json = {a: 1}; k[\"a\"] = j; 1"), "1");
}
