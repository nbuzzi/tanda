//! Counts the instructions that finished code executes, by running it one instruction at a time. It is exact, and the same on a busy
//! computer: for tests that say how much a call may cost, and for `crates/native/examples/count.rs`.
use std::cell::Cell;
use std::sync::Once;

thread_local! {
    /// Where the code begins, and how often each of its bytes began an instruction. The handler runs in the thread that is counted.
    static AT: Cell<(usize, *mut u64, usize)> = const { Cell::new((0, std::ptr::null_mut(), 0)) };
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// The trap flag: the processor stops after the next instruction.
const TRAP: u64 = 0x100;

/// Runs `f`, and gives what it gave and how often each byte of the `size` bytes at `code` began an instruction.
pub fn count<T>(code: *const u8, size: usize, f: impl FnOnce() -> T) -> (T, Vec<u64>) {
    static READY: Once = Once::new();
    READY.call_once(|| unsafe { system::listen() });
    let mut counts = vec![0u64; size];
    AT.set((code as usize, counts.as_mut_ptr(), size));
    ON.set(true);
    // SAFETY: the flag only leads to `one`, which is ready. The red zone of the caller is stepped over.
    unsafe { std::arch::asm!("lea rsp, [rsp - 128]", "pushfq", "or qword ptr [rsp], 0x100", "popfq", "lea rsp, [rsp + 128]") };
    let out = f();
    ON.set(false);
    // One more trap comes, and it finds that nobody counts any more.
    std::hint::black_box(&counts);
    AT.set((0, std::ptr::null_mut(), 0));
    (out, counts)
}

/// One instruction is done, and the one at `at` is next. Gives the flags to go on with.
fn one(at: u64, flags: u64) -> u64 {
    if !ON.get() {
        return flags & !TRAP;
    }
    let (from, counts, size) = AT.get();
    let far = (at as usize).wrapping_sub(from);
    if far < size {
        // SAFETY: `count` waits with the numbers, and nobody else has them meanwhile.
        unsafe { *counts.add(far) += 1 };
    }
    flags | TRAP
}

#[cfg(windows)]
mod system {
    const SINGLE_STEP: u32 = 0x8000_0004;
    /// The places of the flags and of the next instruction in the CONTEXT of x86-64
    const FLAGS: usize = 0x44;
    const NEXT: usize = 0xf8;

    #[repr(C)]
    struct Pointers {
        record: *const u32,
        context: *mut u8,
    }

    extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut Pointers) -> i32) -> *mut u8;
    }

    unsafe extern "system" fn step(p: *mut Pointers) -> i32 {
        if *(*p).record != SINGLE_STEP {
            return 0;
        }
        let flags = (*p).context.add(FLAGS).cast::<u32>();
        let next = (*p).context.add(NEXT).cast::<u64>();
        *flags = super::one(*next, u64::from(*flags)) as u32;
        -1
    }

    pub unsafe fn listen() {
        assert!(!AddVectoredExceptionHandler(1, step).is_null());
    }
}

#[cfg(target_os = "linux")]
mod system {
    unsafe extern "C" fn step(_: i32, _: *mut libc::siginfo_t, context: *mut libc::c_void) {
        let regs = &mut (*context.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
        let flags = super::one(regs[libc::REG_RIP as usize] as u64, regs[libc::REG_EFL as usize] as u64);
        regs[libc::REG_EFL as usize] = flags as i64;
    }

    pub unsafe fn listen() {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = step as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO;
        assert_eq!(libc::sigaction(libc::SIGTRAP, &action, std::ptr::null_mut()), 0);
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub unsafe fn listen() {
        panic!("nobody has tried this here");
    }
}
