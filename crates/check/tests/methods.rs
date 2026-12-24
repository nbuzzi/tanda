//! `impl`: functions that belong to a type.
mod common;
use common::{error, errors, fixed, gives, value};

const TYPES: &str = "struct Player { life: Int, name: Str }
struct Enemy { life: Int }
enum Shape { Dot, Circle(Float) }
impl Player {
  fn new(name: Str) -> Self { Self { life: 10, name } }
  fn alive(self) -> Bool { self.life > 0 }
  fn life(&self) -> Int { self.life * 100 }
  fn plus(self, n: Int) -> Player { Self { life: self.life + n, ..self } }
}
impl Enemy {
  fn alive(self) -> Bool { self.life > 5 }
}
impl Shape {
  fn unit() -> Self { Self::Circle(1.0) }
  fn area(self) -> Float { match self { Self::Dot => 0, Shape::Circle(r) => r * r * 3 } }
}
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

#[test]
fn two_types_have_a_method_of_one_name() {
    is("let p = Player::new(\"a\"); let e = Enemy { life: 5 }; (p.alive(), e.alive())", "(true, false)");
    is("Player::new(\"a\").plus(1).plus(2).life", "13");
    is("let p = Player::new(\"a\"); (p.life, p.life())", "(10, 1000)");
    is("Shape::unit().area() + Shape::Dot.area() + Shape::Circle(2).area()", "15.0");
    // The type is found out later than the call.
    is("let f = |p, n: Int| p.plus(n).life; f(Player::new(\"a\"), 1)", "11");
    is("let alive = |x| x.alive(); alive(Enemy { life: 9 })", "true");
}

#[test]
fn a_method_by_the_name_of_its_type() {
    is("Player::alive(Player::new(\"a\"))", "true");
    is("[Player::new(\"a\"), Player { life: 0, name: \"b\" }].filter(Player::alive).len()", "1");
    is("[\"a\", \"b\"].map(Player::new).map(|p| p.name)", "[\"a\", \"b\"]");
    is("[Shape::unit()].map(Shape::area)", "[3.0]");
    is("let f = Player::plus; f(Player::new(\"a\"), 5).life", "15");
    assert_eq!(gives(&format!("{TYPES}Player::plus")), "fn(Player, Int) -> Player");
}

#[test]
fn what_a_method_hides() {
    // A function of the same name goes on being one.
    let own = "struct A { x: Int }\nfn show(a: A) -> Int { 1 }\nimpl A { fn show(self) -> Int { 2 } fn to_json(self) -> Str { \"j\" } fn clone(self) -> Int { 3 } fn to_string(self) -> Str { \"s\" } fn into(self) -> Int { 4 } }\nlet a = A { x: 0 };\n";
    for (source, out) in [
        ("(show(a), a.show())", "(1, 2)"),
        ("(a.to_json(), to_json(a))", r#"("j", "{\"x\":0}")"#),
        ("(a.clone(), [1].clone())", "(3, [1])"),
        // One's own to_string and into are for this type only.
        ("(a.to_string(), 5.to_string(), a.into(), \"x\".into())", r#"("s", "5", 4, "x")"#),
        ("let f = |x| x.to_string(); f(7)", r#""7""#),
        ("[a].to_json()", r#""[{\"x\":0}]""#),
    ] {
        assert_eq!(value(&format!("{own}{source}")), out, "{source}");
    }
}

#[test]
fn contracts_effects_and_calls_of_each_other() {
    let t = "struct A { x: Int }\nimpl A {\n fn even(self) -> Bool { if self.x == 0 { true } else { A { x: self.x - 1 }.odd() } }\n fn odd(self) -> Bool { if self.x == 0 { false } else { A { x: self.x - 1 }.even() } }\n fn half(self) -> Int requires self.even() ensures result * 2 == self.x { self.x / 2 }\n fn save(self) { write(\"a\", \"b\"); }\n}\n";
    assert_eq!(value(&format!("{t}A {{ x: 8 }}.half()")), "4");
    assert!(value(&format!("{t}A {{ x: 7 }}.half()")).starts_with("R"), "a contract that does not hold");
    assert!(error(&format!("{t}A {{ x: 7 }}.save()")).starts_with("C060"));
    assert!(error(&format!("{t}fn f(a: A) requires a.save() == () {{ }}\nf(A {{ x: 1 }})")).starts_with("C061"));
}

#[test]
fn methods_that_are_not_there() {
    has("Player::new(\"a\").aliev()", &["C021", "Player has no method \"aliev\"", "fix: alive"]);
    has("Player::nwe(\"a\")", &["C010", "Player has no function \"nwe\"", "fix: new"]);
    has("Shape::Dott", &["C010", "Shape has no case \"Dott\"", "fix: Dot"]);
    has("Player::new(\"a\").new(\"b\")", &["C021", "new has no self", "Player::new"]);
    has("let p = Player::new(\"a\"); alive(p)", &["C010", "alive is a method", "fix: p.alive()"]);
    has("new(\"a\")", &["C010", "write Player::new(\"a\")", "fix: Player::new"]);
    has("Player::new(\"a\").alive", &["C020", "it is a method: write alive()", "fix: alive()"]);
    has("{life: 1, name: \"a\"}.alive()", &["C021", "{life: Int, name: Str} has no method \"alive\"", "one of Player", "let x: Player ="]);
    has("5.alive()", &["C021", "Int has no method \"alive\"", "it is one of Player and Enemy"]);
    has("Some(Player::new(\"a\")).alive()", &["C021", "take the Player out first with ?"]);
    has("Player::new(\"a\").plus()", &["C022", "plus takes 1 argument (n: Int), found 0"]);
    has("Player::plus(Player::new(\"a\"))", &["C022", "Player::plus takes 2 arguments (self: Player, n: Int), found 1"]);
    has("Player::new(\"a\").plus(\"x\")", &["C023", "expected Int, found Str"]);
    assert_eq!(
        fixed("struct A { }\nimpl A { fn new() -> A { A { } } fn f(self) -> Int { 1 } }\nf(A::new())"),
        "struct A { }\nimpl A { fn new() -> A { A { } } fn f(self) -> Int { 1 } }\nA::new().f()"
    );
}

#[test]
fn an_impl_that_cannot_be() {
    let has = |source: &str, parts: &[&str]| {
        let e = error(source);
        for part in parts {
            assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
        }
    };
    has("struct A { }\nimpl A { fn f(self) { } }\nimpl A { fn f(self) { } }", &["C011", "A::f is defined twice", "line 2"]);
    has("enum A { X }\nimpl A { fn X() -> Int { 1 } }", &["C011", "A::X is defined twice"]);
    has("struct Row { }\nimpl Rwo { fn f(self) { } fn g(self) { } }", &["C010", "no type \"Rwo\"", "fix: Row"]);
    has("impl Nope { }", &["C010", "no type \"Nope\""]);
    has("impl Str { fn shout(self) -> Str { self.upper() } }", &["C023", "Str is a type of the language", "called as x.f()"]);
    has("impl File { fn f(self) { } }", &["C023", "File is a type of the language"]);
    has("impl Option { }", &["C023", "Option is a type of the language"]);
    has("struct A { }\nimpl A { fn f(self: Int) { } }", &["C023", "self is always the type of its impl"]);
    has("struct A { x: Int }\nimpl A { fn f(self) { self.x = 1; } }\nA { x: 1 }.f()", &["C030", "self"]);
    has("struct A { x: Int }\nimpl A { fn f() -> Int { self.x } }\nA::f()", &["C010", "no name \"self\"", "fn f(self)"]);
    has("fn f() -> Self { 1 }", &["C010", "Self"]);
    // Nothing waits for ever for the type of q.
    has("struct P { }\nimpl Q { fn big(self) -> Bool { true } }\nlet f = |q| q.big(); 1", &["C010", "no type \"Q\""]);
    // A method is not seen as a function, and a mistake in it is said once.
    assert_eq!(errors("struct A { }\nimpl A { fn f(self) -> Int { \"x\" } fn g(self) -> Int { f() } }").len(), 2);
}
