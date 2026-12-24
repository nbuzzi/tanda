//! The lowering against `tanda_vm`: the same programs, run by the interpreter of the IR with the real runtime. Value, error, words and
//! place of it, what was printed and changed, steps and the memory that is left have to be the same.
mod cases;
mod forms;
#[path = "../../../vm/tests/compare.rs"]
mod machine;
mod random;

use std::panic::{catch_unwind, AssertUnwindSafe};
use tanda_core::{hir, Error, Host, Value};
use tanda_ir::interp::{load, Outcome};
use tanda_lower::{lower, Lowered, Options, What};
use tanda_rt::abi::{self, Code};
use tanda_rt::{border, Context};
use tanda_vm::Limits;

fn address(name: &str) -> Option<usize> {
    Some(match abi::find(name)?.code {
        Code::W0(f) => f as usize,
        Code::W1(f) => f as usize,
        Code::W2(f) => f as usize,
        Code::W3(f) => f as usize,
        Code::W4(f) => f as usize,
        Code::W5(f) => f as usize,
    })
}

/// How a run ended, and its steps
pub type End = (Result<Value, Error>, u64);

/// Runs one entry. Err: a mistake of tanda, with words about it.
pub fn native(lowered: &Lowered, what: &What, host: &dyn Host, limits: &Limits, budget: u64) -> Result<End, String> {
    let entry = lowered.entries.iter().find(|e| e.what == *what).ok_or("no entry")?;
    let program = load(&lowered.module, &address)?;
    let limits = tanda_rt::Limits {
        seconds: limits.seconds,
        items: limits.items,
        depth: limits.depth,
        bytes: limits.bytes,
        steps: limits.steps,
    };
    let mut c = Context::new(&limits, &lowered.tables, host);
    c.heap.watch();
    let types = &lowered.tables.types;
    let mut args = [0u128; 1];
    let mut result = vec![0xeeee_eeee_eeee_eeee_eeee_eeee_eeee_eeeeu128; types.get(entry.result).size as usize / 16 + 1];
    let (door, to) = (lowered.module.doors[entry.door as usize], result.as_mut_ptr() as *mut u8);
    let mut budget = budget;
    let context = std::ptr::from_mut(&mut c).cast::<u8>();
    // SAFETY: the module passed `verify`, and the context is one of the runtime.
    let end = unsafe { program.run(context, door, &[args.as_mut_ptr() as u64, to as u64], &mut budget) }?;
    let steps = c.used();
    let room = c.room;
    let end = match end {
        Outcome::Done(_) => unsafe {
            let value = border::read(&mut c, entry.result, to);
            border::release(&mut c, entry.result, to);
            Ok(value)
        },
        Outcome::Failed => Err(c.take_error()),
    };
    if end.is_ok() && room != limits.depth as u64 {
        return Err("a call was not left".to_string());
    }
    c.check_memory()?;
    Ok((end, steps))
}

/// Lowers a program and looks at the result with the rules of the IR.
pub fn lowered(program: &hir::Program) -> Result<Lowered, String> {
    let lowered = lower(program, &Options { functions: true, tests: true }).map_err(|e| format!("unsupported: {e:?}"))?;
    tanda_ir::verify::verify(&lowered.module).map_err(|e| format!("{e}\n{}", tanda_ir::text::print(&lowered.module)))?;
    Ok(lowered)
}

/// The end of a run in words. A function is only `<fn>`.
fn told(end: &End) -> String {
    match &end.0 {
        Ok(value) => format!("{value:?} after {} steps", end.1),
        Err(error) => format!("{error:?} after {} steps", end.1),
    }
}

/// Runs a program in both ways. `host` makes one, and `did` says what happened to it.
pub fn same<H: Host>(program: &hir::Program, limits: &Limits, host: &dyn Fn() -> H, did: &dyn Fn(H) -> String) -> Result<End, String> {
    let mine = catch_unwind(AssertUnwindSafe(|| lowered(program))).map_err(|p| format!("lowering fell over: {}", words(p)))??;
    same_as(&mine, program, limits, host, did)
}

pub fn same_as<H: Host>(
    mine: &Lowered,
    program: &hir::Program,
    limits: &Limits,
    host: &dyn Fn() -> H,
    did: &dyn Fn(H) -> String,
) -> Result<End, String> {
    let begin = |host: &H| host.declare(&program.needs);
    let judge = host();
    let want = match begin(&judge) {
        Ok(()) => tanda_vm::run_counted(program, &judge, limits),
        Err(error) => (Err(error), 0),
    };
    let ours = host();
    let got = match begin(&ours) {
        Ok(()) => catch_unwind(AssertUnwindSafe(|| native(mine, &What::Main, &ours, limits, 400_000_000)))
            .map_err(|p| format!("fell over: {}", words(p)))
            .and_then(|end| end)
            .map_err(|e| format!("{e}\ninstead of {}", told(&want)))?,
        Err(error) => (Err(error), 0),
    };
    compare(&want, &got)?;
    let (want_did, got_did) = (did(judge), did(ours));
    if want_did != got_did {
        return Err(format!("did {got_did}\ninstead of {want_did}"));
    }
    Ok(want)
}

pub fn compare(want: &End, got: &End) -> Result<(), String> {
    let (want, got) = (told(want), told(got));
    let short = |s: &str| s.chars().take(3000).collect::<String>();
    if want != got {
        return Err(format!("got        {}\ninstead of {}", short(&got), short(&want)));
    }
    Ok(())
}

pub fn words(panic: Box<dyn std::any::Any + Send>) -> String {
    match panic.downcast_ref::<String>() {
        Some(text) => text.clone(),
        None => panic.downcast_ref::<&str>().unwrap_or(&"unknown").to_string(),
    }
}

pub fn checked(source: &str) -> Result<hir::Program, String> {
    let program = tanda_syntax::parse(source).map_err(|e| format!("{e:?}"))?;
    tanda_check::check(&program, source).map_err(|e| format!("{e:?}"))
}

/// Runs something on a thread with much room: a debug build needs it for what is nested.
pub fn roomy<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, run).unwrap();
        thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
