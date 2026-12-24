//! What `select` makes of a function and `allocate` and `emit` work on: instructions of the processor whose registers are not chosen yet.
//!
//! A register is a number. Below 16 are the registers for whole numbers, below 32 those for Floats, and from `VIRTUAL` on are those that
//! the allocator has to find a place for. After it ran, a number with the bit `STACK` stands for a place on the stack.
//! A virtual register is written by one instruction, or by a few that stand close together in one block: `to = a`, then `to += b`.
use crate::encode::{Alu, Cc, One, Shift, Size, Sse};

pub type Reg = u32;
/// Position in `Code::blocks`
pub type Label = u32;

pub const FLOATS: Reg = 16;
pub const VIRTUAL: Reg = 32;
/// Eight bytes in the frame. Together with `HOME`: an argument that came on the stack, where the caller put it.
pub const STACK: Reg = 1 << 31;
pub const HOME: Reg = 1 << 30;

/// Where memory begins
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Reg(Reg),
    None,
    /// Bytes from the beginning of the data
    Data(u32),
    /// What this function hands to the ones that it calls: the lowest part of the frame
    Out,
    /// The same of the caller
    In,
    /// `Func::slots`
    Slot(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mem {
    pub base: Spot,
    pub index: Option<(Reg, u8)>,
    pub at: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Src {
    Reg(Reg),
    Int(i32),
    Mem(Mem),
}

/// What is moved to a register, together with others
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    Reg(Reg),
    Int(i64),
    /// The bits
    Float(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cond {
    Cc(Cc),
    /// Of two Floats. The processor needs two questions for these.
    FloatEqual,
    FloatUnequal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callee {
    Func(u32),
    Code(Reg),
    /// The address is in the data, so many bytes from its beginning.
    Runtime(u32),
}

/// `to` is written. In those that calculate, it is read before that, when the text of the variant does not say something else.
#[derive(Debug, Clone, PartialEq)]
pub enum Ins {
    /// All at once. Between registers of the two kinds the bits stay the same.
    Moves(Vec<(Reg, From)>),
    /// Only written
    Lea(Reg, Mem),
    /// The address of a function. Only written
    LeaCode(Reg, u32),
    Alu(Alu, Reg, Src),
    /// Memory op= number or register
    AluMem(Alu, Mem, Src),
    /// Only sets the flags
    Cmp(Src, Src),
    Test(Reg, Src),
    Mul(Reg, Src),
    /// `to` is only written.
    MulInt(Reg, Src, i32),
    /// `WideMul`, `Div`, `Idiv` work on rax and rdx. The flag says that the numbers have 64 bits.
    Wide(One, bool, Reg),
    /// rdx = the sign of rax
    Sign,
    /// rdx = 0
    NoSign,
    One(One, Reg),
    /// None: by rcx
    Shift(Shift, Reg, Option<u8>),
    /// 0 or 1. Only written
    Set(Cond, Reg),
    Cmov(Cc, Reg, Reg),
    /// The same for Floats
    Pick(Cond, Reg, Reg),
    /// Only written. The flag: a Float
    Load(Size, bool, Reg, Mem),
    Store(Size, bool, Mem, Src),
    /// An argument that came on the stack. Only written
    Arg(Reg, u32),
    /// Nothing when the address is 0, else one more
    CountMaybe(Reg),
    Float(Sse, Reg, Src),
    FloatCmp(Reg, Src),
    /// `xor` or `and` with 16 bytes in the data
    FloatBits(Alu, Reg, u32),
    /// Only written
    IntToFloat(Reg, Src),
    FloatToInt(Reg, Src),
    Call {
        to: Callee,
        /// Registers of the processor that it reads, writes with a meaning, and loses
        uses: Vec<Reg>,
        kills: u32,
    },
}

/// Which blocks can come next. Only `Jump` hands something over: `split` in `order.rs` makes a block for every other way that does.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Tail {
    Jump(Edge),
    Branch(Cond, Edge, Edge),
    /// The address in the code is at this place in the data. The number: which of `Code::tables`
    Table(Mem, u32, Vec<Edge>),
    /// The registers with the results, and for a function that can fail, whether it did
    Return(Vec<Reg>, Option<bool>),
    #[default]
    Trap,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edge {
    pub to: Label,
    pub args: Vec<From>,
}

#[derive(Debug, Clone, Default)]
pub struct Piece {
    pub params: Vec<Reg>,
    pub ins: Vec<Ins>,
    pub tail: Tail,
    pub cold: bool,
}

/// One function
#[derive(Debug, Clone, Default)]
pub struct Code {
    pub blocks: Vec<Piece>,
    /// For each virtual register, whether it holds a Float
    pub floats: Vec<bool>,
    /// Bytes for `Spot::Out`
    pub out: u32,
    /// Whether it calls anything
    pub calls: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Read. `Must`: only a register will do, not a place on the stack.
    Use,
    MustUse,
    /// Written, and not read before
    Def,
    MustDef,
    /// Read and then written, in a register
    Change,
}

fn mem(m: &mut Mem, see: &mut dyn FnMut(&mut Reg, Role)) {
    if let Spot::Reg(r) = &mut m.base {
        see(r, Role::MustUse);
    }
    if let Some((r, _)) = &mut m.index {
        see(r, Role::MustUse);
    }
}

fn src(s: &mut Src, role: Role, see: &mut dyn FnMut(&mut Reg, Role)) {
    match s {
        Src::Reg(r) => see(r, role),
        Src::Mem(m) => mem(m, see),
        Src::Int(_) => {}
    }
}

/// Every register that stands in an instruction. Those that it uses without saying so are in `hidden`.
pub fn registers(ins: &mut Ins, see: &mut dyn FnMut(&mut Reg, Role)) {
    use Role::*;
    match ins {
        Ins::Moves(moves) => {
            for (to, from) in moves {
                if let From::Reg(r) = from {
                    see(r, Use);
                }
                see(to, Def);
            }
        }
        Ins::Lea(to, m) => {
            mem(m, see);
            see(to, MustDef);
        }
        Ins::LeaCode(to, _) | Ins::Set(_, to) | Ins::Arg(to, _) => see(to, MustDef),
        Ins::Alu(_, to, from) | Ins::Mul(to, from) | Ins::Float(_, to, from) => {
            src(from, Use, see);
            see(to, Change);
        }
        Ins::AluMem(_, m, from) | Ins::Store(_, _, m, from) => {
            mem(m, see);
            src(from, MustUse, see);
        }
        // One of the two can be in memory.
        Ins::Cmp(a, b) => {
            src(a, if matches!(b, Src::Int(_)) { Use } else { MustUse }, see);
            src(b, if matches!(a, Src::Mem(_)) { MustUse } else { Use }, see);
        }
        Ins::Test(a, b) => {
            src(b, Use, see);
            see(a, if matches!(b, Src::Int(_)) { Use } else { MustUse });
        }
        Ins::MulInt(to, from, _) | Ins::IntToFloat(to, from) | Ins::FloatToInt(to, from) => {
            src(from, Use, see);
            see(to, MustDef);
        }
        Ins::Wide(_, _, by) => see(by, Use),
        Ins::Sign | Ins::NoSign => {}
        Ins::One(_, to) | Ins::Shift(_, to, _) | Ins::FloatBits(_, to, _) => see(to, Change),
        Ins::Cmov(_, to, from) | Ins::Pick(_, to, from) => {
            see(from, Use);
            see(to, Change);
        }
        Ins::Load(_, _, to, m) => {
            mem(m, see);
            see(to, MustDef);
        }
        Ins::CountMaybe(r) => see(r, MustUse),
        Ins::FloatCmp(a, b) => {
            src(b, Use, see);
            see(a, MustUse);
        }
        Ins::Call { to, .. } => {
            if let Callee::Code(r) = to {
                see(r, Use);
            }
        }
    }
}

pub fn tail_registers(tail: &mut Tail, see: &mut dyn FnMut(&mut Reg, Role)) {
    if let Tail::Table(m, ..) = tail {
        mem(m, see);
    }
}

/// Registers of the processor that an instruction reads and writes because it cannot do otherwise, one bit for each.
pub fn hidden(ins: &Ins) -> (u32, u32) {
    match ins {
        Ins::Wide(One::WideMul, ..) => (1, 1 | 1 << 2),
        Ins::Wide(..) => (1 | 1 << 2, 1 | 1 << 2),
        Ins::Sign => (1, 1 << 2),
        Ins::NoSign => (0, 1 << 2),
        Ins::Shift(_, _, None) => (1 << 1, 0),
        Ins::Call { uses, kills, .. } => (uses.iter().fold(0, |all, r| all | 1 << r), *kills),
        _ => (0, 0),
    }
}

/// Whether the flags mean something else afterwards
pub fn changes_flags(ins: &Ins) -> bool {
    !matches!(
        ins,
        Ins::Moves(_)
            | Ins::Lea(..)
            | Ins::LeaCode(..)
            | Ins::Set(..)
            | Ins::Cmov(..)
            | Ins::Pick(..)
            | Ins::Load(..)
            | Ins::Store(..)
            | Ins::Arg(..)
            | Ins::Sign
            | Ins::One(One::Not, _)
            | Ins::Float(..)
            | Ins::FloatBits(..)
            | Ins::IntToFloat(..)
            | Ins::FloatToInt(..)
    )
}

/// Whether it looks at the flags
pub fn reads_flags(ins: &Ins) -> bool {
    matches!(ins, Ins::Set(..) | Ins::Cmov(..) | Ins::Pick(..))
}

pub fn edges(tail: &Tail) -> Vec<&Edge> {
    match tail {
        Tail::Jump(e) => vec![e],
        Tail::Branch(_, yes, no) => vec![yes, no],
        Tail::Table(_, _, all) => all.iter().collect(),
        Tail::Return(..) | Tail::Trap => vec![],
    }
}

pub fn edges_mut(tail: &mut Tail) -> Vec<&mut Edge> {
    match tail {
        Tail::Jump(e) => vec![e],
        Tail::Branch(_, yes, no) => vec![yes, no],
        Tail::Table(_, _, all) => all.iter_mut().collect(),
        Tail::Return(..) | Tail::Trap => vec![],
    }
}
