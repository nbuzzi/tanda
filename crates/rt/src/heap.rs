//! Blocks: how they begin, how they are counted, copied and freed. docs/decisions/001-layout.md has the rules.
//!
//! An address of a block is a `*mut u8`, null or valid for as long as somebody has a reference to it. Everything here is unsafe for this one
//! reason: who calls it promises that an address is what the table of the program says, and that it has the references that it gives away.
use crate::map::MAP;
use crate::memory::{Checks, Memory};
use crate::value::{error, Fault};
use std::cell::Cell;
use std::ptr::{addr_of_mut, copy_nonoverlapping, null_mut, write_bytes};
use tanda_core::Value;
use tanda_ir::{BlockKind, Mem, Module, PartAt, ASCII, CAPTURED, HEAD, ITEMS, LEN, ROOM};

/// Of blocks that are never changed and never freed
const FOREVER: i64 = i64::MIN / 2;

pub struct Shape {
    pub size: usize,
    pub parts: Vec<PartAt>,
    /// Where its pointers are
    pub ptrs: Vec<usize>,
}

pub struct Heap {
    pub memory: Memory,
    pub blocks: Vec<BlockKind>,
    pub shapes: Vec<Shape>,
    /// The position of `Text` in `blocks`
    text: u32,
    /// And that of `Value`, when there is one
    value: Option<u32>,
    /// Blocks whose count is 0 and whose contents have to be released: one refers to the next one, in the place of its count
    waiting: Cell<*mut u8>,
    freeing: Cell<bool>,
    /// The empty text, and the texts of one character below 128. They are there once for the whole run.
    small: Vec<[u64; SMALL]>,
    /// Its hash is the one of all maps of this run. It starts at random.
    pub seed: tanda_core::value::Map<()>,
    /// The position of the entry that was found last, in any map. A guess and nothing more.
    pub(crate) last: Cell<usize>,
    /// The most items that a list may have. It never gets more room, because compiled code adds items for as long as there is some.
    most: usize,
}

const SMALL: usize = ITEMS as usize / 8 + 1;

pub fn no_memory() -> Fault {
    error("R009", "there is no more memory")
}

/// # Safety
/// There is a value of this type.
pub unsafe fn read<T: Copy>(p: *const u8, at: u32) -> T {
    p.add(at as usize).cast::<T>().read()
}

/// # Safety
/// There is room for a value of this type.
pub unsafe fn write<T>(p: *mut u8, at: u32, value: T) {
    p.add(at as usize).cast::<T>().write(value)
}

/// One component as a word
///
/// # Safety
/// There is one of this kind.
pub unsafe fn load(p: *const u8, mem: Mem) -> u64 {
    match mem {
        Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => p.cast::<u64>().read(),
        Mem::Tag => u64::from(p.cast::<u32>().read()),
        Mem::Bool => u64::from(p.read()),
    }
}

/// # Safety
/// There is room for one of this kind.
pub unsafe fn store(p: *mut u8, mem: Mem, word: u64) {
    match mem {
        Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => p.cast::<u64>().write(word),
        Mem::Tag => p.cast::<u32>().write(word as u32),
        Mem::Bool => p.write(word as u8),
    }
}

/// # Safety
/// As the one of a block
pub unsafe fn count(p: *const u8) -> i64 {
    read(p, 0)
}
/// # Safety
/// It is a text or a list.
pub unsafe fn len(p: *const u8) -> usize {
    read::<u64>(p, LEN) as usize
}
/// # Safety
/// It is a text or a list.
unsafe fn room(p: *const u8) -> usize {
    read::<u64>(p, ROOM) as usize
}

/// # Safety
/// It is a text, and stays one for as long as the result is used.
pub unsafe fn bytes<'a>(p: *const u8) -> &'a [u8] {
    std::slice::from_raw_parts(p.add(ITEMS as usize), len(p))
}

/// # Safety
/// It is a Str: only those of Bytes can have anything else in them.
pub unsafe fn text<'a>(p: *const u8) -> &'a str {
    debug_assert!(std::str::from_utf8(bytes(p)).is_ok());
    std::str::from_utf8_unchecked(bytes(p))
}

/// Whether it is known that all bytes are below 128
///
/// # Safety
/// It is a text.
pub unsafe fn ascii(p: *const u8) -> bool {
    read::<u32>(p, 12) & ASCII != 0
}

/// How many items before a block is released its head is asked for. Blocks of a long list lie far apart from each other in the order in
/// which they are released, and the processor does not guess the next one by itself.
pub(crate) const AHEAD: usize = 12;

/// Tells the processor that this block is read soon. It changes nothing, and any address will do.
#[inline(always)]
pub(crate) fn fetch(p: *const u8) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a prefetch reads nothing that the program sees, and does not fault.
    unsafe {
        std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(p.cast());
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = p;
}

/// # Safety
/// Null or a block. Who calls gets one reference more.
pub unsafe fn retain(p: *mut u8) {
    if !p.is_null() && count(p) > 0 {
        write(p, 0, count(p) + 1);
    }
}

impl Heap {
    pub fn new(module: &Module, checks: &Checks, most: usize) -> Heap {
        let shapes = module.layouts.iter().map(|l| Shape {
            size: l.size as usize,
            parts: l.parts.clone(),
            ptrs: l.parts.iter().filter(|p| p.mem == Mem::Ptr).map(|p| p.at as usize).collect(),
        });
        let mut blocks = module.blocks.clone();
        let text = blocks.iter().position(|b| *b == BlockKind::Text).unwrap_or_else(|| {
            blocks.push(BlockKind::Text);
            blocks.len() - 1
        });
        let mut heap = Heap {
            memory: Memory::new(checks),
            blocks,
            shapes: shapes.collect(),
            text: text as u32,
            value: module.blocks.iter().position(|b| *b == BlockKind::Value).map(|i| i as u32),
            waiting: Cell::new(null_mut()),
            freeing: Cell::new(false),
            small: vec![],
            seed: Default::default(),
            most,
            last: Cell::new(0),
        };
        // The bytes of a text are read in the order of memory, on every processor.
        let head = u64::from_ne_bytes([(text as u32).to_ne_bytes(), ASCII.to_ne_bytes()].concat().try_into().unwrap_or_default());
        let small = |bytes: &[u8]| {
            let mut last = [0; 8];
            last[..bytes.len()].copy_from_slice(bytes);
            [FOREVER as u64, head, bytes.len() as u64, bytes.len() as u64, u64::from_ne_bytes(last)]
        };
        heap.small.push(small(&[]));
        heap.small.extend((0..128u8).map(|b| small(&[b])));
        heap
    }

    fn forever(&self, at: usize) -> *mut u8 {
        // Nobody writes into it, because its count is below 0.
        self.small[at].as_ptr().cast::<u8>().cast_mut()
    }

    /// A block of this many bytes, with its head. The rest is anything.
    pub fn block(&self, kind: u32, size: usize) -> Result<*mut u8, Fault> {
        let p = self.memory.alloc(size);
        if p.is_null() {
            return Err(no_memory());
        }
        // SAFETY: every block has room for its head.
        unsafe {
            write(p, 0, 1i64);
            write(p, 8, kind);
            write(p, 12, 0u32);
        }
        Ok(p)
    }

    /// # Safety
    /// It is a block.
    pub unsafe fn kind(&self, p: *const u8) -> BlockKind {
        self.blocks[read::<u32>(p, 8) as usize]
    }

    /// Of the items of a list, or of what is in a box or a function
    ///
    /// # Safety
    /// It is a block.
    pub unsafe fn shape(&self, p: *const u8) -> &Shape {
        match self.kind(p) {
            BlockKind::List(l) | BlockKind::Box(l) | BlockKind::Func(l) => &self.shapes[l as usize],
            BlockKind::Text | BlockKind::Value | BlockKind::Map(..) => panic!("a block without a layout"),
        }
    }

    /// How many bytes a block has
    unsafe fn size(&self, p: *const u8) -> usize {
        match self.kind(p) {
            BlockKind::Text => ITEMS as usize + room(p),
            // This did not overflow when it was made.
            BlockKind::List(l) => ITEMS as usize + room(p) * self.shapes[l as usize].size,
            BlockKind::Box(l) => HEAD as usize + self.shapes[l as usize].size,
            BlockKind::Func(l) => CAPTURED as usize + self.shapes[l as usize].size,
            BlockKind::Value => VALUE,
            BlockKind::Map(..) => MAP,
        }
    }

    // Counting

    /// # Safety
    /// Null or a block, and who calls has a reference and gives it away.
    pub unsafe fn release(&self, p: *mut u8) {
        if p.is_null() || count(p) < 0 {
            return;
        }
        let left = count(p) - 1;
        write(p, 0, left);
        if left == 0 {
            self.free(p);
        }
    }

    /// Frees a block whose count became 0, and everything that only it refers to. One after the other: a long or deep value takes no more
    /// of the stack than a small one.
    ///
    /// # Safety
    /// It is a block that nobody refers to.
    pub unsafe fn free(&self, p: *mut u8) {
        // A text refers to nothing, so it need not wait for its turn.
        if let BlockKind::Text = self.kind(p) {
            return self.memory.free(p, ITEMS as usize + room(p));
        }
        write(p, 0, self.waiting.get());
        self.waiting.set(p);
        if self.freeing.replace(true) {
            return;
        }
        while !self.waiting.get().is_null() {
            let p = self.waiting.get();
            self.waiting.set(read(p, 0));
            let size = self.size(p);
            match self.kind(p) {
                BlockKind::Text => {}
                BlockKind::List(l) => self.release_items(p.add(ITEMS as usize), len(p), &self.shapes[l as usize]),
                BlockKind::Box(l) => self.release_items(p.add(HEAD as usize), 1, &self.shapes[l as usize]),
                BlockKind::Func(l) => self.release_items(p.add(CAPTURED as usize), 1, &self.shapes[l as usize]),
                // Functions in it are released, which adds their blocks to those that wait.
                BlockKind::Value => value_at(p).drop_in_place(),
                BlockKind::Map(..) => self.empty_map(p),
            }
            self.memory.free(p, size);
        }
        self.freeing.set(false);
    }

    unsafe fn release_items(&self, first: *mut u8, n: usize, shape: &Shape) {
        if shape.ptrs.is_empty() {
            return;
        }
        for i in 0..n {
            for at in &shape.ptrs {
                if i + AHEAD < n {
                    fetch(first.add((i + AHEAD) * shape.size + at).cast::<*mut u8>().read());
                }
                self.release(first.add(i * shape.size + at).cast::<*mut u8>().read());
            }
        }
    }

    /// Copies items that lie one after another. The new ones have references of their own.
    unsafe fn copy_items(&self, from: *const u8, to: *mut u8, n: usize, shape: &Shape) {
        copy_nonoverlapping(from, to, n * shape.size);
        if shape.ptrs.is_empty() {
            return;
        }
        for i in 0..n {
            for at in &shape.ptrs {
                if i + AHEAD < n {
                    fetch(to.add((i + AHEAD) * shape.size + at).cast::<*mut u8>().read());
                }
                retain(to.add(i * shape.size + at).cast::<*mut u8>().read());
            }
        }
    }

    // Boxes and functions

    /// All of its contents are 0.
    pub fn new_box(&self, kind: u32) -> Result<*mut u8, Fault> {
        let size = match self.blocks[kind as usize] {
            BlockKind::Box(l) => HEAD as usize + self.shapes[l as usize].size,
            BlockKind::Func(l) => CAPTURED as usize + self.shapes[l as usize].size,
            _ => panic!("a block that is no box"),
        };
        let p = self.block(kind, size)?;
        // SAFETY: it has this many bytes.
        unsafe { write_bytes(p.add(HEAD as usize), 0, size - HEAD as usize) };
        Ok(p)
    }

    /// # Safety
    /// A box, a map or Json, whose reference is taken, also when there is no memory. The one that comes back belongs to nobody else.
    pub unsafe fn own_box(&self, p: *mut u8) -> Result<*mut u8, Fault> {
        if p.is_null() || count(p) == 1 {
            return Ok(p);
        }
        let new = match self.kind(p) {
            BlockKind::Value => self.new_value((*value_at(p)).clone()),
            BlockKind::Map(..) => self.copy_map(p),
            _ => {
                let shape = self.shape(p);
                self.new_box(read(p, 8)).inspect(|new| self.copy_items(p.add(HEAD as usize), new.add(HEAD as usize), 1, shape))
            }
        };
        self.release(p);
        new
    }

    // Json. Maps are in map.rs.

    pub fn new_value(&self, value: Value) -> Result<*mut u8, Fault> {
        let p = self.block(self.value.expect("a block for maps or Json"), VALUE)?;
        // SAFETY: it has room for a value and nothing in it yet.
        unsafe { value_at(p).write(value) };
        Ok(p)
    }

    // Lists

    fn list_size(&self, items: usize, shape: &Shape) -> Result<usize, Fault> {
        let size = items.checked_mul(shape.size).and_then(|n| n.checked_add(ITEMS as usize));
        size.filter(|n| *n <= isize::MAX as usize).ok_or_else(no_memory)
    }

    /// Without items
    pub fn new_list(&self, kind: u32, items: usize) -> Result<*mut u8, Fault> {
        let BlockKind::List(l) = self.blocks[kind as usize] else { panic!("a block that is no list") };
        let p = self.block(kind, self.list_size(items, &self.shapes[l as usize])?)?;
        // SAFETY: a list has these two.
        unsafe {
            write(p, LEN, 0u64);
            write(p, ROOM, items as u64);
        }
        Ok(p)
    }

    /// The address of an item
    ///
    /// # Safety
    /// A list that has it, or room for it
    pub unsafe fn item(&self, p: *mut u8, i: usize) -> *mut u8 {
        p.add(ITEMS as usize + i * self.shape(p).size)
    }

    /// A list with a part of the items
    ///
    /// # Safety
    /// A list that has them
    pub unsafe fn part(&self, p: *mut u8, from: usize, n: usize, room: usize) -> Result<*mut u8, Fault> {
        let new = self.new_list(read(p, 8), room.max(n))?;
        self.copy_items(self.item(p, from), self.item(new, 0), n, self.shape(p));
        write(new, LEN, n as u64);
        Ok(new)
    }

    /// # Safety
    /// A list, whose reference is taken, also when there is no memory. The one that comes back belongs to nobody else and has room for
    /// `more`. The second result says how many items were copied.
    pub unsafe fn own_list(&self, p: *mut u8, more: usize) -> Result<(*mut u8, usize), Fault> {
        let n = len(p);
        let need = n.checked_add(more).ok_or_else(no_memory);
        if count(p) != 1 {
            let new = need.and_then(|need| self.part(p, 0, n, need));
            self.release(p);
            return new.map(|new| (new, n));
        }
        if need.as_ref().is_ok_and(|need| *need <= room(p)) {
            return Ok((p, 0));
        }
        // As Vec does
        let sizes = need.and_then(|need| {
            let items = need.max(room(p).saturating_mul(2).max(4).min(self.most));
            Ok((items, self.list_size(items, self.shape(p))?))
        });
        self.grown(p, sizes).map(|p| (p, 0))
    }

    unsafe fn grown(&self, p: *mut u8, sizes: Result<(usize, usize), Fault>) -> Result<*mut u8, Fault> {
        let new = sizes.map(|(items, size)| (items, self.memory.resize(p, self.size(p), size)));
        match new {
            Ok((items, new)) if !new.is_null() => {
                write(new, ROOM, items as u64);
                Ok(new)
            }
            other => {
                self.release(p);
                Err(other.err().unwrap_or_else(no_memory))
            }
        }
    }

    /// Adds the items of another list at the end.
    ///
    /// # Safety
    /// Two lists of the same kind. The first one belongs to nobody else, and has room.
    pub unsafe fn extend(&self, p: *mut u8, other: *mut u8) {
        let n = len(p);
        self.copy_items(self.item(other, 0), self.item(p, n), len(other), self.shape(p));
        write(p, LEN, (n + len(other)) as u64);
    }

    // Texts and Bytes

    pub fn new_text(&self, bytes: &[u8]) -> Result<*mut u8, Fault> {
        self.text_with(bytes, 0)
    }

    /// Like `new_text`, when the caller already knows whether all bytes are ASCII.
    pub fn new_known_text(&self, bytes: &[u8], is_ascii: bool) -> Result<*mut u8, Fault> {
        self.text_with_ascii(bytes, 0, is_ascii)
    }

    /// With room for more behind it
    pub fn text_with(&self, bytes: &[u8], more: usize) -> Result<*mut u8, Fault> {
        self.text_with_ascii(bytes, more, bytes.is_ascii())
    }

    fn text_with_ascii(&self, bytes: &[u8], more: usize, is_ascii: bool) -> Result<*mut u8, Fault> {
        match bytes {
            [] if more == 0 => return Ok(self.forever(0)),
            [b @ 0..128] if more == 0 => return Ok(self.forever(1 + *b as usize)),
            _ => {}
        }
        let room = bytes.len() + more;
        let p = self.block(self.text, ITEMS as usize + room)?;
        // SAFETY: it has room for them.
        unsafe {
            write(p, 12, if is_ascii { ASCII } else { 0 });
            write(p, LEN, bytes.len() as u64);
            write(p, ROOM, room as u64);
            copy_nonoverlapping(bytes.as_ptr(), p.add(ITEMS as usize), bytes.len());
        }
        Ok(p)
    }

    /// Without bytes and marked as ASCII, for somebody who writes this many
    pub fn empty_text(&self, room: usize) -> Result<*mut u8, Fault> {
        let p = self.block(self.text, ITEMS as usize + room)?;
        // SAFETY: a text has these.
        unsafe {
            write(p, 12, ASCII);
            write(p, LEN, 0u64);
            write(p, ROOM, room as u64);
        }
        Ok(p)
    }

    /// A text that nobody else has, with room for `more` behind it: the same block when it can. The second result says how many bytes had
    /// to be copied for it.
    ///
    /// # Safety
    /// A text, whose reference is taken, also when there is no memory.
    pub unsafe fn roomy(&self, p: *mut u8, more: usize) -> Result<(*mut u8, usize), Fault> {
        let n = len(p);
        let need = n + more;
        if count(p) != 1 {
            let new = self.text_with(bytes(p), more);
            self.release(p);
            Ok((new?, n))
        } else if need > room(p) {
            let bytes = need.max(room(p).saturating_mul(2)).max(32);
            Ok((self.grown(p, Ok((bytes, ITEMS as usize + bytes)))?, 0))
        } else {
            Ok((p, 0))
        }
    }

    /// Adds at the end of a text, in place when it can. The second result says how many bytes had to be copied for it.
    ///
    /// # Safety
    /// Two texts. The reference to the first one is taken, also when there is no memory.
    pub unsafe fn add(&self, p: *mut u8, other: *mut u8) -> Result<(*mut u8, usize), Fault> {
        let (n, more) = (len(p), len(other));
        if more == 0 {
            return Ok((p, 0));
        }
        if n == 0 {
            // The same block, whoever else has it
            retain(other);
            self.release(p);
            return Ok((other, 0));
        }
        let (p, copied) = self.roomy(p, more)?;
        copy_nonoverlapping(other.add(ITEMS as usize), p.add(ITEMS as usize + n), more);
        write(p, LEN, (n + more) as u64);
        write(p, 12, read::<u32>(p, 12) & read::<u32>(other, 12));
        Ok((p, copied))
    }
}

/// Of a block with a value of the interpreter
const VALUE: usize = HEAD as usize + size_of::<Value>();

/// # Safety
/// It is such a block. The value in it may be changed when nobody else has the block.
pub unsafe fn value_at(p: *mut u8) -> *mut Value {
    p.add(HEAD as usize).cast()
}

/// The value of Json
///
/// # Safety
/// It is such a block, and stays one for as long as the result is used.
pub unsafe fn value_of<'a>(p: *mut u8) -> &'a Value {
    &*addr_of_mut!(*value_at(p))
}
