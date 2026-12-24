//! The call itself: a few instructions that put words into registers and on the stack, as the calling convention of the system says.
//! Both versions describe their frame for the system, so that errors which a library handles inside of itself find their way.

/// An argument as the processor gets it. A Float of 32 bits is in the lower half of its word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Int(u64),
    Float(u64),
}

/// What comes back in the registers for numbers and for Floats. Only the declaration says which of them means something.
#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct Back {
    pub int: u64,
    pub float: u64,
}

#[cfg(windows)]
mod system {
    use super::{Back, Word};

    // Every argument has a position. The first four go into registers by it, numbers and Floats alike, and the caller keeps room for
    // those four on the stack, right before the others. So all of them are put on the stack, and the first four are read from there. Each
    // one goes into both kinds of registers: functions such as printf look for a Float among the numbers.
    std::arch::global_asm!(
        ".globl tanda_ffi_call",
        ".seh_proc tanda_ffi_call",
        "tanda_ffi_call:", // rcx: function, rdx: words, r8: how many, even and at least 4, r9: where the result goes
        "push rbp",
        ".seh_pushreg rbp",
        "push rbx",
        ".seh_pushreg rbx",
        "push rsi", // only so that the stack is at a multiple of 16
        ".seh_pushreg rsi",
        "mov rbp, rsp",
        ".seh_setframe rbp, 0",
        ".seh_endprologue",
        "mov rbx, r9",
        "mov rax, rcx",
        "2:", // the last one first, which also touches the pages of the stack in order
        "push qword ptr [rdx + r8*8 - 8]",
        "dec r8",
        "jnz 2b",
        "mov rcx, [rsp]",
        "mov rdx, [rsp + 8]",
        "mov r8, [rsp + 16]",
        "mov r9, [rsp + 24]",
        "movq xmm0, rcx",
        "movq xmm1, rdx",
        "movq xmm2, r8",
        "movq xmm3, r9",
        "call rax",
        "mov [rbx], rax",
        "movq qword ptr [rbx + 8], xmm0",
        "lea rsp, [rbp]",
        "pop rsi",
        "pop rbx",
        "pop rbp",
        "ret",
        ".seh_endproc",
    );

    extern "C" {
        fn tanda_ffi_call(function: usize, words: *const u64, count: usize, back: *mut Back);
    }

    /// # Safety
    /// There is a function at this address that takes these words, and whatever they point to is good for what it does with it.
    pub unsafe fn call(function: usize, words: &[Word]) -> Back {
        let mut stack: Vec<u64> = words.iter().map(|(Word::Int(w) | Word::Float(w))| *w).collect();
        stack.resize(stack.len().max(4).next_multiple_of(2), 0);
        let mut back = Back::default();
        // SAFETY: `stack` has as many words as it says, an even number and at least 4, which keeps the stack aligned, and `back` is ours.
        // The rest is what the caller promises.
        unsafe { tanda_ffi_call(function, stack.as_ptr(), stack.len(), &mut back) };
        back
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Back, Word};

    /// The registers for the first 6 numbers and the first 8 Floats, whatever their order is
    #[repr(C)]
    #[derive(Default)]
    struct Registers {
        ints: [u64; 6],
        floats: [u64; 8],
    }

    // What has no register left goes on the stack, numbers and Floats in the order in which they come. `al` says how many registers with
    // Floats there may be, which functions such as printf ask for.
    std::arch::global_asm!(
        ".globl tanda_ffi_call",
        ".hidden tanda_ffi_call",
        ".type tanda_ffi_call, @function",
        "tanda_ffi_call:", // rdi: function, rsi: registers, rdx: words for the stack, rcx: how many, even, r8: where the result goes
        ".cfi_startproc",
        "push rbp",
        ".cfi_def_cfa_offset 16",
        ".cfi_offset rbp, -16",
        "mov rbp, rsp",
        ".cfi_def_cfa_register rbp",
        "push rbx",
        ".cfi_offset rbx, -24",
        "push r12", // only so that the stack is at a multiple of 16
        ".cfi_offset r12, -32",
        "mov rbx, r8",
        "mov r11, rdi",
        "mov r10, rsi",
        "test rcx, rcx",
        "jz 3f",
        "2:", // the last one first
        "push qword ptr [rdx + rcx*8 - 8]",
        "dec rcx",
        "jnz 2b",
        "3:",
        "mov rdi, [r10]",
        "mov rsi, [r10 + 8]",
        "mov rdx, [r10 + 16]",
        "mov rcx, [r10 + 24]",
        "mov r8, [r10 + 32]",
        "mov r9, [r10 + 40]",
        "movq xmm0, qword ptr [r10 + 48]",
        "movq xmm1, qword ptr [r10 + 56]",
        "movq xmm2, qword ptr [r10 + 64]",
        "movq xmm3, qword ptr [r10 + 72]",
        "movq xmm4, qword ptr [r10 + 80]",
        "movq xmm5, qword ptr [r10 + 88]",
        "movq xmm6, qword ptr [r10 + 96]",
        "movq xmm7, qword ptr [r10 + 104]",
        "mov eax, 8",
        "call r11",
        "mov [rbx], rax",
        "movq qword ptr [rbx + 8], xmm0",
        "lea rsp, [rbp - 16]",
        "pop r12",
        "pop rbx",
        "pop rbp",
        ".cfi_def_cfa rsp, 8",
        "ret",
        ".cfi_endproc",
        ".size tanda_ffi_call, . - tanda_ffi_call",
    );

    extern "C" {
        fn tanda_ffi_call(function: usize, registers: *const Registers, stack: *const u64, count: usize, back: *mut Back);
    }

    /// # Safety
    /// There is a function at this address that takes these words, and whatever they point to is good for what it does with it.
    pub unsafe fn call(function: usize, words: &[Word]) -> Back {
        let (mut registers, mut stack) = (Registers::default(), vec![]);
        let (mut ints, mut floats) = (registers.ints.iter_mut(), registers.floats.iter_mut());
        for word in words {
            let (value, register) = match word {
                Word::Int(value) => (*value, ints.next()),
                Word::Float(value) => (*value, floats.next()),
            };
            match register {
                Some(register) => *register = value,
                None => stack.push(value),
            }
        }
        stack.resize(stack.len().next_multiple_of(2), 0);
        let mut back = Back::default();
        // SAFETY: `registers` has the form that is read, `stack` has as many words as it says, an even number, which keeps the stack
        // aligned, and `back` is ours. The rest is what the caller promises.
        unsafe { tanda_ffi_call(function, &registers, stack.as_ptr(), stack.len(), &mut back) };
        back
    }
}

pub use system::call;
