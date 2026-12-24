//! Where blocks get their memory: the allocator of the system, until there is one of our own. Nothing else in this crate asks for memory
//! for blocks, so only this file changes then.
//!
//! In a debug build, or with the feature `checks`, it can look for mistakes: a block that is freed is filled with a pattern and kept, so
//! that nobody gets its memory again, and the n-th request can fail.
use std::alloc::{alloc, dealloc, realloc, Layout};
use std::cell::Cell;

const ALIGN: usize = 16;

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
    pub fn alloc(&self, size: usize) -> *mut u8 {
        #[cfg(any(debug_assertions, feature = "checks"))]
        if self.looks.refuses() {
            return std::ptr::null_mut();
        }
        let Some(layout) = layout(size) else { return std::ptr::null_mut() };
        // SAFETY: the size is not 0: every block has a head.
        let p = unsafe { alloc(layout) };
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
                std::ptr::copy_nonoverlapping(p, to, old.min(new));
                self.free(p, old);
            }
            return to;
        }
        let (Some(before), Some(_)) = (layout(old), layout(new)) else { return std::ptr::null_mut() };
        let to = realloc(p, before, new);
        if !to.is_null() {
            self.bytes.set(self.bytes.get() - old + new);
        }
        to
    }

    /// # Safety
    /// `p` came from here with this size, and nobody uses it after this.
    pub unsafe fn free(&self, p: *mut u8, size: usize) {
        self.blocks.set(self.blocks.get() - 1);
        self.bytes.set(self.bytes.get() - size);
        #[cfg(any(debug_assertions, feature = "checks"))]
        if self.looks.freed(p, size) {
            return;
        }
        if let Some(layout) = layout(size) {
            dealloc(p, layout);
        }
    }

    /// Gives back what the test modes kept, and with `all` also the blocks that are in use, as far as they are known. Says what is wrong
    /// with what it finds.
    pub fn end(&self, all: bool) -> Option<String> {
        #[cfg(any(debug_assertions, feature = "checks"))]
        if let Some(wrong) = self.looks.end(all) {
            return Some(wrong);
        }
        (!all && self.blocks() > 0).then(|| format!("{} blocks with {} bytes were not freed", self.blocks(), self.bytes()))
    }
}

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size, ALIGN).ok()
}

#[cfg(any(debug_assertions, feature = "checks"))]
mod looks {
    use super::{layout, Checks};
    use std::alloc::dealloc;
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, VecDeque};

    /// What fills a block that was freed. As a count of references it is below 0, and as an address it is nowhere.
    const PATTERN: u8 = 0xdd;
    /// Bytes that are kept before the oldest ones go back to the system
    const KEPT: usize = 256 << 20;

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
        pub fn freed(&self, p: *mut u8, size: usize) -> bool {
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
                self.forget();
            }
            true
        }
        /// Looks at the oldest one and gives it back.
        fn forget(&self) -> bool {
            let Some((p, size)) = self.kept.borrow_mut().pop_front() else { return false };
            self.kept_bytes.set(self.kept_bytes.get() - size);
            // SAFETY: it is kept here, so nobody else has it.
            let bytes = unsafe { std::slice::from_raw_parts(p, size) };
            if bytes.iter().any(|b| *b != PATTERN) {
                self.wrong.set(Some("a block was changed after it was freed"));
            }
            give(p, size);
            true
        }
        pub fn end(&self, all: bool) -> Option<String> {
            while self.forget() {}
            if all {
                self.used.borrow_mut().drain().for_each(|(p, size)| give(p, size));
            }
            self.wrong.get().map(String::from)
        }
    }

    fn give(p: *mut u8, size: usize) {
        if let Some(layout) = layout(size) {
            // SAFETY: who calls this took the block out of the only place that had it.
            unsafe { dealloc(p, layout) };
        }
    }

    impl Drop for Looks {
        fn drop(&mut self) {
            while self.forget() {}
        }
    }
}
