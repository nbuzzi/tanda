//! Every form of every instruction, with every register, against the bytes of a known assembler: the one of LLVM, which is inside of rustc.
//! The test writes the instructions as text, lets rustc make an object file of it, and compares the bytes. Only this test uses it.
#![cfg(any(windows, target_os = "linux"))]
use std::fmt::Write;
use std::path::Path;
use std::process::Command;
use tanda_x64::encode::*;

const R64: [&str; 16] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
const R32: [&str; 16] =
    ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d", "r15d"];
const R8B: [&str; 16] = ["al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil", "r8b", "r9b", "r10b", "r11b", "r12b", "r13b", "r14b", "r15b"];
const CC: [&str; 16] = ["o", "no", "b", "ae", "e", "ne", "be", "a", "s", "ns", "p", "np", "l", "ge", "le", "g"];

/// What the distance to data is in this test
const FAR: i32 = 0x12345;

#[derive(Default)]
struct Pairs {
    text: String,
    code: Code,
    /// Where each line begins in our bytes
    lines: Vec<(usize, String)>,
}

impl Pairs {
    fn add(&mut self, text: String, write: impl FnOnce(&mut Code)) {
        self.lines.push((self.code.bytes.len(), text.clone()));
        writeln!(self.text, "{text}").unwrap();
        write(&mut self.code);
        for rel in std::mem::take(&mut self.code.rels) {
            // The end of the instruction is where the tail says.
            assert_eq!(self.code.bytes.len() as u32, rel.at + rel.tail, "{text}");
            let at = rel.at as usize;
            self.code.bytes[at..at + 4].copy_from_slice(&(FAR + rel.plus).to_le_bytes());
        }
    }
}

fn x(r: u8) -> String {
    format!("xmm{r}")
}

fn addr(a: Addr) -> String {
    let base = match a.base {
        Base::Reg(r) => R64[r as usize].to_string(),
        Base::Rip(_) => return format!("[rip + {}]", FAR + a.at),
        Base::None => String::new(),
    };
    let index = a.index.map(|(r, scale)| format!("{}*{scale}", R64[r as usize]));
    let parts: Vec<String> = [Some(base).filter(|b| !b.is_empty()), index].into_iter().flatten().collect();
    format!("[{} + {}]", parts.join(" + "), a.at)
}

/// Addresses of every shape: each register as base and as index, each scale, and distances of each size.
fn addrs() -> Vec<Addr> {
    let mut all = vec![];
    for base in 0..16 {
        for at in [0, 8, -128, 127, 128, -129, i32::MAX, i32::MIN] {
            all.push(Addr { base: Base::Reg(base), index: None, at });
        }
        for index in (0..16).filter(|i| *i != RSP) {
            for (scale, at) in [(1, 0), (2, 1), (4, -200), (8, 32)] {
                // rbp without a distance is the special one, so all pairs are there with and without.
                all.push(Addr { base: Base::Reg(base), index: Some((index, scale)), at });
            }
            all.push(Addr { base: Base::Reg(base), index: Some((index, 8)), at: 0 });
        }
    }
    for index in (0..16).filter(|i| *i != RSP) {
        for scale in [2, 4, 8] {
            all.push(Addr { base: Base::None, index: Some((index, scale)), at: 64 });
        }
    }
    all.push(Addr { base: Base::Rip(Goal::Data(0)), index: None, at: 0 });
    all.push(Addr { base: Base::Rip(Goal::Data(0)), index: None, at: -8 });
    all
}

/// A few addresses that need every kind of bytes, for the instructions that differ only in their name.
fn some_addrs() -> Vec<Addr> {
    let reg = |r, at| Addr { base: Base::Reg(r), index: None, at };
    let pair = |r, i, scale, at| Addr { base: Base::Reg(r), index: Some((i, scale)), at };
    let mut all: Vec<Addr> = (0..16).map(|r| reg(r, 0)).collect();
    all.extend([reg(RSP, 40), reg(R12, 4000), reg(RBP, -8), reg(R13, 0), pair(R13, R12, 8, 0), pair(RAX, R9, 2, 1000)]);
    all.extend([pair(R8, RCX, 1, 16), Addr { base: Base::Rip(Goal::Data(0)), index: None, at: 16 }]);
    all
}

fn everything() -> Pairs {
    let mut p = Pairs::default();
    let regs = || (0..16u8).flat_map(|a| (0..16u8).map(move |b| (a, b)));
    let ints = [0, 1, -1, 127, -128, 128, -129, 65536, i32::MAX, i32::MIN];
    let alus = [(Alu::Add, "add"), (Alu::Or, "or"), (Alu::And, "and"), (Alu::Sub, "sub"), (Alu::Xor, "xor"), (Alu::Cmp, "cmp")];

    // The addresses, with each kind of register beside them
    for a in addrs() {
        let text = addr(a);
        for r in [RAX, RSP, RDI, R13] {
            p.add(format!("mov {}, qword ptr {text}", R64[r as usize]), |c| c.load(Size::B8, r, a));
        }
        p.add(format!("lea r9, {text}"), |c| c.lea(R9, a));
        p.add(format!("movsd xmm11, qword ptr {text}"), |c| c.fload(11, a));
    }

    // Two registers
    for (a, b) in regs() {
        let (a6, b6, a3, b3) = (R64[a as usize], R64[b as usize], R32[a as usize], R32[b as usize]);
        for (op, name) in alus {
            p.add(format!("{name} {a6}, {b6}"), |c| c.alu(op, true, a, Rm::Reg(b)));
            p.add(format!("{name} {a3}, {b3}"), |c| c.alu(op, false, a, Rm::Reg(b)));
        }
        p.add(format!("test {a6}, {b6}"), |c| c.test(true, Rm::Reg(a), b));
        p.add(format!("test {a3}, {b3}"), |c| c.test(false, Rm::Reg(a), b));
        p.add(format!("mov {a6}, {b6}"), |c| c.mov(a, b));
        p.add(format!("mov {a3}, {b3}"), |c| c.mov32(a, b));
        p.add(format!("movzx {a3}, {}", R8B[b as usize]), |c| c.extend(a, b));
        // With rax there is a shorter form, and nobody needs it.
        if a != RAX && b != RAX {
            p.add(format!("xchg {a6}, {b6}"), |c| c.xchg(a, b));
        }
        p.add(format!("imul {a6}, {b6}"), |c| c.imul(a, Rm::Reg(b)));
        for x in ints {
            p.add(format!("imul {a6}, {b6}, {x}"), |c| c.imul_int(a, Rm::Reg(b), x));
        }
        for cc in CCS {
            p.add(format!("cmov{} {a6}, {b6}", CC[cc as usize]), |c| c.cmov(cc, a, Rm::Reg(b)));
        }
        let (fa, fb) = (x(a), x(b));
        p.add(format!("movaps {fa}, {fb}"), |c| c.fmov(a, b));
        for (op, name) in SSE {
            p.add(format!("{name} {fa}, {fb}"), |c| c.fbin(op, a, Rm::Reg(b)));
        }
        p.add(format!("ucomisd {fa}, {fb}"), |c| c.fcmp(a, Rm::Reg(b)));
        p.add(format!("xorps {fa}, {fb}"), |c| c.fxor(a, Rm::Reg(b)));
        p.add(format!("andps {fa}, {fb}"), |c| c.fand(a, Rm::Reg(b)));
        p.add(format!("movq {fa}, {b6}"), |c| c.bits_to_float(a, b));
        p.add(format!("movq {a6}, {fb}"), |c| c.float_to_bits(a, b));
        p.add(format!("cvtsi2sd {fa}, {b6}"), |c| c.int_to_float(a, Rm::Reg(b)));
        p.add(format!("cvttsd2si {a6}, {fb}"), |c| c.float_to_int(a, Rm::Reg(b)));
    }

    // One register
    for r in 0..16u8 {
        let (r6, r3, r1) = (R64[r as usize], R32[r as usize], R8B[r as usize]);
        for i in ints {
            for (op, name) in alus {
                p.add(format!("{name} {r6}, {i}"), |c| c.alu_int(op, true, Rm::Reg(r), i));
                p.add(format!("{name} {r3}, {i}"), |c| c.alu_int(op, false, Rm::Reg(r), i));
            }
            p.add(format!("test {r6}, {i}"), |c| c.test_int(true, Rm::Reg(r), i));
            p.add(format!("test {r3}, {i}"), |c| c.test_int(false, Rm::Reg(r), i));
        }
        for i in [0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff] {
            p.add(format!("mov {r3}, {i}"), |c| c.mov_int(r, i));
        }
        for i in [-1, -128, i32::MIN as i64] {
            p.add(format!("mov {r6}, {i}"), |c| c.mov_int(r, i));
        }
        for i in [0x1_0000_0000, i32::MIN as i64 - 1, i64::MAX, i64::MIN] {
            p.add(format!("movabs {r6}, {i}"), |c| c.mov_int(r, i));
        }
        for (op, name) in ONES {
            p.add(format!("{name} {r6}"), |c| c.one(op, true, Rm::Reg(r)));
            p.add(format!("{name} {r3}"), |c| c.one(op, false, Rm::Reg(r)));
        }
        for (op, name) in SHIFTS {
            for by in [1, 2, 31, 63] {
                p.add(format!("{name} {r6}, {by}"), |c| c.shift(op, Rm::Reg(r), by));
            }
            p.add(format!("{name} {r6}, cl"), |c| c.shift_cl(op, Rm::Reg(r)));
        }
        for cc in CCS {
            p.add(format!("set{} {r1}", CC[cc as usize]), |c| c.set(cc, r));
        }
        p.add(format!("push {r6}"), |c| c.push(r));
        p.add(format!("pop {r6}"), |c| c.pop(r));
        p.add(format!("call {r6}"), |c| c.call(Rm::Reg(r)));
        p.add(format!("jmp {r6}"), |c| c.jump_to(Rm::Reg(r)));
    }

    // Memory
    for a in some_addrs() {
        let to = addr(a);
        let m = Rm::Mem(a);
        for r in 0..16u8 {
            let (r6, r3, r1, f) = (R64[r as usize], R32[r as usize], R8B[r as usize], x(r));
            for (op, name) in alus {
                p.add(format!("{name} {r6}, qword ptr {to}"), |c| c.alu(op, true, r, m));
                p.add(format!("{name} qword ptr {to}, {r6}"), |c| c.alu_store(op, a, r));
            }
            p.add(format!("test qword ptr {to}, {r6}"), |c| c.test(true, m, r));
            p.add(format!("movzx {r3}, byte ptr {to}"), |c| c.load(Size::B1, r, a));
            p.add(format!("mov {r3}, dword ptr {to}"), |c| c.load(Size::B4, r, a));
            p.add(format!("mov byte ptr {to}, {r1}"), |c| c.store(Size::B1, a, r));
            p.add(format!("mov dword ptr {to}, {r3}"), |c| c.store(Size::B4, a, r));
            p.add(format!("mov qword ptr {to}, {r6}"), |c| c.store(Size::B8, a, r));
            p.add(format!("imul {r6}, qword ptr {to}"), |c| c.imul(r, m));
            p.add(format!("imul {r6}, qword ptr {to}, 100"), |c| c.imul_int(r, m, 100));
            p.add(format!("imul {r6}, qword ptr {to}, 1000"), |c| c.imul_int(r, m, 1000));
            p.add(format!("cmovle {r6}, qword ptr {to}"), |c| c.cmov(Cc::LessEq, r, m));
            p.add(format!("movsd {f}, qword ptr {to}"), |c| c.fload(r, a));
            p.add(format!("movsd qword ptr {to}, {f}"), |c| c.fstore(a, r));
            p.add(format!("movaps {f}, xmmword ptr {to}"), |c| c.fload_all(r, a));
            p.add(format!("movaps xmmword ptr {to}, {f}"), |c| c.fstore_all(a, r));
            for (op, name) in SSE {
                p.add(format!("{name} {f}, qword ptr {to}"), |c| c.fbin(op, r, m));
            }
            p.add(format!("ucomisd {f}, qword ptr {to}"), |c| c.fcmp(r, m));
            p.add(format!("xorps {f}, xmmword ptr {to}"), |c| c.fxor(r, m));
            p.add(format!("andps {f}, xmmword ptr {to}"), |c| c.fand(r, m));
            p.add(format!("cvtsi2sd {f}, qword ptr {to}"), |c| c.int_to_float(r, m));
            p.add(format!("cvttsd2si {r6}, qword ptr {to}"), |c| c.float_to_int(r, m));
        }
        for i in [0, -128, 128, i32::MIN] {
            for (op, name) in alus {
                p.add(format!("{name} qword ptr {to}, {i}"), |c| c.alu_int(op, true, m, i));
                p.add(format!("{name} dword ptr {to}, {i}"), |c| c.alu_int(op, false, m, i));
            }
            p.add(format!("test qword ptr {to}, {i}"), |c| c.test_int(true, m, i));
            p.add(format!("test dword ptr {to}, {i}"), |c| c.test_int(false, m, i));
            p.add(format!("mov qword ptr {to}, {i}"), |c| c.store_int(Size::B8, a, i));
            p.add(format!("mov dword ptr {to}, {i}"), |c| c.store_int(Size::B4, a, i));
            p.add(format!("mov byte ptr {to}, {}", i as i8), |c| c.store_int(Size::B1, a, i));
        }
        for (op, name) in ONES {
            p.add(format!("{name} qword ptr {to}"), |c| c.one(op, true, m));
        }
        for (op, name) in SHIFTS {
            p.add(format!("{name} qword ptr {to}, 1"), |c| c.shift(op, m, 1));
            p.add(format!("{name} qword ptr {to}, 5"), |c| c.shift(op, m, 5));
            p.add(format!("{name} qword ptr {to}, cl"), |c| c.shift_cl(op, m));
        }
        p.add(format!("call qword ptr {to}"), |c| c.call(m));
        p.add(format!("jmp qword ptr {to}"), |c| c.jump_to(m));
    }

    // Without operands, and jumps
    p.add("cqo".into(), |c| c.cqo());
    p.add("ret".into(), |c| c.ret());
    p.add("clc".into(), |c| c.clc());
    p.add("stc".into(), |c| c.stc());
    p.add("ud2".into(), |c| c.trap());
    for cc in [None].into_iter().chain(CCS.map(Some)) {
        let name = cc.map_or("jmp".to_string(), |cc| format!("j{}", CC[cc as usize]));
        for (long, far) in [(false, 0), (false, 127), (true, 128), (true, 1000)] {
            p.add(format!("{name} 2f\n.fill {far}, 1, 0x90\n2:"), |c| {
                c.jump(cc, long, far);
                c.bytes.extend(std::iter::repeat_n(0x90, far as usize));
            });
        }
        p.add(format!("2:\n.fill 126, 1, 0x90\n{name} 2b"), |c| {
            c.bytes.extend([0x90; 126]);
            c.jump(cc, false, -128);
        });
    }
    p
}

const SSE: [(Sse, &str); 7] = [
    (Sse::Add, "addsd"),
    (Sse::Sub, "subsd"),
    (Sse::Mul, "mulsd"),
    (Sse::Div, "divsd"),
    (Sse::Min, "minsd"),
    (Sse::Max, "maxsd"),
    (Sse::Sqrt, "sqrtsd"),
];
const ONES: [(One, &str); 5] = [(One::Not, "not"), (One::Neg, "neg"), (One::WideMul, "imul"), (One::Div, "div"), (One::Idiv, "idiv")];
const SHIFTS: [(Shift, &str); 3] = [(Shift::Left, "shl"), (Shift::Right, "shr"), (Shift::Signed, "sar")];

/// The bytes of the section `tanda` in an object file
fn section(object: &[u8]) -> &[u8] {
    let word = |at: usize, len: usize| object[at..at + len].iter().rev().fold(0usize, |n, b| n << 8 | *b as usize);
    let name = |at: usize| object[at..].starts_with(b"tanda\0");
    if object.starts_with(b"\x7fELF") {
        let (table, size, count) = (word(0x28, 8), word(0x3a, 2), word(0x3c, 2));
        let names = word(table + word(0x3e, 2) * size + 0x18, 8);
        let header = (0..count).map(|i| table + i * size).find(|h| name(names + word(*h, 4))).expect("section tanda");
        return &object[word(header + 0x18, 8)..][..word(header + 0x20, 8)];
    }
    let table = 20 + word(16, 2);
    let header = (0..word(2, 2)).map(|i| table + i * 40).find(|h| name(*h)).expect("section tanda");
    &object[word(header + 20, 4)..][..word(header + 16, 4)]
}

#[test]
fn every_form_with_every_register() {
    let ours = everything();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (source, text, object) = (folder.join("forms.rs"), folder.join("forms.s"), folder.join("forms.o"));
    let start = if cfg!(windows) { ".section tanda,\"xr\"\n" } else { ".section tanda,\"ax\",@progbits\n" };
    std::fs::write(&text, format!("{start}{}\n.text\n", ours.text)).unwrap();
    std::fs::write(&source, "#![no_std]\ncore::arch::global_asm!(include_str!(\"forms.s\"), options(raw));\n").unwrap();
    let rustc = std::env::var("RUSTC").unwrap_or("rustc".into());
    let args = ["--crate-type=lib", "--emit=obj", "--edition=2021", "-Cpanic=abort", "-o"];
    let out = Command::new(rustc).args(args).arg(&object).arg(&source).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let object = std::fs::read(&object).unwrap();
    let theirs = section(&object);

    let bytes = &ours.code.bytes;
    for (i, (at, line)) in ours.lines.iter().enumerate() {
        let end = ours.lines.get(i + 1).map_or(bytes.len(), |l| l.0);
        // Same bytes so far, so both are at the same place.
        let there = &theirs[*at..end.min(theirs.len())];
        assert_eq!(bytes[*at..end], *there, "{line}: ours is on the left (line {i})");
    }
    // Windows fills the section up.
    assert!(theirs[bytes.len()..].len() < 16 && theirs.len() >= bytes.len());
    assert!(ours.lines.len() > 30_000, "{}", ours.lines.len());
}
