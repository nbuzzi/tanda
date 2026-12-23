//! Puts native code together: tree, IR, passes, machine code, memory. The only crate that others use.
//!
//! **Owner: the agent of the tests and the glue.** State: `compile` goes through all parts and ends at the first one that is not written,
//! today the lowering, with `Unsupported`. `run_counted` and `call_counted` are stubs. They need memory that is first written and then run
//! (`VirtualAlloc` and `VirtualProtect`, `mmap` and `mprotect`), never both at the same time, and data that can never be run.
//!
//! How to use it: when `compile` or `fits` say `Unsupported`, run the same tree with `tanda_vm`. That is not an error of the program, and
//! a command that was asked for native code says that it did not get it.
use tanda_core::{hir, Error, Host, Value};
use tanda_lower::Lowered;
use tanda_vm::Limits;
use tanda_x64::{Object, System};

pub use tanda_lower::{Entry, Unsupported, What};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub lower: tanda_lower::Options,
    pub opt: tanda_opt::Options,
}

/// A program in machine code. It can run many times, also on several threads at once, and belongs to no host.
#[derive(Debug)]
pub struct Image {
    pub lowered: Lowered,
    pub object: Object,
}

/// Stack that the runtime itself may need on top of the calls of the program
const RUNTIME_STACK: u64 = 1 << 20;
/// The most stack that a run asks for. The system only gives what is used.
const MAX_STACK: u64 = 1 << 30;

pub fn compile(program: &hir::Program, options: &Options) -> Result<Image, Unsupported> {
    let mut lowered = tanda_lower::lower(program, &options.lower)?;
    let mistake = |msg: String| Unsupported::new(msg, None);
    if options.opt.verify {
        tanda_ir::verify::verify(&lowered.module).map_err(mistake)?;
    }
    tanda_opt::optimize(&mut lowered.module, &options.opt).map_err(mistake)?;
    let object = tanda_x64::compile(&lowered.module, System::here()).map_err(mistake)?;
    Ok(Image { lowered, object })
}

/// The stack for a run with these limits, or why there is none: calls of native code are on the stack of the system, those of the
/// interpreter are not. Every run asks this first.
pub fn fits(image: &Image, limits: &Limits) -> Result<u64, Unsupported> {
    // One more: the first function is not counted as a call.
    let calls = (limits.depth as u64).saturating_add(1);
    let bytes = calls.saturating_mul(image.object.frame as u64).saturating_add(RUNTIME_STACK);
    if bytes > MAX_STACK {
        return Err(Unsupported::new(format!("{} calls inside of each other", limits.depth), None));
    }
    Ok(bytes)
}

/// Runs the statements of a program and gives its value. Like the interpreter it refuses a result that is
/// nested more than 300 levels (R009). The caller calls `declare` before and `commit` after, as with `tanda_vm::run`.
pub fn run(image: &Image, host: &dyn Host, limits: &Limits) -> Result<Value, Error> {
    run_counted(image, host, limits).0
}

/// The same, and the steps: as many as `tanda_vm::run_counted` gives.
pub fn run_counted(image: &Image, host: &dyn Host, limits: &Limits) -> (Result<Value, Error>, u64) {
    call_counted(image, &What::Main, &[], host, limits)
}

/// Calls an entry with these values. It checks them, because they come from outside of the program. After an error it can be called again.
pub fn call_counted(image: &Image, what: &What, _args: &[Value], _host: &dyn Host, limits: &Limits) -> (Result<Value, Error>, u64) {
    let there = image.lowered.entries.iter().any(|e| e.what == *what);
    let why = match fits(image, limits) {
        _ if !there => format!("there is no entry {what:?}"),
        Err(unsupported) => format!("native code cannot do this: {}", unsupported.what),
        Ok(_) => "native code cannot run yet".to_string(),
    };
    (Err(Error::new("R009", why)), 0)
}

/// Runs an entry in the interpreter of the IR, with the same runtime. It is the second judge: when it agrees with `tanda_vm` and the
/// machine code does not, the backend is wrong. `budget` is how many instructions may run.
pub fn interpret(
    lowered: &Lowered,
    what: &What,
    _args: &[Value],
    _host: &dyn Host,
    _limits: &Limits,
    _budget: u64,
) -> (Result<Value, Error>, u64) {
    let there = lowered.entries.iter().any(|e| e.what == *what);
    let why = if there { "the IR cannot be interpreted yet".to_string() } else { format!("there is no entry {what:?}") };
    (Err(Error::new("R009", why)), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever cannot get native code is told why, and goes on with the interpreter.
    #[test]
    fn it_says_what_it_cannot_do() {
        let source = "1 + 1";
        let program = tanda_check::check(&tanda_syntax::parse(source).unwrap(), source).unwrap();
        let error = compile(&program, &Options::default()).unwrap_err();
        assert!(error.what.contains("not written yet"), "{error:?}");
    }

    #[test]
    fn deep_programs_stay_with_the_interpreter() {
        let lowered = Lowered { module: Default::default(), tables: Default::default(), entries: vec![] };
        let image = Image { lowered, object: Object { frame: 200, ..Object::default() } };
        let deep = |depth| fits(&image, &Limits { depth, ..Limits::default() });
        assert_eq!(deep(1000).unwrap(), 1001 * 200 + RUNTIME_STACK);
        assert!(deep(1 << 30).unwrap_err().what.contains("calls inside of each other"));
        assert!(deep(usize::MAX).is_err());
    }
}
