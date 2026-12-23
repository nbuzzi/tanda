//! What the machine does with the tree. The point is the lowering: places, captures, conversions and order.
mod common;
use common::value;

#[test]
fn conversions() {
    for (source, out) in [
        ("1 + 2.5", "3.5"),
        ("let x: [Float] = [1, 2]; x", "[1.0, 2.0]"),
        ("let x: [Int] = 1..=3; x", "[1, 2, 3]"),
        ("(0..2) + [7]", "[0, 1, 7]"),
        ("(0..5)[1..3]", "[1, 2]"),
        ("(0..5)[-1]", "4"),
        ("\"abcd\"[1..]", "\"bcd\""),
        ("[1, 2, 3][..2]", "[1, 2]"),
        ("max(1, 2.5)", "2.5"),
        ("let j: Json = {a: 1, b: [1, \"x\", 2.5], c: None}; j", r#"{"a": 1, "b": [1, "x", 2.5], "c": null}"#),
        ("\"{\\\"a\\\": 5}\".json().a == 5", "true"),
        ("\"{\\\"a\\\": \\\"5\\\"}\".json().a == 5", "false"),
        ("{\"a\": 1, \"b\": \"x\", \"c\": [1, None]}.to_json()", r#""{\"a\":1,\"b\":\"x\",\"c\":[1,null]}""#),
        ("let mut j = \"{}\".json(); j.a = 1; j[\"b\"] = [1, \"x\"]; j.set(\"c\", 2.5); j.b[0] = true; j.b[0] == true && j.b == [true, \"x\"]", "true"),
        ("4.sqrt()", "2.0"),
        ("[1, 2].map(|x| x / 2)", "[0, 1]"),
        ("let xs: [Float] = [1, 2].map(|x| x); xs", "[1.0, 2.0]"),
    ] {
        assert_eq!(value(source), out, "{source}");
    }
}

#[test]
fn records() {
    let p = "struct P { x: Int, y: Int }\n";
    for (source, out) in [
        ("fn f(p: P) -> Int { p.x * 10 + p.y }\nlet r = {y: 2, x: 1};\n[f(r), f({y: 4, x: 3})]", "[12, 34]"),
        ("fn f(p: {y: Int, x: Int}) -> Int { p.x * 10 + p.y }\nf(P { x: 1, y: 2 })", "12"),
        ("let ps = [P { x: 1, y: 2 }, {y: 3, x: 4}];\nps.map(|p| p.x)", "[1, 4]"),
        ("P { x: 1, y: 2 } == {y: 2, x: 1}", "true"),
        ("let p = P { x: 1, y: 2 };\nP { y: 9, ..p }.y + p.y", "11"),
        ("let r = {y: 1, x: 2};\nmatch r { P { x: 2, y } => y, _ => 0 }", "1"),
        ("let mut ps = [P { x: 1, y: 2 }];\nlet old = ps;\nps[0].x += 5;\n(ps[0].x, old[0].x)", "(6, 1)"),
        ("let mut n = 0;\nlet p = P { y: { n += 1; n }, x: { n += 1; n } };\n(p.x, p.y)", "(2, 1)"),
    ] {
        assert_eq!(value(&format!("{p}{source}")), out, "{source}");
    }
}

#[test]
fn captures() {
    for (source, out) in [
        ("fn f(a: Int, b: Int) -> [Int] { let c = 3; [1].map(|x| { let y = x + b; [2].map(|z| z * 1000 + y * 100 + c * 10 + a).sum() }) }\nf(1, 2)", "[2331]"),
        ("let mut n = 1; let f = |x| x + n; n = 100; f(1)", "2"),
        ("let fs = [1, 2, 3].map(|n| |x: Int| x * n); fs.map(|f| f(10))", "[10, 20, 30]"),
        ("let add = |a| |b| a + b; add(1)(2)", "3"),
        ("let k = 2; [(1, 2), (3, 4)].map(|(a, b)| { let c = a * k; c + b })", "[4, 10]"),
        ("let f = |p| { let (a, b) = p; a - b }; f((5, 3))", "2"),
        ("let f = |x| { let k = x.len(); [1].map(|y| y + k) }; f(\"abc\")", "[4]"),
    ] {
        assert_eq!(value(source), out, "{source}");
    }
}

#[test]
fn control() {
    for (source, out) in [
        ("fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }\nfib(15)", "610"),
        ("fn f(xs: [Int]) -> Option<Int> { let x = xs.first()?; Some(x + 1) }\n[f([1]), f([])]", "[Some(2), None]"),
        ("fn f(x: Result<Int, Str>) -> Result<Int, Str> { Ok(x? + 1) }\n[f(Ok(1)), f(Err(\"no\"))]", "[Ok(2), Err(\"no\")]"),
        ("[].first().map(|x| x + 1)?", "R008"),
        ("try { [1].get(5)? }", "Err("),
        ("try { \"x\".int() }.is_err()", "true"),
        ("let mut out = []; for i in 0..10 { if i % 2 == 0 { continue; } if i > 6 { break; } out.push(i); } out", "[1, 3, 5]"),
        ("let mut m = {:}; for w in \"a b a\".words() { m[w] = m.get(w).or(0) + 1; } m", r#"{"a": 2, "b": 1}"#),
        ("let mut m = {\"a\": [1]}; m[\"a\"].push(2); m[\"a\"][0] = 7; m[\"a\"] += [3]; m", r#"{"a": [7, 2, 3]}"#),
        ("let mut m = {\"a\": []}; m[\"a\"] += 0..2; m", r#"{"a": [0, 1]}"#),
        ("let mut m = {:}; for w in [\"a\", \"a\"] { if !m.has(w) { m[w] = 0; } m[w] += 1; } m", r#"{"a": 2}"#),
        ("let mut m = {:}; try { m[\"a\"] += 1; }.is_err()", "true"),
        ("let mut a = 1; let mut b = 2; (a, b) = (b, a); (a, b)", "(2, 1)"),
        ("enum S { C(Float), B(Float, Float), E }\n[S::C(2), S::B(2, 3), S::E].map(|s| match s { C(r) if r > 5 => 0, S::C(r) => r * r, S::B(a, b) => a * b, S::E => 1 })", "[4.0, 6.0, 1.0]"),
        ("match (5, true) { (..=0, _) => 1, (1.., true) => 2, (1.., false) => 3 }", "2"),
        ("if exists(\"a\") { return \"early\"; }\n\"late\"", "\"early\""),
        // The result may stand before declarations.
        ("f(2) + A\nconst A = 1\nfn f(x: Int) -> Int { x * 2 }", "5"),
        ("(f(2));\nfn f(x: Int) -> Int { x * 2 }", "()"),
        ("fn main() -> Str { \"done\" }", "\"done\""),
        ("let f = |x| if x > 1 { return \"big\"; } else { \"small\" }; [f(1), f(2)]", "[\"small\", \"big\"]"),
        ("const LIMIT = 5\nmatch 5 { LIMIT => \"yes\", _ => \"no\" }", "\"yes\""),
        ("let mut xs = [3, 1]; xs.pop(); xs.insert(0, 9); let y = xs.remove(1); (xs, y)", "([9], 3)"),
        ("fn f(x: Int) -> Int requires x > 0 ensures result > x { x + 1 }\nf(1)", "2"),
        ("fn f(x: Int) -> Int requires x > 0 { x + 1 }\nf(0)", "R006"),
        // What never gives a value still has to run.
        ("fail(\"no\").name", "R008"),
        ("let x = fail(\"no\").len(); 1", "R008"),
        ("fail(\"no\")[0] + 1", "R008"),
        ("fn f(x: Int) -> Int ensures result > x { x }\nf(0)", "R007"),
    ] {
        let got = value(source);
        let same = got == out || out.starts_with('R') && got.starts_with(out) || out.ends_with('(') && got.starts_with(out);
        assert!(same, "{got} and not {out}\n{source}");
    }
}

#[test]
fn data_of_a_table() {
    for (source, out) in [
        ("read(\"x\").csv::<{a: Int, b: Str}>()", "[ { a: 1, b: \"2\" }]"),
        ("read(\"x\").csv()[0][\"b\"]", "\"2\""),
        ("struct R { b: Int }\nlet rows: [R] = read(\"x\").csv();\nrows.map(|r| r.b).sum()", "2"),
        ("struct R { a: Int, c: Option<Int> }\nlet x = \"{\\\"a\\\": 1}\".json();\nfn f(r: R) -> Bool { r.c.is_none() }\nf(x)", "true"),
        ("[(\"a\", 1), (\"b\", 2)].to_map().iter().map(|(k, v)| f\"{k}{v}\").collect::<Vec<_>>()", "[\"a1\", \"b2\"]"),
        ("let s: String = \"abc\".chars().rev().collect(); s", "\"cba\""),
        ("[\" a \", \"b \"].map(Str::trim)", "[\"a\", \"b\"]"),
        ("[1, 2].map(str).join(\"-\")", "\"1-2\""),
        ("fn half(x: Float) -> Float { x / 2 }\n[1, 2].map(half)", "[0.5, 1.0]"),
        ("[3, 1, 2].sort_by(|x| -x)", "[3, 2, 1]"),
        ("[1, 2, 3, 4].partition(|x| x > 2)", "([3, 4], [1, 2])"),
        ("[1, 2, 3].group_by(|x| x % 2 == 0)", "{false: [1, 3], true: [2]}"),
        ("[].sum()", "0"),
    ] {
        assert_eq!(value(source), out, "{source}");
    }
}
