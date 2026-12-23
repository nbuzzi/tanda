//! What works on any two values of one type.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn equal(_: *mut Context, _a: u64, _b: u64, _ty: u64) -> u64 {
    missing("equal")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn compare(_: *mut Context, _a: u64, _b: u64, _ty: u64) -> u64 {
    missing("compare")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn float_rem(_: *mut Context, _a: u64, _b: u64) -> u64 {
    missing("float_rem")
}
