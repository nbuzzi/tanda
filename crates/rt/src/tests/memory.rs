//! The allocator against a simple model of what it should do, also when the system has no more memory. Miri can run these too.
use super::Checks;
use crate::memory::system::{ALL, OUT};
use crate::memory::{Memory, FIRST, LAST, SIZES, STEP};
use std::collections::BTreeMap;

/// Which bytes are looked at. Miri is slow, so it gets only some, and fewer steps everywhere.
const STRIDE: usize = if cfg!(miri) { 29 } else { 1 };
/// The largest small block
const SMALL: usize = SIZES * STEP;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
    /// Mostly around the borders of sizes, and sometimes large
    fn size(&mut self) -> usize {
        match self.below(8) {
            0..=3 => (self.below(SIZES + 2) * STEP + self.below(3)).saturating_sub(1).max(1),
            4 | 5 => 16 + self.below(80),
            6 => SMALL - 4 + self.below(9),
            _ => 1 + self.below(if cfg!(miri) { 3000 } else { 100_000 }),
        }
    }
}

struct Block {
    p: *mut u8,
    size: usize,
    /// What its bytes are made from
    mark: usize,
}

/// Knows every block in use. All calls go through this, which checks what they do.
struct Model {
    memory: Memory,
    used: Vec<Block>,
    /// Where each one begins, and where it ends
    places: BTreeMap<usize, usize>,
    marks: usize,
}

fn byte(mark: usize, i: usize) -> u8 {
    (mark * 31 + i * 7 + i / 256) as u8
}

impl Model {
    fn new(keep: bool) -> Model {
        let memory = Memory::new(&Checks { keep, fail_at: None });
        Model { memory, used: vec![], places: BTreeMap::new(), marks: 0 }
    }
    /// A block that it just got, whose first `old` bytes have to be those of `mark`
    fn add(&mut self, p: *mut u8, size: usize, old: Option<(usize, usize)>) {
        let at = p as usize;
        assert_eq!(at % 16, 0, "{size} bytes at {at:x}");
        let before = self.places.range(..at + size.max(1)).next_back();
        assert!(before.is_none_or(|(_, end)| *end <= at), "{size} bytes at {at:x} are in {before:x?}");
        self.places.insert(at, at + size);
        if let Some((mark, n)) = old {
            Model::check(p, mark, n.min(size));
        }
        self.marks += 1;
        // All of it, so that Miri knows when it is too much
        unsafe { std::ptr::write_bytes(p, 0, size) };
        (0..size).step_by(STRIDE).for_each(|i| unsafe { p.add(i).write(byte(self.marks, i)) });
        self.used.push(Block { p, size, mark: self.marks });
        self.counts();
    }
    fn check(p: *mut u8, mark: usize, n: usize) {
        let wrong = (0..n).step_by(STRIDE).find(|i| unsafe { p.add(*i).read() } != byte(mark, *i));
        assert_eq!(wrong, None, "a byte of {n} at {p:?} changed");
    }
    fn counts(&self) {
        assert_eq!(self.memory.blocks(), self.used.len());
        assert_eq!(self.memory.bytes(), self.used.iter().map(|b| b.size).sum::<usize>());
    }
    fn alloc(&mut self, size: usize) -> bool {
        let p = self.memory.alloc(size);
        if p.is_null() {
            self.counts();
            return false;
        }
        self.add(p, size, None);
        true
    }
    fn resize(&mut self, i: usize, size: usize) -> bool {
        let Block { p, size: old, mark } = self.used[i];
        let to = unsafe { self.memory.resize(p, old, size) };
        if to.is_null() {
            Model::check(p, mark, old);
            self.counts();
            return false;
        }
        self.used.swap_remove(i);
        self.places.remove(&(p as usize));
        self.add(to, size, Some((mark, old)));
        true
    }
    fn free(&mut self, i: usize) {
        let Block { p, size, mark } = self.used.swap_remove(i);
        Model::check(p, mark, size);
        self.places.remove(&(p as usize));
        unsafe { self.memory.free(p, size) };
        self.counts();
    }
    /// One of the three. False when there was no memory.
    fn step(&mut self, random: &mut Random, most: usize) -> bool {
        let n = self.used.len();
        match random.below(if n < most { 8 } else { 4 }) {
            _ if n == 0 => self.alloc(random.size()),
            0 | 1 => self.resize(random.below(n), random.size()),
            2 | 3 => {
                self.free(random.below(n));
                true
            }
            _ => self.alloc(random.size()),
        }
    }
    fn end(mut self) {
        while !self.used.is_empty() {
            self.free(self.used.len() - 1);
        }
        assert_eq!(self.memory.end(false), None);
        drop(self.memory);
        assert_eq!(OUT.get(), 0);
    }
}

fn times(all: usize, miri: usize) -> usize {
    if cfg!(miri) {
        miri
    } else {
        all
    }
}

#[test]
fn random_sequences() {
    for seed in 0..times(12, 4) as u64 {
        let (mut random, mut model) = (Random(seed), Model::new(seed % 4 == 3));
        let most = [5, 100, 1000][seed as usize % 3];
        for _ in 0..times(3000, 80) {
            assert!(model.step(&mut random, most));
        }
        model.end();
    }
}

/// The system has less and less, and then enough again.
#[test]
fn random_sequences_without_memory() {
    let mut refused = 0;
    for seed in 0..times(12, 4) as u64 {
        let (mut random, mut model) = (Random(seed), Model::new(seed % 4 == 3));
        for _ in 0..times(100, 5) {
            ALL.set(random.below(times(400_000, 40_000)));
            refused += (0..30).filter(|_| !model.step(&mut random, 500)).count();
        }
        ALL.set(usize::MAX);
        assert!((0..100).all(|_| model.step(&mut random, 500)));
        model.end();
    }
    assert!(refused > 100, "{refused}");
}

#[test]
fn every_size_around_the_borders() {
    let mut model = Model::new(false);
    for size in 0..=SMALL + 3 * STEP {
        if cfg!(miri) && size > 40 && (1..STEP - 1).contains(&(size % STEP)) {
            continue;
        }
        assert!(model.alloc(size) && model.alloc(size));
        model.free(model.used.len() - 2);
    }
    model.end();
    // From each border to each other one, and one more or less
    let mut model = Model::new(false);
    let near = |k: usize| [k * STEP - 1, k * STEP, k * STEP + 1];
    let steps: Vec<_> = [1, 2, 3, 7, SIZES - 1, SIZES, SIZES + 1, 200].into_iter().flat_map(near).collect();
    for from in &steps {
        for to in &steps {
            assert!(model.alloc(*from) && model.resize(model.used.len() - 1, *to));
            if model.used.len() > 9 {
                model.free(4);
            }
        }
    }
    model.end();
}

/// Blocks of one size, until several chunks were full. What is left of a chunk is used too.
#[test]
fn every_size_at_the_end_of_a_chunk() {
    for k in 1..=SIZES {
        if cfg!(miri) && ![1, 3, 37, SIZES].contains(&k) {
            continue;
        }
        let (memory, size) = (Memory::new(&Checks::default()), k * STEP);
        let (mut blocks, mut chunks) = (vec![], 0);
        while chunks < 3 {
            let before = OUT.get();
            let p = memory.alloc(size);
            chunks += usize::from(OUT.get() != before);
            // The last byte too: Miri knows where a chunk ends.
            unsafe { std::ptr::write_bytes(p, k as u8, size) };
            blocks.push(p as usize);
        }
        assert_eq!(OUT.get(), 7 * FIRST);
        // All but the head and less than one block, in the two that are full
        assert_eq!(blocks.len() - 1, (FIRST - STEP) / size + (2 * FIRST - STEP) / size, "{size}");
        let rest = (2 * FIRST - STEP) % size;
        if rest > 0 {
            let p = memory.alloc(rest) as usize;
            assert!(!blocks.contains(&p) && OUT.get() == 7 * FIRST);
            blocks.push(p);
        }
        blocks.sort_unstable();
        assert!(blocks.windows(2).all(|two| two[0] < two[1]));
        assert_eq!(memory.blocks(), blocks.len());
        drop(memory);
        assert_eq!(OUT.get(), 0);
    }
}

#[test]
fn chunks_grow_up_to_a_limit() {
    let memory = Memory::new(&Checks::default());
    assert_eq!(OUT.get(), 0, "something was taken before the first request");
    let (mut sizes, mut before) = (vec![], 0);
    for _ in 0..times(5000, 300) {
        assert!(!memory.alloc(SMALL).is_null());
        if OUT.get() != before {
            sizes.push(OUT.get() - before);
            before = OUT.get();
        }
    }
    assert_eq!(sizes[0], FIRST);
    assert!(sizes.windows(2).all(|two| two[1] == (2 * two[0]).min(LAST)), "{sizes:?}");
    assert!(cfg!(miri) || sizes[sizes.len() - 2..] == [LAST, LAST]);
    // When there is not enough for one more of these, a small one does it.
    ALL.set(before + FIRST);
    while OUT.get() == before {
        assert!(!memory.alloc(SMALL).is_null());
    }
    assert_eq!(OUT.get(), before + FIRST);
    while !memory.alloc(STEP).is_null() {}
    ALL.set(usize::MAX);
    assert!(!memory.alloc(STEP).is_null());
}

/// What is freed is used again, and a block stays where it is when it can.
#[test]
fn the_same_memory_again() {
    let memory = Memory::new(&Checks::default());
    let p = memory.alloc(33);
    unsafe {
        assert_eq!(memory.resize(p, 33, 48), p);
        assert_eq!((memory.blocks(), memory.bytes()), (1, 48));
        memory.free(p, 48);
        for i in 0..times(100_000, 100) {
            let again = memory.alloc(33 + i % 16);
            assert_eq!(again, p);
            memory.free(again, 33 + i % 16);
        }
    }
    assert_eq!((memory.blocks(), memory.bytes(), OUT.get()), (0, 0, FIRST));
}

#[test]
fn too_much_is_refused() {
    let memory = Memory::new(&Checks::default());
    let (small, large) = (memory.alloc(40), memory.alloc(5000));
    for size in [usize::MAX, usize::MAX - 20, isize::MAX as usize, isize::MAX as usize - 40] {
        assert!(memory.alloc(size).is_null());
        assert!(unsafe { memory.resize(small, 40, size) }.is_null());
        assert!(unsafe { memory.resize(large, 5000, size) }.is_null());
    }
    assert_eq!((memory.blocks(), memory.bytes()), (2, 5040));
}

/// As after an error, when nobody frees what is in use, with the test modes and without them
#[test]
fn everything_goes_back_at_the_end() {
    for keep in [false, true] {
        let mut model = Model::new(keep);
        let mut random = Random(7);
        for _ in 0..times(3000, 80) {
            assert!(model.step(&mut random, 300));
        }
        let said = format!("{} blocks with {} bytes were not freed", model.memory.blocks(), model.memory.bytes());
        assert_eq!(model.memory.end(false), Some(said));
        assert_eq!(model.memory.end(true), None);
        assert!(OUT.get() > 0);
        drop(model.memory);
        assert_eq!(OUT.get(), 0);
    }
}

#[test]
fn the_nth_request_fails() {
    let memory = Memory::new(&Checks { keep: false, fail_at: Some(3) });
    let (a, b) = (memory.alloc(40), memory.alloc(5000));
    assert!(!a.is_null() && !b.is_null());
    assert!(memory.alloc(40).is_null() && memory.alloc(5000).is_null());
    unsafe {
        memory.free(a, 40);
        memory.free(b, 5000);
    }
    assert_eq!((memory.blocks(), memory.bytes(), memory.end(false)), (0, 0, None));
}
