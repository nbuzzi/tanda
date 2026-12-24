//! Finished code in memory that can be run: first it is written, and then it can be run and not written any more.
#![allow(dead_code)]
pub mod random;
use std::ptr;
use tanda_ir::fake::{self, Fake};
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

/// What a run did that can be seen
#[derive(Debug, PartialEq)]
pub struct Seen {
    results: Vec<String>,
    error: Option<(&'static str, Vec<u64>)>,
    printed: Vec<Vec<u64>>,
    left: i64,
    depth: u64,
    /// Blocks that were made, and those that are left after the results were released
    made: usize,
    live: usize,
}

/// Runs a function of the module in the interpreter and as machine code. `Err` has the difference. `Ok(false)`: it takes too long.
pub fn compare(module: &Module, loaded: &Loaded, func: usize, args: &[u64]) -> Result<bool, String> {
    const STEPS: i64 = 20_000;
    let kinds = &module.funcs[func].results;
    let mut run = Run::new(module, fake::table())?;
    run.most = 20_000;
    let mut fake = Fake::new(module, STEPS);
    let results = match unsafe { run.call(fake.context(), func as u32, args) } {
        Ok(results) => results,
        Err(text) if text.contains("operations") => return Ok(false),
        Err(text) => return Err(format!("the module is wrong: {text}")),
    };
    let want = seen(&mut fake, kinds, &results);
    let mut fake = Fake::new(module, STEPS);
    let results = unsafe { loaded.call(module, fake.context(), func, args) };
    let got = seen(&mut fake, kinds, &results);
    if want == got {
        return Ok(true);
    }
    Err(format!("f{func} with {args:x?}\nwant {want:x?}\n got {got:x?}"))
}

fn seen(fake: &mut Fake, kinds: &[Kind], results: &[u64]) -> Seen {
    let shown = results.iter().zip(kinds).map(|(x, k)| if *k == Kind::Ptr { unsafe { contents(*x) } } else { format!("{x:x}") }).collect();
    let made = fake.made();
    // Every reference that was given goes back, and then nothing may be left.
    for (x, _) in results.iter().zip(kinds).filter(|(x, k)| **k == Kind::Ptr && **x != 0) {
        unsafe {
            let count = *x as *mut i64;
            if *count > 0 {
                *count -= 1;
                if *count == 0 {
                    fake::table()[abi::find("free").unwrap() as usize](fake.context(), *x, 0, 0, 0, 0);
                }
            }
        }
    }
    let (left, depth) = (fake.left(), *fake.word(abi::DEPTH));
    Seen { results: shown, error: fake.error().cloned(), printed: fake.printed().to_vec(), left, depth, made, live: fake.live() }
}

/// A block of a random module: a text, or a list with 4 items
unsafe fn contents(at: u64) -> String {
    if at == 0 {
        return "null".into();
    }
    let word = |i: usize| (at as *const u64).add(i).read();
    let count = word(0) as i64;
    let block = word(1) as u32;
    let len = word(2) as usize;
    let size = [1, 8, 0, 40][block as usize];
    let bytes = std::slice::from_raw_parts((at + ITEMS as u64) as *const u8, len * size);
    format!("k{block} count {} len {len}: {bytes:x?}", if count < 0 { -1 } else { count })
}
