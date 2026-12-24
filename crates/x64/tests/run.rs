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

/// Runs modules side by side: `make` gives one for a number, and arguments for functions that are exported.
fn compare_many(make: fn(u64) -> (Module, Vec<(usize, Vec<u64>)>)) {
    let number = |name: &str| std::env::var(name).ok().map(|n| n.parse::<u64>().expect("a number"));
    let (first, count) = number("TANDA_SEED").map_or((0, number("TANDA_MODULES").unwrap_or(1500)), |seed| (seed, 1));
    let one = |seed: u64| {
        let (module, calls) = make(seed);
        if let Err(e) = verify(&module) {
            panic!("seed {seed}: the module is wrong: {e}\n{}", print(&module));
        }
        let loaded = Loaded::new(tanda_x64::compile(&module));
        let is_done = |(func, args): &(usize, Vec<u64>)| match compare(&module, &loaded, *func, args) {
            Ok(done) => usize::from(done),
            Err(e) => panic!("seed {seed}: {e}\n{}", print(&module)),
        };
        (calls.iter().map(is_done).sum::<usize>(), calls.len())
    };
    let part = |t: u64| (first..first + count).skip(t as usize).step_by(4).map(one).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let all: Vec<(usize, usize)> = std::thread::scope(|s| {
        let parts: Vec<_> = (0..4).map(|t| s.spawn(move || part(t))).collect();
        parts.into_iter().map(|p| p.join().unwrap()).collect()
    });
    let (runs, calls) = all.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    println!("{runs} runs are the same, {} were too long", calls - runs);
    assert!(runs * 20 >= calls * 19);
}

// `TANDA_MODULES=200000` tries more in both of these, `TANDA_SEED=5` only this one.

#[test]
fn dense_modules_do_what_the_interpreter_does() {
    compare_many(|seed| {
        let module = dense::module(seed);
        let mut r = dense::Random(!seed);
        let mut calls = Vec::new();
        for (i, func) in module.funcs.iter().enumerate() {
            for _ in 0..3 {
                calls.push((i, dense::arguments(&mut r, &func.params)));
            }
        }
        (module, calls)
    });
}

/// Those that the interpreter of the IR is tested with, with other shapes
#[test]
fn random_modules_do_what_the_interpreter_does() {
    compare_many(|seed| {
        let made = tanda_ir::random::module(seed, 3 + seed as usize % 25);
        (made.module, made.args.into_iter().take(3).map(|args| (0, args)).collect())
    });
}

/// A frame of many pages, on a stack that the system only makes larger page by page
#[test]
fn a_frame_of_many_pages() {
    let many = 6000;
    let mut body = String::new();
    for i in 0..many {
        body += &format!("  v{} = mul v0, v{i}\n", i + 1);
    }
    body += &format!("  v{} = rt float_rem(v1, v2)\n", many + 1);
    body += &format!("  v{} = int 0\n", many + 2);
    let mut last = many + 2;
    for i in 0..many {
        body += &format!("  v{} = xor v{last}, v{i}\n", last + 1);
        last += 1;
    }
    let text = format!("export f0\nfunc f0 \"many\" (int) -> (int, int) {{\nb0(v0: int):\n{body}  ret v{}, v{last}\n}}\n", many + 2);
    let module = parse(&text).unwrap();
    verify(&module).unwrap();
    let loaded = Loaded::new(tanda_x64::compile(&module));
    let small = std::thread::Builder::new().stack_size(1 << 20);
    let done = std::thread::scope(|s| small.spawn_scoped(s, || compare(&module, &loaded, 0, &[7])).unwrap().join());
    assert_eq!(done.unwrap(), Ok(true));
}

const DOWN: &str = r#"
; Calls itself n times, and gives n + 1 when that is allowed
export f0
func f0 "down" (int) -> (int, int) {
b0(v0: int):
  v1 = int 0
  v2 = int 1
  v3 = eq v0, v1
  br v3, b1, b2
b1:
  ret v1, v2
b2:
  v4 = enter
  br v4, b3, b4
b3 cold:
  leave
  v5 = rt too_deep(v0)
  ret v5, v1
b4:
  v6 = sub v0, v2
  v7, v8 = call f0(v6)
  leave
  v9 = eq v7, v1
  br v9, b5, b6
b5:
  v10 = add v8, v2
  ret v1, v10
b6 cold:
  ret v7, v1
}
"#;

#[test]
fn calls_end_at_the_limit_of_depth_and_of_the_stack() {
    let module = parse(DOWN).unwrap();
    verify(&module).unwrap();
    let loaded = Loaded::new(tanda_x64::compile(&module));
    let run = |n: u64, depth: u64, end: u64| {
        let mut fake = Fake::new(&module, 0);
        *fake.word(abi::DEPTH) = depth;
        *fake.word(abi::STACK_END) = end;
        let results = unsafe { loaded.call(&module, fake.context(), 0, &[n]) };
        assert_eq!(*fake.word(abi::DEPTH), depth);
        (results, fake.error().cloned())
    };
    assert_eq!(run(1000, 1000, 0), (vec![0, 1001], None));
    assert_eq!(run(1001, 1000, 0), (vec![1, 0], Some(("too_deep", vec![1]))));
    let here = 0u8;
    let end = std::ptr::from_ref(&here) as u64 - 100_000;
    assert_eq!(run(100, 1 << 40, end), (vec![0, 101], None));
    let (results, error) = run(1 << 30, 1 << 40, end);
    assert_eq!(results, [1, 0]);
    assert_eq!(error.unwrap().0, "too_deep");
}

/// docs/ir.md, "Calling back": from the address of the code alone one finds how to call it from outside.
#[test]
fn a_function_value_can_be_called_from_outside() {
    let text = "func f0 \"code\" (ptr, float, int) -> (int, int, float) {\nb0(v0: ptr, v1: float, v2: int):\n  v3 = int 0\n  v4 = eq v0, v0\n  v5 = word v4\n  v6 = add v2, v5\n  ret v3, v6, v1\n}\nfunc f1 \"main\" () -> (int, int) {\nb0:\n  v0 = func f0\n  v1 = context\n  v2 = eq v0, v1\n  v3 = word v2\n  v4 = int 0\n  ret v4, v3\n}\nexport f1\n";
    let module = parse(text).unwrap();
    verify(&module).unwrap();
    let image = tanda_x64::compile(&module);
    assert_eq!(image.exports.len(), 1);
    let code = image.funcs[0] as usize;
    let far = i64::from_le_bytes(image.code[code - 8..code].try_into().unwrap());
    let mut changed = image.clone();
    changed.exports.push((code as i64 + far) as u32);
    let mut wider = module.clone();
    wider.exports.push(0);
    let loaded = Loaded::new(changed);
    let mut fake = Fake::new(&module, 0);
    let half = 0.5f64.to_bits();
    assert_eq!(unsafe { loaded.call(&wider, fake.context(), 1, &[0, half, 41]) }, [0, 42, half]);
}

#[test]
fn the_same_module_gives_the_same_bytes() {
    for seed in 0..50 {
        let module = dense::module(seed);
        assert_eq!(tanda_x64::compile(&module), tanda_x64::compile(&module.clone()));
    }
}

/// What `docs/ir.md` promises about constants
#[test]
fn constants_are_blocks() {
    let text = "block k0 text\nstatic s0 text k0 \"abc\"\nstatic s1 text k0 \"\\xc3\\xb1\"\nexport f0
func f0 \"f\" () -> (int, ptr) {\nb0:\n  v0 = int 0\n  v1 = static s1\n  ret v0, v1\n}\n";
    let module = parse(text).unwrap();
    let image = tanda_x64::compile(&module);
    assert_eq!(image.constants_at % tanda_x64::PAGE, 0);
    assert!(image.constants_at as usize >= image.code.len());
    for (at, bytes, marks) in [(image.statics[0], "abc", ASCII), (image.statics[1], "ñ", 0)] {
        assert_eq!(at % 16, 0);
        let word = |i: usize| u64::from_le_bytes(image.constants[at as usize + 8 * i..][..8].try_into().unwrap());
        assert!((word(0) as i64) < 0);
        assert_eq!(word(1), u64::from(marks) << 32);
        assert_eq!((word(2), word(3)), (bytes.len() as u64, bytes.len() as u64));
        assert_eq!(&image.constants[at as usize + ITEMS as usize..][..bytes.len()], bytes.as_bytes());
    }
    let loaded = Loaded::new(image);
    assert_eq!(compare(&module, &loaded, 0, &[]), Ok(true));
}
