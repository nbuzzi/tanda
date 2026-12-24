//! Finished code in memory that can be run: first it is written, and then it can be run and not written any more.
#![allow(dead_code)]
use std::ptr;
use tanda_ir::fake::Fake;
use tanda_ir::interp::Run;
use tanda_ir::*;
use tanda_x64::{Image, PAGE};

pub struct Loaded {
    pub at: *mut u8,
    size: usize,
    pub image: Image,
}

impl Loaded {
    pub fn new(image: Image) -> Loaded {
        let begin = image.constants_at as usize;
        let size = (begin + image.constants.len()).next_multiple_of(PAGE as usize);
        unsafe {
            let at = system::get(size);
            ptr::copy_nonoverlapping(image.code.as_ptr(), at, image.code.len());
            ptr::copy_nonoverlapping(image.constants.as_ptr(), at.add(begin), image.constants.len());
            system::protect(at, begin, true);
            system::protect(at.add(begin), size - begin, false);
            Loaded { at, size, image }
        }
    }

    /// Calls what stands at `exports[export]` and gives its results, the status first.
    ///
    /// # Safety
    /// As for `Run::call`
    pub unsafe fn call(&self, module: &Module, context: *mut u8, export: usize, args: &[u64]) -> Vec<u64> {
        let area = context.add(abi::AREA as usize).cast::<u64>();
        for (i, a) in args.iter().enumerate() {
            area.add(i).write(*a);
        }
        let code: unsafe extern "sysv64" fn(*mut u8) -> u64 = std::mem::transmute(self.at.add(self.image.exports[export] as usize));
        let status = code(context);
        let results = module.funcs[module.exports[export] as usize].results.len();
        [status].into_iter().chain((0..results - 1).map(|i| area.add(i).read())).collect()
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        unsafe { system::give_back(self.at, self.size) };
    }
}

#[cfg(unix)]
mod system {
    pub unsafe fn get(size: usize) -> *mut u8 {
        let at = libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
        assert_ne!(at, libc::MAP_FAILED);
        at.cast()
    }
    pub unsafe fn protect(at: *mut u8, size: usize, run: bool) {
        assert_eq!(libc::mprotect(at.cast(), size, if run { libc::PROT_READ | libc::PROT_EXEC } else { libc::PROT_READ }), 0);
    }
    pub unsafe fn give_back(at: *mut u8, size: usize) {
        libc::munmap(at.cast(), size);
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::System::Memory::*;

    pub unsafe fn get(size: usize) -> *mut u8 {
        let at = VirtualAlloc(std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        assert!(!at.is_null());
        at.cast()
    }
    pub unsafe fn protect(at: *mut u8, size: usize, run: bool) {
        let mut before = 0;
        assert_ne!(VirtualProtect(at.cast(), size, if run { PAGE_EXECUTE_READ } else { PAGE_READONLY }, &mut before), 0);
    }
    pub unsafe fn give_back(at: *mut u8, _: usize) {
        VirtualFree(at.cast(), 0, MEM_RELEASE);
    }
}

/// So that each function can be called from here
pub fn export_all(module: &mut Module) {
    module.exports = (0..module.funcs.len() as u32).collect();
}
