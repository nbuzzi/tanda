//! What a program is between the checker and the code of the processor: values that are made once, blocks with parameters, and nothing
//! that depends on Tanda or on a processor. docs/ir.md says what everything means.
//!
//! Plain data with positions instead of references, because this will be written in Tanda one day.
pub mod abi;
mod change;
mod checks;
mod counters;
pub mod depth;
#[cfg(target_arch = "x86_64")]
pub mod fake;
pub mod flow;
pub mod inline;
pub mod interp;
mod owner;
pub mod random;
mod shorter;
mod steps;
mod text;
mod tidy;
mod verify;
pub use checks::fewer_checks;
pub use owner::verify_ownership;

/// Makes the same program with fewer calls and fewer questions. `limit` gets the module when it has its functions, and says how many calls
/// inside of each other the run allows, when its stack is large enough for all of them.
pub fn improve(module: &mut Module, sizes: inline::Sizes, limit: impl FnOnce(&Module) -> Option<usize>) {
    module.funcs.iter_mut().for_each(tidy::ends);
    inline::inline(module, sizes);
    let limit = limit(module);
    depth::known(module, limit);
    // Before the next, which then takes away the ways that these leave behind.
    counters::proven(module);
    checks::fewer_checks(module);
    for func in &mut module.funcs {
        steps::together(func);
        shorter::shorter(func);
    }
}

pub use text::{parse, print, print_func};
pub use verify::verify;

/// A position in `Func::kinds`
pub type Val = u32;
/// A position in `Func::blocks`
pub type Block = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Int,
    Bool,
    Float,
    /// Null, or one reference to a block on the heap
    Ptr,
    /// A place in memory that nobody counts
    Addr,
}

/// How a part of a value lies in memory
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mem {
    /// 8 bytes
    Int,
    /// 4 bytes without sign, an `Int` in a register
    Tag,
    /// 1 byte
    Bool,
    Float,
    Ptr,
    /// 8 bytes. Only the address of the code in the block of a function: it is in no `Layout`.
    Addr,
}

impl Mem {
    pub fn size(self) -> u32 {
        match self {
            Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => 8,
            Mem::Tag => 4,
            Mem::Bool => 1,
        }
    }
    /// What it is in a register
    pub fn kind(self) -> Kind {
        match self {
            Mem::Int | Mem::Tag => Kind::Int,
            Mem::Bool => Kind::Bool,
            Mem::Float => Kind::Float,
            Mem::Ptr => Kind::Ptr,
            Mem::Addr => Kind::Addr,
        }
    }
}

/// The contents of a box, one item of a list, or what a function captured
#[derive(Debug, Clone, PartialEq, Eq, Default, Hash)]
pub struct Layout {
    /// In bytes, a multiple of the largest part. 0 when there are no parts.
    pub size: u32,
    pub parts: Vec<PartAt>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PartAt {
    pub mem: Mem,
    pub at: u32,
    /// Only for `Ptr`
    pub nullable: bool,
}

/// Blocks on the heap begin with a count (8 bytes), the position in `Module::blocks` (4) and marks (4).
pub const HEAD: u32 = 16;
/// Of a text and of a list: how many bytes or items it has, and how many it has room for
pub const LEN: u32 = 16;
pub const ROOM: u32 = 24;
/// Where the bytes of a text and the items of a list begin
pub const ITEMS: u32 = 32;
/// Of a function value: the address of its code, and where the captured values begin
pub const CODE: u32 = 16;
pub const CAPTURED: u32 = 24;
/// Mark of a text whose bytes are all below 128
pub const ASCII: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// Str and Bytes
    Text,
    /// Items with this layout
    List(u32),
    Box(u32),
    /// Its captured values have this layout
    Func(u32),
    /// Json, until it has a form of its own: only the runtime looks inside
    Value,
    /// A map, whose keys and values have these layouts. `map_entry` says how they lie.
    Map(u32, u32),
}

/// Of a map, which has its number of entries at `LEN` like a list: the address of its entries, one after another in the order in which their
/// keys came. Everything else in a map belongs to the runtime.
pub const ENTRIES: u32 = 32;

/// Where the value begins in an entry of a map, whose key is at 0, and the size of an entry. Both are multiples of 8.
pub fn map_entry(key: &Layout, value: &Layout) -> (u32, u32) {
    let at = key.size.next_multiple_of(8);
    (at, at + value.size.next_multiple_of(8))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Static {
    /// The position in `Module::blocks`, and the bytes
    Text(u32, Vec<u8>),
}

/// A place in the source, as bytes from and to. The third is the position in `Module::funcs`, for whoever reads the IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Site {
    pub start: u32,
    pub end: u32,
    pub func: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Hash)]
pub struct Module {
    pub layouts: Vec<Layout>,
    pub blocks: Vec<BlockKind>,
    pub statics: Vec<Static>,
    pub funcs: Vec<Func>,
    pub sites: Vec<Site>,
    /// Functions that the runtime calls. `main` is the first one.
    pub exports: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Hash)]
pub struct Func {
    pub name: String,
    pub params: Vec<Kind>,
    /// The first one is the status.
    pub results: Vec<Kind>,
    /// The kind of each value
    pub kinds: Vec<Kind>,
    /// The first one is where the function begins. Its parameters are those of the function.
    pub blocks: Vec<Code>,
}

#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Code {
    pub params: Vec<Val>,
    pub insts: Vec<Inst>,
    pub end: End,
    /// Runs rarely: it stands after everything else.
    pub cold: bool,
}

#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Inst {
    pub op: Op,
    /// The values that it makes
    pub out: Vec<Val>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntOp {
    Add,
    Sub,
    Mul,
    /// Toward zero. The next two never get 0, nor the smallest number and -1.
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Sar,
}

/// The second result says that the first one does not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverOp {
    Add,
    Sub,
    Mul,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// Without sign
    Ult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatOp {
    Add,
    Sub,
    Mul,
    Div,
}

/// With a NaN only `Ne` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatCmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum One {
    FloatNeg,
    FloatAbs,
    Sqrt,
    /// Int to Float, to the nearest
    ToFloat,
    /// Float to Int, cut. Only for one that fits
    ToInt,
    /// The same 64 bits
    Bits,
    Unbits,
    Not,
    /// Bool to Int
    Word,
}

#[derive(Debug, Clone, PartialEq, Hash)]
pub enum Op {
    Int(i64),
    Bool(bool),
    /// Its bits, so that every NaN is kept
    Float(u64),
    Null,
    Static(u32),
    /// The address of the code of a function
    Func(u32),
    Context,
    Bin(IntOp, Val, Val),
    Over(OverOp, Val, Val),
    Cmp(Cmp, Val, Val),
    Float2(FloatOp, Val, Val),
    FloatCmp(FloatCmp, Val, Val),
    One(One, Val),
    Select(Val, Val, Val),
    /// From this address and so many bytes further
    Load(Mem, Val, i32),
    Store(Mem, Val, i32, Val),
    /// So many bytes further
    Offset(Val, Val),
    /// `base + index * size + more`
    Item {
        base: Val,
        index: Val,
        size: u32,
        more: i32,
    },
    Retain(Val),
    Release(Val),
    /// Takes so many steps, and says whether `look` has to be called
    Step(u32),
    /// The same with a number that is only known now, which is not negative
    StepBy(Val),
    /// Before a call that counts for depth: says whether it is too deep
    Enter,
    Leave,
    Call(u32, Vec<Val>),
    /// The code, the arguments, and the kinds of the results
    CallPtr(Val, Vec<Val>, Vec<Kind>),
    /// A position in `abi::TABLE`
    Rt(u16, Vec<Val>),
}

/// Where to go, with a value for each parameter
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct To {
    pub block: Block,
    pub args: Vec<Val>,
}

#[derive(Debug, Clone, PartialEq, Hash)]
pub enum End {
    Jump(To),
    /// The first one when the Bool is true
    Branch(Val, To, To),
    Switch(Val, Vec<(i64, To)>, To),
    Ret(Vec<Val>),
    /// Cannot be reached
    Trap,
}

impl Op {
    /// The values that it reads, in order
    pub fn reads(&self) -> Vec<Val> {
        let mut all = vec![];
        self.uses(&mut |v| all.push(v));
        all
    }

    /// Calls `f` with each value that it reads, in order.
    pub fn uses(&self, f: &mut dyn FnMut(Val)) {
        match self {
            Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context => {}
            Op::Step(_) | Op::Enter | Op::Leave => {}
            Op::Bin(_, a, b) | Op::Over(_, a, b) | Op::Cmp(_, a, b) | Op::Float2(_, a, b) | Op::FloatCmp(_, a, b) | Op::Offset(a, b) => {
                f(*a);
                f(*b);
            }
            Op::One(_, a) | Op::Load(_, a, _) | Op::Retain(a) | Op::Release(a) | Op::StepBy(a) => f(*a),
            Op::Store(_, p, _, a) => {
                f(*p);
                f(*a);
            }
            Op::Select(c, a, b) => {
                f(*c);
                f(*a);
                f(*b);
            }
            Op::Item { base, index, .. } => {
                f(*base);
                f(*index);
            }
            Op::Call(_, args) | Op::Rt(_, args) => args.iter().for_each(|a| f(*a)),
            Op::CallPtr(p, args, _) => {
                f(*p);
                args.iter().for_each(|a| f(*a));
            }
        }
    }
}

impl End {
    /// The values that it reads, in order
    pub fn reads(&self) -> Vec<Val> {
        let mut all = vec![];
        self.uses(&mut |v| all.push(v));
        all
    }

    pub fn uses(&self, f: &mut dyn FnMut(Val)) {
        match self {
            End::Jump(to) => to.args.iter().for_each(|a| f(*a)),
            End::Branch(c, a, b) => {
                f(*c);
                a.args.iter().chain(&b.args).for_each(|a| f(*a));
            }
            End::Switch(v, cases, other) => {
                f(*v);
                cases.iter().flat_map(|(_, to)| &to.args).chain(&other.args).for_each(|a| f(*a));
            }
            End::Ret(values) => values.iter().for_each(|a| f(*a)),
            End::Trap => {}
        }
    }

    /// Calls `f` with each way out, in order.
    pub fn ways(&self, f: &mut dyn FnMut(&To)) {
        match self {
            End::Jump(to) => f(to),
            End::Branch(_, a, b) => {
                f(a);
                f(b);
            }
            End::Switch(_, cases, other) => {
                cases.iter().for_each(|(_, to)| f(to));
                f(other);
            }
            End::Ret(_) | End::Trap => {}
        }
    }

    /// The blocks that it leads to, in order
    pub fn to_blocks(&self) -> Vec<Block> {
        let mut all = vec![];
        self.ways(&mut |to| all.push(to.block));
        all
    }
}
