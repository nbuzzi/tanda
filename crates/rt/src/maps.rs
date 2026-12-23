//! Maps: entries in the order of insertion, and a table of positions that only this file knows.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_new(_: *mut Context, _ty: u64) -> u64 {
    missing("map_new")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_find(_: *mut Context, _map: u64, _ty: u64, _key: u64) -> u64 {
    missing("map_find")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_at(_: *mut Context, _map: u64, _ty: u64, _key: u64) -> u64 {
    missing("map_at")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_change(_: *mut Context, _place: u64, _ty: u64, _key: u64) -> u64 {
    missing("map_change")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn map_put(_: *mut Context, _place: u64, _ty: u64, _key: u64, _value: u64) -> u64 {
    missing("map_put")
}
