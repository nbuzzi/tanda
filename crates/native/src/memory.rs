//! Memory for code: it is written first and can be run afterwards, and never both at the same time.
use std::io::{Error, Result};

/// Code and its constants, ready to run. The memory goes back when this is dropped.
pub struct Code {
    at: *mut u8,
    len: usize,
}

// SAFETY: nobody can write into it any more.
unsafe impl Send for Code {}
// SAFETY: as above.
unsafe impl Sync for Code {}

impl Code {
    /// `constants` begin so many bytes after the code, at a multiple of a page, and can only be read.
    pub fn new(code: &[u8], constants: &[u8], constants_at: usize) -> Result<Code> {
        assert!(code.len() <= constants_at && constants_at.is_multiple_of(PAGE));
        let len = (constants_at + constants.len()).next_multiple_of(PAGE).max(PAGE);
        let memory = Code { at: system::get(len)?, len };
        // SAFETY: it is as long as both together, and nobody else knows it yet.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), memory.at, code.len());
            std::ptr::copy_nonoverlapping(constants.as_ptr(), memory.at.add(constants_at), constants.len());
            system::protect(memory.at, constants_at, true)?;
            system::protect(memory.at.add(constants_at), len - constants_at, false)?;
        }
        Ok(memory)
    }

    /// Pieces that go so far behind the beginning: true is code, false can only be read. No page can be both. What no piece has is zero.
    /// Each of `fix` writes at its first place the address of its second one.
    pub fn pieces<'a>(pieces: impl Iterator<Item = (usize, &'a [u8], bool)> + Clone, fix: &[(usize, usize)]) -> Result<Code> {
        let end = pieces.clone().map(|(at, bytes, _)| at + bytes.len()).max().unwrap_or(0);
        let len = end.next_multiple_of(PAGE).max(PAGE);
        let mut code: Vec<Option<bool>> = vec![None; len / PAGE];
        for (at, bytes, exec) in pieces.clone() {
            for page in &mut code[at / PAGE..(at + bytes.len()).div_ceil(PAGE)] {
                if page.replace(exec).is_some_and(|other| other != exec) {
                    return Err(Error::other("a page would be code and not code"));
                }
            }
        }
        let memory = Code { at: system::get(len)?, len };
        for (at, bytes, _) in pieces {
            // SAFETY: it ends before `len`, and nobody else knows the memory yet.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.at.add(at), bytes.len()) };
        }
        for &(at, to) in fix {
            assert!(at + 8 <= len && to <= len);
            // SAFETY: eight bytes inside of the memory, which can still be written.
            unsafe { memory.at.add(at).cast::<u64>().write_unaligned(memory.at.add(to) as u64) };
        }
        for (page, exec) in code.into_iter().enumerate() {
            // SAFETY: a page of the memory.
            unsafe { system::protect(memory.at.add(page * PAGE), PAGE, exec == Some(true))? };
        }
        Ok(memory)
    }

    /// The address of a place in the code
    pub fn at(&self, offset: usize) -> *const u8 {
        assert!(offset < self.len);
        self.at.wrapping_add(offset)
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        // SAFETY: it came from there, and whoever ran it is done: the result of a run has nothing of it.
        unsafe { system::give_back(self.at, self.len) }
    }
}

/// Of every system on x86-64
const PAGE: usize = 4096;

#[cfg(unix)]
mod system {
    use super::{Error, Result};
    use libc::{MAP_ANONYMOUS, MAP_FAILED, MAP_PRIVATE, PROT_EXEC, PROT_READ, PROT_WRITE};
    use std::ptr::null_mut;

    /// New pages that can be written
    pub fn get(len: usize) -> Result<*mut u8> {
        // SAFETY: it asks for new memory wherever there is some.
        let p = unsafe { libc::mmap(null_mut(), len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) };
        if p == MAP_FAILED {
            return Err(Error::last_os_error());
        }
        Ok(p.cast())
    }

    /// From here on these pages cannot be written, and code can be run.
    pub unsafe fn protect(p: *mut u8, len: usize, code: bool) -> Result<()> {
        if len > 0 && libc::mprotect(p.cast(), len, if code { PROT_READ | PROT_EXEC } else { PROT_READ }) != 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    pub unsafe fn give_back(p: *mut u8, len: usize) {
        libc::munmap(p.cast(), len);
    }
}

#[cfg(windows)]
mod system {
    use super::{Error, Result};
    use std::ptr::null;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, VirtualFree, VirtualProtect, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READONLY, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// New pages that can be written
    pub fn get(len: usize) -> Result<*mut u8> {
        // SAFETY: it asks for new memory wherever there is some.
        let p = unsafe { VirtualAlloc(null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        if p.is_null() {
            return Err(Error::last_os_error());
        }
        Ok(p.cast())
    }

    /// From here on these pages cannot be written, and code can be run.
    pub unsafe fn protect(p: *mut u8, len: usize, code: bool) -> Result<()> {
        let mut before = 0;
        if len > 0 && VirtualProtect(p.cast(), len, if code { PAGE_EXECUTE_READ } else { PAGE_READONLY }, &mut before) == 0 {
            return Err(Error::last_os_error());
        }
        if code {
            FlushInstructionCache(GetCurrentProcess(), p.cast(), len);
        }
        Ok(())
    }

    pub unsafe fn give_back(p: *mut u8, _len: usize) {
        VirtualFree(p.cast(), 0, MEM_RELEASE);
    }
}
