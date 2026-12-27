//! What `inline` and `depth` make of a module does the same as before: results, steps, errors, what is left of the depth, and blocks.
#![cfg(target_arch = "x86_64")]
use tanda_ir::fake::{self, Fake};
use tanda_ir::interp::Run;
use tanda_ir::random;
use tanda_ir::*;

/// Everything that can be seen of a run, or None when it took too long
fn seen(module: &Module, args: &[u64], steps: i64, depth: usize) -> Option<String> {
    let mut fake = Fake::new(module, steps);
    *fake.word(abi::DEPTH) = depth as u64;
    let mut run = Run::new(module, fake::table()).unwrap();
    run.most = 200_000;
    let end = unsafe { run.call(fake.context(), 0, args) };
    match end {
        Err(e) if e.contains("operations") => None,
        Err(e) => panic!("{e}\n{}", print(module)),
        Ok(results) => {
            let (left, after) = (fake.left(), *fake.word(abi::DEPTH));
            Some(format!(
                "{results:x?} {:?} {:x?} left {left}, depth {after}, {} blocks, {}",
                fake.error(),
                fake.printed(),
                fake.made(),
                fake.live()
            ))
        }
    }
}

fn check(module: &Module) {
    verify(module).and_then(|_| verify_ownership(module)).unwrap_or_else(|e| panic!("{e}\n{}", print(module)));
}

fn count(module: &Module, is: impl Fn(&Op) -> bool) -> usize {
    module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts).filter(|inst| is(&inst.op)).count()
}

/// `TANDA_MODULES=200000` tries more.
#[test]
fn random_modules_stay_the_same() {
    let modules = std::env::var("TANDA_MODULES").map_or(1500, |n| n.parse().unwrap());
    let small = inline::Sizes { small: 150, growth: 1000, itself: 2 };
    let (mut fewer, mut less, mut ran) = (0, 0, 0);
    for seed in 0..modules {
        let made = random::module(seed, 2 + seed as usize % 20);
        let depth = [1000, 1, 2, 3, 0][seed as usize % 5];
        let mut new = made.module.clone();
        let calls = |m: &Module| count(m, |op| matches!(op, Op::Call(..)));
        let asks = |m: &Module| m.funcs.iter().flat_map(|f| &f.blocks).filter(|b| matches!(b.end, End::Branch(..))).count();
        let mut before = 0;
        improve(&mut new, if seed % 3 == 0 { inline::Sizes::default() } else { small }, |inlined| {
            check(inlined);
            fewer += usize::from(calls(inlined) < calls(&made.module));
            before = asks(inlined);
            (seed % 2 == 0).then_some(depth)
        });
        less += usize::from(asks(&new) < before);
        check(&new);
        for args in made.args.iter().take(3) {
            for steps in [1_000_000, 7, 20] {
                let want = seen(&made.module, args, steps, depth);
                let found = seen(&new, args, steps, depth);
                if want.is_some() && found.is_some() {
                    ran += 1;
                    assert_eq!(found, want, "seed {seed}, {steps} steps, {depth} deep\n{}\n{}", print(&made.module), print(&new));
                }
            }
        }
    }
    println!("{fewer} have fewer calls, {less} ask less, {ran} runs are the same");
    assert!(fewer * 4 > modules as usize && less * 20 > modules as usize && ran > 5 * modules as usize);
}

#[test]
fn programs_stay_the_same() {
    for (name, text) in fake::PROGRAMS {
        let before = parse(text).unwrap();
        let mut module = before.clone();
        improve(&mut module, inline::Sizes::default(), |_| None);
        check(&module);
        let run = Run::new(&module, fake::table()).unwrap();
        for case in fake::cases(text).unwrap().into_iter().filter(|c| module.exports.contains(&c.func)) {
            let mut fake = Fake::new(&module, 1_000_000);
            let results = unsafe { run.call(fake.context(), case.func, &case.args) }.unwrap_or_else(|e| panic!("{name} {case:?}: {e}"));
            assert_eq!((results, 1_000_000 - fake.left(), fake.live()), (case.results, case.steps, 0), "{name}");
        }
    }
}
