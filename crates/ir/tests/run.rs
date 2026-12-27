//! The interpreter: programs in files give what stands in them, and a broken promise is found.
#![cfg(target_arch = "x86_64")]
use tanda_ir::fake::{self, Fake};
use tanda_ir::interp::Run;
use tanda_ir::*;

#[test]
fn programs_give_what_they_say() {
    for (name, text) in fake::PROGRAMS {
        let module = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let run = Run::new(&module, fake::table()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let cases = fake::cases(text).unwrap();
        assert!(!cases.is_empty(), "{name}");
        for case in cases {
            let mut fake = Fake::new(&module, 1_000_000);
            let context = fake.context();
            let results = unsafe { run.call(context, case.func, &case.args) }.unwrap_or_else(|e| panic!("{name} {case:?}: {e}"));
            assert_eq!(results, case.results, "{name} {case:?}: {:?}", fake.error());
            assert_eq!((1_000_000 - fake.left(), fake.live()), (case.steps, 0), "{name} {case:?}: steps, and blocks that are left");
            assert_eq!(*fake.word(abi::DEPTH), 1000, "{name}");
        }
    }
}

/// The first function gets an int, a bool, a float and a ptr.
fn broken(body: &str, args: [u64; 3], ptr: Option<&[u8]>) -> String {
    let text = format!(
        "layout l0 8 {{ int @0 }}\nblock k0 list l0\nblock k1 box l0\nexport f0
func f0 \"f\" (int, bool, float, ptr) -> (int, int) {{\nb0(v0: int, v1: bool, v2: float, v3: ptr):\n{body}\n}}
func f1 \"g\" (ptr, int) -> (int) {{\nb0(v0: ptr, v1: int):\n  ret v1\n}}\n"
    );
    let module = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let mut run = Run::new(&module, fake::table()).unwrap();
    run.most = 1000;
    let mut fake = Fake::new(&module, 100);
    let list = ptr.map_or(0, |items| fake.list(0, items));
    let result = unsafe { run.call(fake.context(), 0, &[args[0], args[1], args[2], list]) };
    match result {
        Ok(results) => format!("ok {results:?}"),
        Err(e) => e,
    }
}

#[test]
fn promises_that_are_broken() {
    let min = i64::MIN as u64;
    let float = |x: f64| x.to_bits();
    for (body, args, want) in [
        ("  v4 = div v0, v0\n  ret v4, v4", [0, 0, 0], "f0 \"f\" b0, `v4 = div v0, v0`: this cannot be divided (v0 = 0, v0 = 0)"),
        ("  v4 = int -1\n  v5 = rem v0, v4\n  ret v5, v5", [min, 0, 0], "this cannot be divided"),
        ("  v4 = shl v0, v0\n  ret v0, v0", [64, 0, 0], "a shift is 0 to 63"),
        ("  v4 = sar v0, v0\n  ret v0, v0", [u64::MAX, 0, 0], "a shift is 0 to 63"),
        ("  v4 = toint v2\n  ret v0, v4", [0, 0, float(9223372036854775808.0)], "the Float does not fit into an Int"),
        ("  v4 = toint v2\n  ret v0, v4", [0, 0, float(f64::NAN)], "the Float does not fit into an Int"),
        ("  v4 = toint v2\n  ret v0, v4", [0, 0, float(-9223372036854775808.0)], "ok [0, 9223372036854775808]"),
        ("  v4 = load.int v3 + 32\n  ret v0, v4", [0, 0, 0], "null is no place in memory"),
        ("  trap", [0, 0, 0], "b0, `trap`: this cannot be reached, and it was"),
        ("  v4 = stepby v0\n  ret v0, v0", [u64::MAX, 0, 0], "a negative number of steps"),
        ("  v4 = int 5\n  ret v4, v4", [0, 0, 0], "`ret v4, v4`: the status is neither 0 nor 1"),
        ("  v4 = int 1\n  ret v4, v4", [0, 0, 0], "the status is 1, and another result is not 0"),
        ("  ret v0, v0", [0, 2, 0], "a bool is 0x2"),
        ("  jump b1\nb1:\n  jump b1", [0, 0, 0], "more than 1000 operations"),
        ("  v4 = context\n  v5 = callptr v4(v3, v0) -> (int)\n  ret v0, v0", [0, 0, 0], "is not the code of a function"),
        ("  v4 = func f1\n  v5 = callptr v4(v3) -> (int)\n  ret v0, v0", [0, 0, 0], "f1 \"g\" has other parameters or results"),
        ("  v4 = func f1\n  v5 = callptr v4(v3, v0) -> (int)\n  ret v5, v0", [0, 0, 0], "ok [0, 0]"),
        ("  v4 = rt look(v0, v0)\n  ret v0, v0", [0, 0, 0], "the runtime stopped: `look` is called, and 100 steps are left"),
        (
            "  v4 = rt savepoint()\n  ret v0, v0",
            [0, 0, 0],
            "`v4 = rt savepoint()`: the runtime stopped: the small runtime has not got this function",
        ),
    ] {
        let found = broken(body, args, None);
        assert!(found.contains(want), "{body}\ngives  {found}\nwanted {want}");
    }
    let list = Some(&[0u8; 24][..]);
    for (body, want) in [
        ("  release v3\n  ret v0, v0", "ok [0, 0]"),
        ("  release v3\n  release v3\n  ret v0, v0", "`release v3`: the block is freed already"),
        ("  release v3\n  retain v3\n  ret v0, v0", "`retain v3`: the block is freed already"),
        ("  release v3\n  v4 = load.ptr v3 + 32\n  v5 = load.int v4 + 0\n  ret v0, v5", "is no address"),
        ("  release v3\n  v4 = load.bool v3 + 32\n  ret v0, v0", "there is no bool, but 0xd5"),
        ("  v4 = int -1\n  store.tag v3 + 32, v4\n  ret v0, v0", "the tag needs more than 32 bits"),
        ("  v4 = load.int v3 + 36\n  ret v0, v0", "is no multiple of 8"),
        ("  v4 = load.tag v3 + 36\n  ret v0, v4", "ok [0, 0]"),
    ] {
        let found = broken(body, [0, 0, 0], list);
        assert!(found.contains(want), "{body}\ngives  {found}\nwanted {want}");
    }
}

/// Which NaN comes out is what the processor does with the operands in this order. The page promises it.
#[test]
fn floats_are_those_of_the_processor() {
    use std::arch::asm;
    let text = include_str!("floats.ir");
    let module = parse(text).unwrap();
    let run = Run::new(&module, fake::table()).unwrap();
    let mut fake = Fake::new(&module, 0);
    let mut numbers = [0.0, -0.0, 1.0, -1.5, f64::MAX, f64::MIN_POSITIVE, 5e-324, f64::INFINITY, -f64::INFINITY]
        .iter()
        .map(|x: &f64| x.to_bits())
        .collect::<Vec<_>>();
    numbers.extend([
        0x7ff8000000000000,
        0xfff8000000000000,
        0x7ff0000000000001,
        0xfff0000000000007,
        0x7fffffffffffffff,
        0xfffc0000000000aa,
    ]);
    for a in &numbers {
        for b in &numbers {
            let (mut add, mut sub, mut mul, mut div, mut root) =
                (f64::from_bits(*a), f64::from_bits(*a), f64::from_bits(*a), f64::from_bits(*a), 0.0f64);
            let (x, y) = (f64::from_bits(*a), f64::from_bits(*b));
            unsafe {
                asm!("addsd {0}, {5}", "subsd {1}, {5}", "mulsd {2}, {5}", "divsd {3}, {5}", "sqrtsd {4}, {6}",
                    inout(xmm_reg) add, inout(xmm_reg) sub, inout(xmm_reg) mul, inout(xmm_reg) div, inout(xmm_reg) root, in(xmm_reg) y, in(xmm_reg) x);
            }
            let results = unsafe { run.call(fake.context(), 1, &[*a, *b]) }.unwrap();
            let want = [0, add.to_bits(), sub.to_bits(), mul.to_bits(), div.to_bits(), a ^ (1 << 63), a & !(1 << 63), root.to_bits()];
            assert_eq!(results, want, "{a:#x} {b:#x}");
        }
    }
}

/// A function of the runtime that calls back the function value that it was given, and adds up what it gives for 0..n.
unsafe extern "sysv64-unwind" fn sum_of(context: *mut u8, block: u64, n: u64, _: u64, _: u64, _: u64) -> abi::Pair {
    let area = context.add(abi::AREA as usize).cast::<u64>();
    let mut sum = 0u64;
    for i in 0..n {
        area.write(block);
        area.add(1).write(i);
        let code = ((block + CODE as u64) as *const u64).read();
        if tanda_ir::interp::invoke(context, code) != 0 {
            return abi::Pair { a: 0, b: 0 };
        }
        sum = sum.wrapping_add(area.read());
    }
    abi::Pair { a: sum, b: 0 }
}
/// One that has no memory and no way to say so
unsafe extern "sysv64-unwind" fn give_up(_: *mut u8, _: u64, _: u64, _: u64, _: u64, _: u64) -> abi::Pair {
    std::panic::resume_unwind(Box::new(9))
}

#[test]
fn the_runtime_calls_back() {
    let module = |body: &str| {
        let text = format!(
            "layout l0 8 {{ int @0 }}\nblock k0 func l0
func f0 \"main\" (int) -> (int, int) {{\nb0(v0: int):\n  v1 = int 0\n  v2 = rt block_new(v1)\n  v3 = func f1\n  store.addr v2 + 16, v3\n  v4 = int 100\n  store.int v2 + 24, v4
  v5 = enter\n  v6, v7 = rt next_char(v2, v0)\n  leave\n  release v2\n  release v6\n  ret v1, v7\n}}
func f1 \"code\" (ptr, int) -> (int, int) {{\nb0(v0: ptr, v1: int):\n{body}\n}}\n"
        );
        parse(&text).unwrap()
    };
    let mut table = fake::table().to_vec();
    // `next_char` is the one with a ptr and an int. What it gives as a ptr has to be null.
    unsafe extern "sysv64-unwind" fn turned(c: *mut u8, a: u64, b: u64, _: u64, _: u64, _: u64) -> abi::Pair {
        abi::Pair { a: 0, b: sum_of(c, a, b, 0, 0, 0).a }
    }
    table[abi::find("next_char").unwrap() as usize] = turned;
    let good = module("  v2 = load.int v0 + 24\n  v3 = add v1, v2\n  v4 = int 0\n  v5 = enter\n  leave\n  ret v4, v3");
    let mut fake = Fake::new(&good, 0);
    let run = Run::new(&good, &table).unwrap();
    assert_eq!(unsafe { run.call(fake.context(), 0, &[5]) }, Ok(vec![0, 510]));
    assert_eq!((fake.live(), *fake.word(abi::DEPTH)), (0, 1000));

    let bad = module("  v2 = div v1, v1\n  v3 = int 0\n  ret v3, v2");
    let run = Run::new(&bad, &table).unwrap();
    let error = unsafe { run.call(Fake::new(&bad, 0).context(), 0, &[5]) }.unwrap_err();
    assert!(error.contains("f1 \"code\" b0, `v2 = div v1, v1`: this cannot be divided"), "{error}");

    table[abi::find("next_char").unwrap() as usize] = give_up;
    let run = Run::new(&good, &table).unwrap();
    let mut fake = Fake::new(&good, 0);
    assert_eq!(unsafe { run.call(fake.context(), 0, &[5]) }, Ok(vec![1, 0]));
    assert_eq!(*fake.word(abi::DEPTH), 1000);
}

/// `MODULES=100000 cargo test --release -p tanda-ir --test run random` makes more of them, `SEED=5` begins there.
#[test]
fn random_modules_keep_every_rule() {
    let number = |name: &str, usual: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(usual);
    let (first, count) = (number("SEED", 0), number("MODULES", 400));
    let (mut calls, mut failed, mut blocks, mut deep) = (0, 0, 0, 0);
    let mut words = std::collections::BTreeMap::new();
    for seed in first..first + count {
        let made = random::module(seed, 3 + seed as usize % 40);
        let module = &made.module;
        let show = |e: String| format!("seed {seed}: {e}\n{}", print(module));
        let mut run = Run::new(module, fake::table()).unwrap_or_else(|e| panic!("{}", show(e)));
        run.most = 1_000_000;
        assert!(parse(&print(module)).as_ref() == Ok(module), "seed {seed} is not read as it was printed");
        for word in print(module).split_whitespace() {
            *words.entry(word.to_string()).or_insert(0) += 1;
        }
        for (i, args) in made.args.iter().enumerate() {
            // A few get few steps or little depth, so that these ways are taken too.
            let mut fake = Fake::new(module, if i == 6 { 5 } else { 1_000_000 });
            *fake.word(abi::DEPTH) = if i == 7 { 1 } else { 1000 };
            let results = unsafe { run.call(fake.context(), 0, args) }.unwrap_or_else(|e| panic!("{}", show(e)));
            assert_eq!(fake.live(), 0, "{}", show(format!("blocks are left after {args:?}")));
            assert_eq!(*fake.word(abi::DEPTH), if i == 7 { 1 } else { 1000 });
            assert_eq!(results[0] == 1, fake.error().is_some(), "seed {seed} {args:?}");
            calls += 1;
            failed += results[0];
            blocks += fake.made();
            deep += fake.error().is_some_and(|e| e.0 == "too_deep") as usize;
        }
    }
    assert!(failed * 20 > calls && failed * 2 < calls, "{failed} of {calls} calls ended with an error");
    let forms = include_str!("forms.ir").lines().filter(|l| l.starts_with("  ")).map(|l| l.split(" = ").last().unwrap_or(l));
    let forms: std::collections::BTreeSet<&str> = forms.filter_map(|l| l.split_whitespace().next()).collect();
    let missing: Vec<_> = forms.iter().filter(|f| !words.contains_key(**f) && !["gone", "trap", "context"].contains(f)).collect();
    assert!(missing.is_empty(), "never made: {missing:?}");
    assert!(blocks > 0 && deep > 0, "{blocks} blocks, {deep} too deep");
}
