//! Every builtin that has no entry of its own: values are converted at the border and `crates/std` or the host does the work.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn builtin(_: *mut Context, _call: u64, _args: u64, _result: u64) -> u64 {
    missing("builtin")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn builtin_change(_: *mut Context, _call: u64, _place: u64, _args: u64, _result: u64) -> u64 {
    missing("builtin_change")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn print(_: *mut Context, _value: u64, _ty: u64) -> u64 {
    missing("print")
}
