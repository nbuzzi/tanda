//! Machine code in memory, ready to run. The memory is first written, and then either run or written: never both at the same time.
//!
//! On Windows the system also gets the table of functions of the object. A panic never goes through generated code, because every function
//! of the runtime is `extern "C"`, which ends the process instead. The table is there for everybody else who walks over the stack: a
//! debugger, a profiler, and the list of calls that a panic or a crash inside of the runtime prints.
//!
//! The functions of the system are declared here, so that no other crate is needed.
use crate::{Object, To, PAGE};

/// The image of an object. Its memory is given back when this is dropped, so nobody may run in it then.
#[derive(Debug)]
pub struct Loaded {
    memory: *mut u8,
    size: usize,
    doors: Vec<u32>,
    unwind: usize,
}

// SAFETY: the code never changes, and the program in it takes care of its data: docs/ir.md allows several threads at once.
unsafe impl Send for Loaded {}
// SAFETY: as above.
unsafe impl Sync for Loaded {}

/// What a door is: the context, one word for each argument, room for one word for each result. It gives 1 when the function failed.
pub type Door = unsafe extern "C" fn(*mut u8, *const u64, *mut u64) -> u64;

/// Puts an object into memory. `runtime` has the address of each function of `Module::runtime`, in that order.
pub fn load(object: &Object, runtime: &[usize]) -> Result<Loaded, String> {
    let data_at = object.data_at();
    let size = (data_at + object.data.len()).next_multiple_of(PAGE).max(PAGE);
    let code_size = data_at;
    // SAFETY: new memory of this size, which nobody else knows.
    let memory = unsafe { system::reserve(size) }?;
    let mut loaded = Loaded { memory, size, doors: object.doors.clone(), unwind: 0 };
    let base = memory as u64;
    let mut data = object.data.clone();
    for fix in &object.fixes {
        let address = match fix.to {
            To::Code(at) => base + at as u64,
            To::Data(at) => base + data_at as u64 + at as u64,
            To::Runtime(f) => *runtime.get(f as usize).ok_or("a function of the runtime has no address")? as u64,
        };
        let cell = data.get_mut(fix.at as usize..fix.at as usize + 8).ok_or("an address outside of the data")?;
        cell.copy_from_slice(&address.to_le_bytes());
    }
    // SAFETY: both parts are inside of the memory, which can be written until `protect`.
    unsafe {
        std::ptr::copy_nonoverlapping(object.code.as_ptr(), memory, object.code.len());
        std::ptr::copy_nonoverlapping(data.as_ptr(), memory.add(data_at), data.len());
        if code_size > 0 {
            system::protect(memory, code_size)?;
        }
        if object.unwind.1 > 0 {
            loaded.unwind = system::register(memory, object.unwind)?;
        }
    }
    Ok(loaded)
}

impl Loaded {
    /// The n-th function of `Module::doors`
    pub fn door(&self, n: usize) -> Door {
        // SAFETY: `compile` made this function with exactly this signature.
        unsafe { std::mem::transmute::<*mut u8, Door>(self.memory.add(self.doors[n] as usize)) }
    }

    /// Where the image begins. The code is at its beginning.
    pub fn base(&self) -> usize {
        self.memory as usize
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // SAFETY: `load` made both, and this is the last one who knows them.
        unsafe {
            system::forget(self.unwind);
            system::release(self.memory, self.size);
        }
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualProtect(at: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
        fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
        fn FlushInstructionCache(process: *mut c_void, at: *const c_void, size: usize) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn RtlAddFunctionTable(table: *const c_void, count: u32, base: u64) -> u8;
        fn RtlDeleteFunctionTable(table: *const c_void) -> u8;
    }
    const COMMIT_AND_RESERVE: u32 = 0x3000;
    const RELEASE: u32 = 0x8000;
    const READ_WRITE: u32 = 0x04;
    const EXECUTE_READ: u32 = 0x20;

    fn error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    pub unsafe fn reserve(size: usize) -> Result<*mut u8, String> {
        // SAFETY: the system chooses the address.
        let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), size, COMMIT_AND_RESERVE, READ_WRITE) };
        if memory.is_null() {
            return Err(error("no memory for the code"));
        }
        Ok(memory.cast())
    }

    pub unsafe fn protect(at: *mut u8, size: usize) -> Result<(), String> {
        let mut old = 0;
        // SAFETY: the caller owns this memory.
        unsafe {
            if VirtualProtect(at.cast(), size, EXECUTE_READ, &mut old) == 0 {
                return Err(error("the code cannot be run"));
            }
            FlushInstructionCache(GetCurrentProcess(), at.cast(), size);
        }
        Ok(())
    }

    pub unsafe fn register(base: *mut u8, (at, count): (u32, u32)) -> Result<usize, String> {
        // SAFETY: the table is in the code and stays there until `forget`.
        unsafe {
            let table = base.add(at as usize);
            if RtlAddFunctionTable(table.cast(), count, base as u64) == 0 {
                return Err("Windows did not take the table of functions".into());
            }
            Ok(table as usize)
        }
    }

    pub unsafe fn forget(table: usize) {
        if table != 0 {
            // SAFETY: `register` gave it.
            unsafe { RtlDeleteFunctionTable(table as *const c_void) };
        }
    }

    pub unsafe fn release(at: *mut u8, _size: usize) {
        // SAFETY: `reserve` gave it.
        unsafe { VirtualFree(at.cast(), 0, RELEASE) };
    }
}

#[cfg(unix)]
mod system {
    use std::ffi::c_void;

    extern "C" {
        fn mmap(at: *mut c_void, size: usize, protect: i32, flags: i32, file: i32, from: i64) -> *mut c_void;
        fn mprotect(at: *mut c_void, size: usize, protect: i32) -> i32;
        fn munmap(at: *mut c_void, size: usize) -> i32;
    }
    const READ: i32 = 1;
    const WRITE: i32 = 2;
    const EXECUTE: i32 = 4;
    const PRIVATE: i32 = 2;
    const ANONYMOUS: i32 = if cfg!(any(target_os = "linux", target_os = "android")) { 0x20 } else { 0x1000 };

    fn error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    pub unsafe fn reserve(size: usize) -> Result<*mut u8, String> {
        // SAFETY: the system chooses the address.
        let memory = unsafe { mmap(std::ptr::null_mut(), size, READ | WRITE, PRIVATE | ANONYMOUS, -1, 0) };
        if memory as isize == -1 {
            return Err(error("no memory for the code"));
        }
        Ok(memory.cast())
    }

    pub unsafe fn protect(at: *mut u8, size: usize) -> Result<(), String> {
        // SAFETY: the caller owns this memory.
        if unsafe { mprotect(at.cast(), size, READ | EXECUTE) } != 0 {
            return Err(error("the code cannot be run"));
        }
        // x86-64 sees new code by itself.
        Ok(())
    }

    pub unsafe fn register(_base: *mut u8, _table: (u32, u32)) -> Result<usize, String> {
        Err("only Windows has such a table".into())
    }

    pub unsafe fn forget(_table: usize) {}

    pub unsafe fn release(at: *mut u8, size: usize) {
        // SAFETY: `reserve` gave it.
        unsafe { munmap(at.cast(), size) };
    }
}
