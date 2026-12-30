//! Modules of the IR as code that LLVM makes, next to the interpreter of the IR, with the small runtime of `ir::fake`: random ones, and
//! every operation on the numbers at the edges. Without `TANDA_CLANG`, the full path of a `clang`, it does nothing.
#![cfg(all(target_arch = "x86_64", any(target_os = "linux", windows)))]
#[path = "../../x64/tests/common/mod.rs"]
mod common;

use common::*;
use std::path::PathBuf;
use tanda_ir::fake::{self, Fake};
use tanda_ir::*;
use tanda_native::llvm::{find_clang, Library, CLANG};

fn clang() -> Option<PathBuf> {
    if std::env::var_os(CLANG).is_none() {
        println!("{CLANG} is not set: nothing was run");
        return None;
    }
    Some(find_clang(&[]).unwrap())
}

fn library(clang: &std::path::Path, module: &Module) -> Library {
    Library::new(module, tanda_native::llvm::how(false), clang, &[], None).unwrap_or_else(|e| panic!("{e}\n{}", print(module)))
}

/// Calls what stands at `exports[export]` and gives its results, the status first.
unsafe fn call(library: &Library, module: &Module, context: *mut u8, export: usize, args: &[u64]) -> Vec<u64> {
    let area = context.add(abi::AREA as usize).cast::<u64>();
    args.iter().enumerate().for_each(|(i, a)| area.add(i).write(*a));
    let code: unsafe extern "sysv64" fn(*mut u8) -> u64 = std::mem::transmute(library.export(export));
    let status = code(context);
    let results = module.funcs[module.exports[export] as usize].results.len();
    [status].into_iter().chain((0..results - 1).map(|i| area.add(i).read())).collect()
}

fn compare_llvm(module: &Module, library: &Library, func: usize, args: &[u64]) -> Result<bool, String> {
    compare_with(module, func, args, |context| unsafe { call(library, module, context, func, args) })
}

#[test]
fn programs_give_what_they_say() {
    let Some(clang) = clang() else { return };
    for (name, text) in fake::PROGRAMS {
        let mut module = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        export_all(&mut module);
        let library = library(&clang, &module);
        for case in fake::cases(text).unwrap() {
            let mut fake = Fake::new(&module, 1_000_000);
            let context = fake.context();
            let results = unsafe { call(&library, &module, context, case.func as usize, &case.args) };
            assert_eq!(results, case.results, "{name} {case:?}: {:?}", fake.error());
            assert_eq!((1_000_000 - fake.left(), fake.live()), (case.steps, 0), "{name} {case:?}: steps, and blocks that are left");
        }
    }
}

type Call = (usize, Vec<u64>);

/// `TANDA_MODULES=20000` tries more, `TANDA_SEED=5` only this one.
fn compare_many(make: fn(u64) -> (Module, Vec<Call>)) {
    let Some(clang) = clang() else { return };
    let number = |name: &str| std::env::var(name).ok().map(|n| n.parse::<u64>().expect("a number"));
    let (first, count) = number("TANDA_SEED").map_or((0, number("TANDA_MODULES").unwrap_or(100)), |seed| (seed, 1));
    let one = |seed: u64| {
        let (module, calls) = make(seed);
        verify(&module).unwrap_or_else(|e| panic!("seed {seed}: the module is wrong: {e}\n{}", print(&module)));
        let plain = library(&clang, &module);
        // And as programs are run, with functions inside of others and only the questions that are needed
        let mut new = module.clone();
        improve(&mut new, inline::Sizes { small: 100, growth: 600, itself: 1 }, |_| Some(1000));
        let improved = library(&clang, &new);
        let is_done = |(func, args): &Call| {
            for (which, library) in [(&module, &plain), (&new, &improved)] {
                match compare_llvm(&module, library, *func, args) {
                    Ok(true) => {}
                    Ok(false) => return 0,
                    Err(e) => panic!("seed {seed}: {e}\n{}", print(which)),
                }
            }
            1
        };
        (calls.iter().map(is_done).sum::<usize>(), calls.len())
    };
    let threads = 6;
    let part = |t: u64| (first..first + count).skip(t as usize).step_by(threads).map(one).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let all: Vec<(usize, usize)> = std::thread::scope(|s| {
        let parts: Vec<_> = (0..threads as u64).map(|t| s.spawn(move || part(t))).collect();
        parts.into_iter().map(|p| p.join().unwrap()).collect()
    });
    let (runs, calls) = all.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    println!("{runs} runs are the same, {} were too long", calls - runs);
    assert!(runs * 20 >= calls * 19);
}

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

#[test]
fn random_modules_do_what_the_interpreter_does() {
    compare_many(|seed| {
        let made = tanda_ir::random::module(seed, 3 + seed as usize % 25);
        (made.module, made.args.into_iter().take(3).map(|args| (0, args)).collect())
    });
}

/// A short constant is compared in the code and not by the runtime: every length up to and past the longest one, against the same text,
/// one that differs in one byte at each place, and ones that are shorter and longer.
#[test]
fn texts_are_compared_like_by_the_runtime() {
    let Some(clang) = clang() else { return };
    let lengths = [0, 1, 2, 3, 4, 5, 7, 8, 9, 12, 15, 16, 17, 24, 31, 32, 33, 40];
    let letters: Vec<u8> = (0..41).map(|i| b'a' + (i % 26) as u8).collect();
    let mut texts: Vec<Vec<u8>> = Vec::new();
    for n in lengths {
        let same = letters[..n].to_vec();
        for at in 0..n {
            let mut other = same.clone();
            other[at] ^= 0x80;
            texts.push(other);
        }
        texts.push(letters[..n + 1].to_vec());
        texts.push(same);
    }
    let quoted = |text: &[u8]| text.iter().map(|b| format!("\\x{b:02x}")).collect::<String>();
    let mut ir = String::from("block k0 text\n");
    for (i, text) in texts.iter().enumerate() {
        ir += &format!("static s{i} text k0 \"{}\"\n", quoted(text));
    }
    let exports: Vec<String> = (0..lengths.len()).map(|i| format!("f{i}")).collect();
    ir += &format!("export {}\n", exports.join(", "));
    // Function i compares a text that it is given with the constant of length i, on either side.
    for (i, n) in lengths.iter().enumerate() {
        let constant = texts.iter().position(|text| *text == letters[..*n]).unwrap();
        ir += &format!(
            "func f{i} \"f{i}\" (ptr) -> (int, bool, bool) {{\nb0(v0: ptr):\n  v1 = static s{constant}\n  v2 = rt text_equal(v0, v1)\n  \
             v3 = rt text_equal(v1, v0)\n  release v0\n  v4 = int 0\n  ret v4, v2, v3\n}}\n"
        );
    }
    // And one that gives the address of each of the others, since only the code knows where its constants are
    for i in 0..texts.len() {
        let f = lengths.len() + i;
        ir += &format!("export f{f}\nfunc f{f} \"s{i}\" () -> (int, ptr) {{\nb0:\n  v0 = static s{i}\n  v1 = int 0\n  ret v1, v0\n}}\n");
    }
    let module = parse(&ir).unwrap_or_else(|e| panic!("{e}\n{ir}"));
    verify(&module).unwrap();
    let library = library(&clang, &module);
    let mut fake = Fake::new(&module, 0);
    let context = fake.context();
    for (i, text) in texts.iter().enumerate() {
        let block = unsafe { call(&library, &module, context, lengths.len() + i, &[]) }[1];
        for (f, n) in lengths.iter().enumerate() {
            let want = u64::from(*text == letters[..*n]);
            let got = unsafe { call(&library, &module, context, f, &[block]) };
            assert_eq!(got, [0, want, want], "{text:?} against length {n}");
        }
    }
}

/// Zeros, infinities and NaNs of every sort: quiet and not, with a sign and without, with other bits in them
const FLOATS: [u64; 12] = [
    0,
    0x8000_0000_0000_0000,
    0x3ff0_0000_0000_0000,
    0xbff8_0000_0000_0000,
    0x7ff0_0000_0000_0000,
    0xfff0_0000_0000_0000,
    0x7ff8_0000_0000_0000,
    0xfff8_0000_0000_0000,
    0x7ff0_0000_0000_0001,
    0xfff0_0000_0000_0002,
    0x7fff_ffff_ffff_ffff,
    0x0000_0000_0000_0001,
];

/// With a NaN the bits are those of docs/ir.md, also where LLVM knows the sides and computes the result itself.
#[test]
fn floats_have_the_same_bits() {
    let Some(clang) = clang() else { return };
    let mut body = String::new();
    let mut next = 2;
    let mut results = Vec::new();
    let mut one = |line: String, is_float: bool, body: &mut String| {
        *body += &format!("  v{next} = {line}\n");
        next += 1;
        if is_float {
            *body += &format!("  v{next} = bits v{}\n", next - 1);
            next += 1;
        }
        results.push((next - 1, is_float));
        next - 1
    };
    for op in ["fadd", "fsub", "fmul", "fdiv", "feq", "fne", "flt", "fle", "fgt", "fge"] {
        let is_float = !matches!(op, "feq" | "fne" | "flt" | "fle" | "fgt" | "fge");
        one(format!("{op} v0, v1"), is_float, &mut body);
    }
    for op in ["fneg", "fabs", "fsqrt"] {
        one(format!("{op} v0"), true, &mut body);
    }
    let kinds: Vec<&str> = results.iter().map(|(_, is_float)| if *is_float { "int" } else { "bool" }).collect();
    let values: Vec<String> = results.iter().map(|(v, _)| format!("v{v}")).collect();
    let status = next;
    let ret = format!("  v{status} = int 0\n  ret v{status}, {}\n", values.join(", "));
    let head = format!("-> (int, {})", kinds.join(", "));
    // f0 gets the two sides, and each of the others knows them.
    let mut text = format!("export f0\nfunc f0 \"any\" (float, float) {head} {{\nb0(v0: float, v1: float):\n{body}{ret}}}\n");
    let pairs: Vec<(u64, u64)> = FLOATS.iter().flat_map(|a| FLOATS.iter().map(move |b| (*a, *b))).collect();
    for (i, (a, b)) in pairs.iter().enumerate() {
        text += &format!(
            "export f{f}\nfunc f{f} \"known\" () {head} {{\nb0:\n  v0 = float {a:#018x}\n  v1 = float {b:#018x}\n{body}{ret}}}\n",
            f = i + 1
        );
    }
    let module = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    verify(&module).unwrap();
    let library = library(&clang, &module);
    for (i, (a, b)) in pairs.iter().enumerate() {
        assert_eq!(compare_llvm(&module, &library, 0, &[*a, *b]), Ok(true));
        let mut fake = Fake::new(&module, 0);
        let want = unsafe { tanda_ir::interp::Run::new(&module, fake::table()).unwrap().call(fake.context(), 0, &[*a, *b]) }.unwrap();
        let got = unsafe { call(&library, &module, fake.context(), i + 1, &[]) };
        assert_eq!(got, want, "{a:x} and {b:x}, which are known");
    }
}

/// The bits are made again only where they are seen, from sides that are results themselves, through blocks, parameters and memory.
#[test]
fn nans_of_long_ways_have_the_same_bits() {
    let Some(clang) = clang() else { return };
    let chain = "layout l0 8 { float @0 }\nblock k0 box l0\nexport f0
func f0 \"chain\" (float, float, float, bool) -> (int, float, float, int, int, float) {
b0(v0: float, v1: float, v2: float, v3: bool):
  v4 = fadd v0, v1
  v5 = fmul v2, v4
  v6 = fsqrt v5
  v7 = fsub v6, v4
  v8 = flt v7, v4
  br v3, b1(v5, v4), b2
b1(v9: float, v10: float):
  v11 = fdiv v9, v10
  v12 = fmul v11, v7
  jump b3(v12, v5)
b2:
  v13 = select v8, v7, v6
  jump b3(v13, v6)
b3(v14: float, v15: float):
  v16 = fadd v15, v14
  v17 = fmul v16, v7
  v18 = int 0
  v19 = rt block_new(v18)
  store.float v19 + 16, v17
  v20 = load.int v19 + 16
  release v19
  v21 = fneg v16
  v22 = bits v21
  v23 = int 0
  ret v23, v14, v16, v20, v22, v7
}
";
    let module = parse(chain).unwrap_or_else(|e| panic!("{e}"));
    verify(&module).unwrap();
    let library = library(&clang, &module);
    for a in FLOATS {
        for b in FLOATS {
            for c in FLOATS {
                for way in [0, 1] {
                    let args = [a, b, c, way];
                    assert_eq!(compare_llvm(&module, &library, 0, &args), Ok(true), "{args:x?}");
                }
            }
        }
    }
}

/// What LLVM does with its own operations on floats and would give a NaN other bits: a side that comes from memory changes places with
/// one in a register, `a - -b` becomes `a + b`, and `x * 1`, `x / 1`, `x - 0` and `x + -0` become `x`, which would stay loud.
#[test]
fn no_shortcut_changes_a_nan() {
    let Some(clang) = clang() else { return };
    let ops = [
        "fadd v4, v1",
        "fmul v4, v1",
        "fadd v1, v4",
        "fsub v0, v5",
        "fadd v0, v5",
        "fmul v0, v7",
        "fmul v7, v0",
        "fdiv v0, v7",
        "fsub v0, v8",
        "fadd v0, v9",
        "fdiv v0, v0",
        "fsub v0, v0",
    ];
    let mut body = String::from(
        "  v2 = int 0\n  v3 = rt block_new(v2)\n  store.float v3 + 16, v0\n  v4 = load.float v3 + 16\n  release v3\n  v5 = fneg v1\n  \
         v6 = int 0\n  v7 = float 0x3ff0000000000000\n  v8 = float 0x0000000000000000\n  v9 = float 0x8000000000000000\n",
    );
    let mut next = 10;
    let mut results = Vec::new();
    for op in ops {
        body += &format!("  v{next} = {op}\n  v{} = bits v{next}\n", next + 1);
        results.push(format!("v{}", next + 1));
        next += 2;
    }
    let text = format!(
        "layout l0 8 {{ float @0 }}\nblock k0 box l0\nexport f0\nfunc f0 \"short\" (float, float) -> (int{}) {{\nb0(v0: float, v1: float):\n\
         {body}  ret v6, {}\n}}\n",
        ", int".repeat(ops.len()),
        results.join(", ")
    );
    let module = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    verify(&module).unwrap();
    let library = library(&clang, &module);
    for a in FLOATS {
        for b in FLOATS {
            assert_eq!(compare_llvm(&module, &library, 0, &[a, b]), Ok(true), "{a:x} and {b:x}");
        }
    }
}

/// The same module gives the same text, and nothing of a name or a constant gets into it as it is.
#[test]
fn the_text_holds_no_words_of_the_program() {
    let text = "block k0 text\nstatic s0 text k0 \"\\\"\\nmodule asm\"\nexport f0\nfunc f0 \"} module asm\" () -> (int, ptr) {\nb0:\n  v0 = int 0\n  v1 = static s0\n  ret v0, v1\n}\n";
    let module = parse(text).unwrap();
    let made = tanda_llvm::emit(&module, Default::default());
    assert!(!made.contains("asm\n") && !made.contains("module asm"), "{made}");
    assert_eq!(made, tanda_llvm::emit(&module, Default::default()));
}
