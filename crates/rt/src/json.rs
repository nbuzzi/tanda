//! Json, the one value whose shape is only known when it runs.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_of(_: *mut Context, _value: u64, _ty: u64) -> u64 {
    missing("json_of")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_field(_: *mut Context, _json: u64, _name: u64) -> u64 {
    missing("json_field")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_index(_: *mut Context, _json: u64, _key: u64, _ty: u64) -> u64 {
    missing("json_index")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_walk(_: *mut Context, _json: u64, _keys: u64, _count: u64) -> u64 {
    missing("json_walk")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_set(_: *mut Context, _place: u64, _keys: u64, _count: u64, _value: u64) -> u64 {
    missing("json_set")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_weight(_: *mut Context, _json: u64) -> u64 {
    missing("json_weight")
}
