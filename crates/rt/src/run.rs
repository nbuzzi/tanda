//! One run: the context that compiled code sees, what the runtime keeps beside it, the limits, and how a run begins and ends.
use crate::heap::Heap;
use crate::memory::Checks;
use crate::table::FUNCTIONS;
use crate::value::{error, too_long, Fault};
use std::cell::{Cell, OnceCell, RefCell};
use std::panic::resume_unwind;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::types::Shape;
use tanda_core::value::Measure;
use tanda_core::{Error, Host, Span, Value};
use tanda_ir::abi::{Function, AREA, DEPTH, FUNCTIONS as FUNCTIONS_AT, LEFT, RUNTIME, STACK_END};
use tanda_ir::{Module, Site};
use tanda_layout::Tables;

/// When one of these is passed the program stops with R009, which `try` does not catch. They mean the same as in the interpreter.
#[derive(Debug, Clone)]
pub struct Limits {
    pub seconds: u64,
    /// Values in one list or map
    pub items: usize,
    /// Calls inside of each other
    pub depth: usize,
    /// One text or data
    pub bytes: usize,
    /// SPEC.md, section 7, says what counts. `u64::MAX` is no limit.
    pub steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { seconds: 60, items: 10_000_000, depth: 1000, bytes: 256 << 20, steps: u64::MAX }
    }
}

/// Steps between two looks at the clock. The count of steps never shows it.
const LOOK: u64 = 1 << 14;
/// A result with more levels than this could not be shown or freed by the caller.
const MAX_RESULT: usize = 300;

/// What compiled code reads and writes. `area` follows it, with as many words as the module needs.
#[repr(C)]
pub struct Context {
    pub left: i64,
    pub depth: i64,
    pub stack_end: usize,
    functions: *const Function,
    runtime: *const Runtime<'static>,
}

const _: () = {
    assert!(std::mem::offset_of!(Context, left) == LEFT as usize);
    assert!(std::mem::offset_of!(Context, depth) == DEPTH as usize);
    assert!(std::mem::offset_of!(Context, stack_end) == STACK_END as usize);
    assert!(std::mem::offset_of!(Context, functions) == FUNCTIONS_AT as usize);
    assert!(std::mem::offset_of!(Context, runtime) == RUNTIME as usize);
    assert!(size_of::<Context>() == AREA as usize);
};
/// In words
const HEADER: usize = AREA as usize / 8;

/// Everything that does not concern compiled code. It is only read through shared references, because freeing a value can come back here
/// while something else is being done.
pub struct Runtime<'a> {
    pub heap: Heap,
    pub tables: &'a Tables,
    pub sites: &'a [Site],
    pub host: &'a dyn Host,
    pub limits: Limits,
    until: Option<Instant>,
    /// Steps that the limit allows after those in `left`
    rest: Cell<u64>,
    error: RefCell<Option<Fault>>,
    /// Constants that were asked for, with one reference that stays here
    constants: Vec<OnceCell<Vec<u64>>>,
    names: Vec<OnceCell<Arc<[Arc<str>]>>>,
    pub calls: Vec<crate::call::Ready>,
    /// Work that costs no steps, in the size of a step, since somebody asked last
    work: Cell<usize>,
    /// Functions in a value that is made now are only marks, because it leaves the run.
    pub leaves: Cell<bool>,
    /// The stack of who entered compiled code, to go back there at once. 0 when there is none.
    #[cfg(target_arch = "x86_64")]
    back: Cell<u64>,
    /// Code was left in this way, so blocks are still there that nobody can reach.
    broken: Cell<bool>,
    text: RefCell<String>,
    /// Values that went between the form of compiled code and that of the interpreter
    #[cfg(test)]
    pub converted: Cell<usize>,
}

impl Runtime<'_> {
    pub fn worked(&self, work: usize) {
        self.work.set(self.work.get() + work);
    }

    /// The names of the fields of a record, shared by all records of this type
    pub fn names(&self, ty: u32, shape: &Shape) -> Arc<[Arc<str>]> {
        self.names[ty as usize].get_or_init(|| shape.fields.iter().map(|(name, _)| name.clone()).collect()).clone()
    }

    /// The components of a constant. They belong to the runtime.
    pub fn constant(&self, id: u32) -> Result<&[u64], Fault> {
        let place = &self.constants[id as usize];
        if place.get().is_none() {
            let (value, ty) = &self.tables.constants[id as usize];
            let words = self.words_of(*ty, value)?;
            place.get_or_init(|| words);
        }
        Ok(place.get().map_or(&[], |words| words))
    }
}

/// A run, as a function of the runtime sees it
pub struct Rt<'r> {
    context: *mut Context,
    pub run: &'r Runtime<'r>,
}

impl<'r> Rt<'r> {
    /// # Safety
    /// It is the context of a `Run` that is there for as long as this is used.
    pub unsafe fn of(context: *mut u8) -> Rt<'r> {
        let context = context.cast::<Context>();
        Rt { context, run: &*(*context).runtime.cast() }
    }

    /// These many words of the area
    pub fn area(&self, n: usize) -> &[u64] {
        // SAFETY: `Module::area` counts the arguments and results of every call.
        unsafe { std::slice::from_raw_parts(self.context.add(1).cast(), n) }
    }

    /// Results for compiled code
    pub fn put(&self, at: usize, words: &[u64]) {
        // SAFETY: as above. Nobody has a slice of it here: what is read from the area is copied first.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), self.context.add(1).cast::<u64>().add(at), words.len()) }
    }

    fn left(&self) -> i64 {
        // SAFETY: the context is there.
        unsafe { (*self.context).left }
    }

    fn set_left(&self, left: u64) {
        // SAFETY: as above.
        unsafe { (*self.context).left = left as i64 }
    }

    // Steps

    /// `step n` took `left` below 0: the end of the budget, or time to look at the clock.
    pub fn look_after(&self, n: u64) -> Result<(), Fault> {
        // What there was before those. It never fits only when nobody called `step`.
        let left = self.left().wrapping_add(n as i64).max(0) as u64;
        self.set_left(left);
        if n > left.saturating_add(self.run.rest.get()) {
            return self.pay(n as usize);
        }
        self.look()?;
        self.pay(n as usize)
    }

    /// Looks at the clock, and decides when to do it again.
    pub fn look(&self) -> Result<(), Fault> {
        let all = self.left().max(0) as u64 + self.run.rest.get();
        let left = all.min(LOOK);
        self.set_left(left);
        self.run.rest.set(all - left);
        if self.run.until.is_some_and(|until| Instant::now() >= until) {
            return Err(error("R009", format!("it took more than {} s", self.run.limits.seconds)));
        }
        Ok(())
    }

    /// Counts these steps.
    pub fn pay(&self, steps: usize) -> Result<(), Fault> {
        let (steps, left) = (steps as u64, self.left().max(0) as u64);
        if steps <= left {
            self.set_left(left - steps);
            return Ok(());
        }
        let all = left + self.run.rest.get();
        self.set_left(0);
        self.run.rest.set(all.saturating_sub(steps));
        if steps > all {
            return Err(error("R009", format!("more than {} steps", self.run.limits.steps)));
        }
        Ok(())
    }

    /// Work that does not count, because it only comes from how this runtime does it. The clock is looked at sooner.
    pub fn hurry(&self, work: usize) {
        let left = self.left().max(0) as u64;
        let work = left.min((work + self.run.work.take()) as u64);
        self.set_left(left - work);
        self.run.rest.set(self.run.rest.get() + work);
    }

    pub fn used(&self) -> u64 {
        self.run.limits.steps - (self.left().max(0) as u64) - self.run.rest.get()
    }

    // Errors

    /// Keeps the error until `catch` or the end asks for it. It gets this place when it has none.
    pub fn record(&self, mut error: Fault, site: Option<u64>) {
        if error.span.is_none() {
            let site = site.and_then(|site| self.run.sites.get(site as usize));
            error.span = site.map(|s| Span { start: s.start, end: s.end });
        }
        *self.run.error.borrow_mut() = Some(error);
    }

    pub fn take_error(&self) -> Option<Fault> {
        self.run.error.borrow_mut().take()
    }

    /// Ends the run from inside of a function that has no status. The error was recorded.
    pub fn leave(&self) -> ! {
        self.run.broken.set(true);
        #[cfg(target_arch = "x86_64")]
        if self.run.back.get() != 0 {
            // SAFETY: `enter` is waiting there. Between it and here is compiled code, which has nothing that has to be ended, and the
            // function of the table that calls this, which has given back everything.
            unsafe { crate::enter::leave(self.run.back.get()) }
        }
        resume_unwind(Box::new(Left))
    }

    /// The text that parts are put together in. Its space is used again.
    pub fn scratch(&self) -> String {
        let mut text = self.run.text.take();
        text.clear();
        text
    }

    pub fn put_scratch(&self, text: String) {
        if text.capacity() < 1 << 20 {
            *self.run.text.borrow_mut() = text;
        }
    }

    pub fn short_enough(&self, bytes: usize) -> Result<(), Fault> {
        if bytes > self.run.limits.bytes {
            return Err(too_long(self.run.limits.bytes));
        }
        Ok(())
    }
}

/// What unwinds through an interpreter of the IR when a function without a status cannot go on
pub struct Left;

/// Everything that one run needs. `enter`, or an interpreter of the IR, runs the program once, and `end` gives what came out of it.
pub struct Run<'a> {
    /// The context, and the area after it
    words: Vec<u64>,
    runtime: Box<Runtime<'a>>,
}

impl<'a> Run<'a> {
    pub fn new(module: &'a Module, tables: &'a Tables, host: &'a dyn Host, limits: &Limits, checks: &Checks) -> Run<'a> {
        let left = limits.steps.min(LOOK);
        let runtime = Box::new(Runtime {
            heap: Heap::new(module, checks, limits.items),
            tables,
            sites: &module.sites,
            host,
            limits: limits.clone(),
            until: Instant::now().checked_add(Duration::from_secs(limits.seconds)),
            rest: Cell::new(limits.steps - left),
            error: RefCell::new(None),
            constants: tables.constants.iter().map(|_| OnceCell::new()).collect(),
            names: tables.types.list.iter().map(|_| OnceCell::new()).collect(),
            calls: tables.calls.iter().map(crate::call::Ready::new).collect(),
            work: Cell::new(0),
            leaves: Cell::new(false),
            #[cfg(target_arch = "x86_64")]
            back: Cell::new(0),
            broken: Cell::new(false),
            text: RefCell::default(),
            #[cfg(test)]
            converted: Cell::new(0),
        });
        let mut run = Run { words: vec![0; HEADER + module.area()], runtime };
        let context = Context {
            left: left as i64,
            depth: i64::try_from(limits.depth).unwrap_or(i64::MAX),
            stack_end: 0,
            functions: FUNCTIONS.as_ptr(),
            runtime: std::ptr::from_ref(&*run.runtime).cast(),
        };
        // SAFETY: there are enough words, and a context has no stricter alignment.
        unsafe { run.words.as_mut_ptr().cast::<Context>().write(context) };
        run
    }

    /// The address that compiled code gets. It stays the same until `end`.
    pub fn context(&mut self) -> *mut u8 {
        self.words.as_mut_ptr().cast()
    }

    /// `enter` of the program refuses a call when the stack is below this address.
    pub fn set_stack_end(&mut self, address: usize) {
        // SAFETY: the context is there.
        unsafe { (*self.context().cast::<Context>()).stack_end = address }
    }

    /// Runs the stub of an exported function: compiled code. Gives its status.
    ///
    /// # Safety
    /// It is the address of code that keeps to docs/ir.md, for the module of this run.
    #[cfg(target_arch = "x86_64")]
    pub unsafe fn enter(&mut self, stub: *const u8) -> u64 {
        let context = self.context();
        let status = crate::enter::enter(stub, context, self.runtime.back.as_ptr());
        self.runtime.back.set(0);
        status
    }

    /// The components of the result, for an interpreter of the IR, which does not leave them in the area
    pub fn set_results(&mut self, words: &[u64]) {
        self.words[HEADER..HEADER + words.len()].copy_from_slice(words);
    }

    /// The result, whose components stand in the area and have this type, or the error, and the steps that were taken. Whatever the test
    /// modes found is an error too.
    pub fn end(mut self, status: u64, ty: u32) -> (Result<Value, Error>, u64) {
        // SAFETY: the context of this run
        let rt = unsafe { Rt::of(self.context()) };
        let steps = rt.used();
        let result = if status == 0 {
            let words = rt.area(self.runtime.parts(ty).len()).to_vec();
            self.runtime.leaves.set(true);
            // SAFETY: the program ended well, so this is its result.
            let value = unsafe { self.runtime.to_value(ty, &words) };
            self.runtime.leaves.set(false);
            // SAFETY: as above.
            unsafe { self.runtime.release_words(self.runtime.parts(ty), &words) };
            if Measure::default().of(&value, MAX_RESULT).is_none() {
                Err(Error::new("R009", format!("the result is nested more than {MAX_RESULT} levels")))
            } else {
                Ok(value)
            }
        } else {
            Err(rt.take_error().map_or_else(|| Error::new("R009", "a mistake of tanda itself: an error that nobody told"), |e| *e))
        };
        for (words, (_, ty)) in self.runtime.constants.iter().zip(&self.runtime.tables.constants) {
            if let Some(words) = words.get() {
                // SAFETY: this reference was kept for the runtime.
                unsafe { self.runtime.release_words(self.runtime.parts(*ty), words) };
            }
        }
        let wrong = self.runtime.heap.memory.end(self.runtime.broken.get());
        match wrong {
            Some(wrong) if cfg!(any(debug_assertions, feature = "checks")) => {
                (Err(Error::new("R009", format!("a mistake of tanda itself: {wrong}"))), steps)
            }
            _ => (result, steps),
        }
    }

    #[cfg(test)]
    pub fn runtime(&self) -> &Runtime<'a> {
        &self.runtime
    }

    #[cfg(test)]
    pub fn rt(&mut self) -> Rt<'_> {
        // SAFETY: the context of this run
        unsafe { Rt::of(self.context()) }
    }

    /// Blocks and bytes that are in use
    pub fn in_use(&self) -> (usize, usize) {
        (self.runtime.heap.memory.blocks(), self.runtime.heap.memory.bytes())
    }
}
