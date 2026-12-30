//! Finished code in memory that can be run: first it is written, and then it can be run and not written any more.
#![allow(dead_code)]
pub mod count;
pub mod dense;
use std::ptr;
use tanda_ir::fake::{self, Fake};
use tanda_ir::interp::Run;
use tanda_ir::*;
use tanda_x64::enc::*;
use tanda_x64::{Image, PAGE};

/// Pages with code, and after them pages that can only be read
struct Pages {
    at: *mut u8,
    size: usize,
}

// Nobody writes there any more.
unsafe impl Send for Pages {}
unsafe impl Sync for Pages {}

impl Pages {
    fn new(code: &[u8], begin: usize, constants: &[u8]) -> Pages {
        let size = (begin + constants.len()).next_multiple_of(PAGE as usize);
        unsafe {
            let at = system::get(size);
            ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
            ptr::copy_nonoverlapping(constants.as_ptr(), at.add(begin), constants.len());
            system::protect(at, begin, true);
            if size > begin {
                system::protect(at.add(begin), size - begin, false);
            }
            Pages { at, size }
        }
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        unsafe { system::give_back(self.at, self.size) };
    }
}

pub struct Loaded {
    pages: Pages,
    pub image: Image,
}

impl Loaded {
    pub fn new(image: Image) -> Loaded {
        let pages = Pages::new(&image.code, image.constants_at as usize, &image.constants);
        Loaded { pages, image }
    }

    /// Where the code begins
    pub fn code(&self) -> *const u8 {
        self.pages.at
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
        let code: unsafe extern "sysv64" fn(*mut u8) -> u64 = std::mem::transmute(self.pages.at.add(self.image.exports[export] as usize));
        let status = code(context);
        let results = module.funcs[module.exports[export] as usize].results.len();
        [status].into_iter().chain((0..results - 1).map(|i| area.add(i).read())).collect()
    }
}

/// The functions of `ir::fake` for compiled code, each behind a few instructions that take everything that a caller may not count on:
/// a stack that does not lie right stops the process, and every register that a call may lose is lost, and so is `area`.
pub struct Strict {
    pages: Pages,
    pub table: Vec<u64>,
}

const LOST: u64 = 0xdead_dead_dead_dead;

pub fn strict() -> &'static Strict {
    static ALL: std::sync::OnceLock<Strict> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut a = Asm::default();
        let mut places = Vec::new();
        for (function, about) in fake::table().iter().zip(abi::TABLE) {
            a.align(16);
            places.push(a.at());
            let right = a.label();
            a.lea(RAX, Rm::At(RSP, 8));
            a.test4_imm(Rm::Reg(RAX), 15);
            a.jcc(E, right);
            a.trap();
            a.here(right);
            a.push(RDI);
            a.imm(RAX, *function as usize as i64);
            a.call_to(Rm::Reg(RAX));
            a.pop(RDI);
            a.imm(R10, LOST as i64);
            if !about.more_results {
                for i in 0..abi::LEAST_AREA as i32 {
                    a.store(Rm::At(RDI, abi::AREA + 8 * i), R10);
                }
            }
            for r in [RAX, RDX].into_iter().skip(about.results.len()).chain([RCX, RSI, RDI, R8, R9, R11]) {
                a.mov(r, Rm::Reg(R10));
            }
            for x in 0..16 {
                a.bits_in(x, R10);
            }
            a.ret();
        }
        a.fill(&[], 0);
        let pages = Pages::new(&a.code, a.code.len().next_multiple_of(PAGE as usize), &[]);
        let table = places.iter().map(|p| pages.at as u64 + u64::from(*p)).collect();
        Strict { pages, table }
    })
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
    compare_with(module, func, args, |context| unsafe { loaded.call(module, context, func, args) })
}

/// The same for code from anywhere: `code` calls it with this context, and gives its results, the status first.
pub fn compare_with(module: &Module, func: usize, args: &[u64], code: impl FnOnce(*mut u8) -> Vec<u64>) -> Result<bool, String> {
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
    *fake.word(abi::FUNCTIONS) = strict().table.as_ptr() as u64;
    let results = code(fake.context());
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

/// The five bodies of `bench/speed/tanda/nbody.tanda`, as the items of a list
pub fn bodies() -> Vec<u8> {
    const SUN: f64 = 4.0 * std::f64::consts::PI * std::f64::consts::PI;
    const DAYS: f64 = 365.24;
    #[rustfmt::skip]
    let all: [[f64; 7]; 5] = [
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        [4.841_431_442_464_721, -1.160_320_044_027_428_4, -0.103_622_044_471_123_11,
         0.001_660_076_642_744_037, 0.007_699_011_184_197_404, -0.000_069_046_001_697_206_3, 0.000_954_791_938_424_326_6],
        [8.343_366_718_244_58, 4.124_798_564_124_305, -0.403_523_417_114_321,
         -0.002_767_425_107_268_624, 0.004_998_528_012_349_172, 0.000_023_041_729_757_376_393, 0.000_285_885_980_666_130_8],
        [12.894_369_562_139_131, -15.111_151_401_698_631, -0.223_307_578_892_655_73,
         0.002_964_601_375_647_616, 0.002_378_471_739_594_809_5, -0.000_029_658_956_854_023_756, 0.000_043_662_440_433_515_63],
        [15.379_697_114_850_917, -25.919_314_609_987_964, 0.179_258_772_950_371_18,
         0.002_680_677_724_903_893_2, 0.001_628_241_700_382_423, -0.000_095_159_225_451_971_59, 0.000_051_513_890_204_661_145],
    ];
    all.iter()
        .flat_map(|b| {
            (0..7).map(|i| {
                b[i] * if i < 3 {
                    1.0
                } else if i < 6 {
                    DAYS
                } else {
                    SUN
                }
            })
        })
        .flat_map(|x| x.to_le_bytes())
        .collect()
}
