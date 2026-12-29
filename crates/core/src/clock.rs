//! The two clocks, and the limit of time inside of one operation.
//!
//! On a computer the clocks are the ones of the system. WebAssembly in a browser has none. With the feature `page-clock` it asks the page,
//! as the playground of the website does. Without it there is no clock: `seconds` is 0, and only steps limit a program.
//!
//! The machine looks at the clock between its instructions, and one instruction can take very long: comparing two lists of lists, sorting
//! texts of some megabytes, or going through Json data whose parts are shared, which is small in memory and without end for whoever
//! follows it.
//!
//! Whoever does such work calls `work`. Most of the time that is a subtraction. When the time is over it leaves by unwinding, because `==`,
//! an order and a hash have no way to give an error. `within` catches that, and nothing else sees it. In a program that is built with
//! `panic = "abort"` nothing can be caught, so there `work` does nothing, and one operation may take as long as it takes.
//! That is so in the browser too: there the page ends a worker that does not answer.
use std::cell::Cell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
mod system {
    /// Is there a clock?
    pub const THERE: bool = true;
    pub use std::time::Instant;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Seconds since 1970
    pub fn seconds() -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }
}

#[cfg(all(target_family = "wasm", target_os = "unknown", not(feature = "page-clock")))]
mod system {
    pub const THERE: bool = false;
    /// Nobody may ask it for the time here: the program would end.
    pub use std::time::Instant;

    pub fn seconds() -> i64 {
        0
    }
}

#[cfg(all(target_family = "wasm", target_os = "unknown", feature = "page-clock"))]
mod system {
    pub const THERE: bool = true;
    use std::time::Duration;

    #[link(wasm_import_module = "tanda")]
    extern "C" {
        /// Milliseconds since 1970, and never less than the last time.
        fn clock() -> f64;
    }

    fn since_1970() -> Duration {
        // SAFETY: the page gives a function that takes nothing and touches no memory.
        Duration::try_from_secs_f64(unsafe { clock() } / 1000.0).unwrap_or_default()
    }

    /// The part of `std::time::Instant` that is used here. That one ends the program where there is no clock.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub struct Instant(Duration);

    impl Instant {
        pub fn now() -> Instant {
            Instant(since_1970())
        }
        pub fn elapsed(&self) -> Duration {
            since_1970().saturating_sub(self.0)
        }
        pub fn checked_add(self, more: Duration) -> Option<Instant> {
            self.0.checked_add(more).map(Instant)
        }
    }

    impl std::ops::AddAssign<Duration> for Instant {
        fn add_assign(&mut self, more: Duration) {
            self.0 += more;
        }
    }

    /// Seconds since 1970
    pub fn seconds() -> i64 {
        since_1970().as_secs() as i64
    }
}

pub use system::{seconds, Instant, THERE};

/// Units of work between two looks at the clock. One unit is 1 KiB of text, or some ten values: far less than a microsecond.
const LOOK: usize = 1 << 14;

thread_local! {
    static LEFT: Cell<usize> = const { Cell::new(LOOK) };
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The time was over in the middle of an operation.
#[derive(Debug, PartialEq, Eq)]
pub struct Over;

/// Sets the time for this thread, and puts back what was there, also when something unwinds.
struct Set(Option<Instant>);

impl Set {
    fn new(until: Option<Instant>) -> Set {
        Set(UNTIL.replace(until))
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        UNTIL.set(self.0);
    }
}

/// Runs this on this thread. An error when a `work` in it found the time over. Every other panic goes on.
pub fn within<T>(until: Option<Instant>, run: impl FnOnce() -> T) -> Result<T, Over> {
    let _set = Set::new(until);
    catch_unwind(AssertUnwindSafe(run)).map_err(|panic| match panic.downcast::<Over>() {
        Ok(over) => *over,
        Err(other) => resume_unwind(other),
    })
}

/// Moves the time of the `within` around this, for who took other work out of it.
pub fn move_to(until: Option<Instant>) {
    UNTIL.set(until);
}

/// Runs code of somebody else, such as a host, which does not expect that comparing two values ends in a panic.
pub fn paused<T>(run: impl FnOnce() -> T) -> T {
    let _set = Set::new(None);
    run()
}

/// Says that this much work comes now.
#[inline(always)]
pub fn work(units: usize) {
    let left = LEFT.get();
    if units < left {
        LEFT.set(left - units);
    } else {
        look();
    }
}

/// The work of going through this many values, once.
#[inline(always)]
pub fn values(count: usize) {
    work(1 + count / 32);
}

/// The work of going through this many bytes. Short texts are not worth the subtraction.
#[inline(always)]
pub fn bytes(count: usize) {
    if count >= 1024 {
        work(count / 1024);
    }
}

#[cold]
#[inline(never)]
fn look() {
    LEFT.set(LOOK);
    if cfg!(panic = "unwind") && UNTIL.get().is_some_and(|until| Instant::now() >= until) {
        // Without the message that a panic prints.
        resume_unwind(Box::new(Over));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;
    use std::time::Duration;

    #[test]
    fn work_ends_when_the_time_is_over() {
        let start = Instant::now();
        let until = Some(start + Duration::from_millis(50));
        let same = |_: i32| (0..60).fold(Value::Int(1), |v, _| Value::list(vec![v.clone(), v]));
        let (a, b) = (same(1), same(2));
        // Two to the power of 60 values
        assert_eq!(within(until, || a == b), Err(Over));
        assert_eq!(within(until, || a.order(&b)), Err(Over));
        assert_eq!(within(until, || a.compare(&b)), Err(Over));
        assert!(start.elapsed() >= Duration::from_millis(50));
        // Nothing of it is left, and a host has all the time.
        assert_eq!(within(None, || work(LOOK * 2)), Ok(()));
        assert_eq!(within(until, || paused(|| work(LOOK * 2))), Ok(()));
        assert_eq!(within(until, || within(None, || work(LOOK * 2))), Ok(Ok(())));
        work(LOOK * 2);
    }

    #[test]
    fn other_panics_go_on() {
        let end = catch_unwind(|| within(None, || resume_unwind(Box::new("other"))));
        assert_eq!(*end.unwrap_err().downcast::<&str>().unwrap(), "other");
    }
}
