//! Calls functions of the libraries of the system. This crate turns the values of the language into words of the processor, calls, and
//! turns the result back. `load.rs` finds the function, `machine.rs` has the few instructions that make the call.
//!
//! All `unsafe` code for libraries is in here. What it promises: whatever the values are, every word that a function gets has the type
//! that its declaration says, every pointer to memory of the program is good for the whole call, and only memory lent with `out bytes`
//! may be written. What it cannot promise: that the declaration is right, and that the library does what it says. A wrong declaration
//! can crash the program or worse, exactly as in C. That is why nothing gets here that the user has not allowed by name.
//!
//! It works on x86-64, on Windows and Linux. Elsewhere it builds and every call is an error.
mod file;

pub use file::{identity, Identity};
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

/// Where a function begins. It stays there, because no library is ever unloaded.
#[derive(Debug, Clone, Copy)]
pub struct Address {
    #[allow(dead_code)]
    function: usize,
    library: usize,
}

impl Address {
    /// A number for its library, the same one under all of its names
    pub fn library(&self) -> usize {
        self.library
    }
}

/// A function, and the one that closes its library when that is another one
#[derive(Debug, Clone, Copy)]
pub struct Found {
    pub function: Address,
    pub closing: Option<Address>,
}

/// Asked again and again while something else has to end first. An error ends the waiting, and is what the caller gets.
pub type Going<'a> = &'a dyn Fn() -> Result<(), Error>;

/// Told `true` right before a library is loaded, because its own code runs already then, and `false` when it could not be loaded and none ran.
pub type Runs<'a> = &'a mut dyn FnMut(bool);

/// Loads the library when it is not there yet, and finds the function. The function that closes
/// the library is looked for too, so that it is not missing at the end: whoever calls it then takes the address that it got before the first
/// call. A file that is gone, or another one than when it was loaded, is an error, because the system would give the old one. Only one is loaded
/// at a time, and `going` is asked while this waits for its turn.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
pub fn find(library: Library, function: &Extern, runs: Runs, going: Going) -> Result<Found, Error> {
    let closing = match function.closing.as_ref().filter(|c| c.name != function.name) {
        Some(closing) => Some(here::load::find(library, &function.lib, &closing.name, runs, going).map_err(|mut error| {
            if error.code == "R012" {
                error.msg.push_str(", and that call closes it");
            }
            error
        })?),
        None => None,
    };
    let function = here::load::find(library, &function.lib, &function.name, runs, going)?;
    Ok(Found { function, closing })
}

/// Is this file, under any of its names, in the memory of this process as a library?
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
pub fn is_loaded(path: &Path) -> bool {
    here::load::is_loaded(path)
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux"))))]
pub fn is_loaded(_: &Path) -> bool {
    false
}

/// Calls the function that `find` found. The arguments have the types of its declaration, and the ones for `out bytes` are changed in place,
/// as the only copy of their bytes, also when the call then ends with an error. `Extern::enter` is told right before the function begins.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
pub fn enter(address: Address, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
    here::words::call(address.function, function, args)
}

/// Both together
pub fn call(library: Library, function: &Extern, args: &mut [Value], runs: Runs) -> Result<Value, Error> {
    enter(find(library, function, runs, &|| Ok(()))?.function, function, args)
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux"))))]
pub fn enter(_: Address, function: &Extern, _: &mut [Value]) -> Result<Value, Error> {
    Err(fail(format!("{} cannot be called here", function.name)))
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux"))))]
pub fn find(_: Library, function: &Extern, _: Runs, _: Going) -> Result<Found, Error> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let here = if os.is_empty() { arch.to_string() } else { format!("{os} on {arch}") };
    Err(fail(format!("{} cannot be called: libraries work on x86-64 with Windows or Linux, and this is {here}", function.name)))
}
