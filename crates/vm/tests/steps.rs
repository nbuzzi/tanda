//! What a program costs in steps, counted by hand from section 7 of SPEC.md. `compare.rs` has the same rules for random programs.
mod common;
use common::Memory;
use tanda_core::{Error, Value};
use tanda_vm::{run_counted, Limits};

fn compiled(source: &str) -> tanda_core::hir::Program {
    let tree = tanda_syntax::parse(source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    tanda_check::check(&tree, source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"))
}

fn with(source: &str, steps: u64) -> (Result<Value, Error>, u64) {
    run_counted(&compiled(source), &Memory::default(), &Limits { steps, ..Limits::default() })
}

/// The steps of a program, which has to end well with just as many and not with one less.
fn steps(source: &str) -> u64 {
    let (result, steps) = with(source, u64::MAX);
    let value = result.unwrap_or_else(|error| panic!("{error}\n{source}"));
    let (again, same) = with(source, steps);
    assert_eq!((format!("{:?}", again.unwrap()), same), (format!("{value:?}"), steps), "{source}");
    if let Some(fewer) = steps.checked_sub(1) {
        let (error, used) = with(source, fewer);
        assert_eq!((error.unwrap_err().to_string(), used), (format!("R009 more than {fewer} steps"), fewer), "{source}");
    }
    steps
}

/// `xs` is a list of 100 (weight 3), `t` a text of 5000 bytes (4), `m` a map of 40 (2), `j` the list as Json. Making them is not counted.
const DATA: &str = "needs lib(\"a\")
extern \"a\" { fn seen(text: cstr) -> cstr; fn mix(n: i32, a: in bytes, b: out bytes) -> i64; }
fn even(n: Int) -> Bool { n % 2 == 0 }
fn same(n: Int) -> Int { n }
let xs = (0..100).sort(); let t = \"x\".repeat(5000); let m = xs[..40].map(|x| (x, x)).to_map(); let j: Json = xs;\n";

#[test]
fn every_rule() {
    let before = steps(DATA);
    for (source, want) in [
        // Calls
        ("same(1);", 1),
        ("same(same(1));", 2),
        // What a call leaves out costs nothing.
        ("fn some(n: Int, xs: [Int] = [1, 2, 3], t: Str = \"abc\") -> Int { n } some(1);", 1),
        ("let f = |x: Int| x; f(1) + f(2);", 2),
        ("let f = same; f(1);", 1),
        // Of a library: one for the call, and the weight of what is lent, before it runs
        ("seen(\"a\");", 1),
        ("seen(t);", 1 + 4),
        ("let mut b = t.bytes(); mix(1, t.bytes(), b);", 8 + 8 + 1 + 4 + 4),
        ("let mut b = t.bytes(); let r = try { mix(4, t.bytes(), b) };", 8 + 8 + 1 + 4 + 4),
        // Loops
        ("for x in 0..10 { }", 10),
        ("for x in xs { }", 100),
        ("for c in \"añb\" { }", 3),
        ("for (k, v) in m { }", 40),
        ("for pair in m { }", 40),
        ("for x in j { }", 100),
        ("for x in xs { if x == 5 { break; } }", 6),
        ("for x in xs { if x > 5 { continue; } }", 100),
        ("for x in 5..5 { }", 0),
        ("let mut n = 0; while n < 10 { n += 1; }", 10),
        ("let mut n = 0; loop { n += 1; if n == 10 { break; } }", 9),
        ("let mut n = 0; while n < 10 { n += 1; if n > 3 { continue; } }", 10),
        ("while false { }", 0),
        // The same as `loop { match xs.pop() { Some(x) => { ... }, _ => break } }`
        ("let mut ys = [1, 2, 3]; while let Some(y) = ys.pop() { }", 3),
        ("let mut ys = [1, 2, 3]; loop { match ys.pop() { Some(y) => { }, _ => break } }", 3),
        ("let mut ys = [1, 2, 3]; while let Some(y) = ys.pop() { if y == 2 { continue; } if y == 1 { break; } }", 2),
        ("while let Some(y) = xs.get(100) { }", 0),
        ("let mut n = 0; while let true = even(n) { n += 1; }", 1 + 2),
        ("let mut n = 0; while even(n) { n += 1; }", 1 + 2),
        // The turn of each loop that goes on is counted, and not the one that is left
        ("'a: for i in 0..3 { for j in 0..5 { if j == 1 { continue 'a; } } }", 3 + 3 * 2),
        ("'a: for i in 0..3 { for j in 0..5 { if j == 1 { break 'a; } } }", 1 + 2),
        // A value given by `break` costs nothing.
        ("let v = loop { break 5; };", 0),
        ("let mut n = 0; let v = 'a: loop { loop { n += 1; if n == 4 { break 'a [n]; } } };", 3),
        ("let mut n = 0; 'a: while n < 3 { n += 1; loop { continue 'a; } }", 3),
        ("let mut n = 0; 'a: loop { loop { n += 1; if n == 4 { break 'a; } } }", 3),
        // Looking at one place of Bytes costs nothing: only making them does
        ("let b = t.bytes(); b.get(1); b.int_be(0, 2); b.int_le(0, 2);", 8),
        ("let b = t.bytes(); b.float_be(0, 4); b.float_le(1, 8);", 8),
        ("let b = \"a\".bytes() + t.bytes() + t.bytes();", 8 + 8 + 4 + 4),
        ("let mut b = t.bytes(); b += [1].bytes(); b = b + 7.bytes_be(8);", 8),
        ("let mut r = {a: \"\".bytes()}; let b = t.bytes(); r.a += b + b;", 8 + 8),
        ("let mut r = {a: \"\".bytes()}; let b = t.bytes(); r.a += b;", 8 + 4),
        ("7.shl(3).bit_xor(1).wrapping_mul(9).bytes_le(8); clock();", 0),
        // Builtins with a function: a lambda is part of the loop, a name is a call
        ("let r = xs.map(|x| x);", 100),
        ("let r = xs.map(same);", 200),
        ("let f = |x: Int| x; xs.map(f);", 200),
        ("let r = xs.map(|x| same(x));", 200),
        ("let r = (0..50).map(|x| x);", 50),
        ("let r = xs.par_map(|x| x);", 200),
        ("let r = xs.par_map(same);", 200),
        ("let r = (0..50).par_map(|x| x);", 100),
        ("let r = xs.filter(even);", 200),
        ("let r = xs.any(|x| x == 9);", 10),
        ("let r = xs.all(|x| x < 9);", 10),
        ("let r = xs.find(|x| x == 9);", 10),
        ("let r = xs.position(|x| x == 9);", 10),
        ("let r = (0..50).position(|x| x == 9);", 10),
        ("let r = xs.count(|x| x == 9);", 100),
        ("xs.each(|x| { });", 100),
        ("let r = xs.fold(0, |a, x| a + x);", 100),
        ("let r = xs.filter_map(|x| Some(x));", 100),
        ("let r = xs.flat_map(|x| [x]);", 100),
        ("let r = [0, 1].flat_map(|x| xs);", 2 + 2 * 3),
        ("let r = xs.sort_by(|x| -x);", 100 + 3),
        ("let r = (0..64).sort_by(|x| -x);", 64 + 2),
        ("let r = xs.min_by(|x| -x);", 100 + 3),
        ("let r = xs.max_by(same);", 200 + 3),
        ("let r = xs.group_by(|x| x % 3);", 100 + 3),
        ("let r = xs.partition(even);", 200 + 3),
        ("let r = Some(1).map(|x| x);", 0),
        ("let r = Some(1).map(same);", 1),
        ("let n: Option<Int> = None; let r = n.map(same);", 0),
        ("let r = Some(1).and_then(|x| Some(x));", 0),
        // Texts and lists that are joined
        ("let u = t + \"a\";", 0),
        ("let u = \"a\" + t;", 4),
        ("let u = \"a\" + t + t;", 8),
        ("let u = \"a\" + (t + t);", 8),
        ("let mut u = \"\"; u += t;", 4),
        ("let mut u = \"\"; u += t + t;", 8),
        ("let mut u = t; u = u + \"a\" + t;", 4),
        ("let mut r = {a: \"\"}; r.a += t + t;", 8),
        ("let mut r = {a: \"\"}; r.a += t;", 4),
        ("let mut r = {a: [0]}; r.a += xs + xs;", 6),
        ("let ys = [1] + xs + [2];", 3),
        ("let mut ys = [1]; ys += xs;", 3),
        ("let mut u = \"\"; for i in 0..2000 { u += \"0123456789\"; }", 2000),
        // What is made
        ("let u = f\"{t}{t}\";", 9),
        ("let u = t[1000..4000];", 2),
        ("let ys = xs[..64];", 2),
        ("let ys: [Int] = 0..100;", 3),
        ("let k: Json = xs;", 3),
        ("let k: Json = t;", 4),
        ("let k: Json = \"a\";", 0),
        ("let k: Json = [t, t];", 0),
        // Comparisons
        ("let b = t == t;", 4),
        ("let b = t == \"a\";", 0),
        ("let b = xs < xs[..64];", 2 + 2),
        ("assert xs == xs;", 3),
        // Builtins
        ("let r = (xs.len(), xs.first(), xs.get(3), xs.is_empty(), xs.last());", 0),
        ("let mut ys = xs; ys.push(1); ys.pop();", 0),
        ("let r = (m.len(), m.get(1), m.has(1), m.get(1).or(2), m[1]);", 0),
        ("let mut n = m; n.insert(1, 2); n[3] = 4;", 0),
        ("let r = (j.list(), j.is_null());", 0),
        ("let r = Some(t).or(t);", 0),
        ("let r = t.len();", 4),
        ("let r = t.upper();", 8),
        ("let r = t.contains(t);", 8),
        ("let r = t.bytes();", 8),
        ("let r = t.bytes().len();", 8),
        ("let r = xs.sort();", 6),
        ("let r = xs.sum();", 3),
        ("let r = (0..100).sum();", 3 + 3),
        ("let r = xs.contains(5);", 3),
        ("let r = xs.take(50);", 3 + 1),
        ("let r = m.keys();", 2 + 1),
        ("let mut ys = xs; ys.extend(xs);", 3),
        ("let mut ys = xs; ys.insert(0, 1);", 3),
        ("let mut ys = xs; ys.remove(0);", 3),
        ("let mut n = m; n.remove(1);", 2),
        ("let r = max(t, t);", 12),
        ("print(t);", 4),
        // What fails costs nothing, and what was done before it stays counted.
        ("let r = try { same(1); xs[500] };", 1),
        ("let r = try { t.int() };", 0),
        ("let r = try { for x in xs { 1 / (x - 9); } };", 10),
        ("let mut o: {Str: Str} = {:}; let r = try { o[\"a\"] += t };", 4),
    ] {
        let source = format!("{DATA}{source}");
        assert_eq!(steps(&source) - before, want, "{source}");
    }
}

#[test]
fn passing_it_is_told_where_it_happens() {
    for (source, limit, want) in [
        ("fn f(n: Int) -> Int { n } let a = f(1); f(a)", 1, "f(a)"),
        ("let xs = (0..5).map(|x| x);", 3, "(0..5).map(|x| x)"),
        ("for x in 0..5 { let y = x; }", 3, "for x in 0..5 { let y = x; }"),
        ("let mut n = 0; while n < 5 { n += 1; if n > 2 { continue; } }", 3, "while n < 5 { n += 1; if n > 2 { continue; } }"),
        ("let t = \"x\".repeat(5000); let u = \"a\" + t; let v = \"b\" + t;", 9, "\"b\" + t"),
        ("let t = try { \"x\".repeat(5000) };", 3, "\"x\".repeat(5000)"),
        ("let xs = try { (0..50).par_map(|x| x) };", 49, "(0..50).par_map(|x| x)"),
        ("fn f(n: Int) -> Int { f(n + 1) } f(0)", 500, "f(n + 1)"),
    ] {
        let (result, used) = with(source, limit);
        let error = result.unwrap_err();
        let span = error.span.unwrap();
        assert_eq!((error.msg.as_str(), used), (format!("more than {limit} steps").as_str(), limit), "{source}");
        assert_eq!(&source[span.start as usize..span.end as usize], want, "{source}");
    }
    // No step at all, and the largest number
    assert_eq!(with("1 + 1", 0).0.unwrap(), Value::Int(2));
    assert_eq!(with("for x in 0..1 { }", 0).0.unwrap_err().msg, "more than 0 steps");
    assert_eq!(with("for x in 0..9000 { }", u64::MAX - 1).1, 9000);
}

/// Several threads work at once, and how far each of them gets is never the same. The count is.
#[test]
fn par_map_counts_the_same_on_any_number_of_threads() {
    let work = "fn work(n: Int) -> Int { let mut left = 300 + n * 7 % 50; while left > 0 { left -= 1; } 100 / (n - 150) }\n";
    let count = |rest: &str| steps(&format!("{work}{rest}"));
    let alone = count("let a = try { (0..200).map(work) }; for x in 0..10 { }");
    for _ in 0..20 {
        assert_eq!(with(&format!("{work}let a = try {{ (0..200).par_map(work) }}; for x in 0..10 {{ }}"), u64::MAX).1, alone);
    }
    let good = count("(0..140).map(work);");
    assert_eq!(count("(0..140).par_map(work);"), good);
    // One inside of the other
    let twice = |f: &str| count(&format!("(0..4).{f}(|x| same(x)); fn same(x: Int) -> Int {{ (0..20).{f}(|y| work(x + y)).sum() }}"));
    assert_eq!(twice("par_map"), twice("map") + 4 + 80);
}

/// Copies that are only made because a value is shared do not count.
#[test]
fn how_the_machine_works_does_not_count() {
    let shared =
        "let xs = (0..1000).sort(); let mut keep: [[Int]] = []; let mut ys = xs; for i in 0..20 { keep.push(ys); ys.push(i); ys[0] = i; }";
    let alone =
        "let xs = (0..1000).sort(); let mut keep: [[Int]] = []; let mut ys = xs; for i in 0..20 { keep.push([]); ys.push(i); ys[0] = i; }";
    assert_eq!(steps(shared), steps(alone));
}

/// They make the machine look at the clock sooner, though. Each turn copies 2 million items here, and it looks every 4096 steps.
#[test]
fn the_clock_is_still_seen_when_little_counts() {
    let source = "let mut xs = (0..2000000).sort(); loop { let ys = xs; xs.push(1); }";
    let start = std::time::Instant::now();
    let limits = Limits { seconds: 1, ..Limits::default() };
    let (result, used) = run_counted(&compiled(source), &Memory::default(), &limits);
    assert_eq!(result.unwrap_err().to_string(), "R009 it took more than 1 s");
    assert!(start.elapsed().as_secs() < 20 && used < 200_000, "{:?}, {used} steps", start.elapsed());
}

/// What grows inside of a record or map has the same limits as a variable.
#[test]
fn a_place_does_not_grow_beyond_the_limits() {
    let limits = Limits { bytes: 10_000, items: 1_000, ..Limits::default() };
    let (text, items) = ("text of more than 10000 bytes", "list of more than 1000 values");
    for (start, msg) in [("\"x\"", text), ("\"x\".bytes()", text), ("[1]", items)] {
        for source in [
            format!("let mut a = {start}; for i in 0..14 {{ a += a; }}"),
            format!("let mut a = {start}; for i in 0..14 {{ a = a + a; }}"),
            format!("let mut r = {{a: {start}}}; for i in 0..14 {{ r.a += r.a; }}"),
            format!("let mut m = {{1: {start}}}; for i in 0..14 {{ m[1] += m[1] + m[1]; }}"),
        ] {
            let error = run_counted(&compiled(&source), &Memory::default(), &limits).0.expect_err(&source);
            assert!(error.code == "R009" && error.msg.contains(msg), "{error}\n{source}");
        }
    }
}
