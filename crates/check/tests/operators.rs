//! `+ - * /` and the minus sign on types of the program.
mod common;
use common::{parse, value};

const VEC: &str = "struct V { x: Float, y: Float }
impl V {
  fn add(self, o: V) -> V { V { x: self.x + o.x, y: self.y + o.y } }
  fn sub(self, o: V) -> V { self + -o }
  fn mul(self, k: Float) -> V { V { x: self.x * k, y: self.y * k } }
  fn div(self, o: V) -> Float { self.x / o.x }
  fn neg(self) -> V { self * -1 }
}
fn v(x: Float, y: Float) -> V { V { x, y } }
";

#[track_caller]
fn is(source: &str, out: &str) {
    assert_eq!(value(&format!("{VEC}{source}")), out, "{source}");
}

/// One message, with these parts. Lines are those after `VEC`.
#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let all = format!("{VEC}{source}");
    let Err(d) = tanda_check::check(&parse(&all), &all) else { panic!("accepted: {source}") };
    let e = d.iter().map(|d| d.render(&all)).collect::<Vec<_>>().join("\n");
    assert_eq!(d.len(), 1, "{e}");
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}");
    }
}

/// The repair is accepted, and gives this.
#[track_caller]
fn repaired(source: &str, out: &str) {
    let mut all = format!("{VEC}{source}");
    let Err(d) = tanda_check::check(&parse(&all), &all) else { panic!("accepted: {source}") };
    let fix = d[0].fix.clone().unwrap_or_else(|| panic!("no repair: {}", d[0].render(&all)));
    all.replace_range(fix.span.start as usize..fix.span.end as usize, &fix.text);
    assert_eq!(value(&all), out, "{all}");
}

/// The message has this, and no repair.
#[track_caller]
fn unrepaired(source: &str, part: &str) {
    has(source, &[part]);
    let all = format!("{VEC}{source}");
    let Err(d) = tanda_check::check(&parse(&all), &all) else { panic!("accepted: {source}") };
    assert!(d[0].fix.is_none(), "{}", d[0].render(&all));
}

#[test]
fn signs_call_functions() {
    is("let a = v(1, 2) + v(3, 4) * 2; (a.x, a.y)", "(7.0, 10.0)");
    is("let a = v(1, 2) - v(3, 5); (a.x, a.y)", "(-2.0, -3.0)");
    is("let a = -v(1, 2); (a.x, a.y, (- -a).x)", "(-1.0, -2.0, -1.0)");
    is("(v(6, 0) / v(4, 0), (v(6, 0) + v(2, 0)) / v(4, 0) + 1)", "(1.5, 3.0)");
    // The right side fits as an argument does.
    is("let n = 3; let a = v(1, 2) * n; let b = v(1, 2) * -2; (a.y, b.y)", "(6.0, -4.0)");
    is("let a = v(1, 2) + V { x: 1, y: 1 } + {x: 2, y: 2}; a.x", "4.0");
    is("let all = [v(1, 2), v(3, 4)]; let a = all.fold(v(0, 0), |a, b| a + b); (a.x, a.y)", "(4.0, 6.0)");
    is("let a = [v(1, 2)].map(|a| a * 2 + a)[0]; a.y", "6.0");
    is("let f = |a, b| a + b; f(v(1, 2), v(1, 2)).x", "2.0");
    is("let f = |k| v(1, 2) * k; f(2.0).x", "2.0");
    is("enum E { A(Int), B }\nimpl E { fn add(self, n: Int) -> [E] { [self].map(|e| match e { E::A(k) => E::A(k + n), E::B => E::B }) } }\n(E::A(1) + 2, E::B + 1)", "([E::A(3)], [E::B])");
    is(
        "struct M { c: Int }\nimpl M { fn add<T>(self, o: T) -> (M, T) { (self, o) } }\n((M { c: 1 } + \"é\").1, (M { c: 1 } + 2).1)",
        "(\"é\", 2)",
    );
    // An operator may give an Int or a text for two values of a type of the program, so such a result does not tell what the sides are.
    let dot = "struct D { a: Int }\nimpl D { fn mul(self, o: D) -> Int { self.a * o.a } fn add(self, o: D) -> Str { f\"{self.a}+{o.a}\" } fn neg(self) -> Int { -self.a } }\nlet (p, q) = (D { a: 2 }, D { a: 3 });\n";
    is(&format!("{dot}let f = |a, b| {{ let n: Int = a * b; n }}; f(p, q) + p * q"), "12");
    is(&format!("{dot}let f = |a, b| {{ let s: Str = a + b; s }}; f(p, q)"), "\"2+3\"");
    is(&format!("{dot}let f = |a| match -a {{ 0 => 1, n => n }}; f(p)"), "-2");
    // The type on the left decides.
    is("struct M { m: Int }\nimpl M { fn mul(self, o: V) -> V { o * self.m } }\n(M { m: 3 } * v(1, 2)).y", "6.0");
    // `==` compares contents, whatever `eq` says.
    is(
        "struct Q { a: Int }\nimpl Q { fn eq(self, o: Q) -> Bool { false } }\n(Q { a: 1 } == Q { a: 1 }, Q { a: 1 }.eq(Q { a: 1 }))",
        "(true, false)",
    );
    is(
        "struct Q { a: Int }\nimpl Q { fn add(self, o: Q) -> Q requires o.a > 0 { Q { a: self.a + o.a } } }\n(Q { a: 1 } + Q { a: 1 }).a",
        "2",
    );
}

#[test]
fn a_place_gets_the_sum() {
    is("let mut a = v(1, 2); a += v(1, 1); a -= v(0, 1); a *= 3; (a.x, a.y)", "(6.0, 6.0)");
    is("struct P { at: V, speed: V }\nimpl P { fn step(&mut self, dt: Float) { self.at += self.speed * dt; } }\nlet mut p = P { at: v(0, 0), speed: v(2, 4) }; p.step(0.5); p.step(0.5); p.at.y", "4.0");
    is("let mut all = [v(1, 2), v(3, 4)]; for a in &mut all { a += v(1, 0); } all[1] *= 2; let mut m = {\"é\": v(1, 1)}; m[\"é\"] += all[1]; m[\"é\"].x", "9.0");
    // The index is found out once and first, then the right side, and then the place is read.
    is("let mut log = [0]; let mut all = [v(1, 0), v(2, 0)]; all[{ log.push(1); 1 }] += { log.push(2); all[1] = v(10, 0); v(1, 0) }; (log, all[1].x)", "([0, 1, 2], 11.0)");
    is("let mut i = 0; let mut all = [v(1, 0), v(2, 0)]; all[i] += { i = 1; v(5, 0) }; (all[0].x, all[1].x)", "(6.0, 2.0)");
    is("struct Q { a: Int }\nimpl Q { fn add(self, n: Int) -> Q { Q { a: self.a / n } } }\nlet mut q = [Q { a: 4 }]; let r = try { q[0] += 0; }; let s = try { q[3] += 1; }; q[0] += 2; (r.is_err(), s.is_err(), q[0].a)", "(true, true, 2)");
    has("let f = |a, b| { let mut s = a; s += b; s }; f(v(1, 2), v(1, 2)).x", &["C024", "write it, as in |x: V|"]);
    is("let f = |a: V, b| { let mut s = a; s += b; s }; f(v(1, 2), v(1, 2)).x", "2.0");
    is("[v(1, 2), v(3, 4)].fold(v(0, 0), |sum, a| { let mut s = sum; s += a; s }).y", "6.0");
    // The parts of a place that are lent are no way around its new value.
    has("let mut a = v(1, 2); match &mut a { {x, ..} => { x += 1; a += v(1, 1); } }", &["C030", "x is a part of a that changes here"]);
    has("let a = v(1, 2); a += v(1, 1);", &["C030", "let mut a"]);
    has("let mut a = v(1, 2); a /= v(1, 1);", &["C023 10:22", "a /= b is a = a / b, and that gives Float here, which cannot go into V"]);
    has("let mut a = v(1, 2); a %= v(1, 1);", &["C023", "% does not work on V", "can only have + - * /"]);
    has("let mut a = 2.0; a *= v(1, 1);", &["C023 10:23 expected Float, found V"]);
    has("let mut a = v(1, 1); a *= a;", &["C023 10:27", "* on V is its V::mul, which takes k: Float, found V"]);
}

#[test]
fn what_does_not_fit_is_explained() {
    has("v(1, 2) * v(1, 2)", &["C023 10:11", "* on V is its V::mul, which takes k: Float, found V"]);
    has("v(1, 2) + 1", &["C023 10:11", "+ on V is its V::add, which takes o: V, found Int"]);
    has("v(1, 2) % 2", &["C023", "% does not work on V and Int: a type of the program can only have + - * / and the minus sign"]);
    has(
        "struct Q { a: Int }\nQ { a: 1 } + Q { a: 2 }",
        &["C023 11:1", "+ does not work on Q: for that write fn add(self, other: Q) -> Q in an impl Q"],
    );
    has("struct Q { a: Int }\nQ { a: 1 } * 2", &["fn mul(self, other: Int) -> Q in an impl Q"]);
    has("struct Q { a: Int }\n-Q { a: 1 }", &["C023 11:1", "- does not work on Q: for that write fn neg(self) -> Q in an impl Q"]);
    has("struct Q { a: Int }\nlet mut q = Q { a: 1 }; q += q;", &["+ does not work on Q", "fn add(self, other: Q) -> Q"]);
    has("struct Bag { all: [Int] }\nimpl Bag { fn add(&mut self, n: Int) { self.all.push(n); } }\nlet mut b = Bag { all: [] }; b.add(1); b + 2", &["+ does not work on Bag and Int: Bag::add changes a place, and an operator gives back a new value: call .add(...)"]);
    has(
        "struct Q { a: Int }\nimpl Q { fn sub(self) -> Q { self } }\nQ { a: 1 } - Q { a: 1 }",
        &["an operator has two sides, and Q::sub takes 1 parameters"],
    );
    has(
        "2.0 * v(1, 2)",
        &[
            "C023 10:1",
            "* does not work on Float and V: the type on the left decides, so write v(1, 2) * 2.0, which calls V::mul",
            "fix: v(1, 2) * 2.0",
        ],
    );
    let div = "struct Q { a: Int }\nimpl Q { fn sub(self, n: Int) -> Q { Q { a: self.a - n } } fn add(self, n: Int) -> Q { Q { a: self.a + n } } fn mul(self, n: Int) -> Q { Q { a: self.a * n } } }\nlet q = Q { a: 1 };\n";
    unrepaired(&format!("{div}5 - q"), "- does not work on Int and Q: the type on the left decides, and Q::sub is for Q on the left");
    unrepaired(&format!("{div}5 + q"), "Q::add is for Q on the left, as in q + 5");
    has("2.0 / v(1, 2)", &["/ does not work on Float and V"]);
    has("{x: 1.0, y: 1.0} + v(1, 2)", &["a record without a name has no functions, so write V in front of its {"]);
    has("\"a\" + v(1, 2)", &["+ does not work on Str and V", "f\"{a}{b}\""]);
    has("[v(1, 2)].sum()", &["V cannot be added up", ".fold(zero, |a, b| a + b)"]);
    has(
        "fn twice<T>(x: T) -> T { x + x }\ntwice(v(1, 2))",
        &["C023 11:1", "twice needs a number for T, because of `x + x` in line 10, and V is none"],
    );
    has("v(1, 2) < v(1, 2)", &["V has no order"]);
    has("const A: V = V { x: 1, y: 1 } + V { x: 1, y: 1 };\nA", &["C023", "a const is a literal"]);
    // Turned around, these give something else, so no repair is made.
    let path =
        "struct Path { at: Str }\nimpl Path { fn add(self, o: Str) -> Path { Path { at: self.at + o } } }\nlet p = Path { at: \"é\" };\n";
    unrepaired(
        &format!("{path}\"root/\" + p"),
        "+ does not work on Str and Path: the type on the left decides, and Path::add is for Path on the left",
    );
    unrepaired("struct Bag { all: [Int] }\nimpl Bag { fn add(self, o: [Int]) -> Bag { Bag { all: self.all + o } } }\nlet bag = Bag { all: [2] };\n[1] + bag", "Bag::add is for Bag on the left");
    let any = "struct Any { n: Int }\nimpl Any { fn add<T>(self, o: T) -> Any { self } fn mul<T>(self, o: T) -> Any { self } }\nlet any = Any { n: 1 };\n";
    unrepaired(&format!("{any}\"a\" + any"), "Any::add is for Any on the left");
    unrepaired(&format!("{any}[1] + any"), "Any::add is for Any on the left");
    unrepaired(&format!("{any}\"a\" * any"), "Any::mul is for Any on the left");
    repaired(&format!("{any}(2 * any).n"), "1");
    // The call would come first, and change what k is.
    unrepaired("fn next(k: &mut Float) -> V { k += 1; v(1, 2) }\nlet mut k = 2.0; k * next(&mut k)", "write next(&mut k) * k");
    repaired("(2 * v(1, 2)).y", "4.0");
    repaired("let k = 2.0; let a = v(1, 2); (k * a).y", "4.0");
}

#[test]
fn as_rust_writes_it() {
    let all = "use std::ops::{Add, Mul, Neg};
#[derive(Debug, Clone, Copy, PartialEq)]
struct W { x: f64 }
impl Add for W { type Output = W; fn add(self, other: W) -> W { W { x: self.x + other.x } } }
impl std::ops::Mul<f64> for W { type Output = Self; fn mul(self, k: f64) -> Self::Output { W { x: self.x * k } } }
impl Sub<W> for &W {\n    type Output = f64;\n    fn sub(self, rhs: W) -> Self::Output { self.x - rhs.x }\n}
impl Neg for W { fn neg(self) -> Self::Output { W { x: -self.x } } type Output = W; }
";
    is(&format!("{all}let a = W {{ x: 1 }}; ((a + a * 2.0).x, a - -a)"), "(3.0, 2.0)");
    has(
        "struct W { x: Int }\nimpl Add for W { fn add(self, o: W) -> W { o } }\nimpl W { fn add(self, o: Int) -> W { self } }",
        &["C011", "add"],
    );
    is("struct Add { x: Int }\nimpl Add { fn two(self) -> Int { self.x * 2 } }\nAdd { x: 2 }.two()", "4");
}

/// `a * b` gives an Int: that can come from Ints, or from the operator of a type of the program.
#[test]
fn an_operator_that_gives_an_int() {
    let own = "struct D { x: Int }\nimpl D { fn mul(self, o: D) -> Int { self.x * o.x } fn sub(self, o: D) -> Int { self.x - o.x } fn neg(self) -> Int { 0 - self.x } fn add(self, o: D) -> Str { \"é\" } }\nlet (d, e) = (D { x: 2 }, D { x: 3 });\n";
    let is = |source: &str, out: &str| assert_eq!(value(&format!("{own}{source}")), out, "{source}");
    // A pattern says early that the result is an Int, and the call says later what the sides are.
    is("let f = |a, b| { match a * b { 6 => 1, _ => 2 } }; f(d, e)", "1");
    is("let f = |a, b| { match a * b { 6 => 1, _ => 2 } }; f(2, 3)", "1");
    is("let f = |a, b| { let n: Int = a - b; n }; f(d, e)", "-1");
    is("let f = |a| { match -a { -2 => 1, _ => 2 } }; f(d)", "1");
    is("let f = |a, b| { match a + b { \"é\" => 1, _ => 2 } }; f(d, e)", "1");
    is("let f = |a, b| a * b; (f(d, e), f(e, e))", "(6, 9)");
    // The `if` asks what `a` is before the call says it.
    let (six, asks) = ("6 => 1, _ => 2", "let s = if true { a } else { b };");
    for (sum, arms, call, out) in [
        ("a * b", six, "f(d, e)", "1"),
        ("a * b", six, "f(2, 3)", "1"),
        ("a - b", "-1 => 1, _ => 2", "f(d, e)", "1"),
        ("-a", "-2 => 1, _ => 2", "f(d, e)", "1"),
        ("a + b", "\"é\" => 1, _ => 2", "f(d, e)", "1"),
        ("a + b", "\"éx\" => 1, _ => 2", "f(\"é\", \"x\")", "1"),
    ] {
        is(&format!("let f = |a, b| {{ let r = match {sum} {{ {arms} }}; {asks} r }}; {call}"), out);
    }
    // A side that is known to be an Int on the left is enough, and one on the right is not.
    is("let mut n = 0; for i in [] { match 7 - i { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; n += 1; } n", "0");
    let k = "struct K { x: Int }\nimpl K { fn mul(self, k: Int) -> Int { self.x * k } }\n";
    is(&format!("{k}let f = |a| {{ match a * 3 {{ 12 => 1, _ => 2 }} }}; f(K {{ x: 4 }})"), "1");
    is(&format!("{k}let f = |a, b| {{ let r = match a * 3 {{ 12 => 1, _ => 2 }}; {asks} r }}; f(K {{ x: 4 }}, K {{ x: 5 }})"), "1");
    // When nothing else says it, they are Ints.
    for rest in ["i - j", "i * j", "-i", "i - 1", "(i - j) * i"] {
        is(&format!("let mut n = 0; for i in [] {{ for j in [] {{ match {rest} {{ 0 => {{ }}, _ => {{ }} }} n += 1; }} }} n"), "0");
    }
    is("let mut n = 0; for a in [] { for b in [] { match a + b { \"x\" => { }, _ => { } } n += 1; } } n", "0");
    // With a type parameter as its result
    let t = "struct T1 { x: Int }\nimpl T1 { fn div<T>(self, o: T) -> T { o } }\n";
    is(&format!("{t}let f = |a, b| {{ match a / b {{ 5 => 1, _ => 2 }} }}; f(T1 {{ x: 1 }}, 5)"), "1");
}
