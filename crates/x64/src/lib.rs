//! From the IR to machine code for x86-64: which instructions, which registers, which bytes.
//!
//! **Owner: the backend agent.** State: a stub. `compile` refuses every module.
//!
//! It knows nothing about Tanda, and is finished when every example in `tanda_ir::toy::PROGRAMS` does what its lines say on both systems.
//! `tanda_ir::toy::check` runs them, with a function that calls machine code instead of the interpreter. docs/ir.md says what each
//! instruction means, the first lines of `crates/rt/src/abi.rs` have the convention of both systems.
//!
//! The image is one block of memory: the code, then, at the next multiple of `PAGE`, the data. Code finds data by its distance, and calls
//! the runtime through cells in the data. So nothing in the code depends on where it is loaded, all places that do are in the data
//! (`Object::fixes`), and the code is never written after it was copied. The same bytes go into a file later.
use tanda_ir::Module;

/// The data begins at a multiple of this. No system that is supported has smaller pages.
pub const PAGE: usize = 4096;

/// Whose C convention the doors have and the runtime is called with
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    /// Linux, macOS and others
    SystemV,
}

impl System {
    /// The one that this program runs on
    pub fn here() -> System {
        if cfg!(windows) {
            System::Windows
        } else {
            System::SystemV
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Object {
    pub code: Vec<u8>,
    /// `Module::data` and the cells for the runtime, and constants if the backend likes
    pub data: Vec<u8>,
    /// Cells of 8 bytes in the data that get an address when it is loaded
    pub fixes: Vec<Fix>,
    /// Where each function of `Module::doors` can be entered, in bytes from the beginning of the code. docs/ir.md, "From outside", has the
    /// signature.
    pub doors: Vec<u32>,
    /// Where each function begins, for looking at the code
    pub funcs: Vec<u32>,
    /// The most bytes of the stack that one call of any function takes, with everything: return address, saved registers, arguments
    pub frame: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fix {
    /// Bytes from the beginning of the data, a multiple of 8
    pub at: u32,
    pub to: To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// So many bytes from the beginning of the code
    Code(u32),
    /// So many bytes from the beginning of the data
    Data(u32),
    /// The function at this position in `Module::runtime`
    Runtime(u32),
}

impl Object {
    /// Bytes from the beginning of the image to the data
    pub fn data_at(&self) -> usize {
        self.code.len().next_multiple_of(PAGE)
    }
}

/// The module has passed `tanda_ir::verify`. An error is something that is too large for this backend, never an instruction that it does
/// not know.
pub fn compile(_module: &Module, _system: System) -> Result<Object, String> {
    Err("the machine code is not written yet".into())
}
