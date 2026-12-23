//! For tests only, of this crate and of the machine code: the example programs in `programs/`, and a runtime that is just large enough for
//! them. The real one is `crates/rt`. Here nothing knows about Tanda, so the backend can be finished before anything is lowered.
use crate::object::{BODY, CAP, COUNT, LEN};
use crate::text::{runs, Run};
use crate::{Module, Place};
use std::alloc::{alloc, dealloc, Layout};

/// Name and text of each example. The lines `; run` in them say what has to come out.
pub const PROGRAMS: &[(&str, &str)] = &[
    ("fib", include_str!("../programs/fib.tir")),
    ("loop", include_str!("../programs/loop.tir")),
    ("rows", include_str!("../programs/rows.tir")),
    ("runtime", include_str!("../programs/runtime.tir")),
    ("numbers", include_str!("../programs/numbers.tir")),
    ("floats", include_str!("../programs/floats.tir")),
    ("control", include_str!("../programs/control.tir")),
    ("calls", include_str!("../programs/calls.tir")),
    ("counts", include_str!("../programs/counts.tir")),
    ("memory", include_str!("../programs/memory.tir")),
    ("pressure", include_str!("../programs/pressure.tir")),
];

/// The first cells are those of `crate::context`.
#[repr(C)]
pub struct Context {
    pub out: u64,
    pub fuel: u64,
    pub room: u64,
    pub place: u64,
    /// Steps that are allowed after those in `fuel`
    pub rest: u64,
    /// Objects that exist
    pub objects: i64,
    /// The code of the last error
    pub code: &'static str,
}

/// So few that every example that counts has to ask for more
const MARK: u64 = 7;
/// Calls inside of each other
pub const DEPTH: u64 = 1000;
/// Items in a list
const ITEMS: u64 = 1000;
const NO_LIMIT: u64 = 1 << 60;

impl Context {
    pub fn new(limit: Option<u64>) -> Context {
        let all = limit.unwrap_or(NO_LIMIT);
        let fuel = all.min(MARK);
        Context { out: 0, fuel, room: DEPTH, place: 0, rest: all - fuel, objects: 0, code: "" }
    }
    pub fn used(&self, limit: Option<u64>) -> u64 {
        limit.unwrap_or(NO_LIMIT) - self.fuel - self.rest
    }
}

type C = *mut Context;

/// The address of a function by its name
pub fn find(name: &str) -> Option<usize> {
    Some(match name {
        "drop" => drop as *const () as usize,
        "new" => new as *const () as usize,
        "list_room" => list_room as *const () as usize,
        "more" => more as *const () as usize,
        "fail_int" => fail_int as *const () as usize,
        "fail_index" => fail_index as *const () as usize,
        "fail_deep" => fail_deep as *const () as usize,
        "digits" => digits as *const () as usize,
        "noise" => noise as *const () as usize,
        "half" => half as *const () as usize,
        _ => return None,
    })
}

unsafe fn error(c: C, code: &'static str) -> u64 {
    // SAFETY: every caller has the context.
    unsafe {
        (*c).code = code;
        (*c).place = 0;
    }
    0
}

fn cell(object: u64, at: i32) -> *mut u64 {
    (object as *mut u8).wrapping_offset(at as isize).cast()
}

/// `(i64) -> (ptr) fails`: an object with one owner and room for so many bytes
unsafe extern "C" fn new(c: C, bytes: u64) -> u64 {
    // SAFETY: 16 bytes in front of the object hold its size.
    unsafe {
        let layout = Layout::from_size_align_unchecked(16 + BODY as usize + bytes as usize, 16);
        let memory = alloc(layout);
        memory.cast::<u64>().write(layout.size() as u64);
        let object = memory as u64 + 16;
        cell(object, COUNT).write(1);
        cell(object, LEN).write(0);
        cell(object, CAP).write(0);
        (*c).objects += 1;
        (*c).out = object;
    }
    0
}

unsafe fn free(c: C, object: u64) {
    // SAFETY: `new` made it.
    unsafe {
        let memory = (object - 16) as *mut u8;
        dealloc(memory, Layout::from_size_align_unchecked(memory.cast::<u64>().read() as usize, 16));
        (*c).objects -= 1;
    }
}

/// `(ptr, i64)`: the last owner is gone. Type 0 has nothing inside, type 1 begins with the address of another object of type 0, or null.
unsafe extern "C" fn drop(c: C, object: u64, ty: u64) -> u64 {
    // SAFETY: only objects come here.
    unsafe {
        if ty == 1 {
            let inside = cell(object, BODY).read();
            if inside != 0 {
                let count = cell(inside, COUNT);
                count.write(count.read() - 1);
                if count.read() == 0 {
                    free(c, inside);
                }
            }
        }
        free(c, object);
    }
    0
}

/// `(ptr, i64, i64) -> (ptr) fails`: takes a list whose items have so many bytes, and gives one with a single owner and room for more items
unsafe extern "C" fn list_room(c: C, list: u64, size: u64, more: u64) -> u64 {
    // SAFETY: only lists come here.
    unsafe {
        let (count, len, cap) = (cell(list, COUNT), cell(list, LEN).read(), cell(list, CAP).read());
        if len + more > ITEMS {
            count.write(count.read() - 1);
            if count.read() == 0 {
                free(c, list);
            }
            error(c, "R009");
            return 1;
        }
        if count.read() == 1 && len + more <= cap {
            (*c).out = list;
            return 0;
        }
        // Never more room than items are allowed, so that only this function has to look at that limit.
        let cap = (len + more).max(cap * 2).min(ITEMS);
        new(c, cap * size);
        let copy = (*c).out;
        cell(copy, LEN).write(len);
        cell(copy, CAP).write(cap);
        std::ptr::copy_nonoverlapping(cell(list, BODY), cell(copy, BODY), (len * size / 8) as usize);
        count.write(count.read() - 1);
        if count.read() == 0 {
            free(c, list);
        }
    }
    0
}

/// `(i64) fails limits`: counts steps when `step` said that there are not enough
unsafe extern "C" fn more(c: C, steps: u64) -> u64 {
    // SAFETY: it is the context.
    unsafe {
        let all = (*c).fuel + (*c).rest;
        let left = all.saturating_sub(steps);
        (*c).fuel = left.min(MARK);
        (*c).rest = left - (*c).fuel;
        if steps > all {
            error(c, "R009");
            return 1;
        }
    }
    0
}

/// `(i64, i64, i64)`: kind of calculation and both numbers
unsafe extern "C" fn fail_int(c: C, _op: u64, _a: u64, _b: u64) -> u64 {
    // SAFETY: it is the context.
    unsafe { error(c, "R001") }
}

/// `(i64, i64)`: position and length
unsafe extern "C" fn fail_index(c: C, _at: u64, _len: u64) -> u64 {
    // SAFETY: it is the context.
    unsafe { error(c, "R002") }
}

/// `()`
unsafe extern "C" fn fail_deep(c: C) -> u64 {
    // SAFETY: it is the context.
    unsafe { error(c, "R009") }
}

/// `(i64, i64, i64, i64, i64, i64, i64) -> (i64) pure`: the arguments as the digits of one number, so that a wrong order is seen
unsafe extern "C" fn digits(_: C, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> u64 {
    [a, b, c, d, e, f, g].iter().fold(0, |sum, x| sum * 10 + x)
}

/// `(i64) -> (i64) limits`: the same number. Leaves something else in every register that a function may change, and takes a step.
unsafe extern "C" fn noise(c: C, x: u64) -> u64 {
    // SAFETY: it only changes registers, and says which.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::asm!(
            "mov rax, -1", "mov rcx, -1", "mov rdx, -1", "mov r8, -1", "mov r9, -1", "mov r10, -1", "mov r11, -1",
            "pcmpeqd xmm0, xmm0", "pcmpeqd xmm1, xmm1", "pcmpeqd xmm2, xmm2", "pcmpeqd xmm3, xmm3", "pcmpeqd xmm4, xmm4",
            "pcmpeqd xmm5, xmm5",
            out("rax") _, out("rcx") _, out("rdx") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _,
            out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _,
        );
    }
    // SAFETY: it is the context.
    unsafe { more(c, 1) };
    x
}

/// `(i64) -> (i64) fails`: half of an even number, R004 for others
unsafe extern "C" fn half(c: C, x: u64) -> u64 {
    // SAFETY: it is the context.
    unsafe {
        if !x.is_multiple_of(2) {
            error(c, "R004");
            return 1;
        }
        (*c).out = (x as i64 / 2) as u64;
    }
    0
}

/// Runs a function with one word for each argument. None when it failed, Err when the program was not run as it should.
pub type Call<'a> = dyn FnMut(&mut Context, u32, &[u64]) -> Result<Option<Vec<u64>>, String> + 'a;

/// Runs every line `; run` of an example, compares, and gives the first difference. `call` runs a function: None when it failed. Besides
/// the results it looks at the error, its place, the steps, the open calls, and whether every object was freed.
pub fn check(module: &Module, text: &str, call: &mut Call) -> Result<(), String> {
    for run in runs(text)? {
        one(module, &run, call).map_err(|msg| format!("@{}{:?}: {msg}", run.func, run.args))?;
    }
    Ok(())
}

fn one(module: &Module, run: &Run, call: &mut Call) -> Result<(), String> {
    let func = module.func(&run.func).ok_or("there is no such function")?;
    if !module.doors.contains(&func) {
        return Err("it is no door".into());
    }
    let mut context = Context::new(run.limit);
    let gives = call(&mut context, func, &run.args)?;
    if gives != run.gives {
        return Err(format!("gave {gives:?} and not {:?}, error {}", run.gives, context.code));
    }
    if run.code.as_ref().is_some_and(|code| code != context.code) {
        return Err(format!("the error is {}", context.code));
    }
    let place = Place::from_cell(context.place);
    if run.place.is_some() && run.place != place {
        return Err(format!("the place is {place:?}"));
    }
    let steps = context.used(run.limit);
    if run.steps.is_some_and(|n| n != steps) {
        return Err(format!("{steps} steps"));
    }
    if context.room != DEPTH {
        return Err(format!("room for {} calls is left", context.room));
    }
    if context.objects != 0 {
        return Err(format!("{} objects were not freed", context.objects));
    }
    Ok(())
}
