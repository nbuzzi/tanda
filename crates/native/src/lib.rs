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
pub use tanda_lower::can_run;
use tanda_lower::Lowered;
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
    let mut ir = tanda_lower::lower(program, &program.main)?;
    improve::improve_with(&mut ir.module, limits.depth);
    let clang = llvm::find_clang(&options.keep_out)?;
    llvm::make(&ir.module, llvm::how(options.release), &clang, &options.keep_out)
}

struct Compiled {
    ir: Lowered,
    /// The position of the type of the result
    result: u32,
    code: Code,
    /// Upper bound of stack bytes needed to run
    stack_need: usize,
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
        let ir = tanda_lower::lower(program, main)?;
        Compiled::of(ir, &main.result, options, limits)
    }

    fn of(mut ir: Lowered, result: &Type, how: &Options, limits: &Limits) -> Result<Compiled, Error> {
        let result = ir.tables.types.find(result).ok_or_else(|| mistake("the type of the result is not there"))?;
        let (options, mut stack_need) = improve::improve_with(&mut ir.module, limits.depth);
        let mut making = None;
        let code = match how.engine {
            Engine::Machine => Code::Machine(Machine::new(&ir.module, options)?),
            Engine::Interpreter => Code::Interpreter,
            Engine::Llvm => {
                // Its frames are not those that `improve` counted, so it gets all the stack there is, and `enter` always looks.
                stack_need = stack::ENOUGH;
                let clang = llvm::find_clang(&how.keep_out)?;
                let target = llvm::how(how.release);
                Code::Llvm(llvm::Library::new(&ir.module, target, &clang, &how.keep_out, how.cache.as_deref())?)
            }
            // The kept code of LLVM when there is one. If not, the program runs as with `Machine`, which gives the same, and `clang` makes
            // the code meanwhile: a program that ends first waits for nothing.
            Engine::Auto => {
                let clang = (llvm::SUPPORTED && how.cache.is_some()).then(|| llvm::find_clang(&how.keep_out).ok()).flatten();
                let target = llvm::how(how.release);
                let request = clang.map(|clang| llvm::Request::new(&ir.module, target, &clang, &how.keep_out, how.cache.as_deref()));
                match request.as_ref().and_then(llvm::Request::cached) {
                    Some(library) => {
                        stack_need = stack::ENOUGH;
                        Code::Llvm(library)
                    }
                    None => {
                        let machine = Machine::new(&ir.module, options)?;
                        making = request.and_then(llvm::Background::start);
                        Code::Machine(machine)
                    }
                }
            }
            Engine::Built => match how.built.as_deref().and_then(|made| llvm::Library::built(&ir.module, how.release, made)) {
                Some(library) => {
                    stack_need = stack::ENOUGH;
                    Code::Llvm(library)
                }
                None => Code::Machine(Machine::new(&ir.module, options)?),
            },
        };
        Ok(Compiled { ir, result, code, stack_need, _making: making })
    }

    fn run(&self, stack_end: usize, host: &dyn Host, limits: &Limits, options: &Options) -> (Result<Value, Error>, u64) {
        let module = &self.ir.module;
        let mut run = Run::new(module, &self.ir.tables, host, limits, &options.checks);
        // No frame can be larger than all values of its function.
        let frame = 16 * module.funcs.iter().map(|f| f.kinds.len()).max().unwrap_or(0);
        run.set_stack_end(stack_end + STACK_ROOM + frame);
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
