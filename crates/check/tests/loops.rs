//! `while let`, labels, and loops with a value.
mod common;
use common::{error, fixed, gives, ok, value};

/// One message, with all of these parts in it.
#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let e = error(source);
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

#[track_caller]
fn all(cases: &[(&str, &str)]) {
    for (source, want) in cases {
        let got = value(source);
        assert!(got == *want || want.starts_with('R') && got.starts_with(want), "{got} and not {want}\n{source}");
    }
}

#[test]
fn while_let_runs_until_the_pattern_does_not_fit() {
    all(&[
        ("let mut xs = [1, 2, 3]; let mut sum = 0; while let Some(x) = xs.pop() { sum = sum * 10 + x; } (sum, xs)", "(321, [])"),
        ("let mut n = 0; while let Some(x) = [1].get(5) { n = x; } n", "0"),
        ("let mut xs = [1, 2, 3, 4]; let mut out = []; while let Some(x) = xs.pop() { if x == 3 { continue; } if x == 1 { break; } out.push(x); } out", "[4, 2]"),
        ("let mut i = 0; while let 0..=4 = i { i += 1; } i", "5"),
        ("let mut p = (0, \"a\"); while let (0 | 1, s) = p { p = (p.0 + 1, s + \"b\"); } p", "(2, \"abb\")"),
        ("enum T { More(Int), End }\nfn next(n: Int) -> T { if n > 2 { T::End } else { T::More(n + 1) } }\nlet mut t = T::More(0); let mut c = 0; while let T::More(n) = t { t = next(n); c += 1; } c", "4"),
        ("let j = \"[1, [2, []]]\".json(); let mut n = 0; let mut at = j; while let Some(x) = at.list().last() { n += 1; at = x; } n", "2"),
        // The value is worked out again before every turn, also after `continue`.
        ("let mut xs = [3, 2, 1]; while let Some(_) = xs.pop() { continue; } xs.len()", "0"),
        ("fn f(xs: [Int]) -> Int { let mut ys = xs; while let Some(y) = ys.pop() { if y > 1 { return y; } } 0 }\n(f([5, 1]), f([]))", "(5, 0)"),
        ("fn f() -> Option<Int> { let mut xs = [Some(1), None]; while let Some(x) = xs.pop() { x?; } Some(1) }\nf()", "None"),
        ("let mut xs = [1, 0]; while let Some(x) = xs.pop() { 1 / x; } 1", "R001"),
        ("let mut xs = [1, 2]; while let Some(x) = xs.pop() { x } xs", "[]"),
    ]);
}

#[test]
fn while_let_has_the_types_of_if_let() {
    assert_eq!(gives("while let Some(x) = [1].get(3) { x; }"), "()");
    has("while let Some(x) = 5 { }", &["C041"]);
    has("while let Some(x) = [1].first() { x + \"a\" }", &["C023"]);
    has("while let Some(x) = [1].first() { } x", &["C010", "no name \"x\""]);
    has("while let Some(x) = [1].first() { x = 2; }", &["C030", "x cannot change"]);
    // Nothing leaves it with `break`, and it still ends.
    assert_eq!(gives("fn f() -> Int { while let Some(x) = [1].first() { return x; } 0 }\nf()"), "Int");
    ok("let mut xs = [[1], []]; while let Some(x) = xs.pop() { for y in x { if y == 1 { break; } } }");
}
