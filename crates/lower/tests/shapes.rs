//! The IR of programs whose form matters: what runs often may not leave the compiled code, and small texts of the IR that a person can read.
mod common;
use common::*;
use tanda_ir::{abi, Func, Op};

/// The blocks of code that can come back to themselves, without those that run rarely
fn loops(func: &Func) -> Vec<usize> {
    let ways = |b: usize| func.blocks[b].end.to_blocks().into_iter().map(|b| b as usize).filter(|b| !func.blocks[*b].cold);
    let comes_back = |start: &usize| {
        let (mut seen, mut todo) = (vec![false; func.blocks.len()], ways(*start).collect::<Vec<_>>());
        while let Some(b) = todo.pop() {
            if !std::mem::replace(&mut seen[b], true) {
                todo.extend(ways(b));
            }
        }
        seen[*start]
    };
    (0..func.blocks.len()).filter(|b| !func.blocks[*b].cold).filter(comes_back).collect()
}

#[test]
fn loops_of_numbers_do_not_call_the_runtime() {
    for name in ["fib", "int_loop", "mandelbrot", "nbody"] {
        let path = format!("{}/../../bench/speed/tanda/{name}.tanda", env!("CARGO_MANIFEST_DIR"));
        let source = std::fs::read_to_string(path).unwrap();
        let program = compiled(&source);
        let module = lowered(&program, &program.main).module;
        let mut found = 0;
        for (at, func) in module.funcs.iter().enumerate() {
            // `energy` runs once, and has lists of its own.
            let all: Vec<usize> =
                if func.name == "fib" { (0..func.blocks.len()).filter(|b| !func.blocks[*b].cold).collect() } else { loops(func) };
            for b in all.into_iter().filter(|_| func.name != "energy") {
                found += 1;
                for inst in &func.blocks[b].insts {
                    let calls = match &inst.op {
                        Op::Rt(at, _) => abi::TABLE[*at as usize].name,
                        Op::Retain(_) => "retain",
                        Op::Release(_) => "release",
                        _ => continue,
                    };
                    let mut text = String::new();
                    tanda_ir::print_func(&module, at as u32, func, &mut text);
                    panic!("{name}: `{calls}` in b{b} of {}\n{text}", func.name);
                }
            }
        }
        assert!(found > 5, "{name} has no loop");
    }
}

/// The pair loop of nbody changes a list of records in place. That it is there, and that nobody else has it, is known before the loop.
#[test]
fn a_loop_over_records_asks_nothing_twice() {
    let path = format!("{}/../../bench/speed/tanda/nbody.tanda", env!("CARGO_MANIFEST_DIR"));
    let program = compiled(&std::fs::read_to_string(path).unwrap());
    let loads = |module: &tanda_ir::Module| {
        let func = module.funcs.iter().find(|f| f.name == "main").unwrap();
        let inside = loops(func).into_iter().flat_map(|b| &func.blocks[b].insts);
        inside.filter(|inst| matches!(inst.op, Op::Load(tanda_ir::Mem::Int, ..))).count()
    };
    let (before, after) = (loads(&plain(&program, &program.main).module), loads(&lowered(&program, &program.main).module));
    assert!(before > 20, "{before} loads of lengths and counts");
    assert_eq!(after, 0, "of {before} loads of lengths and counts");
}

/// `=== program`, and after `---` the IR of all its functions, in `shapes.txt`. `TANDA_BLESS=1 cargo test -p tanda-lower --test shapes` writes
/// down what comes out: read the difference before you keep it.
#[test]
fn texts() {
    let path = format!("{}/tests/shapes.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let mut now = String::new();
    for case in text.strip_prefix("=== ").unwrap().split("\n=== ") {
        let (name, rest) = case.split_once('\n').unwrap();
        let source = rest.split("\n---").next().unwrap().trim_end();
        let program = compiled(source);
        let module = plain(&program, &program.main).module;
        now += &format!("=== {name}\n{source}\n---\n");
        for (at, func) in module.funcs.iter().enumerate() {
            tanda_ir::print_func(&module, at as u32, func, &mut now);
        }
    }
    if std::env::var_os("TANDA_BLESS").is_some() {
        std::fs::write(&path, now).unwrap();
    } else {
        assert!(now == text, "another IR:\n{now}");
    }
}
