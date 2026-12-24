//! The random programs of `crates/vm/tests/compare.rs`
use crate::machine::{common::Memory, make, text_of};
use crate::{lowered, roomy, same_as, words};
use tanda_vm::Limits;

fn number(name: &str, other: u64) -> u64 {
    std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(other)
}

/// True when the program has a value. The limits are those of the test that made these programs.
fn one(seed: u64) -> Result<bool, String> {
    let program = make(seed);
    let told = |e: String| format!("seed {seed}\n{}\n{e}", text_of(&program));
    let mine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lowered(&program)));
    let mine = mine.unwrap_or_else(|p| Err(format!("lowering fell over: {}", words(p)))).map_err(told)?;
    let depth = if seed.is_multiple_of(4) { 1 + seed as usize / 4 % 5 } else { 1000 };
    let free = Limits { depth, steps: 1_000_000, ..Limits::default() };
    let both = |limits: &Limits| {
        let did = |host: Memory| format!("{:?} {:?} {:?}", host.printed.lock(), host.writes.lock(), host.rollbacks);
        same_as(&mine, &program, limits, &Memory::default, &did).map_err(|e| told(format!("{limits:?}\n{e}")))
    };
    let (end, steps) = both(&free)?;
    for fewer in [0, 1, 1 + seed % steps.max(1)] {
        if let Some(steps) = steps.checked_sub(fewer) {
            both(&Limits { steps, ..free })?;
        }
    }
    Ok(end.is_ok())
}

#[test]
fn random_programs() {
    let (count, first) = (number("PROGRAMS", 4000), number("SEED", 1));
    let show = number("SHOW", 3) as usize;
    let mut wrong: Vec<String> = vec![];
    let mut good = 0;
    roomy(|| {
        for seed in first..first + count {
            match one(seed) {
                Ok(value) => good += u64::from(value),
                Err(e) => wrong.push(e),
            }
        }
    });
    println!("{good} of {count} with a value");
    wrong.sort_by_key(String::len);
    let first: Vec<_> = wrong.iter().take(show).cloned().collect();
    assert!(wrong.is_empty(), "{} of {count} differ\n{}", wrong.len(), first.join("\n\n"));
    assert!(good > count / 4);
}
