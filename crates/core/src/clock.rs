//! The two clocks. On a computer they are the ones of the system. WebAssembly in a browser has none, and asks the page.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
mod system {
    pub use std::time::Instant;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Seconds since 1970
    pub fn seconds() -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod system {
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

    /// Seconds since 1970
    pub fn seconds() -> i64 {
        since_1970().as_secs() as i64
    }
}

pub use system::{seconds, Instant};
