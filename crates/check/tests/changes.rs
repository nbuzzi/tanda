//! `&mut`: functions that change a place of their caller.
mod common;
use common::{error, errors, fixed, value};

const TYPES: &str = "struct At { x: Int, y: Int }
struct Player { life: Int, at: At, speed: At, bag: [Str] }
impl At { fn move_by(&mut self, by: &mut At) { self.x += by.x; by.x = 0; } }
impl Player {
  fn new() -> Self { Self { life: 10, at: {x: 0, y: 0}, speed: {x: 1, y: 2}, bag: [] } }
  fn hit(&mut self, n: Int) -> Int { self.life -= n; self.life }
  fn step(&mut self) { self.at.move_by(&mut self.speed); }
  fn alive(self) -> Bool { self.life > 0 }
}
fn heal(p: &mut Player, n: Int) { p.life += n; }
fn push(xs: &mut [Int], n: Int) { xs.push(n); }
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

/// What the repairs make of it, which is accepted
#[track_caller]
fn repair(source: &str, out: &str) {
    let now = fixed(&format!("{TYPES}{source}"));
    assert_eq!(now.strip_prefix(TYPES).unwrap(), out);
    value(&now);
}

#[test]
fn the_place_has_the_new_value() {
    is("let mut p = Player::new(); let a = p.hit(3); p.step(); heal(&mut p, 1); (a, p.life, p.at.x, p.speed.x)", "(7, 8, 1, 0)");
    is("let mut p = Player::new(); let q = p; p.hit(1); Player::hit(&mut p, 1); p.heal(5); (q.life, p.life)", "(10, 13)");
    is("let mut ps = [Player::new()]; ps[0].hit(1); ps[-1].hit(ps[0].life); ps[0].life", "0");
    is("let mut m = {\"a\": [1]}; push(&mut m[\"a\"], 2); m[\"a\"].push(3); m", "{\"a\": [1, 2, 3]}");
    // What is not known at the call is found out from the parameter.
    is("let mut xs = []; push(&mut xs, 2); xs", "[2]");
    // Its own function before the dot, although a builtin has the name
    is("impl At { fn push(&mut self, n: Int) { self.y += n; } }\nlet mut a = At { x: 0, y: 0 }; a.push(4); a.y", "4");
}

#[test]
fn a_parameter_with_mut_is_a_copy() {
    is("fn f(mut n: Int) -> Int { n += 1; n }\nlet n = 1; (f(n), n)", "(2, 1)");
    is("impl At { fn right(mut self) -> Self { self.x += 1; self } }\nlet a = At { x: 0, y: 0 }; (a.right().right().x, a.x)", "(2, 0)");
    // The contract sees what came.
    is("fn f(mut n: Int) -> Int requires n == 1 ensures result == n + 1 { n += 1; n }\nf(1)", "2");
}

#[test]
fn the_new_and_the_old_value_in_contracts() {
    let f = "fn down(n: &mut Int) requires n > 0 ensures n >= 5 { n -= 1; }\n";
    is(&format!("{f}let mut n = 6; down(&mut n); n"), "5");
    assert!(value(&format!("{f}let mut n = 5; down(&mut n); n")).starts_with("R"));
    assert!(value(&format!("{f}let mut n = 0; down(&mut n); n")).starts_with("R"));
    has("fn f(p: &mut Player) requires p.hit(1) > 0 { }", &["C030", "contract"]);
    has("fn f(p: &mut Player) ensures { p.life = 1; true } { }", &["C030", "contract"]);
}

#[test]
fn what_is_no_place() {
    has("let p = Player::new(); p.hit(1);", &["C030", "write let mut p", "fix: mut "]);
    has("let p = Player::new(); heal(&mut p, 1);", &["C030", "write let mut p", "fix: mut "]);
    has("Player::new().hit(1)", &["C030", "hit changes its self, and this is only a value", "let mut"]);
    has("heal(&mut Player::new(), 1)", &["C030", "heal changes its p, and this is only a value"]);
    has("let mut p = Player::new(); heal(p, 1);", &["C030", "heal changes its p: write &mut p", "fix: &mut "]);
    has("fn f(p: Player) { p.hit(1); }", &["C030", "p is a parameter", "&mut Player", "fix: &mut "]);
    has("fn f(p: Player) -> Player { p.hit(1); p }", &["C030", "p is a parameter", "fix: mut "]);
    has("impl Player { fn g(self) { self.life = 1; } }", &["C030", "self cannot change: write &mut self", "fix: &mut "]);
    has("impl Player { fn g(&self) { self.hit(1); } }", &["C030", "self cannot change: write &mut self", "fix: mut "]);
    has("let mut p = Player::new(); [1].each(|n| p.hit(n));", &["C031", "p was captured"]);
    has("for p in [Player::new()] { p.hit(1); }", &["C030", "p is a copy of the item"]);
    has("let mut n = 1; fn f(x: &mut Float) { x += 1.5; }\nf(&mut n);", &["C023", "f changes its x", "Float", "Int"]);
    // A record without a name fits when its fields have the same order. Otherwise it would have to be converted, and back.
    let two = "struct L { a: Int, b: Int }\nfn f(l: &mut L) { l.b = 5; }\n";
    is(&format!("{two}let mut r = {{a: 1, b: 2}}; f(&mut r); r.b"), "5");
    has(&format!("{two}let mut r = {{b: 1, a: 2}}; f(&mut r); r.b"), &["C023", "f changes its l", "L"]);
    repair("let p = Player::new(); heal(p, 1); p.life", "let mut p = Player::new(); heal(&mut p, 1); p.life");
    repair(
        "fn f(p: Player) { p.hit(1); }\nlet mut p = Player::new(); f(p); p.life",
        "fn f(p: &mut Player) { p.hit(1); }\nlet mut p = Player::new(); f(&mut p); p.life",
    );
    repair("fn f(n: Int) -> Int { n += 1; n }\nf(1)", "fn f(mut n: Int) -> Int { n += 1; n }\nf(1)");
    repair(
        "impl At { fn g(self) { self.x = 1; } }\nlet mut a = At { x: 0, y: 0 }; a.g(); a.x",
        "impl At { fn g(&mut self) { self.x = 1; } }\nlet mut a = At { x: 0, y: 0 }; a.g(); a.x",
    );
}

#[test]
fn a_function_that_changes_is_no_value() {
    has("[Player::new()].map(Player::hit)", &["C030", "Player::hit changes its self"]);
    has("let f = heal;", &["C030", "heal changes its p"]);
    has("let f = push;", &["C030", "push changes its xs"]);
}

#[test]
fn two_places_in_one_call() {
    let f = "fn swap(a: &mut Int, b: &mut Int) { let t = a; a = b; b = t; }\n";
    is(&format!("{f}let mut a = At {{ x: 1, y: 2 }}; swap(&mut a.x, &mut a.y); (a.x, a.y)"), "(2, 1)");
    is(&format!("{f}let mut a = [At {{ x: 1, y: 2 }}]; swap(&mut a[0].x, &mut a[0].y); (a[0].x, a[0].y)"), "(2, 1)");
    is(&format!("{f}let (mut a, mut b) = (1, 2); swap(&mut a, &mut b); (a, b)"), "(2, 1)");
    has(&format!("{f}let mut xs = [1, 2]; swap(&mut xs[0], &mut xs[1]);"), &["C030", "twice", "xs"]);
    has(&format!("{f}let mut a = 1; swap(&mut a, &mut a);"), &["C030", "twice"]);
    has("fn f(a: &mut At, x: &mut Int) { }\nlet mut a = At { x: 1, y: 2 }; f(&mut a, &mut a.x);", &["C030", "twice"]);
    // Reading it in another argument comes before.
    is("let mut p = Player::new(); p.hit(p.life - 1)", "1");
}

#[test]
fn a_variable_that_is_a_copy_of_a_place() {
    has("let mut ps = [Player::new()]; let mut e = &mut ps[0]; e.life -= 3;", &["C030", "e is a copy of ps[0]", "fix: ps[0]"]);
    has("let mut ps = [Player::new()]; let e = &mut ps[0]; e.hit(3);", &["C030", "e is a copy of ps[0]", "fix: ps[0]"]);
    has("let mut p = Player::new(); let e = &mut p; heal(e, 3);", &["C030", "e is a copy of p"]);
    repair(
        "let mut ps = [Player::new()]; let e = &mut ps[0]; e.life -= 3; ps[0].life",
        "let mut ps = [Player::new()]; let e = &mut ps[0]; ps[0].life -= 3; ps[0].life",
    );
    // Without a change, and for a new value, the mark says nothing.
    is("let ps = [Player::new()]; let e = &mut ps[0]; e.life", "10");
    is("let mut v = &mut Vec::new(); v.push(1); v", "[1]");
}

#[test]
fn each_mistake_is_said_once() {
    let source = format!("{TYPES}let p = Player::new(); p.hit(1); p.hit(2); heal(&mut p, 3);");
    assert_eq!(errors(&source).len(), 1, "{:?}", errors(&source));
}

#[test]
fn names_that_are_no_variables() {
    // The parameter of a lambda
    repair("[Player::new()].map(|p| { p.hit(1); p.life })", "[Player::new()].map(|p| { let mut p = p; p.hit(1); p.life })");
    repair(
        "[Player::new()].par_map(|p| {\n  p.hit(1);\n  p.life\n})",
        "[Player::new()].par_map(|p| { let mut p = p;\n  p.hit(1);\n  p.life\n})",
    );
    has(
        "[1].map(|n| { n += 1; n })",
        &["C030", "n is a parameter of a lambda", "write let mut n = n; before this", "fix:  let mut n = n;"],
    );
    let e = error(&format!("{TYPES}[Player::new()].map(|p| p.hit(1))"));
    assert!(e.contains("let mut p = p;") && !e.contains("fix"), "{e}");
    // Nobody would see the change of the copy, so there is no repair.
    let e = error(&format!("{TYPES}[Player::new()].each(|p| {{ p.hit(1); }});"));
    assert!(e.contains("p is a parameter of a lambda") && !e.contains("fix"), "{e}");
    repair("[(1, 2)].map(|(a, b)| { a += b; a })", "[(1, 2)].map(|(a, b)| { let mut a = a; a += b; a })");
    // The name of a pattern
    repair("match Some(1) { Some(n) => { n += 1; n } None => 0 }", "match Some(1) { Some(n) => { let mut n = n; n += 1; n } None => 0 }");
    repair("if let Some(n) = Some(1) { n += 1; n } else { 0 }", "if let Some(n) = Some(1) { let mut n = n; n += 1; n } else { 0 }");
    has("match Some(1) { Some(n) => n += 1, None => {} }", &["C030", "n is from a pattern", "let mut n = n;"]);
    // One name of several in a let
    has("let (a, b) = (1, 2); b += a;", &["C030", "b cannot change: write mut b in its let", "fix: mut "]);
    repair("let (a, b) = (1, 2); b += a; b", "let (a, mut b) = (1, 2); b += a; b");
    repair("let {x, y} = At { x: 1, y: 2 }; y += x; y", "let {x, mut y} = At { x: 1, y: 2 }; y += x; y");
}
