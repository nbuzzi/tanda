//! Methods and interfaces: what is accepted has to be sound and to run, and what is refused says what to write.
mod common;
use common::{error, errors, fixed, ok, value};

const STORES: &str = "\
interface Reader<T> { fn all(self) -> [T]; fn first(self) -> Option<T> { self.all().first() } }
interface Store<T>: Reader<T> { fn save(mut self, item: T) -> Int; fn name(self) -> Str { \"a store\" } }
struct Shelf<T>: Store<T> {
  items: [T]
  fn all(self) -> [T] { self.items }
  fn save(mut self, item: T) -> Int { self.items.push(item); self.items.len() }
}
struct Words: Store<Str> {
  text: Str
  fn all(self) -> [Str] { self.text.words() }
  fn save(mut self, item: Str) -> Int { self.text += \" \" + item; self.text.len() }
  fn name(self) -> Str { \"words\" }
}
";

#[track_caller]
fn stores(source: &str, want: &str) {
    assert_eq!(value(&format!("{STORES}{source}")), want, "{source}");
}

#[track_caller]
fn is(source: &str, want: &str) {
    assert_eq!(value(source), want, "{source}");
}

#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let e = error(source);
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

#[test]
fn methods_of_a_type() {
    is("struct A { x: Int fn double(self) -> Int { self.x * 2 } } A { x: 4 }.double()", "8");
    is("struct A { x: Int, fn new(x: Int = 3) -> A { A { x } } } A::new().x + A::new(1).x", "4");
    is("struct A { x: Int fn new() -> Self { Self { x: 1 } } fn next(self) -> Self { Self { x: self.x + 1 } } } A::new().next().x", "2");
    // Two types may have the same name for a method, and a function of the program may have it too.
    is("struct A { x: Int fn f(self) -> Int { 1 } } struct B { x: Int fn f(self) -> Int { 2 } } fn f(x: Int) -> Int { 3 } A { x: 0 }.f() * 100 + B { x: 0 }.f() * 10 + 7.f()", "123");
    // The own method comes before the builtin with its name.
    is("struct A { xs: [Int] fn len(self) -> Int { self.xs.len() } fn get(self, i: Int) -> Int { self.xs[i] } } let a = A { xs: [5, 6] }; a.len() + a.get(1)", "8");
    is("enum E { A(Int), B fn n(self) -> Int { match self { Self::A(n) => n, Self::B => 0 } } } E::A(5).n() + E::B.n()", "5");
    is(
        "struct P<T> { a: T fn both<U>(self, b: U) -> (T, U) { (self.a, b) } } P { a: 1 }.both(\"x\").1 + str(P { a: 2 }.both::<Int>(3).1)",
        "\"x3\"",
    );
    is("struct P<T> { a: T fn map<U>(self, f: fn(T) -> U) -> P<U> { P { a: f(self.a) } } } P { a: 2 }.map(|n| n * 1.5).a", "3.0");
    // `impl`, as in Rust
    is("struct A { x: Int }\nimpl A { fn f(&self) -> Int { self.x } fn set(&mut self, x: Int) { self.x = x; } }\nlet mut a = A { x: 1 }; a.set(5); a.f()", "5");
    is("struct P<T> { a: T }\nimpl<T> P<T> { fn get(self) -> T { self.a } }\nP { a: 1 }.get()", "1");
    // As a value
    is("struct A { x: Int fn f(self) -> Int { self.x } fn of(x: Int) -> A { A { x } } } [1, 2].map(A::of).map(A::f).sum()", "3");
    // Where the type is known only later
    is("struct A { x: Int fn f(self) -> Int { self.x } } let f = |a| a.f(); f(A { x: 9 })", "9");
    is("struct A { x: Int fn f(self, n: Int) -> Int requires n > 0 ensures result > self.x { self.x + n } } A { x: 9 }.f(1)", "10");
}

#[test]
fn a_method_changes_its_variable() {
    let c = "struct C { n: Int, log: [Str]\n fn add(mut self, by: Int = 1) -> Int { self.n += by; self.log.push(str(by)); self.n }\n fn twice(mut self) { self.add(); self.add(); }\n fn read(mut self, text: Str) -> Result<Int, Str> { self.n += 1; if text == \"\" { return Err(\"empty\"); } let n = parsed(text)?; self.n += n; Ok(self.n) }\n fn opt(mut self, x: Option<Int>) -> Option<Int> { self.n += 1; let x = x?; self.n += x; Some(self.n) } }\nfn parsed(t: Str) -> Result<Int, Str> { try { t.int() } }\nlet mut c = C { n: 0, log: [] };\n";
    is(&format!("{c}c.add() + c.add(5) + c.n"), "13");
    is(&format!("{c}c.twice(); (c.n, c.log.len())"), "(2, 2)");
    // Leaving early keeps what was changed until then.
    is(&format!("{c}(c.read(\"\").is_err(), c.n, c.read(\"4\"), c.n, c.read(\"x\").is_err(), c.n)"), "(true, 1, Ok(6), 6, true, 7)");
    is(&format!("{c}(c.opt(None), c.opt(Some(3)), c.n)"), "(None, Some(5), 5)");
    // An error takes the change back: the variable is set at the end.
    is(&format!("{c}let r = try {{ c.add(\"x\".int()) }}; (r.is_err(), c.n)"), "(true, 0)");
    // Places inside of others, and their steps are taken once
    is(
        &format!("{c}let mut cs = [c, c]; let mut i = 0; fn next(i: Int) -> Int {{ i + 1 }} cs[next(i)].add(3); (cs[0].n, cs[1].n, c.n)"),
        "(0, 3, 0)",
    );
    is(&format!("{c}let mut m = {{\"a\": (c, 1)}}; m[\"a\"].0.add(3); m[\"a\"].0.n"), "3");
    // The arguments see the variable as it was.
    is(&format!("{c}c.add(4); c.add(c.n); c.n"), "8");
    is(&format!("{c}for i in 1..=3 {{ c.add(i); }} c.n"), "6");
    is("struct A { n: Int fn up(mut self) -> Int requires self.n < 5 ensures self.n > 0 && result == self.n { self.n += 1; self.n } } let mut a = A { n: 0 }; a.up() + a.up()", "3");
    is("struct A { n: Int fn up(mut self) ensures [1, 2].any(|x| x == self.n) { self.n += 1; } } let mut a = A { n: 0 }; a.up(); a.n", "1");
    has(
        "struct A { n: Int fn up(mut self) { self.n += 1; } }\nlet a = A { n: 0 };\na.up();",
        &["C030", "a cannot change: write let mut a"],
    );
    has("struct A { n: Int fn up(mut self) { self.n += 1; } }\nA { n: 0 }.up();", &["C030", "put it in a let mut first"]);
    has("struct A { n: Int fn up(self) { self.n += 1; } }", &["C030", "write mut self"]);
    let up = "struct A { n: Int fn up(self) { self.n += 1; } }";
    assert_eq!(fixed(up), up.replace("(self)", "(mut self)"));
    has("struct A { n: Int fn up(mut self) { self.n += 1; } }\nlet mut a = A { n: 0 };\nlet f = |x: Int| { a.up(); x };", &["C031"]);
}

#[test]
fn interfaces_as_bounds() {
    stores("fn both<T, S: Reader<T>>(s: S) -> ([T], Option<T>) { (s.all(), s.first()) } both(Shelf { items: [1, 2] }).0.len() + both(Words { text: \"a b c\" }).0.len()", "5");
    stores("fn put<T, S: Store<T>>(s: S, x: T) -> S { let mut s = s; s.save(x); s } put(Shelf { items: [1] }, 2).items.sum()", "3");
    stores(
        "fn says<S: Store<Str>>(s: S) -> Str { s.name() } says(Words { text: \"\" }) + says(Shelf { items: [\"\"] })",
        "\"wordsa store\"",
    );
    // A value of the interface has it too.
    stores("fn n<S: Reader<Str>>(s: S) -> Int { s.all().len() } let s: Store<Str> = Words { text: \"a b\" }; n(s)", "2");
    // A type that has one inside
    stores("struct Loud<S: Store<Str>>: Reader<Str> { inner: S fn all(self) -> [Str] { self.inner.all().map(|s| s.upper()) } } Loud { inner: Words { text: \"a b\" } }.first()", "Some(\"A\")");
    has(&format!("{STORES}fn f<S: Store<Str>>(s: S) -> Int {{ 1 }}\nf(5)"), &["C023", "Int is no Store<Str>, which f asks of S"]);
    has(&format!("{STORES}fn f<S: Store<Str>>(s: S) -> Int {{ 1 }}\nf(Shelf {{ items: [1] }})"), &["C023", "Shelf<Int> is no Store<Str>"]);
    has(
        "interface A { fn f(self) -> Int; }\nstruct B { x: Int }\nfn g<T: A>(t: T) -> Int { t.f() }\ng(B { x: 1 })",
        &["C023", "B is no A", "write struct B: A"],
    );
    has("interface A { fn f(self) -> Int; }\nfn g<T>(t: T) -> Int { t.f() }", &["C021", "T has no method \"f\""]);
    has("interface A { fn f(self) -> Int; }\nfn g<T: B>(t: T) -> Int { 1 }", &["C010", "no bound \"B\""]);
    has("interface A<T> { fn f(self) -> T; }\nfn g<T: A>(t: T) -> Int { 1 }", &["C022", "A takes 1 type, found 0"]);
}

#[test]
fn interfaces_as_types() {
    stores("let ss: [Store<Str>] = [Shelf { items: [\"x\"] }, Words { text: \"a b\" }]; ss.map(|s| s.all().len()).sum()", "3");
    stores(
        "let mut s: Store<Str> = Words { text: \"a\" }; s.save(\"b\"); (s.all().len(), s.name(), s.first())",
        "(2, \"words\", Some(\"a\"))",
    );
    stores("let mut ss: [Store<Str>] = [Shelf { items: [] }, Words { text: \"\" }]; for i in 0..2 { ss[i].save(\"q\"); } ss.map(|s| s.first().or(\"-\"))", "[\"q\", \"q\"]");
    stores("struct App { store: Store<Str> fn put(mut self, x: Str) -> Int { self.store.save(x) } } let mut a = App { store: Words { text: \"a\" } }; a.put(\"bc\")", "4");
    // One interface as a wider one
    stores("let s: Store<Str> = Words { text: \"a b\" }; let r: Reader<Str> = s; r.all().len()", "2");
    stores("fn f(r: Reader<Int>) -> Int { r.all().sum() } f(Shelf { items: [1, 2] })", "3");
    // A type parameter becomes the interface.
    stores("fn f<S: Store<Str>>(s: S) -> Reader<Str> { s } let s: Store<Str> = Words { text: \"a b\" }; f(Shelf { items: [\"z\"] }).all().len() + f(s).all().len() + f(Words { text: \"\" }).all().len()", "3");
    // Which type it is
    stores("let s: Store<Str> = Words { text: \"a b\" }; match s { Words(w) => w.text, Shelf(_) => \"\" }", "\"a b\"");
    // As text and as JSON it is the value.
    stores(
        "let s: Store<Str> = Words { text: \"a b\" }; str(s) + str(Some(s)) + [s].to_json()",
        "\"{\\\"text\\\":\\\"a b\\\"}{\\\"text\\\":\\\"a b\\\"}[{\\\"text\\\":\\\"a b\\\"}]\"",
    );
    stores("let s: Store<Str> = Words { text: \"a\" }; let j: Json = s; j.text.str()", "\"a\"");
    stores("let a: Store<Str> = Words { text: \"a\" }; let b: Store<Str> = Shelf { items: [\"a\"] }; (a == a, a == b)", "(true, false)");
    has(&format!("{STORES}let s: Store<Int> = Words {{ text: \"\" }};"), &["C023", "expected Store<Int>, found Words"]);
    has(&format!("{STORES}\"{{}}\".json::<Store<Int>>()"), &["C023", "cannot be read from text"]);
    has(
        "interface A { fn f(self) -> Int; }\nstruct B<T>: A { x: T fn f(self) -> Int { 1 } }\nlet a: A = B { x: 1 };",
        &["C023", "B<Int> can be the type parameter of a function, and not a value of the type A"],
    );
    has(
        "interface A { fn f(self) -> Int; }\nstruct B: A { inner: A fn f(self) -> Int { 1 } }\nlet a: [A] = [];",
        &["C023", "cannot keep a A inside", "struct Logged<S: A>"],
    );
    ok("interface Alone { fn f(self) -> Int; }\nfn g(a: Alone) -> Int { a.f() }\n1");
}

#[test]
fn what_interfaces_ask_for() {
    let a = "interface A { fn f(self, n: Int) -> Int; fn g(mut self); }\n";
    has(
        &format!("{a}struct B: A {{ x: Int }}"),
        &["C023", "B has to have fn f(self, n: Int) -> Int and fn g(mut self), because A asks for it"],
    );
    has(
        &format!("{a}struct B: A {{ x: Int fn f(self, n: Str) -> Int {{ 1 }} fn g(mut self) {{ }} }}"),
        &["C023", "A asks for fn f(self, n: Int) -> Int, and this is fn f(self, n: Str) -> Int"],
    );
    has(
        &format!("{a}struct B: A {{ x: Int fn f(self, n: Int) -> Int {{ 1 }} fn g(self) {{ }} }}"),
        &["C023", "A asks for fn g(mut self), and this is fn g(self)"],
    );
    ok(&format!("{a}struct B: A {{ x: Int fn f(self, other: Int) -> Int {{ 1 }} fn g(mut self) {{ }} }}\n1"));
    ok(&format!("{a}struct B {{ x: Int }}\nimpl A for B {{ fn f(self, n: Int) -> Int {{ 1 }} fn g(mut self) {{ }} }}\nlet b: A = B {{ x: 1 }}; b.f(1)"));
    has("struct B: C { x: Int }", &["C010", "no interface \"C\""]);
    has("struct C { x: Int } struct B: C { x: Int }", &["C023", "C is a type and not an interface"]);
    has("interface A: B { fn f(self); } interface B: A { fn g(self); }", &["C023", "stands for itself"]);
    has("interface A { fn f() -> Int; }", &["C023", "begins with self"]);
    has("struct B { x: Int fn x(self) -> Int { 1 } }", &["C011", "x is a field of B already"]);
    has("struct B { x: Int fn y(self) -> Int { 1 } fn y(self) -> Int { 1 } }", &["C011", "y is defined twice in B"]);
    has("impl B { fn y(self) -> Int { 1 } }", &["C010", "no struct or enum \"B\""]);
    has("struct B { x: Int fn y(self, n: Int) -> Int { n } }\nB { x: 1 }.y()", &["C022", "B::y takes 1 argument (n: Int), found 0"]);
    has("struct B { x: Int fn y() -> Int { 1 } }\nB { x: 1 }.y()", &["C021", "B::y has no self"]);
    has("struct B { x: Int fn y(mut self) { } }\nlet b = B { x: 1 };\nB::y(b)", &["C030", "x.y(...)"]);
    has("struct B { x: Int fn yes(self) -> Int { 1 } }\nB { x: 1 }.yse()", &["C021", "did you mean \"yes\""]);
    assert_eq!(errors("struct B { x: Int fn y(self) -> Int { self.z } }\nB { x: 1 }.y() + \"\"").len(), 2);
}

#[test]
fn effects_go_through_interfaces() {
    let a = "interface A { fn f(self) -> Str; }\nstruct B: A { x: Str fn f(self) -> Str { write(\"a\", self.x); \"\" } }\nstruct C: A { x: Str fn f(self) -> Str { self.x } }\n";
    has(&format!("{a}let c: A = C {{ x: \"\" }};\nc.f()"), &["C060", "write"]);
    ok(&format!("{a}C {{ x: \"\" }}.f()"));
    ok(&format!("needs write\n{a}let c: A = C {{ x: \"\" }};\nc.f()"));
}

#[test]
fn two_types_with_one_name() {
    let source = "interface R<T> { fn all(self) -> [T]; fn first(self) -> Option<T> { self.all().get(0) } }\nstruct R<T>: R<T> { xs: [T] fn all(self) -> [T] { self.xs } }\nfn f(r: R<Int>) -> Option<Int> { r.first() }";
    assert_eq!((errors(source)[0].code, errors(source)[0].msg.as_str()), ("C011", "R is defined twice, first in line 1"));
}
