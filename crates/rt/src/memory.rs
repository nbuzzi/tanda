//! Where blocks get their memory: an allocator of our own, for one thread and one run. Nothing else in this crate asks for memory for blocks.
//!
//! A small block has a size in steps of 16 bytes. It comes from the list of free blocks of its size, or else from the end of a chunk that
//! the system gave, and goes back to that list. Chunks go back to the system when the run ends, all at once, whatever is still in use.
//! A large block is one of the system, with a head that links it to the others, so that they go back then too.
//!
//! In a debug build, or with the feature `checks`, it can look for mistakes: a block that is freed is filled with a pattern and kept, so
//! that nobody gets its memory again, and the n-th request can fail.
use std::cell::Cell;
use std::ptr::{copy_nonoverlapping, null_mut};

/// The sizes of small blocks are multiples of this, and every block begins at one.
pub const STEP: usize = 16;
/// How many sizes there are. What is larger than the last one is a large block.
pub const SIZES: usize = 64;
/// Bytes of the first chunk. Each one after it has twice as many as the one before, up to `LAST`.
pub const FIRST: usize = 16 << 10;
pub const LAST: usize = 1 << 20;

/// How to look for mistakes. Without the test modes nothing here has an effect.
#[derive(Debug, Clone, Default)]
pub struct Checks {
    /// Fill and keep what is freed, and know every block that is in use
    pub keep: bool,
    /// This request, counted from 1, and all after it get nothing.
    pub fail_at: Option<u64>,
}

#[derive(Default)]
pub struct Memory {
    blocks: Cell<usize>,
    bytes: Cell<usize>,
    pool: Pool,
    #[cfg(any(debug_assertions, feature = "checks"))]
    looks: looks::Looks,
}

impl Memory {
    #[allow(unused_variables)]
    pub fn new(checks: &Checks) -> Memory {
        Memory {
            #[cfg(any(debug_assertions, feature = "checks"))]
            looks: looks::Looks::new(checks),
            ..Memory::default()
        }
    }

    /// How many blocks are in use
    pub fn blocks(&self) -> usize {
        self.blocks.get()
    }

    /// And how many bytes, with their heads and the room that they have
    pub fn bytes(&self) -> usize {
        self.bytes.get()
    }

    /// Null when there is none. What is in it is anything.
    #[inline]
    pub fn alloc(&self, size: usize) -> *mut u8 {
        #[cfg(any(debug_assertions, feature = "checks"))]
        if self.looks.refuses() {
            return null_mut();
        }
        let p = self.pool.take(size);
        if !p.is_null() {
            self.blocks.set(self.blocks.get() + 1);
            self.bytes.set(self.bytes.get() + size);
            #[cfg(any(debug_assertions, feature = "checks"))]
            self.looks.made(p, size);
        }
        p
    }

    /// The same block with another size, perhaps in another place. Null when there is no memory: then the old one is as it was.
    ///
    /// # Safety
    /// `p` came from here with the size `old`, and is not used after this unless null comes back.
    pub unsafe fn resize(&self, p: *mut u8, old: usize, new: usize) -> *mut u8 {
        #[cfg(any(debug_assertions, feature = "checks"))]
        if self.looks.on() {
            let to = self.alloc(new);
            if !to.is_null() {
                copy_nonoverlapping(p, to, old.min(new));
                self.free(p, old);
            }
            return to;
        }
        let to = self.pool.resize(p, old, new);
        if !to.is_null() {
            self.bytes.set(self.bytes.get() - old + new);
        }
        to
    }

    /// # Safety
    /// `p` came from here with this size, and nobody uses it after this.
    #[inline]
    pub unsafe fn free(&self, p: *mut u8, size: usize) {
        self.blocks.set(self.blocks.get() - 1);
        self.bytes.set(self.bytes.get() - size);
        #[cfg(any(debug_assertions, feature = "checks"))]
        if self.looks.freed(&self.pool, p, size) {
            return;
        }
        self.pool.give(p, size);
    }

    /// Says what is wrong with what the test modes kept, and with blocks that are still in use, unless the run was left in the middle. The
    /// memory itself goes back when this is dropped.
    pub fn end(&self, left: bool) -> Option<String> {
        #[cfg(any(debug_assertions, feature = "checks"))]
        if let Some(wrong) = self.looks.end(&self.pool) {
            return Some(wrong);
        }
        (!left && self.blocks() > 0).then(|| format!("{} blocks with {} bytes were not freed", self.blocks(), self.bytes()))
    }
}

/// In a small block that is free
struct Free {
    next: *mut Free,
}

/// Before the blocks of a chunk
#[repr(C, align(16))]
struct Chunk {
    before: *mut Chunk,
    /// With this head
    size: usize,
}

/// Before a large block. Its neighbors are in no order.
#[repr(C, align(16))]
struct Large {
    before: *mut Large,
    after: *mut Large,
    /// With this head
    size: usize,
}

const _: () = assert!(size_of::<Free>() <= STEP);

/// Gives and takes memory, and counts nothing. It stays on one thread: its pointers and cells are neither `Send` nor `Sync`.
struct Pool {
    /// Free blocks of each size: at 0 those of 16 bytes
    free: [Cell<*mut Free>; SIZES],
    /// The part of the newest chunk that was never used: always a multiple of `STEP`
    at: Cell<*mut u8>,
    left: Cell<usize>,
    /// The newest one, or null
    chunk: Cell<*mut Chunk>,
    large: Cell<*mut Large>,
}

impl Default for Pool {
    /// Asks for nothing yet.
    fn default() -> Pool {
        Pool {
            free: std::array::from_fn(|_| Cell::new(null_mut())),
            at: Cell::new(null_mut()),
            left: Cell::new(0),
            chunk: Cell::new(null_mut()),
            large: Cell::new(null_mut()),
        }
    }
}

/// The position of its size, which is `SIZES` or more for a large block. An empty block counts as a large one, which has room for a head.
#[inline]
fn position(size: usize) -> usize {
    size.wrapping_sub(1) / STEP
}

impl Pool {
    #[inline]
    fn take(&self, size: usize) -> *mut u8 {
        let i = position(size);
        let Some(free) = self.free.get(i) else { return self.take_large(size) };
        let p = free.get();
        if !p.is_null() {
            // SAFETY: only `give` and `more` put something there: a free block with this head in it.
            free.set(unsafe { (*p).next });
            return p.cast();
        }
        let size = (i + 1) * STEP;
        if self.left.get() < size && !self.more(size) {
            return null_mut();
        }
        let p = self.at.get();
        // SAFETY: the chunk has at least `size` bytes from here on.
        self.at.set(unsafe { p.add(size) });
        self.left.set(self.left.get() - size);
        p
    }

    /// # Safety
    /// `p` came from here with this size, and nobody uses it after this.
    #[inline]
    unsafe fn give(&self, p: *mut u8, size: usize) {
        match self.free.get(position(size)) {
            Some(free) => {
                let p = p.cast::<Free>();
                p.write(Free { next: free.get() });
                free.set(p);
            }
            None => self.give_large(p),
        }
    }

    /// Null when there is no memory: then the old one is as it was.
    ///
    /// # Safety
    /// As for `give`, unless null comes back
    unsafe fn resize(&self, p: *mut u8, old: usize, new: usize) -> *mut u8 {
        let (from, to) = (position(old), position(new));
        if from >= SIZES && to >= SIZES {
            return self.resize_large(p, new);
        }
        if from == to {
            return p;
        }
        let to = self.take(new);
        if !to.is_null() {
            copy_nonoverlapping(p, to, old.min(new));
            self.give(p, old);
        }
        to
    }

    /// Gets a new chunk, with at least `size` bytes for a small block. False when there is no memory.
    #[cold]
    #[inline(never)]
    fn more(&self, size: usize) -> bool {
        let before = self.chunk.get();
        // SAFETY: null, or a chunk that is there until the end.
        let mut bytes = unsafe { before.as_ref() }.map_or(FIRST, |c| (c.size * 2).min(LAST));
        let mut chunk = system::take(bytes).cast::<Chunk>();
        if chunk.is_null() && bytes > FIRST {
            // There may still be enough for a small one.
            bytes = FIRST;
            chunk = system::take(bytes).cast();
        }
        if chunk.is_null() {
            return false;
        }
        let rest = self.left.get();
        if rest > 0 {
            debug_assert!(rest < size && rest.is_multiple_of(STEP));
            // SAFETY: nobody has these bytes. They are less than `size`, so they are as many as a small block of some size has.
            unsafe { self.give(self.at.get(), rest) };
        }
        // SAFETY: a new chunk is larger than its head.
        unsafe {
            chunk.write(Chunk { before, size: bytes });
            self.at.set(chunk.add(1).cast());
        }
        self.left.set(bytes - size_of::<Chunk>());
        self.chunk.set(chunk);
        true
    }

    #[inline(never)]
    fn take_large(&self, size: usize) -> *mut u8 {
        let Some(size) = size.checked_add(size_of::<Large>()) else { return null_mut() };
        let p = system::take(size).cast::<Large>();
        if p.is_null() {
            return null_mut();
        }
        // SAFETY: it is new and has room for its head, and `link` gets what is in the list.
        unsafe {
            p.write(Large { before: null_mut(), after: self.large.get(), size });
            self.link(p);
            p.add(1).cast()
        }
    }

    /// Tells the neighbors of a large block where it is.
    ///
    /// # Safety
    /// Its head says who they are, and they are there.
    unsafe fn link(&self, p: *mut Large) {
        let Large { before, after, .. } = p.read();
        if before.is_null() {
            self.large.set(p);
        } else {
            (*before).after = p;
        }
        if !after.is_null() {
            (*after).before = p;
        }
    }

    /// # Safety
    /// It is a large block that came from here, and nobody uses it after this.
    #[inline(never)]
    unsafe fn give_large(&self, p: *mut u8) {
        let p = p.cast::<Large>().sub(1);
        let Large { before, after, size } = p.read();
        if before.is_null() {
            self.large.set(after);
        } else {
            (*before).after = after;
        }
        if !after.is_null() {
            (*after).before = before;
        }
        system::give(p.cast(), size);
    }

    /// # Safety
    /// As for `resize`, for a large block that stays one
    unsafe fn resize_large(&self, p: *mut u8, new: usize) -> *mut u8 {
        let Some(size) = new.checked_add(size_of::<Large>()) else { return null_mut() };
        let p = p.cast::<Large>().sub(1);
        let to = system::resize(p.cast(), (*p).size, size).cast::<Large>();
        if to.is_null() {
            return null_mut();
        }
        // The head came along, and the neighbors did not change.
        (*to).size = size;
        self.link(to);
        to.add(1).cast()
    }
}

impl Drop for Pool {
    /// Everything goes back, also blocks that are in use: after an error nobody frees them.
    fn drop(&mut self) {
        let mut chunk = self.chunk.get();
        while !chunk.is_null() {
            // SAFETY: each one is in this list once, with its size, and nobody uses a block after the end of its run.
            unsafe {
                let Chunk { before, size } = chunk.read();
                system::give(chunk.cast(), size);
                chunk = before;
            }
        }
        let mut large = self.large.get();
        while !large.is_null() {
            // SAFETY: as above.
            unsafe {
                let Large { after, size, .. } = large.read();
                system::give(large.cast(), size);
                large = after;
            }
        }
    }
}

/// The allocator of the system. In the tests of this crate it says how much it gave, and it can have less.
pub mod system {
    use super::STEP;
    use std::alloc::{alloc, dealloc, realloc, Layout};
    use std::ptr::null_mut;

    #[cfg(test)]
    thread_local! {
        /// Bytes that are out, and how many there are
        pub static OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub static ALL: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }

    /// Whether there are enough. Counts them then. Less is always possible.
    #[cfg(test)]
    fn enough(old: usize, new: usize) -> bool {
        let out = OUT.get() - old + new;
        let good = new <= old || out <= ALL.get();
        if good {
            OUT.set(out);
        }
        good
    }

    fn layout(size: usize) -> Option<Layout> {
        Layout::from_size_align(size, STEP).ok()
    }

    /// Null when there is none. The size is not 0.
    pub(super) fn take(size: usize) -> *mut u8 {
        debug_assert!(size > 0);
        let Some(layout) = layout(size) else { return null_mut() };
        #[cfg(test)]
        if !enough(0, size) {
            return null_mut();
        }
        // SAFETY: who calls this adds a head, so the size is not 0.
        unsafe { alloc(layout) }
    }

    /// # Safety
    /// `p` came from here with the size `old`, `new` is not 0, and `p` is not used after this unless null comes back.
    pub(super) unsafe fn resize(p: *mut u8, old: usize, new: usize) -> *mut u8 {
        let (Some(before), Some(_)) = (layout(old), layout(new)) else { return null_mut() };
        #[cfg(test)]
        if !enough(old, new) {
            return null_mut();
        }
        realloc(p, before, new)
    }

    /// # Safety
    /// `p` came from here with this size, and nobody uses it after this.
    pub(super) unsafe fn give(p: *mut u8, size: usize) {
        #[cfg(test)]
        enough(size, 0);
        // It was one when `p` was made.
        dealloc(p, Layout::from_size_align_unchecked(size, STEP));
    }
}

#[cfg(any(debug_assertions, feature = "checks"))]
mod looks {
    use super::{Checks, Pool};
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, VecDeque};

    /// What fills a block that was freed. As a count of references it is below 0, and as an address it is nowhere.
    const PATTERN: u8 = 0xdd;
    /// Bytes that are kept before the oldest ones can be used again
    const KEPT: usize = 64 << 20;

    #[derive(Default)]
    pub struct Looks {
        on: bool,
        fail_at: Option<u64>,
        asked: Cell<u64>,
        used: RefCell<HashMap<*mut u8, usize>>,
        kept: RefCell<VecDeque<(*mut u8, usize)>>,
        kept_bytes: Cell<usize>,
        wrong: Cell<Option<&'static str>>,
    }

    impl Looks {
        pub fn new(checks: &Checks) -> Looks {
            let mut looks = Looks::default();
            (looks.on, looks.fail_at) = (checks.keep, checks.fail_at);
            looks
        }
        pub fn on(&self) -> bool {
            self.on
        }
        pub fn refuses(&self) -> bool {
            self.asked.set(self.asked.get() + 1);
            self.fail_at.is_some_and(|at| self.asked.get() >= at)
        }
        pub fn made(&self, p: *mut u8, size: usize) {
            if self.on {
                // So that nobody counts on what is there.
                // SAFETY: a new block of this size.
                unsafe { std::ptr::write_bytes(p, 0xaa, size) };
                self.used.borrow_mut().insert(p, size);
            }
        }
        /// Whether the block stays here.
        pub fn freed(&self, pool: &Pool, p: *mut u8, size: usize) -> bool {
            if !self.on {
                return false;
            }
            if self.used.borrow_mut().remove(&p) != Some(size) {
                self.wrong.set(Some("a block was freed twice, or with another size"));
                return true;
            }
            // SAFETY: it was in use with this size until now.
            unsafe { std::ptr::write_bytes(p, PATTERN, size) };
            self.kept.borrow_mut().push_back((p, size));
            self.kept_bytes.set(self.kept_bytes.get() + size);
            while self.kept_bytes.get() > KEPT {
                self.forget(pool);
            }
            true
        }
        /// Looks at the oldest one and gives it back.
        fn forget(&self, pool: &Pool) -> bool {
            let Some((p, size)) = self.kept.borrow_mut().pop_front() else { return false };
            self.kept_bytes.set(self.kept_bytes.get() - size);
            // SAFETY: it is kept here, so nobody else has it, and after this it is not kept any more.
            unsafe {
                if std::slice::from_raw_parts(p, size).iter().any(|b| *b != PATTERN) {
                    self.wrong.set(Some("a block was changed after it was freed"));
                }
                pool.give(p, size);
            }
            true
        }
        pub fn end(&self, pool: &Pool) -> Option<String> {
            while self.forget(pool) {}
            self.wrong.get().map(String::from)
        }
    }
}
