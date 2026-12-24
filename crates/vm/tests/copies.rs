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
        // While something is lent
        "let mut ys = [1]; put(&mut ys, xs, if i >= 0 { continue; } else { 1 });",
        "let mut g = [[1]]; let r = try { put(&mut g[0], xs, [0][3]) };",
        "let mut o = Some(xs); if let Some(ys) = &mut o { if i >= 0 { continue; } ys = []; }",
        "let mut o = (xs, 1); 'a: loop { match &mut o { (ys, n) => { n += 1; if i >= 0 { break 'a; } ys = []; } } }",
        "let mut o = Some(xs); let r = try { while let Some(ys) = &mut o { ys[0 - 1000000]; ys = []; } };",
        "let mut o = Some(xs); let n = loop { if let Some(ys) = &mut o { break ys.len(); ys = []; } };",
        "checked(xs, i);",
        "missing(xs);",
    ] {
        let source = format!(
            "{two}fn early(xs: [Int], i: Int) -> Int {{ two(xs, if i >= 0 {{ return 1; }} else {{ 1 }}) }}
fn checked(xs: [Int], i: Int) -> Int ensures result > 0 {{ two(xs, if i >= 0 {{ return 1; }} else {{ 1 }}) }}
fn fails(xs: [Int]) -> Int {{ let ys = xs; two(ys, [0][3]) }}
fn put(to: &mut [Int], xs: [Int], n: Int) {{ to.push(xs.len() + n); }}
fn missing(xs: [Int]) -> Option<Int> {{ Some(two(xs, [1].get(5)?)) }}
let mut xs = (0..{ITEMS}).map(|x| x);
'turn: for i in 0..100 {{
  xs.push(i);
  {body}
}}
xs.len()"
        );
        let tree = tanda_syntax::parse(&source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
        let program = tanda_check::check(&tree, &source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
        LARGE.store(0, Ordering::Relaxed);
        let (result, _) = run_counted(&program, &Memory::default(), &Limits::default());
        assert_eq!(result.unwrap(), Value::Int(ITEMS as i64 + 100), "{body}");
        let copies = LARGE.load(Ordering::Relaxed);
        assert!(copies < 40, "{copies} large copies in 100 turns: {body}");
    }
}
