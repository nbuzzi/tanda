//! Errors that native code finds by itself, `try`, and the wall that no panic passes. The words are those of `crates/vm`.
use crate::border;
use crate::context::Context;
use crate::layout::Ty;
use crate::object::{text, At};
use crate::words::{show, too_deep};
use std::panic::{catch_unwind, AssertUnwindSafe};
use tanda_core::Error;

/// An error in a box, so that the result of what goes well most of the time stays small.
pub type Fault = Box<Error>;

/// The body of every function of the table that `fails`: writes its result where generated code looks for it, puts its error on the way,
/// and makes an error of a panic, which generated code could not let through.
///
/// # Safety
/// `c` is the context, and nobody else uses it during the call.
#[inline(always)]
pub unsafe fn guard<'a>(c: *mut Context<'a>, run: impl FnOnce(&mut Context<'a>) -> Result<u64, Fault>) -> u64 {
    // A context after a panic: every function leaves its cells in a state that can be used at any time. Objects can be left behind, which
    // costs memory until the end of the run and nothing else.
    let done = catch_unwind(AssertUnwindSafe(|| unsafe { run(&mut *c) }));
    // SAFETY: the closure is over.
    let c = unsafe { &mut *c };
    match done {
        Ok(Ok(value)) => {
            c.out = value;
            0
        }
        Ok(Err(error)) => c.raise(*error),
        Err(panic) => c.raise(broken(panic.as_ref())),
    }
}

/// What a panic becomes.
#[cold]
pub fn broken(panic: &(dyn std::any::Any + Send)) -> Error {
    let words = panic.downcast_ref::<&str>().copied().or_else(|| panic.downcast_ref::<String>().map(String::as_str));
    Error::new("R009", format!("a mistake of tanda itself: {}", words.unwrap_or("it stopped without words")))
}

/// The body of the functions that only make an error.
unsafe fn fail<'a>(c: *mut Context<'a>, make: impl FnOnce(&mut Context<'a>) -> Error) -> u64 {
    // SAFETY: as in `guard`.
    unsafe { guard(c, |c| Err(Box::new(make(c)))) };
    0
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_int(c: *mut Context, op: u64, a: u64, b: u64) -> u64 {
    let (a, b) = (a as i64, b as i64);
    unsafe {
        fail(c, |_| {
            let sign = ["+", "-", "*", "/", "%"][op as usize];
            let zero = b == 0 && op >= 3;
            Error::new("R001", if zero { format!("{a} {sign} 0: division by zero") } else { format!("{a} {sign} {b} does not fit in Int") })
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_index(c: *mut Context, at: u64, length: u64) -> u64 {
    unsafe { fail(c, |_| *crate::words::no_item(at as i64, length as usize)) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_deep(c: *mut Context) -> u64 {
    unsafe { fail(c, |c| *too_deep(c.limits.depth)) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_none(c: *mut Context) -> u64 {
    unsafe { fail(c, |_| Error::new("R008", "there is no value here, it is None")) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_text(c: *mut Context, words: u64) -> u64 {
    unsafe { fail(c, |_| Error::new("R008", text(words as At))) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_err(c: *mut Context, value: u64, ty: u64) -> u64 {
    unsafe { fail(c, |c| Error::new("R008", tanda_std::text(&border::read(c, ty as Ty, value as At)))) }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_check(c: *mut Context, check: u64, left: u64, right: u64, words: u64) -> u64 {
    unsafe {
        fail(c, |c| {
            let tables = c.tables;
            let check = &tables.checks[check as usize];
            let mut msg = if check.code == "R005" { format!("assert {}", check.text) } else { check.text.clone() };
            if let (Some(ty), true) = (check.sides, left != 0 && right != 0) {
                let (a, b) = (border::read(c, ty, left as At), border::read(c, ty, right as At));
                msg = format!("{msg}: left is {}, right is {}", show(&a), show(&b));
            }
            if words != 0 {
                msg = format!("{} ({msg})", text(words as At));
            }
            Error::new(check.code, msg)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn try_begin(c: *mut Context) -> u64 {
    // SAFETY: the first argument is the context, and nobody else uses it during the call.
    let c = unsafe { &mut *c };
    match catch_unwind(AssertUnwindSafe(|| c.host.savepoint())) {
        Ok(savepoint) => savepoint as u64,
        // This function cannot fail, so the error waits for the next one that can.
        Err(panic) => {
            c.pending = Some(broken(panic.as_ref()));
            0
        }
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn try_caught(c: *mut Context, savepoint: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            if let Some(error) = c.pending.take() {
                return Err(error.into());
            }
            let error = c.take_error();
            if error.code == "R009" {
                return Err(error.into());
            }
            if let Err(mut worse) = c.host.rollback(savepoint as usize) {
                worse.span = worse.span.or(error.span);
                return Err(worse.into());
            }
            crate::text::new_str(c, &error.msg).map(|text| text as u64)
        })
    }
}
