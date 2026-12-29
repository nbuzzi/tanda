//! The pass that asks nothing twice: what goes away, what has to stay, and that random modules do the same as before.
#![cfg(target_arch = "x86_64")]
use std::sync::OnceLock;
use tanda_ir::fake::{self, Fake};
use tanda_ir::interp::Run;
use tanda_ir::*;

/// Everything that can be seen of a call
#[derive(Debug, PartialEq)]
struct Seen {
    results: Vec<u64>,
    left: i64,
    depth: u64,
    printed: Vec<Vec<u64>>,
    error: Option<(&'static str, Vec<u64>)>,
    live: usize,
}

fn call(module: &Module, func: u32, args: &[u64], steps: i64, depth: u64) -> Result<Seen, String> {
    let mut run = Run::new(module, fake::table())?;
    run.most = 2_000_000;
    let mut fake = Fake::new(module, steps);
    *fake.word(abi::DEPTH) = depth;
    let results = unsafe { run.call(fake.context(), func, args) }?;
    let depth = *fake.word(abi::DEPTH);
    Ok(Seen { results, left: fake.left(), depth, printed: fake.printed().to_vec(), error: fake.error().cloned(), live: fake.live() })
}

fn size(module: &Module) -> usize {
    module.funcs.iter().flat_map(|f| &f.blocks).map(|b| b.insts.len() + 1).sum()
}

fn changed(module: &Module, name: &str) -> Module {
    let mut new = module.clone();
    fewer_checks(&mut new);
    if let Err(wrong) = verify_ownership(&new) {
        panic!("{name}:\n{wrong}\n{}--- before\n{}", print(&new), print(module));
    }
    assert_eq!(parse(&print(&new)).as_ref(), Ok(&new), "{name}");
    new
}

/// `MODULES=100000 cargo test --release -p tanda-ir --test checks random` makes more of them, `SEED=5` begins there.
#[test]
fn random_modules_do_the_same() {
    let number = |name: &str, usual: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(usual);
    let (first, count) = (number("SEED", 0), number("MODULES", 600));
    let (mut before, mut after) = (0, 0);
    for seed in first..first + count {
        let made = random::module(seed, 3 + seed as usize % 40);
        let new = changed(&made.module, &format!("seed {seed}"));
        (before, after) = (before + size(&made.module), after + size(&new));
        for args in &made.args {
            let whole = call(&made.module, 0, args, 1_000_000, 1000).unwrap();
            let steps = 1_000_000 - whole.left;
            // The end of the budget is seen at the same place, and so is the most depth.
            for (steps, depth) in [(1_000_000, 1000), (steps / 2, 1000), ((steps - 1).max(0), 1000), (3, 1000), (1_000_000, 1)] {
                let want = call(&made.module, 0, args, steps, depth);
                let found = call(&new, 0, args, steps, depth);
                assert_eq!(found, want, "seed {seed} {args:?}\n{}--- before\n{}", print(&new), print(&made.module));
            }
        }
    }
    assert!(after * 100 < before * 95, "{after} of {before} operations are left");
}

#[test]
fn programs_do_the_same() {
    for (name, text) in fake::PROGRAMS {
        let new = changed(&parse(text).unwrap(), name);
        for case in fake::cases(text).unwrap() {
            let seen = call(&new, case.func, &case.args, 1_000_000, 1000).unwrap();
            assert_eq!((&seen.results, 1_000_000 - seen.left, seen.live), (&case.results, case.steps, 0), "{name} {case:?}");
        }
    }
}

/// The text of `f0` after the pass. It gets a list of pairs of an Int and a Float, two numbers, and a list of such lists; `|` stands for a
/// new line. What `f1` and `f2` do is not known: `f2` is the code of a function value.
fn after(body: &str) -> String {
    let body = in_order(&body.split('|').map(|l| format!("{}\n", l.trim())).collect::<String>());
    let text = format!(
        "layout l0 16 {{ int @0 float @8 }}\nlayout l1 8 {{ ptr @0 }}\nblock k0 list l0\nblock k1 list l1\nexport f0
func f0 \"f\" (ptr, int, int, ptr) -> (int, int) {{\nb0(v0: ptr, v1: int, v2: int, v3: ptr):\n{body}}}
func f1 \"g\" (ptr) -> (int) {{\nb0(v0: ptr):\nrelease v0\nv1 = int 0\nret v1\n}}
func f2 \"h\" (ptr, int) -> (int, ptr) {{\nb0(v0: ptr, v1: int):\nv2 = int 0\nv3 = null\nv4 = func f2\nret v2, v3\n}}\n"
    );
    let module = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    verify_ownership(&module).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let new = changed(&module, body.as_str());
    let mut out = String::new();
    print_func(&new, 0, &new.funcs[0], &mut out);
    out
}

/// The same with values that are numbered as they appear, after the four that the function gets
fn in_order(body: &str) -> String {
    let mut names = vec!["0", "1", "2", "3"];
    let mut parts = body.split('v');
    let mut out = parts.next().unwrap_or("").to_string();
    for part in parts {
        let end = part.find(|c: char| !c.is_ascii_digit()).unwrap_or(part.len());
        let (name, rest) = part.split_at(end);
        out.push('v');
        // A `v` inside of a word
        if !name.is_empty() {
            let at = names.iter().position(|n| *n == name).unwrap_or(names.len());
            if at == names.len() {
                names.push(name);
            }
            out += &at.to_string();
        }
        out += rest;
    }
    out
}

fn count(text: &str, what: &str) -> usize {
    text.matches(what).count()
}

/// Looks whether the list in `vN` has one reference, and gives one that has as the parameter of the block after it.
fn own(from: u32, list: u32, block: u32) -> String {
    let [a, b, c, d, e] = std::array::from_fn(|i| from + i as u32);
    let (bad, next) = (block, block + 1);
    format!(
        "v{a} = load.int v{list} + 0|v{b} = int 1|v{c} = eq v{a}, v{b}|br v{c}, b{next}(v{list}), b{bad}|b{bad} cold:|\
         v{d} = rt list_own(v{list})|jump b{next}(v{d})|b{next}(v{e}: ptr):|"
    )
}

const END: &str = "release v3|v90 = int 0|ret v90, v90";

#[test]
fn a_list_that_was_made_the_own_one_stays_it() {
    let (first, second) = (own(10, 0, 1), own(20, 14, 3));
    let both = after(&format!(
        "{first}v15 = load.int v14 + 16|{second}v25 = load.int v24 + 16|v26 = add v15, v25|store.int v24 + 16, v26|release v24|{END}"
    ));
    assert_eq!((count(&both, "list_own"), count(&both, "+ 16\n"), count(&both, " + 0\n")), (1, 1, 1), "{both}");
    // The copy has the length of the old one.
    let length =
        after(&format!("v9 = load.int v0 + 16|{first}v15 = load.int v14 + 16|v16 = add v9, v15|store.int v14 + 16, v16|release v14|{END}"));
    assert_eq!(count(&length, "+ 16\n"), 1, "{length}");
    for between in [
        // Somebody else has it from here on.
        "retain v14|v30 = call f1(v14)",
        // It lies in a list, and whoever gets that one may keep what is in it.
        "v31 = load.ptr v3 + 32|retain v31|v32 = func f2|v33, v34 = callptr v32(v3, v1) -> (int, ptr)|release v34|release v31",
    ] {
        let text = after(&format!("{first}{between}|{second}store.int v24 + 16, v1|release v24|{END}"));
        assert_eq!(count(&text, "list_own"), 2, "{between}\n{text}");
    }
    // What only counts steps, frees something else, or was loaded from another place changes nothing about it.
    for between in ["v30 = step 1", "v30 = load.ptr v3 + 32|retain v30|release v30", "v30 = int 0|v31 = rt list_new(v30, v30)|release v31"]
    {
        let text = after(&format!("{first}{between}|{second}store.int v24 + 16, v1|release v24|{END}"));
        assert_eq!(count(&text, "list_own"), 1, "{between}\n{text}");
    }
}

#[test]
fn what_is_stored_is_known_and_what_it_may_reach_is_not() {
    let start = format!(
        "{}v15 = load.int v14 + 16|v16 = ult v1, v15|br v16, b4, b3|b3:|trap|b4:|v17 = ult v2, v15|br v17, b5, b3|b5:|",
        own(10, 0, 1)
    );
    let with = |body: &str| after(&format!("{start}{body}|release v14|release v3|v90 = int 0|ret v90, v80"));
    // The other part of an item, whichever item it is, and the length stay as they are.
    let text = with("v20 = item v14, v1, 16 + 32|v21 = item v14, v2, 16 + 32|v22 = load.int v20 + 0|v23 = float 0x0|store.float v21 + 8, v23|v24 = load.int v20 + 0|v25 = load.int v14 + 16|v26 = add v22, v24|v80 = add v26, v25");
    assert_eq!((count(&text, "= load.int v"), count(&text, "+ 16\n")), (3, 1), "{text}");
    // The same part may be the same item.
    let text = with("v20 = item v14, v1, 16 + 32|v21 = item v14, v2, 16 + 32|v22 = load.int v20 + 0|store.int v21 + 0, v1|v24 = load.int v20 + 0|v80 = add v22, v24");
    assert_eq!(count(&text, "= load.int v"), 4, "{text}");
    // What was just stored there needs no load.
    let text = with("v20 = item v14, v1, 16 + 32|store.int v20 + 0, v2|v80 = load.int v20 + 0");
    assert!(count(&text, "= load.int v") == 2 && text.contains("ret v") && text.contains(", v2\n}"), "{text}");
}

/// `for i in 0..xs.len() { xs[i] ... }` never asks whether `i` is there, and still does when the loop begins below 0 or the list is another.
#[test]
fn an_index_that_the_loop_has_looked_at() {
    let with = |from: &str, other: &str| {
        after(&format!(
            "v9 = int {from}|v10 = load.int v0 + 16|v11 = int 0|jump b1(v9, v11)|b1(v12: int, v13: int):|v14 = lt v12, v10|br v14, b2, b6|\
             b2:|v15 = load.int {other} + 16|v16 = ult v12, v15|br v16, b4(v12), b3|\
             b3 cold:|v17 = add v12, v15|v18 = ult v17, v15|br v18, b4(v17), b5|b4(v20: int):|v21 = item {other}, v20, 16 + 32|v22 = load.int v21 + 0|\
             v23 = add v13, v22|v24 = int 1|v25 = add v12, v24|jump b1(v25, v23)|b5 cold:|v30 = int 5|v31 = rt fail_index(v12, v15, v30)|\
             release v0|release v3|v32 = int 0|ret v31, v32|b6:|release v0|release v3|v90 = int 0|ret v90, v13"
        ))
    };
    let good = with("0", "v0");
    assert_eq!((count(&good, "ult"), count(&good, "+ 16\n"), count(&good, "fail_index")), (0, 1, 0), "{good}");
    for (from, other) in [("-1", "v0"), ("0", "v3")] {
        // A list of lists has items of another size, but nobody looks at that here.
        let text = with(from, other);
        assert!(count(&text, "ult") == 2 && count(&text, "fail_index") == 1, "{from} {other}\n{text}");
    }
}

/// A sum that did fit once does so again, and one that nobody looked at does not.
#[test]
fn sums_that_fit() {
    let looked = after("release v0|v10, v11 = add.over v1, v2|br v11, b1, b2|b1 cold:|release v3|v12 = int 1|v13 = int 0|ret v12, v13|b2:|v14, v15 = add.over v1, v2|br v15, b1, b3|b3:|release v3|v90 = int 0|ret v90, v14");
    assert_eq!(count(&looked, "add.over"), 1, "{looked}");
    let not = after("release v0|release v3|v10, v11 = add.over v1, v2|v12, v13 = add.over v1, v2|br v13, b1, b2|b1 cold:|v14 = int 1|v15 = int 0|ret v14, v15|b2:|v90 = int 0|ret v90, v10");
    assert_eq!((count(&not, "add.over"), count(&not, "br v")), (2, 1), "{not}");
}

/// A function that is far too large for a list of what is known at each block is left as it is, and one of some thousand blocks is quick.
#[test]
fn large_functions() {
    static TEXT: OnceLock<String> = OnceLock::new();
    let text = TEXT.get_or_init(|| {
        let mut body = String::new();
        let mut last = 1;
        for b in 0..4000 {
            let (sum, flag) = (2 + 2 * b, 3 + 2 * b);
            body += &format!("v{sum}, v{flag} = add.over v{last}, v0\nbr v{flag}, b{}, b{}\nb{}:\n", 4001, b + 1, b + 1);
            last = sum;
        }
        format!("export f0\nfunc f0 \"f\" (int, int) -> (int, int) {{\nb0(v0: int, v1: int):\n{body}v9000 = int 0\nret v9000, v{last}\nb4001 cold:\nv9001 = int 1\nv9002 = int 0\nret v9001, v9002\n}}\n")
    });
    let text = text.replace("v9000", "v8002").replace("v9001", "v8003").replace("v9002", "v8004");
    let module = parse(&text).unwrap();
    assert_eq!(size(&changed(&module, "large")), size(&module));
}

#[test]
fn nested_loop_outer_index_eliminates_ult() {
    let text = r#"
export f0
func f0 "main" (ptr) -> (int, int) {
b0(v0: ptr):
  v1 = int 0
  v2 = int 5
  jump b1(v1)
b1(v3: int):
  v4 = lt v3, v2
  br v4, b2, b9
b2:
  v5 = int 1
  v6, v7 = add.over v3, v5
  br v7, b8, b3
b3:
  jump b4(v6)
b4(v8: int):
  v9 = lt v8, v2
  br v9, b5, b7
b5:
  v10 = ult v3, v2
  br v10, b6, b8
b6:
  v11 = add v8, v5
  jump b4(v11)
b7:
  v12 = add v3, v5
  jump b1(v12)
b8 cold:
  v13 = int 1
  ret v13, v1
b9:
  v14 = int 0
  ret v14, v1
}
"#;
    let mut module = tanda_ir::parse(text).unwrap();
    fewer_checks(&mut module);
    let out = tanda_ir::print(&module);
    assert!(!out.contains("ult v3"), "outer loop index bounds check should be eliminated:\n{out}");
}

/// Each loop used to wait for the one before it, one round each, so that in a function with a few loops the rounds ran out and nothing in it
/// was known: every index was asked about, and every length was loaded again. A loop up to a number was the worst: what comes after it is
/// not reached at all until its counter is no number any more.
#[test]
fn many_loops_one_after_the_other_are_all_looked_at() {
    for limit in ["load.int v0 + 16", "int 10"] {
        let mut body = String::from("v9 = int 0|v8 = load.int v0 + 16|");
        let mut sum = "v9".to_string();
        for k in 0..30 {
            let [from, end, i, total, more, len, inside, past, again, at, item, x, next, one, ran, five, status, zero] =
                std::array::from_fn(|n| format!("v{}", 100 * (k + 1) + n));
            let [head, b2, b3, b4, b5, b6] = std::array::from_fn(|n| format!("b{}", 6 * k + n + 1));
            body += &format!(
                "{from} = int 0|{end} = {limit}|jump {head}({from}, {sum})|{head}({i}: int, {total}: int):|{more} = lt {i}, {end}|\
                 br {more}, {b2}, {b6}|{b2}:|{len} = load.int v0 + 16|{inside} = ult {i}, {len}|br {inside}, {b4}({i}), {b3}|\
                 {b3} cold:|{past} = add {i}, {len}|{again} = ult {past}, {len}|br {again}, {b4}({past}), {b5}|{b4}({at}: int):|\
                 {item} = item v0, {at}, 16 + 32|{x} = load.int {item} + 0|{next} = add {total}, {x}|{one} = int 1|{ran} = add {i}, {one}|\
                 jump {head}({ran}, {next})|{b5} cold:|{five} = int 5|{status} = rt fail_index({i}, {len}, {five})|release v0|release v3|\
                 {zero} = int 0|ret {status}, {zero}|{b6}:|"
            );
            sum = total;
        }
        body += &format!("release v0|release v3|v90 = int 0|ret v90, {sum}");
        let text = after(&body);
        assert_eq!(count(&text, "+ 16\n"), 1, "{limit}\n{text}");
        if limit.starts_with("load") {
            assert_eq!((count(&text, "ult"), count(&text, "fail_index")), (0, 0), "{text}");
        }
    }
}

/// A list that a loop writes to has one reference on every turn, also when the loop counts up to a number.
#[test]
fn a_list_that_a_counting_loop_changes_stays_the_own_one() {
    let body = format!(
        "v9 = int 0|v10 = int 8|v11 = rt list_new(v9, v10)|jump b1(v9, v11)|b1(v12: int, v13: ptr):|v14 = int 10|v15 = lt v12, v14|\
         br v15, b2, b5|b2:|{}v30 = int 1|v31 = add v12, v30|jump b1(v31, v24)|b5:|release v13|release v3|v90 = int 0|release v0|ret v90, v90",
        own(20, 13, 3)
    );
    let text = after(&body);
    assert_eq!(count(&text, "list_own"), 0, "{text}");
}
