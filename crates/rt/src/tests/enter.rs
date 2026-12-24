//! Into compiled code and out of it, with a few instructions written by hand
#![cfg(target_arch = "x86_64")]
use super::*;
use std::arch::naked_asm;

/// A stub that gives the number in the area plus one, and forgets what it owes to its caller.
#[unsafe(naked)]
unsafe extern "sysv64" fn plus_one(_: *mut u8) -> u64 {
    naked_asm!(
        "mov rax, [rdi + 40]",
        "inc rax",
        "mov [rdi + 40], rax",
        "xor ebx, ebx",
        "xor r12d, r12d",
        "xor r15d, r15d",
        "xor eax, eax",
        "ret"
    )
}

/// Calls `list_new` (the fifteenth function) forever, some frames further in, with nothing in the registers that others need.
#[unsafe(naked)]
unsafe extern "sysv64" fn forever(_: *mut u8) -> u64 {
    naked_asm!(
        "mov r15, rdi",
        "sub rsp, 4096",
        "call 2f",
        "ud2",
        "2:",
        "xor ebx, ebx",
        "xor ebp, ebp",
        "3:",
        "mov rdi, r15",
        "mov rsi, [r15 + 40]",
        "mov edx, 10",
        "mov rax, [r15 + 24]",
        "call [rax + 8 * 14]",
        "jmp 3b",
    )
}

#[test]
fn in_and_out() {
    let plan = Plan::new();
    let int = plan.tables.types.find(&Type::Int).unwrap();
    let (module, host) = (plan.module(), Outside::default());
    let mut run = Run::new(&module, &plan.tables, &host, &Limits::default(), &Checks::default());
    unsafe { run.context().add(AREA as usize).cast::<u64>().write(41) };
    let status = unsafe { run.enter(plus_one as *const u8) };
    assert_eq!(status, 0);
    assert_eq!(run.end(status, int).0.unwrap(), Value::Int(42));
}

/// A function without a status cannot go on, and the run ends from far inside. What this function had in registers is still there.
#[test]
fn leaving_at_once() {
    assert_eq!(find("list_new"), Some(14));
    let mut kept = std::hint::black_box([1u64, 2, 3, 4, 5, 6, 7, 8]);
    for round in 1..50 {
        let mut plan = Plan::new();
        let list = plan.ty("[Int]");
        let block = plan.tables.types.list[list as usize].block.unwrap();
        let (module, host) = (plan.module(), Outside::default());
        let checks = Checks { keep: true, fail_at: Some(round) };
        let mut run = Run::new(&module, &plan.tables, &host, &Limits::default(), &checks);
        unsafe { run.context().add(AREA as usize).cast::<u64>().write(block.into()) };
        let status = unsafe { run.enter(forever as *const u8) };
        assert_eq!(status, 1);
        assert_eq!(run.end(status, list).0.unwrap_err().to_string(), "R009 there is no more memory");
        kept.iter_mut().for_each(|x| *x += 1);
    }
    assert_eq!(kept, [50, 51, 52, 53, 54, 55, 56, 57]);
}
