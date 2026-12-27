//! A small runtime for tests of the interpreter and of code generators: blocks, lists, limits and the errors of numbers. It counts blocks,
//! keeps freed ones without using them again, and says with a panic when a promise is broken. The real one is crates/rt.
//!
//! Beside it, programs in the text form that everybody can run, with what they give.
use crate::abi::{self, Function, Pair, TABLE};
use crate::*;
use std::alloc::{alloc_zeroed, dealloc, Layout as Room};

/// What everything gets that is freed. It is no address, no bool and no usual number.
const FREED: u8 = 0xd5;

pub struct Fake {
    context: Box<[u64]>,
    state: Box<State>,
}

/// What the functions of the table work with. The context has its address.
#[derive(Default)]
struct State {
    layouts: Vec<Layout>,
    kinds: Vec<BlockKind>,
    /// Each block that was ever made: where, its size, and whether it is freed
    blocks: Vec<(u64, usize, bool)>,
    places: std::collections::HashMap<u64, usize>,
    /// What `print` got: the type, then the components
    printed: Vec<Vec<u64>>,
    /// The function that made the last error, and its arguments
    error: Option<(&'static str, Vec<u64>)>,
}

impl Fake {
    /// The limits are `steps` for one run and 1000 calls inside of each other.
    pub fn new(module: &Module, steps: i64) -> Fake {
        let mut state = Box::new(State::default());
        state.layouts = module.layouts.clone();
        state.kinds = module.blocks.clone();
        let mut context = vec![0u64; abi::AREA as usize / 8 + module.area()].into_boxed_slice();
        context[abi::LEFT as usize / 8] = steps as u64;
        context[abi::DEPTH as usize / 8] = 1000;
        context[abi::RUNTIME as usize / 8] = std::ptr::from_mut(&mut *state) as u64;
        context[abi::FUNCTIONS as usize / 8] = table().as_ptr() as u64;
        Fake { context, state }
    }

    /// The one that compiled code and the interpreter get. It is good as long as this lives.
    pub fn context(&mut self) -> *mut u8 {
        self.context.as_mut_ptr().cast()
    }
    /// A word of the context, by its place in bytes
    pub fn word(&mut self, at: i32) -> &mut u64 {
        &mut self.context[at as usize / 8]
    }
    /// What is left of the steps. Below 0 when they were not enough.
    pub fn left(&self) -> i64 {
        self.context[abi::LEFT as usize / 8] as i64
    }
    /// How many blocks were made and not freed
    pub fn live(&self) -> usize {
        self.state.blocks.iter().filter(|b| !b.2).count()
    }
    /// How many blocks were made
    pub fn made(&self) -> usize {
        self.state.blocks.len()
    }
    pub fn printed(&self) -> &[Vec<u64>] {
        &self.state.printed
    }
    pub fn error(&self) -> Option<&(&'static str, Vec<u64>)> {
        self.state.error.as_ref()
    }
    /// A new list with one reference, for an argument. `items` are the bytes of its items.
    pub fn list(&mut self, block: u32, items: &[u8]) -> u64 {
        let size = self.state.item(block) as usize;
        let count = items.len() / size.max(1);
        let list = self.state.list(block, count);
        unsafe {
            std::ptr::copy_nonoverlapping(items.as_ptr(), (list + ITEMS as u64) as *mut u8, items.len());
            word(list, LEN).write(count as u64);
        }
        list
    }
}

/// The table for `Run::new`, and for the context of compiled code
pub fn table() -> &'static [Function] {
    static ALL: std::sync::OnceLock<Vec<Function>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| TABLE.iter().map(|r| function(r.name)).collect())
}

fn function(name: &str) -> Function {
    match name {
        "free" => free,
        "block_new" => block_new,
        "block_own" | "list_own" => own,
        "look" => look,
        "too_deep" => too_deep,
        "fail_int" => fail_int,
        "fail_none" => fail_none,
        "fail_index" => fail_index,
        "list_new" => list_new,
        "list_room" => list_room,
        "list_range" => list_range,
        "text_equal" => text_equal,
        "print" => print,
        "float_rem" => float_rem,
        _ => missing,
    }
}

impl State {
    fn new_block(&mut self, block: u32, size: usize) -> u64 {
        let room = Room::from_size_align(size, 16).unwrap_or_else(|_| panic!("a block of {size} bytes"));
        let at = unsafe { alloc_zeroed(room) } as u64;
        assert!(at != 0, "no memory");
        self.places.insert(at, self.blocks.len());
        self.blocks.push((at, size, false));
        unsafe {
            word(at, 0).write(1);
            word(at, 8).write(block as u64);
        }
        at
    }
    fn kind(&self, block: u32) -> BlockKind {
        *self.kinds.get(block as usize).unwrap_or_else(|| panic!("there is no k{block}"))
    }
    fn item(&self, block: u32) -> u32 {
        match self.kind(block) {
            BlockKind::List(l) => self.layouts[l as usize].size,
            other => panic!("k{block} is no list but {other:?}"),
        }
    }
    fn list(&mut self, block: u32, room: usize) -> u64 {
        let size = self.item(block) as usize;
        let list = self.new_block(block, ITEMS as usize + room * size);
        unsafe { word(list, ROOM).write(room as u64) };
        list
    }
    /// Where the pointers inside of a block stand
    unsafe fn inside(&self, at: u64) -> Vec<u64> {
        let (layout, first, count) = match self.kind(block_of(at)) {
            BlockKind::Text | BlockKind::Value | BlockKind::Map(..) => return vec![],
            BlockKind::Box(l) => (l, HEAD, 1),
            BlockKind::Func(l) => (l, CAPTURED, 1),
            BlockKind::List(l) => (l, ITEMS, word(at, LEN).read()),
        };
        let layout = &self.layouts[layout as usize];
        let parts: Vec<u32> = layout.parts.iter().filter(|p| p.mem == Mem::Ptr).map(|p| p.at).collect();
        (0..count).flat_map(|i| parts.iter().map(move |p| at + first as u64 + i * layout.size as u64 + *p as u64)).collect()
    }
    /// The same block when nobody else has it, or a copy
    unsafe fn own(&mut self, at: u64) -> u64 {
        let count = (at as *mut i64).read();
        assert!(count != 0, "the block {at:#x} is freed already");
        if count == 1 {
            return at;
        }
        let block = block_of(at);
        let new = match self.kind(block) {
            BlockKind::List(_) => self.list(block, word(at, LEN).read() as usize),
            BlockKind::Box(l) => self.new_block(block, (HEAD + self.layouts[l as usize].size) as usize),
            other => panic!("{other:?} is never changed in place"),
        };
        let from = if let BlockKind::List(_) = self.kind(block) { LEN } else { HEAD };
        let size = self.blocks[self.blocks.len() - 1].1 - from as usize;
        let room = word(new, ROOM).read();
        std::ptr::copy_nonoverlapping((at + from as u64) as *const u8, (new + from as u64) as *mut u8, size);
        if let BlockKind::List(_) = self.kind(block) {
            word(new, ROOM).write(room);
        }
        for p in self.inside(new) {
            let inner = (p as *const u64).read();
            if inner != 0 && (inner as *const i64).read() > 0 {
                *(inner as *mut i64) += 1;
            }
        }
        if count > 0 {
            (at as *mut i64).write(count - 1);
        }
        new
    }
    unsafe fn free(&mut self, at: u64) {
        let mut open = vec![at];
        while let Some(at) = open.pop() {
            let place = *self.places.get(&at).unwrap_or_else(|| panic!("{at:#x} is no block"));
            assert!(!self.blocks[place].2, "the block {at:#x} is freed already");
            assert!((at as *const u64).read() == 0, "the block {at:#x} still has references");
            for p in self.inside(at) {
                let inner = (p as *const u64).read();
                if inner == 0 || (inner as *const i64).read() < 0 {
                    continue;
                }
                let count = (inner as *const i64).read();
                assert!(count > 0, "the block {inner:#x} inside of another one is freed already");
                (inner as *mut i64).write(count - 1);
                if count == 1 {
                    open.push(inner);
                }
            }
            // The count stays 0, which shows who uses it again.
            std::ptr::write_bytes((at + 8) as *mut u8, FREED, self.blocks[place].1 - 8);
            self.blocks[place].2 = true;
        }
    }
    fn fail(&mut self, name: &'static str, args: Vec<u64>) -> Pair {
        self.error = Some((name, args));
        Pair { a: 1, b: 0 }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        for (at, size, _) in &self.blocks {
            if let Ok(room) = Room::from_size_align(*size, 16) {
                unsafe { dealloc(*at as *mut u8, room) };
            }
        }
    }
}

unsafe fn word(at: u64, more: u32) -> *mut u64 {
    (at + more as u64) as *mut u64
}
unsafe fn block_of(at: u64) -> u32 {
    ((at + 8) as *const u32).read()
}
unsafe fn state<'a>(context: *mut u8) -> &'a mut State {
    &mut *context.add(abi::RUNTIME as usize).cast::<*mut State>().read()
}
fn one(a: u64) -> Pair {
    Pair { a, b: 0 }
}

unsafe extern "sysv64-unwind" fn missing(_: *mut u8, _: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    panic!("the small runtime has not got this function")
}
unsafe extern "sysv64-unwind" fn free(c: *mut u8, p: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    state(c).free(p);
    one(0)
}
unsafe extern "sysv64-unwind" fn block_new(c: *mut u8, block: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    let state = state(c);
    let size = match state.kind(block as u32) {
        BlockKind::Box(l) => HEAD + state.layouts[l as usize].size,
        BlockKind::Func(l) => CAPTURED + state.layouts[l as usize].size,
        other => panic!("k{block} is neither a box nor a function but {other:?}"),
    };
    one(state.new_block(block as u32, size as usize))
}
unsafe extern "sysv64-unwind" fn own(c: *mut u8, p: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    one(state(c).own(p))
}
unsafe extern "sysv64-unwind" fn look(c: *mut u8, n: u64, site: u64, _: u64, _: u64, _: u64) -> Pair {
    let left = c.add(abi::LEFT as usize).cast::<i64>().read();
    assert!(left < 0, "`look` is called, and {left} steps are left");
    state(c).fail("look", vec![n, site])
}
unsafe extern "sysv64-unwind" fn too_deep(c: *mut u8, site: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    state(c).fail("too_deep", vec![site])
}
unsafe extern "sysv64-unwind" fn fail_int(c: *mut u8, op: u64, a: u64, b: u64, site: u64, _: u64) -> Pair {
    state(c).fail("fail_int", vec![op, a, b, site])
}
unsafe extern "sysv64-unwind" fn fail_none(c: *mut u8, site: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    state(c).fail("fail_none", vec![site])
}
unsafe extern "sysv64-unwind" fn fail_index(c: *mut u8, at: u64, len: u64, site: u64, _: u64, _: u64) -> Pair {
    state(c).fail("fail_index", vec![at, len, site])
}
unsafe extern "sysv64-unwind" fn list_new(c: *mut u8, block: u64, room: u64, _: u64, _: u64, _: u64) -> Pair {
    one(state(c).list(block as u32, room as usize))
}
unsafe extern "sysv64-unwind" fn list_room(c: *mut u8, list: u64, more: u64, _: u64, _: u64, _: u64) -> Pair {
    let state = state(c);
    let list = state.own(list);
    let (len, room) = (word(list, LEN).read(), word(list, ROOM).read());
    if len + more <= room {
        return Pair { a: 0, b: list };
    }
    // The new one takes the references of the old one, which goes without them.
    let block = block_of(list);
    let new = state.list(block, (len + more).max(2 * room) as usize);
    let size = len * state.item(block) as u64;
    std::ptr::copy_nonoverlapping((list + ITEMS as u64) as *const u8, (new + ITEMS as u64) as *mut u8, size as usize);
    word(new, LEN).write(len);
    word(list, LEN).write(0);
    word(list, 0).write(0);
    state.free(list);
    Pair { a: 0, b: new }
}
unsafe extern "sysv64-unwind" fn list_range(c: *mut u8, block: u64, from: u64, to: u64, _: u64, _: u64) -> Pair {
    let count = (to as i64).saturating_sub(from as i64).max(0);
    let list = state(c).list(block as u32, count as usize);
    word(list, LEN).write(count as u64);
    (0..count as u64).for_each(|i| word(list, ITEMS).add(i as usize).write(from + i));
    Pair { a: 0, b: list }
}
unsafe extern "sysv64-unwind" fn text_equal(_: *mut u8, a: u64, b: u64, _: u64, _: u64, _: u64) -> Pair {
    let bytes = |at: u64| std::slice::from_raw_parts((at + ITEMS as u64) as *const u8, word(at, LEN).read() as usize);
    one((bytes(a) == bytes(b)) as u64)
}
unsafe extern "sysv64-unwind" fn print(c: *mut u8, ty: u64, _: u64, _: u64, _: u64, _: u64) -> Pair {
    // Only whoever made the module knows how many components a type has. Here it is the type itself.
    let area = c.add(abi::AREA as usize).cast::<u64>();
    let line = [ty].into_iter().chain((0..ty as usize).map(|i| area.add(i).read())).collect();
    state(c).printed.push(line);
    one(0)
}
unsafe extern "sysv64-unwind" fn float_rem(_: *mut u8, a: u64, b: u64, _: u64, _: u64, _: u64) -> Pair {
    one((f64::from_bits(a) % f64::from_bits(b)).to_bits())
}

// Programs in the text form

/// Name and text. Each has lines that `cases` reads.
pub const PROGRAMS: &[(&str, &str)] = &[
    ("fib", include_str!("../tests/fib.ir")),
    ("loop", include_str!("../tests/loop.ir")),
    ("floats", include_str!("../tests/floats.ir")),
    ("list", include_str!("../tests/list.ir")),
    ("switch", include_str!("../tests/switch.ir")),
    ("many", include_str!("../tests/many.ir")),
    ("closure", include_str!("../tests/closure.ir")),
];

/// A call of a program, and what has to come out. After it no block may be left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub func: u32,
    pub args: Vec<u64>,
    pub results: Vec<u64>,
    /// How many steps it takes
    pub steps: i64,
}

/// The lines of a program such as `;= f0(5, 1.5, 0xff) -> (0, -8) steps 15`. A number with a point is a Float.
pub fn cases(text: &str) -> Result<Vec<Case>, String> {
    let mut all = vec![];
    for (i, line) in text.lines().enumerate() {
        let Some(line) = line.strip_prefix(";= ") else { continue };
        all.push(case(line).ok_or_else(|| format!("line {}: a case is written as `;= f0(5) -> (0, 8) steps 15`", i + 1))?);
    }
    Ok(all)
}

fn case(line: &str) -> Option<Case> {
    let words = |text: &str| -> Option<Vec<u64>> { text.split(',').map(str::trim).filter(|w| !w.is_empty()).map(number).collect() };
    let (func, rest) = line.strip_prefix('f')?.split_once('(')?;
    let (args, rest) = rest.split_once(") -> (")?;
    let (results, steps) = rest.split_once(") steps ")?;
    Some(Case { func: func.parse().ok()?, args: words(args)?, results: words(results)?, steps: steps.trim().parse().ok()? })
}

fn number(word: &str) -> Option<u64> {
    if let Some(hex) = word.strip_prefix("0x") {
        return u64::from_str_radix(hex, 16).ok();
    }
    if word.contains('.') || word.ends_with("inf") {
        return word.parse::<f64>().ok().map(f64::to_bits);
    }
    word.parse::<i64>().ok().map(|n| n as u64)
}
