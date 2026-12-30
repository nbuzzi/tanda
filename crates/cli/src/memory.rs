//! The allocator of the command, which also counts: `--memory` limits a run by what `tanda_core::memory` says. It is the one of the system,
//! and on Windows mimalloc. A program can have only one global allocator, so the choice and the counting are both here.
use std::alloc::{GlobalAlloc, Layout};
use tanda_core::memory::changed;

#[cfg(not(windows))]
const INNER: std::alloc::System = std::alloc::System;
#[cfg(windows)]
const INNER: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Counted;

// SAFETY: every call goes to `INNER` as it came, and only its size is noted.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let at = INNER.alloc(layout);
        if !at.is_null() {
            changed(layout.size() as isize);
        }
        at
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let at = INNER.alloc_zeroed(layout);
        if !at.is_null() {
            changed(layout.size() as isize);
        }
        at
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        INNER.dealloc(at, layout);
        changed(-(layout.size() as isize));
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = INNER.realloc(at, layout, size);
        if !new.is_null() {
            changed(size as isize - layout.size() as isize);
        }
        new
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;
