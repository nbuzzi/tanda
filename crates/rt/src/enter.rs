//! Into compiled code, and out of it at once from far inside. Only for x86-64.
use std::arch::naked_asm;

/// Calls the stub with the context, and writes where the stack is, so that `leave` finds back. What the caller wants kept is kept here
/// too, because `leave` skips the stub, which would do it.
///
/// # Safety
/// The stub is code that takes the context in rdi and gives a status in rax.
#[unsafe(naked)]
pub unsafe extern "sysv64" fn enter(stub: *const u8, context: *mut u8, back: *mut u64) -> u64 {
    naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "sub rsp, 8",
        "mov [rdx], rsp",
        "mov rax, rdi",
        "mov rdi, rsi",
        "call rax",
        "add rsp, 8",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    )
}

/// Goes back to who called `enter`, as if the stub had given status 1.
///
/// # Safety
/// `enter` wrote this number and did not come back yet. Everything that was called since then is given up, so nothing of it may need an end.
#[unsafe(naked)]
pub unsafe extern "sysv64" fn leave(back: u64) -> ! {
    naked_asm!("mov rsp, rdi", "mov eax, 1", "add rsp, 8", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx", "ret",)
}
