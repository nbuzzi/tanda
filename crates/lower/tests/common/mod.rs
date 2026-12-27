//! Programs that run twice: in the interpreter of `crates/vm`, and as IR with the real runtime. Both have to give the same value or the
//! same error at the same place, print the same, change the same files and count the same steps.
#![allow(dead_code)]
use std::sync::Mutex;
use tanda_core::{hir, Change, Error, Host, Need, Type, Value};
use tanda_ir::interp;
use tanda_lower::{lower, lower_plain, Lowered};
use tanda_vm::Limits;

/// Nested programs need a large stack in each part of the way.
pub fn deep<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(scope, run).unwrap();
        thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

pub fn checked(source: &str) -> Option<hir::Program> {
    let tree = tanda_syntax::parse(source).ok()?;
    tanda_check::check(&tree, source).ok()
}

pub fn compiled(source: &str) -> hir::Program {
    let tree = tanda_syntax::parse(source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"));
    tanda_check::check(&tree, source).unwrap_or_else(|errors| panic!("{errors:?}\n{source}"))
}

/// The IR of a program, which the verifiers have looked at
pub fn lowered(program: &hir::Program, main: &hir::Func) -> Lowered {
    looked_at(lower(program, main))
}

/// The same without any pass
pub fn plain(program: &hir::Program, main: &hir::Func) -> Lowered {
    looked_at(lower_plain(program, main))
}

fn looked_at(out: Result<Lowered, Error>) -> Lowered {
    let out = out.unwrap_or_else(|error| panic!("{error}"));
    let text = tanda_ir::print(&out.module);
    if let Err(wrong) = tanda_ir::verify_ownership(&out.module) {
        panic!("{wrong}\n{text}");
    }
    assert_eq!(tanda_ir::parse(&text).as_ref(), Ok(&out.module), "the text form gives another module");
    out
}

/// What came out of a run
#[derive(Debug, PartialEq)]
pub struct Out {
    pub end: Result<String, Error>,
    pub steps: u64,
}

fn out((end, steps): (Result<Value, Error>, u64)) -> Out {
    Out { end: end.map(|v| format!("{v:?}")), steps }
}

pub fn native(program: &hir::Program, main: &hir::Func, host: &dyn Host, limits: &Limits) -> Out {
    run(&lowered(program, main), &main.result, host, limits)
}

/// Runs the first function of a module, whose result has this type.
pub fn run(lowered: &Lowered, result: &Type, host: &dyn Host, limits: &Limits) -> Out {
    let Lowered { module, tables } = lowered;
    let ty = tables.types.find(result).expect("the type of the result");
    let limits = tanda_rt::Limits {
        seconds: limits.seconds.unwrap_or(u64::MAX),
        items: limits.items,
        depth: limits.depth,
        bytes: limits.bytes,
        steps: limits.steps,
    };
    let checks = tanda_rt::Checks { keep: true, fail_at: None };
    let mut run = tanda_rt::Run::new(module, tables, host, &limits, &checks);
    let mut code = interp::Run::new(module, &tanda_rt::FUNCTIONS).unwrap();
    code.trace = std::env::var_os("TRACE").is_some();
    // SAFETY: the module comes from `lower`, and the context from the runtime.
    let words = unsafe { code.call(run.context(), 0, &[]) };
    let words = words.unwrap_or_else(|wrong| panic!("{wrong}\n{}", tanda_ir::print(module)));
    run.set_results(&words[1..]);
    out(run.end(words[0], ty))
}

pub fn interpreted(program: &hir::Program, host: &dyn Host, limits: &Limits) -> Out {
    out(tanda_vm::run_counted(program, host, limits))
}

/// Runs a program both ways with each of these limits, without a host that does anything. `limits` gets what came out without any.
pub fn same_with(source: &str, limits: impl FnOnce(&Out) -> Vec<Limits> + Send) -> Out {
    deep(|| {
        let program = compiled(source);
        let codes = [plain(&program, &program.main), lowered(&program, &program.main)];
        let both = |limits: &Limits| {
            let one = Memory::default();
            let want = interpreted(&program, &one, limits);
            for code in &codes {
                let two = Memory::default();
                let found = run(code, &program.main.result, &two, limits);
                let show = || format!("{source}\n{limits:?}\n{}", tanda_ir::print(&code.module));
                assert_eq!(found, want, "{}", show());
                assert_eq!(two.seen(), one.seen(), "{}", show());
            }
            want
        };
        let out = both(&Limits::default());
        limits(&out).iter().for_each(|limits| drop(both(limits)));
        out
    })
}

pub fn same(source: &str) -> Out {
    same_with(source, |_| vec![])
}

/// A host that keeps files in memory and what was printed.
#[derive(Default)]
pub struct Memory {
    printed: Mutex<Vec<String>>,
    files: Mutex<Vec<(String, String)>>,
}

impl Memory {
    fn seen(&self) -> (Vec<String>, Vec<(String, String)>) {
        (self.printed.lock().unwrap().clone(), self.files.lock().unwrap().clone())
    }
}

impl Host for Memory {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        let mut files = self.files.lock().unwrap();
        match (name, args) {
            ("write", [Value::Str(path), Value::Str(text)]) => {
                files.push((path.to_string(), text.to_string()));
                Ok(Value::Unit)
            }
            ("read", [Value::Str(path)]) => {
                let found = files.iter().rev().find(|(name, _)| **name == **path);
                found.map(|(_, text)| Value::str(text)).ok_or_else(|| Error::new("R010", format!("{path} is not there")))
            }
            _ => Err(Error::new("R010", format!("{name} is not there"))),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        self.files.lock().unwrap().len()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.files.lock().unwrap().truncate(savepoint);
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        self.printed.lock().unwrap().push(line.into());
    }
}
