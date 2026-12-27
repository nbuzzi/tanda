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

/// The position of a function in `exports`, and its arguments
type Call = (usize, Vec<u64>);

/// Runs modules side by side: `make` gives one for a number, and arguments for functions that are exported.
fn compare_many(make: fn(u64) -> (Module, Vec<Call>)) {
    let number = |name: &str| std::env::var(name).ok().map(|n| n.parse::<u64>().expect("a number"));
    let (first, count) = number("TANDA_SEED").map_or((0, number("TANDA_MODULES").unwrap_or(1000)), |seed| (seed, 1));
    let one = |seed: u64| {
        let (module, calls) = make(seed);
        if let Err(e) = verify(&module) {
            panic!("seed {seed}: the module is wrong: {e}\n{}", print(&module));
        }
        let loaded = Loaded::new(tanda_x64::compile(&module));
        // And as programs are run, with functions inside of others and only the questions that are needed
        let mut new = module.clone();
        improve(&mut new, inline::Sizes { small: 100, growth: 600, itself: 1 }, |_| Some(1000));
        let improved = Loaded::new(tanda_x64::compile_with(&new, tanda_x64::Options { enough_stack: true }));
        let is_done = |(func, args): &Call| {
            for (which, loaded) in [(&module, &loaded), (&new, &improved)] {
                match compare(&module, loaded, *func, args) {
                    Ok(true) => {}
                    Ok(false) => return 0,
                    Err(e) => panic!("seed {seed}: {e}\n{}", print(which)),
                }
            }
            1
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

/// `item` with every way to multiply that is chosen for a size, against a multiplication and an addition
#[test]
fn places_of_items() {
    let sizes = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 16, 18, 20, 24, 36, 40, 56, 72, 100, 1 << 31, u32::MAX];
    for size in sizes {
        for more in [0, 32, -8, 1000, i32::MAX, i32::MIN] {
            for index in [0i64, 1, -1, 5, 1 << 20, i64::MAX] {
                let text = format!(
                    "export f0\nfunc f0 \"at\" (int) -> (int, bool, bool) {{\nb0(v0: int):\n  v1 = context\n  v2 = int {size}\n  v3 = int {more}
  v4 = mul v0, v2\n  v5 = add v4, v3\n  v6 = offset v1, v5\n  v7 = int {index}\n  v8 = item v1, v0, {size} {sign} {far}
  v9 = item v1, v7, {size} {sign} {far}\n  v10 = eq v8, v6\n  v11 = eq v9, v6\n  v12 = int 0\n  ret v12, v10, v11\n}}\n",
                    sign = if more < 0 { "-" } else { "+" },
                    far = more.unsigned_abs(),
                );
                let module = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
                verify(&module).unwrap();
                let loaded = Loaded::new(tanda_x64::compile(&module));
                let mut fake = Fake::new(&module, 0);
                assert_eq!(unsafe { loaded.call(&module, fake.context(), 0, &[index as u64]) }, [0, 1, 1], "{index} * {size} + {more}");
            }
        }
    }
}

/// Every operation of two numbers, with each side in a register or known, for numbers from the edges
#[test]
fn numbers_from_the_edges() {
    let ints = [0, 1, -1, 2, 3, -7, 127, 128, -128, -129, 1 << 31, -(1 << 31), (1 << 31) - 1, 1 << 32, i64::MAX, i64::MIN, i64::MIN + 1];
    let floats = [0.0, -0.0, 1.5, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, f64::MIN_POSITIVE, f64::MAX];
    let mut texts = Vec::new();
    for b in ints {
        for op in ["add", "sub", "mul", "and", "or", "xor", "div", "rem", "shl", "shr", "sar"] {
            if (matches!(op, "div" | "rem") && b == 0) || (op.starts_with('s') && op.len() == 3 && op != "sub" && !(0..64).contains(&b)) {
                continue;
            }
            // The one that must not be divided is left out by the calls below.
            texts.push((format!("  v3 = {op} v0, v1\n  v4 = {op} v0, v2\n  v5 = eq v3, v4\n  v6 = word v5"), b, b == -1));
        }
        for op in ["add.over", "sub.over", "mul.over"] {
            texts.push((format!("  v3, v7 = {op} v0, v2\n  v4, v8 = {op} v2, v0\n  v5 = eq v7, v8\n  v6 = word v5"), b, false));
        }
        for op in ["eq", "ne", "lt", "le", "gt", "ge", "ult"] {
            texts.push((
                format!("  v7 = {op} v0, v2\n  v3 = word v7\n  v8 = {op} v2, v0\n  v4 = word v8\n  v6 = select v7, v0, v2"),
                b,
                false,
            ));
        }
    }
    for (body, b, not_least) in texts {
        let text = format!(
            "export f0\nfunc f0 \"two\" (int, int) -> (int, int, int, int) {{\nb0(v0: int, v1: int):\n  v2 = int {b}\n{body}\n  v9 = int 0\n  ret v9, v3, v4, v6\n}}\n"
        );
        let module = parse(&renumbered(&text)).unwrap_or_else(|e| panic!("{e}\n{text}"));
        let loaded = Loaded::new(tanda_x64::compile(&module));
        for a in ints.iter().filter(|a| !not_least || **a != i64::MIN) {
            assert_eq!(compare(&module, &loaded, 0, &[*a as u64, b as u64]), Ok(true), "{text}");
        }
    }
    for b in floats {
        for op in ["fadd", "fsub", "fmul", "fdiv"] {
            let (known, bits) = (b.to_bits(), "bits");
            let text = format!(
                "export f0\nfunc f0 \"two\" (float, float) -> (int, int, int, int) {{\nb0(v0: float, v1: float):\n  v2 = float {known:#x}
  v3 = {op} v0, v1\n  v4 = {op} v0, v2\n  v5 = {op} v2, v0\n  v6 = {bits} v3\n  v7 = {bits} v4\n  v8 = {bits} v5\n  v9 = int 0\n  ret v9, v6, v7, v8\n}}\n"
            );
            check_floats(&text, &floats, b);
        }
        for op in ["feq", "fne", "flt", "fle", "fgt", "fge"] {
            let known = b.to_bits();
            let text = format!(
                "export f0\nfunc f0 \"two\" (float, float) -> (int, bool, bool, int, float) {{\nb0(v0: float, v1: float):\n  v2 = float {known:#x}
  v3 = {op} v0, v1\n  v4 = {op} v2, v0\n  v5 = int 7\n  v6 = int 8\n  v7 = {op} v0, v2\n  v8 = not v7\n  v9 = select v8, v5, v6\n  v10 = {op} v1, v0
  v11 = select v10, v0, v1\n  v12 = {op} v0, v1\n  br v12, b1, b2\nb1:\n  v13 = int 0\n  ret v13, v3, v4, v9, v11\nb2:\n  v14 = int 0\n  ret v14, v4, v3, v9, v0\n}}\n"
            );
            check_floats(&text, &floats, b);
        }
    }
}

fn check_floats(text: &str, floats: &[f64], b: f64) {
    let module = parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let loaded = Loaded::new(tanda_x64::compile(&module));
    for a in floats {
        assert_eq!(compare(&module, &loaded, 0, &[a.to_bits(), b.to_bits()]), Ok(true), "{text}");
    }
}

/// The bodies above leave out some numbers of values, which the text form wants to be named.
fn renumbered(text: &str) -> String {
    let missing: Vec<String> = (0..9).filter(|n| !text.contains(&format!("v{n}"))).map(|n| format!("v{n}: int")).collect();
    if missing.is_empty() {
        return text.to_string();
    }
    text.replacen("{\n", &format!("{{\n  gone {}\n", missing.join(", ")), 1)
}

/// `lower` makes the branch that looks for 0 also where the number is known, so there is a division by 0 that nobody gets to.
#[test]
fn a_division_by_0_that_is_never_reached() {
    for op in ["div", "rem"] {
        let text = format!(
            "export f0\nfunc f0 \"by zero\" (int) -> (int, int) {{\nb0(v0: int):\n  v1 = int 0\n  v2 = eq v1, v1\n  br v2, b1, b2\nb1 cold:\n  v3 = int 1\n  ret v3, v1
b2:\n  v4 = {op} v0, v1\n  v5 = add v4, v0\n  ret v1, v5\n}}\n"
        );
        let module = parse(&text).unwrap();
        let loaded = Loaded::new(tanda_x64::compile(&module));
        assert_eq!(compare(&module, &loaded, 0, &[100]), Ok(true));
    }
}
