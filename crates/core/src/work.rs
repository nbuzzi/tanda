//! How much a thread goes through values. `==`, the order, the hash, text, JSON and letting go of a value take as long as there are values
//! in it, and none of them asks the machine. So they count here what they go through, and after each `EACH` the clock is looked at. When
//! the time is over they stop where they are, with a result that means nothing: who began the work asks `over` before using it.
//!
//! `over` is about the innermost `Watch` of this thread. What belongs to the whole run is its `Cut`: every watch of the run tells it, on
//! any thread, and nothing takes that back.
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Instant;

/// Values between two looks at the clock. A long text counts as one value for each `TEXT` bytes.
pub const EACH: usize = 65_536;
pub const TEXT: usize = 1024;

thread_local! {
    /// Until the next look. 0 for good when the time is over.
    static LEFT: Cell<usize> = const { Cell::new(EACH) };
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    static OVER: Cell<bool> = const { Cell::new(false) };
    static FORCED: Cell<bool> = const { Cell::new(false) };
    /// Without a destructor, as all of these: a host can call a program while the thread ends.
    static REHEARSAL: RefCell<ManuallyDrop<Option<Rehearsal>>> = const { RefCell::new(ManuallyDrop::new(None)) };
}

/// Whether something was cut short in one run. Each run has its own.
#[derive(Default)]
pub struct Cut(AtomicBool);

impl Cut {
    pub fn happened(&self) -> bool {
        self.0.load(SeqCst)
    }
}

/// For tests: the time of every watch is over when so many values were gone through, whatever the clock says. `happened` tells that it came
/// to that. It is for this thread, and the machine gives it to the threads of `par_map`.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct Rehearsal {
    pub after: usize,
    pub happened: Arc<AtomicBool>,
}

#[doc(hidden)]
pub fn rehearse(new: Option<Rehearsal>) {
    drop(ManuallyDrop::into_inner(REHEARSAL.replace(ManuallyDrop::new(new))));
}

#[doc(hidden)]
pub fn rehearsal() -> Option<Rehearsal> {
    REHEARSAL.with_borrow(|r| Option::clone(r))
}

/// The time that the work of this thread has, until this is dropped. Then it is as before, but the run knows if something was cut short.
pub struct Watch<'a> {
    cut: &'a Cut,
    until: Option<Instant>,
    over: bool,
    forced: bool,
    /// It belongs to this thread.
    here: PhantomData<*const ()>,
}

pub fn watch(until: Option<Instant>, cut: &Cut) -> Watch<'_> {
    let forced = REHEARSAL.with_borrow(|r| r.is_some());
    let watch = Watch { cut, until: UNTIL.replace(until), over: OVER.replace(false), forced: FORCED.replace(forced), here: PhantomData };
    LEFT.set(first());
    watch
}

/// Values until the first look
fn first() -> usize {
    if FORCED.get() {
        REHEARSAL.with_borrow(|r| r.as_ref().map_or(EACH, |r| r.after))
    } else {
        EACH
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        if OVER.get() {
            self.cut.0.store(true, SeqCst);
        }
        UNTIL.set(self.until);
        OVER.set(self.over);
        FORCED.set(self.forced);
        LEFT.set(if self.over { 0 } else { first() });
    }
}

/// Runs work that is not of this thread's run, such as what a host does for itself: nothing cuts it short, and it does not count.
pub fn paused<T>(work: impl FnOnce() -> T) -> T {
    /// Also when it panics
    struct Back(usize, Option<Instant>, bool, bool);
    impl Drop for Back {
        fn drop(&mut self) {
            LEFT.set(self.0);
            UNTIL.set(self.1);
            OVER.set(self.2);
            FORCED.set(self.3);
        }
    }
    let _back = Back(LEFT.replace(EACH), UNTIL.replace(None), OVER.replace(false), FORCED.replace(false));
    work()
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

/// Counts values that were let go. That cannot stop, so nothing is cut short, and only the next look comes sooner.
#[inline]
pub fn freed(values: usize) {
    LEFT.set(match LEFT.get() {
        0 => 0,
        left => left.saturating_sub(values).max(1),
    });
}

#[cold]
fn look() -> bool {
    if FORCED.get() {
        REHEARSAL.with_borrow(|r| r.iter().for_each(|r| r.happened.store(true, SeqCst)));
        OVER.set(true);
    }
    if !OVER.get() && UNTIL.get().is_some_and(|until| Instant::now() >= until) {
        OVER.set(true);
    }
    LEFT.set(if OVER.get() { 0 } else { EACH });
    !OVER.get()
}

/// For the innermost watch of this thread: something was cut short because the time is over.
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
        let (run, other) = (Cut::default(), Cut::default());
        let outer = watch(Some(Instant::now()), &run);
        assert!(went(EACH - 1) && !over());
        assert!(!went(1) && over());
        // It stays over, also for the smallest work.
        assert!(!went(0) && !went(1) && !read(TEXT) && read(TEXT - 1));
        {
            let _inner = watch(None, &other);
            assert!(went(EACH * 3) && !over());
        }
        assert!(over() && !went(0));
        assert!(!run.happened());
        drop(outer);
        assert!(!over() && went(EACH * 3));
        assert!(run.happened() && !other.happened());
    }

    #[test]
    fn letting_go_cuts_nothing_short() {
        let run = Cut::default();
        let watch = watch(Some(Instant::now()), &run);
        freed(EACH * 3);
        assert!(!over() && !went(1) && over());
        freed(1);
        assert!(!went(0));
        drop(watch);
    }

    #[test]
    fn what_a_host_does_is_not_cut_short() {
        let run = Cut::default();
        let watch = watch(Some(Instant::now()), &run);
        assert!(went(EACH - 1));
        assert!(paused(|| went(EACH * 3) && went(EACH * 3) && !over()));
        // The work of the run goes on where it was.
        assert!(!over() && !went(1) && over());
        assert!(paused(|| went(EACH * 3) && !over()) && over() && !went(0));
        drop(watch);
        assert!(run.happened());
        let panic = std::panic::catch_unwind(|| paused(|| std::panic::resume_unwind(Box::new(1))));
        assert!(panic.is_err() && LEFT.get() == EACH);
    }

    #[test]
    fn a_run_knows_what_an_inner_watch_cut_short() {
        let run = Cut::default();
        let outer = watch(None, &run);
        drop({
            let inner = watch(Some(Instant::now()), &run);
            went(EACH);
            inner
        });
        assert!(!over() && run.happened());
        drop(outer);
        assert!(run.happened());
    }
}
