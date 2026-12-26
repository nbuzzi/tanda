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

/// A record of a list that is only read field by field is not shared, and a number in it changes where it is. The meaning is that of
/// a copy all the same.
#[test]
fn fields_of_records_in_a_list() {
    let p = "struct P { x: Int, y: Float, name: Str } let mut ps = [P { x: 1, y: 1.5, name: \"a\" }, P { x: 2, y: 2.5, name: \"b\" }];";
    let q = "struct P { x: Int } let mut ps = [P { x: 1 }, P { x: 2 }];";
    for (source, want) in [
        // What was read before a change stays as it was.
        (
            format!("{p} let a = ps[0]; ps[0].x += 10; ps[0].y *= 2.0; ps[1].x = a.x + ps[0].x; (a.x, a.y, a.name, ps)"),
            r#"[1,1.5,"a",[{"x":11,"y":3.0,"name":"a"},{"x":12,"y":2.5,"name":"b"}]]"#,
        ),
        // Somebody else has the list, or the record.
        (
            format!("{p} let qs = ps; let first = ps[0]; ps[-1].x -= 5; ps[0].y /= 4.0; ps[0].y %= 0.25; (qs[1].x, first.y, ps[-2].y, ps[1].x)"),
            "[2,1.5,0.125,-3]",
        ),
        (format!("{q} let whole = ps[1]; ps[1].x = 7; let f = |n: Int| n + whole.x; (f(1), whole, ps[1].x)"), r#"[3,{"x":2},7]"#),
        // Every way to change a whole number, and the ones that fail leave it.
        (format!("{q} ps[0].x += 6; ps[0].x %= 4; ps[0].x *= -3; ps[0].x -= 1; ps[0].x /= 2; ps[0].x"), "-5"),
        (
            format!("{q} ps[0].x = 9223372036854775807; (try {{ ps[0].x += 1 }}, try {{ ps[0].x *= 2 }}, try {{ ps[0].x /= 0 }}, ps[0].x)"),
            r#"[{"Err":"9223372036854775807 + 1 does not fit in Int"},{"Err":"9223372036854775807 * 2 does not fit in Int"},{"Err":"9223372036854775807 / 0: division by zero"},9223372036854775807]"#,
        ),
        // The fields are read again in each turn, and a variable with the same name inside is another one.
        (format!("{q} let mut sum = 0; for i in 0..2 {{ let a = ps[i]; ps[i].x += a.x * 10; sum += a.x; }} (sum, ps[0].x, ps[1].x)"), "[3,11,22]"),
        (format!("{q} let a = ps[0]; let b = if a.x > 0 {{ let a = ps[1]; ps[1].x = 30; a.x + 100 }} else {{ 0 }}; (a.x, b, ps[1].x)"), "[1,102,30]"),
        (format!("{q} let mut i = 0; let a = ps[i]; i += 1; let b = ps[i]; ps[i].x = a.x + b.x + 10; ps[1].x"), "13"),
        // Fields that own memory, records inside of records, and what does not come from a list.
        (
            "struct P { x: Int, tags: [Str] } let mut ps = [P { x: 1, tags: [\"a\"] }]; let a = ps[0]; ps[0].tags.push(\"b\"); ps[0].x = 5; \
             (a.tags, a.x, ps[0].tags, ps[0].x)"
                .to_string(),
            r#"[["a"],1,["a","b"],5]"#,
        ),
        (
            "struct In { n: Int } struct Out { a: In, k: Int } let mut os = [Out { a: In { n: 1 }, k: 2 }]; let o = os[0]; \
             os[0].k += o.a.n + o.k; os[0].a.n = 7; (o.a, o.k, os[0].a.n, os[0].k)"
                .to_string(),
            r#"[{"n":1},2,7,5]"#,
        ),
        (
            "struct P { x: Int, y: Int } fn make(n: Int) -> P { P { x: n, y: n * 2 } } let p = make(4); let mut total = 0; \
             for i in 0..3 { let r = make(i); total += r.x * r.y + p.y; } (total, p.x + p.y)"
                .to_string(),
            "[34,12]",
        ),
        ("struct P { x: Int, s: Str } let ps = [P { x: 1, s: \"one\" }]; let p = ps[-1]; let mut out = \"\"; out += p.s + f\"{p.x}\"; out + p.s".to_string(), "one1one"),
        // A map of records and a list of tuples go the general way.
        (
            "struct P { x: Int } let mut m: {Int: P} = {:}; m[0] = P { x: 1 }; m[5] = P { x: 2 }; m[5].x += 40; let a = m[0]; m[0].x = 9; \
             (a.x, m[0].x, m[5].x)"
                .to_string(),
            "[1,9,42]",
        ),
        ("let mut ts = [(1, 2.0), (3, 4.0)]; let t = ts[1]; ts[1].0 = 9; ts[0].1 += 0.5; (t.0, t.1, ts)".to_string(), "[3,4.0,[[1,2.5],[9,4.0]]]"),
        // Where there is no such item, the place is the same as before.
        (format!("{q} let a = ps[3]; a.x"), "R002 no item 3 in a list of 2 | ps[3]"),
        (format!("{q} let i = -3; ps[i].x"), "R002 no item -3 in a list of 2 | ps[i]"),
        (format!("{q} ps[0].x += 1; ps[2].x += 1; ps"), "R002 no item 2 in a list of 2 | ps[2].x"),
    ] {
        assert_eq!(show(&source), want, "{source}");
    }
}

/// A Float that is written in the program is part of its instruction. Zero keeps its sign, and what is not a number compares as
/// before, from both sides.
#[test]
fn floats_next_to_a_written_number() {
    for (source, want) in [
        (
            "let z = 0.0; let m = -z; (z - 0.0, m - 0.0, z + 0.0, m + 0.0, 0.0 + m, 1.0 / (m - 0.0), 1.0 / (z - 0.0), 2.0 * m, m * -2.0, \
             m / 3.0, 3.0 / m, z * 1e308 * 10.0)",
            r#"[0.0,-0.0,0.0,0.0,0.0,"-inf","inf",-0.0,0.0,-0.0,"-inf",0.0]"#,
        ),
        (
            "let z = 0.0; let n = z / z; let one = 1.0; (n < 1.0, n > 1.0, 1.0 < n, 1.0 > n, n == 1.0, n != 1.0, 1.0 != n, !(n < 1.0), \
             !(1.0 <= n), n >= 1.0, one < 1.5, 1.5 < one, one <= 1.0, 1.0 >= one, one == 1.0, 2.0 != one)",
            "[false,false,false,false,false,true,true,true,true,false,true,false,true,true,true,true]",
        ),
        (
            "let z = 0.0; let n = z / z; let mut hits = 0; for x in [0.5, 1.0, 1.5, n] { if x < 1.0 { hits += 1; } \
             if 1.0 < x { hits += 10; } if !(x <= 1.0) { hits += 100; } if x >= 1.0 { hits += 1000; } while x > 9.0 { hits += 1; } } hits",
            "2211",
        ),
        (
            "let xs = [4.0, 2.0, 0.0, -0.0, -1.0, 1e308]; (xs.map(|x| x.sqrt()), xs.map(|x| x - 1.5), xs.map(|x| 1.5 - x), \
             xs.map(|x| x / 0.1), xs.map(|x| 0.1 / x), xs.map(|x| x * 3), xs.map(|x| x + 1 - 2))",
            r#"[[2.0,1.4142135623730951,0.0,-0.0,"NaN",1e+154],[2.5,0.5,-1.5,-1.5,-2.5,1e+308],[-2.5,-0.5,1.5,1.5,2.5,-1e+308],[40.0,20.0,0.0,-0.0,-10.0,"inf"],[0.025,0.05,"inf","-inf",-0.1,1e-309],[12.0,6.0,0.0,-0.0,-3.0,"inf"],[3.0,1.0,-1.0,-1.0,-2.0,1e+308]]"#,
        ),
        (
            "let ns = [0, 1, -1, 9007199254740993, -9223372036854775807]; (ns.map(|n| n.float()), ns.map(|n| n.float().sqrt()), ns.map(|n| n + 0.5))",
            r#"[[0.0,1.0,-1.0,9007199254740992.0,-9.223372036854776e+18],[0.0,1.0,"NaN",94906265.62425156,"NaN"],[0.5,1.5,-0.5,9007199254740992.0,-9.223372036854776e+18]]"#,
        ),
        // The register of the result had a text or a list before.
        ("let x = 2.0; let y = 16; let mut s = [\"a\"]; let mut l = [[1]]; s[0] = f\"{x.sqrt()}\"; l[0] = [y.float().sqrt().floor()]; (s, l)", r#"[["1.4142135623730951"],[[4]]]"#),
        (
            "fn f(x: Float) -> Float { if x > 100.0 { return x; } f(x * 2.0 + 1.0) } (f(0.5), f(-0.0 * 1.0), (0..20).fold(1.0, |a, i| a * 1.5 - i.float() / 4.0))",
            "[191.0,127.0,11.0]",
        ),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

/// A map is asked for a key and gets a new value for it right after, without looking for the key twice. Whatever happened in
/// between, the value goes to that key, in the map that is named.
#[test]
fn a_key_that_was_just_asked_for() {
    for (source, want) in [
        (
            "let mut m: {Str: Int} = {:}; for w in \"b a b c a b\".words() { m[w] = m.get(w).or(0) + 1; } \
             let mut n: {Str: Int} = {\"b\": 7, \"a\": 8}; let got = m.get(\"b\").or(0); n[\"b\"] = got * 10; let seen = m.get(\"a\"); \
             n[\"zz\"] = 1; n[\"a\"] += 100; (m, n, seen, m[\"c\"], n[\"b\"])",
            r#"[{"b":3,"a":2,"c":1},{"b":30,"a":108,"zz":1},2,1,30]"#,
        ),
        // The key moved, or is gone, since it was found.
        (
            "let mut m: {Str: Int} = {\"a\": 1, \"b\": 2, \"c\": 3}; let x = m.get(\"c\").or(0); m.remove(\"a\"); m[\"c\"] = x + 10; \
             m[\"a\"] = 0; let y = m.get(\"zz\").or(-1); m[\"zz\"] = y; (m, m.keys())",
            r#"[{"b":2,"c":13,"a":0,"zz":-1},["b","c","a","zz"]]"#,
        ),
        // The key and what stands for a missing value are the same variable.
        (
            "let mut m: {Int: Int} = {:}; let x = 5; m[x] = m.get(x).or(x) + 1; m[x] = m.get(x).or(x) + 1; let k = 7; \
             m.insert(k, m.get(k).or(k)); m.insert(5, 0); (m, m.get(7), m.get(8))",
            r#"[{"5":0,"7":7},7,null]"#,
        ),
        // Two maps that share their entries until one changes.
        (
            "let mut a: {Str: Int} = {\"k\": 1, \"q\": 2}; let mut b = a; let v = a.get(\"q\").or(0); b[\"q\"] = v + 5; \
             a[\"k\"] = b.get(\"k\").or(0) + 1; (a, b)",
            r#"[{"k":2,"q":2},{"k":1,"q":7}]"#,
        ),
        // Keys that are made for the occasion, and places inside of a value of the map.
        (
            "let mut m: {Str: Int} = {:}; for i in 0..5 { m[f\"key{i}\"] = i; m[\"x\" + f\"{i % 2}\"] = i; } let mut total = 0; \
             for i in 0..5 { total += m[f\"key{i}\"]; } (total, m.len(), m.keys()[..4], m[\"x1\"])",
            r#"[10,7,["key0","x0","key1","x1"],3]"#,
        ),
        (
            "let mut m: {Str: [Int]} = {:}; for i in 0..6 { let k = f\"k{i % 2}\"; if !m.has(k) { m[k] = []; } m[k].push(i); \
             m[k + \"\"] += [i * 10]; } m",
            r#"{"k0":[0,0,2,20,4,40],"k1":[1,10,3,30,5,50]}"#,
        ),
        (
            "let mut m: {Str: {Str: Int}} = {\"o\": {\"i\": 1}}; m[\"o\"][\"i\"] += 5; m[\"o\"][\"j\"] = 2; let got = m[\"o\"].get(\"i\").or(0); \
             m[\"p\"] = {\"q\": got}; (m, try { m[\"none\"][\"i\"] += 1 })",
            r#"[{"o":{"i":6,"j":2},"p":{"q":6}},{"Err":"no key \"none\" in {o, p}"}]"#,
        ),
        // The value reads the key last, and the place still has it after that.
        (
            "fn tag(s: Str) -> Str { s + \"!\" } let mut m: {Str: Str} = {:}; for w in \"a b a\".words() { m[w] = tag(w); } \
             let k = \"zz\" + \"y\"; m[k] = tag(k); let mut ls: {Str: [Str]} = {:}; \
             for w in \"x y x\".words() { if !ls.has(w) { ls[w] = [w]; } else { ls[w].push(w + w); } } \
             let mut xs = [[1], [2]]; let i = 1; xs[i] = xs[i] + [i]; xs[i].push(i * 10); (m, ls, xs)",
            r#"[{"a":"a!","b":"b!","zzy":"zzy!"},{"x":["x","xx"],"y":["y"]},[[1],[2,1,10]]]"#,
        ),
        (
            "let mut m: {Str: Int} = {:}; for w in \"q w q\".words() { let key = w + \"_\"; m[key] = m.get(key).or(0) + key.len(); \
             m.insert(key + \"2\", key.len()); } let mut grid = [[0, 0], [0, 0]]; \
             for i in 0..2 { for j in 0..2 { grid[i][j] = i * 10 + j; grid[j][i] += i; } } (m, grid)",
            r#"[{"q_":4,"q_2":2,"w_":2,"w_2":2},[[0,2],[10,12]]]"#,
        ),
        ("let m: {(Int, Str): Bool} = {(1, \"a\"): true}; (m[(1, \"a\")], m.get((2, \"a\")), try { m[(1, \"b\")] })", r#"[true,null,{"Err":"no key (1, \"b\") in {(1, \"a\")}"}]"#),
        ("let mut m: {Str: Int} = {\"a\": 1}; m[\"b\"] += 1; m", "R002 no key \"b\" in {a} | m[\"b\"]"),
        ("let m: {Str: Int} = {\"a\": 1, \"bb\": 2}; let k = \"c\"; m[k] + 1", "R002 no key \"c\" in {a, bb} | m[k]"),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
}

/// A whole number in a text has the digits that Rust gives it, for every count of digits and both signs.
#[test]
fn whole_numbers_in_a_text() {
    let mut numbers = vec![0i64, 7, 9, 10, 11, 99, 100, 101, 999, 1000, 4096, 65535, 1234567, 99999999, 100000000];
    numbers.extend((0..=18).flat_map(|n| [10i64.pow(n) - 1, 10i64.pow(n), 10i64.pow(n) + 1, 7 * 10i64.pow(n) + 5]));
    numbers.extend([i64::MAX, i64::MAX - 1, i64::MAX / 10]);
    for x in numbers {
        let source = format!("let a = {x}; let b = -a; let c = -1 - a; f\"{{a}} {{b}}|{{c}}{{a}}\"");
        assert_eq!(show(&source), format!("{x} {}|{}{x}", -x, -1 - x), "{source}");
    }
    assert_eq!(show("let a = -9223372036854775807 - 1; f\"<{a}>\" + f\"{a}\""), "<-9223372036854775808>-9223372036854775808");
}

/// A loop over a list of records that only reads fields of each record does not share the records. It sees the list as it was
/// when it began, stops and goes on like any loop, and counts the same steps.
#[test]
fn loops_over_records_that_read_fields() {
    let s = "struct S { region: Str, units: Int, price: Float, tags: [Str] } let ss = [S { region: \"n\", units: 3, price: 1.5, tags: [\"a\"] }, \
             S { region: \"s\", units: 5, price: 2.0, tags: [] }, S { region: \"n\", units: 7, price: 0.5, tags: [\"b\", \"c\"] }];";
    let p = "struct P { x: Int, name: Str } let mut ps = [P { x: 1, name: \"a\" }, P { x: 2, name: \"b\" }, P { x: 3, name: \"c\" }];";
    let mut counted = vec![];
    for (source, want) in [
        (
            format!(
                "{s} (ss.map(|s| s.units).sum(), ss.map(|s| s.units.float() * s.price + s.price), ss.group_by(|s| s.region).keys(), \
                 ss.sort_by(|s| -s.price).map(|s| s.units), ss.count(|s| s.units > 3), ss.any(|s| s.region == \"s\"), \
                 ss.all(|s| s.tags.len() > 0), ss.flat_map(|s| s.tags), \
                 ss.filter_map(|s| if s.units > 3 {{ Some(s.region + s.region) }} else {{ None }}), ss.min_by(|s| s.price).map(|s| s.units), \
                 ss.max_by(|s| s.units).map(|s| s.price), ss.partition(|s| s.price > 1.0).0.len())"
            ),
            r#"[15,[6.0,12.0,4.0],["n","s"],[5,3,7],2,true,false,["a","b","c"],["ss","nn"],7,0.5,2]"#,
        ),
        // The list changes inside of the loop, which goes on over what it was, and leaves in every way.
        (
            format!(
                "{p} let mut out = \"\"; let mut sum = 0; for p in ps {{ if p.x == 2 {{ ps[0].x = 100; ps.push(P {{ x: 9, name: \"z\" }}); continue; }} \
                 sum += p.x; out += p.name + p.name; }} let mut seen: [Str] = []; \
                 for p in ps {{ if p.x > 5 {{ seen.push(p.name); if seen.len() == 2 {{ break; }} }} }} (sum, out, seen, ps.len())"
            ),
            r#"[4,"aacc",["a","z"],4]"#,
        ),
        (
            format!(
                "{p} fn first(ps: [P], min: Int) -> Str {{ for p in ps {{ if p.x >= min {{ return p.name; }} }} \"none\" }} let none: [P] = []; \
                 (first(ps, 3), first(ps, 9), first(none, 0), ps.map(|p| {{ if p.x > 2 {{ return p.name; }} f\"{{p.x}}\" }}), none.map(|p| p.x), \
                 none.any(|p| p.x > 0), none.all(|p| p.x > 0))"
            ),
            r#"["c","none","none",["1","2","c"],[],false,true]"#,
        ),
        // The item as a whole, inside of another lambda, more than once, and in two loops at a time.
        (
            format!(
                "{p} (ps.map(|p| (p, p.x))[0], ps.map(|p| [1, 2].map(|n| n + p.x)), ps.map(|p| p.x * p.x + p.x), \
                 ps.map(|p| ps.count(|q| q.x <= p.x)), ps.fold(0, |a, p| a + p.x), ps.find(|p| p.x > 1).map(|p| p.name), \
                 ps.position(|p| p.x > 1), ps.filter(|p| p.x % 2 == 1).map(|p| p.name))"
            ),
            r#"[[{"x":1,"name":"a"},1],[[2,3],[3,4],[4,5]],[2,6,12],[1,2,3],6,"b",1,["a","c"]]"#,
        ),
        (
            format!("{p} ps[1].x = 0; (try {{ ps.map(|p| 10 / p.x) }}, try {{ ps.all(|p| 4 / p.x > 1) }}, try {{ for p in ps {{ let q = 6 / p.x; }} }})"),
            r#"[{"Err":"10 / 0: division by zero"},{"Err":"4 / 0: division by zero"},{"Err":"6 / 0: division by zero"}]"#,
        ),
        (
            "struct In { v: [Int] } struct Out { a: In, k: Int } let os = [Out { a: In { v: [1, 2] }, k: 3 }, Out { a: In { v: [] }, k: 4 }]; \
             let mut total = 0; for o in os { for n in o.a.v { total += n * o.k; } total += o.k; } \
             (total, os.map(|o| o.a.v.len() + o.k), os.sort_by(|o| o.a.v.len()).map(|o| o.k), os.group_by(|o| o.k % 2).len())"
                .to_string(),
            "[16,[5,4],[4,3],2]",
        ),
        (
            "struct P { x: Int, y: Int } let ps = (0..5).map(|i| P { x: i, y: i * i }); let mut acc = 0; \
             for p in ps { for q in ps { if q.x > p.x { break; } acc += p.y - q.y; } } let ts = [(1, \"a\"), (2, \"b\")]; \
             (acc, ts.map(|t| t.0), ts.any(|t| t.1 == \"b\"))"
                .to_string(),
            r#"[80,[1,2],true]"#,
        ),
    ] {
        assert_eq!(show(&source), want, "{source}");
        counted.push(tanda_vm::run_counted(&compiled(&source), &Memory::default(), &Limits::default()).1);
    }
    // What each of them costs is the same on every computer, and whatever the machine does to be fast.
    assert_eq!(counted, [37, 7, 12, 39, 6, 12, 33]);
}

/// A value is added at the end of a list where the list is, unless somebody else has it too. The limit is the same on both ways.
#[test]
fn lists_that_grow() {
    for (source, want) in [
        ("let a = [1, 2]; let mut b = a; for i in 0..40 { b.push(i); } let c = b; b.push(7); (a, b.len(), c.len(), b[-1], c[-1])", "[[1,2],43,42,7,39]"),
        ("let mut rows: [[Str]] = []; for i in 0..5 { let mut row = [f\"r{i}\"]; row.push(\"x\"); rows.push(row); } (rows[4], rows.len())", r#"[["r4","x"],5]"#),
        ("let words = (0..40).map(|i| f\"w{i}\"); let longer = words.map(|w| w + w); (words[39], longer[39], longer.len())", r#"["w39","w39w39",40]"#),
    ] {
        assert_eq!(show(source), want, "{source}");
    }
    let limits = Limits { items: 100, ..Limits::default() };
    let with = |source: &str| run(&compiled(source), &Memory::default(), &limits).map(|value| tanda_std::text(&value)).map_err(|e| e.msg);
    assert_eq!(with("let mut xs: [Int] = []; for i in 0..100 { xs.push(i); } xs.len()"), Ok("100".into()));
    assert_eq!(with("let mut xs: [Int] = []; for i in 0..101 { xs.push(i); } xs.len()"), Err("a list of more than 100 values".into()));
    assert_eq!(with("(0..100).map(|i| i * 2).len()"), Ok("100".into()));
    assert_eq!(with("(0..100).map(|i| i * 2).map(|i| [i]).flat_map(|l| l + l).len()"), Err("a list of more than 100 values".into()));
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
