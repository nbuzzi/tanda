//! The runtime of compiled programs: the code of every function in `tanda_ir::abi::TABLE`, and what one run needs around it. docs/ir.md
//! says how compiled code and this crate meet.
//!
//! The interpreter in `crates/vm` is the reference for every message, limit and step here.
mod call;
mod compare;
mod convert;
#[cfg(target_arch = "x86_64")]
mod enter;
mod heap;
mod lists;
mod map;
mod memory;
mod numbers;
mod rows;
mod run;
mod table;
mod text;
mod value;

#[cfg(test)]
mod tests;

pub use memory::Checks;
pub use run::{Context, Limits, Run};
pub use table::FUNCTIONS;
