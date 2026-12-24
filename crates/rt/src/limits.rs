//! Steps and time. docs/decisions/003-steps.md says how the count of SPEC.md comes out exactly.
use crate::context::Context;
use std::time::Instant;
use tanda_core::Error;

/// Steps between two looks at the clock
pub const MARK: u64 = 1 << 16;

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn more(c: *mut Context, steps: u64) -> u64 {
    // SAFETY: the first argument is the context, and nobody else uses it during the call.
    let c = unsafe { &mut *c };
    match pay(c, steps) {
        Ok(()) => 0,
        Err(error) => c.raise(error),
    }
}

/// Counts steps. Used by `more` and by every function that counts its own.
pub fn pay(c: &mut Context, steps: u64) -> Result<(), Error> {
    if let Some(left) = c.fuel.checked_sub(steps) {
        c.fuel = left;
        return Ok(());
    }
    let all = c.fuel + c.rest;
    let left = all.saturating_sub(steps);
    c.fuel = left.min(MARK);
    c.rest = left - c.fuel;
    if steps > all {
        return Err(Error::new("R009", format!("more than {} steps", c.limits.steps)));
    }
    look(c)
}

/// Looks at the clock. A function of the host does it when it comes back.
pub fn look(c: &mut Context) -> Result<(), Error> {
    if let Some(error) = c.pending.take() {
        return Err(error);
    }
    if c.until.is_some_and(|until| Instant::now() >= until) {
        return Err(Error::new("R009", format!("it took more than {} s", c.limits.seconds)));
    }
    Ok(())
}

/// Work that does not count, because it only comes from how this machine does it, such as copying a list that is shared. It brings the
/// next look at the clock closer, by as many steps as it would weigh.
pub fn hurry(c: &mut Context, work: u64) {
    let work = c.fuel.min(work);
    c.fuel -= work;
    c.rest += work;
}
