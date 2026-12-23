//! Objects: their memory, and what happens when the last owner is gone.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn new(_: *mut Context, _body: u64) -> u64 {
    missing("new")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn drop(_: *mut Context, _object: u64, _ty: u64) -> u64 {
    missing("drop")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn free(_: *mut Context, _object: u64) -> u64 {
    missing("free")
}
