//! From the checked tree to the IR: layouts, owners, matches, contracts, errors, steps and `try`.
//!
//! **Owner: the lowering agent.** `program` has the whole, `func` what a function under construction knows, `ssa` turns variables into
//! values, `live` finds the last use of each variable, and `expr`, `place`, `pattern`, `builtins` and `consts` have the language.
//!
//! It depends on `tanda_rt` for two files that are only tables, `layout` and `abi`, and on nothing from outside of this repository.
//!
//! What it has to give, besides an IR that `tanda_ir::verify` accepts (docs/ir.md, docs/decisions/001 to 003):
//! - The functions of the runtime are declared with `tanda_rt::abi::declare` and never by hand.
//! - Every entry is a door `(args: ptr, result: ptr) fails`. `args` leads to the arguments side by side, as `Types::add_fields` lays them
//!   out, and they still belong to the caller; `result` leads to room for the result, which belongs to the caller afterwards.
//! - The code of a function value has the signature `(object, parts of the parameters ...) -> (parts of the result ...) fails`, always with
//!   `fails`, because the caller does not know which function it is. The object is lent.
//! - Between functions the parts of parameters are handed over with their owners: the called function releases them. The object of a
//!   function value is the exception. This is a matter of this crate alone and can change.
//! - `fail` leaves nothing behind: what the function owns is released on the way out.
//! - What cannot be lowered is `Unsupported`, with the name of the construct. Never something that is almost right.
mod builtins;
mod consts;
mod expr;
mod func;
mod live;
mod pattern;
mod place;
mod program;
mod ssa;

use tanda_core::{hir, Span};
use tanda_ir::Module;
use tanda_rt::layout::Ty;
use tanda_rt::Tables;

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Also an entry for each function of the program, so that a host can call it by name
    pub functions: bool,
    /// Also an entry for each `test`
    pub tests: bool,
}

/// What native code cannot do yet. The program is fine, and the interpreter runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    /// The construct, for a person: "par_map", "a match on Json"
    pub what: String,
    pub span: Option<Span>,
}

impl Unsupported {
    pub fn new(what: impl Into<String>, span: Option<Span>) -> Unsupported {
        Unsupported { what: what.into(), span }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Main,
    /// Position in `hir::Program::funcs`
    Function(u32),
    /// Position in `hir::Program::tests`
    Test(u32),
}

/// Something that can be called from outside.
#[derive(Debug, Clone)]
pub struct Entry {
    pub what: What,
    /// Position in `Module::doors`
    pub door: u32,
    /// From `Types::add_fields`
    pub args: Ty,
    pub result: Ty,
}

#[derive(Debug, Clone)]
pub struct Lowered {
    pub module: Module,
    pub tables: Tables,
    /// The first one is `What::Main`.
    pub entries: Vec<Entry>,
}

pub fn lower(program: &hir::Program, options: &Options) -> Result<Lowered, Unsupported> {
    program::lower(program, options)
}
