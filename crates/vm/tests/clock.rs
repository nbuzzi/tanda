//! Going through values costs no steps, so the clock has to be looked at in another way: after each 65,536 values that something goes through,
//! also in the middle of one operation.
mod common;
use common::Memory;
use std::time::Instant;
use tanda_core::Value;
use tanda_vm::{run_counted, Limits};

/// Two equal trees that share nothing
const TREES: &str = "enum Tree { Leaf(Int), Node([Tree]) }
fn mk(d: Int) -> Tree { if d == 0 { Tree::Leaf(d) } else { Tree::Node([mk(d - 1), mk(d - 1)]) } }
let t = mk(16); let u = mk(16); let mut n = 0;\n";

/// Two equal lists, small in memory, of which a comparison goes through 200 to the power of 5 numbers. And two equal texts of 16 MB.
const LARGE: &str = "fn wide(x: Int) -> [[[[[Int]]]]] {
    let a = (0..200).map(|i| x); let b = (0..200).map(|i| a); let c = (0..200).map(|i| b); let d = (0..200).map(|i| c); (0..200).map(|i| d)
}
let t = wide(1); let u = wide(1);
let long = \"x\".repeat(16000000); let same = \"x\".repeat(16000000); let mut n = 0;\n";

fn late(before: &str, source: &str) {
    let text = format!("{before}{source}");
    let tree = tanda_syntax::parse(&text).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    let program = tanda_check::check(&tree, &text).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    let start = Instant::now();
    let result = run_counted(&program, &Memory::default(), &Limits { seconds: 1, ..Limits::default() }).0;
    let took = start.elapsed();
    assert_eq!(result.map_err(|error| error.to_string()), Err("R009 it took more than 1 s".into()), "{source}");
    // Far more than it needs, for a computer that is busy
    assert!(took.as_secs() < 20, "{took:?}: {source}");
}

/// Each of them would take much longer until the next look that the steps bring.
#[test]
fn a_loop_that_only_goes_through_values() {
    for source in [
        "loop { if t == u { n += 1; } }",
        "loop { if t != u { n += 1; } }",
        "let xs = [t]; loop { if xs == [u] { n += 1; } }",
        "loop { let r = try { assert t == u; 1 }; if r.is_ok() { n += 1; } }",
        "let xs = [t, u]; loop { n += xs.unique().len(); }",
        "let xs = [mk(0), t]; loop { if xs.contains(u) { n += 1; } }",
        "let xs = [mk(0), t]; loop { n += xs.index_of(u).or(0); }",
        "(0..8).par_map(|i| { let mut n = 0; loop { if t == u { n += 1; } } n });",
        "(0..100000).par_map(|i| if t == u { 1 } else { 0 });",
        "(0..100000).map(|i| if t == u { 1 } else { 0 });",
    ] {
        late(TREES, source);
    }
}

/// One operation that would take minutes or years stops inside.
#[test]
fn one_operation_that_does_not_end() {
    for source in [
        "if t < u { n = 1; }",
        "let r = [t, u, t, u].sort();",
        "let r = [t, u, t, u].max();",
        "let r = min(t, u);",
        "let r = (0..100).sort_by(|x| if x % 2 == 0 { t } else { u });",
        "let r = (0..100).min_by(|x| if x % 2 == 0 { t } else { u });",
        "let r = (0..8).par_map(|i| t < u);",
        // Long texts, many times
        "let a = (0..1000000).map(|i| long); let b = (0..1000000).map(|i| same); if a == b { n = 1; }",
        "let a = (0..1000000).map(|i| (i, long)); let b = (0..1000000).map(|i| (i, same)); if a <= b { n = 1; }",
        "let a = (0..1000000).map(|i| if i % 2 == 0 { long } else { same }); let r = a.sort();",
        "let a = (0..1000000).map(|i| long); let r = a.contains(f\"{same[1..]}y\");",
        "let a = (0..1000000).map(|i| if i % 2 == 0 { long } else { same }); let r = a.unique();",
        "let a = (0..1000000).map(|i| (i, long)); let r = a.map(|p| (p, 1)).to_map();",
        "let a = (0..1000000).map(|i| (1, i)); let r = a.group_by(|p| (p.1, long));",
    ] {
        late(LARGE, source);
    }
}

/// The hash of a long key is no step either.
#[test]
fn keys_of_maps() {
    for source in [
        "let m = [(long, 1)].to_map(); loop { n += m.get(same).or(0); }",
        "let m = [(long, 1)].to_map(); loop { n += m[same]; }",
        "let m = [((1, long), 1)].to_map(); loop { if m.has((1, same)) { n += 1; } }",
        "let mut m = [(long, 1)].to_map(); loop { m[same] = 2; }",
        "let mut m = [(long, 1)].to_map(); loop { m[same] += 2; }",
        "let a = [(long, 1)].to_map(); let b = [(same, 1)].to_map(); loop { if a == b { n += 1; } }",
    ] {
        late(LARGE, source);
    }
}

/// What was cut short never reaches the program or the world outside of it.
#[test]
fn nothing_happens_after_the_time() {
    let host = Memory::default();
    let text = format!("{LARGE}let r = try {{ if t < u {{ print(\"less\"); }} else {{ print(\"not less\"); }} }}; print(\"after\");");
    let program = tanda_check::check(&tanda_syntax::parse(&text).unwrap(), &text).unwrap();
    let limits = Limits { seconds: 1, ..Limits::default() };
    assert_eq!(run_counted(&program, &host, &limits).0.unwrap_err().to_string(), "R009 it took more than 1 s");
    assert!(host.printed.lock().unwrap().is_empty());
    // The next run on this thread has its own time.
    let small = "let a = [[1, 2], [3]]; a == [[1, 2], [3]]";
    let program = tanda_check::check(&tanda_syntax::parse(small).unwrap(), small).unwrap();
    assert!(matches!(run_counted(&program, &host, &Limits::default()).0, Ok(Value::Bool(true))));
}
