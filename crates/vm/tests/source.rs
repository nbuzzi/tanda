//! Programs as they are written, through the parser and the checker.
mod common;
use common::Memory;
use tanda_core::{Error, Value};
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

/// Places for a value, each between ‹ and ›. What is there runs in some order, and may leave instead of giving a value.
const PLACES: &[&str] = &[
    "let out = ‹1› + ‹2›;",
    "let out = ‹1› - ‹2› * ‹3›;",
    "let out = ‹7› / ‹2› % ‹3›;",
    "let out = 2 * ‹3›;",
    "let out = ‹1.5› + ‹2.5› / ‹0.5›;",
    "let out = ‹1› + ‹2.5›;",
    "let out = ‹\"a\"› + ‹\"é\"›;",
    "let out = \"a\" + ‹\"b\"› + \"c\";",
    "let out = ‹\"a\"› + ‹\"b\"› + ‹\"c\"›;",
    "let out = ‹\"a\"› + (‹\"b\"› + ‹\"c\"›);",
    "let out = ‹[1]› + ‹[2]› + ‹[3]›;",
    "let out = ‹[1]› + ([2] + ‹[3]›);",
    "let out = ‹\"é\".bytes()› + ‹\"b\".bytes()› + ‹\"c\".bytes()›;",
    "let out = -‹1›;",
    "let out = !‹true›;",
    "let out = ‹1› < ‹2›;",
    "let out = ‹1.5› >= ‹2.5›;",
    "let out = ‹\"a\"› == ‹\"b\"›;",
    "let out = ‹[1]› != ‹[2]›;",
    "let out = ‹true› && ‹true› && ‹false›;",
    "let out = ‹false› && ‹true› || ‹false›;",
    "let out = ‹true› || ‹true›;",
    "if ‹1› < ‹2› && ‹true› { print(\"yes\"); }",
    "if !(‹1› == ‹2›) || ‹true› { print(\"yes\"); }",
    "let out = if ‹true› { ‹1› } else { ‹2› };",
    "let mut n = 0; while n < ‹2› { n += ‹1›; }",
    "let mut n = 2; n += ‹1›; n -= ‹2›; n *= ‹3›;",
    "let mut n = 2.5; n += ‹1.5›; n /= ‹2›;",
    "let mut n = 2; n = n + ‹1›;",
    "let mut s = \"a\"; s += ‹\"b\"›; s += \"c\" + ‹\"d\"›; s = s + ‹\"e\"›;",
    "let mut s = \"a\"; s += ‹\"b\"› + s + ‹\"c\"›;",
    "let mut xs = [1]; xs += ‹[2]›; xs += [3] + ‹[4]›; xs = xs + ‹[5]›;",
    "let mut b = \"a\".bytes(); b += ‹\"b\".bytes()›; b = b + ‹\"c\".bytes()›;",
    "let mut r = {s: \"a\", xs: [1]}; r.s += ‹\"b\"›; r.xs += ‹[2]›; r.xs[‹0›] += ‹4›; r.s = ‹\"c\"› + ‹\"d\"›;",
    "let mut xs = [1, 2]; xs[‹0›] = ‹3›; xs[‹1›] += ‹4›;",
    "let mut xs = [\"a\"]; xs[‹0›] += ‹\"b\"› + ‹\"c\"›;",
    "let mut m = {\"a\": 1}; m[‹\"a\"›] = ‹2›; m[‹\"b\"›] = ‹3›; m[‹\"a\"›] += ‹4›;",
    "let mut m = {\"a\": [1]}; m[‹\"a\"›].push(‹2›);",
    "let mut j: Json = {a: [1]}; j.a[‹0›] = ‹2›; j.b = ‹3›;",
    "let out = ‹[1, 2]›[‹1›];",
    "let out = ‹[1, 2, 3]›[‹0›..‹2›];",
    "let out = ‹\"abc\"›[‹0›..=‹1›];",
    "let out = ‹\"abc\"›[‹1›..];",
    "let out = [1, 2][‹0›] + [1, 2][..‹1›].len();",
    "let out = {\"a\": 1}[‹\"a\"›];",
    "let out = [‹1›, ‹2›, ‹3›];",
    "let out = (‹1›, ‹\"a\"›);",
    "let out = {‹\"a\"›: ‹1›, ‹\"b\"›: ‹2›};",
    "let out = {a: ‹1›, b: ‹2›};",
    "let out: Json = {a: ‹1›, b: [‹2›]};",
    "let out = P { x: ‹1›, y: ‹[2]› };",
    "let out = P { x: ‹1›, ..‹P { x: 1, y: [] }› };",
    "let out = ‹P { x: 1, y: [2] }›.x;",
    "let out = ‹(1, 2)›.0;",
    "let out = E::B(‹1›, ‹2.5›);",
    "let out = Some(‹1›);",
    "let out = two(‹1›, ‹2›);",
    "let out = two(two(‹1›, ‹2›), ‹3›);",
    "let out = ‹1›.two(‹2›);",
    "let f = |a: Int, b: Int| a + b; let out = f(‹1›, ‹2›);",
    "let f = ‹|x: Int| x›; f(‹1›);",
    "let out = ‹[1, 2]›.map(‹|x| x + 1›);",
    "let out = ‹[1, 2]›.fold(‹0›, |a: Int, x| a + x);",
    "let out = ‹\"a b\"›.replace(‹\"a\"›, ‹\"b\"›).len();",
    "let out = ‹\"a\"›.repeat(‹2›);",
    "let mut xs = [1]; xs.push(‹2›); xs.insert(‹0›, ‹3›); xs.remove(‹1›);",
    "let mut xs = [1]; xs.extend(‹[2]›); xs.extend(‹0..3›);",
    "let out = max(‹1›, ‹2›);",
    "let out = str(‹1›);",
    "print(‹\"a\"›);",
    "let out = \"a\" + str(‹1›) + ‹\"b\"›;",
    "let out = f\"{‹1›} {‹2.5›:.1}\";",
    "for x in ‹[1, 2]› { let y = x + ‹1›; }",
    "for x in ‹0›..‹2› { let y = ‹x› + 1; }",
    "for x in 0..=‹1› { }",
    "for c in ‹\"ab\"› { let y = c + ‹\"c\"›; }",
    "for (k, v) in ‹{\"a\": 1}› { let y = k + ‹\"c\"›; }",
    "let out = match ‹1› { 1 => ‹2›, _ => ‹3› };",
    "let out = match ‹2› { n if n > ‹1› => ‹2›, _ => ‹3› };",
    "let out = match ‹Some(1)› { Some(n) => n + ‹2›, None => ‹3› };",
    "if let Some(n) = ‹Some(1)› { let y = n + ‹2›; }",
    "let out = ‹Some(1)›.or(‹2›);",
    "assert ‹true›;",
    "assert ‹1› == ‹1›, ‹\"a\"›;",
    "let out = { let a = ‹1›; a + ‹2› };",
    "let (a, b) = (‹1›, ‹2›);",
    "let (a, b) = ‹(1, 2)›;",
    "‹1› + ‹2›;",
    "‹[1]› == ‹[2]›;",
];

/// The value of each place prints its number first. So a program without anything that leaves says in which order they run, and one with
/// some that leave has to do the same up to the first of them.
#[test]
fn a_value_that_never_comes() {
    let head = "struct P { x: Int, y: [Int] }\nenum E { A, B(Int, Float) }\nfn two(a: Int, b: Int) -> Int { a + b }\n";
    // What leaves, the program around it, and what comes after the first that leaves, or when none does
    let ways = [
        ("return \"left\"", "fn f() -> Str { @ \"end\" }\nprint(f());", "left"),
        ("break", "for i in 0..2 { @ print(\"end\"); } print(\"after\");", "after"),
        ("continue", "for i in 0..1 { @ print(\"end\"); } print(\"after\");", "after"),
        ("fail(\"no\")", "@ print(\"end\");", "R008"),
    ];
    let does = |source: &str| {
        let host = Memory::default();
        let end = run(&compiled(source), &host, &Limits::default());
        let mut lines = host.printed.into_inner().unwrap();
        lines.extend(end.err().map(|error| error.code.to_string()));
        lines
    };
    let mut wrong = vec![];
    for place in PLACES {
        let parts: Vec<&str> = place.split(['‹', '›']).collect();
        let count = parts.len() / 2;
        for (leave, around, left) in ways {
            // A loop there would be the one that ends.
            if left == "after" && ["while ", "for "].iter().any(|word| place.contains(word)) {
                continue;
            }
            let program = |leaving: usize| {
                let mut text = String::new();
                for (i, part) in parts.iter().enumerate() {
                    match (i % 2, leaving >> (i / 2) & 1) {
                        (0, _) => text += part,
                        (_, 0) => text += &format!("({{ print(\"{}\"); {part} }})", i / 2),
                        _ => text += &format!("({{ print(\"{}\"); {leave}; }})", i / 2),
                    }
                }
                format!("{head}{}", around.replace('@', &text))
            };
            let good = does(&program(0));
            assert!(good.iter().any(|line| line == "end"), "{}\n{good:?}", program(0));
            // One that leaves, and all of them
            for leaving in (0..count).map(|i| 1 << i).chain([(1 << count) - 1]) {
                let first = good.iter().position(|line| line.parse::<usize>().is_ok_and(|n| leaving >> n & 1 == 1));
                let want: Vec<&str> = match first {
                    Some(first) => good[..=first].iter().map(String::as_str).chain([left]).collect(),
                    None => good.iter().map(String::as_str).collect(),
                };
                let found = does(&program(leaving));
                if found != want {
                    wrong.push(format!("{}\nwant  {want:?}\nfound {found:?}", program(leaving)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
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
        assert_eq!(show(source), format!("R004 data nested deeper than 256 levels | {at}"), "{source}");
    }
    // 256 levels are fine, and the same part many times is not counted again and again.
    assert_eq!(show("let mut j: Json = 1; for i in 0..255 { j = [[0], j]; } 1"), "1");
    assert_eq!(show("let mut j: Json = 1; for i in 0..200 { j = [j, j]; } 1"), "1");
    assert_eq!(show("let mut j: Json = 1; for i in 0..255 { j = [j]; } let mut k: Json = {a: 1}; k[\"a\"] = j; 1"), "1");
    // What is around data without being data does not count: data of all levels goes into every place of this type.
    for (start, place) in [
        ("let mut xs: [Json] = [one];", "xs[0]"),
        ("let mut m: {Str: Json} = {:};", "m[\"a\"]"),
        ("let mut m: {Str: [Json]} = {\"a\": [one]};", "m[\"a\"][0]"),
        ("struct S { xs: [Json] } let mut s = S { xs: [one] };", "s.xs[0]"),
        ("let mut t: ([Json], Int) = ([one], 1);", "t.0[0]"),
        ("let mut (xs, n) = ([one], 1);", "xs[0]"),
        ("let o: Json = {a: 1}; let mut xs = [o];", "xs[0][\"a\"]"),
        ("let o: Json = [[1]]; let mut xs = [o];", "xs[0][0][0]"),
    ] {
        let inside = place.matches("[\"a\"]").count() * usize::from(start.contains("{a: 1}")) + 2 * usize::from(start.contains("[[1"));
        let put = |levels: usize| {
            show(&format!("let one: Json = 1; let mut d: Json = 1; for i in 0..{levels} {{ d = [d]; }} {start} {place} = d; 1"))
        };
        assert_eq!(put(256 - inside), "1", "{place}");
        if inside > 0 {
            assert!(put(257 - inside).starts_with("R004 data nested deeper than 256 levels"), "{place}");
        }
    }
    let set = |levels: usize| {
        show(&format!(
            "let mut d: Json = 1; for i in 0..{levels} {{ d = [d]; }} let o: Json = {{a: 1}}; let mut xs = [o]; xs[0].set(\"b\", d); 1"
        ))
    };
    assert_eq!((set(255).as_str(), &set(256)[..5]), ("1", "R004 "));
}

/// `try` catches it, so nothing may be left behind: neither the place that was to change, nor the value.
#[test]
fn data_that_is_too_deep_is_refused_before_it_is_there() {
    let deep = "let mut d: Json = 1; for i in 0..256 { d = [d]; } let one: Json = 1; let o: Json = {a: 1, b: [2]}; struct S { j: Json }";
    for (start, change, after) in [
        ("let mut j = o;", "j[\"a\"] = d", "j"),
        ("let mut j = o;", "j[\"b\"][0] = d", "j"),
        ("let mut j = o;", "j[\"new\"] = d", "j"),
        ("let mut j = o;", "j.set(\"a\", d)", "j"),
        ("let mut j = o;", "j.set(\"new\", d)", "j"),
        ("let mut s = S { j: o };", "s.j[\"a\"] = d", "s.j"),
        ("let mut s = S { j: o };", "s.j.set(\"a\", d)", "s.j"),
        ("let mut xs = [one, o];", "xs[1][\"a\"] = d", "xs[1]"),
        ("let mut xs = [one, o];", "xs[1].set(\"a\", d)", "xs[1]"),
        ("let mut j = o;", "j = [d]", "j"),
        ("let mut j = o;", "j = {a: d}", "j"),
        ("let j = o;", "({a: d}).to_json()", "j"),
        ("let j = o;", "str({a: d})", "j"),
        ("let j = o;", "({a: d}).to_yaml()", "j"),
        ("let j = o;", "{ let k: Json = {a: Some(d)}; }", "j"),
        ("let j = o;", "{ let k: Json = [(1, d)]; }", "j"),
    ] {
        // Twice, and then what was there is as it was.
        let source = format!(
            "{deep} {start} let mut said = \"\"; for i in 0..2 {{ said = match try {{ {change}; }} {{ Ok(_) => \"no error\", Err(e) => e }}; }}
(said.starts_with(\"data nested\"), {after} == o, d.to_json().len())"
        );
        assert_eq!(show(&source), "[true,true,513]", "{change}");
    }
}

/// `Machine` does not check its arguments, and its fast part reads registers without looking. A wrong value may end in an error or a panic,
/// and both leave a machine that works.
#[test]
fn a_machine_survives_wrong_values() {
    let source = "struct P { x: Int, y: [Int] }
fn ints(a: Int, b: Int) -> Int { let mut n = a; for i in 0..b { if i < a { n += i * 2; } } while n > 100 { n = n / 2; } n % 7 }
fn floats(a: Float, b: Float) -> Float { if a < b { a * b - 1.5 } else { -a / b } }
fn texts(a: Str, b: Str) -> Str { let mut t = a; for c in b { t += c + b; } if t == a { a } else { f\"{t}{b}\"[1..] } }
fn lists(a: [Int], b: [Int]) -> [Int] { let mut xs = a + b; xs.push(b[0]); xs[0] += a[0]; xs.sort_by(|x| -x).map(|x| x + b.len()) }
fn records(a: P, b: P) -> Int { let mut p = a; p.x += b.x; p.y.push(1); match b { P { x: 1, y } => y[0], _ => p.y.len() } }
fn options(a: Option<Int>, b: Option<Int>) -> Option<Int> { Some(a? + b.or(1)) }
fn maps(a: {Str: Int}, b: {Str: Int}) -> Int { let mut m = a; for (k, v) in b { m[k] = v; } m[\"a\"] + b.get(\"a\").or(0) }
fn functions(a: fn(Int) -> Int, b: fn(Int) -> Int) -> [Int] { [a(1), b(2)].map(a) }
fn work(a: Json, b: Json) -> Str { let mut j = a; j.k = b; for x in b { print(x); } j.to_json() }
fn both(a: Int, b: [Int]) -> [Int] { b.par_map(|x| x + a) }";
    let program = compiled(source);
    let compiled = tanda_vm::Compiled::new(&program).unwrap();
    let foreign = run(&compiled_program_with_a_function(), &Memory::default(), &Limits::default()).unwrap();
    let values = [
        Value::Unit,
        Value::Bool(true),
        Value::Int(3),
        Value::Float(0.5),
        Value::str("text"),
        Value::Bytes(Default::default()),
        Value::Range(0, 3),
        Value::list(vec![]),
        Value::list(vec![Value::Int(1), Value::str("a")]),
        Value::Map(Default::default()),
        Value::Tuple(vec![Value::Int(1)].into()),
        Value::None,
        Value::some(Value::Int(1)),
        Value::Err(Value::Unit.into()),
        Value::Null,
        Value::Func(std::sync::Arc::new(5)),
        foreign,
    ];
    let mut machine = tanda_vm::Machine::default();
    let limits = Limits { steps: 10_000, ..Limits::default() };
    std::panic::set_hook(Box::new(|_| {}));
    for func in 0..program.funcs.len() {
        for a in &values {
            for b in &values {
                let args = [a.clone(), b.clone()];
                let call = || machine.call(&compiled, func, args.into_iter(), &Memory::default(), &limits);
                drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)));
                let good = machine.call(&compiled, 0, [Value::Int(5), Value::Int(3)].into_iter(), &Memory::default(), &limits);
                assert_eq!(good.unwrap(), Value::Int(4), "after {a:?} and {b:?}");
            }
        }
    }
    drop(std::panic::take_hook());
    assert!(machine.call(&compiled, 0, [Value::Int(5)].into_iter(), &Memory::default(), &limits).is_err());
    assert!(machine.call(&compiled, 99, [].into_iter(), &Memory::default(), &limits).is_err());
}

/// Its value is a function with a number that the other program does not have.
fn compiled_program_with_a_function() -> tanda_core::hir::Program {
    let many: String = (0..50).map(|i| format!("fn f{i}(n: Int) -> Int {{ n }} ")).collect();
    let used: Vec<String> = (0..50).map(|i| format!("f{i}")).collect();
    let mut program = compiled(&format!("{many} let n = [{}]; 1", used.join(", ")));
    // The checker does not let a function be the value of a program.
    let last = common::e(tanda_core::hir::ExprKind::FuncRef(49), tanda_core::Type::Unit);
    program.main.body = common::block(vec![program.main.body.clone(), last]);
    program
}

#[test]
fn functions_of_libraries() {
    let with = |source: &str| {
        let head = "needs lib(\"a\")\nextern \"a\" { fn mix(n: i32, a: in bytes, b: out bytes) -> i64; fn seen(s: cstr) -> cstr; }\n";
        show(&format!("{head}{source}"))
    };
    for (source, want) in [
        // Nobody else sees the change, wherever the bytes are.
        (r#"let mut a = "ab".bytes(); let old = a; mix(1, "".bytes(), a); (a.text(), old.text())"#, r#"["bc","ab"]"#),
        (r#"let mut a = "ab".bytes(); let old = a; mix(1, a, a); (a == old, old.text())"#, r#"[false,"ab"]"#),
        (
            r#"let mut r = {x: "ab".bytes(), y: ["b".bytes(), "c".bytes()]}; let old = r; mix(1, "".bytes(), r.y[-1]); (r.y[1].text(), old.y[1].text(), r.y[0].text())"#,
            r#"["d","c","b"]"#,
        ),
        (r#"let mut m = {"k": "ab".bytes()}; let old = m; mix(2, "".bytes(), m["k"]); (m["k"].text(), old["k"].text())"#, r#"["cd","ab"]"#),
        (r#"let mut a = "ab".bytes(); let f = || a.text(); mix(1, "".bytes(), a); (a.text(), f())"#, r#"["bc","ab"]"#),
        // What was written stays written after an error, and the variable is whole.
        (r#"let mut a = "ab".bytes(); let r = try { mix(5, "".bytes(), a) }; (r.is_ok(), a.text())"#, r#"[false,"fg"]"#),
        (r#"let mut l = ["ab".bytes()]; let r = try { mix(1, "".bytes(), l[3]) }; (r.is_ok(), l[0].text())"#, r#"[false,"ab"]"#),
        // From left to right
        (
            r#"let mut n = 0; let mut l = ["a".bytes(), "a".bytes()]; mix({ n = 1; 1 }, "".bytes(), l[n]); l.map(|b| b.text())"#,
            r#"["a","b"]"#,
        ),
        // As a value
        (r#"let f = seen; ["ñ", "b"].map(f).map(|x| x.or(""))"#, r#"["ñ","b"]"#),
        (r#"["ñ", "b"].map(seen).len()"#, "2"),
        ("(Ptr::NULL == Ptr::NULL, f\"{Ptr::NULL}\")", r#"[true,"<null ptr>"]"#),
        // The checker cannot see which function a variable has.
        (
            r#"let f = seen; ["a"].par_map(f).len()"#,
            "R011 seen calls a library, and many of them belong to one thread: use .map(...) instead of .par_map(...)",
        ),
        (
            r#"let f = seen; (0..100).par_map(|x| ["a"].map(f).len()).len()"#,
            "R011 seen calls a library, and many of them belong to one thread: use .map(...) instead of .par_map(...)",
        ),
        (r#"let f = seen; (0..100).par_map(|x| x); ["a"].map(f).len()"#, "1"),
    ] {
        let got = with(source);
        assert!(got == want || (want.starts_with('R') && got.starts_with(want)), "{source}\n{got}\n{want}");
    }
}

/// `x.y += z` and `m[k] = v` make a value larger, like `x += z` and `m.insert(k, v)`.
#[test]
fn a_place_inside_of_a_variable_has_the_same_limits() {
    let limits = Limits { items: 100, bytes: 1000, ..Limits::default() };
    for (source, want) in [
        ("let mut r = {a: \"ab\"}; for i in 0..12 { r.a += r.a; }", "R009 a text of more than 1000 bytes"),
        ("let mut r = [\"ab\"]; for i in 0..12 { r[0] += r[0]; }", "R009 a text of more than 1000 bytes"),
        ("let mut r = {a: [1]}; for i in 0..12 { r.a += r.a; }", "R009 a list of more than 100 values"),
        ("let mut m: {Int: Int} = {:}; for i in 0..200 { m[i] = i; }", "R009 a list of more than 100 values"),
        ("let mut r = {a: \"ab\"}; for i in 0..8 { r.a += r.a; } r.a.len()", "512"),
    ] {
        let end = run(&compiled(source), &Memory::default(), &limits);
        assert_eq!(end.map_or_else(|error| error.to_string(), |value| format!("{value:?}")), want, "{source}");
    }
}

/// Every way to make data has the same limit: 256 lists and maps inside of each other, an empty one too.
#[test]
fn every_way_to_data_counts_the_levels_in_the_same_way() {
    let data = "fn deep(n: Int) -> Json { let e: [Int] = []; let mut j: Json = e; for i in 1..n { j = [j]; } j }
enum E { A(Json), B(Json, Int) }
fn text(n: Int) -> Str { \"[\".repeat(n) + \"]\".repeat(n) }
fn half(n: Int) -> Str { \"x: &a \" + text(100) + \"\\ny: \" + \"[\".repeat(n - 101) + \"*a\" + \"]\".repeat(n - 101) }\n";
    for (way, name) in [
        ("deep(@)", "deep"),
        ("text(@).json()", "json"),
        ("half(@).yaml()", "an anchor of yaml"),
        ("{ let r = {j: Some(deep(@ - 1))}; r }", "a record"),
        ("{ let r = {j: Some(1), k: deep(@ - 1)}; r }", "a field that is data already"),
        ("{ let t = (1, deep(@ - 1), None); t }", "a tuple"),
        ("{ let r = E::A(deep(@ - 1)); r }", "a variant"),
        ("{ let r = E::B(deep(@ - 2), 1); r }", "a variant with two values"),
        ("{ let r: Result<Json, Int> = Ok(deep(@ - 1)); r }", "Ok"),
        ("{ let r = {(1): deep(@ - 1)}; r }", "a map"),
    ] {
        let run = |n: usize| show(&format!("{data}let j: Json = {}; str(j).len() > 500", way.replace('@', &n.to_string())));
        assert_eq!(run(256), "true", "{name}");
        assert!(run(257).starts_with("R004 "), "{name}: {}", run(257));
    }
    // Text is written up to the same level.
    let write = |n: usize| show(&format!("{data}let r = {{j: deep({n})}}; r.to_json().len() > 500"));
    assert_eq!((write(255).as_str(), &write(256)[..5]), ("true", "R004 "));
}
