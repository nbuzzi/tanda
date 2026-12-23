//! The machine that runs a checked program. `compile` turns the tree into a flat list of instructions with registers, which takes some
//! microseconds, and `exec` runs them.
mod code;
mod compile;
mod exec;
mod info;
mod parallel;
mod values;

use std::time::{Duration, Instant};
use tanda_core::{hir, Error, Host, Value};

/// When one of these is passed the program stops with R009, which `try` does not catch.
#[derive(Debug, Clone)]
pub struct Limits {
    pub seconds: u64,
    /// Values in one list or map
    pub items: usize,
    /// Calls inside of each other
    pub depth: usize,
    /// One text or data
    pub bytes: usize,
    /// SPEC.md, section 7, says what counts. `u64::MAX` is no limit. With one, `par_map` runs its items one after the other.
    pub steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { seconds: 60, items: 10_000_000, depth: 1000, bytes: 256 << 20, steps: u64::MAX }
    }
}

/// Room for values nested deeply and for `par_map` inside of `par_map`. The system only gives what is used.
const STACK: usize = 256 << 20;
/// A result with more levels than this could not be shown or freed by the caller.
const MAX_RESULT: usize = 300;

/// Runs the statements of a program and gives its value. The caller calls `declare` before and `commit` after.
pub fn run(program: &hir::Program, host: &dyn Host, limits: &Limits) -> Result<Value, Error> {
    run_counted(program, host, limits).0
}

/// The same, and the steps that it took: the same number on every computer. Up to the error when there is one.
pub fn run_counted(program: &hir::Program, host: &dyn Host, limits: &Limits) -> (Result<Value, Error>, u64) {
    let mut steps = 0;
    (start(program, &program.main, host, limits, &mut steps), steps)
}

/// Runs one `test`. It is an error when it fails.
pub fn run_test(program: &hir::Program, index: usize, host: &dyn Host, limits: &Limits) -> Result<(), Error> {
    let (_, test) = program.tests.get(index).ok_or_else(|| Error::new("R002", format!("there is no test {index}")))?;
    start(program, test, host, limits, &mut 0).map(|_| ())
}

fn start(program: &hir::Program, main: &hir::Func, host: &dyn Host, limits: &Limits, steps: &mut u64) -> Result<Value, Error> {
    let code = compile::compile(program, main)?;
    let until = Instant::now().checked_add(Duration::from_secs(limits.seconds));
    let mut run = || {
        let mut vm = exec::Vm::new(&code, host, limits, until);
        let result = vm.run(&mut vec![], 0, 0).map_err(|error| *error);
        *steps = vm.used();
        result
    };
    if !code.deep {
        return run();
    }
    // Most programs do without a thread of their own, which costs more than running a small one.
    let run = || {
        let value = run()?;
        if values::deeper(&value, MAX_RESULT) {
            return Err(Error::new("R009", format!("the result is nested more than {MAX_RESULT} levels")));
        }
        Ok(value)
    };
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, run);
        match thread {
            Ok(thread) => thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(e) => Err(Error::new("R009", format!("the system gives no thread to run in: {e}"))),
        }
    })
}

/// How long it takes to compile a program, for the measurements in `examples`.
#[doc(hidden)]
pub fn compile_only(program: &hir::Program) -> Result<usize, Error> {
    compile::compile(program, &program.main).map(|code| code.ops.len())
}
