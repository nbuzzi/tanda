//! Lists. The items lie flat behind the head of the object.
use crate::context::Context;
use crate::missing;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_new(_: *mut Context, _ty: u64, _room: u64) -> u64 {
    missing("list_new")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_room(_: *mut Context, _list: u64, _ty: u64, _more: u64) -> u64 {
    missing("list_room")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_push(_: *mut Context, _place: u64, _ty: u64, _item: u64) -> u64 {
    missing("list_push")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_at(_: *mut Context, _list: u64, _ty: u64, _at: u64) -> u64 {
    missing("list_at")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_change(_: *mut Context, _place: u64, _ty: u64, _at: u64) -> u64 {
    missing("list_change")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_concat(_: *mut Context, _a: u64, _b: u64, _ty: u64) -> u64 {
    missing("list_concat")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn list_range(_: *mut Context, _from: u64, _to: u64) -> u64 {
    missing("list_range")
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn combine(_: *mut Context, _how: u64, _list: u64, _keys: u64, _call: u64, _result: u64) -> u64 {
    missing("combine")
}
