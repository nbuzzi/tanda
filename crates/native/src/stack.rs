//! Enough stack for compiled code, which has a frame for each open call: the one of this thread when it is large, as in the command, or a
//! new thread.
use std::io::Result;

/// As large as the one of the interpreter. The system only gives what is used.
const STACK: usize = 256 << 20;
/// With less than this left, a new thread is worth it.
pub const ENOUGH: usize = STACK / 2;
/// What the system may keep for itself at the end
const GUARD: usize = 64 << 10;

/// Runs `f` with the lowest address of the stack that it may use.
#[cfg(test)]
pub fn with_enough<T: Send>(f: impl FnOnce(usize) -> T + Send) -> Result<T> {
    with_room(ENOUGH, f)
}

/// Runs `f` with the lowest address of a stack that has at least `need` bytes left: this thread's own when it does, or else a new thread.
pub fn with_room<T: Send>(need: usize, f: impl FnOnce(usize) -> T + Send) -> Result<T> {
    let need = need.min(ENOUGH);
    if let Some(end) = end().filter(|end| here().saturating_sub(*end) >= need) {
        return Ok(f(end));
    }
    std::thread::scope(|scope| {
        let run = || {
            let first = here();
            f(end().unwrap_or(first - STACK + GUARD))
        };
        let thread = std::thread::Builder::new().stack_size(STACK + 2 * GUARD).spawn_scoped(scope, run)?;
        Ok(thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    })
}

/// About where the stack is now
#[inline(never)]
fn here() -> usize {
    let mark = 0u8;
    std::ptr::from_ref(std::hint::black_box(&mark)) as usize
}

/// The lowest address of the stack of this thread, when the system tells it
#[cfg(target_os = "linux")]
fn end() -> Option<usize> {
    let mut end = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: the attributes are only read after they were filled in, and given back.
    unsafe {
        let mut about = std::mem::zeroed();
        if libc::pthread_getattr_np(libc::pthread_self(), &mut about) != 0 {
            return None;
        }
        let failed = libc::pthread_attr_getstack(&about, &mut end, &mut size);
        libc::pthread_attr_destroy(&mut about);
        (failed == 0).then_some(end as usize + GUARD)
    }
}

#[cfg(windows)]
fn end() -> Option<usize> {
    let (mut low, mut high) = (0, 0);
    // SAFETY: it only writes the two numbers.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits(&mut low, &mut high) };
    Some(low + GUARD)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn end() -> Option<usize> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses about as many bytes of the stack, and touches them.
    fn dig(end: usize) -> usize {
        let block = std::hint::black_box([1u8; 4096]);
        if here() < end + (64 << 10) {
            return block[7] as usize;
        }
        dig(end) + block[8] as usize
    }

    #[test]
    fn all_of_it_can_be_used() {
        let deep = |end: usize| (here() - end, dig(end));
        // From a small one it goes to another thread.
        let (room, frames) = with_enough(deep).unwrap();
        assert!(room >= ENOUGH && frames * 4096 > ENOUGH / 2, "{room} {frames}");
        // From a large one it stays where it is.
        let outer = std::thread::Builder::new().stack_size(STACK).spawn(|| {
            let me = std::thread::current().id();
            with_enough(move |end| (std::thread::current().id() == me, here() - end)).unwrap()
        });
        let (same, room) = outer.unwrap().join().unwrap();
        assert!(room > ENOUGH);
        assert_eq!(same, cfg!(any(target_os = "linux", windows)));
    }
}
