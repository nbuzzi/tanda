//! The runtime of native code: what a program calls while it runs. Today it is Rust over `crates/std` and the host; later each function is
//! replaced by one written in Tanda.
//!
//! **Owner: the runtime agent**, all but two files. `abi.rs` (the table) and `layout.rs` (how a value lies in memory) are the contract with
//! the lowering and the machine code: a change there is a small commit of its own that says who has to follow. New functions may be added.
//!
//! State: every function of the table works. What is slow on purpose, until somebody needs it to be fast: Json is a `Value` of the
//! interpreter in an object, and a builtin that is not in `quick` converts its arguments and its result (`border`).
//!
//! | File | |
//! |---|---|
//! | `context`, `limits` | a run: its cells, its steps, its clock, its error |
//! | `heap` | blocks of memory. `watch` and `fail_after` are for tests |
//! | `object` | the head of an object, owners, the parts of a value. It says why the unsafe code of this crate is sound |
//! | `memory` | making objects, and taking them apart without the stack |
//! | `lists`, `maps`, `text`, `json`, `values` | what the table says about each |
//! | `border` | between values in memory and `tanda_core::Value` |
//! | `builtins`, `quick` | all other builtins: the way over the border, and those that need none |
//! | `errors`, `words` | errors with the words of `crates/vm`, `try`, and the wall that stops a panic |
//!
//! What the owner has to keep in mind, besides `abi`:
//! - `drop` and everything that frees or copies must not use the stack for what is nested deeply.
//! - The items of a list and of a map come from files and the network: the hash has a seed for each run or is safe by its construction.
//! - Memory is counted, so that a test can see that nothing is left, and freed memory can be filled with a pattern.
//! - Work that does not count calls `limits::hurry`, or a program that copies much looks at the clock too seldom.
pub mod abi;
pub mod border;
pub mod builtins;
pub mod context;
pub mod errors;
pub mod heap;
pub mod json;
pub mod layout;
pub mod limits;
pub mod lists;
pub mod maps;
pub mod memory;
pub mod object;
pub mod quick;
pub mod text;
pub mod values;
pub mod words;

pub use context::{Call, Check, Context, Limits, Tables};

#[cfg(test)]
mod tests;
