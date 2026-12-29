//! What the process holds in memory, as far as its allocator says. The command `tanda` counts, and limits a run by it. A program inside of
//! another one does not count, and `held` stays 0 there.
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

static HELD: AtomicIsize = AtomicIsize::new(0);

/// A thread tells the others only when this much has changed, so that they do not wait for one another at every allocation. A thread that
/// ends keeps less than this to itself.
const TOLD: usize = 64 << 10;

thread_local! {
    static OWN: Cell<isize> = const { Cell::new(0) };
}

/// The allocator took this many bytes, or gave them back when the number is negative.
#[inline]
pub fn changed(bytes: isize) {
    // A thread that is ending has nothing left to count with.
    let _ = OWN.try_with(|own| {
        let sum = own.get().wrapping_add(bytes);
        if sum.unsigned_abs() < TOLD {
            own.set(sum);
        } else {
            own.set(0);
            HELD.fetch_add(sum, Relaxed);
        }
    });
}

/// Bytes that are held now, within some hundred KiB.
pub fn held() -> usize {
    HELD.load(Relaxed).max(0) as usize
}
