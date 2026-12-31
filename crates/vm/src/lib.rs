//! The machine that runs a checked program. `compile` turns the tree into a flat list of instructions with registers, which takes some
//! microseconds, and `exec` runs them. `run` does both once. `Compiled` and `Machine` keep what they made for the next call.
mod beside;
mod bind;
mod code;
mod compile;
mod exec;
mod info;
mod jobs;
mod openapi;
mod parallel;
mod parts;
mod shared;
mod shield;
mod values;
mod watch;
mod way;
mod web;

use std::mem::take;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tanda_core::clock::{self, Instant};
use tanda_core::value::Measure;
use tanda_core::{hir, Error, Host, Value};

/// When one of these is passed the program stops with R009, which `try` does not catch.
#[derive(Debug, Clone)]
pub struct Limits {
    /// None is no limit.
    pub seconds: Option<u64>,
    /// Values in one list or map
    pub items: usize,
    /// Calls inside of each other
    pub depth: usize,
    /// One text or data
    pub bytes: usize,
    /// All that the process holds, in MB. None is no limit. It needs an allocator that counts, as the command `tanda` has one: see
    /// `tanda_core::memory`.
    pub memory: Option<usize>,
    /// SPEC.md, section 7, says what counts. `u64::MAX` is no limit. With one, `par_map` runs its items one after the other.
    pub steps: u64,
    /// Another thread sets it to true to end the program. It is looked at as often as the clock.
    pub stop: Option<Arc<AtomicBool>>,
    /// Requests that `web_serve` may work on at once, each on a thread. 0 and 1 are one at a time. Only requests whose handlers change
    /// nothing that another one could see run beside others (`beside.rs`). With a limit of `steps` it is one at a time.
    pub workers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            seconds: Some(60),
            items: 10_000_000,
            depth: 1000,
            bytes: 256 << 20,
            steps: u64::MAX,
            stop: None,
            memory: None,
            workers: 0,
        }
    }
}

/// Room for `par_map` inside of `par_map`, as deep as calls may go. The system only gives what is used.
const STACK: usize = 256 << 20;
/// A result with more levels than this could not be shown or freed by the caller.
const MAX_RESULT: usize = 300;

/// WebAssembly in a browser has only the thread that calls it, and the stack of that one.
const ONE_THREAD: bool = cfg!(all(target_family = "wasm", target_os = "unknown"));

/// Runs the statements of a program and gives its value. The caller calls `declare` before and `commit` after.
pub fn run(program: &hir::Program, host: &dyn Host, limits: &Limits) -> Result<Value, Error> {
    run_counted(program, host, limits).0
}

/// The same, and the steps that it took: the same number on every computer. Up to the error when there is one.
pub fn run_counted(program: &hir::Program, host: &dyn Host, limits: &Limits) -> (Result<Value, Error>, u64) {
    start(program, &program.main, host, limits)
}

/// Runs one `test`. It is an error when it fails.
pub fn run_test(program: &hir::Program, index: usize, host: &dyn Host, limits: &Limits) -> Result<(), Error> {
    run_test_counted(program, index, host, limits).0
}

/// The same, and the steps that it took.
pub fn run_test_counted(program: &hir::Program, index: usize, host: &dyn Host, limits: &Limits) -> (Result<(), Error>, u64) {
    let Some((_, test)) = program.tests.get(index) else { return (Err(Error::new("R002", format!("there is no test {index}"))), 0) };
    let (end, steps) = start(program, test, host, limits);
    (end.map(|_| ()), steps)
}

/// Compiles what this function needs and runs it once.
fn start(program: &hir::Program, main: &hir::Func, host: &dyn Host, limits: &Limits) -> (Result<Value, Error>, u64) {
    let code = match compile::compile(program, main) {
        Ok(code) => code,
        Err(error) => return (Err(error), 0),
    };
    let run = || {
        let mut machine = Machine::default();
        let mut vm = exec::Vm::new(&code, host, limits, until(limits));
        if ONE_THREAD {
            vm.alone(MAX_MAPS);
        }
        (machine.enter(vm, 0, []), machine.steps)
    };
    if !code.deep {
        return run();
    }
    // Most programs do without a thread of their own, which costs more than running a small one.
    let run = || match run() {
        (Ok(value), steps) if Measure::default().of(&value, MAX_RESULT).is_none() => {
            (Err(Error::new("R009", format!("the result is nested more than {MAX_RESULT} levels"))), steps)
        }
        end => end,
    };
    if ONE_THREAD {
        return run();
    }
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, run);
        match thread {
            Ok(thread) => thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(e) => (Err(Error::new("R009", format!("the system gives no thread to run in: {e}"))), 0),
        }
    })
}

/// None is no limit, also where there is no clock.
fn until(limits: &Limits) -> Option<Instant> {
    let seconds = limits.seconds.filter(|_| clock::THERE)?;
    Instant::now().checked_add(Duration::from_secs(seconds))
}

/// Levels of types inside of each other in a `Compiled`, and of `par_map` that a `Machine` lets run inside of `par_map`. Together with the
/// limit for Json data they say how much stack a call can take.
const MAX_TYPES: usize = 64;
const MAX_MAPS: usize = 8;

/// A program that was compiled once, with all of its functions, to call them many times.
pub struct Compiled {
    code: code::Code,
    params: Vec<usize>,
}

impl Compiled {
    pub fn new(program: &hir::Program) -> Result<Compiled, Error> {
        let code = compile::compile_all(program, MAX_TYPES)?;
        Ok(Compiled { code, params: program.funcs.iter().map(|f| f.types.len()).collect() })
    }
}

/// Runs a `Compiled` again and again, always on the thread that calls it, and keeps the memory that it needs for that.
///
/// It does not check the values that it gets. A wrong one ends in an error or in a panic, and never in anything worse; `tanda-embed` checks
/// them.
#[derive(Default)]
pub struct Machine {
    /// Between two calls no register in it owns memory.
    stack: Vec<Value>,
    text: String,
    steps: u64,
}

/// More registers than this are given back after a call.
const KEEP: usize = 1 << 16;

impl Machine {
    /// Runs the statements outside of functions.
    pub fn run(&mut self, program: &Compiled, host: &dyn Host, limits: &Limits) -> Result<Value, Error> {
        self.alone(program, 0, [], host, limits)
    }

    /// Calls the function at this position in `hir::Program::funcs`.
    pub fn call(
        &mut self,
        program: &Compiled,
        func: usize,
        args: impl ExactSizeIterator<Item = Value>,
        host: &dyn Host,
        limits: &Limits,
    ) -> Result<Value, Error> {
        self.steps = 0;
        if program.params.get(func) != Some(&args.len()) {
            return Err(Error::new("R002", format!("there is no function {func} with {} parameters", args.len())));
        }
        // The first one in the code is the program itself.
        self.alone(program, func as u32 + 1, args, host, limits)
    }

    /// The steps of the last call, also when it ended with an error.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    fn alone(
        &mut self,
        program: &Compiled,
        func: u32,
        args: impl IntoIterator<Item = Value>,
        host: &dyn Host,
        limits: &Limits,
    ) -> Result<Value, Error> {
        let mut vm = exec::Vm::new(&program.code, host, limits, until(limits));
        vm.alone(MAX_MAPS);
        self.enter(vm, func, args)
    }

    fn enter(&mut self, mut vm: exec::Vm, func: u32, args: impl IntoIterator<Item = Value>) -> Result<Value, Error> {
        // Out of `self` meanwhile, so that nothing is left behind when the host panics.
        let mut stack = take(&mut self.stack);
        vm.text = take(&mut self.text);
        for (i, arg) in args.into_iter().enumerate() {
            match stack.get_mut(i) {
                Some(reg) => *reg = arg,
                None => stack.push(arg),
            }
        }
        let result = vm.in_time(|vm| vm.run(&mut stack, func, 0));
        self.steps = vm.used();
        self.text = take(&mut vm.text);
        debug_assert!(result.is_err() || !stack.iter().any(values::owns), "a register still owns memory");
        // A function clears its registers when it returns, and an error leaves everything where it was.
        if result.is_err() {
            stack.clear();
        }
        if stack.len() <= KEEP {
            self.stack = stack;
        }
        result.map_err(|error| *error)
    }
}

pub use exec::{DebugFrame, DebugState, DebugVar, Next, Watch};

/// A stop point recorded during debug compilation (maps source lines to stop IDs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopPoint {
    pub id: u32,
    pub span: tanda_core::Span,
    pub line: usize,
    pub column: usize,
    pub fn_name: String,
}

/// Returns all debug stop points for `program` compiled against `source`.
pub fn stop_points(program: &hir::Program, source: &str) -> Result<Vec<StopPoint>, Error> {
    let code = compile::compile_debug(program, &program.main, source)?;
    Ok(code
        .stops
        .iter()
        .enumerate()
        .map(|(i, s)| StopPoint { id: i as u32, span: s.span, line: s.line, column: s.col, fn_name: s.func.clone() })
        .collect())
}

/// Runs `program` with `Op::Stop` instructions enabled, calling `watch.stop` at each statement/block/lambda.
/// Always runs single-threaded and pauses the timeout clock while stopped.
pub fn debug(
    program: &hir::Program,
    source: &str,
    host: &dyn Host,
    limits: &Limits,
    watch: &mut (dyn Watch + Send),
) -> Result<Value, Error> {
    let code = compile::compile_debug(program, &program.main, source)?;
    let mut vm = exec::Vm::new(&code, host, limits, until(limits));
    vm.alone(MAX_MAPS);
    vm.watch = Some(std::sync::Mutex::new(watch));
    let mut stack = vec![];
    // Run without `clock::within` background timer so pausing in the debugger never triggers a timeout.
    vm.run(&mut stack, 0, 0).map_err(|error| *error)
}

/// Counts `Op::Stop` instructions emitted when compiled normally (`debug == false`).
#[doc(hidden)]
pub fn count_stop_ops(program: &hir::Program) -> Result<usize, Error> {
    let code = compile::compile(program, &program.main)?;
    Ok(code.ops.iter().filter(|op| matches!(op, code::Op::Stop(_))).count())
}

/// How long it takes to compile a program, for the measurements in `examples`.
#[doc(hidden)]
pub fn compile_only(program: &hir::Program) -> Result<usize, Error> {
    compile::compile(program, &program.main).map(|code| code.ops.len())
}
