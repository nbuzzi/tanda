//! Str and Bytes, and values as text.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_concat(_: *mut Context, _a: u64, _b: u64) -> u64 {
    missing("str_concat")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_join(_: *mut Context, _texts: u64, _count: u64) -> u64 {
    missing("str_join")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_int(_: *mut Context, _x: u64) -> u64 {
    missing("str_int")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_of(_: *mut Context, _value: u64, _ty: u64) -> u64 {
    missing("str_of")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_format(_: *mut Context, _value: u64, _ty: u64, _format: u64) -> u64 {
    missing("str_format")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_len(_: *mut Context, _text: u64) -> u64 {
    missing("str_len")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_compare(_: *mut Context, _a: u64, _b: u64) -> u64 {
    missing("str_compare")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_equal(_: *mut Context, _a: u64, _b: u64) -> u64 {
    missing("str_equal")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn str_char(_: *mut Context, _text: u64, _at: u64) -> u64 {
    missing("str_char")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn slice(_: *mut Context, _value: u64, _ty: u64, _from: u64, _to: u64) -> u64 {
    missing("slice")
}
