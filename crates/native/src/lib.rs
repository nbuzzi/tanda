//! Runs a checked program as code of the processor: `lower` makes the IR, `x64` the code, and `rt` is what the code calls. The answer is the
//! one of `tanda_vm::run`: the same value or error, and the same number of steps.
#[cfg(target_arch = "x86_64")]
mod image;
mod improve;
pub mod llvm;
#[cfg(target_arch = "x86_64")]
mod machine;
#[cfg(target_arch = "x86_64")]
mod memory;
mod stack;
#[cfg(test)]
mod tests;

pub use improve::improve;
use machine::Machine;
use tanda_core::{hir, Error, Host, Type, Value};
use tanda_ir::abi::STACK_ROOM;
use tanda_ir::Module;
pub use tanda_lower::can_run;
use tanda_lower::{Lowered, Whole};
use tanda_rt::Run;
pub use tanda_rt::{Checks, Limits};

/// What of a program to run
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// The statements outside of functions
    Main,
    /// One `test`, by its position
    Test(usize),
}

/// How to run the IR
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// As code of the processor
    Machine,
    /// Operation by operation, slowly: it tells a mistake of `lower` or of the runtime from one in the machine code.
    Interpreter,
    /// As code that LLVM makes, with an installed `clang`
    Llvm,
    /// As the kept code of LLVM when there is one, and else as `Machine` while that code is made. Without a `clang`, or a place to keep
    /// the code, it is `Machine`.
    Auto,
    /// As the code of `Options::built`, which needs no `clang`. When it is not the code of this program, as `Machine`.
    Built,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub engine: Engine,
    /// Only in a debug build, or with the feature `checks` of `tanda-rt`
    pub checks: Checks,
    /// The folders that the program may write into: nothing that lies there is run to make its code
    pub keep_out: Vec<std::path::PathBuf>,
    /// Where code that LLVM made is kept for the next run, such as `tanda_core::made_code::folder()`. None keeps nothing.
    pub cache: Option<std::path::PathBuf>,
    /// The code of LLVM without counting steps and with whatever bits a NaN has: see SPEC.md. The other engines ignore it.
    pub release: bool,
    /// Whole numbers wrap instead of ending the run. Only the code of LLVM: the other engines ignore it.
    pub wraps: bool,
    /// What `make` gave, for `Engine::Built`
    pub built: Option<std::sync::Arc<[u8]>>,
}

impl Default for Options {
    /// A debug build looks for blocks that are left, freed twice or used after they were freed.
    fn default() -> Self {
        let keep_out = std::env::current_dir().into_iter().collect();
        Options {
            engine: Engine::Machine,
            checks: Checks { keep: cfg!(debug_assertions), fail_at: None },
            keep_out,
            cache: None,
            release: false,
            wraps: false,
            built: None,
        }
    }
}

/// Runs a program and gives its value and the steps that it took, up to the error when there is one. The caller calls `declare` before and
/// `commit` after.
pub fn run(program: &hir::Program, start: Start, host: &dyn Host, limits: &Limits, options: &Options) -> (Result<Value, Error>, u64) {
    let compiled = match Compiled::new(program, start, options, limits) {
        Ok(compiled) => compiled,
        Err(error) => return (Err(error), 0),
    };
    let need = compiled.stack_need;
    stack::with_room(need, |stack_end| compiled.run(stack_end, host, limits, options))
        .unwrap_or_else(|e| (Err(Error::new("R009", format!("the system gives no thread to run in: {e}"))), 0))
}

/// The code of LLVM for the statements of a program, as `tanda build` puts it into a file. `limits` have to be those of its runs.
pub fn make(program: &hir::Program, options: &Options, limits: &Limits) -> Result<Vec<u8>, Error> {
    let mut ir = tanda_lower::lower_plain_as(program, &program.main, whole(options.wraps))?;
    tanda_ir::fewer_checks(&mut ir.module);
    improve::improve_with(&mut ir.module, limits.depth);
    let clang = llvm::find_clang(&options.keep_out)?;
    llvm::make(&ir.module, how_of(options), &clang, &options.keep_out)
}

fn whole(wraps: bool) -> Whole {
    if wraps {
        Whole::Wrapping
    } else {
        Whole::Checked
    }
}

fn how_of(options: &Options) -> tanda_llvm::How {
    tanda_llvm::How { wraps: options.wraps, ..llvm::how(options.release) }
}

struct Compiled {
    ir: Lowered,
    /// The position of the type of the result
    result: u32,
    code: Code,
    /// Upper bound of stack bytes needed to run
    stack_need: usize,
    /// Upper bound of the bytes of one frame
    frame: usize,
    /// Code for the next run that is being made meanwhile. It is stopped when this one is over.
    _making: Option<llvm::Background>,
}

/// What runs the module
enum Code {
    Interpreter,
    Machine(Machine),
    Llvm(llvm::Library),
}

impl Compiled {
    fn new(program: &hir::Program, start: Start, options: &Options, limits: &Limits) -> Result<Compiled, Error> {
        let main = match start {
            Start::Main => &program.main,
            Start::Test(i) => &program.tests.get(i).ok_or_else(|| Error::new("R002", format!("there is no test {i}")))?.1,
        };
        let wraps = options.wraps && matches!(options.engine, Engine::Llvm | Engine::Built);
        let ir = tanda_lower::lower_plain_as(program, main, whole(wraps))?;
        Compiled::of(ir, &main.result, options, limits)
    }

    /// `ir` is what `tanda_lower::lower_plain` gives. The passes that `lower` and `improve` add are done here, and not at all for code of
    /// LLVM that was kept, which was made with them.
    // Where there is no code of LLVM, a `Request` cannot be made, and the compiler sees that what would use one is never reached.
    #[cfg_attr(not(all(target_arch = "x86_64", any(target_os = "linux", windows))), allow(unused_variables))]
    fn of(mut ir: Lowered, result: &Type, how: &Options, limits: &Limits) -> Result<Compiled, Error> {
        let result = ir.tables.types.find(result).ok_or_else(|| mistake("the type of the result is not there"))?;
        let passes = |module: &mut Module| {
            // With kept code the run gets the module as it was before these: all that it reads of it has to be the same, or larger.
            #[cfg(debug_assertions)]
            let before = read_by_a_run(module);
            tanda_ir::fewer_checks(module);
            let improved = improve::improve_with(module, limits.depth);
            #[cfg(debug_assertions)]
            {
                let after = read_by_a_run(module);
                assert!(before.0 == after.0 && before.1 >= after.1, "a pass changed what a run reads of the module");
            }
            improved
        };
        let request = |module: &Module, clang: &std::path::Path| {
            llvm::Request::new(module, how_of(how), limits.depth, clang, &how.keep_out, how.cache.as_deref())
        };
        let mut making = None;
        // Known before the passes only when the code was kept
        let mut frame = None;
        // Code of LLVM has frames that are not those that `improve` counted, so it gets all the stack there is, and `enter` always looks.
        let (code, stack_need) = match how.engine {
            Engine::Machine => {
                let (options, need) = passes(&mut ir.module);
                (Code::Machine(Machine::new(&ir.module, options)?), need)
            }
            Engine::Interpreter => (Code::Interpreter, passes(&mut ir.module).1),
            Engine::Llvm => {
                let request = request(&ir.module, &llvm::find_clang(&how.keep_out)?);
                let library = match request.cached() {
                    Some((library, kept)) => {
                        frame = Some(kept);
                        library
                    }
                    None => {
                        passes(&mut ir.module);
                        request.of(&ir.module, frame_of(&ir.module)).library()?
                    }
                };
                (Code::Llvm(library), stack::ENOUGH)
            }
            // The kept code of LLVM when there is one. If not, the program runs as with `Machine`, which gives the same, and `clang` makes
            // the code meanwhile: a program that ends first waits for nothing.
            Engine::Auto => {
                let clang = (llvm::SUPPORTED && how.cache.is_some()).then(|| llvm::find_clang(&how.keep_out).ok()).flatten();
                let request = clang.map(|clang| request(&ir.module, &clang));
                match request.as_ref().and_then(llvm::Request::cached) {
                    Some((library, kept)) => {
                        frame = Some(kept);
                        (Code::Llvm(library), stack::ENOUGH)
                    }
                    None => {
                        let (options, need) = passes(&mut ir.module);
                        let machine = Machine::new(&ir.module, options)?;
                        making = request.and_then(|request| llvm::Background::start(request.of(&ir.module, frame_of(&ir.module))));
                        (Code::Machine(machine), need)
                    }
                }
            }
            Engine::Built => {
                let (options, need) = passes(&mut ir.module);
                match how.built.as_deref().and_then(|made| llvm::Library::built(&ir.module, how.release, made)) {
                    Some(library) => (Code::Llvm(library), stack::ENOUGH),
                    None => (Code::Machine(Machine::new(&ir.module, options)?), need),
                }
            }
        };
        let frame = frame.unwrap_or_else(|| frame_of(&ir.module));
        Ok(Compiled { ir, result, code, stack_need, frame, _making: making })
    }

    fn run(&self, stack_end: usize, host: &dyn Host, limits: &Limits, options: &Options) -> (Result<Value, Error>, u64) {
        let module = &self.ir.module;
        let mut run = Run::new(module, &self.ir.tables, host, limits, &options.checks);
        run.set_stack_end(stack_end + STACK_ROOM + self.frame);
        match &self.code {
            Code::Machine(machine) => {
                let status = machine.run(&mut run);
                run.end(status, self.result)
            }
            Code::Llvm(library) => {
                let status = enter(&mut run, library);
                run.end(status, self.result)
            }
            Code::Interpreter => interpret(run, module, self.result),
        }
    }
}

/// What `Run` takes from the module beside the code: the shapes of blocks, the places for errors and the functions that are called, which
/// no pass may change, and the room for arguments, which may only get smaller.
#[cfg(debug_assertions)]
fn read_by_a_run(module: &Module) -> (impl PartialEq, usize) {
    let same = (module.layouts.clone(), module.blocks.clone(), module.sites.clone(), module.exports.clone(), module.funcs.len());
    (same, module.area())
}

/// No frame can be larger than all values of its function.
fn frame_of(module: &Module) -> usize {
    16 * module.funcs.iter().map(|f| f.kinds.len()).max().unwrap_or(0)
}

#[cfg(target_arch = "x86_64")]
fn enter(run: &mut Run, library: &llvm::Library) -> u64 {
    // SAFETY: it is the function for `main` of the module of this run, and the library is there until this comes back.
    unsafe { run.enter(library.export(0)) }
}

#[cfg(not(target_arch = "x86_64"))]
fn enter(_: &mut Run, library: &llvm::Library) -> u64 {
    match *library {}
}

fn mistake(what: &str) -> Error {
    Error::new("R009", format!("a mistake of tanda itself: {what}"))
}

/// Other processors have no code yet, and the interpreter of the IR.
#[cfg(not(target_arch = "x86_64"))]
mod machine {
    use tanda_core::Error;

    pub enum Machine {}

    impl Machine {
        pub fn new(_: &tanda_ir::Module, _: tanda_x64::Options) -> Result<Machine, Error> {
            let this = std::env::consts::ARCH;
            Err(Error::new("R009", format!("there is no native code for this processor ({this}) yet, only for x86-64: leave out --native")))
        }
        pub fn run(&self, _: &mut tanda_rt::Run) -> u64 {
            match *self {}
        }
    }
}

fn interpret(mut run: Run, module: &tanda_ir::Module, result: u32) -> (Result<Value, Error>, u64) {
    let made = tanda_ir::interp::Run::new(module, &tanda_rt::FUNCTIONS);
    let interpreter = match made {
        Ok(interpreter) => interpreter,
        Err(wrong) => return (Err(mistake(&wrong)), 0),
    };
    // SAFETY: the context belongs to this module, and `main` has no parameters.
    match unsafe { interpreter.call(run.context(), module.exports[0], &[]) } {
        Ok(results) => {
            run.set_results(&results[1..]);
            run.end(results[0], result)
        }
        Err(wrong) => {
            let steps = run.end(1, result).1;
            (Err(mistake(&wrong)), steps)
        }
    }
}
