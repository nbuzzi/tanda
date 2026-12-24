//! Who puts what where at a call, and which registers mean something everywhere.
//!
//! **Between functions of the module.** The first 8 arguments that are no Floats are in `INTS`, the first 8 Floats in xmm0 to xmm7, the
//! others lie on the stack above the return address, 8 bytes each, in their order. Results go the same way, and those for the stack lie
//! behind the arguments. A function that can fail says so with the carry flag: set when it failed. No register is kept by the called
//! function, but the caller knows which ones a function loses when that one was compiled before (`Kills` in lib.rs), so nothing is saved
//! that nobody touches. `rsp` is a multiple of 16 at each call.
//!
//! **Always the same in the whole module:** r14 has the context. r15 has the steps that are left when anything in the module counts them
//! (`step`), r13 the calls that may still be opened when anything opens one (`enter`). A door reads them from the context and writes them
//! back. The fuel is written back around functions of the runtime that say `limits`. The room is not: no function of the runtime
//! touches it, and so none may enter a door again with the same context.
//!
//! **With the runtime and at doors:** the C convention of the system, see `crates/rt/src/abi.rs`.
use crate::encode::*;
use crate::machine::{Reg, FLOATS};
use crate::System;
use tanda_ir::{Module, Op, Type};

pub const CONTEXT: Reg = R14 as Reg;
pub const FUEL: Reg = R15 as Reg;
pub const ROOM: Reg = R13 as Reg;

/// xmm15 belongs to `emit`, for moves between two places in memory and around a circle.
pub const SCRATCH: Reg = FLOATS + 15;

const INTS: [Reg; 8] = [RAX as Reg, RCX as Reg, RDX as Reg, RSI as Reg, RDI as Reg, R8 as Reg, R9 as Reg, 10];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pins {
    pub fuel: bool,
    pub room: bool,
}

pub fn pins(module: &Module) -> Pins {
    let any = |test: fn(&Op) -> bool| module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts).any(|i| test(&i.op));
    Pins { fuel: any(|op| matches!(op, Op::Step(_))), room: any(|op| matches!(op, Op::Enter | Op::Leave)) }
}

/// Registers that the allocator may use, one bit for each
pub fn usable(pins: Pins) -> u32 {
    let taken = 1 << RSP | 1 << CONTEXT | (pins.fuel as u32) << FUEL | (pins.room as u32) << ROOM | 1 << SCRATCH;
    !taken
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    Reg(Reg),
    /// Bytes from the beginning of what lies on the stack
    Stack(u32),
}

/// Where each value goes, and how many bytes of the stack that takes. `from` is where the stack begins to be free.
pub fn places(types: &[Type], from: u32) -> (Vec<Where>, u32) {
    let (mut ints, mut floats, mut stack) = (0, 0, from);
    let mut one = |ty: &Type| {
        if *ty == Type::F64 && floats < 8 {
            floats += 1;
            return Where::Reg(FLOATS + floats - 1);
        }
        if *ty != Type::F64 && ints < INTS.len() {
            ints += 1;
            return Where::Reg(INTS[ints - 1]);
        }
        stack += 8;
        Where::Stack(stack - 8)
    };
    let all = types.iter().map(&mut one).collect();
    (all, stack)
}

/// The C convention of a system
pub struct Outside {
    /// The registers for whole arguments, the context first
    pub args: &'static [u8],
    /// Bytes on the stack before the first argument there
    pub shadow: u32,
    /// Registers that a called function may change
    pub kills: u32,
}

pub fn outside(system: System) -> Outside {
    // rax rcx rdx r8 to r11
    let ints = 0b1111_0000_0111;
    match system {
        System::Windows => Outside { args: &[RCX, RDX, R8, R9], shadow: 32, kills: ints | 0x3f << FLOATS },
        System::SystemV => Outside { args: &[RDI, RSI, RDX, RCX, R8, R9], shadow: 0, kills: ints | 1 << RSI | 1 << RDI | 0xffff << FLOATS },
    }
}
