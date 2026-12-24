//! What a run of native code has: its limits, its host and its error. Generated code sees the first four cells, and everything else only
//! through the functions of `abi`.
use crate::border::Held;
use crate::errors::Fault;
use crate::heap::Heap;
use crate::layout::{Ty, Types};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::{Error, Host, Span};
use tanda_ir::Place;

/// The same as `tanda_vm::Limits`, which this crate does not know.
#[derive(Debug, Clone)]
pub struct Limits {
    pub seconds: u64,
    pub items: usize,
    pub depth: usize,
    pub bytes: usize,
    pub steps: u64,
}

/// What the lowering writes down for the runtime. The numbers in the code are positions in these lists.
#[derive(Debug, Clone, Default)]
pub struct Tables {
    pub types: Types,
    pub calls: Vec<Call>,
    pub checks: Vec<Check>,
}

/// One place in the program where a builtin is called.
#[derive(Debug, Clone)]
pub struct Call {
    /// Position in `tanda_core::builtins::ALL`
    pub id: u16,
    /// Its type arguments, as in the hir
    pub types: Vec<tanda_core::Type>,
    /// The arguments side by side, from `Types::add_fields`, without the place that it changes
    pub args: Ty,
    /// The type of the place that it changes
    pub place: Option<Ty>,
    pub result: Ty,
}

/// A condition of `assert`, `requires` or `ensures`.
#[derive(Debug, Clone)]
pub struct Check {
    /// R005, R006 or R007
    pub code: &'static str,
    pub text: String,
    /// The type of both sides, when it is a comparison that shows them
    pub sides: Option<Ty>,
}

/// The first four cells are those of `tanda_ir::context`, and a test compares them.
#[repr(C)]
pub struct Context<'a> {
    pub out: u64,
    pub fuel: u64,
    pub room: u64,
    pub place: u64,
    /// Steps that the limit allows after those in `fuel`
    pub rest: u64,
    pub until: Option<Instant>,
    pub limits: &'a Limits,
    pub tables: &'a Tables,
    pub host: &'a dyn Host,
    /// Without a span: `place` has it
    pub error: Option<Error>,
    /// The error of a function that cannot fail. Whoever looks at the clock or catches an error next gives it.
    pub pending: Option<Error>,
    /// All objects of this run. They are gone with it.
    pub heap: Heap,
    /// Function values that crossed to `tanda_core::Value`
    pub held: Held,
    /// Makes the hash of keys another one in each run, because they come from files and the network
    pub seeds: [u64; 2],
    /// The names of the fields of each record that crossed to a `Value`, by type
    pub names: Vec<Option<Arc<[Arc<str>]>>>,
    /// The texts of one ASCII character. They are made at the first use, belong to nobody and are not counted.
    pub chars: Vec<[u64; 5]>,
}

impl<'a> Context<'a> {
    /// For one run. The clock starts here.
    pub fn new(limits: &'a Limits, tables: &'a Tables, host: &'a dyn Host) -> Self {
        let fuel = limits.steps.min(crate::limits::MARK);
        let until = Instant::now().checked_add(Duration::from_secs(limits.seconds));
        let (room, rest) = (limits.depth as u64, limits.steps - fuel);
        let state = RandomState::new();
        // An odd factor, so that no key makes it 0 on purpose or by accident.
        let seeds = [state.hash_one(1u8), state.hash_one(2u8) | 1];
        Context {
            out: 0,
            fuel,
            room,
            place: 0,
            rest,
            until,
            limits,
            tables,
            host,
            error: None,
            pending: None,
            heap: Heap::default(),
            held: Held::default(),
            seeds,
            names: vec![],
            chars: vec![],
        }
    }

    /// To be called when a run is over and its result was read and released: whether every object was freed. A mistake here is one of the
    /// lowering, of a pass or of the runtime, and never of the program. The memory goes back to the system in any case.
    pub fn check_memory(&mut self) -> Result<(), String> {
        self.let_go();
        self.heap.check()
    }

    /// The most items in a list or map
    pub fn items(&self) -> usize {
        self.limits.items.min(i64::MAX as usize)
    }

    pub fn fits_items(&self, items: usize) -> Result<(), Fault> {
        if items > self.limits.items {
            return Err(crate::words::too_large(self.limits.items));
        }
        Ok(())
    }

    pub fn fits_bytes(&self, bytes: usize) -> Result<(), Fault> {
        if bytes > self.limits.bytes {
            return Err(crate::words::too_long(self.limits.bytes));
        }
        Ok(())
    }

    /// The steps that were counted so far. When the limit was passed, this is the limit.
    pub fn used(&self) -> u64 {
        self.limits.steps - self.fuel - self.rest
    }

    /// Puts an error on its way. Gives the word that a function which failed returns.
    pub fn raise(&mut self, error: Error) -> u64 {
        self.place = error.span.map_or(0, |s| Place { start: s.start, end: s.end }.cell());
        self.error = Some(error);
        1
    }

    /// The error of a function that failed, with its place.
    pub fn take_error(&mut self) -> Error {
        let mut error = self.error.take().unwrap_or_else(|| Error::new("R009", "a mistake of tanda itself: an error without words"));
        error.span = Place::from_cell(self.place).map(|p| Span { start: p.start, end: p.end });
        self.place = 0;
        error
    }
}
