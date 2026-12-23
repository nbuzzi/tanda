//! The runtime of native code: what a program calls while it runs. Today it is Rust over `crates/std` and the host; later each function is
//! replaced by one written in Tanda.
//!
//! **Owner: the runtime agent**, all but two files. `abi.rs` (the table) and `layout.rs` (how a value lies in memory) are the contract with
//! the lowering and the machine code: a change there is a small commit of its own that says who has to follow. New functions may be added.
//!
//! State: the table, the layouts, the context, the steps and the simple errors work. Every function that calls `missing` is only a name
//! so far, and ends the process with a message when somebody calls it. `border` is a stub as well.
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
pub mod json;
pub mod layout;
pub mod limits;
pub mod lists;
pub mod maps;
pub mod memory;
pub mod text;
pub mod values;

pub use context::{Call, Check, Context, Limits, Tables};

/// A function of the table that nobody has written yet. It cannot panic, because it was called by generated code.
#[cold]
fn missing(name: &str) -> ! {
    eprintln!("tanda_rt: {name} is not written yet");
    std::process::abort()
}

#[cfg(test)]
mod tests;
