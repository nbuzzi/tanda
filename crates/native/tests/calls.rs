//! Calls: what they cost, and that a function inside of another one ends where the call would have ended, with every limit.
#![cfg(target_arch = "x86_64")]
#[path = "../../x64/tests/common/mod.rs"]
mod common;

use tanda_core::hir;
use tanda_host::{LocalHost, Options as Allowed};
use tanda_native::{improve, run, Engine, Limits, Options, Start};

fn compiled(source: &str) -> hir::Program {
    tanda_check::check(&tanda_syntax::parse(source).unwrap(), source).unwrap_or_else(|e| panic!("{e:?}\n{source}"))
}

/// Everything that a run shows
fn seen(program: &hir::Program, engine: Option<Engine>, steps: u64, depth: usize) -> String {
    let host = LocalHost::new(Allowed::default()).unwrap();
    let end = match engine {
        Some(engine) => {
            run(program, Start::Main, &host, &Limits { steps, depth, ..Limits::default() }, &Options { engine, ..Options::default() })
        }
        None => tanda_vm::run_counted(program, &host, &tanda_vm::Limits { steps, depth, ..tanda_vm::Limits::default() }),
    };
    format!("{end:?} {:?}", host.printed())
}

const PROGRAMS: [&str; 11] = [
    "fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }\nfib(9)",
    "fn add(a: Int, b: Int) -> Int { a + b }\nfn twice(a: Int) -> Int { add(a, a) }\nlet mut n = 1;\nfor i in 0..70 { n = twice(n); print(n); }\nn",
    "fn even(n: Int) -> Bool { if n == 0 { true } else { odd(n - 1) } }\nfn odd(n: Int) -> Bool { if n == 0 { false } else { even(n - 1) } }\neven(9)",
    "fn half(n: Int) -> Int { 100 / n }\nfn sum(ns: [Int]) -> Int { ns.map(half).fold(0, |a, b| a + b) }\nsum([1, 2, 5]) + sum([4, 0, 3])",
    "fn first(a: Str, b: Str) -> Str { if a.len() > 1 { return a; } b + a }\nlet mut s = \"x\";\nfor i in 0..5 { s = first(s, f\"{i}\"); print(s); }\ns",
    "fn check(n: Int) -> Int { if n > 3 { fail(f\"too much: {n}\") } n * 2 }\nfn all(n: Int) -> Int { check(n) + check(n + 1) }\nlet a = try { all(1) };\nlet b = try { all(3) };\nf\"{a:?} {b:?}\"",
    "struct P { x: Float, y: Float, name: Str }\nfn go(p: P, by: Float) -> P { P { x: p.x + by, ..p } }\nlet mut p = P { x: 0.5, y: 1.0, name: \"a\" };\nfor i in 0..4 { p = go(p, i.float()); }\np",
    "fn at(ns: [Int], i: Int) -> Int { ns[i] }\nlet ns = [3, 4, 5];\nlet mut n = 0;\nfor i in 0..4 { n += at(ns, i); }\nn",
    "fn down(n: Int) -> Int { if n <= 0 { return 0; } 1 + down(n - 1) }\ndown(30)",
    "let more = 3;\nlet add = |n: Int| n + more;\nfn use_it(f: fn(Int) -> Int, n: Int) -> Int { f(f(n)) }\nuse_it(add, 4) + add(1)",
    // Work of the runtime between turns, and calls through a value around it
    "fn twice(f: fn(Int) -> Int, n: Int) -> Int { f(f(n)) }\nlet mut xs: [Int] = [];\nfor i in 0..9 { xs.push(9 - i); }\nlet up = |n: Int| n + 1;\nlet s = xs.sort().map(|n| f\"{twice(up, n)}\").join(\",\");\nlet mut t = 0;\nfor c in s { t += c.len(); }\nprint(s);\nt",
];

#[test]
fn every_limit_ends_at_the_same_place() {
    for source in PROGRAMS {
        let program = compiled(source);
        let all = |steps, depth| {
            let want = seen(&program, None, steps, depth);
            // Each run with LLVM calls `clang`, so it gets only some of the limits, unless `TANDA_EVERY_LIMIT` is set.
            let llvm = std::env::var_os(tanda_native::llvm::CLANG).is_some()
                && (steps % 11 == 0 || steps < 5 || depth < 8 || std::env::var_os("TANDA_EVERY_LIMIT").is_some());
            for engine in [Engine::Interpreter, Engine::Machine].into_iter().chain(llvm.then_some(Engine::Llvm)) {
                assert_eq!(seen(&program, Some(engine), steps, depth), want, "{engine:?}, {steps} steps, {depth} deep\n{source}");
            }
        };
        let host = LocalHost::new(Allowed::default()).unwrap();
        let (_, steps) = tanda_vm::run_counted(&program, &host, &tanda_vm::Limits::default());
        (0..=steps + 1).for_each(|steps| all(steps, 1000));
        (0..40).for_each(|depth| all(u64::MAX, depth));
        (0..6).for_each(|depth| all(steps / 2, depth));
    }
}

/// How many instructions the compiled code of a program executes, without the runtime
fn instructions(source: &str) -> u64 {
    let program = compiled(source);
    let mut lowered = tanda_lower::lower(&program, &program.main).unwrap();
    let limits = tanda_rt::Limits { seconds: 1000, ..Default::default() };
    let options = improve(&mut lowered.module, limits.depth);
    let module = &lowered.module;
    let host = LocalHost::new(Allowed::default()).unwrap();
    let mut run = tanda_rt::Run::new(module, &lowered.tables, &host, &limits, &tanda_rt::Checks::default());
    let loaded = common::Loaded::new(tanda_x64::compile_with(module, options));
    let context = run.context();
    // SAFETY: the context is the one of this module, and `main` has no parameters.
    let (results, counts) =
        common::count::count(loaded.code(), loaded.image.code.len(), || unsafe { loaded.call(module, context, 0, &[]) });
    let ty = lowered.tables.types.find(&program.main.result).unwrap();
    run.end(results[0], ty).0.unwrap();
    counts.iter().sum()
}

/// What `body` costs each time, which `N` turns of a loop show
fn each(program: &str) -> f64 {
    let at = |n: u64| instructions(&program.replace("N", &n.to_string())) as f64;
    (at(1100) - at(100)) / 1000.0
}

#[test]
fn a_call_of_a_function_that_calls_itself() {
    // fib(14) has 1219 calls. Each one was 26 instructions with a frame for all.
    let all = instructions("fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }\nfib(14)") as f64;
    assert!(all / 1219.0 < 16.5, "{}", all / 1219.0);
}

#[test]
fn small_functions_cost_their_steps_and_no_more() {
    let with = each("fn add(a: Int, b: Int) -> Int { a + b }\nlet mut n = 0;\nfor i in 0..N { n = add(n, i); }\nn");
    let without = each("let mut n = 0;\nfor i in 0..N { n = n + i; }\nn");
    assert!(with - without <= 2.0, "{with} and {without}");
    // A function that is given by its name, as a lambda is
    let named = each("fn odd(n: Int) -> Bool { n % 2 == 1 }\n(0..N).count(odd)");
    let lambda = each("(0..N).count(|n| n % 2 == 1)");
    assert!(named - lambda <= 1.0, "{named} and {lambda}");
}

#[test]
fn a_loop_that_counts() {
    let turn =
        each("let mut x = 42;\nlet mut even = 0;\nfor _ in 0..N { x = x * 16807 % 2147483647; if x % 2 == 0 { even += 1; } }\nx + even");
    assert!(turn <= 22.0, "{turn}");
}
