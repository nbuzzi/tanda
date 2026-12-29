//! The allocator of the system, which also counts: `--memory` limits a run by what `tanda_core::memory` says.
use std::alloc::{GlobalAlloc, Layout, System};
use tanda_core::memory::changed;

struct Counted;

// SAFETY: every call goes to the allocator of the system as it came, and only its size is noted.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let at = System.alloc(layout);
        if !at.is_null() {
            changed(layout.size() as isize);
        }
        at
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let at = System.alloc_zeroed(layout);
        if !at.is_null() {
            changed(layout.size() as isize);
        }
        at
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        System.dealloc(at, layout);
        changed(-(layout.size() as isize));
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = System.realloc(at, layout, size);
        if !new.is_null() {
            changed(size as isize - layout.size() as isize);
        }
        new
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;
