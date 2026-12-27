//! The bytes of every instruction, against what nasm makes of the same in words. `nasm` runs once, with everything in one file. A
//! sample with its bytes is written down below, so that something is tested where there is no nasm.
//!
//! `TANDA_BLESS=1` prints the sample again.
use std::fmt::Write as _;
use std::process::Command;
use tanda_x64::enc::*;

const R64: [&str; 16] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
const R32: [&str; 16] =
    ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d", "r15d"];
const R8: [&str; 16] = ["al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil", "r8b", "r9b", "r10b", "r11b", "r12b", "r13b", "r14b", "r15b"];
const ALU: [(Alu, &str); 6] =
    [(Alu::Add, "add"), (Alu::Or, "or"), (Alu::And, "and"), (Alu::Sub, "sub"), (Alu::Xor, "xor"), (Alu::Cmp, "cmp")];
const SHIFT: [(Shift, &str); 3] = [(Shift::Shl, "shl"), (Shift::Shr, "shr"), (Shift::Sar, "sar")];
const SSE: [(Sse, &str); 5] = [(Sse::Add, "addsd"), (Sse::Sub, "subsd"), (Sse::Mul, "mulsd"), (Sse::Div, "divsd"), (Sse::Sqrt, "sqrtsd")];
const CC: [&str; 16] = ["o", "no", "b", "ae", "e", "ne", "be", "a", "s", "ns", "p", "np", "l", "ge", "le", "g"];

/// One instruction in words and as bytes
type Line = (String, Vec<u8>);

fn one(lines: &mut Vec<Line>, text: String, write: impl FnOnce(&mut Asm)) {
    let mut asm = Asm::default();
    write(&mut asm);
    assert!(asm.holes.is_empty());
    lines.push((text, asm.code));
}

/// Every base with every distance that is written in its own way, and every index. `few`: only one of each kind that is special.
fn memory(few: bool) -> Vec<(String, Rm)> {
    let mut all = Vec::new();
    for base in 0..16u8 {
        for disp in [0, 1, -1, 127, 128, -128, -129, 0x12345678, i32::MAX, i32::MIN] {
            if !few || disp == 0 || disp == -128 || disp == 128 {
                all.push((format!("[{}{disp:+}]", R64[base as usize]), Rm::At(base, disp)));
            }
        }
        for index in (0..16u8).filter(|i| *i != RSP) {
            for shift in 0..4 {
                for disp in [0, -128, 128] {
                    if few && (index != base ^ 9 || disp == 128) {
                        continue;
                    }
                    let text = format!("[nosplit {}+{}*{}{disp:+}]", R64[base as usize], R64[index as usize], 1 << shift);
                    all.push((text, Rm::Index(base, index, shift, disp)));
                }
            }
        }
    }
    all
}

/// All forms that take a register and then a register or memory
fn all_lines() -> Vec<Line> {
    let mut lines = Vec::new();
    let l = &mut lines;
    let regs = |names: &'static [&'static str; 16]| (0..16u8).map(move |r| (names[r as usize].to_string(), Rm::Reg(r)));
    let xmms = || (0..16u8).map(|r| (format!("xmm{r}"), Rm::Reg(r)));
    let all = memory(false);
    let few = memory(true);
    // With one form every address, with all others the special ones
    for (text, rm) in &all {
        for r in [RAX, RDI, R12] {
            one(l, format!("mov {}, {text}", R64[r as usize]), |a| a.mov(r, *rm));
            one(l, format!("lea {}, {text}", R64[r as usize]), |a| a.lea(r, *rm));
            one(l, format!("movsd xmm{r}, {text}"), |a| a.fmov(r, *rm));
        }
        one(l, format!("mov byte {text}, 7"), |a| a.store1_imm(*rm, 7));
    }
    for r in 0..16u8 {
        let (q, d, b) = (R64[r as usize], R32[r as usize], R8[r as usize]);
        for (text, rm) in regs(&R64).chain(few.iter().cloned()) {
            one(l, format!("mov {q}, {text}"), |a| a.mov(r, rm));
            one(l, format!("mov {text}, {q}"), |a| a.store(rm, r));
            for (op, name) in ALU {
                one(l, format!("{name} {q}, {text}"), |a| a.alu(op, r, rm));
                one(l, format!("{name} {text}, {q}"), |a| a.alu_to(op, rm, r));
            }
            one(l, format!("imul {q}, {text}"), |a| a.imul(r, rm));
            for n in [0, 1, -128, 127, 128, -129, i32::MAX, i32::MIN] {
                one(l, format!("imul {q}, {text}, {n}"), |a| a.imul_imm(r, rm, n));
            }
            for (cc, name) in CC.iter().enumerate() {
                one(l, format!("cmov{name} {q}, {text}"), |a| a.cmov(cc as u8, r, rm));
            }
            one(l, format!("cvtsi2sd xmm{r}, qword {text}"), |a| a.from_int(r, rm));
        }
        for (text, rm) in regs(&R32).chain(few.iter().cloned()) {
            one(l, format!("mov {d}, {text}"), |a| a.mov4(r, rm));
            one(l, format!("mov {text}, {d}"), |a| a.store4(rm, r));
            one(l, format!("movsxd {q}, {}{text}", if text.starts_with('[') { "dword " } else { "" }), |a| a.movsx4(r, rm));
        }
        for (text, rm) in regs(&R8).chain(few.iter().cloned()) {
            one(l, format!("movzx {d}, byte {text}"), |a| a.mov1(r, rm));
            one(l, format!("mov {text}, {b}"), |a| a.store1(rm, r));
        }
        for (text, rm) in xmms().chain(few.iter().cloned()) {
            let moved = if text.starts_with('[') { "movsd" } else { "movaps" };
            one(l, format!("{moved} xmm{r}, {text}"), |a| a.fmov(r, rm));
            for (op, name) in SSE {
                one(l, format!("{name} xmm{r}, {text}"), |a| a.sse(op, r, rm));
            }
            one(l, format!("ucomisd xmm{r}, {text}"), |a| a.ucomisd(r, rm));
            one(l, format!("xorps xmm{r}, {text}"), |a| a.xorps(r, rm));
            one(l, format!("andps xmm{r}, {text}"), |a| a.andps(r, rm));
            one(l, format!("cvttsd2si {q}, {text}"), |a| a.to_int(r, rm));
        }
        for (text, rm) in &few {
            one(l, format!("movsd {text}, xmm{r}"), |a| a.fstore(*rm, r));
        }
        for other in 0..16u8 {
            one(l, format!("test {}, {q}", R64[other as usize]), |a| a.test(other, r));
            one(l, format!("movq xmm{r}, {}", R64[other as usize]), |a| a.bits_in(r, other));
            one(l, format!("movq {q}, xmm{other}"), |a| a.bits_out(r, other));
        }
        for n in [0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff] {
            one(l, format!("mov {d}, {n}"), |a| a.imm(r, n));
            one(l, format!("test {d}, {n}"), |a| a.test4_imm(Rm::Reg(r), n as u32));
        }
        for n in [-1, i64::from(i32::MIN)] {
            one(l, format!("mov {q}, strict dword {n}"), |a| a.imm(r, n));
        }
        for n in [0x1_0000_0000, i64::from(i32::MIN) - 1, i64::MAX, i64::MIN] {
            one(l, format!("mov {q}, strict qword {n}"), |a| a.imm(r, n));
        }
        one(l, format!("xor {d}, {d}"), |a| a.zero(r));
        one(l, format!("push {q}"), |a| a.push(r));
        one(l, format!("pop {q}"), |a| a.pop(r));
        for (cc, name) in CC.iter().enumerate() {
            one(l, format!("set{name} {b}"), |a| a.setcc(cc as u8, r));
        }
    }
    for (text, rm) in regs(&R64).chain(few.iter().cloned()) {
        for (op, name) in ALU {
            for n in [0, 1, -128, 127, 128, -129, i32::MAX, i32::MIN] {
                one(l, format!("{name} qword {text}, {n}"), |a| a.alu_imm(op, rm, n));
            }
        }
        for (op, name) in SHIFT {
            for n in [1, 2, 63] {
                one(l, format!("{name} qword {text}, {n}"), |a| a.shift(op, rm, n));
            }
            one(l, format!("{name} qword {text}, cl"), |a| a.shift_cl(op, rm));
        }
        one(l, format!("neg qword {text}"), |a| a.neg(rm));
        one(l, format!("idiv qword {text}"), |a| a.idiv(rm));
        one(l, format!("imul qword {text}"), |a| a.imul_long(rm));
        one(l, format!("jmp {text}"), |a| a.jmp_to(rm));
        one(l, format!("call {text}"), |a| a.call_to(rm));
    }
    for (text, rm) in &few {
        for n in [0, -1, i32::MAX, i32::MIN] {
            one(l, format!("mov qword {text}, {n}"), |a| a.store_imm(*rm, n));
            one(l, format!("mov dword {text}, {n}"), |a| a.store4_imm(*rm, n as u32));
            one(l, format!("test dword {text}, {n}"), |a| a.test4_imm(*rm, n as u32));
        }
        one(l, format!("mov byte {text}, 255"), |a| a.store1_imm(*rm, 255));
    }
    one(l, "cqo".into(), |a| a.cqo());
    one(l, "ret".into(), |a| a.ret());
    one(l, "ud2".into(), |a| a.trap());
    lines
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").unwrap();
        s
    })
}

/// A folder of its own for each test, which goes away at the end
struct Folder(std::path::PathBuf);
impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("tanda-x64-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What nasm makes of a text, or nothing when there is none
fn nasm(name: &str, text: &str) -> Option<Vec<u8>> {
    if Command::new("nasm").arg("-v").output().is_err() {
        eprintln!("SKIPPED: there is no nasm here, so only the sample of the encoder is tested");
        return None;
    }
    let folder = Folder::new(name);
    let (from, to) = (folder.0.join("all.asm"), folder.0.join("all.bin"));
    std::fs::write(&from, text).unwrap();
    let done = Command::new("nasm").args(["-f", "bin", "-w-all", "-o"]).arg(&to).arg(&from).output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr).lines().take(20).collect::<Vec<_>>().join("\n"));
    Some(std::fs::read(&to).unwrap())
}

#[test]
fn every_form_is_what_nasm_writes() {
    let lines = all_lines();
    // Each one begins at a multiple of 16, so that one mistake does not move all others.
    let mut text = String::from("bits 64\ndefault abs\n");
    for (words, _) in &lines {
        writeln!(text, "{words}\nalign 16, db 0xcc").unwrap();
    }
    let Some(bytes) = nasm("forms", &text) else { return };
    assert_eq!(bytes.len(), lines.len() * 16, "{} instructions", lines.len());
    let mut wrong = Vec::new();
    for ((words, ours), theirs) in lines.iter().zip(bytes.chunks(16)) {
        if !theirs.starts_with(ours) || theirs[ours.len()..].iter().any(|b| *b != 0xcc) {
            wrong.push(format!("{words}: {} and nasm {}", hex(ours), hex(theirs)));
        }
    }
    assert!(wrong.is_empty(), "{} of {} are wrong:\n{}", wrong.len(), lines.len(), wrong[..wrong.len().min(40)].join("\n"));
}

/// Jumps, calls and constants, whose bytes depend on the distance
fn with_distances() -> (String, Vec<u8>) {
    let mut a = Asm::default();
    let mut text = String::from("bits 64\n");
    let (back, near, far) = (a.label(), a.label(), a.label());
    a.here(back);
    text += "back:\n";
    a.jcc_short(NE, near);
    a.jmp(far);
    a.here(near);
    text += "jne short soon\njmp near later\nsoon:\n";
    for cc in 0..16u8 {
        a.jcc(cc, far);
        a.jcc(cc, back);
        writeln!(text, "j{0} near later\nj{0} back", CC[cc as usize]).unwrap();
    }
    for r in 0..16u8 {
        a.lea_func(r, 1);
        a.lea(r, Rm::Const(40));
        a.mov(r, Rm::Const(48));
        a.fmov(r, Rm::Const(8));
        a.sse(Sse::Mul, r, Rm::Const(16));
        a.xorps(r, Rm::Const(32));
        let q = R64[r as usize];
        writeln!(text, "lea {q}, [rel f1]\nlea {q}, [rel constants+40]\nmov {q}, [rel constants+48]").unwrap();
        writeln!(text, "movsd xmm{r}, [rel constants+8]\nmulsd xmm{r}, [rel constants+16]\nxorps xmm{r}, [rel constants+32]").unwrap();
    }
    a.jmp(back);
    a.jmp(far);
    a.call(0);
    a.call(1);
    text += "jmp back\njmp near later\ncall f0\ncall f1\n";
    let mut funcs = vec![a.at()];
    a.here(far);
    text += "f0:\nlater:\n";
    // 126 bytes back still fit in one byte, 127 do not.
    let close = a.label();
    a.here(close);
    text += "close:\n";
    for _ in 0..126 {
        a.ret();
    }
    a.jcc(E, close);
    a.jmp(close);
    text += "times 126 ret\nje close\njmp close\n";
    a.align(16);
    text += "align 16, db 0xcc\n";
    funcs.push(a.at());
    a.trap();
    text += "f1:\nud2\ntimes 4096-($-$$) db 0xcc\nconstants:\n";
    a.fill(&funcs, 4096);
    (text, a.code)
}

#[test]
fn distances_are_what_nasm_writes() {
    let (text, ours) = with_distances();
    let Some(theirs) = nasm("distances", &text) else { return };
    // What fills up the space before a function is not the same.
    let gap = ours.len() - 2 - 15..ours.len() - 2;
    for (i, (a, b)) in ours.iter().zip(&theirs).enumerate() {
        assert!(a == b || (gap.contains(&i) && *b == 0xcc), "at {i}: {a:02x} and nasm {b:02x}");
    }
}

/// Every so many-th of them, and the special ones: the same on each system, and small enough to be read.
#[test]
fn the_sample_has_not_changed() {
    let lines = all_lines();
    let mut text = String::new();
    for (words, bytes) in lines.iter().step_by(lines.len() / 400) {
        writeln!(text, "{} {words}", hex(bytes)).unwrap();
    }
    let distances = with_distances().1;
    for part in distances.chunks(64) {
        writeln!(text, "{}", hex(part)).unwrap();
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/encoder.txt");
    if std::env::var_os("TANDA_BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap().replace('\r', ""), text);
}
