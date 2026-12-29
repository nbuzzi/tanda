//! What the process holds in memory, as far as its allocator says. The command `tanda` counts, and limits a run by it. A program inside of
//! another one does not count, and `held` stays 0 there.
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

static HELD: AtomicIsize = AtomicIsize::new(0);

/// A thread tells the others only when this much has changed, so that they do not wait for one another at every allocation. When it ends it
/// tells the rest: with thousands of threads, what each one left out would add up.
const TOLD: usize = 64 << 10;

struct Own(Cell<isize>);

impl Drop for Own {
    fn drop(&mut self) {
        HELD.fetch_add(self.0.get(), Relaxed);
    }
}

thread_local! {
    // `std::thread_local` is one of the things that an allocator may use: it does not allocate through it.
    static OWN: Own = const { Own(Cell::new(0)) };
}

/// The allocator took this many bytes, or gave them back when the number is negative.
#[inline]
pub fn changed(bytes: isize) {
    let counted = OWN.try_with(|own| {
        let sum = own.0.get().wrapping_add(bytes);
        if sum.unsigned_abs() < TOLD {
            own.0.set(sum);
        } else {
            own.0.set(0);
            HELD.fetch_add(sum, Relaxed);
        }
    });
    // A thread that is ending has said its rest already, and tells each one.
    if counted.is_err() {
        HELD.fetch_add(bytes, Relaxed);
    }
}

/// Bytes that are held now, within some hundred KiB.
pub fn held() -> usize {
    HELD.load(Relaxed).max(0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread of `par_map` often ends with less than `TOLD` that it has not said. A server makes thousands of them.
    #[test]
    fn what_a_thread_took_is_counted_after_it_ends() {
        let before = held();
        for _ in 0..100 {
            std::thread::spawn(|| changed(TOLD as isize - 1)).join().unwrap();
        }
        assert_eq!(held() - before, 100 * (TOLD - 1));
    }
}
