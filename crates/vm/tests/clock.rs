//! Going through values costs no steps, so the clock has to be looked at in another way: after each 65,536 values that something goes
//! through, also in the middle of one operation.
mod common;
use common::{Memory, Strict};
use std::sync::atomic::Ordering;
use std::time::Instant;
use tanda_core::work::{self, Rehearsal};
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

/// Programs that go through values, and the place of the instruction that does it. One for each that can.
const CUT: &[(&str, &str)] = &[
    // In the fast loop
    ("let m = [((1, 1), 5), ((3, 4), 6)].to_map(); m[(3, 4)]", "m[(3, 4)]"),
    ("let xs = [1, 2]; if xs == [1, 3] { 1 } else { 2 }", "xs == [1, 3]"),
    ("let xs = [1, 2]; if xs != [1, 2] { 1 } else { 2 }", "xs != [1, 2]"),
    ("let xs = [1, 2]; let ys = [1, 3]; if xs == ys { 1 } else { 2 }", "xs == ys"),
    ("let xs = [1, 2]; let ys = [1, 3]; if xs < ys { 1 } else { 2 }", "xs < ys"),
    ("let xs = [1, 2]; let ys = [1, 3]; xs != ys", "xs != ys"),
    ("let f = |p: (Int, Int)| match p { (1, 2) => 1, _ => 2 }; let xs = [(1, 2)]; f(xs[0]) + [xs, xs].unique().len()", "[xs, xs].unique()"),
    // Builtins, and what looks into a map
    ("let xs = [(1, 2), (3, 4)]; xs.contains((3, 4))", "xs.contains((3, 4))"),
    ("let xs = [(1, 2), (3, 4)]; xs.unique()", "xs.unique()"),
    ("let xs = [(3, 4), (1, 2)]; xs.sort()", "xs.sort()"),
    ("let xs = [(3, 4), (1, 2)]; xs.max()", "xs.max()"),
    ("let xs = [3, 4]; xs.sort_by(|x| ((x, 1), 2))", "xs.sort_by(|x| ((x, 1), 2))"),
    ("let xs = [3, 4]; xs.min_by(|x| (x, 1))", "xs.min_by(|x| (x, 1))"),
    ("let xs = [3, 4]; xs.group_by(|x| (x, 1))", "xs.group_by(|x| (x, 1))"),
    ("let m = [((1, 1), 5), ((3, 4), 6)].to_map(); m.get((3, 4))", "m.get((3, 4))"),
    ("let m = [((1, 1), 5), ((3, 4), 6)].to_map(); m.get((3, 4)).or(1)", "m.get((3, 4)).or(1)"),
    ("let m = [((1, 1), 5), ((3, 4), 6)].to_map(); m.has((3, 4))", "m.has((3, 4))"),
    ("let mut m = [((1, 1), 5), ((3, 4), 6)].to_map(); m[(3, 4)] = 7; m.len()", "m[(3, 4)]"),
    ("let mut m = [((1, 1), 5), ((3, 4), 6)].to_map(); m[(3, 4)] += 7; m.len()", "m[(3, 4)]"),
    ("let mut m = [((1, 1), [5]), ((3, 4), [6])].to_map(); m[(3, 4)].push(7); m.len()", "m[(3, 4)].push(7)"),
    ("let mut m = [((1, 1), 5), ((3, 4), 6)].to_map(); m.remove((3, 4))", "m.remove((3, 4))"),
    // Text and data
    ("let xs = [1, 2]; str(xs)", "str(xs)"),
    ("let xs = [1, 2]; f\"{xs}\"", "f\"{xs}\""),
    ("let xs = [1, 2]; xs.to_json()", "xs.to_json()"),
    ("let xs = [1, 2]; xs.to_yaml()", "xs.to_yaml()"),
    ("let xs = [1, 2]; print(xs); 1", "print(xs)"),
    ("let j: Json = [1, 2]; j.to::<[Int]>()", "j.to::<[Int]>()"),
    ("\"a b\".find_all(\"[a-z]\")", "\"a b\".find_all(\"[a-z]\")"),
    ("\"a b\".replace_re(\"[a-z]\", \"c\")", "\"a b\".replace_re(\"[a-z]\", \"c\")"),
    ("let t = \"ab\".repeat(2000); t[1..3]", "t[1..3]"),
    ("needs lib(\"a\")\nextern \"a\" { fn seen(text: cstr) -> cstr; }\nlet xs = [1, 2]; seen(xs.to_json()); 1", "xs.to_json()"),
    // `try` is no way around it, and threads tell it to the one that waits.
    ("let xs = [1, 2]; let ys = [1, 3]; let r = try { xs == ys }; print(\"after\"); 1", "xs == ys"),
    ("let m = [((1, 1), 5), ((3, 4), 6)].to_map(); (0..5000).par_map(|i| m[(3, 4)]).len()", "m[(3, 4)]"),
];

/// The time is over after the first value, the second one and so on. Whenever something was cut short, it is R009 at its own place, and
/// nothing is printed or given afterwards.
#[test]
fn whatever_is_cut_short_ends_the_run_there() {
    let mut missing = vec![];
    for (source, place) in CUT {
        let program = tanda_check::check(&tanda_syntax::parse(source).unwrap(), source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
        let run = |host: &Strict| run_counted(&program, host, &Limits::default()).0;
        let host = Strict::default();
        let want = format!("{:?}", run(&host).unwrap_or_else(|e| panic!("{e}\n{source}")));
        let printed = host.0.printed.into_inner().unwrap();
        let mut places = vec![];
        for after in 1..40 {
            let rehearsal = Rehearsal { after, ..Rehearsal::default() };
            work::rehearse(Some(rehearsal.clone()));
            let host = Strict::default();
            let end = run(&host);
            work::rehearse(None);
            let wrote = host.0.printed.into_inner().unwrap();
            if !rehearsal.happened.load(Ordering::SeqCst) {
                assert_eq!((format!("{:?}", end.unwrap()), &wrote), (want.clone(), &printed), "{source}");
                continue;
            }
            let error = end.expect_err(source);
            assert_eq!(error.to_string(), "R009 it took more than 60 s", "{source}");
            assert!(wrote.is_empty(), "{source}: {wrote:?}");
            let span = error.span.unwrap_or_else(|| panic!("nobody asked after it: {source}"));
            places.push(&source[span.start as usize..span.end as usize]);
            places.dedup();
        }
        if !places.contains(place) {
            missing.push(format!("{place} is not in {places:?}"));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
