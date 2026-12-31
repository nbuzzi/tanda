//! The machine: one loop that runs instructions. Calls of the program do not call this function again, only `par_map` does.
use crate::code::*;
use crate::shared::ARGS;
use crate::values::*;
use crate::Limits;
use std::fmt::Write;
use std::mem::{forget, replace, take};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use tanda_core::ast::BinOp;
use tanda_core::builtins::{self, Cost};
use tanda_core::clock::{self, Instant};
use tanda_core::value::keeps_to;
use tanda_core::{Host, Value};
use tanda_std::Lib;

/// Steps between two looks at the clock. SPEC.md, section 7, says what a step is. The count depends only on the program and its data,
/// so what this machine does in its own way, such as copying a value that is shared, never counts: it only brings the next look closer.
const LOOK: u64 = 4096;

pub struct Vm<'a> {
    pub code: &'a Code,
    pub host: &'a dyn Host,
    pub limits: &'a Limits,
    pub until: Option<Instant>,
    /// Calls that are open around this run, with its own when it is one of `par_map`
    pub depth: usize,
    /// It has only this thread: it already is one of several, or the caller wants no others
    worker: bool,
    /// How many `par_map` may still run inside of each other. Each of them takes room on the stack of the thread.
    pub maps: usize,
    /// It runs the function of a `par_map`
    pub inside: bool,
    /// Steps until the next look at the clock
    left: u64,
    /// Steps that the limit allows after those
    rest: u64,
    /// A part of a chain of `+` was too much, and the parts of the chain from this one on are not counted yet.
    owes: bool,
    /// Where the key was that a map was last asked for, for the instruction that puts a new value there right after
    hint: usize,
    /// Behind the last instruction that may take long. When its time is over, this is all that is left to know where that was.
    at: usize,
    pub text: String,
    /// Optional debugger watcher. Always `None` during normal runs.
    /// Wrapped in a `Mutex` only so `&Vm` stays `Sync` for `parallel.rs`; accessed lock-free via `get_mut()`.
    pub watch: Option<std::sync::Mutex<&'a mut (dyn Watch + Send)>>,
    /// Last stop point hit in the current frame (for call stack display).
    last_stop: Option<u32>,
    pub(crate) websockets: std::collections::HashMap<u64, crate::web::WsState>,
    pub(crate) ws_rooms: std::collections::HashMap<Arc<str>, std::collections::HashSet<u64>>,
    /// Connections that are over, with what is still to be sent to them
    pub(crate) ws_leaving: Vec<(Value, crate::web::Outbox)>,
    pub(crate) next_ws: u64,
    /// The requests that are being answered
    pub(crate) way: crate::way::Way,
    /// The sites whose pages may use this server, from `web_allow_origin`
    pub(crate) origins: Vec<String>,
    /// The output said how to let another site in.
    pub(crate) told_origin: bool,
    /// The parts of a page that come later
    pub(crate) later: crate::parts::Later,
    /// The parts of pages that `html_cached` keeps
    pub(crate) cache: crate::parts::Cache,
}

/// What the debugger tells the VM to do after pausing at a stop point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Go,
    End,
}

/// One local variable visible at a debug stop point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugVar {
    pub name: String,
    pub type_name: String,
    pub value_text: String,
}

/// One call frame in the debug stack trace (innermost first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugFrame {
    pub fn_name: String,
    pub line: usize,
    pub column: usize,
    pub vars: Vec<DebugVar>,
}

/// Snapshot passed to `Watch::stop`.
#[derive(Debug, Clone)]
pub struct DebugState {
    pub stop: u32,
    pub line: usize,
    pub column: usize,
    pub depth: usize,
    pub frames: Vec<DebugFrame>,
}

/// Callback invoked at every `Op::Stop` instruction when debugging.
pub trait Watch {
    fn stop(&mut self, at: u32, state: &DebugState) -> Next;
}

struct Frame<'a> {
    proto: &'a Proto,
    /// The instruction after the call
    next: *const Op,
    base: usize,
    d: R,
    /// The register that gets the result owns no memory, and the function that was called cannot reach it
    plain: bool,
    last_stop: Option<u32>,
}

/// An open `try`, or an open transaction of a database, which only ends when an error comes by
struct Handler {
    frames: usize,
    d: R,
    to: usize,
    save: usize,
    transaction: Option<Value>,
}

/// The open `try` and transactions of a run. When the time ends inside of one operation, the run is left by unwinding, and nothing else
/// would end its transactions: the database would stay locked for the requests that come after.
struct Trys<'a> {
    open: Vec<Handler>,
    host: &'a dyn Host,
}

impl Drop for Trys<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for tx in std::mem::take(&mut self.open).into_iter().rev().filter_map(|h| h.transaction) {
                let _ = clock::paused(|| self.host.call("db.rollback", &[tx], &[]));
            }
        }
    }
}

/// Snapshot of a call frame while a WebSocket handler fiber waits for `ws.recv()`.
pub(crate) struct SavedFrame {
    proto_idx: u32,
    next_pc: usize,
    base: usize,
    d: R,
    plain: bool,
    last_stop: Option<u32>,
}

/// Snapshot of an active `try` handler while a WebSocket handler fiber waits for `ws.recv()`.
pub(crate) struct SavedHandler {
    frames: usize,
    d: R,
    to: usize,
    save: usize,
    transaction: Option<Value>,
}

/// Complete VM execution state suspended at an `Op::WsRecv`.
pub(crate) struct Suspended {
    proto_idx: u32,
    pc: usize,
    base: usize,
    d: R,
    last_stop: Option<u32>,
    frames: Vec<SavedFrame>,
    trys: Vec<SavedHandler>,
}

/// Result of running a frame with optional cooperative yielding at `ws.recv()`.
pub(crate) enum RunOutcome {
    Done(Value),
    YieldedWs { state: Suspended },
}

fn proto_index(code: &Code, proto: &Proto) -> u32 {
    let base = code.protos.as_ptr() as usize;
    let cur = proto as *const Proto as usize;
    ((cur - base) / size_of::<Proto>()) as u32
}

impl<'a> Vm<'a> {
    pub fn new(code: &'a Code, host: &'a dyn Host, limits: &'a Limits, until: Option<Instant>) -> Self {
        let left = limits.steps.min(LOOK);
        Vm {
            code,
            host,
            limits,
            until,
            depth: 0,
            worker: false,
            maps: usize::MAX,
            inside: false,
            left,
            rest: limits.steps - left,
            owes: false,
            hint: usize::MAX,
            at: 1,
            text: String::new(),
            watch: None,
            last_stop: None,
            websockets: std::collections::HashMap::new(),
            ws_rooms: std::collections::HashMap::new(),
            origins: Vec::new(),
            told_origin: false,
            ws_leaving: Vec::new(),
            later: Default::default(),
            cache: Default::default(),
            next_ws: 1,
            way: crate::way::Way::default(),
        }
    }

    /// From here on it starts no threads, and lets this many `par_map` run inside of each other.
    pub fn alone(&mut self, maps: usize) {
        self.worker = true;
        self.maps = maps;
    }

    /// Whether a `par_map` that begins now takes one item after the other: inside of another one it always does, also when that one has no
    /// threads itself.
    pub fn is_alone(&self) -> bool {
        self.worker || self.inside
    }

    /// The steps that were counted so far. When the limit was passed, this is the limit.
    pub fn used(&self) -> u64 {
        self.limits.steps - self.left - self.rest
    }

    /// No step is left of the limit.
    pub fn is_spent(&self) -> bool {
        self.left + self.rest == 0
    }

    pub fn look(&mut self) -> Result<(), Fault> {
        let all = self.left + self.rest;
        self.left = all.min(LOOK);
        self.rest = all - self.left;
        if self.limits.stop.as_ref().is_some_and(|stop| stop.load(Relaxed)) {
            return Err(error("R009", "stopped".to_string()));
        }
        if let Some(most) = self.limits.memory {
            if tanda_core::memory::held() > most.saturating_mul(1 << 20) {
                return Err(error("R009", format!("the program holds more than {most} MB of memory")));
            }
        }
        // The host first: when both know that the time is over, it can say more about it.
        clock::paused(|| self.host.going())?;
        if self.until.is_some_and(|until| Instant::now() >= until) {
            return Err(self.too_late());
        }
        Ok(())
    }

    fn too_late(&self) -> Fault {
        error("R009", format!("it took more than {} s", self.limits.seconds.unwrap_or(0)))
    }

    /// Runs something with this machine, and ends it also when the time is over inside of one instruction.
    pub fn in_time<T>(&mut self, run: impl FnOnce(&mut Self) -> Result<T, Fault>) -> Result<T, Fault> {
        clock::within(self.until, || run(self)).unwrap_or_else(|clock::Over| {
            // The host first, as in `look`.
            let mut error = clock::paused(|| self.host.going()).map_or_else(Fault::from, |()| self.too_late());
            error.span = self.code.spans.get(self.at - 1).copied();
            Err(error)
        })
    }

    /// When `left` is 0 and one more step is needed.
    #[cold]
    fn more(&mut self) -> Result<(), Fault> {
        self.look()?;
        if self.left == 0 {
            return Err(too_many(self.limits.steps));
        }
        Ok(())
    }

    pub fn step(&mut self) -> Result<(), Fault> {
        if self.left == 0 {
            self.more()?;
        }
        self.left -= 1;
        Ok(())
    }

    /// Counts these steps.
    #[inline(always)]
    pub fn pay(&mut self, steps: usize) -> Result<(), Fault> {
        match self.left.checked_sub(steps as u64) {
            Some(left) => self.left = left,
            None => self.pay_much(steps as u64)?,
        }
        Ok(())
    }

    #[cold]
    pub fn pay_much(&mut self, steps: u64) -> Result<(), Fault> {
        let all = self.left + self.rest;
        self.left = 0;
        self.rest = all.saturating_sub(steps);
        if steps > all {
            return Err(too_many(self.limits.steps));
        }
        // Statements one after the other have no next step that would look, and each one may make much.
        self.look()
    }

    /// Work that does not count, because it only comes from how this machine does it. The clock is looked at sooner.
    pub fn hurry(&mut self, work: usize) {
        let work = self.left.min(work as u64);
        self.left -= work;
        self.rest += work;
    }

    /// Refuses a value that is larger than the limits.
    fn fits(&self, value: &Value) -> Result<(), Fault> {
        match value {
            Value::List(items) if items.len() > self.limits.items => Err(too_large(self.limits.items)),
            Value::Map(map) if map.len() > self.limits.items => Err(too_large(self.limits.items)),
            Value::Str(text) if text.len() > self.limits.bytes => Err(too_long(self.limits.bytes)),
            Value::Bytes(bytes) if bytes.len() > self.limits.bytes => Err(too_long(self.limits.bytes)),
            _ => Ok(()),
        }
    }

    /// The error of this instruction, or of the limit of steps: a chain of `+` counts all of its parts before they are joined, so when one is
    /// too much, those that were not counted yet are counted here. Only the instructions that need it call this. In the way that all errors
    /// go, the registers would have to stay at hand for it, and that made every loop slower.
    #[cold]
    #[inline(never)]
    fn settled(&mut self, error: Fault, at: usize, regs: &[Value]) -> Fault {
        if take(&mut self.owes) {
            if let Err(mut passed) = self.pay(owed(self.code, at, regs)) {
                passed.span = error.span;
                return passed;
            }
        }
        error
    }

    /// Calls a closure with one item of `par_map`: a turn and a call. Its registers are the ones of the stack from `base` on.
    pub fn invoke(&mut self, stack: &mut Vec<Value>, base: usize, f: &Closure, arg: Value) -> Result<Value, Fault> {
        self.step()?;
        self.step()?;
        if self.depth > self.limits.depth {
            return Err(too_deep(self.limits.depth));
        }
        let regs = self.code.protos[f.func as usize].regs;
        if stack.len() < base + regs.max(f.captures.len() + 1) {
            stack.resize(base + regs.max(f.captures.len() + 1), Value::Unit);
        }
        stack[base] = arg;
        for (reg, value) in stack[base + 1..].iter_mut().zip(&f.captures) {
            *reg = value.clone();
        }
        self.run(stack, f.func, base)
    }

    pub fn run(&mut self, stack: &mut Vec<Value>, func: u32, base: usize) -> Result<Value, Fault> {
        match self.run_inner(stack, func, base, None, false)? {
            RunOutcome::Done(value) => Ok(value),
            RunOutcome::YieldedWs { .. } => Err(fault("unexpected WebSocket yield")),
        }
    }

    /// Takes back the transactions of a handler that will never be resumed, from the inside out.
    pub(crate) fn abandon(&mut self, saved: Suspended) {
        for tx in saved.trys.into_iter().rev().filter_map(|h| h.transaction) {
            let _ = clock::paused(|| self.host.call("db.rollback", &[tx], &[]));
        }
    }

    pub(crate) fn run_inner(
        &mut self,
        stack: &mut Vec<Value>,
        func: u32,
        mut base: usize,
        resume: Option<(Suspended, Value)>,
        allow_yield: bool,
    ) -> Result<RunOutcome, Fault> {
        let code = self.code;
        let ops = &code.ops[..];
        let room = self.limits.depth.saturating_sub(self.depth);
        let (mut proto, mut next, mut frames, open): (&Proto, *const Op, Vec<Frame>, Vec<Handler>) = match resume {
            Some((saved, value)) => {
                let proto = &code.protos[saved.proto_idx as usize];
                base = saved.base;
                if stack.len() < base + proto.regs {
                    stack.resize(base + proto.regs, Value::Unit);
                }
                stack[base + saved.d as usize] = value;
                self.last_stop = saved.last_stop;
                let frames = saved
                    .frames
                    .into_iter()
                    .map(|f| Frame {
                        proto: &code.protos[f.proto_idx as usize],
                        next: &ops[f.next_pc],
                        base: f.base,
                        d: f.d,
                        plain: f.plain,
                        last_stop: f.last_stop,
                    })
                    .collect();
                let trys = saved
                    .trys
                    .into_iter()
                    .map(|h| Handler { frames: h.frames, d: h.d, to: h.to, save: h.save, transaction: h.transaction })
                    .collect();
                (proto, &ops[saved.pc] as *const Op, frames, trys)
            }
            None => {
                let proto = &code.protos[func as usize];
                if stack.len() < base + proto.regs {
                    stack.resize(base + proto.regs, Value::Unit);
                }
                (proto, &ops[proto.start] as *const Op, vec![], vec![])
            }
        };
        let mut trys = Trys { open, host: self.host };
        // How many registers there are, which the fast loop cannot ask while it holds on to its own.
        let mut size = stack.len();
        let mut regs = &mut stack[base..base + proto.regs];

        loop {
            let mut error: Fault = 'fail: {
                macro_rules! ok {
                    ($e:expr) => {
                        match $e {
                            Ok(value) => value,
                            Err(error) => break 'fail error.into(),
                        }
                    };
                }
                macro_rules! r {
                    ($i:expr) => {
                        // SAFETY: `Code::verify` made sure that the registers of these instructions are below `proto.regs`,
                        // which is the length of `regs`.
                        *unsafe { regs.get_unchecked_mut($i as usize) }
                    };
                }
                /// To read it
                macro_rules! at {
                    ($i:expr) => {
                        // SAFETY: as above.
                        unsafe { regs.get_unchecked($i as usize) }
                    };
                }
                macro_rules! int {
                    ($i:expr) => {
                        match *at!($i) {
                            Value::Int(x) => x,
                            _ => break 'fail fault("Int"),
                        }
                    };
                }
                macro_rules! float {
                    ($i:expr) => {
                        match *at!($i) {
                            Value::Float(x) => x,
                            _ => break 'fail fault("Float"),
                        }
                    };
                }
                macro_rules! go {
                    ($to:expr) => {
                        // SAFETY: `Code::verify` made sure that every jump stays inside of the code.
                        next = unsafe { ops.as_ptr().add($to as usize) }
                    };
                }
                macro_rules! jump {
                    ($to:expr, $yes:expr) => {
                        if $yes {
                            go!($to);
                        }
                    };
                }
                /// The position behind the instruction that runs
                macro_rules! pc {
                    () => {
                        (next as usize - ops.as_ptr() as usize) / size_of::<Op>()
                    };
                }
                macro_rules! count {
                    () => {
                        if self.left == 0 {
                            ok!(self.more());
                        }
                        self.left -= 1;
                    };
                }
                macro_rules! call {
                    ($callee:expr, $start:expr, $d:expr) => {
                        count!();
                        if frames.len() >= room {
                            break 'fail too_deep(self.limits.depth);
                        }
                        frames.push(Frame { proto, next, base, d: $d, plain: false, last_stop: self.last_stop });
                        self.last_stop = None;
                        base += $start as usize;
                        proto = $callee;
                        next = &ops[proto.start];
                        if stack.len() < base + proto.regs {
                            grow(stack, base + proto.regs);
                            size = stack.len();
                        }
                        regs = &mut stack[base..base + proto.regs];
                    };
                }

                loop {
                    // The fast loop: what runs all the time in a loop over numbers, and nothing that calls a function, so that what
                    // it needs stays in the registers of the processor. As soon as an instruction would have to free, copy or make a
                    // value that owns memory, or meets anything rare, it leaves the loop before it has changed anything, and the
                    // instruction runs again below.
                    let op = 'rest: loop {
                        // SAFETY: `Code::verify` made sure that every jump stays inside, and that the last instruction does not go on.
                        let op = unsafe { &*next };
                        next = unsafe { next.add(1) };
                        macro_rules! put {
                            ($d:expr, $kind:ident, $x:expr) => {{
                                let x = $x;
                                match &mut r!($d) {
                                    Value::$kind(old) => *old = x,
                                    other => {
                                        rare();
                                        if owns(other) {
                                            break 'rest op;
                                        }
                                        // It owns nothing, so there is nothing to free.
                                        forget(replace(other, Value::$kind(x)));
                                    }
                                }
                            }};
                        }
                        macro_rules! ints {
                            ($op:ident, $d:expr, $a:expr, $b:expr) => {{
                                let (a, b) = (int!($a), $b);
                                match int(BinOp::$op, a, b) {
                                    Some(x) => put!($d, Int, x),
                                    None => break 'fail no_int(BinOp::$op, a, b),
                                }
                            }};
                        }
                        macro_rules! floats {
                            ($op:ident, $d:expr, $a:expr, $b:expr) => {
                                put!($d, Float, float(BinOp::$op, float!($a), float!($b)))
                            };
                        }
                        macro_rules! step {
                            () => {
                                if self.left == 0 {
                                    break 'rest op;
                                }
                                self.left -= 1;
                            };
                        }
                        match *op {
                            Op::Copy(d, a) => match *at!(a) {
                                Value::Int(x) => put!(d, Int, x),
                                Value::Float(x) => put!(d, Float, x),
                                Value::Bool(x) => put!(d, Bool, x),
                                _ => break 'rest op,
                            },
                            Op::Move(d, a) => {
                                if owns(at!(d)) {
                                    break 'rest op;
                                }
                                let value = take_value(&mut r!(a));
                                forget(replace(&mut r!(d), value));
                            }
                            Op::Clear(a) => {
                                if owns(at!(a)) {
                                    break 'rest op;
                                }
                            }
                            Op::Const(d, k) => match code.consts[k as usize] {
                                Value::Int(x) => put!(d, Int, x),
                                Value::Float(x) => put!(d, Float, x),
                                _ => break 'rest op,
                            },
                            Op::Int(d, k) => put!(d, Int, k as i64),
                            Op::Bool(d, b) => put!(d, Bool, b),
                            Op::AddInt(d, a, b) => ints!(Add, d, a, int!(b)),
                            Op::SubInt(d, a, b) => ints!(Sub, d, a, int!(b)),
                            Op::MulInt(d, a, b) => ints!(Mul, d, a, int!(b)),
                            Op::DivInt(d, a, b) => ints!(Div, d, a, int!(b)),
                            Op::RemInt(d, a, b) => ints!(Rem, d, a, int!(b)),
                            Op::AddIntK(d, a, k) => match int!(a).checked_add(k as i64) {
                                Some(x) => put!(d, Int, x),
                                None if k < 0 => break 'fail no_int(BinOp::Sub, int!(a), -(k as i64)),
                                None => break 'fail no_int(BinOp::Add, int!(a), k as i64),
                            },
                            Op::MulIntK(d, a, k) => ints!(Mul, d, a, k as i64),
                            Op::DivIntK(d, a, k) => ints!(Div, d, a, k as i64),
                            Op::RemIntK(d, a, k) => ints!(Rem, d, a, k as i64),
                            Op::NegInt(d, a) => {
                                let a = int!(a);
                                match int(BinOp::Sub, 0, a) {
                                    Some(x) => put!(d, Int, x),
                                    None => break 'fail no_int(BinOp::Sub, 0, a),
                                }
                            }
                            Op::AddFloat(d, a, b) => floats!(Add, d, a, b),
                            Op::SubFloat(d, a, b) => floats!(Sub, d, a, b),
                            Op::MulFloat(d, a, b) => floats!(Mul, d, a, b),
                            Op::DivFloat(d, a, b) => floats!(Div, d, a, b),
                            Op::NegFloat(d, a) => put!(d, Float, -float!(a)),
                            Op::ToFloat(d, a) => put!(d, Float, int!(a) as f64),
                            Op::Sqrt(d, a) => put!(d, Float, float!(a).sqrt()),
                            Op::AddFloatK(d, a, k) => put!(d, Float, float!(a) + code.floats[k as usize]),
                            Op::MulFloatK(d, a, k) => put!(d, Float, float!(a) * code.floats[k as usize]),
                            Op::DivFloatK(d, a, k) => put!(d, Float, float!(a) / code.floats[k as usize]),
                            Op::Jump { to } => go!(to),
                            Op::Loop { to } => {
                                step!();
                                go!(to);
                            }
                            Op::JumpTrue { a, to } => match *at!(a) {
                                Value::Bool(true) => go!(to),
                                Value::Bool(false) => {}
                                _ => break 'fail fault("Bool"),
                            },
                            Op::JumpFalse { a, to } => match *at!(a) {
                                Value::Bool(false) => go!(to),
                                Value::Bool(true) => {}
                                _ => break 'fail fault("Bool"),
                            },
                            Op::JumpLt { a, b, to } => jump!(to, int!(a) < int!(b)),
                            Op::JumpLe { a, b, to } => jump!(to, int!(a) <= int!(b)),
                            Op::JumpEq { a, b, to } => jump!(to, int!(a) == int!(b)),
                            Op::JumpNe { a, b, to } => jump!(to, int!(a) != int!(b)),
                            Op::JumpLtK { a, k, to } => jump!(to, int!(a) < k as i64),
                            Op::JumpLeK { a, k, to } => jump!(to, int!(a) <= k as i64),
                            Op::JumpGtK { a, k, to } => jump!(to, int!(a) > k as i64),
                            Op::JumpGeK { a, k, to } => jump!(to, int!(a) >= k as i64),
                            Op::JumpEqK { a, k, to } => jump!(to, matches!(*at!(a), Value::Int(x) if x == k as i64)),
                            Op::JumpNeK { a, k, to } => jump!(to, !matches!(*at!(a), Value::Int(x) if x == k as i64)),
                            Op::JumpFloat { test, a, b, to } => jump!(to, test.holds(float!(a).partial_cmp(&float!(b)))),
                            Op::JumpFloatK { test, a, k, to } => {
                                jump!(to, test.holds(float!(a).partial_cmp(&code.floats[k as usize])))
                            }
                            Op::JumpOutside { a, k, to } => match (at!(a), &code.consts[k as usize]) {
                                (Value::Int(x), Value::Range(from, last)) if from <= x && x <= last => {}
                                _ => go!(to),
                            },
                            Op::JumpNot { a, variant: v, to } => jump!(to, variant(at!(a)) != Some(v as u32)),

                            Op::NextInt { s, d, to } => {
                                let (from, end) = (int!(s), int!(s + 1));
                                if from < end {
                                    // The first turn finds something else there.
                                    let Value::Int(_) = at!(d) else { break 'rest op };
                                    step!();
                                    put!(s, Int, from + 1);
                                    put!(d, Int, from);
                                    go!(to);
                                }
                            }
                            Op::NextItem { s, d, to } => {
                                let at = int!(s + 1);
                                let Value::List(list) = at!(s) else { break 'fail fault("a list") };
                                // A number: every other item is shared, which is for the loop below.
                                let item = match list.get(at as usize) {
                                    Some(Value::Int(x)) => Value::Int(*x),
                                    Some(Value::Float(x)) => Value::Float(*x),
                                    Some(_) => break 'rest op,
                                    None => continue,
                                };
                                if owns(at!(d)) {
                                    break 'rest op;
                                }
                                step!();
                                forget(replace(&mut r!(d), item));
                                put!(s + 1, Int, at + 1);
                                go!(to);
                            }

                            Op::Call { d, start, func } => {
                                let callee = &code.protos[func as usize];
                                let above = base + start as usize;
                                let plain = d < start && !owns(at!(d));
                                if frames.len() >= room.min(frames.capacity()) || size < above + callee.regs {
                                    break 'rest op;
                                }
                                step!();
                                frames.push(Frame { proto, next, base, d, plain, last_stop: self.last_stop });
                                self.last_stop = None;
                                base = above;
                                proto = callee;
                                next = &ops[proto.start];
                                regs = &mut stack[base..base + proto.regs];
                            }
                            Op::Ret(a) => {
                                // Nothing to free: not in the registers of this function, and not where the value goes.
                                if proto.owns || !frames.last().is_some_and(|frame| frame.plain) {
                                    break 'rest op;
                                }
                                let value = take_value(&mut r!(a));
                                let Some(frame) = frames.pop() else { break 'fail fault("a caller") };
                                Frame { proto, next, base, last_stop: self.last_stop, .. } = frame;
                                regs = &mut stack[base..base + proto.regs];
                                forget(replace(&mut r!(frame.d), value));
                            }
                            Op::Push(d, a) => {
                                // Only where nobody else has the list and it has room. The value is out of its register to see.
                                let value = take_value(&mut r!(a));
                                let back = match &mut r!(d) {
                                    Value::List(list) => match Arc::get_mut(list) {
                                        Some(items) if items.len() < items.capacity() && items.len() < self.limits.items => {
                                            items.push(value);
                                            None
                                        }
                                        _ => Some(value),
                                    },
                                    _ => Some(value),
                                };
                                if let Some(value) = back {
                                    forget(replace(&mut r!(a), value));
                                    break 'rest op;
                                }
                            }
                            Op::Field { d, a, i } => match at!(a) {
                                Value::Record(record) => match record.fields.get(i as usize) {
                                    Some(&Value::Float(x)) => put!(d, Float, x),
                                    Some(&Value::Int(x)) => put!(d, Int, x),
                                    _ => break 'rest op,
                                },
                                _ => break 'rest op,
                            },
                            Op::Index { d, a, i } => match (at!(a), at!(i)) {
                                (Value::List(items), &Value::Int(at)) => {
                                    let at = if at < 0 { at.wrapping_add(items.len() as i64) } else { at };
                                    match items.get(at as usize) {
                                        Some(&Value::Int(x)) => put!(d, Int, x),
                                        Some(&Value::Float(x)) => put!(d, Float, x),
                                        _ => break 'rest op,
                                    }
                                }
                                _ => break 'rest op,
                            },
                            Op::ItemField { d, a, i, field } => match (at!(a), at!(i)) {
                                (Value::List(items), &Value::Int(at)) => {
                                    let at = if at < 0 { at.wrapping_add(items.len() as i64) } else { at };
                                    let Some(Value::Record(record)) = items.get(at as usize) else { break 'rest op };
                                    match record.fields.get(field as usize) {
                                        Some(&Value::Float(x)) => put!(d, Float, x),
                                        Some(&Value::Int(x)) => put!(d, Int, x),
                                        _ => break 'rest op,
                                    }
                                }
                                _ => break 'rest op,
                            },
                            Op::SetItemField { op: how, slot, at, field, v } => {
                                // Only where nobody else has the list or the record, and nothing can go wrong.
                                let &Value::Int(at) = at!(at) else { break 'rest op };
                                let (x, new, whole) = match *at!(v) {
                                    Value::Float(x) => (x, 0, false),
                                    Value::Int(new) => (0.0, new, true),
                                    _ => break 'rest op,
                                };
                                let Value::List(list) = &mut r!(slot) else { break 'rest op };
                                let Some(items) = Arc::get_mut(list) else { break 'rest op };
                                let at = if at < 0 { at.wrapping_add(items.len() as i64) } else { at };
                                let Some(Value::Record(record)) = items.get_mut(at as usize) else { break 'rest op };
                                let Some(record) = Arc::get_mut(record) else { break 'rest op };
                                match record.fields.get_mut(field as usize) {
                                    Some(Value::Float(old)) if !whole => {
                                        *old = match how {
                                            None => x,
                                            Some(BinOp::Add) => *old + x,
                                            Some(BinOp::Sub) => *old - x,
                                            Some(BinOp::Mul) => *old * x,
                                            Some(BinOp::Div) => *old / x,
                                            // The rest of a division of floats calls a function.
                                            Some(_) => break 'rest op,
                                        }
                                    }
                                    Some(Value::Int(old)) if whole => {
                                        let Some(x) = how.map_or(Some(new), |how| int(how, *old, new)) else { break 'rest op };
                                        *old = x;
                                    }
                                    _ => break 'rest op,
                                }
                            }
                            Op::Len(d, a) => {
                                let n = match at!(a) {
                                    Value::List(items) => items.len(),
                                    Value::Map(map) => map.len(),
                                    _ => break 'rest op,
                                };
                                put!(d, Int, n as i64);
                            }
                            _ => break 'rest op,
                        }
                    };

                    // The instruction that the fast loop left, from its start.
                    match *op {
                        // Only what was in the register of the result stood in the way. The values that these read are numbers, so
                        // the register is none of them.
                        Op::Int(d, _)
                        | Op::Bool(d, _)
                        | Op::AddInt(d, ..)
                        | Op::SubInt(d, ..)
                        | Op::MulInt(d, ..)
                        | Op::DivInt(d, ..)
                        | Op::RemInt(d, ..)
                        | Op::AddIntK(d, ..)
                        | Op::MulIntK(d, ..)
                        | Op::DivIntK(d, ..)
                        | Op::RemIntK(d, ..)
                        | Op::NegInt(d, _)
                        | Op::AddFloat(d, ..)
                        | Op::SubFloat(d, ..)
                        | Op::MulFloat(d, ..)
                        | Op::DivFloat(d, ..)
                        | Op::NegFloat(d, _)
                        | Op::ToFloat(d, _)
                        | Op::Sqrt(d, _)
                        | Op::AddFloatK(d, ..)
                        | Op::MulFloatK(d, ..)
                        | Op::DivFloatK(d, ..) => {
                            r!(d) = Value::Unit;
                            go!(pc!() - 1);
                        }
                        Op::Copy(d, a) => r!(d) = at!(a).clone(),
                        Op::Move(d, a) => r!(d) = take_value(&mut r!(a)),
                        Op::Clear(a) => r!(a) = Value::Unit,
                        Op::Const(d, k) => r!(d) = code.consts[k as usize].clone(),
                        Op::Loop { to } => {
                            count!();
                            go!(to);
                        }
                        Op::JumpEqConst { free, a, k, to } => {
                            self.at = pc!();
                            let yes = *at!(a) == code.consts[k as usize];
                            if free {
                                r!(a) = Value::Unit;
                            }
                            jump!(to, yes);
                        }
                        Op::JumpNeConst { free, a, k, to } => {
                            self.at = pc!();
                            let yes = *at!(a) != code.consts[k as usize];
                            if free {
                                r!(a) = Value::Unit;
                            }
                            jump!(to, yes);
                        }
                        Op::NextInt { s, d, to } => {
                            let (from, end) = (int!(s), int!(s + 1));
                            if from < end {
                                count!();
                                r!(s) = Value::Int(from + 1);
                                r!(d) = Value::Int(from);
                                go!(to);
                            }
                        }
                        Op::NextItem { s, d, to } => {
                            let at = int!(s + 1) as usize;
                            let Value::List(list) = at!(s) else { break 'fail fault("a list") };
                            if let Some(item) = list.get(at).cloned() {
                                r!(d) = item;
                                // It is a whole number, so there is nothing to free.
                                if let Value::Int(next) = &mut r!(s + 1) {
                                    *next += 1;
                                }
                                count!();
                                go!(to);
                            }
                        }
                        Op::NextPair { to, .. } | Op::NextChar { to, .. } => {
                            if ok!(next_part(op, regs)) {
                                count!();
                                go!(to);
                            }
                        }
                        Op::JumpCmp { to, .. } => {
                            self.at = pc!();
                            let yes = ok!(self.test(op, regs));
                            jump!(to, yes);
                        }

                        Op::Call { d, start, func } => {
                            call!(&code.protos[func as usize], start, d);
                        }
                        Op::CallValue { d, f, start } => {
                            let Value::Func(any) = at!(f) else { break 'fail fault("a function") };
                            let any = any.clone();
                            let Some(closure) = any.downcast_ref::<Closure>() else { break 'fail fault("a function") };
                            let callee = &code.protos[closure.func as usize];
                            call!(callee, start, d);
                            for (reg, value) in regs[callee.params..].iter_mut().zip(&closure.captures) {
                                *reg = value.clone();
                            }
                        }
                        Op::Ret(a) => {
                            let value = take_value(&mut r!(a));
                            if proto.owns {
                                clear(regs);
                            }
                            let Some(frame) = frames.pop() else { return Ok(RunOutcome::Done(value)) };
                            Frame { proto, next, base, last_stop: self.last_stop, .. } = frame;
                            regs = &mut stack[base..base + proto.regs];
                            r!(frame.d) = value;
                        }
                        Op::ParMap { d, list, f } => {
                            let (list, f) = (take_value(&mut r!(list)), at!(f).clone());
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.par_map(stack, base + proto.regs, list, f);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::Later { d, f, a, to } => {
                            if let Some(place) = self.later.place(at!(f), at!(a)) {
                                r!(d) = place;
                                go!(to);
                            }
                        }
                        Op::CacheGet { d, key, to } => match self.cache.get(at!(key)) {
                            Some(part) => {
                                r!(d) = part;
                                go!(to);
                            }
                            // What is kept cannot have a place in it that belongs to one visitor.
                            None => self.later.hold(),
                        },
                        Op::CachePut { key, seconds, a } => {
                            self.later.go_on();
                            self.cache.put(at!(key), at!(seconds), at!(a));
                        }
                        Op::CacheForget { d, key } => {
                            self.cache.forget(at!(key));
                            r!(d) = Value::Unit;
                        }
                        Op::WebAllowOrigin { d, origin } => {
                            let origin = at!(origin).clone();
                            r!(d) = ok!(self.web_allow_origin(origin));
                        }
                        Op::WebServe { d, addr } => {
                            let addr = at!(addr).clone();
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.web_serve(stack, base + proto.regs, addr);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::WsRecv { d, ws } => {
                            let ws = at!(ws).clone();
                            match ok!(self.ws_recv(ws, allow_yield)) {
                                crate::web::WsRecvOutcome::Ready(value) => r!(d) = value,
                                crate::web::WsRecvOutcome::Yield => {
                                    let saved_frames = frames
                                        .into_iter()
                                        .map(|f| SavedFrame {
                                            proto_idx: proto_index(code, f.proto),
                                            next_pc: (f.next as usize - ops.as_ptr() as usize) / size_of::<Op>(),
                                            base: f.base,
                                            d: f.d,
                                            plain: f.plain,
                                            last_stop: f.last_stop,
                                        })
                                        .collect();
                                    let saved_trys = std::mem::take(&mut trys.open)
                                        .into_iter()
                                        .map(|h| SavedHandler {
                                            frames: h.frames,
                                            d: h.d,
                                            to: h.to,
                                            save: h.save,
                                            transaction: h.transaction,
                                        })
                                        .collect();
                                    return Ok(RunOutcome::YieldedWs {
                                        state: Suspended {
                                            proto_idx: proto_index(code, proto),
                                            pc: pc!(),
                                            base,
                                            d,
                                            last_stop: self.last_stop,
                                            frames: saved_frames,
                                            trys: saved_trys,
                                        },
                                    });
                                }
                            }
                        }
                        Op::WsSend { d, ws, msg } => {
                            let (ws, msg) = (at!(ws).clone(), at!(msg).clone());
                            r!(d) = ok!(self.ws_send(ws, msg));
                        }
                        Op::WsJoin { d, ws, room } => {
                            let (ws, room) = (at!(ws).clone(), at!(room).clone());
                            r!(d) = ok!(self.ws_join(ws, room));
                        }
                        Op::WsLeave { d, ws, room } => {
                            let (ws, room) = (at!(ws).clone(), at!(room).clone());
                            r!(d) = ok!(self.ws_leave(ws, room));
                        }
                        Op::WsBroadcast { d, ws, room, msg } => {
                            let (ws, room, msg) = (at!(ws).clone(), at!(room).clone(), at!(msg).clone());
                            r!(d) = ok!(self.ws_broadcast(ws, room, msg));
                        }
                        Op::WsClose { d, ws } => {
                            let ws = at!(ws).clone();
                            r!(d) = ok!(self.ws_close(ws));
                        }
                        Op::WebAsk { d, start } => {
                            let args: [Value; 4] = std::array::from_fn(|i| take_value(&mut r!(start as usize + i)));
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.web_ask(stack, base + proto.regs, args);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::WebUse { d, a, at } => {
                            let value = at!(a).clone();
                            r!(d) = ok!(self.web_use(at, value));
                        }
                        Op::WebTick { d, a } => {
                            let seconds = at!(a).clone();
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.web_tick(stack, base + proto.regs, seconds);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::OpenApi { d, title, version, k } => {
                            let Value::Map(rest) = &code.consts[k as usize] else { break 'fail fault("the routes of openapi") };
                            r!(d) = crate::openapi::document(rest, at!(title), at!(version));
                        }
                        Op::Mistakes { d, a } => {
                            let value = at!(a).clone();
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.mistakes(stack, base + proto.regs, &value);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::Shared { d, start, what } => {
                            let args: [Value; ARGS] =
                                std::array::from_fn(
                                    |i| if i < what.args() { take_value(&mut r!(start as usize + i)) } else { Value::Unit },
                                );
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.shared(stack, base + proto.regs, what, args);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::WebNext { d, req, id } => {
                            let (req, id) = (take_value(&mut r!(req)), at!(id).clone());
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.web_next(stack, base + proto.regs, req, id);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::WebInner { d, id } => {
                            let id = at!(id).clone();
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.web_inner(stack, base + proto.regs, id);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::Begin { d, a } => {
                            let tx = ok!(clock::paused(|| self.host.call("db.begin", &regs[a as usize..=a as usize], &[])));
                            r!(d) = tx.clone();
                            trys.open.push(Handler { frames: frames.len(), d, to: 0, save: 0, transaction: Some(tx) });
                        }
                        Op::End { a } => {
                            let Some(Handler { transaction: Some(tx), .. }) = trys.open.pop() else { break 'fail fault("a transaction") };
                            // An `Err` is a result, and takes back what was done all the same.
                            let name = if matches!(r!(a), Value::Err(_)) { "db.rollback" } else { "db.commit" };
                            ok!(clock::paused(|| self.host.call(name, &[tx], &[])));
                        }
                        Op::ServiceRun { d, name, tick } => {
                            let (name, tick) = (at!(name).clone(), at!(tick).clone());
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.service_run(stack, base + proto.regs, name, tick);
                            self.depth = outer;
                            size = stack.len();
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::Push(d, a) => {
                            let value = take_value(&mut r!(a));
                            if let Err(error) = self.push(&mut r!(d), value) {
                                break 'fail self.settled(error, pc!() - 1, regs);
                            }
                        }
                        Op::Field { d, a, i } => {
                            r!(d) = match at!(a) {
                                Value::Record(r) if (i as usize) < r.fields.len() => r.fields[i as usize].clone(),
                                other => ok!(field(other, i as usize)),
                            }
                        }
                        Op::Index { d, a, i } => {
                            r!(d) = match (at!(a), at!(i)) {
                                (Value::List(items), Value::Int(at)) => items[ok!(position(*at, items.len()))].clone(),
                                (Value::Map(_), _) => {
                                    self.at = pc!();
                                    match ok!(find(regs, a as usize, i as usize)) {
                                        Some((_, value)) => value,
                                        // To say which keys there are.
                                        None => ok!(index(at!(a), at!(i))),
                                    }
                                }
                                (from, at) => ok!(index(from, at)),
                            }
                        }
                        Op::ItemField { d, a, i, field: f } => {
                            let (Value::List(items), Value::Int(at)) = (at!(a), at!(i)) else { break 'fail fault("a list") };
                            r!(d) = ok!(field(&items[ok!(position(*at, items.len()))], f as usize));
                        }
                        Op::Try { d, to } => trys.open.push(Handler {
                            frames: frames.len(),
                            d,
                            to: to as usize,
                            save: clock::paused(|| self.host.savepoint()),
                            transaction: None,
                        }),
                        Op::EndTry => drop(trys.open.pop()),
                        Op::Stop(at) => {
                            self.last_stop = Some(at);
                            if let Some(watch) = &mut self.watch {
                                let info = &code.stops[at as usize];
                                let read_vars = |stop_id: u32, slice: &[Value]| -> Vec<DebugVar> {
                                    code.stops[stop_id as usize]
                                        .vars
                                        .iter()
                                        .map(|(reg, name, ty)| {
                                            let value_text = slice.get(*reg as usize).map(tanda_std::text).unwrap_or_default();
                                            DebugVar { name: name.clone(), type_name: ty.to_string(), value_text }
                                        })
                                        .collect()
                                };
                                let mut debug_frames = vec![DebugFrame {
                                    fn_name: info.func.clone(),
                                    line: info.line,
                                    column: info.col,
                                    vars: read_vars(at, regs),
                                }];
                                for frame in frames.iter().rev() {
                                    if let Some(prev) = frame.last_stop {
                                        let pinfo = &code.stops[prev as usize];
                                        debug_frames.push(DebugFrame {
                                            fn_name: pinfo.func.clone(),
                                            line: pinfo.line,
                                            column: pinfo.col,
                                            vars: read_vars(prev, &stack[frame.base..frame.base + frame.proto.regs]),
                                        });
                                    } else {
                                        debug_frames.push(DebugFrame {
                                            fn_name: frame.proto.name.clone(),
                                            line: 1,
                                            column: 1,
                                            vars: vec![],
                                        });
                                    }
                                }
                                regs = &mut stack[base..base + proto.regs];
                                let state =
                                    DebugState { stop: at, line: info.line, column: info.col, depth: frames.len(), frames: debug_frames };
                                let paused_at = Instant::now();
                                let decision = watch.get_mut().unwrap_or_else(|e| e.into_inner()).stop(at, &state);
                                if let Some(until) = &mut self.until {
                                    *until += paused_at.elapsed();
                                }
                                if decision == Next::End {
                                    break 'fail error("R009", "stopped".to_string());
                                }
                            }
                        }
                        _ => {
                            self.at = pc!();
                            if let Err(error) = self.other(op, regs) {
                                break 'fail self.settled(error, pc!() - 1, regs);
                            }
                        }
                    }
                }
            };

            if error.span.is_none() {
                error.span = Some(code.spans[(next as usize - ops.as_ptr() as usize) / size_of::<Op>() - 1]);
            }
            // Transactions end from the inside out, up to the `try` that catches the error, or all of them.
            let caught = error.code != "R009";
            let handler = loop {
                match trys.open.pop() {
                    Some(Handler { transaction: Some(tx), .. }) => {
                        // What it cannot take back any more, the database has already taken back itself.
                        let _ = clock::paused(|| self.host.call("db.rollback", &[tx], &[]));
                    }
                    Some(handler) if caught => break handler,
                    Some(_) => {}
                    None => return Err(error),
                }
            };
            // A function has its registers from where its arguments are, so they may be among those of its caller.
            let mut above = base + proto.regs;
            while frames.len() > handler.frames {
                above = base;
                if let Some(frame) = frames.pop() {
                    Frame { proto, base, last_stop: self.last_stop, .. } = frame;
                }
            }
            if let Err(mut worse) = clock::paused(|| self.host.rollback(handler.save)) {
                worse.span = worse.span.or(error.span);
                return Err(worse.into());
            }
            // What failed may have taken long, also when its arguments weigh nothing: the host looked for something, or the message names
            // long keys. The next step looks at the clock.
            self.hurry(usize::MAX);
            clear(&mut stack[above..]);
            regs = &mut stack[base..base + proto.regs];
            regs[handler.d as usize] = Value::Err(Arc::new(Value::str(error.msg)));
            next = &ops[handler.to];
        }
    }

    /// The instructions that do more than a few steps themselves, and never jump.
    fn other(&mut self, op: &Op, regs: &mut [Value]) -> Result<(), Fault> {
        let code = self.code;
        macro_rules! r {
            ($i:expr) => {
                regs[$i as usize]
            };
        }
        match *op {
            Op::Unit(d) => r!(d) = Value::Unit,
            Op::Text(d, a) => {
                let value = settle(&mut r!(a));
                self.hurry(weight(&value));
                r!(d) = value;
            }

            Op::RemFloat(d, a, b) => r!(d) = Value::Float(float_of(&r!(a))? % float_of(&r!(b))?),

            Op::SplitRange(a) => {
                let Value::Range(from, to) = r!(a) else { return Err(fault("a range")) };
                r!(a) = Value::Int(from);
                r!(a + 1) = Value::Int(to);
            }
            Op::CheckList(a) => {
                if !matches!(r!(a), Value::List(_)) {
                    return Err(error("R004", format!("expected a list, found {}", show(&r!(a)))));
                }
            }
            Op::Closure { d, start, kind } => {
                let (func, n) = code.lambdas[kind as usize];
                let captures = take_all(&mut regs[start as usize..start as usize + n]);
                r!(d) = Value::Func(Arc::new(Closure { func, captures }));
            }
            Op::Pure { d, start, call } => {
                let call = &code.calls[call as usize];
                let Some(Lib::Pure(run)) = call.lib else { return Err(fault("a builtin")) };
                let args = &regs[start as usize..start as usize + call.args];
                let price = args.iter().map(weight).sum::<usize>();
                // It costs nothing when it fails, and has gone through its arguments anyway.
                self.hurry(price);
                let value = run(args, &call.types)?;
                // The library keeps to its own limit, at any depth. A host may allow less.
                if call.cuts && self.limits.items < tanda_std::MAX_ITEMS {
                    let mut cost = 0;
                    let keeps = keeps_to(self.limits.items, &value, &mut cost);
                    self.hurry(cost);
                    if !keeps {
                        return Err(builtins::too_many(call.builtin.name, self.limits.items).into());
                    }
                }
                self.fits(&value)?;
                if call.cost != Cost::Free {
                    self.pay(price + weight(&value))?;
                }
                r!(d) = value;
            }
            Op::Html { d, start, call } => {
                let call = &code.calls[call as usize];
                let Some(write) = call.write else { return Err(fault("a builtin of a view")) };
                // Out of its register, so that the arguments can be read where they are.
                let mut page = take_value(&mut r!(d));
                let result = self.write_view(&mut page, write, &regs[start as usize..start as usize + call.args]);
                r!(d) = page;
                result?;
            }
            Op::Host { d, start, call } => {
                let call = &code.calls[call as usize];
                let args = &regs[start as usize..start as usize + call.args];
                if self.inside {
                    let name = call.builtin.name;
                    if name == "save" {
                        let msg = "save cannot run inside of par_map: it would write what the other items have only half done";
                        return Err(error("R011", msg.to_string()));
                    }
                    // `close` has one name for all that stays open.
                    let closes = name == "open.close"
                        && matches!(args.first(), Some(Value::Open(kind, _)) if matches!(kind.word(), "window" | "gl"));
                    if name == "window" || name.starts_with("window.") || name.starts_with("gl_") || closes {
                        let msg = "a window cannot be used inside of par_map: what is drawn first would be different each time";
                        return Err(error("R011", msg.to_string()));
                    }
                    // `close()` has one name for everything that stays open.
                    let plays = matches!(args.first(), Some(Value::Open(kind, _)) if kind.word() == "playing");
                    if name.starts_with("sound.") || plays {
                        let msg = "no sound can be played inside of par_map: what is heard first would be different each time";
                        return Err(error("R011", msg.to_string()));
                    }
                }
                let value = clock::paused(|| self.host.call(call.builtin.name, args, &call.types))?;
                self.fits(&value)?;
                // Data of the host weighs something only here, where it is made.
                let made = if let Value::Data(_, blob) = &value { blob.bytes / 1024 } else { 0 };
                self.pay(args.iter().map(weight).sum::<usize>() + weight(&value) + made)?;
                r!(d) = value;
                self.look()?;
            }
            Op::Foreign { d, start, call } => {
                let call = &code.foreign[call as usize];
                if self.inside {
                    let msg = "calls a library, and many of them belong to one thread: use .map(...) instead of .par_map(...)";
                    return Err(error("R011", format!("{} {msg}", call.function.name)));
                }
                let mut cost = 0;
                let from = start as usize;
                // Out of their places while the function writes into them, so that nobody else has them. They always go back.
                let mut taken = 0;
                let mut result = Ok(Value::Unit);
                for (i, slot, path) in &call.outs {
                    let mut root = take_value(&mut r!(*slot));
                    let found = walk(&mut root, path, regs, &mut cost).map(take_value);
                    r!(*slot) = root;
                    match found {
                        Ok(bytes) => regs[from + i] = bytes,
                        Err(error) => {
                            result = Err(error);
                            break;
                        }
                    }
                    taken += 1;
                }
                let args = from..from + call.function.params.len();
                let result = result
                    .and_then(|_| self.pay(1 + regs[args.clone()].iter().map(weight).sum::<usize>()))
                    .and_then(|()| Ok(clock::paused(|| self.host.foreign(&call.function, &mut regs[args]))?));
                for (i, slot, path) in &call.outs[..taken] {
                    let bytes = take_value(&mut regs[from + i]);
                    let mut root = take_value(&mut r!(*slot));
                    let back = walk(&mut root, path, regs, &mut cost).map(|place| *place = bytes);
                    r!(*slot) = root;
                    back?;
                }
                self.hurry(cost);
                let value = result?;
                self.fits(&value)?;
                r!(d) = value;
                self.look()?;
            }
            Op::Change { d, slot, start, call } => {
                let call = &code.calls[call as usize];
                let Some(Lib::Change(run)) = call.lib else { return Err(fault("a builtin")) };
                let (mut cost, mut price) = (0, 0);
                if call.builtin.name == "json.set" {
                    // Before anything changes, because `try` catches it.
                    let fits = nested(&regs[start as usize + 1], call.above, &mut cost);
                    self.hurry(std::mem::take(&mut cost));
                    fits?;
                }
                // Out of its register while it changes, so that it has only one owner.
                let mut root = take_value(&mut r!(slot));
                let result = walk(&mut root, &call.path, regs, &mut cost).and_then(|place| {
                    let shared = match &*place {
                        Value::List(items) => Arc::strong_count(items) > 1,
                        Value::Map(map) => Arc::strong_count(map) > 1,
                        _ => false,
                    };
                    if shared {
                        cost += weight(place);
                    }
                    if call.cost == Cost::Place {
                        price = weight(place);
                    }
                    let count = |place: &Value| match place {
                        Value::List(items) => items.len(),
                        Value::Map(map) => map.len(),
                        _ => 0,
                    };
                    let before = count(place);
                    let value = run(place, &regs[start as usize..start as usize + call.args])?;
                    match &*place {
                        // Only what grows can go over the limit: taking away from a list that is over it already is allowed.
                        place if count(place) > self.limits.items && count(place) > before => Err(too_large(self.limits.items)),
                        _ => Ok(value),
                    }
                });
                r!(slot) = root;
                price += regs[start as usize..start as usize + call.args].iter().map(weight).sum::<usize>();
                self.hurry(cost + price);
                let value = result?;
                if call.cost != Cost::Free {
                    self.pay(price + weight(&value))?;
                }
                r!(d) = value;
            }
            Op::Cost(a) => self.pay(weight(&r!(a)))?,
            Op::Print(a) => {
                match &r!(a) {
                    Value::Str(text) => clock::paused(|| self.host.print(text)),
                    other => {
                        // Making the text is work of the program.
                        let text = tanda_std::text(other);
                        clock::paused(|| self.host.print(&text))
                    }
                }
                self.pay(weight(&r!(a)))?;
            }
            Op::Fail(a) => return Err(error("R008", tanda_std::text(&r!(a)))),

            Op::NewList(d) => r!(d) = Value::list(vec![]),
            Op::NewMap(d) => r!(d) = Value::Map(Arc::default()),
            Op::List { d, start, n } => r!(d) = Value::list(take_all(&mut regs[start as usize..start as usize + n as usize])),
            Op::Tuple { d, start, n } => {
                let items = take_all(&mut regs[start as usize..start as usize + n as usize]);
                r!(d) = Value::Tuple(Arc::new(items));
            }
            Op::Record { d, start, shape } => {
                let Shape { name, names } = &code.shapes[shape as usize];
                let fields = take_all(&mut regs[start as usize..start as usize + names.len()]);
                let record = tanda_core::value::Record { name: name.clone(), names: names.clone(), fields };
                r!(d) = Value::Record(Arc::new(record));
            }
            Op::Enum { d, start, of } => {
                let (of, variant, n) = &code.enums[of as usize];
                let args = take_all(&mut regs[start as usize..start as usize + n]);
                let value = tanda_core::value::EnumValue { of: of.clone(), variant: *variant, args };
                r!(d) = Value::Enum(Arc::new(value));
            }
            Op::PushSome(d, a) => match take_value(&mut r!(a)) {
                Value::Some(v) => {
                    let value = Arc::try_unwrap(v).unwrap_or_else(|v| (*v).clone());
                    self.push(&mut r!(d), value)?;
                }
                Value::None => {}
                _ => return Err(fault("an Option")),
            },
            Op::Extend(d, a) if matches!(r!(a), Value::Bytes(_)) => {
                let Value::Bytes(more) = r!(a).clone() else { return Err(fault("Bytes")) };
                let Value::Bytes(data) = &mut r!(d) else { return Err(fault("Bytes")) };
                if data.len() + more.len() > self.limits.bytes {
                    self.owes = true;
                    return Err(too_long(self.limits.bytes));
                }
                let mut cost = 0;
                bytes(data, more.len(), &mut cost).extend_from_slice(&more);
                self.hurry(cost);
                self.pay(more.len() / 1024)?;
            }
            Op::Extend(d, a) => {
                let Value::List(more) = &r!(a) else { return Err(fault("a list")) };
                let more = more.clone();
                let Value::List(list) = &mut r!(d) else { return Err(fault("a list")) };
                if list.len() + more.len() > self.limits.items {
                    self.owes = true;
                    return Err(too_large(self.limits.items));
                }
                let mut cost = 0;
                items(list, more.len(), &mut cost).extend(more.iter().cloned());
                self.hurry(cost);
                self.pay(more.len() / 32)?;
            }
            Op::Insert { map, k, v } => {
                let value = take_value(&mut r!(v));
                // Out of its register, so that the key can be read there.
                let Value::Map(mut all) = take_value(&mut r!(map)) else { return Err(fault("a map")) };
                let mut cost = 0;
                let entries = entries(&mut all, &mut cost);
                put(entries, replace(&mut self.hint, usize::MAX), regs, k as usize, false, value);
                let length = entries.len();
                r!(map) = Value::Map(all);
                if length > self.limits.items {
                    return Err(too_large(self.limits.items));
                }
                self.hurry(cost);
            }
            Op::Len(d, a) => {
                let n = match &r!(a) {
                    Value::List(items) => items.len(),
                    Value::Map(map) => map.len(),
                    _ => return Err(fault("a list or a map")),
                };
                r!(d) = Value::Int(n as i64);
            }
            Op::MapGet { d, map, k } => {
                let found = find(regs, map as usize, k as usize)?;
                self.hint = found.as_ref().map_or(usize::MAX, |(at, _)| *at);
                r!(d) = Value::option(found.map(|(_, value)| value));
            }
            Op::MapGetOr { d, map, k, other } => {
                let found = find(regs, map as usize, k as usize)?;
                self.hint = found.as_ref().map_or(usize::MAX, |(at, _)| *at);
                r!(d) = found.map_or_else(|| r!(other).clone(), |(_, value)| value);
            }
            Op::Combine { how, d, list, keys } => {
                let (list, keys) = (take_value(&mut r!(list)), take_value(&mut r!(keys)));
                let (Value::List(list), Value::List(keys)) = (list, keys) else { return Err(fault("a list")) };
                let n = list.len();
                r!(d) = combine(how, list, keys)?;
                self.hurry(n / 8);
                self.pay(n / 32)?;
            }
            Op::Wrap { how, d, a } => {
                let value = Arc::new(take_value(&mut r!(a)));
                r!(d) = match how {
                    Wrap::Some => Value::Some(value),
                    Wrap::Ok => Value::Ok(value),
                    Wrap::Err => Value::Err(value),
                };
            }
            Op::Payload { d, a, i } => r!(d) = payload(&r!(a), i as usize)?,
            Op::SetField { a, i, v } => {
                let value = take_value(&mut r!(v));
                set_field(&mut r!(a), i as usize, value)?;
            }
            Op::JsonField { d, a, key } => r!(d) = json_field(&r!(a), &code.keys[key as usize])?,
            Op::Slice { d, a, i } => {
                let value = slice(&r!(a), &r!(i))?;
                self.pay(weight(&value))?;
                r!(d) = value;
            }
            Op::Set { slot, v, path } => {
                let SetCode { path, op, json, takes } = &code.sets[path as usize];
                let value = take_value(&mut r!(v));
                let mut root = take_value(&mut r!(slot));
                let mut cost = 0;
                // Data that is too deep changes nothing, because `try` catches it.
                let fits = json.map_or(Ok(()), |above| nested(&value, above, &mut cost));
                let hint = replace(&mut self.hint, usize::MAX);
                let result = match (fits, op, &path[..], &mut root) {
                    (Err(deep), ..) => Err(deep),
                    // `map[key] = value`, which most of the time comes right after the map was asked for this key
                    (Ok(()), None, [StepCode::Index(k)], Value::Map(map)) => {
                        let map = entries(map, &mut cost);
                        put(map, hint, regs, *k as usize, *takes, value);
                        if map.len() > self.limits.items {
                            Err(too_large(self.limits.items))
                        } else {
                            Ok(())
                        }
                    }
                    _ => set(&mut root, path, *op, value, regs, self.limits, &mut cost),
                };
                self.hurry(cost);
                r!(slot) = root;
                result?;
            }
            Op::Take { d, slot, path } => {
                let SetCode { path, takes, .. } = &code.sets[path as usize];
                let mut root = take_value(&mut r!(slot));
                let mut cost = 0;
                let value = match (takes, walk(&mut root, path, regs, &mut cost)) {
                    (true, Ok(place)) => Ok(take_value(place)),
                    (false, Ok(place)) => Ok(place.clone()),
                    (_, Err(e)) => Err(e),
                };
                self.hurry(cost);
                r!(slot) = root;
                r!(d) = value?;
            }
            Op::SetItemField { op, slot, at, field, v } => {
                let path = [StepCode::Index(at), StepCode::Field(field as u32)];
                let value = take_value(&mut r!(v));
                let mut root = take_value(&mut r!(slot));
                let mut cost = 0;
                let result = set(&mut root, &path, op, value, regs, self.limits, &mut cost);
                self.hurry(cost);
                r!(slot) = root;
                result?;
            }
            Op::Range { d, a, b, inclusive } => {
                let (from, to) = (int_of(&r!(a))?, int_of(&r!(b))?);
                r!(d) = Value::Range(from, if inclusive { whole(BinOp::Add, to, 1)? } else { to });
            }
            Op::RangeToList(d, a) => {
                let list = self.list_of(&r!(a))?;
                r!(d) = list;
            }
            Op::ToJson { d, a, convert } => {
                let mut value = take_value(&mut r!(a));
                if convert {
                    // It refuses what is too deep.
                    value = tanda_std::to_data(value)?;
                } else {
                    let mut cost = 0;
                    nested(&value, 0, &mut cost)?;
                    self.hurry(cost);
                }
                r!(d) = value;
            }
            Op::Join { d, parts } => {
                let (parts, price) = &code.parts[parts as usize];
                let text = self.join(parts, *price, regs)?;
                for part in parts {
                    if let PartCode::Reg(reg, _, true) = part {
                        r!(*reg) = Value::Unit;
                    }
                }
                r!(d) = text;
            }
            Op::Append(d, a) => {
                let Value::Str(more) = &r!(a) else { return Err(fault("Str")) };
                let more = more.clone();
                self.append(&mut r!(d), &more)?;
            }

            Op::AppendConst(d, k) => {
                let Value::Str(more) = &code.consts[k as usize] else { return Err(fault("Str")) };
                self.append(&mut r!(d), more)?;
            }

            Op::Empty(a) => {
                return Err(match &r!(a) {
                    Value::Err(e) => error("R008", tanda_std::text(e)),
                    _ => error("R008", "there is no value here, it is None"),
                });
            }
            Op::Failed(i) => return Err(failed(&code.fails[i as usize], regs)),
            Op::NoArm => return Err(fault("an arm that fits")),
            _ => return Err(fault("another instruction")),
        }
        Ok(())
    }

    /// A comparison of any two values.
    fn test(&mut self, op: &Op, regs: &mut [Value]) -> Result<bool, Fault> {
        let Op::JumpCmp { test, free, a, b, .. } = *op else { return Err(fault("a comparison")) };
        let (x, y) = (&regs[a as usize], &regs[b as usize]);
        let cost = weight(x).min(weight(y));
        let yes = match test {
            Test::Eq => x == y,
            Test::Ne => x != y,
            _ => test.holds(x.compare(y)),
        };
        if free & 1 != 0 {
            regs[a as usize] = Value::Unit;
        }
        if free & 2 != 0 {
            regs[b as usize] = Value::Unit;
        }
        self.pay(cost)?;
        Ok(yes)
    }

    /// The same as a builtin whose result is then added to `page`, with the same limits and steps, but without that text in between.
    fn write_view(&mut self, page: &mut Value, write: tanda_std::ViewFn, args: &[Value]) -> Result<(), Fault> {
        let price = args.iter().map(weight).sum::<usize>();
        self.hurry(price);
        let text = buffer(page)?;
        let before = text.len();
        let written = write(args, text);
        let (more, total) = (text.len() - before, text.len());
        if written.is_err() || total > self.limits.bytes {
            text.truncate(before);
        }
        written?;
        if more > self.limits.bytes {
            return Err(too_long(self.limits.bytes));
        }
        self.pay(price + more / 1024)?;
        self.hurry(before / 1024);
        // What was added counts also when together it is too much.
        self.pay(more / 1024)?;
        if total > self.limits.bytes {
            return Err(too_long(self.limits.bytes));
        }
        Ok(())
    }

    /// Adds at the end of a text that belongs to one variable.
    fn append(&mut self, text: &mut Value, more: &str) -> Result<(), Fault> {
        if let Value::Str(old) = text {
            // It becomes a buffer, or a new text while it is short: a copy of what is there.
            self.hurry(old.len() / 1024);
        }
        if let Err(error) = append(text, more, self.limits.bytes) {
            self.owes = true;
            return Err(error);
        }
        self.pay(more.len() / 1024)
    }

    #[inline(always)]
    fn push(&mut self, list: &mut Value, value: Value) -> Result<(), Fault> {
        let Value::List(list) = list else { return Err(fault("a list")) };
        if list.len() >= self.limits.items {
            self.owes = true;
            return Err(too_large(self.limits.items));
        }
        let mut cost = 0;
        items(list, list.len() / 2 + 4, &mut cost).push(value);
        if cost > 0 {
            self.hurry(cost);
        }
        Ok(())
    }

    pub fn list_of(&mut self, range: &Value) -> Result<Value, Fault> {
        let Value::Range(from, to) = *range else { return Err(fault("a range")) };
        let count = to.saturating_sub(from).max(0) as usize;
        if count > self.limits.items {
            return Err(too_large(self.limits.items));
        }
        self.hurry(count / 32);
        Ok(Value::list((from..to).map(Value::Int).collect()))
    }

    fn join(&mut self, parts: &[PartCode], price: Price, regs: &[Value]) -> Result<Value, Fault> {
        let mut out = take(&mut self.text);
        out.clear();
        let written = self.write(&mut out, parts, regs);
        if written.is_err() || out.len() >= 1024 {
            let part = |part: &PartCode| match part {
                PartCode::Text(text) => text.len() / 1024,
                PartCode::Reg(reg, ..) => weight(&regs[*reg as usize]),
            };
            match price {
                // The parts of a chain count before they are joined, also when that fails.
                Price::Parts { from } => self.pay(parts[from..].iter().map(part).sum())?,
                Price::Whole if written.is_ok() => self.pay(out.len() / 1024)?,
                Price::Whole => {}
            }
        }
        written?;
        let text = Value::str(&out);
        // The space is used again for the next text, unless it is a lot.
        if out.capacity() < 1 << 20 {
            self.text = out;
        }
        Ok(text)
    }

    #[inline(always)]
    fn write(&self, out: &mut String, parts: &[PartCode], regs: &[Value]) -> Result<(), Fault> {
        for part in parts {
            match part {
                PartCode::Text(text) => out.push_str(text),
                PartCode::Reg(reg, format, _) => match (&regs[*reg as usize], format) {
                    (Value::Str(text), None) => {
                        if out.len() + text.len() > self.limits.bytes {
                            return Err(too_long(self.limits.bytes));
                        }
                        out.push_str(text);
                    }
                    (Value::Int(x), None) => decimal(out, *x),
                    (value, None) => out.push_str(&tanda_std::text(value)),
                    (value, Some(format)) => out.push_str(&tanda_std::format(value, format)?),
                },
            }
            if out.len() > self.limits.bytes {
                return Err(too_long(self.limits.bytes));
            }
        }
        Ok(())
    }
}

/// What the parts of a chain of `+` weigh, from the one of the instruction at `at` on. All instructions of a chain have one place.
#[cold]
fn owed(code: &Code, at: usize, regs: &[Value]) -> usize {
    let (Op::Append(d, _) | Op::AppendConst(d, _) | Op::Extend(d, _) | Op::Push(d, _)) = code.ops[at] else { return 0 };
    let ops = code.ops[at..].iter().zip(&code.spans[at..]).take_while(|(_, span)| **span == code.spans[at]);
    let part = |op: &Op| match *op {
        Op::Append(to, a) | Op::Extend(to, a) if to == d => Some(weight(&regs[a as usize])),
        Op::AppendConst(to, k) if to == d => Some(weight(&code.consts[k as usize])),
        Op::Push(to, _) if to == d => Some(0),
        Op::Clear(_) => Some(0),
        _ => None,
    };
    ops.map_while(|(op, _)| part(op)).sum()
}

/// The next pair of a map or character of a text. False at the end.
fn next_part(op: &Op, regs: &mut [Value]) -> Result<bool, Fault> {
    let (s, d, item, after) = match *op {
        Op::NextPair { s, k, v, .. } => {
            let (Value::Map(map), Value::Int(at)) = (&regs[s as usize], &regs[s as usize + 1]) else { return Err(fault("a map")) };
            let Some((key, value)) = map.get_index(*at as usize) else { return Ok(false) };
            let (key, value, after) = (key.0.clone(), value.clone(), at + 1);
            regs[v as usize] = value;
            (s, k, key, after)
        }
        Op::NextChar { s, d, .. } => {
            let (Value::Str(text), Value::Int(at)) = (&regs[s as usize], &regs[s as usize + 1]) else { return Err(fault("Str")) };
            let Some(c) = text.get(*at as usize..).and_then(|rest| rest.chars().next()) else { return Ok(false) };
            (s, d, character(c), at + c.len_utf8() as i64)
        }
        _ => return Err(fault("another instruction")),
    };
    regs[d as usize] = item;
    regs[s as usize + 1] = Value::Int(after);
    Ok(true)
}

/// Says to the compiler that the path with this call is taken seldom, so that it makes the other one short.
#[cold]
#[inline]
fn rare() {}

fn int_of(value: &Value) -> Result<i64, Fault> {
    if let Value::Int(x) = value {
        Ok(*x)
    } else {
        Err(fault("Int"))
    }
}

fn float_of(value: &Value) -> Result<f64, Fault> {
    if let Value::Float(x) = value {
        Ok(*x)
    } else {
        Err(fault("Float"))
    }
}

fn clear(regs: &mut [Value]) {
    for reg in regs {
        if owns(reg) {
            *reg = Value::Unit;
        }
    }
}

#[cold]
fn grow(stack: &mut Vec<Value>, needed: usize) {
    stack.resize(needed.max(stack.len() * 2), Value::Unit);
}

#[cold]
pub fn too_deep(limit: usize) -> Fault {
    error("R009", format!("more than {limit} calls inside of each other"))
}

#[cold]
fn too_many(limit: u64) -> Fault {
    error("R009", format!("more than {limit} steps"))
}

#[cold]
fn failed(fail: &FailCode, regs: &[Value]) -> Fault {
    let mut msg = if fail.code == "R005" { format!("assert {}", fail.text) } else { fail.text.clone() };
    if let Some((a, b)) = fail.sides {
        let _ = write!(msg, ": left is {}, right is {}", show(&regs[a as usize]), show(&regs[b as usize]));
    }
    if let Some(why) = fail.msg {
        msg = format!("{} ({msg})", tanda_std::text(&regs[why as usize]));
    }
    error(fail.code, msg)
}
