//! Programs that have to be accepted, and the types that come out.
mod common;
use common::{errors, gives, ok};
use tanda_core::hir::ExprKind;
use tanda_core::{Effect, Value};

const ROWS: &str = "struct Row { name: Str, size: Int }\nlet rows = [Row { name: \"a\", size: 1 }, Row { name: \"b\", size: 2 }];\n";

/// The type of an expression after `ROWS`.
fn row(expr: &str) -> String {
    gives(&format!("{ROWS}{expr}"))
}

#[test]
fn the_program_of_the_text() {
    let p = ok(r#"needs write("reports"), exec("git")

struct Row { name: Str, size: Int }

fn big(rows: [Row], min: Int) -> [Row]
  requires min >= 0
  ensures result.all(|r| r.size >= min)
{
  rows.filter(|r| r.size >= min).sort_by(|r| -r.size)
}

let rows = read("sizes.csv").csv::<Row>();
write("reports/big.json", big(rows, 1000).to_json());
f"{rows.len()} rows"
"#);
    assert_eq!(p.main.result.to_string(), "Str");
    assert_eq!(p.needs.len(), 2);
    assert_eq!((p.needs[0].effect, &p.needs[0].scope[..]), (Effect::Write, &["reports".to_string()][..]));
}

/// The items of an empty list have no type yet. What is accepted with `[1]` is accepted with `[]`.
#[test]
fn a_result_tells_what_its_operands_are() {
    for items in ["[]", "[1]"] {
        for first in [
            "match i % 3 { 0 => { }, _ => { } }",
            "match i % 3 { 0..2 => { }, _ => { } }",
            "match 7 - i * 2 { 0 | 1 => { }, _ => { } }",
            "match -i { 1 => { }, _ => { } }",
            "if let 0 = i % 3 { }",
            "match (i % 3, i % 5) { (0, 0) => { }, _ => { } }",
            "let n: Int = i % 3;",
        ] {
            for then in
                ["let v = if true { i } else { 3.5 };", "let v = [i, 3.5];", "let v: Float = i;", "let v: Json = i;", "let v = i * 0.5;"]
            {
                ok(&format!("for i in {items} {{ {first} {then} }}"));
            }
        }
    }
    for items in ["[]", "[(\"a\", \"b\")]"] {
        ok(&format!(
            "for (a, b) in {items} {{ match a + b {{ \"x\" => {{ }}, _ => {{ }} }} let v: Json = if true {{ a }} else {{ 3 }}; }}"
        ));
    }
    // A Float says nothing: one of the two may be an Int.
    ok("for i in [] { match i % 3 { 1.5 => { }, _ => { } } let v = if true { 3 } else { i }; }");
    ok("for (a, b) in [] { match a % b { 1.5 => { }, _ => { } } let v: Float = a; let w: [Int] = [b]; }");
}

#[test]
fn literals_and_conversions() {
    for (source, ty) in [
        ("1", "Int"),
        ("1.5", "Float"),
        ("1 + 2.5", "Float"),
        ("let x: Float = 1; x", "Float"),
        ("[1, 2.5]", "[Float]"),
        ("[1.5, 2]", "[Float]"),
        ("let x: [Float] = [1, 2]; x", "[Float]"),
        ("let x: [Int] = 0..3; x", "[Int]"),
        ("0..3", "Range"),
        ("(0..3).map(|x| x * 2)", "[Int]"),
        ("(0..3).len()", "Int"),
        ("[0..3, [5]]", "[[Int]]"),
        ("[1] + [2]", "[Int]"),
        ("(0..2) + [2]", "[Int]"),
        ("\"a\" + \"b\"", "Str"),
        ("-5", "Int"),
        ("!true", "Bool"),
        ("(1, \"a\")", "(Int, Str)"),
        ("{\"a\": 1}", "{Str: Int}"),
        ("{\"a\": 1, \"b\": 2.5}", "{Str: Float}"),
        ("({a: 1, b: \"x\"})", "{a: Int, b: Str}"),
        ("let j: Json = {a: 1, b: [1, \"x\", 2.5], c: None}; j", "Json"),
        ("let j: Json = [1, \"x\"]; j", "Json"),
        ("let j: Json = {}; j", "Json"),
        ("let m: {Str: Int} = {}; m", "{Str: Int}"),
        ("let x: Option<Float> = Some(1); x", "Option<Float>"),
        ("if true { 1 } else { 2.5 }", "Float"),
        ("if true { None } else { Some(1) }", "Option<Int>"),
        ("max(1, 2.5)", "Float"),
        ("min(\"a\", \"b\")", "Str"),
        ("[1, 2].sum()", "Int"),
        ("[].sum()", "Int"),
        ("[]", "[()]"),
        ("None", "Option<()>"),
        ("()", "()"),
        ("fail(\"x\")", "()"),
        // Never gets there, so it has no value.
        ("let x: Int = fail(\"x\"); x", "()"),
        ("\"abc\"[0..1]", "Str"),
        ("\"abc\"[1..]", "Str"),
        ("[1, 2, 3][..2]", "[Int]"),
        ("[1, 2, 3][1..]", "[Int]"),
        ("[1, 2, 3][-1]", "Int"),
        ("let r = 0..2; [1, 2, 3][r]", "[Int]"),
        ("(0..5)[1]", "Int"),
        ("1 < 2 && 2.5 >= 1", "Bool"),
        ("(1, \"a\") < (1, \"b\")", "Bool"),
        ("Some(1) == None", "Bool"),
        ("(0..2) == [0, 1]", "Bool"),
        ("let f = |x| x + 1; f(2)", "Int"),
        ("let f = |x: Int| -> Float { x.float() }; f(2)", "Float"),
        ("let f: fn(Int) -> Int = |x| x + 1; f(1)", "Int"),
    ] {
        assert_eq!(gives(source), ty, "{source}");
    }
}

#[test]
fn methods_and_lambdas() {
    for (expr, ty) in [
        ("rows.map(|r| r.size).sum()", "Int"),
        ("rows.map(|r| r.size.float() / 2).sum()", "Float"),
        ("rows.filter(|r| r.size > 1).len()", "Int"),
        ("rows.fold(0, |a, r| a + r.size)", "Int"),
        ("rows.fold(0.0, |a, r| a + r.size)", "Float"),
        ("let x: Float = rows.fold(0, |a, r| a + r.size); x", "Float"),
        ("let j: Json = rows.fold(0, |a, r| a + r.size); j", "Json"),
        ("rows.group_by(|r| r.name)", "{Str: [Row]}"),
        ("rows.group_by(|r| (r.name, r.size)).keys()", "[(Str, Int)]"),
        ("rows.map(|r| (r.name, r.size)).to_map()", "{Str: Int}"),
        ("rows.enumerate().map(|(i, r)| f\"{i} {r.name}\").join(\"\\n\")", "Str"),
        ("rows.enumerate().filter(|(_, r)| r.size > 0)", "[(Int, Row)]"),
        ("rows.map(|{name, size}| f\"{name}{size}\")", "[Str]"),
        ("rows.map(|Row { name, .. }| name)", "[Str]"),
        ("rows.sort_by(|r| -r.size).first()", "Option<Row>"),
        ("rows.sort_by(|r| (r.size, r.name)).map(|r| r.name)", "[Str]"),
        ("rows.find(|r| r.name == \"a\")?.size", "Int"),
        ("rows.find(|r| r.name == \"a\").map(|r| r.size).or(0)", "Int"),
        ("rows.partition(|r| r.size > 1).0", "[Row]"),
        ("rows.zip([1, 2]).map(|(r, n)| r.size * n)", "[Int]"),
        ("rows.flat_map(|r| [r.name, r.name])", "[Str]"),
        ("rows.flat_map(|r| 0..r.size)", "[Int]"),
        ("rows.filter_map(|r| if r.size > 1 { Some(r.name) } else { None })", "[Str]"),
        ("rows.map(|r| {name: r.name, twice: r.size * 2})", "[{name: Str, twice: Int}]"),
        ("rows.map(|r| {name: r.name, twice: r.size * 2}).filter(|x| x.twice > 2).map(|x| x.name)", "[Str]"),
        ("rows.map(|r| Row { size: 0, ..r })", "[Row]"),
        ("rows.to_json()", "Str"),
        ("rows.csv()", "Str"),
        ("rows.csv().csv().map(|r| r).csv()", "Str"),
        ("rows.max_by(|r| r.size)", "Option<Row>"),
        ("rows.count(|r| r.size > 1) + rows.count()", "Int"),
        ("rows[0].name.upper().len()", "Int"),
        ("rows.chunks(2)[0][0].size", "Int"),
        ("rows.map(|r| r.name).unique().sort().rev()", "[Str]"),
        ("rows.any(|r| r.name.is_empty()) || rows.all(|r| r.size > 0)", "Bool"),
        ("let f = |r| r.size * 2; rows.map(f)", "[Int]"),
        ("let names = rows.map(|r| r.name); rows.filter(|r| names.contains(r.name)).len()", "Int"),
        ("rows.each(|r| print(r.name))", "()"),
        ("rows.map(|r| rows.map(|q| q.size * r.size).sum())", "[Int]"),
    ] {
        assert_eq!(row(expr), ty, "{expr}");
    }
}

#[test]
fn types_that_are_known_late() {
    for (source, ty) in [
        ("let mut xs = []; xs.push(1); xs", "[Int]"),
        ("let mut xs = []; xs.push(1.5); xs.push(2); xs", "[Float]"),
        ("let mut m = {:}; for w in \"a b\".words() { m[w] = m.get(w).or(0) + 1; } m", "{Str: Int}"),
        ("let mut m = {:}; m.insert(\"a\", []); m[\"a\"].push(1); m", "{Str: [Int]}"),
        ("let mut best = None; for x in [1, 2] { best = Some(x); } best", "Option<Int>"),
        ("let f = |x| x.name; f({name: \"a\"})", "Str"),
        ("let f = |a, b| a + b; f(1, 2.5)", "Float"),
        ("let f = |a, b| a + b; f(\"a\", \"b\")", "Str"),
        ("let f = |s| s.trim().len(); f(\" a \")", "Int"),
        ("let f = |xs| xs.map(|x| x.size * 2).sum(); f([{size: 1}])", "Int"),
        ("let f = |xs| { let mut n = 0; for x in xs { n += x; } n }; f([1])", "Int"),
        ("let f = |p| p.0 + 1; f((1, 2))", "Int"),
        ("let f = |m| m[\"a\"]; f({\"a\": 1})", "Int"),
        ("let f = |x| -x; f(1.5)", "Float"),
        ("let f = |x| x?; f(Some(1))", "Int"),
        // Only text has .trim(), so there is nothing else that x could be.
        ("let f = |x| x.trim(); 1", "Int"),
        ("let f = |g| g(1); f(|x| x + 1)", "Int"),
    ] {
        assert_eq!(gives(source), ty, "{source}");
    }
}

#[test]
fn data() {
    for (source, ty) in [
        ("\"{}\".json()", "Json"),
        ("let j = \"{}\".json(); j.a.b[0][\"c\"]", "Json"),
        ("let j = \"{}\".json(); j.a == \"x\" && j.n == 1 && 2.5 == j.f && j.b == true", "Bool"),
        ("let j = \"{}\".json(); for x in j.items { print(x.name); }", "()"),
        ("let j = \"{}\".json(); j.items.list().map(|x| x.name.str())", "[Str]"),
        ("let j = \"{}\".json(); f\"{j.a}\" + str(j.b)", "Str"),
        ("let j = \"{}\".json(); j.get(\"a\").map(|x| x.int()).or(0)", "Int"),
        ("let mut j = \"{}\".json(); j.a = 1; j[\"b\"] = [1, 2]; j.set(\"c\", \"x\"); j.remove(\"a\"); j.a.b = {x: 1}; j", "Json"),
        ("struct R { a: Int }\nlet r: [R] = \"[]\".json(); r", "[R]"),
        ("struct R { a: Int }\n\"[]\".json::<[R]>().map(|r| r.a)", "[Int]"),
        ("struct R { a: Int }\n\"[]\".csv::<R>().map(|r| r.a)", "[Int]"),
        ("struct R { a: Int }\n\"[]\".csv::<[R]>().map(|r| r.a)", "[Int]"),
        ("struct R { a: Int }\nlet r: [R] = \"a\".csv(); r[0].a", "Int"),
        ("struct R { a: Int }\nfn f(r: R) -> Int { r.a }\nlet x = \"{}\".json(); f(x)", "Int"),
        ("struct R { a: Int }\nlet j = \"{}\".json(); j.r.to::<R>()", "R"),
        ("struct R { a: Int }\nlet r: R = \"{}\".json().to(); r", "R"),
        ("\"a,b\".csv()", "[{Str: Str}]"),
        ("\"a,b\".csv().map(|r| r[\"a\"].int())", "[Int]"),
        ("for r in \"a,b\".csv() { print(r[\"a\"]); }", "()"),
        ("\"\".jsonl().map(|j| j.a.str())", "[Str]"),
        ("\"\".jsonl::<{a: Int}>()[0].a", "Int"),
        ("{\"a\": 1, \"b\": \"x\", \"c\": [1, None]}.to_json()", "Str"),
        ("({a: 1, b: [1, \"x\"]}).to_json_pretty()", "Str"),
        ("[1, \"a\"].to_yaml()", "Str"),
        ("({a: 1}).keys()", "[Str]"),
        ("struct A { x: Int }\nstruct B { x: Int }\nA { x: 1 }.to::<B>()", "B"),
        ("match \"{}\".json().kind { \"a\" => 1, 2 => 2, _ => 3 }", "Int"),
        ("{\"a\": 1}.len() + {\"a\": 1}.values().sum()", "Int"),
        ("post(\"https://a.b/c\", ({a: 1}).to_json(), {}).status", "Int"),
    ] {
        let needs = if source.contains("post(") { "needs net\n" } else { "" };
        assert_eq!(gives(&format!("{needs}{source}")), ty, "{source}");
    }
}

#[test]
fn records_and_order() {
    // Same fields in another order: rebuilt, and evaluated once.
    let p = ok("struct P { x: Int, y: Int }\nfn f(p: P) -> Int { p.x }\nlet r = {y: 2, x: 1};\nf(r) + f({y: 1, x: 2})");
    assert_eq!(p.main.result.to_string(), "Int");
    ok("struct P { x: Int, y: Int }\nfn f(p: {y: Int, x: Int}) -> Int { p.x }\nf(P { x: 1, y: 2 })");
    ok("struct P { x: Int, y: Int }\nlet p: P = {x: 1, y: 2};\nlet q: {x: Int, y: Int} = p;\nq == p");
    ok("struct P { x: Float, y: Int }\nlet r = {y: 2, x: 1};\nlet p: P = r;\np");
    ok("struct P { x: Int, y: Int }\nlet ps = [P { x: 1, y: 2 }, {y: 3, x: 4}];\nps.map(|p| p.x)");
    ok("struct P { x: Int, y: Int }\nlet r = {y: 1, x: 2};\nmatch r { P { x: 2, y } => y, _ => 0 }");
    // The fields are evaluated as written: the second read has to come first.
    let p = ok("struct P { x: Str, y: Str }\nP { y: read(\"1\"), x: read(\"2\") }");
    let ExprKind::Block { items, .. } = &p.main.body.kind else { panic!("{:?}", p.main.body) };
    assert_eq!(items.len(), 3);
    // A struct inside of a struct
    ok("struct A { b: B }\nstruct B { n: [Int] }\nlet mut a = A { b: B { n: [1] } };\na.b.n[0] += 1;\na.b.n.push(2);\na.b = B { n: [] };\na");
}

#[test]
fn statements() {
    for source in [
        "let mut n = 0; while n < 10 { n += 1; if n == 5 { break; } else { continue; } } n",
        "let mut n = 0; loop { n += 1; if n > 3 { break } } n",
        "fn f(x: Int) -> Int { if x > 0 { return 1; } -1 }\nf(1)",
        "fn f(x: Int) -> Int { loop { if x > 0 { return 1; } } }\nf(1)",
        "fn f(x: Int) -> Int { fail(\"no\") }\nf(1)",
        "fn f(x: Option<Int>) -> Int { let Some(n) = x else { return 0 }; n }\nf(None)",
        "let (a, (b, c)) = (1, (2, 3)); let (x, _) = (a, b); (a, b) == (x, c)",
        "let mut a = 1; let mut b = 2; (a, b) = (b, a); a",
        "let x = 1; let x = f\"{x}\"; x.len()",
        "for (i, c) in \"abc\".chars().enumerate() { print(f\"{i}{c}\"); }",
        "for c in \"abc\" { print(c); }",
        "for (k, v) in {\"a\": 1} { print(f\"{k}={v:>5}\"); }",
        "let mut xs = [1]; if xs.len() > 0 { xs.pop(); } for x in xs.clone() { if x > 1 { xs.pop() } } xs",
        "let mut xs = [1]; match xs.len() { 0 => xs.push(1), 1 => { xs.pop(); } _ => {} } xs",
        "let mut m = {\"a\": [1]}; m[\"a\"][0] = 5; m[\"b\"] = []; m[\"a\"] += [2]; m",
        "let mut t = (1, \"a\"); t.0 = 2; t",
        // Unreachable code is fine.
        "fn f() -> Int { return 1; print(\"x\"); 2 }\nf()",
        "let x = { let y = 2; y * y }; x",
        "fn save(p: Str) { if p.is_empty() { return; } print(p) }\nsave(\"a\")",
    ] {
        ok(source);
    }
    // A return at the top ends the program.
    assert_eq!(gives("if exists(\"a\") { return \"early\"; }\n\"late\""), "Str");
}

#[test]
fn matches() {
    let shape = "enum Shape { Circle(Float), Box(Float, Float), Empty }\nlet s = Shape::Circle(1);\n";
    for body in [
        "match s { Shape::Circle(r) => r * r, Shape::Box(a, b) => a * b, Shape::Empty => 0 }",
        "match s { Circle(r) if r > 1 => r, Circle(_) => 0, Box(a, _) => a, Empty => 1.0 }",
        "match (s, true) { (Shape::Empty, _) => 1, (_, true) => 2, (_, false) => 3 }",
        "match Some(s) { None => 0, Some(Shape::Circle(_) | Shape::Empty) => 1, Some(Shape::Box(_, _)) => 2 }",
    ] {
        ok(&format!("{shape}{body}"));
    }
    for source in [
        "match 5 { 0 => \"no\", 1..=9 => \"few\", n if n < 0 => \"less\", _ => \"many\" }",
        "match true { true => 1, false => 2 }",
        "match (true, false) { (true, _) => 1, (false, true) => 2, (false, false) => 3 }",
        "match [1].first() { Some(x) => x, None => 0 }",
        "match try { read(\"a\") } { Ok(t) => t, Err(e) => e }",
        "match \"a\" { \"a\" | \"b\" => 1, _ => 2 }",
        "match 2.5 { 1 => 1, 2.5 => 2, _ => 3 }",
        "struct R { a: Bool, b: Int }\nmatch (R { a: true, b: 1 }) { R { a: true, .. } => 1, R { a: false, b } => b }",
        "const LIMIT = 5\nmatch 5 { LIMIT => 1, _ => 2 }",
        "if let Some(x) = [1].first() { print(x); }",
        "let n = if let Some(x) = [1].first() { x } else { 0 }; n",
        // Ranges that cover every number together
        "match 5 { ..=0 => 1, 1.. => 2 }",
        "match (5, true) { (..=0, _) => 1, (1.., true) => 2, (1.., false) => 3 }",
        // An arm that leaves has no say in the type.
        "fn f(x: Option<Int>) -> Str { let n = match x { Some(n) => n, None => return \"none\" }; f\"{n}\" }\nf(None)",
    ] {
        ok(source);
    }
}

#[test]
fn habits() {
    ok("fn main() { println!(\"{}\", 1); }");
    let p = ok("fn main() -> Str { \"done\" }");
    assert!(matches!(p.main.body.kind, ExprKind::Call(0, _)));
    assert_eq!(p.main.result.to_string(), "Str");
    ok("fn main() -> Result<(), String> { let t = read(\"a\")?; println!(\"{t}\"); Ok(()) }");
    ok("fn f(xs: &Vec<i64>, m: HashMap<String, usize>) -> usize { xs.iter().map(|x| x * 2).sum::<i64>() + m.len() }\nf(&vec![1], HashMap::new())");
    ok("fn f() -> Option<Int> { let x = [1].first()?; Some(x + 1) }\nf()");
    for (source, ty) in [
        ("let v: Vec<i64> = (0..5).collect(); v", "[Int]"),
        ("let mut v = (0..5).collect::<Vec<_>>(); v.push(1); v", "[Int]"),
        ("let s: String = \"abc\".chars().rev().collect(); s", "Str"),
        ("\"abc\".chars().collect::<String>()", "Str"),
        ("[(\"a\", 1)].into_iter().collect::<HashMap<_, _>>()", "{Str: Int}"),
        ("{\"a\": 1}.iter().map(|(k, v)| f\"{k}{v}\").collect::<Vec<_>>()", "[Str]"),
        ("[1, 2].iter().cloned().max().unwrap()", "Int"),
        ("[1, 2].first().unwrap_or(0)", "Int"),
        ("5.bitxor(3).bitand(1).bitor(2)", "Int"),
        ("(0..3).bytes() + 7.bytes_be(4) + 7.5.bytes_le(8)", "Bytes"),
        ("4.ln()", "Float"),
        ("clock() - clock()", "Float"),
        ("[1, 2].first().expect(\"no\")", "Int"),
        ("\"12\".int().unwrap() + \"12\".int()?", "Int"),
        ("[\"a\"].map(str)", "[Str]"),
        ("[\"a\"].map(read)", "[Str]"),
        ("[1].map(Some)", "[Option<Int>]"),
        ("[\" a\"].map(Str::trim)", "[Str]"),
        ("[\"a\"].map(String::from)", "[Str]"),
        ("enum E { A(Int), B }\n[1].map(E::A).len()", "Int"),
        ("fn twice(x: Int) -> Int { x * 2 }\n[1].map(twice)", "[Int]"),
        ("fn half(x: Float) -> Float { x / 2 }\n[1].map(half)", "[Float]"),
        ("fn twice(x: Int) -> Int { x * 2 }\n1.twice().twice()", "Int"),
        ("4.sqrt()", "Float"),
        ("5.str()", "Str"),
        ("1.max(2)", "Int"),
        ("\"a.txt\".read().lines()", "[Str]"),
        // The same name for a variable and a function
        ("let files = files(\"*\"); let more = files(\"src/*\"); files + more", "[File]"),
        ("fn date(x: Int) -> Int { x }\ndate(1) + 1.date()", "Int"),
    ] {
        assert_eq!(gives(source), ty, "{source}");
    }
}

#[test]
fn asking_for_a_value_leaves_only_where_it_can() {
    let leaves = |source: &str| {
        let text = format!("{:?}", ok(source));
        (text.contains("leaves: true"), text.contains("leaves: false"))
    };
    assert_eq!(leaves("fn f(x: Option<Int>) -> Option<Int> { Some(x? + 1) }"), (true, false));
    assert_eq!(leaves("fn f(x: Option<Int>) -> Int { x? + 1 }"), (false, true));
    assert_eq!(leaves("fn f(x: Result<Int, Str>) -> Option<Int> { Some(x? + 1) }"), (false, true));
    assert_eq!(leaves("[1].first()?"), (false, true));
    // Inside of try it is an error that the block catches.
    assert_eq!(leaves("fn f(x: Option<Int>) -> Option<Int> { (try { x? }).ok() }"), (false, true));
    // A lambda is a function of its own.
    assert_eq!(leaves("[[1]].map(|x| { let y = x.first()?; Some(y) })"), (true, false));
    assert_eq!(leaves("fn f(xs: [[Int]]) -> Option<Int> { xs.map(|x| x.first()?).first() }"), (false, true));
    // Nothing to do after a builtin that fails by itself
    assert_eq!(leaves("read(\"a\")?"), (false, false));
}

#[test]
fn contracts_and_tests() {
    let p =
        ok("fn f(x: Int) -> Int requires x > 0 ensures result > x, result != 0 { x + 1 }\ntest \"f\" { assert f(1) == 2, \"two\"; }\nf(1)");
    let f = &p.funcs[0];
    assert_eq!((f.params, f.requires.len(), f.ensures.len()), (1, 1, 2));
    assert_eq!(p.tests[0].0, "f");
    ok("fn f(xs: [Int]) -> [Int] ensures xs.all(|x| result.contains(x)) && result.len() == xs.len() { xs.sort() }\nf([1])");
    // Contracts may call functions without effects.
    ok("fn even(x: Int) -> Bool { x % 2 == 0 }\nfn f(x: Int) -> Int requires even(x) { x }\nf(2)");
}

#[test]
fn constants() {
    let p = ok("const A = B * 2 + 1\nconst B: Int = 60 * 60\nconst NAMES = [\"a\", \"b\" + \"c\"]\nconst M: {Str: Float} = {\"a\": 1};\n[(A, NAMES, M)]");
    let ExprKind::Const(v) = &p.main.body.kind else { panic!("{:?}", p.main.body) };
    assert_eq!(format!("{v:?}"), r#"[(7201, ["a", "bc"], {"a": 1.0})]"#);
    let p = ok("const J: Json = {a: [1, None], b: \"x\"}\nJ.a");
    assert!(format!("{:?}", p.main.body).contains("null"));
    ok("const R = {x: 1, f: 1.5}\nR.x");
    ok("const LIMIT = 10\nfn f(x: Int) -> Bool { x > LIMIT }\nf(1)");
    ok("enum E { A(Int), B }\nconst D = E::A(1)\nmatch D { E::A(n) => n, E::B => 0 }");
    let p = ok("const MIN = -9223372036854775807 - 1\nMIN");
    assert!(matches!(p.main.body.kind, ExprKind::Const(Value::Int(i64::MIN))));
}

#[test]
fn needs() {
    for source in [
        "needs write(\"out\")\nwrite(\"out/a.txt\", \"x\")",
        "needs write(\"out\")\nwrite(\"./out//b/a.txt\", \"x\")",
        "needs write\nwrite(\"a.txt\", \"x\")",
        "needs write(\"a.txt\")\nneeds write(\"b.txt\")\nwrite(\"a.txt\", \"x\"); write(\"b.txt\", \"x\");",
        "needs net(\"api.github.com\")\nget(\"https://api.github.com/repos\").body",
        "needs exec(\"git\")\nexec(\"git\", [\"status\"]).out",
        "needs write(\"out\")\nlet p = \"x\" + \"y\"; write(p, \"x\")",
        "read(\"a.txt\").len() + files(\"**\").len()",
        // A function that nobody calls touches nothing.
        "fn f() { write(\"a\", \"b\"); }\n1",
    ] {
        ok(source);
    }
    assert_eq!(errors("fn f() { write(\"a\", \"b\"); }\nfn g() { f(); }\ng()")[0].code, "C060");
    assert_eq!(errors("fn f(p: Str) { write(p, \"b\"); }\n[\"a\"].each(f)")[0].code, "C060");
}

#[test]
fn captured_values_have_their_places() {
    let p = ok("fn f(a: Int, b: Int) -> [Int] { let c = 3; [1].map(|x| { let y = x + b; [2].map(|z| z + y + c + a).sum() }) }\nf(1, 2)");
    let text = format!("{:?}", p.funcs[0].body);
    // Slot 2 holds the result, so c is slot 3.
    assert!(text.contains("captures: [1, 3, 0]"), "{text}");
}

#[test]
fn deep_programs_do_not_break_it() {
    let mut source = String::from("let x = 1;\n");
    for _ in 0..5000 {
        source.push_str("let x = x + 1;\n");
    }
    source.push_str(&format!("{}1{}\n", "(".repeat(150), ")".repeat(150)));
    ok(&source);
}

/// Not a measurement, only a guard against something that grows much faster than the program.
#[test]
fn time_grows_with_the_length() {
    let time = |n: usize| {
        let mut source = String::from("struct Row { name: Str, size: Int }\nlet rows = [Row { name: \"a\", size: 1 }];\n");
        for i in 0..n {
            source.push_str(&format!(
                "fn f{i}(rows: [Row], min: Int) -> [Str] {{ rows.filter(|r| r.size > min).map(|r| f\"{{r.name}}{{min}}\").sort() }}\nlet a{i} = f{i}(rows, {i}).len() + 1;\n"
            ));
        }
        let program = common::parse(&source);
        let start = std::time::Instant::now();
        assert!(tanda_check::check(&program, &source).is_ok());
        start.elapsed().as_secs_f64() / n as f64
    };
    // Other programs only add time, so the best of all rounds is the nearest to the truth. A long program does not fit in the cache of the
    // processor, and on a busy computer each of its parts takes up to six times as long. Growth with the square of the length makes it 32.
    let (mut small, mut large) = (f64::INFINITY, f64::INFINITY);
    for _ in 0..10 {
        small = (0..30).map(|_| time(150)).fold(small, f64::min);
        large = large.min(time(4800));
        println!("{:.0} us and {:.0} us for each function", small * 1e6, large * 1e6);
        if large < small * 12.0 {
            return;
        }
    }
    panic!("32 times the length took {:.1} times as long for each part", large / small);
}

/// `x.a` waits, and has nothing to go by until `s.json()`, which stands after it, says that its result is Json when nothing else is known.
#[test]
fn what_waits_hears_of_a_type_by_default() {
    assert_eq!(gives("let f = |s| { let mut r = []; for x in r { let b = x.a; } r.push(s.json()); r };\nf"), "fn(Str) -> [Json]");
    // Only the right side is found out late, after `y + 1` looked at what waits.
    assert_eq!(gives("let f = |x, y| { let a = 1 + x; let b = y + 1; (a, b) }; f(2.5, 1)"), "(Float, Int)");
}

/// Types that are found out late, or never: what waits for one type has nothing to do with the others.
#[test]
fn many_open_types_take_no_long_time() {
    let n = 20_000;
    let lines = |line: &dyn Fn(usize) -> String| (0..n).map(line).collect::<String>();
    let programs = [
        format!("for i in [] {{\n{}}}", lines(&|k| format!("let a{k} = i % 3;\n"))),
        format!("let f = |x| {{\nlet a0 = x;\n{}a0 }};\nf(1.5)", lines(&|k| format!("let a{} = a{k} + 1;\n", k + 1))),
        lines(&|k| format!("let f{k} = |x| x + 1;\n")),
        format!("let f0 = |x| x + 1;\n{}", lines(&|k| format!("let f{} = |x| f{k}(x) + 1;\n", k + 1))),
        lines(&|k| format!("let f{k} = |x| x.lines();\n")),
        lines(&|k| format!("let l{k} = []; for x in l{k} {{ let y = x + 1; }}\n")),
        format!("for i in [] {{ let a: [Float] = [{}]; }}", "i % 3, ".repeat(n)),
    ];
    for source in programs {
        let program = common::parse(&source);
        let start = std::time::Instant::now();
        assert!(tanda_check::check(&program, &source).is_ok());
        let time = start.elapsed();
        println!("{} in {time:?}", source.lines().nth(1).unwrap_or(&source).chars().take(40).collect::<String>());
        assert!(time.as_secs() < 60, "{time:?}");
    }
}

#[test]
fn functions_of_libraries() {
    const LIB: &str = "needs lib(\"a\")\nextern \"a\" { fn f(x: i32) -> i32; fn g(b: out bytes, c: in bytes) -> bool; fn h(s: cstr) -> wstr; fn k(p: ptr) -> ptr; fn n(x: f32, u: u64); }\n";
    let with = |rest: &str| gives(&format!("{LIB}{rest}"));
    assert_eq!(with("(f(1), k(Ptr::NULL), h(\"a\"), n(1, 2))"), "(Int, Ptr, Option<Str>, ())");
    assert_eq!(with("let mut r = {a: [\"a\".bytes()], b: 1}; (g(r.a[0], r.a[0]), r)"), "(Bool, {a: [Bytes], b: Int})");
    assert_eq!(with("[1, 2].map(f)"), "[Int]");
    assert_eq!(with("1.f()"), "Int");
    assert_eq!(with("fn keep(p: Ptr) -> Bool { p != Ptr::NULL }\nlet r = {window: k(Ptr::NULL), more: [Ptr::NULL]}; print(r); (keep(r.window), r.more.unique())"), "(Bool, [Ptr])");
    assert_eq!(with("let f = 1; f + f(2)"), "Int");
    // Declared and never called: nothing is touched.
    assert_eq!(gives("extern \"a\" { fn f(); }\n1"), "Int");
    let p = ok(&format!("{LIB}f(1)"));
    assert_eq!((p.needs[0].effect, &*p.needs[0].scope[0], &*p.externs[0].lib, p.externs.len()), (Effect::Lib, "a", "a", 5));
    assert!(format!("{:?}", p.main.body.kind).contains("Extern(0, [Value("));
}

#[test]
fn what_stays_open() {
    let source = "struct Peer { of: Tcp, name: Str }
fn f(s: Tcp, u: Udp) -> [Peer] {
  let copy = s;
  print(f\"{copy == s} {s}\");
  let all = [Peer { of: s, name: \"a\" }];
  all.each(|p| p.of.close());
  [s].unique().each(|s| s.close());
  u.close();
  all
}
1";
    assert_eq!(gives(source), "Int");
}

#[test]
fn connections() {
    let source = "needs net(\"localhost\", \"*.example.com\"), listen(\"0.0.0.0:0\", \"8080\")
let l = listen(\"0\");
let web = listen(\"localhost:8080\");
let s = connect(f\"localhost:{l.port()}\");
let t = connect(\"LocalHost:81\");
let more = connect(\"a.example.com:1\");
s.write(\"a\"); s.write(\"a\".bytes());
if s.wait(1) && l.wait(0.5) { let r: Bytes = l.accept().read(10); }
let u = udp();
u.send_to(\"localhost:9\", \"x\");
if u.wait(0) { let (from, data) = u.receive(); u.reply(from, data); }
s.close(); u.close(); l.close();
s.read_line()";
    assert_eq!(gives(source), "Option<Str>");
    for (needs, uses) in [
        ("127.0.0.1", "127.1:9"),
        ("127.1", "127.0.0.1:9"),
        ("[::1]", "[0:0::1]:9"),
        ("ñandú.example", "xn--and-6ma2c.example:9"),
        ("xn--and-6ma2c.example", "Ñandú.example:9"),
        ("localhost:9", "localhost:09"),
        ("localhost:09", "localhost:9"),
        ("http://localhost:9", "localhost:9"),
        ("http://localhost", "localhost:80"),
    ] {
        assert_eq!(gives(&format!("needs net({needs:?})\nconnect({uses:?}).close(); 1")), "Int", "{needs} {uses}");
    }
    assert_eq!(gives("needs net(\"localhost\")\nlet s = connect(\"localhost:1\"); if s.wait_line(1) { 1 } else { 2 }"), "Int");
    // A connection may be handed on, and who uses it declares nothing.
    assert_eq!(gives("fn f(s: Tcp) -> Bytes { s.write(\"x\"); s.read(1) }\n1"), "Int");
    assert_eq!(gives("needs net(\"[::1]:80\")\nlet s = connect(\"[::1]:80\"); get(\"http://[::1]/\").status"), "Int");
}
