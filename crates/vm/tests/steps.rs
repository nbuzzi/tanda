//! What a program costs in steps, counted by hand from section 7 of SPEC.md. `compare.rs` has the same rules for random programs.
mod common;
use common::Memory;
use std::sync::atomic::{AtomicUsize, Ordering};
use tanda_core::{Change, Error, Extern, Host, Need, Type, Value};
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
        ("'a: loop { while true { continue 'a; } }", 3, "'a: loop { while true { continue 'a; } }"),
        ("let mut n = [1, 2]; while let Some(x) = n.pop() { }", 1, "while let Some(x) = n.pop() { }"),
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
    let limits = Limits { seconds: Some(1), ..Limits::default() };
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

/// The examples of docs/steps.md, each with the number that stands behind it.
#[test]
fn the_examples_of_the_page_are_right() {
    let page = include_str!("../../../docs/steps.md");
    let code = |name: &str| {
        let from = page.split_once(&format!("```rust {name}\n")).unwrap_or_else(|| panic!("no code {name}")).1;
        from.split_once("\n```").unwrap().0
    };
    let before = steps(code("data"));
    let mut wrong = vec![];
    let lines: Vec<_> = code("counted").lines().filter(|line| !line.is_empty() && !line.starts_with("//")).collect();
    for line in &lines {
        let (program, note) = line.rsplit_once("// ").unwrap();
        let want: u64 = note.split([':', ' ']).next().unwrap().parse().unwrap_or_else(|_| panic!("no number: {line}"));
        let got = steps(&format!("{}\n{program}", code("data"))) - before;
        if got != want {
            wrong.push(format!("{got} and not {want}: {program}"));
        }
    }
    assert!(wrong.is_empty() && lines.len() > 50, "{wrong:#?}");
}

/// The parts of a chain are counted together before they are joined, so what stops it in the middle changes nothing.
#[test]
fn a_chain_that_gets_too_long_has_counted_all_of_its_parts() {
    let data =
        "let t = \"x\".repeat(5000); let xs = (0..100).sort(); let mut r = {a: \"a\", b: [1]}; let mut u = \"a\"; let mut ys = [1]; \
         let d = t.bytes(); let mut e = \"a\".bytes(); let mut q = {a: e};\n";
    let run = |source: &str, steps: u64| {
        let limits = Limits { steps, bytes: 9000, items: 150, ..Limits::default() };
        let (result, used) = run_counted(&compiled(source), &Memory::default(), &limits);
        (result.unwrap_err().to_string(), used)
    };
    let before = steps(data);
    for (chain, want) in [
        ("let v = u + t + t + t;", 12),
        ("u = u + t + t + t;", 12),
        ("u += t + t + t;", 12),
        ("u += \"b\" + t + t;", 8),
        ("r.a += t + t + t;", 12),
        ("r.a = t; r.a += t;", 4),
        ("let zs = ys + xs + xs + xs;", 9),
        ("ys = ys + xs + xs + xs;", 9),
        ("ys += xs + [1] + xs;", 6),
        ("ys = xs + (0..50).map(|x| x); ys += [1] + xs;", 50 + 1 + 3),
        ("r.b += xs + xs;", 6),
        ("r.b = xs; r.b += xs;", 3),
        ("let f = e + d + d + d;", 12),
        ("e = e + d + d + d;", 12),
        ("e += d + d + d;", 12),
        ("q.a += d + d + d;", 12),
        ("q.a = d; q.a += d;", 4),
    ] {
        let source = format!("{data}{chain}");
        let (error, used) = run(&source, u64::MAX);
        assert!(
            error.starts_with("R009 a text of more than 9000") || error.starts_with("R009 a list of more than 150"),
            "{error}: {chain}"
        );
        assert_eq!(used - before, want, "{chain}");
        // One less, and that is what is told.
        assert_eq!(run(&source, used - 1), (format!("R009 more than {} steps", used - 1), used - 1), "{chain}");
    }
}

/// What fails costs nothing, and going through a long text to find out takes its time.
#[test]
fn the_clock_is_seen_when_everything_fails() {
    for source in [
        "let t = \"1\".repeat(10000000); loop { try { t.int() } }",
        "let xs = (0..300000).map(|x| x) + [9223372036854775807]; loop { try { xs.sum() } }",
    ] {
        let start = std::time::Instant::now();
        let limits = Limits { seconds: Some(1), ..Limits::default() };
        let (result, used) = run_counted(&compiled(source), &Memory::default(), &limits);
        assert_eq!(result.unwrap_err().to_string(), "R009 it took more than 1 s", "{source}");
        assert!(start.elapsed().as_secs() < 20 && used < 2_000_000, "{:?}, {used} steps", start.elapsed());
    }
}

/// One operation can be very long. The time is over all the same, and at the right place.
#[test]
fn the_clock_is_seen_inside_of_one_operation() {
    let twice = "let mut a: Json = [1]; let mut b: Json = [1]; for i in 0..60 { a = [a, a]; b = [b, b]; }\n";
    let lists = "let a = (0..100000).sort(); let xs = (0..30).map(|i| a + [i]); let other = (0..100000).sort() + [-1];\n";
    let texts = "let t = \"e\".repeat(3000000); let xs = (0..30).map(|i| t + str(i)); let same = t + \"x\"; let m = {(t): 1};\n";
    let programs = [
        // Parts that are there again and again
        (twice, "a == b", "a == b"),
        (twice, "[a].contains(b)", "[a].contains(b)"),
        (twice, "[a, b].unique().len()", "[a, b].unique()"),
        (twice, "(0..1).map(|x| [a == b])", "a == b"),
        (twice, "(0..9).par_map(|x| a == b)", "a == b"),
        // Large values inside of others
        (lists, "loop { xs.contains(other); }", "xs.contains(other)"),
        (lists, "loop { let y = xs.sort(); }", "xs.sort()"),
        (lists, "loop { let y = xs.sort_by(|x| (x, 1)); }", "xs.sort_by(|x| (x, 1))"),
        (lists, "loop { let y = [xs].unique(); }", "[xs].unique()"),
        (lists, "loop { if [xs] == [xs] { } }", "[xs] == [xs]"),
        (texts, "loop { let y = xs.sort(); }", "xs.sort()"),
        (texts, "loop { if {a: xs} == {a: xs} { } }", "{a: xs} == {a: xs}"),
        (texts, "loop { xs.contains(same); }", "xs.contains(same)"),
        (texts, "loop { m[t]; }", "m[t]"),
        (texts, "loop { t[0..1]; }", "t[0..1]"),
    ];
    let run = |(data, work, place): (&str, &str, &str)| {
        let source = format!("{data}{work}");
        let program = compiled(&source);
        let start = std::time::Instant::now();
        let limits = Limits { seconds: Some(1), ..Limits::default() };
        let error = run_counted(&program, &Memory::default(), &limits).0.unwrap_err();
        let span = error.span.unwrap();
        assert_eq!(error.to_string(), "R009 it took more than 1 s", "{work}");
        // Between two of them, the place is the loop. On a busy machine the time may be over before the work begins.
        let at = &source[span.start as usize..span.end as usize];
        assert!(at == place || at == work || span.start < data.len() as u32, "{at} and not {place}");
        assert!(start.elapsed().as_secs() < 20, "{work}: {:?}", start.elapsed());
    };
    // Each of them takes its second.
    // The result is not followed without end either.
    assert!(with(&format!("{twice}{{x: a}}"), u64::MAX).0.is_ok());
    std::thread::scope(|scope| programs.map(|program| scope.spawn(move || run(program))).map(|thread| thread.join().unwrap()));
}

/// A host whose answers take their time: a large file that is no text, a library that is slow.
#[derive(Default)]
struct Slow {
    begun: AtomicUsize,
    ended: AtomicUsize,
}

impl Slow {
    fn pause(&self) {
        self.begun.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(20));
        // As if it compared large values. The time of the program is no reason to end a host in the middle.
        tanda_core::clock::work(1 << 20);
        self.ended.fetch_add(1, Ordering::SeqCst);
    }
}

impl Host for Slow {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        self.pause();
        Err(Error::new("R010", format!("no {name}")))
    }
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.pause();
        match args.last() {
            Some(Value::Str(text)) if text.is_empty() => Err(Error::new("R004", "no text")),
            _ if &*function.name == "seen" => Ok(Value::None),
            _ => Ok(Value::Int(0)),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

/// 4096 turns that count one step each are 80 seconds here.
#[test]
fn the_clock_is_seen_after_each_answer_of_the_host() {
    let head = "needs lib(\"a\"), read\nextern \"a\" { fn seen(text: cstr) -> cstr; }\n";
    let run = |source: &str| {
        let source = format!("{head}{source}");
        let start = std::time::Instant::now();
        let limits = Limits { seconds: Some(1), ..Limits::default() };
        let host = Slow::default();
        let error = run_counted(&compiled(&source), &host, &limits).0.unwrap_err();
        assert_eq!(host.begun.into_inner(), host.ended.into_inner(), "{source}");
        assert_eq!(error.to_string(), "R009 it took more than 1 s", "{source}");
        assert!(start.elapsed().as_secs() < 20, "{source}: {:?}", start.elapsed());
    };
    let programs = [
        "loop { seen(\"a\"); }",
        "loop { try { seen(\"\") } }",
        "loop { try { read(\"a\") } }",
        // So does an operation of the machine whose arguments weigh nothing: the message names the keys, 100 MB.
        "let m = (0..20).map(|i| (\"k\".repeat(5000000) + str(i), 1)).to_map(); loop { try { m[\"a\"] } }",
    ];
    std::thread::scope(|scope| programs.map(|program| scope.spawn(move || run(program))).map(|thread| thread.join().unwrap()));
}

/// The text of what is printed is made by the machine and not by the host.
#[test]
fn the_clock_is_seen_while_the_text_for_print_is_made() {
    let source = "let mut a: Json = [1]; for i in 0..60 { a = [a, a]; } loop { print(a); }";
    let limits = Limits { seconds: Some(1), ..Limits::default() };
    let start = std::time::Instant::now();
    let error = run_counted(&compiled(source), &Slow::default(), &limits).0.unwrap_err();
    let span = error.span.unwrap();
    assert_eq!((error.to_string().as_str(), &source[span.start as usize..span.end as usize]), ("R009 it took more than 1 s", "print(a)"));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// The call of a library is counted before it begins, so a program that has no steps left does not begin it.
#[test]
fn a_function_of_a_library_is_counted_before_it_begins() {
    let head = "needs lib(\"a\")\nextern \"a\" { fn seen(text: cstr) -> cstr; fn mix(n: i32, a: in bytes, b: out bytes) -> i64; }\nlet t = \"x\".repeat(5000);\n";
    let run = |source: &str, steps: u64| {
        let (source, host) = (format!("{head}{source}"), Memory::default());
        let (end, used) = run_counted(&compiled(&source), &host, &Limits { steps, ..Limits::default() });
        let place = end.err().map(|e| (e.msg, e.span.map(|s| source[s.start as usize..s.end as usize].to_string())));
        let printed = host.printed.lock().unwrap().len();
        (place, used, printed)
    };
    let stopped = |n: u64, place: &str| Some((format!("more than {n} steps"), Some(place.to_string())));
    assert_eq!(run("seen(t); seen(t);", 14), (None, 14, 2));
    assert_eq!(run("seen(t); seen(t);", 13), (stopped(13, "seen(t)"), 13, 1));
    // As a function value it is |x| seen(x): a turn, and the call of the library.
    assert_eq!(run("let r = [t, t].map(seen);", u64::MAX).1, 4 + 2 * (1 + 1 + 4));
    assert_eq!(run("let f = seen; let r = [t, t].map(f);", u64::MAX).1, 4 + 2 * (1 + 1 + 1 + 4));
    // A place that is not there: nothing was called.
    assert_eq!(run("let mut l = [t.bytes()]; let r = try { mix(1, l[0], l[3]) };", u64::MAX).1, 4 + 8);
    // It is not a call inside of another.
    let limits = Limits { depth: 1, ..Limits::default() };
    let source = format!("{head}fn f(t: Str) -> Int {{ seen(t); 1 }}\nf(t)");
    assert_eq!(run_counted(&compiled(&source), &Memory::default(), &limits).0, Ok(Value::Int(1)));
}

/// What is sent counts, and an answer is a record, which weighs nothing.
#[test]
fn a_request_counts_what_is_sent() {
    let source = |rest: &str| format!("needs net\nlet t = \"x\".repeat(5000); let h = (0..40).map(|i| (str(i), \"a\")).to_map();\n{rest}");
    let before = steps(&source(""));
    for (rest, want) in [
        ("let r = request(\"PUT\", \"http://a\", t, {:});", 4),
        ("let r = request(\"PUT\", \"http://a\", t, h);", 4 + 2),
        ("let r = post(\"http://a\", t, h);", 4 + 2),
        ("let r = get(\"http://a\" + t);", 4 + 4),
        ("let r = request(\"PUT\", \"http://a\", t, {:}).body + t;", 4 + 4),
        ("let r = try { request(\"NO\", \"http://a\", t, h) };", 0),
    ] {
        assert_eq!(steps(&source(rest)) - before, want, "{rest}");
    }
}

/// The machine looks at the clock every 4096 steps. A jump out of a loop may be the last thing before that, and the limit may end there.
#[test]
fn leaving_where_a_portion_of_steps_ends() {
    let head = "struct P { f: Int, g: Str }\nlet xs = (0..9).map(|f| P { f, g: \"a\" });\nlet mut n = 0;\n";
    let start = steps(head);
    for around in [4096, 8192] {
        for turns in around - 12..around + 4 {
            for (body, more) in [
                // Each turn is a step, and `break` ends the first turn that does not count.
                (format!("loop {{ n += 1; if n > {turns} {{ break; }} }}"), 0),
                (format!("'a: loop {{ loop {{ n += 1; if n > {turns} {{ break 'a; }} }} }}"), 0),
                (format!("let v = loop {{ n += 1; if n > {turns} {{ break xs[2].f; }} }};"), 0),
                (format!("let v = loop {{ n += 1; let a = xs[2]; if n > {turns} {{ break a.g; }} }};"), 0),
                (format!("'a: loop {{ if n == {turns} {{ break; }} loop {{ n += 1; continue 'a; }} }}"), 0),
                // The loop over records has turns of its own, and the one that is left counts.
                (format!("'a: loop {{ for p in xs {{ n += 1; if n >= {turns} {{ break 'a; }} }} }}"), (turns - 1) / 9),
            ] {
                assert_eq!(steps(&format!("{head}{body}")), start + turns + more, "{body}");
            }
        }
    }
}

/// Nothing calls a function here, and nothing ever leaves the loop.
#[test]
fn the_clock_is_seen_in_a_loop_without_end() {
    let head = "struct P { f: Int, g: Str }\nlet xs = [P { f: 1, g: \"a\" }];\nlet mut n = 0;\n";
    for body in [
        "loop { }",
        "'a: loop { loop { continue 'a; } }",
        "loop { let a = xs[0]; if a.f == 1 { continue; } n += 1; }",
        "'a: loop { for p in xs { if p.f == 1 { continue 'a; } } }",
    ] {
        let limits = Limits { seconds: Some(1), steps: u64::MAX, ..Limits::default() };
        let (result, _) = run_counted(&compiled(&format!("{head}{body}")), &Memory::default(), &limits);
        assert_eq!(result.unwrap_err().to_string(), "R009 it took more than 1 s", "{body}");
    }
}

/// Has windows without a screen, and says more than the machine about a time that is over.
struct Screen {
    open: tanda_core::open::Table,
    end: Option<std::time::Instant>,
}
struct Pane;
impl tanda_core::open::Thing for Pane {}

impl Screen {
    fn new(end: Option<std::time::Instant>) -> Screen {
        Screen { open: tanda_core::open::Table::new(9), end }
    }
}

impl Host for Screen {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        match name {
            "open.close" => Ok(self.open.close(&args[0]).map_or(Value::Null, |()| Value::Unit)),
            "window" => self.open.add("Window", Pane),
            "image" => self.open.add("Image", Pane),
            "window.show" | "window.text_width" => Ok(Value::Float(0.0)),
            _ => Ok(Value::Unit),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
    fn going(&self) -> Result<(), Error> {
        // As a host may do that compares something large. The time of the program does not end it in the middle.
        tanda_core::clock::work(1 << 20);
        match self.end.is_some_and(|end| std::time::Instant::now() >= end) {
            true => Err(Error::new("R009", "a game needs --seconds 0")),
            false => Ok(()),
        }
    }
}

/// Like any builtin of the host: the weight of the arguments and of the result, and nothing for the pixels.
#[test]
fn drawing_costs_what_it_is_given() {
    let head = "needs window\nlet w = window(\"a\", 320, 240); let t = \"x\".repeat(5000); let ps = (0..64).map(|i| (i.float(), 0.0));\n";
    let count = |source: &str| {
        let (end, used) = run_counted(&compiled(&format!("{head}{source}")), &Screen::new(None), &Limits::default());
        end.unwrap_or_else(|error| panic!("{error}\n{source}"));
        used
    };
    let before = count("");
    for (source, want) in [
        ("w.clear(\"red\"); w.rect(0.0, 0.0, 320.0, 240.0, \"red\"); let dt = w.show();", 0),
        ("w.text(0.0, 0.0, 12.0, t, \"red\");", 4),
        ("let x = w.text_width(12.0, t);", 4),
        ("w.polygon(ps, \"red\");", 2),
        ("let i = image(25, 50, t.bytes()); w.image(i, 0.0, 0.0);", 8 + 4),
        ("let same = w == w; let one = [w, w].unique();", 0),
        ("for i in 0..10 { w.clear(\"red\"); w.show(); }", 10),
    ] {
        assert_eq!(count(source) - before, want, "{source}");
    }
}

/// Also when it is over inside of one operation, the host is asked first: it knows that there is a window.
#[test]
fn the_host_says_why_the_time_is_over() {
    let data = "needs window\nlet w = window(\"a\", 1, 1); let mut a: Json = [1]; let mut b: Json = [1]; for i in 0..60 { a = [a, a]; b = [b, b]; }\n";
    let run = |work: &str| {
        let program = compiled(&format!("{data}{work}"));
        let start = std::time::Instant::now();
        let host = Screen::new(Some(start + std::time::Duration::from_secs(1)));
        let limits = Limits { seconds: Some(1), ..Limits::default() };
        let error = run_counted(&program, &host, &limits).0.unwrap_err();
        assert!(error.span.is_some() && start.elapsed().as_secs() < 20, "{work}: {:?}", start.elapsed());
        assert_eq!(error.to_string(), "R009 a game needs --seconds 0", "{work}");
    };
    let programs = ["a == b", "loop { w.show(); }", "(0..9).par_map(|x| a == b)"];
    std::thread::scope(|scope| programs.map(|program| scope.spawn(move || run(program))).map(|thread| thread.join().unwrap()));
}

/// What is drawn would come in any order, and one item could close what another one draws on.
#[test]
fn no_call_of_a_window_runs_inside_of_par_map() {
    let calls = [
        ("window", "window(\"b\", 1, 1)"),
        ("open.close", "w.close()"),
        ("window.show", "w.show()"),
        ("window.is_open", "w.is_open()"),
        ("window.held", "w.held(\"a\")"),
        ("window.pressed", "w.pressed(\"a\")"),
        ("window.typed", "w.typed()"),
        ("window.mouse", "w.mouse()"),
        ("window.wheel", "w.wheel()"),
        ("window.clicked", "w.clicked(\"left\")"),
        ("window.dragging", "w.dragging(\"left\")"),
        ("window.clear", "w.clear(\"red\")"),
        ("window.rect", "w.rect(0.0, 0.0, 1.0, 1.0, \"red\")"),
        ("window.round_rect", "w.round_rect(0.0, 0.0, 1.0, 1.0, 1.0, \"red\")"),
        ("window.circle", "w.circle(0.0, 0.0, 1.0, \"red\")"),
        ("window.line", "w.line(0.0, 0.0, 1.0, 1.0, 1.0, \"red\")"),
        ("window.polygon", "w.polygon([(0.0, 0.0)], \"red\")"),
        ("window.text", "w.text(0.0, 0.0, 12.0, \"a\", \"red\")"),
        ("window.text_width", "w.text_width(12.0, \"a\")"),
        ("window.image", "w.image(i, 0.0, 0.0)"),
        ("window.sprite", "w.sprite(i, (0.0, 0.0, 1.0, 1.0), (0.0, 0.0, 2.0, 2.0), false)"),
        ("window.camera", "w.camera(0.0, 0.0, 1.0)"),
        ("window.view", "w.view()"),
    ];
    let head = "needs window, lib\nlet w = window(\"a\", 1, 1); let i = image(1, 1, \"abcd\".bytes());";
    // This one belongs to libraries, and the checker refuses it.
    let source = format!("{head}\n[1, 2].par_map(|n| {{ w.handle(); n }})");
    let errors = tanda_check::check(&tanda_syntax::parse(&source).unwrap(), &source).unwrap_err();
    assert!(errors.len() == 1 && errors[0].code == "C062", "{errors:?}");
    for builtin in tanda_core::builtins::ALL.iter().filter(|b| b.name.starts_with("window") && b.name != "window.handle") {
        assert!(calls.iter().any(|(name, _)| *name == builtin.name), "{} is not tried", builtin.name);
    }
    let run = |body: &str, limits: &Limits| {
        let host = Screen::new(None);
        let end = run_counted(&compiled(&format!("{head}\n[1, 2].par_map(|n| {{ {body}; n }})")), &host, limits).0;
        (end.map_err(|error| error.to_string()), host.open.len())
    };
    // On several threads, and with a limit of steps on one
    for limits in [Limits::default(), Limits { steps: 1000, ..Limits::default() }] {
        for (name, call) in calls {
            let (end, open) = run(call, &limits);
            let error = end.expect_err(name);
            assert!(error.starts_with("R011 a window cannot be used inside of par_map"), "{name}: {error}");
            assert_eq!(open, 2, "{name}");
        }
        // An image can be used there, and closed.
        assert!(run("image(1, 1, \"abcd\".bytes()).close()", &limits).0.is_ok());
    }
}
