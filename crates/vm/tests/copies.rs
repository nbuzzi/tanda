//! A jump out of the middle of an expression lets go of what was ready there. Otherwise the value stays shared, and each change copies it.
mod common;
use common::Memory;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use tanda_core::Value;
use tanda_vm::{run_counted, Limits};

/// Counts the pieces of memory that are as large as the list of the tests.
struct Counting;
static LARGE: AtomicUsize = AtomicUsize::new(0);
const ITEMS: usize = 20_000;

// SAFETY: every call goes to the allocator of the system as it came, and counting does not touch the memory.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGE.fetch_add(usize::from(layout.size() >= ITEMS * 8), Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        System.dealloc(at, layout)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// One test, because the count belongs to the whole program.
#[test]
fn a_jump_lets_go_of_what_was_ready() {
    let mut wrong = vec![];
    let two = "fn two(a: [Int], b: Int) -> Int { a.len() + b }\n";
    for body in [
        "two(xs, if i >= 0 { continue; } else { 1 });",
        "loop { two(xs, if i >= 0 { break; } else { 1 }); }",
        "'a: loop { for y in xs { two(xs, if i >= 0 { break 'a; } else { y }); } }",
        "let v = loop { two(xs, if i >= 0 { break 5; } else { 1 }); };",
        "for y in xs { for z in xs { if y + z >= 0 { continue 'turn; } } }",
        "let t = (xs, [xs], if i >= 0 { continue; } else { 1 });",
        "let r = {a: xs, b: if i >= 0 { continue; } else { 1 }};",
        "let m = {1: xs, 2: if i >= 0 { continue; } else { xs }};",
        "let s = xs + [1] + if i >= 0 { continue; } else { [2] };",
        "let s = f\"{xs}{if i >= 0 { continue; } else { 1 }}\";",
        "let s = xs == if i >= 0 { continue; } else { [2] };",
        "let s = xs.fold(xs, if i >= 0 { continue; } else { |a, b| a });",
        "let s = xs.map(if i >= 0 { continue; } else { |a| a });",
        "match Some(xs) { Some(ys) if ys.len() > 0 => continue, _ => { } }",
        "try { two(xs, if i >= 0 { continue; } else { 1 }) };",
        // `return` and `?` of a lambda that becomes part of the loop, and of functions
        "[1].each(|k| { two(xs, if k > 0 { return; } else { 1 }); });",
        "let o = [1].map(|k| -> Option<Int> { Some(two(xs, [k].get(k)?)) });",
        "early(xs, i);",
        // An error that a `try` catches
        "let r = try { two(xs, [0][3]) };",
        "let r = try { let ys = xs; let zs = [ys]; zs[3].len() };",
        "let r = try { for y in xs { assert y < 0; } };",
        "let r = try { let k = try { (xs, 1 / 0) }; two(xs, [0][3]) };",
        "let r = try { [xs].map(|ys| two(ys, [0][3])) };",
        "let r = try { [1].map(|k| { let ys = xs; ys.len() / 0 }) };",
        "let r = try { match Some(xs) { Some(ys) => ys[0 - 1], _ => 0 } };",
        "let r = try { fails(xs) };",
        "checked(xs, i);",
        "missing(xs);",
    ] {
        let source = format!(
            "{two}fn early(xs: [Int], i: Int) -> Int {{ two(xs, if i >= 0 {{ return 1; }} else {{ 1 }}) }}
fn checked(xs: [Int], i: Int) -> Int ensures result > 0 {{ two(xs, if i >= 0 {{ return 1; }} else {{ 1 }}) }}
fn fails(xs: [Int]) -> Int {{ let ys = xs; two(ys, [0][3]) }}
fn missing(xs: [Int]) -> Option<Int> {{ Some(two(xs, [1].get(5)?)) }}
let mut xs = (0..{ITEMS}).map(|x| x);
'turn: for i in 0..100 {{
  xs.push(i);
  {body}
}}
xs.len()"
        );
        let (value, copies) = large_copies(&source);
        assert_eq!(value, Value::Int(ITEMS as i64 + 100), "{body}");
        if copies >= 40 {
            wrong.push(format!("{copies} large copies in 100 turns: {body}"));
        }
    }
    fields_of_records(&mut wrong);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same with the fields of records, which are in registers of their own when only fields are read. Each record has a long list, so a
/// share of the list of records, of a record or of its field that is left anywhere shows in the next turn.
fn fields_of_records(wrong: &mut Vec<String>) {
    for body in [
        // A record of a list, and out before its last read
        "let a = xs[1]; if a.g.len() > 0 { continue; } n += a.f;",
        "for k in 0..3 { let a = xs[k]; if a.g.len() > 0 { continue 'turn; } n += a.f; }",
        "loop { let a = xs[1]; if a.g.len() > 0 { break; } n += a.f; }",
        "let r = try { let a = xs[1]; n += a.g.len(); fail(\"no\") };",
        "let r = try { let a = xs[1]; two(a.g, [0][3]) };",
        "n += early(xs);",
        "let o = missing(xs);",
        // As the value of a loop
        "{ let g = loop { let a = xs[1]; if a.f > 0 { break a.g; } }; n += g.len(); }",
        "{ let q = loop { let a = xs[1]; if a.f > 0 { break a; } }; n += q.g.len(); }",
        "{ let q = loop { let a = xs[1]; if a.f > 0 { break [a.g]; } }; n += q.len(); }",
        "{ let q = 'a: loop { for p in xs { if p.f == 1 { break 'a p; } } }; n += q.g.len(); }",
        "{ let q = P { f: 1, g: 'a: loop { for p in xs { if p.f == 1 { break 'a p.g; } } } }; n += q.g.len(); }",
        // In the middle of an expression
        "let t = [i] + { let a = xs[1]; if a.g.len() > 0 { continue; } a.g };",
        "n += two(xs[1].g, if i >= 0 { continue; } else { 1 });",
        "xs[1].f += { if i >= 0 { continue; } 1 };",
        "xs[1].g += { let a = xs[2]; if a.g.len() > 0 { continue; } a.g };",
        "loop { xs[1].g = { let a = xs[1]; if a.g.len() > 0 { break; } a.g }; }",
        // `while let` and `if let`
        "while let Some(p) = xs.get(1) { if p.g.len() > 0 { break; } n += p.f; }",
        "'a: loop { while let Some(p) = xs.get(1) { if p.g.len() > 0 { continue 'turn; } n += p.f; } }",
        "while let Some(P { f, g }) = xs.get(1) { if g.len() > 0 { continue 'turn; } n += f; }",
        "if let Some(p) = xs.get(1) { if p.g.len() > 0 { continue; } n += p.f; }",
        "while let Some(p) = xs.get(1) { let f = |k: Int| p.g.len() + k; if f(1) > 0 { continue 'turn; } }",
        "while let Some(p) = xs.pop() { xs.push(p); continue 'turn; }",
        // Over the positions
        "for p in xs { if p.f == 1 { break; } n += p.g.len(); }",
        "for p in xs { if p.g.len() > 0 { continue 'turn; } n += p.f; }",
        "for p in xs { for q in xs { if p.g.len() + q.g.len() > 0 { continue 'turn; } n += p.f; } }",
        "'a: loop { for p in xs { for q in xs { if p.g.len() + q.g.len() > 0 { break 'a; } n += q.f; } } }",
        "let r = try { for p in xs { if p.g.len() > 0 { fail(\"no\") } n += p.f; } };",
        "let r = try { for p in xs { for q in xs { if p.g.len() + q.g.len() > 0 { fail(\"no\") } n += p.f; } } };",
        "n += xs.map(|p| { for x in p.g { if x > 3 { break; } } p.f }).len();",
        "n += xs.filter(|p| { for x in p.g { if x > 3 { return true; } } false }).len();",
        "n += xs.map(|p| { let q = p; for x in q.g { if x > 3 { return q; } } q }).len();",
        "n += xs.fold(0, |m, p| loop { if p.g.len() > 0 { break m; } });",
        "n += xs.sort_by(|p| loop { if p.g.len() > 0 { break -p.f; } }).len();",
        "n += xs.sort_by(|p| loop { let q = p; if q.g.len() > 0 { break q.g; } }).len();",
        // An error in the middle of what goes over a list
        "let r = try { xs.map(|p| { assert p.f < 1; p }) };",
        "let r = try { xs.map(|p| { assert p.f < 1; p.g }) };",
        "let r = try { xs.filter(|p| { assert p.f < 1; true }) };",
        "let r = try { xs.filter_map(|p| { assert p.f < 1; Some(p) }) };",
        "let r = try { xs.flat_map(|p| { assert p.f < 1; [p] }) };",
        "let r = try { xs.sort_by(|p| { assert p.f < 1; p.g }) };",
        "let r = try { xs.partition(|p| { assert p.f < 1; true }) };",
        "let r = try { xs.group_by(|p| { assert p.f < 1; 1 }) };",
        "let r = try { xs.max_by(|p| { assert p.f < 1; p.g }) };",
        "let r = try { xs.min_by(|p| { assert p.f < 1; p.f }) };",
        "let r = try { xs.fold([], |all, p| { assert p.f < 1; all + [p] }) };",
        "let r = try { xs.find(|p| { assert p.f < 0; true }) };",
        "let r = try { xs.map(wrong) };",
        "let r = try { xs.filter(|p| wrong(p).f > 0 || true) };",
        // Parameters with a value of their own
        "n += of(xs[1], if i >= 0 { continue; } else { 1 });",
        "n += of(xs[1]);",
        "let r = try { of(xs[1], [0][3]) };",
    ] {
        let source = format!(
            "struct P {{ f: Int, g: [Int] }}
fn two(a: [Int], b: Int) -> Int {{ a.len() + b }}
fn of(p: P, b: Int = 1) -> Int {{ p.g.len() + b }}
fn wrong(p: P) -> P {{ assert p.f < 1; p }}
fn early(xs: [P]) -> Int {{ for k in 0..3 {{ let a = xs[k]; if a.g.len() > 0 {{ return 1; }} }} 0 }}
fn missing(xs: [P]) -> Option<Int> {{ let a = xs[1]; let k = [1].get(a.g.len())?; Some(a.f + k) }}
let mut xs = (0..3).map(|f| P {{ f, g: (0..{ITEMS}).map(|x| x + f) }});
let mut n = 0;
'turn: for i in 0..100 {{
  for k in 0..3 {{ xs[k].g.push(i); }}
  {body}
}}
xs.map(|p| p.g.len()).sum()"
        );
        let (value, copies) = large_copies(&source);
        assert_eq!(value, Value::Int(3 * (ITEMS as i64 + 100)), "{body}");
        if copies >= 60 {
            wrong.push(format!("{copies} large copies in 100 turns: {body}"));
        }
    }
}

/// The value of a program, and how many large pieces of memory it took
fn large_copies(source: &str) -> (Value, usize) {
    let tree = tanda_syntax::parse(source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    let program = tanda_check::check(&tree, source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    LARGE.store(0, Ordering::Relaxed);
    let (result, _) = run_counted(&program, &Memory::default(), &Limits::default());
    (result.unwrap(), LARGE.load(Ordering::Relaxed))
}
