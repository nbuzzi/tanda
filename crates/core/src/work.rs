//! How much a thread goes through values. `==`, the order, the hash, text, JSON and letting go of a value take as long as there are values
//! in it, and none of them asks the machine. So they count here what they go through, and after each `EACH` the clock is looked at. When
//! the time is over they stop where they are, with a result that means nothing: who began the work asks `over` before using it.
use std::cell::Cell;
use std::marker::PhantomData;
use std::time::Instant;

/// Values between two looks at the clock. A long text counts as one value for each `TEXT` bytes.
pub const EACH: usize = 65_536;
pub const TEXT: usize = 1024;

thread_local! {
    /// Until the next look. 0 for good when the time is over.
    static LEFT: Cell<usize> = const { Cell::new(EACH) };
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    static OVER: Cell<bool> = const { Cell::new(false) };
}

/// The time that the work of this thread has, until this is dropped. Then it is as before.
pub struct Watch {
    until: Option<Instant>,
    over: bool,
    /// It belongs to this thread.
    here: PhantomData<*const ()>,
}

pub fn watch(until: Option<Instant>) -> Watch {
    LEFT.set(EACH);
    Watch { until: UNTIL.replace(until), over: OVER.replace(false), here: PhantomData }
}

impl Drop for Watch {
    fn drop(&mut self) {
        UNTIL.set(self.until);
        OVER.set(self.over);
        LEFT.set(if self.over { 0 } else { EACH });
    }
}

/// Counts that this many values were gone through. False when there is no time for more.
#[inline]
pub fn went(values: usize) -> bool {
    let left = LEFT.get();
    if values < left {
        LEFT.set(left - values);
        return true;
    }
    look()
}

/// The same for a text or data of this many bytes, where a short one is free.
#[inline]
pub fn read(bytes: usize) -> bool {
    bytes < TEXT || went(bytes / TEXT)
}

#[cold]
fn look() -> bool {
    if !OVER.get() && UNTIL.get().is_some_and(|until| Instant::now() >= until) {
        OVER.set(true);
    }
    LEFT.set(if OVER.get() { 0 } else { EACH });
    !OVER.get()
}

/// The time is over, and something was cut short because of it or could have been.
#[inline]
pub fn over() -> bool {
    OVER.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_seen_after_so_many_values() {
        assert!(went(usize::MAX) && !over());
        let outer = watch(Some(Instant::now()));
        assert!(went(EACH - 1) && !over());
        assert!(!went(1) && over());
        // It stays over, also for the smallest work.
        assert!(!went(0) && !went(1) && !read(TEXT) && read(TEXT - 1));
        {
            let _inner = watch(None);
            assert!(went(EACH * 3) && !over());
        }
        assert!(over() && !went(0));
        drop(outer);
        assert!(!over() && went(EACH * 3));
    }
}
