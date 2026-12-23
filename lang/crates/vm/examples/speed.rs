//! Measures the machine: `cargo run --release -p al-vm --example speed`. `examples/speed.py` does the same work in Python.
#[path = "../tests/common/mod.rs"]
mod common;
use al_core::hir::{Part, Pat, Program};
use al_core::Value;
use common::*;
use std::time::Instant;

fn main() {
    let fib = func(
        "fib",
        1,
        1,
        iff(
            bin(Lt, i(0), int(2)),
            i(0),
            bin(Add, call(0, vec![bin(Sub, i(0), int(1))], Int), call(0, vec![bin(Sub, i(0), int(2))], Int)),
        ),
    );
    measure("fib(30)", &program(vec![fib], 0, vec![call(0, vec![int(30)], Int)]));

    let sum = vec![set(0, int(0)), each(Pat::Bind(1), range(int(0), int(10_000_000)), vec![add_to(0, i(1))]), i(0)];
    measure("10 million additions, for", &program(vec![], 2, sum));
    let count = bin(Lt, i(1), int(10_000_000));
    let sum = vec![set(0, int(0)), set(1, int(0)), whilst(count, vec![add_to(0, i(1)), add_to(1, int(1))]), i(0)];
    measure("10 million additions, while", &program(vec![], 2, sum));

    let numbers = || lambda(1, vec![], 1, bin(Rem, bin(Mul, i(0), int(7_919)), int(1_000_003)));
    let made = || lib("list.map", vec![ints(int(0), int(1_000_000)), numbers()], list_of(Int));
    measure("make 1 million ints with map", &program(vec![], 1, vec![set(0, made()), len(0)]));
    let sort = vec![set(0, made()), set(1, lib("list.sort", vec![v(0, list_of(Int))], list_of(Int))), len(1)];
    measure("the same, and sort them", &program(vec![], 2, sort));

    let ints_to = map_of(Str, Int);
    let key = || interp(vec![Part::Text("key".into()), Part::Value(i(1), None)]);
    let fill = vec![
        set(0, map(Str, Int, vec![])),
        each(Pat::Bind(1), range(int(0), int(1_000_000)), vec![change("map.insert", 0, vec![], vec![key(), i(1)], Unit)]),
        lib("map.len", vec![v(0, ints_to)], Int),
    ];
    measure("a map of 1 million text keys", &program(vec![], 2, fill));

    let line = lambda(1, vec![], 1, interp(vec![Part::Text("line ".into()), Part::Value(i(0), None)]));
    let lines = lib("list.map", vec![ints(int(0), int(1_000_000)), line], list_of(Str));
    let joined = lib("list.join", vec![lines, text("\n")], Str);
    measure("make 1 million texts and join them", &program(vec![], 0, vec![lib("str.len", vec![joined], Int)]));
    let grow = vec![
        set(0, text("")),
        each(Pat::Bind(1), range(int(0), int(1_000_000)), vec![add_to(0, text("some text\n"))]),
        lib("str.len", vec![v(0, Str)], Int),
    ];
    measure("s += \"some text\" 1 million times", &program(vec![], 2, grow));

    let push = vec![
        set(0, empty(Int)),
        each(Pat::Bind(1), range(int(0), int(1_000_000)), vec![change("list.push", 0, vec![], vec![i(1)], Unit)]),
        len(0),
    ];
    measure("push 1 million ints", &program(vec![], 2, push));

    let one = program(vec![], 0, vec![bin(Add, bin(Mul, int(6), int(7)), lib("str.len", vec![text("hello")], Int))]);
    let start = Instant::now();
    for _ in 0..10_000 {
        assert_eq!(run_it(&one), Value::Int(47));
    }
    println!("{:<40}{:>9.1} ms", "a line, compiled and run 10000 times", start.elapsed().as_secs_f64() * 1e3);

    // What a program costs before and around its work, from its text
    let normal = checked(NORMAL);
    each_time("compile a program of 40 lines", || drop(al_vm::compile_only(&normal)));
    each_time("compile and run it", || drop(run_it(&normal)));
    let same = |f: &str| checked(&format!("[1, 2, 3, 4].{f}(|x| x * 2)"));
    let (map, par_map) = (same("map"), same("par_map"));
    each_time("map of 4 ints", || drop(run_it(&map)));
    each_time("par_map of 4 ints", || drop(run_it(&par_map)));
    let work = |f: &str| checked(&format!("fn fib(n: Int) -> Int {{ if n < 2 {{ n }} else {{ fib(n - 1) + fib(n - 2) }} }} (0..48).{f}(|x| fib(24)).sum()"));
    measure("48 times fib(24), map", &work("map"));
    measure("48 times fib(24), par_map", &work("par_map"));
    let fib = checked("fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } } fib(30)");
    measure("fib(30) from its text", &fib);
}

const NORMAL: &str = r#"
struct Row { name: Str, size: Int, owner: Option<Str> }
enum Level { Low, High(Int) }

fn level(row: Row) -> Level {
  if row.size > 50 { Level::High(row.size - 50) } else { Level::Low }
}
fn describe(row: Row) -> Str
  requires row.size >= 0
{
  let owner = row.owner.or("nobody");
  match level(row) {
    Level::Low => f"{row.name}: low, {owner}",
    Level::High(by) => f"{row.name}: high by {by}, {owner}",
  }
}

let mut rows: [Row] = [];
for (i, word) in "alpha beta gamma delta epsilon".words().enumerate() {
  let owner = if i % 2 == 0 { Some(f"user{i}") } else { None };
  rows.push(Row { name: word, size: i * 25, owner });
}
let mut count: {Str: Int} = {:};
for row in rows {
  let first = row.name[0..1];
  count[first] = count.get(first).or(0) + row.size;
}
let mut total = 0;
let mut n = 0;
while n < rows.len() {
  let row = rows[n];
  n += 1;
  if row.size == 0 { continue; }
  total += row.size;
}
let big = rows.filter(|r| r.size >= 50).sort_by(|r| -r.size).map(|r| describe(r));
let checked = match try { rows[total].name } { Ok(name) => name, Err(e) => e };
assert total == 250;
(big.join("; "), count.len(), checked)
"#;

fn checked(source: &str) -> Program {
    let tree = al_syntax::parse(source).unwrap_or_else(|e| panic!("{e:?}"));
    al_check::check(&tree, source).unwrap_or_else(|e| panic!("{e:?}"))
}

/// The mean of 1000 times
fn each_time(what: &str, f: impl Fn()) {
    let start = Instant::now();
    (0..1000).for_each(|_| f());
    println!("{what:<40}{:>9.1} us", start.elapsed().as_secs_f64() * 1e3);
}

fn len(slot: u32) -> al_core::hir::Expr {
    lib("list.len", vec![v(slot, list_of(Int))], Int)
}

fn run_it(program: &Program) -> Value {
    match al_vm::run(program, &Memory::default(), &al_vm::Limits::default()) {
        Ok(value) => value,
        Err(error) => panic!("{error}"),
    }
}

/// The best of 5, like `timeit`.
fn measure(what: &str, program: &Program) {
    let best = (0..5).map(|_| {
        let start = Instant::now();
        run_it(program);
        start.elapsed().as_secs_f64() * 1e3
    });
    println!("{what:<40}{:>9.1} ms", best.fold(f64::MAX, f64::min));
}
