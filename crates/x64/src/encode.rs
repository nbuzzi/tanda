//! The bytes of the instructions. Nothing here decides anything: who calls says which form it wants, and `tests/encoder.rs` compares every
//! form with every register against the bytes of the assembler that is inside of rustc.
//!
//! Registers have the numbers of the processor: 0 to 15 for rax rcx rdx rbx rsp rbp rsi rdi r8 to r15, and 0 to 15 for xmm0 to xmm15.

pub const RAX: u8 = 0;
pub const RCX: u8 = 1;
pub const RDX: u8 = 2;
pub const RBX: u8 = 3;
pub const RSP: u8 = 4;
pub const RBP: u8 = 5;
pub const RSI: u8 = 6;
pub const RDI: u8 = 7;
pub const R8: u8 = 8;
pub const R9: u8 = 9;
pub const R12: u8 = 12;
pub const R13: u8 = 13;
pub const R14: u8 = 14;
pub const R15: u8 = 15;

/// What a distance in the code leads to. It is written when all addresses are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// Bytes from the beginning of the data
    Data(u32),
    /// A function of the module
    Func(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    Reg(u8),
    /// Seen from the instruction itself. It has no index.
    Rip(Goal),
    None,
}

/// base + index * scale + at. The index is never rsp, and the scale is 1, 2, 4 or 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addr {
    pub base: Base,
    pub index: Option<(u8, u8)>,
    pub at: i32,
}

/// The operand that can be a register or memory
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rm {
    Reg(u8),
    Mem(Addr),
}

/// Four bytes that say how far it is from the end of an instruction to something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rel {
    /// Where the four bytes are
    pub at: u32,
    /// Bytes from there to the end of the instruction
    pub tail: u32,
    pub to: Goal,
    /// Bytes behind the goal
    pub plus: i32,
}

#[derive(Debug, Clone, Default)]
pub struct Code {
    pub bytes: Vec<u8>,
    pub rels: Vec<Rel>,
}

/// The number is the one in the instruction: `add` with a register is `number * 8 + 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Alu {
    Add = 0,
    Or = 1,
    And = 4,
    Sub = 5,
    Xor = 6,
    Cmp = 7,
}

/// Instructions with one operand
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum One {
    Not = 2,
    Neg = 3,
    /// rdx:rax = rax * operand, with sign
    WideMul = 5,
    /// rax and rdx = rdx:rax by operand, without sign
    Div = 6,
    /// The same, with sign
    Idiv = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Shift {
    Left = 4,
    /// Fills with zeros
    Right = 5,
    /// Fills with the sign
    Signed = 7,
}

/// Conditions by their number in the instruction. The lowest bit turns one around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Cc {
    Overflow = 0,
    NoOverflow = 1,
    Below = 2,
    AboveEq = 3,
    Equal = 4,
    NotEqual = 5,
    BelowEq = 6,
    Above = 7,
    Sign = 8,
    NoSign = 9,
    Parity = 10,
    NoParity = 11,
    Less = 12,
    GreaterEq = 13,
    LessEq = 14,
    Greater = 15,
}

pub const CCS: [Cc; 16] = [
    Cc::Overflow,
    Cc::NoOverflow,
    Cc::Below,
    Cc::AboveEq,
    Cc::Equal,
    Cc::NotEqual,
    Cc::BelowEq,
    Cc::Above,
    Cc::Sign,
    Cc::NoSign,
    Cc::Parity,
    Cc::NoParity,
    Cc::Less,
    Cc::GreaterEq,
    Cc::LessEq,
    Cc::Greater,
];

impl Cc {
    pub fn not(self) -> Cc {
        CCS[(self as usize) ^ 1]
    }
    /// The same question when both sides of the comparison change places
    pub fn turned(self) -> Cc {
        match self {
            Cc::Below => Cc::Above,
            Cc::Above => Cc::Below,
            Cc::BelowEq => Cc::AboveEq,
            Cc::AboveEq => Cc::BelowEq,
            Cc::Less => Cc::Greater,
            Cc::Greater => Cc::Less,
            Cc::LessEq => Cc::GreaterEq,
            Cc::GreaterEq => Cc::LessEq,
            other => other,
        }
    }
}

/// Calculations with one Float in the low half of a register. The number is the last byte of the instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Sse {
    Sqrt = 0x51,
    Add = 0x58,
    Mul = 0x59,
    Sub = 0x5c,
    Min = 0x5d,
    Div = 0x5e,
    Max = 0x5f,
}

/// The size of what is moved from and to memory
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    B1,
    B4,
    B8,
}

pub fn mem(base: u8, at: i32) -> Rm {
    Rm::Mem(Addr { base: Base::Reg(base), index: None, at })
}

pub fn small(x: i32) -> bool {
    i8::try_from(x).is_ok()
}

impl Code {
    fn byte(&mut self, b: u8) {
        self.bytes.push(b);
    }
    fn four(&mut self, x: i32) {
        self.bytes.extend(x.to_le_bytes());
    }

    /// One instruction: a prefix or 0, whether it is wide, the bytes of its name, the register in the middle of ModRM, the other operand,
    /// and how many bytes follow. `bytes`: which of the two are registers of one byte, where 4 to 7 need a REX prefix to not be ah to bh.
    #[allow(clippy::too_many_arguments)]
    fn inst(&mut self, prefix: u8, wide: bool, name: &[u8], reg: u8, rm: Rm, tail: u32, bytes: (bool, bool)) {
        if prefix != 0 {
            self.byte(prefix);
        }
        let (index, base) = match rm {
            Rm::Reg(r) => (0, r),
            Rm::Mem(a) => (a.index.map_or(0, |i| i.0), if let Base::Reg(r) = a.base { r } else { 0 }),
        };
        let rex = (wide as u8) << 3 | (reg >> 3) << 2 | (index >> 3) << 1 | base >> 3;
        let odd = |r: u8| (4..8).contains(&r);
        if rex != 0 || bytes.0 && odd(reg) || bytes.1 && matches!(rm, Rm::Reg(r) if odd(r)) {
            self.byte(0x40 | rex);
        }
        self.bytes.extend(name);
        let mid = (reg & 7) << 3;
        let a = match rm {
            Rm::Reg(r) => return self.byte(0xc0 | mid | r & 7),
            Rm::Mem(a) => a,
        };
        let sib = |scale: u8, index: u8, base: u8| (scale.trailing_zeros() as u8) << 6 | (index & 7) << 3 | base & 7;
        match a.base {
            Base::Rip(to) => {
                self.byte(mid | 5);
                self.rels.push(Rel { at: self.bytes.len() as u32, tail: 4 + tail, to, plus: a.at });
                self.four(0);
            }
            Base::None => {
                self.byte(mid | 4);
                let (index, scale) = a.index.unwrap_or((RSP, 1));
                self.byte(sib(scale, index, RBP));
                self.four(a.at);
            }
            Base::Reg(base) => {
                // rbp and r13 without a distance would mean something else.
                let mode = if a.at == 0 && base & 7 != RBP {
                    0
                } else if small(a.at) {
                    0x40
                } else {
                    0x80
                };
                match a.index {
                    Some((index, scale)) => {
                        self.byte(mode | mid | 4);
                        self.byte(sib(scale, index, base));
                    }
                    // rsp and r12 always need the second byte.
                    None if base & 7 == RSP => {
                        self.byte(mode | mid | 4);
                        self.byte(sib(1, RSP, base));
                    }
                    None => self.byte(mode | mid | base & 7),
                }
                match mode {
                    0 => {}
                    0x40 => self.byte(a.at as i8 as u8),
                    _ => self.four(a.at),
                }
            }
        }
    }

    fn plain(&mut self, wide: bool, name: &[u8], reg: u8, rm: Rm) {
        self.inst(0, wide, name, reg, rm, 0, (false, false));
    }

    /// to = to op from
    pub fn alu(&mut self, op: Alu, wide: bool, to: u8, from: Rm) {
        match from {
            Rm::Reg(from) => self.plain(wide, &[op as u8 * 8 + 1], from, Rm::Reg(to)),
            Rm::Mem(_) => self.plain(wide, &[op as u8 * 8 + 3], to, from),
        }
    }
    /// memory = memory op from
    pub fn alu_store(&mut self, op: Alu, to: Addr, from: u8) {
        self.plain(true, &[op as u8 * 8 + 1], from, Rm::Mem(to));
    }
    pub fn alu_int(&mut self, op: Alu, wide: bool, to: Rm, x: i32) {
        if small(x) {
            self.inst(0, wide, &[0x83], op as u8, to, 1, (false, false));
            self.byte(x as u8);
        } else if to == Rm::Reg(RAX) {
            if wide {
                self.byte(0x48);
            }
            self.byte(op as u8 * 8 + 5);
            self.four(x);
        } else {
            self.inst(0, wide, &[0x81], op as u8, to, 4, (false, false));
            self.four(x);
        }
    }
    /// Compares with `and`: the flags of a & b
    pub fn test(&mut self, wide: bool, a: Rm, b: u8) {
        self.plain(wide, &[0x85], b, a);
    }
    pub fn test_int(&mut self, wide: bool, a: Rm, x: i32) {
        if a == Rm::Reg(RAX) {
            if wide {
                self.byte(0x48);
            }
            self.byte(0xa9);
        } else {
            self.inst(0, wide, &[0xf7], 0, a, 4, (false, false));
        }
        self.four(x);
    }

    pub fn mov(&mut self, to: u8, from: u8) {
        self.plain(true, &[0x89], from, Rm::Reg(to));
    }
    /// Clears the upper half
    pub fn mov32(&mut self, to: u8, from: u8) {
        self.plain(false, &[0x89], from, Rm::Reg(to));
    }
    /// The shortest one that does not change the flags
    pub fn mov_int(&mut self, to: u8, x: i64) {
        if u32::try_from(x).is_ok() {
            if to >= 8 {
                self.byte(0x41);
            }
            self.byte(0xb8 | to & 7);
            self.four(x as u32 as i32);
        } else if let Ok(x) = i32::try_from(x) {
            self.plain(true, &[0xc7], 0, Rm::Reg(to));
            self.four(x);
        } else {
            self.byte(0x48 | to >> 3);
            self.byte(0xb8 | to & 7);
            self.bytes.extend(x.to_le_bytes());
        }
    }
    /// Reads and fills with zeros
    pub fn load(&mut self, size: Size, to: u8, from: Addr) {
        match size {
            Size::B1 => self.plain(false, &[0x0f, 0xb6], to, Rm::Mem(from)),
            Size::B4 => self.plain(false, &[0x8b], to, Rm::Mem(from)),
            Size::B8 => self.plain(true, &[0x8b], to, Rm::Mem(from)),
        }
    }
    pub fn store(&mut self, size: Size, to: Addr, from: u8) {
        match size {
            Size::B1 => self.inst(0, false, &[0x88], from, Rm::Mem(to), 0, (true, false)),
            Size::B4 => self.plain(false, &[0x89], from, Rm::Mem(to)),
            Size::B8 => self.plain(true, &[0x89], from, Rm::Mem(to)),
        }
    }
    /// The lowest bytes of the number, with its sign when 8 bytes are written
    pub fn store_int(&mut self, size: Size, to: Addr, x: i32) {
        if size == Size::B1 {
            self.inst(0, false, &[0xc6], 0, Rm::Mem(to), 1, (false, false));
            return self.byte(x as u8);
        }
        self.inst(0, size == Size::B8, &[0xc7], 0, Rm::Mem(to), 4, (false, false));
        self.four(x);
    }
    /// The lowest byte, filled with zeros
    pub fn extend(&mut self, to: u8, from: u8) {
        self.inst(0, false, &[0x0f, 0xb6], to, Rm::Reg(from), 0, (false, true));
    }
    pub fn lea(&mut self, to: u8, from: Addr) {
        self.plain(true, &[0x8d], to, Rm::Mem(from));
    }
    pub fn xchg(&mut self, a: u8, b: u8) {
        self.plain(true, &[0x87], a, Rm::Reg(b));
    }

    pub fn imul(&mut self, to: u8, from: Rm) {
        self.plain(true, &[0x0f, 0xaf], to, from);
    }
    pub fn imul_int(&mut self, to: u8, from: Rm, x: i32) {
        if small(x) {
            self.inst(0, true, &[0x6b], to, from, 1, (false, false));
            self.byte(x as u8);
        } else {
            self.inst(0, true, &[0x69], to, from, 4, (false, false));
            self.four(x);
        }
    }
    pub fn one(&mut self, op: One, wide: bool, rm: Rm) {
        self.plain(wide, &[0xf7], op as u8, rm);
    }
    /// rdx = the sign of rax
    pub fn cqo(&mut self) {
        self.bytes.extend([0x48, 0x99]);
    }
    pub fn shift(&mut self, op: Shift, to: Rm, by: u8) {
        if by == 1 {
            return self.plain(true, &[0xd1], op as u8, to);
        }
        self.inst(0, true, &[0xc1], op as u8, to, 1, (false, false));
        self.byte(by);
    }
    /// By the lowest 6 bits of rcx
    pub fn shift_cl(&mut self, op: Shift, to: Rm) {
        self.plain(true, &[0xd3], op as u8, to);
    }
    /// Only the lowest byte is written.
    pub fn set(&mut self, cc: Cc, to: u8) {
        self.inst(0, false, &[0x0f, 0x90 | cc as u8], 0, Rm::Reg(to), 0, (false, true));
    }
    pub fn cmov(&mut self, cc: Cc, to: u8, from: Rm) {
        self.plain(true, &[0x0f, 0x40 | cc as u8], to, from);
    }

    pub fn push(&mut self, r: u8) {
        if r >= 8 {
            self.byte(0x41);
        }
        self.byte(0x50 | r & 7);
    }
    pub fn pop(&mut self, r: u8) {
        if r >= 8 {
            self.byte(0x41);
        }
        self.byte(0x58 | r & 7);
    }
    pub fn call(&mut self, to: Rm) {
        self.plain(false, &[0xff], 2, to);
    }
    pub fn call_func(&mut self, f: u32) {
        self.byte(0xe8);
        self.rels.push(Rel { at: self.bytes.len() as u32, tail: 4, to: Goal::Func(f), plus: 0 });
        self.four(0);
    }
    pub fn jump_to(&mut self, to: Rm) {
        self.plain(false, &[0xff], 4, to);
    }
    /// None: always. The distance is from the end of the instruction.
    pub fn jump(&mut self, cc: Option<Cc>, long: bool, distance: i32) {
        match (cc, long) {
            (None, false) => self.byte(0xeb),
            (None, true) => self.byte(0xe9),
            (Some(cc), false) => self.byte(0x70 | cc as u8),
            (Some(cc), true) => self.bytes.extend([0x0f, 0x80 | cc as u8]),
        }
        if long {
            self.four(distance);
        } else {
            self.byte(distance as i8 as u8);
        }
    }
    pub fn ret(&mut self) {
        self.byte(0xc3);
    }
    /// Clears and sets the carry flag
    pub fn clc(&mut self) {
        self.byte(0xf8);
    }
    pub fn stc(&mut self) {
        self.byte(0xf9);
    }
    /// Stops the program. Nobody gets here.
    pub fn trap(&mut self) {
        self.bytes.extend([0x0f, 0x0b]);
    }
    /// Does nothing, in as few instructions as possible
    pub fn nops(&mut self, mut count: usize) {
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
        while count > 0 {
            let n = count.min(NOPS.len());
            self.bytes.extend(NOPS[n - 1]);
            count -= n;
        }
    }

    fn sse(&mut self, prefix: u8, wide: bool, name: u8, reg: u8, rm: Rm) {
        self.inst(prefix, wide, &[0x0f, name], reg, rm, 0, (false, false));
    }
    /// The whole register
    pub fn fmov(&mut self, to: u8, from: u8) {
        self.sse(0, false, 0x28, to, Rm::Reg(from));
    }
    pub fn fload(&mut self, to: u8, from: Addr) {
        self.sse(0xf2, false, 0x10, to, Rm::Mem(from));
    }
    pub fn fstore(&mut self, to: Addr, from: u8) {
        self.sse(0xf2, false, 0x11, from, Rm::Mem(to));
    }
    /// All 16 bytes, at an address that 16 divides
    pub fn fload_all(&mut self, to: u8, from: Addr) {
        self.sse(0, false, 0x28, to, Rm::Mem(from));
    }
    pub fn fstore_all(&mut self, to: Addr, from: u8) {
        self.sse(0, false, 0x29, from, Rm::Mem(to));
    }
    /// The same bits from a register for whole numbers, and back
    pub fn bits_to_float(&mut self, to: u8, from: u8) {
        self.sse(0x66, true, 0x6e, to, Rm::Reg(from));
    }
    pub fn float_to_bits(&mut self, to: u8, from: u8) {
        self.sse(0x66, true, 0x7e, from, Rm::Reg(to));
    }
    pub fn fbin(&mut self, op: Sse, to: u8, from: Rm) {
        self.sse(0xf2, false, op as u8, to, from);
    }
    pub fn fcmp(&mut self, a: u8, b: Rm) {
        self.sse(0x66, false, 0x2e, a, b);
    }
    /// On all bits. Memory has to be at an address that 16 divides.
    pub fn fxor(&mut self, to: u8, from: Rm) {
        self.sse(0, false, 0x57, to, from);
    }
    pub fn fand(&mut self, to: u8, from: Rm) {
        self.sse(0, false, 0x54, to, from);
    }
    pub fn int_to_float(&mut self, to: u8, from: Rm) {
        self.sse(0xf2, true, 0x2a, to, from);
    }
    /// Without the fraction, and -2^63 when it does not fit
    pub fn float_to_int(&mut self, to: u8, from: Rm) {
        self.sse(0xf2, true, 0x2c, to, from);
    }
}
