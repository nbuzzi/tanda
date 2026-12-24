//! Runs machine code in tests: with the convention of this system, and with that of Linux also on Windows, because rustc can call both.
#![allow(dead_code)]
use tanda_ir::toy;
use tanda_ir::{interp, Module};
use tanda_x64::load::{load, Loaded};
use tanda_x64::{compile, Object, System};

pub struct Machine {
    pub object: Object,
    pub loaded: Loaded,
    system: System,
    doors: Vec<u32>,
}

pub const SYSTEMS: [System; 2] = [System::Windows, System::SystemV];

pub fn machine(module: &Module, system: System) -> Result<Machine, String> {
    let object = compile(module, system)?;
    assert!(object.fixes.iter().all(|f| f.at as usize + 8 <= object.data.len()));
    let names = module.runtime.iter().map(|r| {
        let there = if system == System::here() { toy::find(&r.name) } else { other(&r.name) };
        there.ok_or_else(|| format!("no function {}", r.name))
    });
    let loaded = load(&object, &names.collect::<Result<Vec<_>, _>>()?)?;
    Ok(Machine { object, loaded, system, doors: module.doors.clone() })
}

impl Machine {
    /// Calls a door. None when the function failed.
    pub fn call(&self, module: &Module, context: *mut u8, func: u32, args: &[u64]) -> Option<Vec<u64>> {
        let door = self.doors.iter().position(|d| *d == func).expect("a door");
        const NOBODY: u64 = 0x5555_5555_5555_5555;
        let mut results = vec![NOBODY; module.funcs[func as usize].results.len() + 1];
        let door = self.loaded.door(door);
        // SAFETY: the module passed the verifier and this is one of its doors.
        let failed = unsafe {
            if self.system == System::here() {
                door(context, args.as_ptr(), results.as_mut_ptr())
            } else {
                foreign(door as *const () as usize, context, args.as_ptr(), results.as_mut_ptr())
            }
        };
        assert_eq!(results.pop(), Some(NOBODY), "written behind the results");
        match failed {
            0 => Some(results),
            1 => {
                assert!(results.iter().all(|x| *x == NOBODY), "results of a function that failed");
                None
            }
            other => panic!("a door gave {other}"),
        }
    }
}

/// Calls with the convention that this system does not have.
unsafe fn foreign(door: usize, context: *mut u8, args: *const u64, results: *mut u64) -> u64 {
    // SAFETY: the caller has a door of the other system.
    unsafe {
        if cfg!(windows) {
            std::mem::transmute::<usize, unsafe extern "sysv64" fn(*mut u8, *const u64, *mut u64) -> u64>(door)(context, args, results)
        } else {
            std::mem::transmute::<usize, unsafe extern "win64" fn(*mut u8, *const u64, *mut u64) -> u64>(door)(context, args, results)
        }
    }
}

const NAMES: [&str; 10] = ["drop", "new", "list_room", "more", "fail_int", "fail_index", "fail_deep", "digits", "noise", "half"];
const WORDS: [usize; 10] = [2, 1, 3, 1, 3, 2, 0, 7, 1, 1];

/// The functions of the toy runtime behind the convention of the other system. Each leaves something else in every register that the
/// other convention lets it change.
fn other(name: &str) -> Option<usize> {
    #[cfg(windows)]
    macro_rules! table { ($($n:literal)*) => { [$(windows::<$n> as *const () as usize),*] } }
    #[cfg(not(windows))]
    macro_rules! table { ($($n:literal)*) => { [$(unix::<$n> as *const () as usize),*] } }
    let table = table!(0 1 2 3 4 5 6 7 8 9);
    NAMES.iter().position(|n| *n == name).map(|n| table[n])
}

fn forward(n: usize, c: *mut u8, words: [u64; 7]) -> u64 {
    // SAFETY: the function has so many arguments.
    unsafe { interp::call(toy::find(NAMES[n]).unwrap(), c, &words[..WORDS[n]]).unwrap() }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
unsafe extern "sysv64" fn windows<const N: usize>(c: *mut u8, a: u64, b: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
    let word = forward(N, c, [a, b, d, e, f, g, h]);
    // SAFETY: it says what it changes.
    unsafe {
        std::arch::asm!(
            "mov rcx, -1", "mov rdx, -1", "mov rsi, -1", "mov rdi, -1", "mov r8, -1", "mov r9, -1", "mov r10, -1", "mov r11, -1",
            "pcmpeqd xmm0, xmm0", "pcmpeqd xmm5, xmm5", "pcmpeqd xmm6, xmm6", "pcmpeqd xmm7, xmm7", "pcmpeqd xmm8, xmm8",
            "pcmpeqd xmm9, xmm9", "pcmpeqd xmm10, xmm10", "pcmpeqd xmm11, xmm11", "pcmpeqd xmm12, xmm12", "pcmpeqd xmm13, xmm13",
            "pcmpeqd xmm14, xmm14", "pcmpeqd xmm15, xmm15",
            out("rcx") _, out("rdx") _, out("rsi") _, out("rdi") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _,
            out("xmm0") _, out("xmm5") _, out("xmm6") _, out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _,
            out("xmm11") _, out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
        );
    }
    word
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn unix<const N: usize>(c: *mut u8, a: u64, b: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
    forward(N, c, [a, b, d, e, f, g, h])
}
