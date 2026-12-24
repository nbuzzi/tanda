//! Calls functions of the libraries of the system. This crate turns the values of the language into words of the processor, calls, and
//! turns the result back. `load.rs` finds the function, `machine.rs` has the few instructions that make the call.
//!
//! All `unsafe` code for libraries is in here. What it promises: whatever the values are, every word that a function gets has the type
//! that its declaration says, every pointer to memory of the program is good for the whole call, and only memory lent with `out bytes`
//! may be written. What it cannot promise: that the declaration is right, and that the library does what it says. A wrong declaration
//! can crash the program or worse, exactly as in C. That is why nothing gets here that the user has not allowed by name.
//!
//! It works on x86-64, on Windows and Linux. Elsewhere it builds and every call is an error.
use std::path::Path;
use tanda_core::{Error, Extern, Value};

/// Where a library is looked for.
#[derive(Debug, Clone, Copy)]
pub enum Library<'a> {
    /// Only in the folders of the system
    Name(&'a str),
    /// Exactly this file, never searched for
    File(&'a Path),
}

pub use tanda_core::foreign::is_path;

fn fail(msg: impl Into<String>) -> Error {
    Error::new("R012", msg)
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
mod here {
    pub mod load;
    pub mod machine;
    pub mod words;
}

/// Calls the function. The arguments have the types of its declaration, and the ones for `out bytes` are changed in place, as the only
/// copy of their bytes, also when the call then ends with an error. `start` is told when the library is there, and `Extern::enter` right
/// before the function begins. The function that closes the library is looked for before the first call, so that it is not missing at the end.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
pub fn call(library: Library, function: &Extern, args: &mut [Value], start: impl FnOnce()) -> Result<Value, Error> {
    let mut start = Some(start);
    if let Some(closing) = function.closing.as_ref().filter(|c| !c.is_owed() && c.name != function.name) {
        here::load::find(library, &function.lib, &closing.name, &mut start).map_err(|mut error| {
            error.msg.push_str(", and that call closes it");
            error
        })?;
    }
    let address = here::load::find(library, &function.lib, &function.name, &mut start)?;
    here::words::call(address, function, args)
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux"))))]
pub fn call(_: Library, function: &Extern, _: &mut [Value], _: impl FnOnce()) -> Result<Value, Error> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let here = if os.is_empty() { arch.to_string() } else { format!("{os} on {arch}") };
    Err(fail(format!("{} cannot be called: libraries work on x86-64 with Windows or Linux, and this is {here}", function.name)))
}
