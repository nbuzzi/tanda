//! `&mut` in the head of `for`, `match` and `if let`: names that stand for a part of a place.
mod common;
use common::{error, fixed, ok, run, value};

const TYPES: &str = "struct Foe { life: Int, name: Str }
struct World { foes: [Foe], log: [Str], best: Option<Foe> }
enum Thing { Hero(Foe), Pair(Int, [Int]), Wall, Wait(Int) }
impl Foe { fn hit(&mut self, n: Int) -> Int { self.life -= n; self.life } }
impl Thing {
  fn hit(&mut self, n: Int) { match self { Thing::Hero(f) => { f.hit(n); } Thing::Pair(a, b) => { a += n; b.push(a); } _ => {} } }
}
fn foe(life: Int) -> Foe { Foe { life, name: \"ñ\" } }
fn grow(n: &mut Int) { n += 1; }
";

#[track_caller]
fn is(source: &str, out: &str) {
    assert_eq!(value(&format!("{TYPES}{source}")), out, "{source}");
}

#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let e = error(&format!("{TYPES}{source}"));
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

#[track_caller]
fn repair(source: &str, out: &str) {
    let now = fixed(&format!("{TYPES}{source}"));
    assert_eq!(now.strip_prefix(TYPES).unwrap(), out);
    value(&now);
}

#[test]
fn the_items_of_a_list() {
    is("let mut xs = [1, 2, 3]; for x in &mut xs { x *= 2; } xs", "[2, 4, 6]");
    is("let mut xs = [1, 2, 3]; for x in &mut xs { *x = *x + 1; } xs", "[2, 3, 4]");
    is("let mut xs = [1, 2]; let old = xs; for x in xs.iter_mut() { x += 1; } (old, xs)", "([1, 2], [2, 3])");
    is(
        "let mut xs = [foe(5), foe(6)]; for f in &mut xs { f.hit(2); f.name += \"!\"; } xs.map(|f| (f.life, f.name))",
        "[(3, \"ñ!\"), (4, \"ñ!\")]",
    );
    is("let mut xs: [Int] = []; for x in &mut xs { x += 1; } xs", "[]");
    is("let mut xs = [[1], [2, 3]]; for row in &mut xs { for x in &mut row { x += 1; } row.push(0); } xs", "[[2, 0], [3, 4, 0]]");
    is("let mut w = World { foes: [foe(1)], log: [], best: None }; for f in &mut w.foes { f.hit(1); w.log.push(f\"{f.life}\"); } (w.foes[0].life, w.log)", "(0, [\"0\"])");
    is("let mut xs = [1, 2, 3]; for (i, x) in xs.iter_mut().enumerate() { x = i * x; } xs", "[0, 2, 6]");
    is("let mut xs = [(1, \"a\"), (2, \"b\")]; for (n, s) in &mut xs { n += 1; s += \"é\"; } xs", "[(2, \"aé\"), (3, \"bé\")]");
    is("let mut xs = [(1, 5), (2, 6)]; for (n, m) in &mut xs { n += m; } xs", "[(6, 5), (8, 6)]");
    is("let mut xs = [1, 2]; for x in &mut xs { grow(x); grow(&mut x); } xs", "[3, 4]");
    is("fn up(xs: &mut [Int]) { for x in xs { x += 1; } }\nlet mut xs = [1]; up(&mut xs); xs", "[2]");
    // The type of the items is known only after the loop.
    is("let mut xs = []; for x in &mut xs { x.push(1); } xs.push([2]); for x in &mut xs { x.push(3); } xs", "[[2, 3]]");
    is("let f = |n| { let mut xs = [n, n]; for x in &mut xs { x += 1; } xs }; f(1)", "[2, 2]");
    is("[1, 2].map(|n| { let mut o = Some(n); match &mut o { Some(m) => { m += 1; return m; } None => 0 } })", "[2, 3]");
    // The step to the place is found once.
    is("let mut g = [[1], [5]]; let mut i = 0; for x in &mut g[i] { i = 1; x += 1; } (g, i)", "([[2], [5]], 1)");
    is("fn next(n: &mut Int) -> Int { n += 1; n }\nlet mut g = [[1, 1], [5]]; let mut i = -1; for x in &mut g[next(&mut i)] { x += 1; } (g, i)", "([[2, 2], [5]], 0)");
}

#[test]
fn the_values_of_a_map() {
    is("let mut m = {\"a\": 1, \"é\": 2}; for (k, v) in &mut m { v += k.len(); } m", "{\"a\": 2, \"é\": 3}");
    is("let mut m = {\"a\": [1]}; for v in m.values_mut() { v.push(2); } m", "{\"a\": [1, 2]}");
    is("let mut m = {\"a\": 1, \"b\": 2}; for (i, (k, v)) in m.iter_mut().enumerate() { v = i; } m", "{\"a\": 0, \"b\": 1}");
    is("let mut m = {\"a\": 1, \"b\": 2}; for (i, v) in m.values_mut().enumerate() { v += i; } m", "{\"a\": 1, \"b\": 3}");
    is("let mut m: {Int: Int} = {}; for (_, v) in m.iter_mut() { v += 1; } m", "{}");
    has("let mut m = {\"a\": 1}; for (k, v) in &mut m { k = \"b\"; v = 2; }", &["C030", "k is a copy", "no position, key"]);
    has("let mut xs = [1]; for (i, x) in xs.iter_mut().enumerate() { i += 1; }", &["C030", "i is a copy"]);
}

#[test]
fn the_values_of_a_case() {
    is("let mut t = Thing::Hero(foe(5)); t.hit(2); match t { Thing::Hero(f) => f.life, _ => 0 }", "3");
    is("let mut t = Thing::Pair(1, []); t.hit(2); t.hit(3); match t { Thing::Pair(a, b) => (a, b), _ => (0, []) }", "(6, [3, 6])");
    is("let mut o = Some(1); if let Some(n) = &mut o { n += 1; } o", "Some(2)");
    is("let mut w = World { foes: [], log: [], best: Some(foe(3)) }; if let Some(f) = &mut w.best { f.hit(1); w.log.push(\"x\"); } (w.best?.life, w.log)", "(2, [\"x\"])");
    is("let mut r: Result<Int, Str> = Err(\"a\"); match &mut r { Ok(n) => n += 1, Err(e) => e += \"ñ\" } r", "Err(\"añ\")");
    is("let mut p = (1, foe(2)); match &mut p { (n, {life, ..}) => { n = life; life = 7; } } (p.0, p.1.life)", "(2, 7)");
    // The value of the arm, also one that the name has
    is("let mut o = Some(1); let a = match &mut o { Some(n) => { n += 1; n } None => 0 }; (a, o)", "(2, Some(2))");
    is("let mut o = Some(\"a\"); o = match &mut o { Some(s) => { s += \"b\"; Some(s + \"c\") } None => None }; o", "Some(\"abc\")");
    // A guard reads what is there.
    is("let mut o = Some(5); match &mut o { Some(n) if n > 9 => n = 0, Some(n) if n > 4 => n = 1, _ => {} } o", "Some(1)");
    is(
        "let mut o = Some(Some((1, foe(2)))); match &mut o { Some(Some((a, {life, ..}))) => { a += 1; life += 1; } _ => {} } o??.1.life",
        "3",
    );
    is("let mut t = Thing::Hero(foe(5)); if let Thing::Hero({life, name}) = &mut t { life = 1; name = \"é\"; } match t { Thing::Hero(f) => (f.life, f.name), _ => (0, \"\") }", "(1, \"é\")");
    // Without a change the place is free.
    is("impl Thing { fn next(&mut self) { match self { Thing::Wait(n) => { if n == 0 { self = Thing::Wall; } else { self = Thing::Wait(n - 1); } } _ => {} } } }\nlet mut t = Thing::Wait(1); t.next(); t.next(); t == Thing::Wall", "true");
    is("let mut xs = [1, 2]; for x in &mut xs { xs.push(x); } xs", "[1, 2, 1, 2]");
    is("impl Thing { fn next(&mut self) { self = match self { Thing::Wait(n) => { n -= 1; if n == 0 { Thing::Wall } else { self_of(n) } } other => other }; } }\nfn self_of(n: Int) -> Thing { Thing::Wait(n) }\nlet mut t = Thing::Wait(2); t.next(); t.next(); t == Thing::Wall", "true");
    has("let mut o = Some(5); match &mut o { Some(n) if { n = 2; true } => {} _ => {} }", &["C030", "condition of an arm"]);
}

#[test]
fn ways_out() {
    is(
        "let mut xs = [1, 2, 3, 4]; for x in &mut xs { x += 10; if x == 11 { continue; } if x == 13 { break; } x += 100; } xs",
        "[11, 112, 13, 4]",
    );
    is("fn f(xs: &mut [Str]) -> Str { for x in xs { x += \"!\"; if x == \"b!\" { return x; } } \"none\" }\nlet mut xs = [\"a\", \"b\", \"c\"]; (f(&mut xs), xs)", "(\"b!\", [\"a!\", \"b!\", \"c\"])");
    is("fn f(xs: &mut [Option<Int>]) -> Option<Int> { let mut sum = 0; for x in xs { let n = x?; x = Some(n + 1); sum += n; } Some(sum) }\nlet mut xs = [Some(1), None, Some(3)]; (f(&mut xs), xs)", "(None, [Some(2), None, Some(3)])");
    is("fn f(g: &mut [[Int]]) -> Int { for row in g { for x in &mut row { x += 1; if x > 2 { return x; } } row.push(0); } 0 }\nlet mut g = [[1], [2, 3], [4]]; (f(&mut g), g)", "(3, [[2, 0], [3, 3], [4]])");
    is("fn f(o: &mut Option<Int>) -> Int ensures result > 0 { if let Some(n) = o { n += 1; return n; } 1 }\nlet mut o = Some(1); (f(&mut o), o)", "(2, Some(2))");
    // An error: the turns that ended, and this part as it is then
    is("let mut xs = [1, 2, 0, 4]; let r = try { for x in &mut xs { x += 1; 10 / (x - 1); } }; (r.is_ok(), xs)", "(false, [2, 3, 1, 4])");
    is(
        "let mut xs = [\"a\", \"b\"]; let r = try { for x in &mut xs { x += \"!\"; if x == \"b!\" { fail(\"no\"); } } }; xs",
        "[\"a!\", \"b!\"]",
    );
    is(
        "let mut g = [[1], [2]]; let r = try { for row in &mut g { row.push(5); for x in &mut row { x += 1; assert x != 3; } } }; g",
        "[[2, 6], [3, 5]]",
    );
    is("let mut xs = [1, 0, 3]; for x in &mut xs { let old = x; x += 1; let r = try { x = 50; 1 / old }; } xs", "[50, 50, 50]");
    is("let mut o = Some([1]); let r = try { if let Some(v) = &mut o { v.push(2); fail(\"x\"); } }; o", "Some([1, 2])");
}

#[test]
fn ways_out_of_several_loops() {
    is("let mut g = [[1, 2], [3]]; let v = 'a: loop { for row in &mut g { row.push(0); for x in &mut row { x += 1; if x == 3 { break 'a x * 10; } } } break 0; }; (v, g)", "(30, [[2, 3, 0], [3]])");
    // The value is what the name has then.
    is("let mut o = Some([1]); let v = loop { if let Some(xs) = &mut o { xs.push(2); break xs; } }; (v, o)", "([1, 2], Some([1, 2]))");
    is(
        "let mut o = Some([1]); let mut v = loop { if let Some(xs) = &mut o { xs.push(2); break xs; } }; v.push(3); (v, o)",
        "([1, 2, 3], Some([1, 2]))",
    );
    is("let mut p = ([1], \"a\"); let v = 'a: loop { match &mut p { (xs, s) => { s += \"ñ\"; for x in &mut xs { x += 1; break 'a (x, s); } } } }; (v, p)", "((2, \"añ\"), ([2], \"añ\"))");
    is(
        "let mut g = [[1, 2], [3]]; 'a: for row in &mut g { for x in &mut row { x *= 2; if x % 4 == 0 { continue 'a; } } row.push(9); } g",
        "[[2, 4], [6, 9]]",
    );
    is("let mut xs = [1, 2]; 'a: loop { for x in &mut xs { let r = try { x += 5; if x == 7 { break 'a; } }; } } xs", "[6, 7]");
    is("let mut xs = [1]; 'a: for i in 0..2 { for x in &mut xs { x += 1; continue 'a; } } xs.push(5); xs", "[3, 5]");
    is("let mut m = {\"a\": [1], \"b\": [2]}; let k = 'a: loop { for (k, v) in &mut m { v.push(0); let r = try { for x in &mut v { x += 1; if x == 3 { break 'a k + \"!\"; } } }; } break \"\"; }; (k, m)", "(\"b!\", {\"a\": [2, 1], \"b\": [3, 0]})");
    // What a loop further out lends stays lent.
    is(
        "let mut g = [[1], [2]]; for row in &mut g { 'a: loop { for x in &mut row { x += 1; break 'a; } } row.push(7); } g",
        "[[2, 7], [3, 7]]",
    );
    is("fn f(g: &mut [[Int]]) -> Int { 'a: for row in g { for x in &mut row { loop { x += 1; if x < 4 { continue 'a; } return x; } } } 0 }\nlet mut g = [[1], [5], [5]]; (f(&mut g), g)", "(6, [[2], [6], [5]])");
    // An error after the jump finds nothing that is still lent.
    is("let mut xs = [1]; let r = try { 'a: loop { for x in &mut xs { x = 2; break 'a; } } xs = [5]; fail(\"x\"); }; xs", "[5]");
}

#[test]
fn while_let_lends() {
    is("let mut o = Some(3); while let Some(n) = &mut o { n -= 1; if n == 0 { break; } } o", "Some(0)");
    is("impl Thing { fn run(&mut self) -> Int { let mut c = 0; while let Thing::Wait(n) = self { n -= 1; c += 1; if n < 0 { return c; } } c } }\nlet mut t = Thing::Wait(2); (t.run(), t == Thing::Wait(-1))", "(3, true)");
    // The steps to the place are taken again before every turn.
    is(
        "let mut xs = [Some(1), Some(2), None]; let mut i = 0; while let Some(n) = &mut xs[i] { n += 10; i += 1; } (xs, i)",
        "([Some(11), Some(12), None], 2)",
    );
    is(
        "let mut xs = [Some(1)]; let mut i = 0; let r = try { while let Some(n) = &mut xs[i] { n += 10; i += 1; } }; (r.is_ok(), xs)",
        "(false, [Some(11)])",
    );
    is("let mut o = Some(0); 'a: while let Some(n) = &mut o { n += 1; loop { if n < 3 { continue 'a; } break 'a; } } o", "Some(3)");
    is("let mut o = Some(2); let r = try { while let Some(n) = &mut o { n -= 1; 1 / n; } }; o", "Some(0)");
    is("let mut p = (0, [1]); while let (0..=2, xs) = &mut p { xs.push(xs.len()); if xs.len() > 3 { break; } } p", "(0, [1, 1, 2, 3])");
    // Nothing is lent, so the place is free.
    is(
        "let mut o = Some(2); let mut c = 0; while let Some(n) = o { c += 1; o = if n > 0 { Some(n - 1) } else { None }; } (o, c)",
        "(None, 3)",
    );
    has("let mut o = Some(3); while let Some(n) = &mut o { n -= 1; if n == 0 { o = None; } }", &["C030", "n is a part of o"]);
    has("let mut xs = [1]; while let Some(x) = xs.pop() { x += 1; }", &["C030", "x"]);
    repair(
        "let mut o = Some(1); while let Some(n) = o { n += 1; break; } o",
        "let mut o = Some(1); while let Some(n) = &mut o { n += 1; break; } o",
    );
}

/// A change through a name and the same change written out leave the same, when a `try` catches what comes after it.
#[test]
fn an_error_while_something_is_lent() {
    let head = "struct P { life: Int, at: (Int, Int), log: [Int] }
impl P { fn hit(&mut self, n: Int) { self.life -= n; } fn bad(&mut self) { self.life = 77; self.log.push(9); fail(\"x\"); } }
fn p(life: Int) -> P { P { life, at: (0, 0), log: [] } }
fn risky() -> Int { fail(\"r\") }
let mut xs = [p(5), p(7)]; let mut i = 0;\n";
    for (source, want) in [
        ("try { xs[0].life = 1; risky(); }; xs[0].life", "1"),
        ("try { match &mut xs[0] { e => { e.life = 1; risky(); } } }; xs[0].life", "1"),
        ("try { for e in &mut xs { e.life += 1; if e.life == 8 { risky(); } } }; (xs[0].life, xs[1].life)", "(6, 8)"),
        ("let mut o = Some((1, 2)); try { if let Some((a, b)) = &mut o { a = 5; b = 6; risky(); } }; o", "Some((5, 6))"),
        ("let mut m = {\"a\": 1, \"b\": 2}; try { for (k, v) in &mut m { v = 9; risky(); } }; m", "{\"a\": 9, \"b\": 2}"),
        ("let mut t = [\"a\"]; try { for s in &mut t { s += \"é\"; s += \"b\"; risky(); } }; t", "[\"aéb\"]"),
        ("let mut t = [\"a\"]; try { for s in &mut t { s = \"\"; [1][5]; } }; t", "[\"\"]"),
        // The steps were found before, whatever changes later
        ("try { match &mut xs[i] { e => { i = 1; e.life = 1; risky(); } } }; (xs[0].life, xs[1].life)", "(1, 7)"),
        // A call takes back its own changes, and only these.
        ("try { match &mut xs[0] { e => { e.life = 1; e.hit(3); e.bad(); } } }; xs[0]", "P { life: -2, at: (0, 0), log: [] }"),
        ("try { for e in &mut xs { e.life = 1; let q = try { e.bad() }; e.log.push(e.life); } risky(); }; xs[1]", "P { life: 1, at: (0, 0), log: [1] }"),
        ("fn f(p: &mut P) { try { match &mut p.log { l => { l.push(1); risky(); } } }; p.life = 0; }\nf(&mut xs[0]); xs[0]", "P { life: 0, at: (0, 0), log: [1] }"),
        ("fn f(p: &mut P) { match &mut p.log { l => { l.push(1); risky(); } } }\ntry { f(&mut xs[0]) }; xs[0]", "P { life: 5, at: (0, 0), log: [] }"),
        // The innermost first: `l` into `e`, and then `e`
        ("try { match &mut xs[0] { e => { e.life = 1; match &mut e.log { l => { l.push(4); e.at.0 = 3; risky(); } } } } }; xs[0]", "P { life: 1, at: (3, 0), log: [4] }"),
        ("let mut g = [[[1, 2]], [[3]]]; try { for a in &mut g { a.push([0]); for b in &mut a { b.push(8); for c in &mut b { c += 1; if c == 3 { risky(); } } } } }; g", "[[[2, 3, 8], [0]], [[3]]]"),
        // Only what began in this `try`
        ("try { match &mut xs[0] { e => { let q = try { for l in &mut e.log { l = 5; } match &mut e.at { a => { a.0 = 2; risky(); } } }; e.at.1 = e.at.0 + 1; risky(); } } }; xs[0].at", "(2, 3)"),
        ("match &mut xs[0] { e => { e.life = 1; let q = try { e.life = 2; risky() }; e.life += 1; } } xs[0].life", "3"),
        // Left before: nothing goes back twice
        ("try { while true { match &mut xs[0] { e => { e.life = 0; let q = try { e.life = 3; break; }; } } } xs[0].life += 1; risky(); }; xs[0].life", "4"),
        ("try { for k in 0..2 { match &mut xs[k] { e => { try { e.life = 3; if k == 0 { continue; } risky(); }; e.life += 1; risky(); } } } }; (xs[0].life, xs[1].life)", "(3, 4)"),
        ("fn f(xs: &mut [P]) -> Int { try { for e in xs { e.life = 1; return 4; } }; 0 }\nlet n = f(&mut xs); (n, xs[0].life)", "(4, 1)"),
        ("fn f(o: &mut Option<Int>) -> Option<Int> { let r = try { if let Some(n) = o { n += 1; let x: Int = [Some(1), None].get(n)??; } risky(); }; Some(0) }\nlet mut o = Some(0); (f(&mut o), o)", "(Some(0), Some(1))"),
        // Made in the `try` or in a function that is called there
        ("[1, 2].map(|n| { let mut ys = [n]; try { for y in &mut ys { y += 5; risky(); } }; ys[0] })", "[6, 7]"),
        ("[1, 2].par_map(|n| { let mut ys = [n]; try { for y in &mut ys { y += 5; risky(); } }; ys[0] })", "[6, 7]"),
        ("try { let mut ys = [1]; for y in &mut ys { y += 1; risky(); } }; try { for e in &mut xs { e.life = 0; [1].map(|n| risky()); } }; xs[0].life", "0"),
        // Json
        ("let mut j: Json = {\"a\": [1]}; try { match &mut j[\"a\"] { a => { a = [2]; risky(); } } }; j", "{\"a\": [2]}"),
    ] {
        is(&format!("{head}{source}"), want);
    }
    // Many of them inside of each other
    let (mut open, mut close, mut ty) = (String::new(), String::new(), String::from("0"));
    for n in 0..40 {
        let of = if n == 0 { "v".into() } else { format!("a{}", n - 1) };
        open += &format!("for a{n} in &mut {of} {{ ");
        close += " }";
        ty = format!("[{ty}]");
    }
    is(&format!("let mut v = {ty}; try {{ {open}a39 += 7; fail(\"x\");{close} }}; v"), &ty.replace('0', "7"));
}

#[track_caller]
fn fails(source: &str) -> &'static str {
    run(&ok(source)).unwrap_err().code
}

/// Json that is too deep for its place cannot go back. That ends the program, as when it is written there, whatever the first error was.
#[test]
fn no_way_back() {
    let deep = "let mut d: Json = [1]; for i in 0..250 { d = [d]; }\nlet mut j: Json = {\"a\": 1}; for i in 0..9 { j = {\"a\": j}; }\n";
    let way = "j[\"a\"][\"a\"][\"a\"][\"a\"][\"a\"][\"a\"]";
    for source in [
        format!("{deep}{way} = d;"),
        format!("{deep}match &mut {way} {{ a => {{ a = d; }} }}"),
        format!("{deep}let r = try {{ match &mut {way} {{ a => {{ a = d; }} }} }}; 1"),
        format!("{deep}let r = try {{ match &mut {way} {{ a => {{ a = d; fail(\"x\"); }} }} }}; 1"),
    ] {
        assert_eq!(fails(&source), "R009", "{source}");
    }
    // The limit of calls ends it too.
    assert_eq!(fails("fn f(n: Int) -> Int { f(n + 1) }\nlet mut xs = [1]; let r = try { for x in &mut xs { x = 2; f(0); } }; xs"), "R009");
}

#[test]
fn the_place_is_lent_away() {
    has(
        "let mut xs = [1]; for x in &mut xs { x += 1; xs.push(1); }",
        &["C030", "x is a part of xs that changes here", "for i in 0..xs.len()", "xs[i]"],
    );
    has("let mut xs = [1]; for x in &mut xs { x += xs.len(); }", &["C030", "x is a part of xs"]);
    has("let mut xs = [1]; for x in &mut xs { x += 1; [1].each(|n| print(xs)); }", &["C030", "x is a part of xs"]);
    has(
        "let mut w = World { foes: [foe(1)], log: [], best: None }; for f in &mut w.foes { f.hit(1); print(w); }",
        &["C030", "f is a part of w.foes"],
    );
    has(
        "impl Thing { fn next(&mut self) { match self { Thing::Wait(n) => { n -= 1; if n == 0 { self = Thing::Wall; } } _ => {} } } }",
        &["C030", "n is a part of self", "self = match self { ... }"],
    );
    has("impl World { fn all(&mut self) { for f in &mut self.foes { f.hit(1); self.note(); } } fn note(&mut self) { self.log.push(\"\"); } }", &["C030", "f is a part of self.foes"]);
    has("let mut xs = [1]; for x in &mut xs { [1].each(|n| x += n); }", &["C031", "x was captured"]);
}

#[test]
fn without_the_mark() {
    repair(
        "let mut xs = [foe(1)]; for f in xs { f.hit(1); } xs[0].life",
        "let mut xs = [foe(1)]; for f in &mut xs { f.hit(1); } xs[0].life",
    );
    repair(
        "let mut xs = [foe(1)]; for f in &xs { f.hit(1); } xs[0].life",
        "let mut xs = [foe(1)]; for f in &mut xs { f.hit(1); } xs[0].life",
    );
    repair("let mut xs = [1]; for x in xs.iter() { x += 1; } xs", "let mut xs = [1]; for x in xs.iter_mut() { x += 1; } xs");
    repair(
        "let mut xs = [1]; for (i, x) in xs.iter().enumerate() { x += i; } xs",
        "let mut xs = [1]; for (i, x) in xs.iter_mut().enumerate() { x += i; } xs",
    );
    repair(
        "let mut xs = [1]; for (i, x) in xs.enumerate() { x += i; } xs",
        "let mut xs = [1]; for (i, x) in xs.iter_mut().enumerate() { x += i; } xs",
    );
    repair("let mut m = {\"a\": 1}; for v in m.values() { v += 1; } m", "let mut m = {\"a\": 1}; for v in m.values_mut() { v += 1; } m");
    repair("let xs = [1]; for x in xs { x += 1; } xs", "let mut xs = [1]; for x in &mut xs { x += 1; } xs");
    repair("let mut o = Some(1); if let Some(n) = o { n += 1; } o", "let mut o = Some(1); if let Some(n) = &mut o { n += 1; } o");
    repair(
        "impl Thing { fn up(&self) { match self { Thing::Wait(n) => n += 1, _ => {} } } }\nlet mut t = Thing::Wall; t.up();",
        "impl Thing { fn up(&mut self) { match self { Thing::Wait(n) => n += 1, _ => {} } } }\nlet mut t = Thing::Wall; t.up();",
    );
    has("let mut xs = [1]; for x in xs.iter_mut().filter(|x| x > 0) { x += 1; }", &["C030", "only .iter_mut()", "an if in the loop"]);
    has("for x in [1] { x += 1; }", &["C030", "x is a copy of the item"]);
    has("let mut xs = [foe(1)]; if let Some(f) = xs.get_mut(0) { f.hit(1); }", &["C021", "xs[...]"]);
    has("let mut o = Some(1); if let Some(n) = o.as_mut() { print(n); }", &["C021", "&mut o"]);
    has("let mut s = \"abc\"; for c in &mut s { c = \"x\"; }", &["C030", "c is a copy"]);
    has("let mut o = Some(1); if let Some(n) = &mut o { n = \"a\"; }", &["C023"]);
}

#[test]
fn a_name_can_hide_its_own_place() {
    is("let mut t = Some(1); if let Some(t) = &mut t { t += 1; } t", "Some(2)");
    is("let mut t = Some([1]); if let Some(t) = &mut t { for t in &mut t { t += 1; } t.push(5); } t", "Some([2, 5])");
    is(
        "let mut t = Some(Some(1)); match &mut t { Some(t) => match &mut t { Some(t) => t += 1, None => {} }, None => {} } t",
        "Some(Some(2))",
    );
    is("let mut xs = [[1], [2]]; for xs in &mut xs { for xs in &mut xs { xs *= 5; } } xs", "[[5], [10]]");
    is("let mut m = {\"é\": 1}; for (m, n) in &mut m { n += m.len(); } m", "{\"é\": 2}");
    is("struct F { life: Int, friends: [Int] }\nfn up(f: &mut F) { for f in &mut f.friends { f += 1; } f.life += 1; }\nlet mut f = F { life: 1, friends: [1, 2] }; up(&mut f); (f.life, f.friends)", "(2, [2, 3])");
    is(
        "fn up(t: &mut Option<Int>) -> Bool { if let Some(t) = t { t += 1; return true; } false }\nlet mut t = Some(1); (up(&mut t), t)",
        "(true, Some(2))",
    );
    is("let mut n = [1]; for (i, n) in n.iter_mut().enumerate() { n += i + 1; } n", "[2]");
    is("let mut t = Some(1); let f = |k| { let mut t = Some(k); if let Some(t) = &mut t { t += 1; } t }; (f(5), t)", "(Some(6), Some(1))");
    // The place outside is still guarded, when another name reaches it.
    has(
        "let mut t = Some([1]); if let Some(u) = &mut t { for t in &mut u { t += 1; } t = None; u.push(1); }",
        &["C030", "u is a part of t"],
    );
    has("let mut p = (1, 2); let p = &mut p.0; p = 5;", &["C030", "p is a copy of p.0", "give it another name"]);
    repair("let mut t = Some(1); if let Some(t) = t { t += 1; } t", "let mut t = Some(1); if let Some(t) = &mut t { t += 1; } t");
}

/// Parts that nothing can lend get no repair, whether the mark is there or not.
#[test]
fn json_has_no_parts_that_are_lent() {
    let j = "let mut j: Json = {a: [1, 2]};";
    for source in [
        format!("{j} for x in &mut j.a {{ x = 3; }} j"),
        format!("{j} for x in j.a {{ x = 3; }} j"),
        format!("{j} for x in j.a.iter_mut() {{ x = 3; }} j"),
        format!("{j} let mut i = 0; for x in j.a {{ x = 3; i += 1; }} j"),
    ] {
        let said = error(&source);
        assert!(said.contains("x is a copy: Json has no parts that for lends, so write j.a[i] = ...") && !said.contains("fix:"), "{said}");
    }
    is(&format!("{j} for i in 0..j.a.list().len() {{ j.a[i] = 3; }} j"), "{\"a\": [3, 3]}");
}
