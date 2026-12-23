//! Between the values of `tanda_core` and values in memory: arguments and results of builtins, what a program gives back, and what a host
//! hands to a function. Slow by its nature, and used by everything that has no entry of its own.
//!
//! A function value crosses as a `Value::Func` that holds the object, so that `[f, g].rev()` works; it is shown as `<fn>`.
use crate::context::Context;
use crate::layout::Ty;
use crate::missing;
use tanda_core::Value;

/// The value at this address. What is there still belongs to who had it.
///
/// # Safety
/// There is a value of this type at the address.
pub unsafe fn read(_c: &Context, _ty: Ty, _at: *const u8) -> Value {
    missing("border::read")
}

/// Writes a value to memory, which owns it from then on. Fails with R009 when it is too large, and then nothing is owned.
///
/// # Safety
/// There is room for a value of this type at the address, and the value has this type.
pub unsafe fn write(_c: &mut Context, _ty: Ty, _value: &Value, _to: *mut u8) -> Result<(), tanda_core::Error> {
    missing("border::write")
}

/// Releases everything that a value in memory owns.
///
/// # Safety
/// There is a value of this type at the address, and nobody uses it afterwards.
pub unsafe fn release(_c: &mut Context, _ty: Ty, _at: *mut u8) {
    missing("border::release")
}
