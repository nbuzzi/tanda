//! The code between the checked tree and the processor: typed, in SSA form, with a text form that can be printed and read.
//!
//! `docs/ir.md` says exactly what each instruction means. In short: a function is a list of blocks, a block has parameters, instructions
//! and one end, and every value is made in one place. Blocks have parameters and there are no phi instructions: what a jump hands over
//! stands at the jump, all of it is handed over at once, and the interpreter and the register allocator need no rule for a special kind of
//! instruction that has to come first.
//!
//! Nothing here knows about Tanda: no types of the language, no errors, no layouts. What the runtime offers is declared by the module.
//!
//! Plain data, with indexes instead of references, because this will be translated to Tanda.
pub mod build;
pub mod graph;
pub mod interp;
pub mod text;
pub mod toy;
pub mod verify;

/// Number of a value inside of its function, a position in `Func::values`.
pub type Val = u32;
/// Position in `Func::blocks`. Block 0 is where the function begins, and its parameters are those of the function.
pub type Block = u32;

/// A value that is made by nobody. `Inst::out` when there is no result.
pub const NONE: Val = u32::MAX;

/// What a register holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    /// A whole number, 64 bits
    I64,
    /// IEEE, 64 bits
    F64,
    /// 0 or 1, never anything else
    Bool,
    /// An address
    Ptr,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Module {
    pub funcs: Vec<Func>,
    /// Functions that can be called from outside, by the program that runs this one. `docs/ir.md` says how.
    pub doors: Vec<u32>,
    pub runtime: Vec<Runtime>,
    pub data: Vec<Data>,
    /// Signatures of indirect calls
    pub sigs: Vec<Sig>,
}

/// Bytes of the source, end not included. The start is less than 2^31.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sig {
    pub params: Vec<Type>,
    pub results: Vec<Type>,
    /// A call has one more result at the end, a Bool: it failed.
    pub fails: bool,
}

/// A function of the runtime that this module calls. The address comes from the table in `tanda_rt::abi`, by the name. The signature is
/// without the context, which every one of them gets as its first argument.
#[derive(Debug, Clone, PartialEq)]
pub struct Runtime {
    pub name: String,
    pub sig: Sig,
    /// It cannot fail, has no effect besides its result, and that depends on its arguments and on the memory that they lead to.
    pub pure: bool,
    /// It reads or changes the cell `FUEL` of the context. Whoever keeps that in a register writes it back before and reads it after.
    pub limits: bool,
}

/// Bytes that exist before the program starts. They can be written, because counts of references are in them, and never run.
/// They begin at an address that 16 divides.
#[derive(Debug, Clone, PartialEq)]
pub struct Data {
    pub name: String,
    pub items: Vec<Item>,
}

/// One after the other, without gaps.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    I64(i64),
    /// The bits, so that no number that is not a number changes
    F64(u64),
    Bytes(Vec<u8>),
    /// The address of the code of a function
    Code(u32),
    /// The address of other data
    Data(u32),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Func {
    pub name: String,
    pub results: Vec<Type>,
    /// It may end with `fail`, and a call of it has one more result, which says so.
    pub fails: bool,
    pub blocks: Vec<BlockData>,
    /// The type of each value
    pub values: Vec<Type>,
    /// Sizes in bytes of the memory that each call has for itself. Every slot begins at an address that 16 divides.
    pub slots: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockData {
    pub params: Vec<Val>,
    pub insts: Vec<Inst>,
    pub end: End,
    /// Seldom run: errors, and the slow way of something. The backend puts it out of the way.
    pub cold: bool,
}

/// `out` is the first result, and the others have the numbers after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub op: Op,
    pub out: Val,
    pub outs: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Int(i64),
    /// The bits
    Float(u64),
    Bool(bool),
    Null,
    /// The address of data, and so many bytes behind it
    Data(u32, i32),
    /// The address of the code of a function
    Code(u32),
    /// The address of a slot of this call
    Slot(u32),
    Bin(Bin, Val, Val),
    /// Two results: the number, and whether it is wrong
    Checked(Checked, Val, Val),
    /// On Bool
    Logic(Logic, Val, Val),
    /// Two of I64, or of Bool or Ptr for `Eq` and `Ne` only
    Compare(Cmp, Val, Val),
    FloatBin(FloatBin, Val, Val),
    FloatUn(FloatUn, Val),
    /// `Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge` only
    FloatCompare(Cmp, Val, Val),
    /// The first value when the condition is true, else the second. Both exist already.
    Select(Type, Val, Val, Val),
    Convert(Convert, Val),
    /// Two results: the number without its fraction, and whether it is wrong
    FloatToInt(Val),
    /// base + index * scale + at
    Address {
        base: Val,
        index: Option<Val>,
        scale: i32,
        at: i32,
    },
    Load {
        mem: Mem,
        base: Val,
        at: i32,
    },
    Store {
        mem: Mem,
        base: Val,
        at: i32,
        value: Val,
    },
    Call(u32, Vec<Val>),
    /// The code, a position in `Module::sigs`, the arguments
    CallIndirect(Val, u32, Vec<Val>),
    CallRuntime(u32, Vec<Val>),
    /// One more owner. `maybe`: the address can be null, and then nothing is done.
    Retain {
        object: Val,
        maybe: bool,
    },
    /// One owner less. The last one calls the runtime function `drop` with the address and `ty`.
    Release {
        object: Val,
        ty: u32,
        maybe: bool,
    },
    /// Whether there is exactly one owner
    Unique(Val),
    /// Takes so much from the fuel. True: there was not enough.
    Step(Val),
    /// One call deeper. True: that is too deep, and nothing was changed.
    Enter,
    Leave,
    /// The error that is on its way out happened here, unless it has a place already.
    Place(Place),
}

/// Whole numbers. What does not fit is cut off to 64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    /// The upper 64 bits of the product with 128 bits, with sign
    MulHigh,
    /// Toward zero. The divisor is neither 0 nor -1: who writes this instruction knows that.
    Div,
    Rem,
    And,
    Or,
    Xor,
    /// Shifts use the lowest 6 bits of the second number.
    Shl,
    Shr,
    /// Fills with zeros
    ShrZero,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    Add,
    Sub,
    Mul,
    /// Wrong when the divisor is 0, and for the smallest number divided by -1
    Div,
    /// Wrong when the divisor is 0. The rest of a division by -1 is 0.
    Rem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logic {
    And,
    Or,
    Xor,
}

/// The last four compare numbers without sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Below,
    BelowEq,
    Above,
    AboveEq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatBin {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatUn {
    Neg,
    Abs,
    Sqrt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Convert {
    IntToFloat,
    BoolToInt,
    /// The same 64 bits as a whole number, and back
    FloatBits,
    BitsFloat,
}

/// How a value lies in memory. `U8` and `U32` are an I64 in a register: reading fills with zeros, writing drops the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mem {
    I64,
    F64,
    /// One byte, 0 or 1
    Bool,
    Ptr,
    U8,
    U32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub block: Block,
    pub args: Vec<Val>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum End {
    Jump(Target),
    Branch {
        cond: Val,
        yes: Target,
        no: Target,
    },
    /// By the value of an I64
    Switch {
        value: Val,
        cases: Vec<(i64, Target)>,
        other: Target,
    },
    Return(Vec<Val>),
    /// Leaves the function without results. The error is in the context.
    Fail,
    /// Nobody gets here.
    #[default]
    Unreachable,
}

/// The first cells of the context, in bytes from its address. Everything behind them belongs to the runtime alone. No
/// instruction gives the address of the context: only `Step`, `Enter`, `Leave`, `Place` and calls of the runtime use these cells.
pub mod context {
    /// Where a function of the runtime that can fail leaves its result
    pub const OUT: i32 = 0;
    /// The steps that `Step` may still take before somebody has to look
    pub const FUEL: i32 = 8;
    /// The calls that may still be opened
    pub const ROOM: i32 = 16;
    /// Where the error on its way out happened, see `Place::cell`
    pub const PLACE: i32 = 24;
    pub const SIZE: usize = 32;
}

/// What all objects on the heap, and data that looks like one, begin with. docs/decisions/001-layout.md has the rest.
pub mod object {
    /// Owners
    pub const COUNT: i32 = 0;
    /// Items, entries or bytes that are in use
    pub const LEN: i32 = 8;
    /// Those that there is room for
    pub const CAP: i32 = 16;
    /// Depends on the kind of object
    pub const INFO: i32 = 24;
    /// Where the contents begin
    pub const BODY: i32 = 32;
    /// The count of data in the image. It never gets to 0 and never to 1.
    pub const FOREVER: i64 = 1 << 62;
}

/// The name of the function that `Release` calls for the last owner: `(ptr, i64)`, the object and its type.
pub const DROP: &str = "drop";
/// The most arguments that a function of the runtime has, without the context.
pub const MAX_ARGS: usize = 7;

impl Place {
    /// How a place is written in the context. 0 is no place.
    pub fn cell(self) -> u64 {
        1 << 63 | (self.start as u64) << 32 | self.end as u64
    }
    pub fn from_cell(cell: u64) -> Option<Place> {
        (cell != 0).then_some(Place { start: (cell >> 32) as u32 & 0x7fff_ffff, end: cell as u32 })
    }
}

impl Mem {
    pub fn size(self) -> u32 {
        match self {
            Mem::I64 | Mem::F64 | Mem::Ptr => 8,
            Mem::U32 => 4,
            Mem::Bool | Mem::U8 => 1,
        }
    }
    /// The type of the register
    pub fn ty(self) -> Type {
        match self {
            Mem::I64 | Mem::U8 | Mem::U32 => Type::I64,
            Mem::F64 => Type::F64,
            Mem::Bool => Type::Bool,
            Mem::Ptr => Type::Ptr,
        }
    }
}

impl Item {
    pub fn size(&self) -> usize {
        match self {
            Item::Bytes(bytes) => bytes.len(),
            _ => 8,
        }
    }
}

impl Data {
    pub fn size(&self) -> usize {
        self.items.iter().map(Item::size).sum()
    }
}

impl Sig {
    /// What a call gives: the results, and whether it failed.
    pub fn outs(&self) -> Vec<Type> {
        let mut outs = self.results.clone();
        if self.fails {
            outs.push(Type::Bool);
        }
        outs
    }
}

impl Func {
    pub fn params(&self) -> &[Val] {
        self.blocks.first().map_or(&[], |b| &b.params)
    }
    pub fn sig(&self) -> Sig {
        let params = self.params().iter().map(|v| self.values[*v as usize]).collect();
        Sig { params, results: self.results.clone(), fails: self.fails }
    }
    /// A new value, that something has to make
    pub fn value(&mut self, ty: Type) -> Val {
        self.values.push(ty);
        self.values.len() as Val - 1
    }
}

impl Inst {
    /// The numbers of its results
    pub fn results(&self) -> std::ops::Range<Val> {
        if self.outs == 0 {
            0..0
        } else {
            self.out..self.out + self.outs
        }
    }
}

impl Module {
    pub fn func(&self, name: &str) -> Option<u32> {
        self.funcs.iter().position(|f| f.name == name).map(|i| i as u32)
    }
    pub fn runtime(&self, name: &str) -> Option<u32> {
        self.runtime.iter().position(|r| r.name == name).map(|i| i as u32)
    }
    /// The position of this signature. It is added when it is new.
    pub fn sig(&mut self, sig: Sig) -> u32 {
        if let Some(i) = self.sigs.iter().position(|s| *s == sig) {
            return i as u32;
        }
        self.sigs.push(sig);
        self.sigs.len() as u32 - 1
    }

    /// The types of the results. They follow from the instruction alone, not from its operands. None: it names something that is not there.
    pub fn outs(&self, op: &Op) -> Option<Vec<Type>> {
        use Type::*;
        Some(match op {
            Op::Int(_) | Op::Bin(..) => vec![I64],
            Op::Float(_) | Op::FloatBin(..) | Op::FloatUn(..) => vec![F64],
            Op::Bool(_) | Op::Logic(..) | Op::Compare(..) | Op::FloatCompare(..) | Op::Unique(_) | Op::Step(_) | Op::Enter => vec![Bool],
            Op::Null | Op::Data(..) | Op::Code(_) | Op::Slot(_) | Op::Address { .. } => vec![Ptr],
            Op::Checked(..) | Op::FloatToInt(_) => vec![I64, Bool],
            Op::Select(ty, ..) => vec![*ty],
            Op::Convert(Convert::IntToFloat | Convert::BitsFloat, _) => vec![F64],
            Op::Convert(Convert::BoolToInt | Convert::FloatBits, _) => vec![I64],
            Op::Load { mem, .. } => vec![mem.ty()],
            Op::Call(f, _) => {
                let f = self.funcs.get(*f as usize)?;
                Sig { params: vec![], results: f.results.clone(), fails: f.fails }.outs()
            }
            Op::CallIndirect(_, sig, _) => self.sigs.get(*sig as usize)?.outs(),
            Op::CallRuntime(f, _) => self.runtime.get(*f as usize)?.sig.outs(),
            Op::Store { .. } | Op::Retain { .. } | Op::Release { .. } | Op::Leave | Op::Place(_) => vec![],
        })
    }

    /// Whether an instruction can be taken away when nobody uses its results, and put together with another one that is the same. When it
    /// reads memory (`reads`), only while nothing in between writes. `Div`, `Rem` and everything that reads memory may not be moved up
    /// past the branch that made sure of the divisor or the address.
    pub fn pure(&self, op: &Op) -> bool {
        match op {
            Op::CallRuntime(f, _) => self.runtime[*f as usize].pure,
            Op::Call(..) | Op::CallIndirect(..) | Op::Store { .. } | Op::Retain { .. } | Op::Release { .. } => false,
            Op::Step(_) | Op::Enter | Op::Leave | Op::Place(_) => false,
            _ => true,
        }
    }

    pub fn reads(&self, op: &Op) -> bool {
        matches!(op, Op::Load { .. } | Op::Unique(_) | Op::Call(..) | Op::CallIndirect(..) | Op::CallRuntime(..))
    }
}

/// Every value that an instruction uses, in the order of its text. The function below has the same list, and a test compares them.
pub fn uses(op: &Op, mut see: impl FnMut(Val)) {
    match op {
        Op::Int(_) | Op::Float(_) | Op::Bool(_) | Op::Null | Op::Data(..) | Op::Code(_) | Op::Slot(_) => {}
        Op::Enter | Op::Leave | Op::Place(_) => {}
        Op::Bin(_, a, b) | Op::Checked(_, a, b) | Op::Logic(_, a, b) | Op::Compare(_, a, b) => [*a, *b].into_iter().for_each(see),
        Op::FloatBin(_, a, b) | Op::FloatCompare(_, a, b) => [*a, *b].into_iter().for_each(see),
        Op::FloatUn(_, a) | Op::Convert(_, a) | Op::FloatToInt(a) | Op::Unique(a) | Op::Step(a) => see(*a),
        Op::Select(_, c, a, b) => [*c, *a, *b].into_iter().for_each(see),
        Op::Address { base, index, .. } => {
            see(*base);
            index.iter().for_each(|i| see(*i));
        }
        Op::Load { base, .. } => see(*base),
        Op::Store { base, value, .. } => [*base, *value].into_iter().for_each(see),
        Op::Call(_, args) | Op::CallRuntime(_, args) => args.iter().for_each(|v| see(*v)),
        Op::CallIndirect(code, _, args) => {
            see(*code);
            args.iter().for_each(|v| see(*v));
        }
        Op::Retain { object, .. } | Op::Release { object, .. } => see(*object),
    }
}

/// The same, to put other values in their place.
pub fn uses_mut(op: &mut Op, mut see: impl FnMut(&mut Val)) {
    match op {
        Op::Int(_) | Op::Float(_) | Op::Bool(_) | Op::Null | Op::Data(..) | Op::Code(_) | Op::Slot(_) => {}
        Op::Enter | Op::Leave | Op::Place(_) => {}
        Op::Bin(_, a, b) | Op::Checked(_, a, b) | Op::Logic(_, a, b) | Op::Compare(_, a, b) => [a, b].into_iter().for_each(see),
        Op::FloatBin(_, a, b) | Op::FloatCompare(_, a, b) => [a, b].into_iter().for_each(see),
        Op::FloatUn(_, a) | Op::Convert(_, a) | Op::FloatToInt(a) | Op::Unique(a) | Op::Step(a) => see(a),
        Op::Select(_, c, a, b) => [c, a, b].into_iter().for_each(see),
        Op::Address { base, index, .. } => {
            see(base);
            index.iter_mut().for_each(see);
        }
        Op::Load { base, .. } => see(base),
        Op::Store { base, value, .. } => [base, value].into_iter().for_each(see),
        Op::Call(_, args) | Op::CallRuntime(_, args) => args.iter_mut().for_each(see),
        Op::CallIndirect(code, _, args) => {
            see(code);
            args.iter_mut().for_each(see);
        }
        Op::Retain { object, .. } | Op::Release { object, .. } => see(object),
    }
}

/// The values that the end of a block uses, with what it hands to other blocks.
pub fn end_uses(end: &End, mut see: impl FnMut(Val)) {
    match end {
        End::Branch { cond, .. } => see(*cond),
        End::Switch { value, .. } => see(*value),
        End::Return(values) => values.iter().for_each(|v| see(*v)),
        End::Jump(_) | End::Fail | End::Unreachable => {}
    }
    targets(end).iter().flat_map(|t| &t.args).for_each(|v| see(*v));
}

/// The same, to put other values in their place.
pub fn end_uses_mut(end: &mut End, mut see: impl FnMut(&mut Val)) {
    match end {
        End::Branch { cond, .. } => see(cond),
        End::Switch { value, .. } => see(value),
        End::Return(values) => values.iter_mut().for_each(&mut see),
        End::Jump(_) | End::Fail | End::Unreachable => {}
    }
    for target in targets_mut(end) {
        target.args.iter_mut().for_each(&mut see);
    }
}

/// Where a block goes on. A block can be there twice.
pub fn targets(end: &End) -> Vec<&Target> {
    match end {
        End::Jump(t) => vec![t],
        End::Branch { yes, no, .. } => vec![yes, no],
        End::Switch { cases, other, .. } => cases.iter().map(|(_, t)| t).chain([other]).collect(),
        End::Return(_) | End::Fail | End::Unreachable => vec![],
    }
}

pub fn targets_mut(end: &mut End) -> Vec<&mut Target> {
    match end {
        End::Jump(t) => vec![t],
        End::Branch { yes, no, .. } => vec![yes, no],
        End::Switch { cases, other, .. } => cases.iter_mut().map(|(_, t)| t).chain([other]).collect(),
        End::Return(_) | End::Fail | End::Unreachable => vec![],
    }
}
