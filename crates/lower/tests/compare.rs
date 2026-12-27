//! Programs that run in the interpreter and as IR.
mod common;
use common::*;
use tanda_vm::Limits;

/// Runs a program with every limit of steps below what it takes, as far as there are few, and with few calls inside of each other.
fn everywhere(source: &str) {
    same_with(source, |out| {
        let steps = (0..out.steps.min(40)).chain((1..8).map(|part| out.steps * part / 8));
        let steps = steps.map(|steps| Limits { steps, ..Limits::default() });
        let depth = (0..4).map(|depth| Limits { depth, ..Limits::default() });
        let items = [2, 5, 40].map(|items| Limits { items, ..Limits::default() });
        let bytes = [3, 6000].map(|bytes| Limits { bytes, ..Limits::default() });
        steps.chain(depth).chain(items).chain(bytes).collect()
    });
}

/// `PROGRAM=file cargo test -p tanda-lower --test compare one -- --nocapture`
#[test]
fn one() {
    let Some(file) = std::env::var_os("PROGRAM") else { return };
    let source = std::fs::read_to_string(file).unwrap();
    deep(|| {
        let program = compiled(&source);
        println!("{}", tanda_ir::print(&tanda_lower::lower(&program, &program.main).unwrap().module));
    });
    println!("{:?}", same(&source));
}

/// The numbers and texts of the tests of steps, in `crates/vm/tests/steps.rs`
const DATA: &str = "fn even(n: Int) -> Bool { n % 2 == 0 }
fn same(n: Int) -> Int { n }
let xs = (0..100).sort(); let t = \"x\".repeat(5000); let m = xs[..40].map(|x| (x, x)).to_map(); let j: Json = xs;\n";

#[test]
fn everything_that_costs() {
    for source in [
        "same(1); same(same(1));",
        "let f = |x: Int| x; f(1) + f(2)",
        "let f = same; f(1)",
        "for x in xs { }",
        "for c in \"añb\" { print(c); }",
        "for (k, v) in m { print(k + v); }",
        "for pair in m { print(pair); }",
        "for x in j { print(x); }",
        "for x in xs { if x == 5 { break; } }",
        "for x in xs { if x > 5 { continue; } print(x); }",
        "for x in 5..5 { }",
        "for x in 0..=5 { print(x); }",
        "let r = 0..=5; for x in r { print(x); } r",
        "let mut n = 0; while n < 10 { n += 1; }",
        "let mut n = 0; loop { n += 1; if n == 10 { break; } } n",
        "let mut n = 0; while n < 10 { n += 1; if n > 3 { continue; } } n",
        "while false { }",
        "let mut n = 0; while even(n) { n += 1; } n",
        "let b = t.bytes(); (b.get(1), b.int_be(0, 2), b.int_le(0, 2), b.len(), b.get(9000))",
        "xs.map(|x| x)",
        "xs.map(same)",
        "let f = |x: Int| x + 1; xs.map(f)",
        "xs.map(|x| same(x))",
        "(0..50).map(|x| x * 2)",
        "xs.par_map(|x| x)",
        "xs.par_map(same)",
        "(0..50).par_map(|x| x)",
        "xs.filter(even)",
        "xs.any(|x| x == 9)",
        "xs.all(|x| x < 9)",
        "(xs.any(|x| x < 0), xs.all(|x| x >= 0))",
        "xs.find(|x| x == 9)",
        "xs.find(|x| x == 900)",
        "xs.position(|x| x == 9)",
        "(0..50).position(|x| x == 9)",
        "xs.count(|x| x % 7 == 1)",
        "xs.each(|x| { print(x); });",
        "xs.fold(0, |a, x| a + x)",
        "xs.fold(\"\", |a, x| a + str(x))",
        "xs.fold([0], |a, x| a + [x])",
        "xs.filter_map(|x| if even(x) { Some(x) } else { None })",
        "xs.filter_map(|x| if even(x) { Some(str(x)) } else { None })",
        "xs.flat_map(|x| [x, x])",
        "[0, 1].flat_map(|x| xs)",
        "xs.sort_by(|x| -x)",
        "(0..64).sort_by(|x| x % 5)",
        "xs.min_by(|x| -x)",
        "xs.max_by(same)",
        "xs.group_by(|x| x % 3)",
        "xs.partition(even)",
        "Some(1).map(|x| x)",
        "Some(1).map(same)",
        "let n: Option<Int> = None; n.map(same)",
        "Some(1).and_then(|x| Some(x))",
        "let u = t + \"a\"; u.len()",
        "let u = \"a\" + (t + t); u.len()",
        "let mut u = \"\"; u += t; u += t + t; u.len()",
        "let mut u = t; u = u + \"a\" + t; u.len()",
        "let mut r = {a: \"\"}; r.a += t + t; r.a += t; r.a.len()",
        "let mut r = {a: [0]}; r.a += xs + xs; r.a += [1]; r.a += r.a; r.a.len()",
        "[1] + xs + [2]",
        "let mut ys = [1]; ys += xs; ys += [1, 2]; ys += ys; ys",
        "let mut u = \"\"; for i in 0..200 { u += \"0123456789\"; } u",
        "let u = f\"{t}{t}\"; u.len()",
        "let u = t[1000..4000]; u.len()",
        "xs[..64]",
        "let ys: [Int] = 0..100; ys",
        "let k: Json = xs; k",
        "let k: Json = t; k.str().len()",
        "let k: Json = [t, t]; k.list().len()",
        "(t == t, t == \"a\", xs < xs[..64], xs == xs, t < \"y\", t != t)",
        "assert xs == xs;",
        "let mut ys = xs; ys.push(1); (ys.pop(), ys.pop(), ys.len())",
        "(xs.len(), xs.first(), xs.get(3), xs.get(-3), xs.get(500), xs.is_empty(), xs.last())",
        "(m.len(), m.get(1), m.has(1), m.get(1).or(2), m[1], m.get(500).or(3))",
        "let mut n = m; n.insert(1, 2); n[3] = 4; n[99] = 5; n",
        "(t.len(), t.upper().len(), t.contains(t), xs.sum(), xs.take(50), m.keys())",
        "let mut ys = xs; ys.extend(xs); ys.insert(0, 1); ys.remove(0); ys",
        "let mut n = m; n.remove(1); n",
        "print(t); print(xs); print(m); print(j); print((1, \"a\")); print(());",
        "let r = try { same(1); xs[500] }; r",
        "let r = try { for x in xs { 1 / (x - 9); } }; r",
        "let mut o: {Str: Str} = {:}; let r = try { o[\"a\"] += t }; r",
    ] {
        everywhere(&format!("{DATA}{source}"));
    }
}

#[test]
fn whole_numbers() {
    let min = "let min = -9223372036854775807 - 1; let max = 9223372036854775807;";
    for source in [
        "max + 1",
        "1 + max",
        "-1 + min",
        "min + -1",
        "min - 1",
        "max - -1",
        "min - max",
        "max - min",
        "max * 2",
        "2 * max",
        "max * min",
        "-min",
        "--max",
        "1 / 0",
        "let z = 0; 5 / z",
        "let z = 0; 5 % z",
        "7 % 0",
        "min / -1",
        "min % -1",
        "let n = -1; min / n",
        "let n = -1; min % n",
        "let n = -1; 7 / n",
        "7 / -2",
        "-7 / 2",
        "-7 % 2",
        "7 % -2",
        "let n = -2; (7 / n, 7 % n, -7 / n, -7 % n)",
        "max + 5000000000",
        "5000000000 + max",
        "min - 5000000000",
        "let mut x = max; x += 1;",
        "let mut x = min; x -= 1;",
        "let mut x = min; x -= -1; x += -5;",
        "let mut x = max; x *= 2;",
        "let mut x = 1; x /= 0;",
        "let mut x = 1; x %= 0;",
        "let mut p = {x: max}; p.x += 1;",
        "let mut p = [max]; p[0] -= -1;",
        "let mut p = [min]; p[0] /= -1;",
        "let mut p = {:}; p[\"a\"] = max; p[\"a\"] += 1;",
        "0..=max",
        "for i in 0..=max { }",
        "let xs = [1, 2]; xs[0..=max]",
        "for i in max - 1..max { print(i); }",
        "min.abs()",
        "max.abs()",
        "(-5).abs()",
        "(min(3, 4), max(3, 4), min(4, 3), max(4, 3))",
        "min..max",
        "(min..max).sum()",
        "max.float()",
        "(1 < 2, 2 <= 2, 3 > 4, 4 >= 4, 5 == 5, 5 != 5)",
        "true < false",
        "(true <= true, false > true, true == true, true != false)",
        "3 * 4 - 2 * 5 + 7 / 2 % 2",
    ] {
        same(&format!("{min}\n{source}"));
    }
}

#[test]
fn floats() {
    let data = "let nan = 0.0 / 0.0; let inf = 1.0 / 0.0; let x = 1.5; let z = 0.0; let n = 3;";
    for source in [
        "(x + 1.0, x - 0.1, x * 3.0, x / 7.0, x % 0.4, -x, -z, 1.0 / -z)",
        "(nan == nan, nan != nan, nan < 1.0, nan > 1.0, nan <= 1.0, nan >= 1.0, !(nan < 1.0))",
        "if nan < 1.0 { 1 } else if !(nan >= 1.0) { 2 } else { 3 }",
        "(nan, 1.0) == (nan, 1.0)",
        "([nan] < [nan], (nan, 1) <= (nan, 1), (1, nan) < (2, nan), [1.0] >= [nan], [z] == [-z])",
        "(x.sqrt(), (-x).sqrt(), (-x).abs(), n.float(), n + x, x * n, x.floor(), x.round(), x.pow(2.0), x.sin())",
        "inf.floor()",
        "nan.round()",
        "let mut y = x; y += 1; y *= 2.0; y -= 0.5; y /= 3.0; y %= 0.3; y",
        "[nan, inf, -inf, z, -z, x].sort()",
        "[3.0, nan, 1.0].min_by(|x| x)",
        "(min(nan, 1.0), max(1.0, nan), min(z, -z))",
        "let j: Json = nan; j",
        "let j: Json = x; j == 1.5",
        "f\"{x} {nan} {inf} {z:.2} {x:>8}\"",
        "let mut p = {x: 1.0, y: 2.0}; p.x += p.y; p.y = p.x * p.x; p",
    ] {
        same(&format!("{data}\n{source}"));
    }
}

#[test]
fn places_that_change() {
    let data = "struct P { x: Int, name: Str, tags: [Str] }
let p = P { x: 1, name: \"a\", tags: [\"t\"] }; let mut q = p; let mut ps = [p, p, p]; let mut grid = [[1, 2], [3, 4]];
let mut m = {\"a\": [1], \"b\": [2, 3]}; let mut deep = {k: {\"x\": [p]}, n: (1, \"b\", [p])};\n";
    for source in [
        "q.x = 5; q.name = \"b\"; q.tags = []; (p, q)",
        "q.tags.push(\"u\"); q.tags[0] = \"v\"; q.name += \"c\" + q.name; (p, q)",
        "ps[1].x += 5; ps[1].name = \"z\"; ps[-1].tags.push(\"w\"); ps[0] = ps[2]; (p, ps)",
        "ps[1].tags[0] += \"more\"; ps[2].tags += [\"a\", \"b\"] + ps[1].tags; ps[2].tags += ps[2].tags; ps",
        "ps[5].x = 1;", "ps[-4].name = f\"{q.name}\";", "ps[1].tags[1] = \"a\";", "ps[9].tags[9] += \"a\";",
        "let r = try { ps[9].name += \"abc\"; }; (r, ps)",
        "grid[0][1] = 9; grid[1] = grid[0]; grid[1][0] -= 7; let mut other = grid; other[0].push(5); (grid, other)",
        "grid[0] = [grid[1][0], grid[0][1]]; grid[grid[0].len() - 1][0] = grid[0][0]; grid",
        "m[\"a\"] = [5]; m[\"c\"] = m[\"b\"]; m[\"b\"].push(7); m[\"b\"][0] = 1; m[\"b\"] += [1]; m",
        "m[\"z\"].push(1);", "m[\"b\"][5] = 1;", "let r = try { m[\"z\"][0] = 1 }; (r, m)", "m.insert(\"a\", m[\"b\"]); m.remove(\"b\"); m",
        "deep.k[\"x\"][0].name = \"new\"; deep.k[\"y\"] = []; deep.n.2[0].tags.push(\"n\"); deep.n.0 *= 3; deep.n.1 += \"c\"; (deep, p)",
        "let mut xs = [1, 2, 3]; let ys = xs; xs.insert(1, 9); xs.remove(-1); xs.pop(); (xs, ys)",
        "let mut xs = [\"a\"]; xs.push(xs[0]); xs.insert(0, xs[1]); xs.extend(xs); xs[0] = xs[1] + xs[2]; xs",
        "let mut xs: [Int] = []; (xs.pop(), xs.remove(0))", "let mut xs = [1]; xs.insert(5, 1);",
        "let mut xs = [\"a\", \"b\"]; (xs.pop(), xs.pop(), xs.pop(), xs)",
        "let mut x = 1; let y = x + { x = 5; x } + x; (x, y)", "let mut x = 1; x += { x = 5; 1 }; x",
        "let mut s = \"a\"; let u = s + { s = \"b\"; s } + s; (s, u)", "let mut s = \"a\"; s += { s = \"b\"; s }; s = s + s; s",
        "let mut xs = [1, 2]; xs[{ xs = [7, 8, 9]; 2 }] = xs.len(); xs", "let mut xs = [1, 2]; let y = xs[{ xs = [7]; 0 }]; (y, xs)",
        "let mut xs = [[1]]; xs[0] = xs[0] + [2]; let ys = xs; xs[0] += [3]; (xs, ys)",
        "let mut j = \"{\\\"a\\\": [1, {\\\"b\\\": 2}]}\".json(); j[\"a\"][1][\"b\"] = 5; j[\"c\"] = \"x\"; j.set(\"d\", 1); j.remove(\"c\"); j",
        "let mut j = \"[1]\".json(); j[0] = j; j[0][0] = j; j[3] = 1;", "let mut js: [Json] = [1, \"a\"]; js[1] = js[0]; js[0] = \"b\"; js",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

/// Data may have 256 levels, and data around the place counts.
#[test]
fn deep_data() {
    let data = "let mut j: Json = 1; for _ in 0..255 { let k: Json = [j]; j = k; } let mut js: [Json] = [1, \"b\"]; let mut r = {j: js, one: js[0]};\n";
    for source in [
        "js[0] = j; js",
        "js[0] = j[0]; js.len()",
        "js[0] = [j]; js",
        "r.one = [j]; r.one.list().len()",
        "r.j[1] = j; r",
        "r.j[1] = j[0]; r.j.len()",
        "js[0].set(\"a\", 1);",
        "let mut o = \"{}\".json(); o[\"a\"] = j; o",
        "let mut o = \"{}\".json(); o.set(\"a\", j[0]); o.set(\"b\", j);",
        "let mut os = [\"{}\".json()]; os[0].set(\"a\", j[0]);",
        "let mut os = [\"{}\".json()]; os[0].set(\"a\", j[0][0]); os.len()",
        "let mut m = {\"a\": js}; m[\"a\"][0] = j;",
        "let x: Json = [[j]]; x",
        "let x: Json = {a: j}; x",
        "js[5] = j;",
        "js.push(j); js.len()",
        "let x: Json = js; js[0] = x; js[1] = js[0]; js",
        "let mut m: {Str: Json} = {:}; m[\"a\"] = j; m.len()",
        "let mut m = {\"a\": js}; m[\"a\"][0] = [j];",
        "let mut m = {\"a\": {xs: js}}; m[\"a\"].xs[0] = j; m.len()",
        "let o: Json = {a: 1}; let mut m = {\"a\": [o]}; m[\"a\"][0][\"a\"] = j[0]; m.len()",
        "let o: Json = {a: 1}; let mut m = {\"a\": [o]}; m[\"a\"][0][\"a\"] = j;",
        "let o: Json = [[1]]; let mut xs = [o]; xs[0][0][0] = j[0][0]; xs.len()",
        "let o: Json = [[1]]; let mut xs = [o]; xs[0][0][0] = j[0];",
        "let o: Json = {b: 1}; let mut m: {Str: Json} = {\"a\": o}; m[\"a\"].set(\"b\", j[0]); m[\"a\"].set(\"b\", j);",
        "let (_, mut t) = (1, (js, 1)); t.0[0] = j; t.0.len()",
    ] {
        same(&format!("{data}{source}"));
    }
}

#[test]
fn errors_and_try() {
    let data = "struct P { x: Int, name: Str }
fn bad(n: Int) -> Str { if n > 2 { fail(f\"no {n}\") } else { f\"good {n}\" } }
fn half(n: Int) -> Option<Int> { if n % 2 == 0 { Some(n / 2) } else { None } }
fn quarter(n: Int) -> Option<Int> { let h = half(n)?; Some(half(h)?) }
fn text(n: Int) -> Result<Str, Str> { if n > 0 { Ok(f\"t{n}\") } else { Err(f\"e{n}\") } }
fn both(n: Int) -> Result<(Str, [Str]), Str> { let a = text(n)?; let list = [a, text(n - 1)?]; Ok((a, list)) }
let list = [\"a\", \"b\"]; let p = P { x: 1, name: \"p\" };\n";
    for source in [
        "bad(1) + bad(2) + bad(3)", "[bad(1), bad(5)]", "(p, bad(1), bad(4), list)", "{a: list, b: P { x: 1, name: bad(9) }}",
        "f\"{bad(1)} {list} {bad(3)}\"", "let t = f\"{bad(1)}\"; let xs = [t, t]; xs[2]", "let r = try { bad(1) }; let s = try { bad(3) }; (r, s)",
        "let mut n = 0; let mut s = \"x\"; let r = try { n += 1; s += \"y\"; let mine = [s, s]; n = 5; bad(n); s += \"z\"; mine }; (n, s, r)",
        "let mut xs = [\"a\"]; let r = try { xs.push(\"b\"); try { xs.push(\"c\"); bad(7) }; xs.push(\"d\"); xs[9] }; (xs, r)",
        "let r = try { let a = try { bad(3) }; match a { Ok(x) => x, Err(e) => fail(e + \"!\") } }; r",
        "for i in 0..5 { let r = try { if i == 3 { break; } if i == 1 { continue; } bad(i) }; print(r); }",
        "fn f(n: Int) -> Str { let r = try { if n == 1 { return \"one\"; } bad(n) }; f\"{r}\" } (f(0), f(1), f(3))",
        "(quarter(8), quarter(6), quarter(5))", "(both(2), both(1), both(0))", "half(3)?", "text(0)?", "half(4)? + quarter(12)?",
        "text(-1).expect(\"it is gone\")", "half(3).expect(f\"it is {p.name}\")", "half(4).expect(\"x\")",
        "assert p.x == 2", "assert list == [\"a\"], \"why \" + p.name", "assert p.x > 1 && list.is_empty(), \"no\"", "assert p.x > 0; assert p.x == bad(3).len()",
        "assert p.name < \"a\", bad(3)", "fail(\"x\" + bad(0))", "let r = try { assert p.x > 5, \"small\"; }; r",
        "let f = |n: Int| bad(n); let r = try { f(3) }; let q = try { [1, 2, 3].map(f) }; (r, q)",
        "let r = try { (0..10).map(|i| bad(i)) }; r", "let r = try { list.map(|s| { let t = s + s; if t == \"bb\" { bad(3) } else { t } }) }; r",
        "let r = try { (0..5).sort_by(|i| bad(i)) }; r", "let r = try { (0..5).fold(list, |a, i| a + [bad(i)]) }; r",
        "let r = try { (0..5).flat_map(|i| [bad(i), \"x\"]) }; r", "let r = try { (0..5).par_map(|i| bad(i)) }; r",
        "let m = try { {\"a\": bad(1), bad(2): \"b\", \"c\": bad(3)} }; m",
        "fn deep(n: Int) -> [Int] { if n == 0 { [] } else { deep(n - 1) + [n] } } deep(5)", "fn down(n: Int) -> Int { down(n + 1) } try { down(0) }",
        "let mut n = 0; let r = try { while true { n += 1; if n > 3 { fail(\"\"); } } }; (n, r)",
        "let mut s = \"\"; let r = try { for c in \"héllo\" { s = s + c; if s.len() > 3 { bad(8); } } }; (s, r)",
        "let mut a = \"a\"; let mut b = \"b\"; for i in 0..4 { let r = try { a += b; if i % 2 == 0 { b = a; bad(i + 1); } b }; print((r, a, b)); }",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

#[test]
fn contracts() {
    let data = "fn add(xs: [Str], x: Str) -> [Str]
  requires !x.is_empty()
  requires xs.len() < 3
  ensures result.len() == xs.len() + 1
  ensures result.last() == Some(x) || x == \"odd\"
{ if x == \"early\" { return [x]; } if x == \"odd\" { return xs + [\"other\"]; } xs + [x] }
fn first(xs: [Str]) -> Option<Str> ensures result != Some(\"no\") { let x = xs.first()?; Some(x) }\n";
    for source in [
        "add([\"a\"], \"b\")",
        "add([], \"\")",
        "add([\"a\", \"b\", \"c\"], \"b\")",
        "add([], \"early\")",
        "add([\"a\"], \"early\")",
        "add([\"a\"], \"odd\")",
        "(first([]), first([\"a\"]))",
        "first([\"no\"])",
        "try { add([\"a\"], \"early\") }",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

#[test]
fn patterns() {
    let data = "enum Shape { Dot, Circle(Float), Named(Str, Shape2), Two(Str, Str) } enum Shape2 { A(Int), B(Str), C }
struct Row { name: Str, size: Int, at: (Int, Str) }
let row = Row { name: \"r\", size: 5, at: (1, \"x\") };
let shapes = [Shape::Dot, Shape::Circle(1.5), Shape::Named(\"n\", Shape2::A(3)), Shape::Named(\"m\", Shape2::B(\"b\")), Shape::Named(\"c\", Shape2::C), Shape::Two(\"x\", \"y\")];\n";
    for source in [
        "shapes.map(|s| match s { Shape::Dot => \"dot\", Shape::Circle(r) if r > 2.0 => \"big\", Shape::Circle(r) => str(r), Shape::Named(n, Shape2::A(1..=5)) => n + \"!\", Shape::Named(_, Shape2::B(t)) => t, Shape::Named(n, _) => n, Shape::Two(a, b) => b + a })",
        "for i in -2..8 { print(match i { 0 => \"zero\", 1 | 2 => \"few\", 3..=5 => \"some\", x if x < 0 => f\"minus {-x}\", _ => \"many\" }); }",
        "for s in [\"a\", \"b\", \"c\"] { print(match s { \"a\" => 1, \"b\" | \"d\" => 2, other => other.len() + 5 }); }",
        "match row { Row { size: 0, .. } => \"none\", Row { name, at: (1, t), .. } => name + t, _ => \"other\" }",
        "let Row { name, at: (n, t), .. } = row; (name, n, t)", "let (a, (b, c)) = (row, (\"b\", [1])); (a.name, b, c)",
        "match (Some(\"a\"), None) { (Some(x), Some(y)) => x + y, (Some(x), None) => x, (None, Some(y)) => y, _ => \"\" }",
        "let o: Option<Option<Str>> = Some(None); match o { Some(Some(x)) => x, Some(None) => \"inner\", None => \"outer\" }",
        "match 1.5 { 1.5 => \"yes\", _ => \"no\" }", "match (true, false) { (true, true) => 1, (false, _) => 2, (_, false) => 3 }",
        "match \"[1]\".json()[0] { 1 => \"one\", \"a\" => \"a\", _ => \"other\" }", "let s = row.name; match s { x if x + \"a\" == \"b\" => 1, x if { let y = x; y.len() == 1 } => 2, _ => 3 }",
        "let mut n = 0; for s in shapes { match s { Shape::Dot => continue, Shape::Two(_, _) => break, _ => { n += 1; } } } n",
        "for (i, (a, b)) in [(\"a\", 1), (\"b\", 2)].enumerate() { print(f\"{i}{a}{b}\"); }", "shapes == shapes", "(shapes[1] == Shape::Circle(1.5), shapes[0] == shapes[1])",
        "fn f(s: Shape2) -> Str { match s { Shape2::A(n) => { if n > 1 { return \"more\"; } \"one\" } Shape2::B(b) => b, Shape2::C => fail(\"c\") } } (f(Shape2::A(1)), f(Shape2::A(2)), f(Shape2::B(\"x\")), f(Shape2::C))",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

#[test]
fn functions_as_values() {
    for source in [
        "let k = \"k\"; let n = 5; let f = |s: Str| s + k + str(n); (f(\"a\"), [\"x\", \"y\"].map(f))",
        "fn twice(f: fn(Int) -> Int, x: Int) -> Int { f(f(x)) } fn inc(x: Int) -> Int { x + 1 } (twice(inc, 1), twice(|x| x * x, 3))",
        "let add = |a: Int| |b: Int| a + b; let five = add(5); (five(1), add(1)(2))",
        "let fs = [|x: Str| x + \"a\", |x: Str| x + x]; let mut s = \"s\"; for f in fs { s = f(s); } s",
        "let r = {f: |x: Int| [x, x], n: 3}; (r.f)(r.n)", "let xs = [1, 2, 3]; let ys = xs.map(|x| xs.map(|y| x * y)); ys",
        "let xs = [\"a\", \"b\"]; xs.flat_map(|x| xs.filter(|y| y != x).map(|y| x + y))",
        "[3, 1, 2].map(|x| { if x == 1 { return \"one\"; } let y = f\"{x}\"; y + y })", "let f = |x: Int| { let y = x; if y > 1 { return y; } 0 }; f(1) + f(2)",
        "let o = Some(\"a\"); let suffix = \"b\"; (o.map(|x| x + suffix), o.and_then(|x| if x == \"a\" { None } else { Some(x) }), None.map(|x: Str| x))",
        "let r: Result<Str, Int> = Err(5); let s: Result<Str, Int> = Ok(\"x\"); (r.map(|x| x.len()), s.map(|x| [x]))",
        "let xs = [\"a\", \"b\"]; let c = xs.fold({n: 0, all: [xs]}, |acc, x| {n: acc.n + 1, all: acc.all + [[x]]}); c",
    ] {
        everywhere(source);
    }
}

#[test]
fn options_and_results() {
    let data = "let some = Some(\"a\"); let none: Option<Str> = None; let n: Option<Int> = Some(3); let ok: Result<Str, Int> = Ok(\"x\"); let err: Result<Str, Int> = Err(4);
let list = Some([1, 2]); let unit = Some(()); let two: Option<(Int, Str)> = Some((1, \"b\"));\n";
    for source in [
        "(some.is_some(), none.is_some(), some.is_none(), none.is_none(), ok.is_ok(), err.is_ok(), ok.is_err(), err.is_err())",
        "(some.or(\"b\"), none.or(\"b\"), n.or(5), ok.or(\"y\"), err.or(\"y\"), list.or([]))",
        "(some.ok_or(1), none.ok_or(2), n.ok_or(\"e\"), two.ok_or([5]))",
        "(ok.ok(), ok.err(), err.ok(), err.err())",
        "(some == none, some == Some(\"a\"), n == Some(3), unit == Some(()), two == Some((1, \"b\")), ok == err)",
        "[none, some, none, some].unique()",
        "(some, none, n, ok, err, list, unit, two)",
        "f\"{some} {none} {n} {ok} {err} {two}\"",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

/// More than 16 components: the value is a block of its own.
#[test]
fn large_values() {
    let fields: String = (0..20).map(|i| format!("f{i}: {}, ", if i % 3 == 0 { "Str" } else { "Int" })).collect();
    let values: String = (0..20).map(|i| if i % 3 == 0 { format!("f{i}: \"t{i}\", ") } else { format!("f{i}: {i}, ") }).collect();
    let data = format!(
        "struct Big {{ {fields} }} let big = Big {{ {values} }}; let mut b = big; struct Around {{ big: Big, n: Int, o: Option<Big> }}\n"
    );
    for source in [
        "b.f0 = \"new\"; b.f1 += 5; b.f3 += \"more\"; (big, b)", "let c = Big { f0: \"x\", ..big }; let d = Big { f1: 9, f3: c.f0, ..b }; (c.f0, d.f1, d.f3, b.f3)",
        "let mut xs = [big, b]; xs[0].f0 = \"q\"; xs[1].f2 = xs[0].f2 + 1; (big.f0, xs)", "big == b", "[big, b].map(|x| x.f0 + x.f3)",
        "let mut a = Around { big: big, n: 1, o: Some(big) }; a.big.f0 = \"z\"; a.n = a.big.f1; match a.o { Some(x) => a.big.f3 = x.f6, None => {} } (a, big.f0)",
        "let o = Some(big); (o.map(|x| x.f0), o.or(b).f3, o.is_some())", "fn f(x: Big) -> Option<Big> { if x.f1 > 5 { None } else { Some(x) } } match f(big) { Some(Big { f0, f1, .. }) => (f0, f1), None => (\"\", 0) }",
        "let r = try { let mut c = big; c.f0 = \"lost\"; c.f1 = 1 / (c.f1 - 1); c }; (r, big.f0)", "let r: Result<Big, Str> = Ok(big); (r.map(|x| x.f0), r.ok().map(|x| x.f3), r.is_ok())",
        "let m = {\"a\": big}; let j: Json = big; (m[\"a\"].f0, j.f3, m[\"a\"] == big)", "for x in [big, b] { let Big { f0, f3, .. } = x; print(f0 + f3); }",
        "[(big, 1), (b, 2)].fold(\"\", |s, (x, n)| s + x.f0 + str(n))", "let t = (1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,\"a\"); (t.17, t.0, t == t, [t].contains(t))",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

#[test]
fn numbers_in_texts() {
    let data = "struct R { text: Str, n: Int, list: [Str] }
let big = \"x\".repeat(1500); let i = -12; let x = 1.5; let yes = true; let word = \"é\"; let nan = 0.0 / 0.0;
let mut r = R { text: \"a\", n: 7, list: [\"b\", \"\"] }; let mut t = \"t\"; let mut m = {\"k\": \"v\"};
fn loud(n: Int) -> Int { print(n); n }\n";
    let many: String = (0..40).map(|n| format!("{{i}}{{word}}{{x}}{n}")).collect();
    for source in [
        "(str(i), str(x), str(yes), str(word), str(nan), str(5), str(()), str(Some(5)), str([1.0]))",
        "(f\"{i}\", f\"{x}\", f\"{yes}\", f\"{word}\", f\"{5}\", f\"\", f\"{\"\"}{\"\"}\", f\"{\"\"}{word}\")",
        "f\"{big}{i}{big}\"",
        "f\"{i:>5}{i}{x:.3}{x}{Some(i)}{yes}{[i]}\"",
        "f\"{loud(1)}{loud(2)}{r.n}\" + str(loud(3)) + \"b\" + str(loud(4) == 4)",
        "str(1) + str(2)",
        "\"\" + str(i) + \"\"",
        "big + str(i) + big + str(x) + big",
        "for k in 0..12 { t += str(k); } t",
        "for k in 0..12 { t += f\"{k}, {t.len()} \"; } t",
        "for k in 0..5 { t += \"a\" + str(k) + \"b\" + word; } t",
        "t += t + str(i) + t; t += f\"{t}{t}\"; t",
        "t += f\"{t}\"; t += f\"\"; t += \"\" + \"\"; t",
        "t = \"\"; t += f\"{word}\"; t += f\"{i}\"; t",
        "t = \"\"; t += \"\" + word; let u = t; t += str(i); (t, u)",
        "t += f\"{big}{i}\"; t += big + str(1) + big; t.len()",
        "t = t + str(i) + big; t = t + f\"{big}\"; t.len()",
        "let u = t; t += f\"{i}{u}\"; (t, u)",
        "t += str(loud(1)) + { t = \"new\"; t } + str(loud(2)); t",
        "let u = str(i) + { t = \"new\"; t } + str(t.len()) + t; (t, u)",
        "let q = try { t += f\"{i}{1 / (i + 12)}\"; }; (q, t)",
        "let q = try { t += str(i) + str(1 / (i + 12)); }; (q, t)",
        "for k in 0..12 { r.text += \"ab\"; r.list[k % 2] += str(k); r.list[0] += f\"{k}{r.text}\"; } r",
        "let s = r; r.text += str(i) + \"a\"; r.list[1] += r.text + r.list[0]; (r, s)",
        "r.text += r.text; r.list[0] += r.list[0]; r",
        "r.text += big + big; r.text.len()",
        "r.list[5] += big;",
        "let q = try { r.list[5] += str(i); }; (q, r)",
        "m[\"k\"] += str(i); m[\"k\"] += \"a\" + str(x); m",
        "let mut w = \"\"; for k in 0..200 { w += str(k * k * 7919) + \",\"; } w.len()",
        "(t.len(), word.len(), big.len(), (word + big).len(), \"\".len())",
        "[1, 2, 3].map(|k| f\"item {k}: {k * 3}\").join(\"\\n\")",
        "[\"\"].join(\"a\") + [\"a\"].join(\"b\") + [\"\", \"\"].join(\"c\")",
        "(\" a b \".trim(), big[5..9], word[0..1], (word + \"a\")[1..2], big.replace(\"x\", \"\"), \"aXb\".replace(\"X\", word), \"Ab\".upper(), \"aé\".find(\"é\"))",
        "word[1..5]",
        "\"abc\"[-1..2]",
        "(big == big + \"\", big < word, t == word, \"a\".strip_prefix(\"a\"), \"a\".strip_suffix(\"b\"), \" 5 \".int(), \"1.5\".float())",
        "\"a b\\nc\".words() + \"a,b\".split(\",\") + \"a\\r\\nb\".lines() + \"aé\".chars()",
        "\"a\".split(\"\")",
        "\"x5\".int()",
        &format!("f\"{many}\""),
        &format!("t += f\"{many}\"; t"),
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

/// How often a program calls each function of the runtime, and how many of the texts that it adds to are copied for it, because somebody
/// else has them too
mod counted {
    use super::common::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use tanda_ir::abi::{find, Function, Pair, TABLE};
    use tanda_ir::interp;

    static CALLS: [AtomicUsize; TABLE.len()] = [const { AtomicUsize::new(0) }; TABLE.len()];
    static SHARED: AtomicUsize = AtomicUsize::new(0);
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(target_arch = "x86_64")]
    unsafe extern "sysv64-unwind" fn at<const I: usize>(context: *mut u8, a: u64, b: u64, c: u64, d: u64, e: u64) -> Pair {
        look(I, a);
        tanda_rt::FUNCTIONS[I](context, a, b, c, d, e)
    }
    #[cfg(not(target_arch = "x86_64"))]
    unsafe extern "C-unwind" fn at<const I: usize>(context: *mut u8, a: u64, b: u64, c: u64, d: u64, e: u64) -> Pair {
        look(I, a);
        tanda_rt::FUNCTIONS[I](context, a, b, c, d, e)
    }

    fn look(i: usize, a: u64) {
        CALLS[i].fetch_add(1, Relaxed);
        if ["text_add", "text_grow"].contains(&TABLE[i].name) {
            // SAFETY: the first argument of both is a text, whose count comes first. A count below 0 is a constant.
            let (count, len) = unsafe { ((a as *const i64).read(), (a as *const i64).add(2).read()) };
            SHARED.fetch_add(usize::from(count != 1 && len > 0), Relaxed);
        }
    }

    macro_rules! table {
        ($($i:literal)*) => { [$(at::<$i>),*] };
    }

    /// The names with how often they were called, and `shared`
    pub fn calls(source: &str, names: &[&str]) -> Vec<usize> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let program = compiled(source);
        let code = lowered(&program, &program.main);
        let table: [Function; TABLE.len()] =
            table!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41);
        CALLS.iter().chain([&SHARED]).for_each(|n| n.store(0, Relaxed));
        let host = Memory::default();
        let checks = tanda_rt::Checks { keep: true, fail_at: None };
        let mut run = tanda_rt::Run::new(&code.module, &code.tables, &host, &tanda_rt::Limits::default(), &checks);
        let ir = interp::Run::new(&code.module, &table).unwrap();
        // SAFETY: as in `common::run`.
        let words = unsafe { ir.call(run.context(), 0, &[]) }.unwrap();
        run.set_results(&words[1..]);
        run.end(words[0], code.tables.types.find(&program.main.result).unwrap()).0.unwrap();
        names.iter().map(|name| if *name == "shared" { &SHARED } else { &CALLS[find(name).unwrap() as usize] }.load(Relaxed)).collect()
    }
}

#[test]
fn a_number_in_a_text_is_no_text_of_its_own() {
    let names = ["show", "text_join", "text_build", "text_add", "text_grow", "call"];
    let calls = |body: &str| counted::calls(&format!("let mut t = \"\"; let mut n = 0; for i in 0..100 {{ {body} }} n + t.len()"), &names);
    assert_eq!(calls("n += f\"key{i}\".len();"), [0, 0, 100, 0, 0, 0]);
    assert_eq!(calls("n += (\"key\" + str(i) + \"b\").len();"), [0, 0, 100, 0, 0, 0]);
    assert_eq!(calls("n += str(i).len();"), [100, 0, 0, 0, 0, 0]);
    assert_eq!(calls("t += f\"{i},\";"), [0, 0, 0, 0, 100, 0]);
    assert_eq!(calls("t += str(i);"), [0, 0, 0, 0, 100, 0]);
    assert_eq!(calls("t += str(i) + \",\";"), [0, 0, 0, 0, 100, 0]);
}

/// Adding to a text that stands in a field or a list does not copy it: nobody else has it when the runtime gets it. Only the first text
/// that comes to an empty one is the constant itself, and is copied once.
#[test]
fn a_text_grows_where_it_stands() {
    let names = ["text_join", "text_add", "shared"];
    for (data, place) in [
        ("{text: \"\", n: 1}", "r.text"),
        ("[\"\", \"\"]", "r[0]"),
        ("[{a: [\"\"]}]", "r[0].a[0]"),
        ("(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, \"\")", "r.16"),
    ] {
        let source = format!("let mut r = {data}; for i in 0..200 {{ {place} += \"ab\"; }} {place}.len()");
        assert_eq!(same(&source).end, Ok("400".into()));
        assert_eq!(counted::calls(&source, &names), [0, 200, 1], "{source}");
    }
}

/// What `crates/rt/src/lists.rs` and `rows.rs` do on the blocks themselves, with every limit
#[test]
fn lists_and_what_becomes_a_list() {
    let data = "struct Row { name: Str, n: Int, x: Float, note: Option<Str> }
let rows = (0..70).map(|i| Row { name: f\"row {i * 7 % 5}\", n: i * 31 % 11, x: (i % 9).float() / -2.0, note: if i % 3 == 0 { None } else { Some(str(i)) } });
let t = \"one two,three  four\\n\" + \"five,six \".repeat(20); let fs = [2.5, -0.0, 0.0, 0.0 / 0.0, -1.0];
let table = \"name,n,x,other,note\\n\" + rows.map(|r| f\"{r.name},{r.n},{r.x},?,{r.note.or(\"\")}\").join(\"\\n\");\n";
    for source in [
        "(rows.contains(rows[5]), rows.index_of(rows[68]), rows.map(|r| r.note).index_of(None), fs.contains(0.0), fs.index_of(0.0 / 0.0))",
        "(rows.map(|r| r.n).sum(), rows.map(|r| r.x).sum(), fs.sum(), fs.min(), fs.max(), rows.map(|r| r.name).max())",
        "(fs.sort(), rows.map(|r| r.name).sort(), rows.map(|r| (r.x, r.name)).sort(), rows.map(|r| [r.n]).sort())",
        "(rows.unique().len(), rows.map(|r| r.x).unique(), rows.map(|r| (r.n % 2, r.name)).unique(), [[1], [1]].unique())",
        "let ys = rows.rev(); let mut zs = ys.take(3); zs[0].name = \"new\"; zs.push(ys[4]); (ys[0], zs, ys.skip(68))",
        "let mut ys = [1]; let zs = ys.sort(); ys.push(2); ys[0] = 5; (ys, zs, ys.rev().sort())",
        "(rows.enumerate()[3], rows.zip(t.words()).len(), rows.chunks(32).map(|c| c.len()), rows.chunks(3).flatten() == rows)",
        "(t.words(), t.lines(), t.split(\",\"), t.split(\"ve,\"), t.chars().take(0), t.chars().take(5))",
        "(t.words().join(\"-\"), [\"\"].join(\"x\"), [\"a\", \"\"].join(\"\"), t.chars().join(\"\") == t)",
        "rows.sort_by(|r| (-r.n, r.name)).map(|r| r.x)",
        "(rows.sort_by(|r| r.note.or(\"\")).map(|r| r.n), rows.sort_by(|r| [r.n]).map(|r| r.x), rows.sort_by(|r| -r.x).map(|r| r.n))",
        "(rows.min_by(|r| r.x), rows.max_by(|r| (r.name, r.n)), rows.partition(|r| r.n > 5).1.len())",
        "rows.group_by(|r| (r.name, r.n % 2)).pairs().map(|(k, all)| (k, all.map(|r| r.n).sum()))",
        "table.csv::<Row>() == rows.map(|r| { let mut r = r; if r.x == 0.0 { r.x = 0.0; } r })",
        "table.csv::<Row>().group_by(|r| r.name).pairs().map(|(k, all)| (k, all.len(), all.map(|r| r.x).sum())).sort_by(|r| -r.2)",
        "let r = try { (table + \"\\na,b,1,2,3\").csv::<Row>() }; r",
        "let r = try { t.split(\"\") }; let q = try { rows.take(-1) }; let c = try { rows.chunks(0) }; (r, q, c)",
        "let r = try { [9223372036854775807, 1].sum() }; r",
        "t.csv()",
    ] {
        everywhere(&format!("{data}{source}"));
    }
}

#[test]
fn a_message_that_changes_what_was_compared() {
    let start = "fn f(s: Str) -> Str { \"msg\" }\nfn g(xs: [Int]) -> Str { \"msg\" }\nlet mut m = [1, 2].map(|x| x + 1); let s = \"abc\" + str(1); let xs = [1, 2].map(|x| x + 1); let r = {t: \"a\" + str(2), n: 1};\n";
    for (source, sides) in [
        ("assert m == [1], { m = []; \"msg\" };", "left is [2, 3], right is [1]"),
        ("assert [1] == m, { m = []; \"msg\" };", "left is [1], right is [2, 3]"),
        ("assert m != m, { m = []; \"msg\" };", "left is [2, 3], right is [2, 3]"),
        ("assert m == [1], { m.push(9); m[0] = 7; \"msg\" };", "left is [2, 3], right is [1]"),
        ("assert m[0] == 5, { m = [8]; \"msg\" };", "left is 2, right is 5"),
        ("assert s == \"b\", f(s);", "left is \"abc1\", right is \"b\""),
        ("assert \"b\" == s, f(s);", "left is \"b\", right is \"abc1\""),
        ("assert xs == [1], g(xs);", "left is [2, 3], right is [1]"),
        ("assert r.t == \"b\", f(r.t);", "left is \"a2\", right is \"b\""),
        ("let mut n = 4; assert n == 5, { n = 6; \"msg\" };", "left is 4, right is 5"),
    ] {
        everywhere(&format!("{start}{source}"));
        let error = same(&format!("{start}{source}")).end.unwrap_err();
        assert!(error.code == "R005" && error.msg.contains(sides), "{source}\n{error:?}");
    }
    // When it holds, the message does not run, and what was kept for it is given back.
    everywhere(&format!("{start}for _ in 0..3 {{ assert m == [2, 3], {{ m = []; \"msg\" }}; }} assert s == \"abc1\", f(s); m"));
}
