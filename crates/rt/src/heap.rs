//! The allocator: blocks in classes of sizes, cut from chunks that belong to one run, and large blocks from the system.
//!
//! A run has one thread, so there is one heap for each thread and nothing is locked. A block that is freed goes to the list of its class
//! and is the next one to be used again. When the run ends everything goes back to the system, also what a mistake left behind.
//!
//! In front of each block stands a word: the class, and in the upper half room for a type, which `memory::bury` uses.
//!
//! For tests, `watch` fills new and freed memory with patterns and never uses a block again, and `fail_after` lets a request fail.
use crate::object::{get, pointer, put, put_pointer, At};
use std::alloc::{alloc, dealloc, realloc, Layout};
use std::ptr::null_mut;

/// 16 to 256 in steps of 16, then four sizes up to each power of two
const CLASSES: usize = 44;
/// With the word in front
const LARGEST: usize = 32 << 10;
/// The class of a block from the system
const BIG: u64 = 255;
/// The word in front of a block
const WORD: usize = 8;
/// What stands in front of a block from the system: the one before, the one after, its size, and the word
const BIG_WORDS: usize = 32;
const FIRST_CHUNK: usize = 32 << 10;
const LAST_CHUNK: usize = 1 << 20;
/// The patterns of `watch`
const NEW: u8 = 0xcd;
const DEAD: u8 = 0xdd;
/// The class of a block that was freed while somebody watches
const GONE: u64 = 254;

pub struct Heap {
    /// The first free block of each class. It begins with the address of the next one.
    free: [At; CLASSES],
    /// What is left of the last chunk
    at: At,
    left: usize,
    chunk: usize,
    chunks: Vec<(At, Layout)>,
    /// The blocks from the system, as a list
    big: At,
    /// Blocks that are in use
    pub blocks: u64,
    /// Bytes in them, with what their classes add
    pub bytes: u64,
    /// No more bytes than this. `u64::MAX` is no limit.
    pub limit: u64,
    /// Requests that still succeed. The next one fails, and so do all after it. `u64::MAX`: never.
    pub fail_after: u64,
    watch: bool,
    /// Blocks that were freed while somebody watched, and their sizes
    graves: Vec<(At, usize)>,
    mistakes: Vec<String>,
}

#[inline(always)]
fn class_of(size: usize) -> usize {
    if size <= 256 {
        return size.div_ceil(16).max(1) - 1;
    }
    let power = (size - 1).ilog2() as usize;
    16 + (power - 8) * 4 + ((size - 1 - (1 << power)) >> (power - 2))
}

#[inline(always)]
fn size_of(class: usize) -> usize {
    if class < 16 {
        return (class + 1) * 16;
    }
    let (power, part) = (8 + (class - 16) / 4, (class - 16) % 4);
    (1 << power) + ((part + 1) << (power - 2))
}

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size, 16).ok()
}

impl Default for Heap {
    fn default() -> Heap {
        Heap {
            free: [null_mut(); CLASSES],
            at: null_mut(),
            left: 0,
            chunk: FIRST_CHUNK,
            chunks: vec![],
            big: null_mut(),
            blocks: 0,
            bytes: 0,
            limit: u64::MAX,
            fail_after: u64::MAX,
            watch: false,
            graves: vec![],
            mistakes: vec![],
        }
    }
}

impl Heap {
    /// A block for so many bytes, at a multiple of 8, with undefined contents. None when there is no more memory.
    #[inline]
    pub fn alloc(&mut self, bytes: usize) -> Option<At> {
        let size = bytes.checked_add(WORD)?;
        if self.fail_after != u64::MAX {
            self.fail_after = self.fail_after.checked_sub(1)?;
        }
        if size > LARGEST {
            return self.alloc_big(bytes);
        }
        let class = class_of(size);
        let size = size_of(class);
        if self.bytes + size as u64 > self.limit {
            return None;
        }
        let first = self.free[class];
        let block = if !first.is_null() {
            // SAFETY: a free block begins with the address of the next one.
            self.free[class] = unsafe { pointer(first, 0) };
            first
        } else {
            if self.left < size {
                self.more(size)?;
            }
            let block = self.at.wrapping_add(WORD);
            self.at = self.at.wrapping_add(size);
            self.left -= size;
            block
        };
        self.blocks += 1;
        self.bytes += size as u64;
        // SAFETY: the word in front belongs to the block.
        unsafe { put(block, -(WORD as i32), class as u64) };
        if self.watch {
            // SAFETY: the block has `size` bytes with its word.
            unsafe { block.write_bytes(NEW, size - WORD) };
        }
        Some(block)
    }

    #[cold]
    fn more(&mut self, size: usize) -> Option<()> {
        let layout = layout(self.chunk.max(size))?;
        // SAFETY: its size is not 0.
        let chunk = unsafe { alloc(layout) };
        if chunk.is_null() {
            return None;
        }
        self.chunks.push((chunk, layout));
        (self.at, self.left) = (chunk, layout.size());
        self.chunk = (self.chunk * 2).min(LAST_CHUNK);
        Some(())
    }

    #[cold]
    fn alloc_big(&mut self, bytes: usize) -> Option<At> {
        let layout = layout(bytes.checked_add(BIG_WORDS)?)?;
        if self.bytes.checked_add(layout.size() as u64)? > self.limit {
            return None;
        }
        // SAFETY: its size is not 0.
        let base = unsafe { alloc(layout) };
        if base.is_null() {
            return None;
        }
        self.blocks += 1;
        self.bytes += layout.size() as u64;
        // SAFETY: the words in front are part of the memory.
        unsafe {
            put(base, 16, layout.size() as u64);
            put(base, 24, BIG);
            if self.watch {
                base.add(BIG_WORDS).write_bytes(NEW, bytes);
            }
            self.link(base);
            Some(base.add(BIG_WORDS))
        }
    }

    /// # Safety
    /// It is the memory of a big block, with its words.
    unsafe fn link(&mut self, base: At) {
        unsafe {
            put_pointer(base, 0, null_mut());
            put_pointer(base, 8, self.big);
            if !self.big.is_null() {
                put_pointer(self.big, 0, base);
            }
        }
        self.big = base;
    }

    /// # Safety
    /// It is a big block that is in the list.
    unsafe fn unlink(&mut self, base: At) {
        unsafe {
            let (before, after) = (pointer(base, 0), pointer(base, 8));
            if before.is_null() {
                self.big = after;
            } else {
                put_pointer(before, 8, after);
            }
            if !after.is_null() {
                put_pointer(after, 0, before);
            }
        }
    }

    /// Bytes that the block has room for, at least as many as were asked for.
    ///
    /// # Safety
    /// It is a block of this heap that is in use.
    #[inline]
    pub unsafe fn room(&self, block: At) -> usize {
        // SAFETY: the words in front of a block.
        unsafe {
            match get(block, -(WORD as i32)) as u32 as u64 {
                BIG => get(block, -16) as usize - BIG_WORDS,
                class => size_of(class as usize) - WORD,
            }
        }
    }

    /// # Safety
    /// It is a block of this heap that is in use, and nobody uses it afterwards.
    #[inline]
    pub unsafe fn free(&mut self, block: At) {
        if self.watch {
            return unsafe { self.bury(block) };
        }
        // SAFETY: the word in front of a block, and its first 8 bytes, which nobody needs any more.
        unsafe {
            let class = get(block, -(WORD as i32)) as u32 as u64;
            self.blocks -= 1;
            if class == BIG {
                return self.free_big(block);
            }
            self.bytes -= size_of(class as usize) as u64;
            put_pointer(block, 0, self.free[class as usize]);
            self.free[class as usize] = block;
        }
    }

    #[cold]
    unsafe fn free_big(&mut self, block: At) {
        // SAFETY: `alloc_big` made it with this layout.
        unsafe {
            let base = block.sub(BIG_WORDS);
            let size = get(base, 16) as usize;
            self.unlink(base);
            self.bytes -= size as u64;
            dealloc(base, Layout::from_size_align_unchecked(size, 16));
        }
    }

    /// Frees a block while somebody watches: it is filled and never used again.
    #[cold]
    unsafe fn bury(&mut self, block: At) {
        // SAFETY: also a block that was freed before keeps its memory while somebody watches, so its word can be read.
        unsafe {
            let class = get(block, -(WORD as i32)) as u32 as u64;
            if class == GONE || class != BIG && class >= CLASSES as u64 {
                self.mistakes.push("a block was freed twice, or it was none".into());
                return;
            }
            let room = self.room(block);
            self.blocks -= 1;
            self.bytes -= (room + if class == BIG { BIG_WORDS } else { WORD }) as u64;
            block.write_bytes(DEAD, room);
            put(block, -(WORD as i32), GONE);
            self.graves.push((block, room));
        }
    }

    /// A block with room for so many bytes that has the first `keep` bytes of this one, which is gone afterwards. When there is no more
    /// memory it is None, and the old block is as it was.
    ///
    /// # Safety
    /// It is a block of this heap that is in use and has at least `keep` bytes.
    pub unsafe fn grow(&mut self, block: At, keep: usize, bytes: usize) -> Option<At> {
        unsafe {
            if !self.watch && get(block, -(WORD as i32)) as u32 as u64 == BIG && bytes > LARGEST {
                return self.grow_big(block, bytes);
            }
            if !self.watch && self.room(block) >= bytes {
                return Some(block);
            }
            let new = self.alloc(bytes)?;
            std::ptr::copy_nonoverlapping(block, new, keep);
            self.free(block);
            Some(new)
        }
    }

    /// The system can often make a large block longer without copying it.
    unsafe fn grow_big(&mut self, block: At, bytes: usize) -> Option<At> {
        if self.fail_after != u64::MAX {
            self.fail_after = self.fail_after.checked_sub(1)?;
        }
        let new = layout(bytes.checked_add(BIG_WORDS)?)?;
        // SAFETY: `alloc_big` made it, and it is in the list again afterwards, whether it moved or not.
        unsafe {
            let base = block.sub(BIG_WORDS);
            let old = get(base, 16) as usize;
            if (self.bytes - old as u64).checked_add(new.size() as u64)? > self.limit {
                return None;
            }
            self.unlink(base);
            let moved = realloc(base, Layout::from_size_align_unchecked(old, 16), new.size());
            if moved.is_null() {
                self.link(base);
                return None;
            }
            put(moved, 16, new.size() as u64);
            self.link(moved);
            self.bytes = self.bytes - old as u64 + new.size() as u64;
            Some(moved.add(BIG_WORDS))
        }
    }

    /// From now on new and freed memory is filled with patterns, and a freed block is never used again. For tests: it needs much memory.
    pub fn watch(&mut self) {
        self.watch = true;
    }

    /// What is wrong at the end of a run, when nothing should be left: blocks that nobody freed and, when somebody watched, blocks that were
    /// freed twice or written to afterwards.
    pub fn check(&mut self) -> Result<(), String> {
        for (block, room) in &self.graves {
            // SAFETY: freed memory stays while somebody watches.
            let bytes = unsafe { std::slice::from_raw_parts(*block, *room) };
            if let Some(i) = bytes.iter().position(|b| *b != DEAD) {
                self.mistakes.push(format!("byte {i} of a block of {room} was written after it was freed"));
            }
        }
        if self.blocks != 0 {
            self.mistakes.push(format!("{} blocks with {} bytes were not freed", self.blocks, self.bytes));
        }
        if self.mistakes.is_empty() {
            return Ok(());
        }
        self.mistakes.truncate(10);
        Err(std::mem::take(&mut self.mistakes).join("; "))
    }
}

impl Drop for Heap {
    fn drop(&mut self) {
        while !self.big.is_null() {
            let base = self.big;
            // SAFETY: what is in the list came from `alloc` with this size. The next one is read first.
            unsafe {
                self.big = pointer(base, 8);
                dealloc(base, Layout::from_size_align_unchecked(get(base, 16) as usize, 16));
            }
        }
        for (chunk, layout) in &self.chunks {
            // SAFETY: `more` got it with this layout.
            unsafe { dealloc(*chunk, *layout) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_fit() {
        for size in 1..=LARGEST {
            let class = class_of(size);
            assert!(class < CLASSES, "{size}");
            assert!(size_of(class) >= size && size_of(class).is_multiple_of(16), "{size}");
            assert!(class == 0 || size_of(class - 1) < size, "{size}");
        }
        assert_eq!(size_of(CLASSES - 1), LARGEST);
    }

    #[test]
    fn blocks_keep_their_bytes() {
        for watch in [false, true] {
            let mut heap = Heap::default();
            if watch {
                heap.watch();
            }
            let mut seed = 7u64;
            let mut next = move |n: u64| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 33) % n
            };
            let mut live: Vec<(At, usize, u8)> = vec![];
            for turn in 0..if watch { 3_000 } else { 60_000 } {
                let size = if next(50) == 0 { next(200_000) } else { next(600) } as usize;
                match next(3) {
                    0 | 1 if live.len() < 500 => {
                        let block = heap.alloc(size).unwrap();
                        assert!((block as usize).is_multiple_of(8));
                        unsafe {
                            assert!(heap.room(block) >= size);
                            block.write_bytes(turn as u8, size);
                        }
                        live.push((block, size, turn as u8));
                    }
                    2 if !live.is_empty() => {
                        let i = next(live.len() as u64) as usize;
                        let (block, old, fill) = live[i];
                        let keep = old.min(size);
                        unsafe {
                            let new = heap.grow(block, keep, size).unwrap();
                            assert!(std::slice::from_raw_parts(new, keep).iter().all(|b| *b == fill));
                            new.write_bytes(fill, size);
                            live[i] = (new, size, fill);
                        }
                    }
                    _ if !live.is_empty() => {
                        let (block, size, fill) = live.swap_remove(next(live.len() as u64) as usize);
                        unsafe {
                            assert!(std::slice::from_raw_parts(block, size).iter().all(|b| *b == fill));
                            heap.free(block);
                        }
                    }
                    _ => {}
                }
                assert_eq!(heap.blocks, live.len() as u64);
            }
            live.iter().for_each(|(block, ..)| unsafe { heap.free(*block) });
            assert_eq!(heap.bytes, 0);
            heap.check().unwrap();
        }
    }

    #[test]
    fn mistakes_are_found() {
        let mut heap = Heap::default();
        heap.watch();
        let (a, b, c) = (heap.alloc(40).unwrap(), heap.alloc(40).unwrap(), heap.alloc(100_000).unwrap());
        unsafe {
            heap.free(a);
            heap.free(a);
            heap.free(c);
            c.add(7).write(1);
        }
        let _still_used = b;
        let mistakes = heap.check().unwrap_err();
        for part in ["freed twice", "byte 7 of a block of 100000", "1 blocks"] {
            assert!(mistakes.contains(part), "{mistakes}");
        }
    }

    #[test]
    fn limits_and_failures() {
        let mut heap = Heap::default();
        heap.limit = 1100;
        let block = heap.alloc(900).unwrap();
        assert!(heap.alloc(200).is_none() && heap.alloc(100_000).is_none());
        assert!(heap.alloc(usize::MAX).is_none() && heap.alloc(usize::MAX - 40).is_none());
        unsafe { assert!(heap.grow(block, 900, 50_000).is_none()) };
        heap.fail_after = 1;
        let other = heap.alloc(8).unwrap();
        assert!(heap.alloc(8).is_none() && heap.alloc(8).is_none());
        unsafe {
            heap.free(block);
            heap.free(other);
        }
        heap.check().unwrap();
    }
}
