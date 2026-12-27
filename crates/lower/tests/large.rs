//! Programs that are large or nested deeply: the compiler has to end in time, on the stack that the command has, and its code may not grow
//! much faster than the program.
mod common;
use common::*;
use std::fmt::Write;
use tanda_ir::Module;
use tanda_lower::lower;

/// The stack of the thread on which the command compiles
const STACK: usize = 256 << 20;

fn module(source: &str) -> Module {
    let work = || {
        let program = compiled(source);
        let module = lower(&program, &program.main).unwrap().module;
        tanda_ir::verify(&module).unwrap_or_else(|wrong| panic!("{wrong}"));
        // Its time grows much faster than the program.
        if size(&module) < 5000 {
            tanda_ir::verify_ownership(&module).unwrap_or_else(|wrong| panic!("{wrong}"));
        }
        module
    };
    std::thread::scope(|scope| std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, work).unwrap().join().unwrap())
}

fn size(module: &Module) -> usize {
    module.funcs.iter().flat_map(|f| &f.blocks).map(|b| 1 + b.params.len() + b.insts.len()).sum()
}

/// Operations of the program made by `source(n)`, and of one that is four times as long. It may be at most this many times as large.
fn grows(source: impl Fn(usize) -> String, n: usize, most: usize) {
    let (small, large) = (size(&module(&source(n))), size(&module(&source(4 * n))));
    assert!(large <= most * small, "{small} operations for {n}, and {large} for {}", 4 * n);
}

fn lines(n: usize, line: impl Fn(usize) -> String) -> String {
    (0..n).fold(String::new(), |mut out, i| {
        writeln!(out, "{}", line(i)).unwrap();
        out
    })
}

#[test]
fn code_grows_with_the_program() {
    grows(|n| format!("let mut n = 1; {} n", lines(n, |i| format!("n = n * 3 + {i};"))), 500, 5);
    grows(|n| format!("let t = args(); {}", lines(n, |i| format!("let x{i} = t[{i}] + \"a\";"))), 250, 5);
    grows(|n| format!("let mut t = \"\"; {} t", lines(n, |i| format!("t += str({i});"))), 250, 5);
    grows(|n| format!("let mut xs = [\"\"]; {} xs", lines(n, |i| format!("if xs.len() > {i} {{ xs.push(str({i})); }}"))), 250, 5);
    grows(
        |n| format!("fn f(x: Str) -> Int {{ {} 0 }} f(\"\")", lines(n, |i| format!("if x == \"{i}\" {{ return x.int() + {i}; }}"))),
        250,
        5,
    );
    grows(|n| format!("[{}]", lines(n, |i| format!("str({i}),"))), 250, 5);
}

#[test]
fn many_variables() {
    // Each one is read last after all others were made.
    let first = |n| {
        format!("{}{}", lines(n, |i| format!("let x{i} = str({i});")), lines(n, |i| format!("print(x{i} + \"a\"); let y{i} = [x{i}];")))
    };
    grows(first, 100, 5);
    module(&first(3000));
}

#[test]
fn nested_deeply() {
    for (open, inside, close) in [
        ("(1 + ", "1", ")"),
        ("[", "1", "]"),
        ("if n > 1 { ", "n", " } else { 0 }"),
        ("{ let a = ", "n", "; a }"),
        ("Some(", "n", ")"),
        ("half(", "n", ")"),
        ("(n, ", "\"\"", ")"),
        ("match n { 1 => ", "n", ", _ => 0 }"),
        ("try { ", "n", " }"),
        ("[n].map(|x| ", "x", ")"),
        ("f\"{", "n", "}\""),
        ("while n > 5 { ", "", " }"),
        ("(\"a\" + str(", "n", "))"),
    ] {
        let source =
            |n: usize| format!("fn half(n: Int) -> Int {{ n / 2 }} let n = 3; let r = {}{inside}{};", open.repeat(n), close.repeat(n));
        // As deep as the parser lets it be
        let deepest = (1..=200).rev().find(|n| deep(|| checked(&source(*n)).is_some())).unwrap();
        assert!(deepest > 30, "{open} {deepest}");
        module(&source(deepest));
    }
}
