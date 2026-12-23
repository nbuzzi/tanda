//! Errors that native code finds by itself, and `try`. The words are those of `crates/vm`.
use crate::context::Context;
use crate::missing;
use tanda_core::Error;

fn error(c: *mut Context, code: &'static str, msg: String) -> u64 {
    // SAFETY: every function below is called with the context, and nobody else uses it during the call.
    unsafe { &mut *c }.raise(Error::new(code, msg))
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_int(c: *mut Context, op: u64, a: u64, b: u64) -> u64 {
    let (a, b) = (a as i64, b as i64);
    let sign = ["+", "-", "*", "/", "%"][op as usize];
    let msg = if b == 0 && op >= 3 { format!("{a} {sign} 0: division by zero") } else { format!("{a} {sign} {b} does not fit in Int") };
    error(c, "R001", msg)
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_index(c: *mut Context, at: u64, length: u64) -> u64 {
    error(c, "R002", format!("no item {} in a list of {length}", at as i64))
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_deep(c: *mut Context) -> u64 {
    // SAFETY: as in `error`.
    let depth = unsafe { &*c }.limits.depth;
    error(c, "R009", format!("more than {depth} calls inside of each other"))
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_none(c: *mut Context) -> u64 {
    error(c, "R008", "there is no value here, it is None".to_string())
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn try_begin(c: *mut Context) -> u64 {
    // SAFETY: as in `error`.
    unsafe { &*c }.host.savepoint() as u64
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_text(_: *mut Context, _text: u64) -> u64 {
    missing("fail_text")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_err(_: *mut Context, _value: u64, _ty: u64) -> u64 {
    missing("fail_err")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn fail_check(_: *mut Context, _check: u64, _left: u64, _right: u64, _words: u64) -> u64 {
    missing("fail_check")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn try_caught(_: *mut Context, _savepoint: u64) -> u64 {
    missing("try_caught")
}
