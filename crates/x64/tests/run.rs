//! Compiled code, run in this process with the small runtime of `ir::fake`.
#![cfg(target_arch = "x86_64")]
mod common;
use common::*;
use tanda_ir::fake::{self, Fake};
use tanda_ir::interp::Run;
use tanda_ir::*;

#[test]
fn programs_give_what_they_say() {
    for (name, text) in fake::PROGRAMS {
        let mut module = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        export_all(&mut module);
        verify(&module).unwrap();
        let loaded = Loaded::new(tanda_x64::compile(&module));
        for case in fake::cases(text).unwrap() {
            let mut fake = Fake::new(&module, 1_000_000);
            let context = fake.context();
            let results = unsafe { loaded.call(&module, context, case.func as usize, &case.args) };
            assert_eq!(results, case.results, "{name} {case:?}: {:?}", fake.error());
            assert_eq!((1_000_000 - fake.left(), fake.live()), (case.steps, 0), "{name} {case:?}: steps, and blocks that are left");
            assert_eq!(*fake.word(abi::DEPTH), 1000, "{name}");
        }
    }
}

/// The programs of `examples/speed.rs`, with little to do
#[test]
fn programs_of_the_measurement_do_what_the_interpreter_does() {
    let programs = [
        (include_str!("programs/fib.ir"), 12, 0),
        (include_str!("programs/int_loop.ir"), 500, 0),
        (include_str!("programs/mandelbrot.ir"), 8, 0),
        (include_str!("programs/nbody.ir"), 5, 1),
    ];
    for (text, n, lists) in programs {
        let module = parse(text).unwrap();
        let loaded = Loaded::new(tanda_x64::compile(&module));
        let run = |machine: bool| {
            let mut fake = Fake::new(&module, 100_000);
            let list = if lists > 0 { fake.list(0, &bodies()) } else { 0 };
            let args = [n, list];
            let args = &args[..1 + lists];
            let mut results = if machine {
                unsafe { loaded.call(&module, fake.context(), 0, args) }
            } else {
                unsafe { Run::new(&module, fake::table()).unwrap().call(fake.context(), 0, args) }.unwrap()
            };
            let mut items = Vec::new();
            if lists > 0 {
                let from = (results.pop().unwrap() + ITEMS as u64) as *const u8;
                items = unsafe { std::slice::from_raw_parts(from, bodies().len()) }.to_vec();
            }
            (results, items, fake.left(), fake.error().cloned())
        };
        assert_eq!(run(true), run(false));
    }
}

fn random(seeds: impl Iterator<Item = u64>) {
    let (mut runs, mut long) = (0, 0);
    for seed in seeds {
        let module = random::module(seed);
        if let Err(e) = verify(&module) {
            panic!("seed {seed}: the module is wrong: {e}\n{}", print(&module));
        }
        let loaded = Loaded::new(tanda_x64::compile(&module));
        let mut r = random::Random(!seed);
        for func in 0..module.funcs.len() {
            for _ in 0..3 {
                let args = random::arguments(&mut r, &module.funcs[func].params);
                match compare(&module, &loaded, func, &args) {
                    Ok(true) => runs += 1,
                    Ok(false) => long += 1,
                    Err(e) => panic!("seed {seed}: {e}\n{}", print(&module)),
                }
            }
        }
    }
    println!("{runs} runs are the same, {long} were too long");
    assert!(long * 20 <= runs);
}

/// `TANDA_MODULES=200000` tries more, `TANDA_SEED=5` only this one.
#[test]
fn random_modules_do_what_the_interpreter_does() {
    let number = |name: &str| std::env::var(name).ok().map(|n| n.parse::<u64>().expect("a number"));
    if let Some(seed) = number("TANDA_SEED") {
        return random(seed..seed + 1);
    }
    let modules = number("TANDA_MODULES").unwrap_or(2000);
    std::thread::scope(|s| (0..4).for_each(|t| drop(s.spawn(move || random((t..modules).step_by(4))))));
}
