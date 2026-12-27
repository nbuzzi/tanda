//! The bytes of each instruction that is used, and labels. Nothing here knows the IR.
//!
//! What goes wrong most often in x86-64: rsp and r12 as a base need one byte more, rbp and r13 as a base cannot be without a distance,
//! rsp cannot be an index, and the low bytes of rsp, rbp, rsi and rdi need a prefix, or ah, ch, dh and bh are meant.

/// 0 to 15, in the order of the processor. The same for the registers of floats.
pub type Reg = u8;

pub const RAX: Reg = 0;
pub const RCX: Reg = 1;
pub const RDX: Reg = 2;
pub const RBX: Reg = 3;
pub const RSP: Reg = 4;
pub const RBP: Reg = 5;
pub const RSI: Reg = 6;
pub const RDI: Reg = 7;
pub const R8: Reg = 8;
pub const R9: Reg = 9;
pub const R10: Reg = 10;
pub const R11: Reg = 11;
pub const R12: Reg = 12;
pub const R13: Reg = 13;
pub const R14: Reg = 14;
pub const R15: Reg = 15;

/// A register or a place in memory. Almost every instruction takes one of them as its second operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rm {
    Reg(Reg),
    /// `base + disp`
    At(Reg, i32),
    /// `base + index * 2^shift + disp`. The index is never rsp.
    Index(Reg, Reg, u8, i32),
    /// So many bytes after the beginning of the constants. Not in an instruction with a number at its end.
    Const(u32),
}

/// Conditions, as the processor numbers them. The other one of a pair is the opposite.
pub type Cc = u8;
pub const O: Cc = 0;
pub const B: Cc = 2;
pub const AE: Cc = 3;
pub const E: Cc = 4;
pub const NE: Cc = 5;
pub const BE: Cc = 6;
pub const A: Cc = 7;
pub const S: Cc = 8;
pub const NS: Cc = 9;
pub const P: Cc = 10;
pub const NP: Cc = 11;
pub const L: Cc = 12;
pub const GE: Cc = 13;
pub const LE: Cc = 14;
pub const G: Cc = 15;

/// The eight operations that are encoded alike
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alu {
    Add = 0,
    Or = 1,
    And = 4,
    Sub = 5,
    Xor = 6,
    Cmp = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Shl = 4,
    Shr = 5,
    Sar = 7,
}

/// Those of two floats
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sse {
    Sqrt = 0x51,
    Add = 0x58,
    Mul = 0x59,
    Sub = 0x5c,
    Div = 0x5e,
}

pub type Label = u32;

/// Something in the code that is known only later
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hole {
    /// 4 bytes at this place: the distance to a label
    Jump(Label),
    /// 1 byte
    Short(Label),
    /// 4 bytes: the distance to a function
    Func(u32),
    /// 4 bytes: the distance to a constant
    Const(u32),
}

const NOWHERE: u32 = u32::MAX;

#[derive(Default)]
pub struct Asm {
    pub code: Vec<u8>,
    labels: Vec<u32>,
    pub holes: Vec<(u32, Hole)>,
}

impl Asm {
    pub fn at(&self) -> u32 {
        self.code.len() as u32
    }

    // Labels

    pub fn label(&mut self) -> Label {
        self.labels.push(NOWHERE);
        self.labels.len() as u32 - 1
    }
    pub fn here(&mut self, label: Label) {
        debug_assert_eq!(self.labels[label as usize], NOWHERE);
        self.labels[label as usize] = self.at();
    }
    pub fn place(&self, label: Label) -> u32 {
        self.labels[label as usize]
    }

    /// Fills the holes: `funcs` has the place of each function, `constants` where the constants begin.
    pub fn fill(&mut self, funcs: &[u32], constants: u32) {
        for (at, hole) in std::mem::take(&mut self.holes) {
            let target = match hole {
                Hole::Jump(label) | Hole::Short(label) => self.labels[label as usize],
                Hole::Func(f) => funcs[f as usize],
                Hole::Const(c) => constants + c,
            };
            assert_ne!(target, NOWHERE, "a jump to a label that is nowhere");
            let at = at as usize;
            if let Hole::Short(_) = hole {
                let far = i64::from(target) - (at as i64 + 1);
                self.code[at] = i8::try_from(far).expect("a short jump that is too long") as u8;
            } else {
                let far = i64::from(target) - (at as i64 + 4);
                let far = i32::try_from(far).expect("a module with more than 2 GB of code");
                self.code[at..at + 4].copy_from_slice(&far.to_le_bytes());
            }
        }
    }

    // The parts of an instruction

    fn byte(&mut self, b: u8) {
        self.code.push(b);
    }
    fn four(&mut self, n: i32) {
        self.code.extend_from_slice(&n.to_le_bytes());
    }
    fn hole(&mut self, hole: Hole) {
        let at = self.at();
        self.holes.push((at, hole));
        if let Hole::Short(_) = hole {
            self.byte(0);
        } else {
            self.four(0);
        }
    }

    /// `prefix` is 0 when there is none. `wide`: 64 bits. `low`: a register is used as one byte. `reg` is a register, or a number that
    /// belongs to the operation.
    fn op(&mut self, prefix: u8, wide: bool, low: bool, opcode: &[u8], reg: u8, rm: Rm) {
        if prefix != 0 {
            self.byte(prefix);
        }
        let (x, b) = match rm {
            Rm::Reg(r) | Rm::At(r, _) => (0, r >> 3),
            Rm::Index(base, index, ..) => (index >> 3, base >> 3),
            Rm::Const(_) => (0, 0),
        };
        let rex = 0x40 | u8::from(wide) << 3 | (reg >> 3) << 2 | x << 1 | b;
        if rex != 0x40 || low {
            self.byte(rex);
        }
        self.code.extend_from_slice(opcode);
        let reg = (reg & 7) << 3;
        match rm {
            Rm::Reg(r) => self.byte(0xc0 | reg | r & 7),
            Rm::Const(c) => {
                self.byte(reg | 5);
                self.hole(Hole::Const(c));
            }
            Rm::At(base, disp) => {
                let mode = mode(base, disp);
                self.byte(mode | reg | base & 7);
                if base & 7 == RSP {
                    self.byte(0x24);
                }
                self.disp(mode, disp);
            }
            Rm::Index(base, index, shift, disp) => {
                debug_assert!(index != RSP && shift < 4);
                let mode = mode(base, disp);
                self.byte(mode | reg | 4);
                self.byte(shift << 6 | (index & 7) << 3 | base & 7);
                self.disp(mode, disp);
            }
        }
    }
    fn disp(&mut self, mode: u8, disp: i32) {
        match mode {
            0 => {}
            0x40 => self.byte(disp as u8),
            _ => self.four(disp),
        }
    }

    // Whole numbers

    // Between two registers there are two ways to write the same. This takes the one that assemblers take, so that they can be compared.

    pub fn mov(&mut self, to: Reg, from: Rm) {
        match from {
            Rm::Reg(from) => self.store(Rm::Reg(to), from),
            _ => self.op(0, true, false, &[0x8b], to, from),
        }
    }
    pub fn store(&mut self, to: Rm, from: Reg) {
        self.op(0, true, false, &[0x89], from, to);
    }
    /// 4 bytes. The upper half becomes 0.
    pub fn mov4(&mut self, to: Reg, from: Rm) {
        match from {
            Rm::Reg(from) => self.store4(Rm::Reg(to), from),
            _ => self.op(0, false, false, &[0x8b], to, from),
        }
    }
    pub fn store4(&mut self, to: Rm, from: Reg) {
        self.op(0, false, false, &[0x89], from, to);
    }
    /// 1 byte. All others become 0.
    pub fn mov1(&mut self, to: Reg, from: Rm) {
        self.op(0, false, matches!(from, Rm::Reg(4..=7)), &[0x0f, 0xb6], to, from);
    }
    pub fn store1(&mut self, to: Rm, from: Reg) {
        self.op(0, false, (4..=7).contains(&from) || matches!(to, Rm::Reg(4..=7)), &[0x88], from, to);
    }
    /// 4 bytes with sign
    pub fn movsx4(&mut self, to: Reg, from: Rm) {
        self.op(0, true, false, &[0x63], to, from);
    }
    /// 8 bytes: the number with its sign
    pub fn store_imm(&mut self, to: Rm, n: i32) {
        self.op(0, true, false, &[0xc7], 0, to);
        self.four(n);
    }
    pub fn store4_imm(&mut self, to: Rm, n: u32) {
        self.op(0, false, false, &[0xc7], 0, to);
        self.four(n as i32);
    }
    pub fn store1_imm(&mut self, to: Rm, n: u8) {
        self.op(0, false, false, &[0xc6], 0, to);
        self.byte(n);
    }
    /// The shortest way that leaves the flags alone
    pub fn imm(&mut self, to: Reg, n: i64) {
        if let Ok(n) = u32::try_from(n) {
            if to > 7 {
                self.byte(0x41);
            }
            self.byte(0xb8 | to & 7);
            self.four(n as i32);
        } else if let Ok(n) = i32::try_from(n) {
            self.store_imm(Rm::Reg(to), n);
        } else {
            self.byte(0x48 | to >> 3);
            self.byte(0xb8 | to & 7);
            self.code.extend_from_slice(&n.to_le_bytes());
        }
    }
    /// 0, and other flags
    pub fn zero(&mut self, to: Reg) {
        self.op(0, false, false, &[0x31], to, Rm::Reg(to));
    }
    pub fn lea(&mut self, to: Reg, from: Rm) {
        debug_assert!(!matches!(from, Rm::Reg(_)));
        self.op(0, true, false, &[0x8d], to, from);
    }
    pub fn lea_func(&mut self, to: Reg, func: u32) {
        self.code.extend_from_slice(&[0x48 | (to >> 3) << 2, 0x8d, (to & 7) << 3 | 5]);
        self.hole(Hole::Func(func));
    }
    pub fn alu(&mut self, op: Alu, to: Reg, from: Rm) {
        match from {
            Rm::Reg(from) => self.alu_to(op, Rm::Reg(to), from),
            _ => self.op(0, true, false, &[(op as u8) << 3 | 3], to, from),
        }
    }
    /// The same with the result in memory
    pub fn alu_to(&mut self, op: Alu, to: Rm, from: Reg) {
        self.op(0, true, false, &[(op as u8) << 3 | 1], from, to);
    }
    pub fn alu_imm(&mut self, op: Alu, to: Rm, n: i32) {
        if let Ok(n) = i8::try_from(n) {
            self.op(0, true, false, &[0x83], op as u8, to);
            self.byte(n as u8);
        } else if to == Rm::Reg(RAX) {
            self.code.extend_from_slice(&[0x48, (op as u8) << 3 | 5]);
            self.four(n);
        } else {
            self.op(0, true, false, &[0x81], op as u8, to);
            self.four(n);
        }
    }
    pub fn test(&mut self, a: Reg, b: Reg) {
        self.op(0, true, false, &[0x85], b, Rm::Reg(a));
    }
    /// Looks at bits of the lower half.
    pub fn test4_imm(&mut self, a: Rm, n: u32) {
        if a == Rm::Reg(RAX) {
            self.byte(0xa9);
        } else {
            self.op(0, false, false, &[0xf7], 0, a);
        }
        self.four(n as i32);
    }
    pub fn imul(&mut self, to: Reg, by: Rm) {
        self.op(0, true, false, &[0x0f, 0xaf], to, by);
    }
    /// `to = from * n`
    pub fn imul_imm(&mut self, to: Reg, from: Rm, n: i32) {
        if let Ok(n) = i8::try_from(n) {
            self.op(0, true, false, &[0x6b], to, from);
            self.byte(n as u8);
        } else {
            self.op(0, true, false, &[0x69], to, from);
            self.four(n);
        }
    }
    /// rdx and rax = rax * by, with sign
    pub fn imul_long(&mut self, by: Rm) {
        self.op(0, true, false, &[0xf7], 5, by);
    }
    /// rax and rdx = both together / by and the rest, with sign
    pub fn idiv(&mut self, by: Rm) {
        self.op(0, true, false, &[0xf7], 7, by);
    }
    /// rdx = the sign of rax
    pub fn cqo(&mut self) {
        self.code.extend_from_slice(&[0x48, 0x99]);
    }
    pub fn neg(&mut self, a: Rm) {
        self.op(0, true, false, &[0xf7], 3, a);
    }
    pub fn shift(&mut self, op: Shift, a: Rm, by: u8) {
        debug_assert!(by < 64);
        if by == 1 {
            self.op(0, true, false, &[0xd1], op as u8, a);
        } else {
            self.op(0, true, false, &[0xc1], op as u8, a);
            self.byte(by);
        }
    }
    pub fn shift_cl(&mut self, op: Shift, a: Rm) {
        self.op(0, true, false, &[0xd3], op as u8, a);
    }
    /// 1 byte: 1 when the condition holds
    pub fn setcc(&mut self, cc: Cc, to: Reg) {
        self.op(0, false, (4..=7).contains(&to), &[0x0f, 0x90 | cc], 0, Rm::Reg(to));
    }
    /// Reads `from` in any case.
    pub fn cmov(&mut self, cc: Cc, to: Reg, from: Rm) {
        self.op(0, true, false, &[0x0f, 0x40 | cc], to, from);
    }
    pub fn push(&mut self, r: Reg) {
        if r > 7 {
            self.byte(0x41);
        }
        self.byte(0x50 | r & 7);
    }
    pub fn pop(&mut self, r: Reg) {
        if r > 7 {
            self.byte(0x41);
        }
        self.byte(0x58 | r & 7);
    }

    // Floats

    pub fn fmov(&mut self, to: Reg, from: Rm) {
        match from {
            // All 128 bits, so that nothing waits for the old upper half
            Rm::Reg(_) => self.op(0, false, false, &[0x0f, 0x28], to, from),
            _ => self.op(0xf2, false, false, &[0x0f, 0x10], to, from),
        }
    }
    pub fn fstore(&mut self, to: Rm, from: Reg) {
        debug_assert!(!matches!(to, Rm::Reg(_)));
        self.op(0xf2, false, false, &[0x0f, 0x11], from, to);
    }
    pub fn sse(&mut self, op: Sse, to: Reg, from: Rm) {
        self.op(0xf2, false, false, &[0x0f, op as u8], to, from);
    }
    /// Compares, and sets the flags as for numbers without sign. With a NaN: equal, below and parity.
    pub fn ucomisd(&mut self, a: Reg, b: Rm) {
        self.op(0x66, false, false, &[0x0f, 0x2e], a, b);
    }
    /// A constant has to lie at a multiple of 16.
    pub fn xorps(&mut self, to: Reg, from: Rm) {
        self.op(0, false, false, &[0x0f, 0x57], to, from);
    }
    pub fn andps(&mut self, to: Reg, from: Rm) {
        self.op(0, false, false, &[0x0f, 0x54], to, from);
    }
    pub fn from_int(&mut self, to: Reg, from: Rm) {
        self.op(0xf2, true, false, &[0x0f, 0x2a], to, from);
    }
    /// Cuts
    pub fn to_int(&mut self, to: Reg, from: Rm) {
        self.op(0xf2, true, false, &[0x0f, 0x2c], to, from);
    }
    /// The same bits: a float register from a whole one
    pub fn bits_in(&mut self, to: Reg, from: Reg) {
        self.op(0x66, true, false, &[0x0f, 0x6e], to, Rm::Reg(from));
    }
    pub fn bits_out(&mut self, to: Reg, from: Reg) {
        self.op(0x66, true, false, &[0x0f, 0x7e], from, Rm::Reg(to));
    }

    // Jumps

    pub fn jmp(&mut self, to: Label) {
        if self.is_near(to) {
            self.byte(0xeb);
            self.hole(Hole::Short(to));
        } else {
            self.byte(0xe9);
            self.hole(Hole::Jump(to));
        }
    }
    pub fn jcc(&mut self, cc: Cc, to: Label) {
        if self.is_near(to) {
            self.jcc_short(cc, to);
        } else {
            self.code.extend_from_slice(&[0x0f, 0x80 | cc]);
            self.hole(Hole::Jump(to));
        }
    }
    /// For a label at most 127 bytes further
    pub fn jcc_short(&mut self, cc: Cc, to: Label) {
        self.byte(0x70 | cc);
        self.hole(Hole::Short(to));
    }
    /// Behind this place, and not far
    fn is_near(&self, to: Label) -> bool {
        let to = self.labels[to as usize];
        to != NOWHERE && self.at() - to <= 126
    }
    pub fn jmp_to(&mut self, to: Rm) {
        self.op(0, false, false, &[0xff], 4, to);
    }
    pub fn call(&mut self, func: u32) {
        self.byte(0xe8);
        self.hole(Hole::Func(func));
    }
    pub fn call_to(&mut self, to: Rm) {
        self.op(0, false, false, &[0xff], 2, to);
    }
    pub fn ret(&mut self) {
        self.byte(0xc3);
    }
    pub fn trap(&mut self) {
        self.code.extend_from_slice(&[0x0f, 0x0b]);
    }

    /// Up to a multiple of `to`, with instructions that do nothing
    pub fn align(&mut self, to: usize) {
        const NOPS: [&[u8]; 9] = [
            &[0x90],
            &[0x66, 0x90],
            &[0x0f, 0x1f, 0x00],
            &[0x0f, 0x1f, 0x40, 0x00],
            &[0x0f, 0x1f, 0x44, 0x00, 0x00],
            &[0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00],
            &[0x0f, 0x1f, 0x80, 0x00, 0x00, 0x00, 0x00],
            &[0x0f, 0x1f, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
            &[0x66, 0x0f, 0x1f, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
        ];
        let mut left = (to - self.code.len() % to) % to;
        while left > 0 {
            let n = left.min(9);
            self.code.extend_from_slice(NOPS[n - 1]);
            left -= n;
        }
    }
}

/// How the distance is written: not at all, 1 byte, or 4
fn mode(base: Reg, disp: i32) -> u8 {
    if disp == 0 && base & 7 != RBP {
        0
    } else if i8::try_from(disp).is_ok() {
        0x40
    } else {
        0x80
    }
}
