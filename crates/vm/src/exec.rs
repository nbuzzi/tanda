//! The machine: one loop that runs instructions. Calls of the program do not call this function again, only `par_map` does.
//!
//! **What may be cut short.** `==`, the order, the hash, a look into a map, text and JSON stop where they are when the time is over, and what
//! they give then means nothing: a cut `==` says yes or no (`core/src/work.rs`). So:
//!
//! 1. An instruction of the fast loop that can reach one of these has to ask `work::over()` after it, before anything uses the result, and
//!    whatever the result is. That is so for every comparison or key that is no number or Bool. The ones in `other` are asked there, once
//!    for all of them. Better leave such work in `other`.
//! 2. Nobody calls the host but through `Vm::host`, and no value leaves a run before `Vm::cut_short` was asked. This is the net below the
//!    first rule: it keeps a wrong value inside of the run, but the program went on with it. In a debug build it panics
//!    when the first rule was forgotten.
//!
//! `nothing_leaves_a_run_that_was_cut_short` in `tests/compare.rs` tries this with random programs, and `tests/clock.rs` with chosen ones.
//! A new instruction needs a program in `CUT` there.
use crate::code::*;
use crate::values::*;
use crate::Limits;
use std::fmt::Write;
use std::mem::take;
use std::sync::Arc;
use std::time::Instant;
use tanda_core::ast::BinOp;
use tanda_core::builtins::Cost;
use tanda_core::{work, Error, Host, Value};
use tanda_std::Lib;

/// Steps between two looks at the clock. SPEC.md, section 7, says what a step is. The count depends only on the program and its data,
/// so what this machine does in its own way, such as copying a value that is shared, never counts: it only brings the next look closer.
const LOOK: u64 = 4096;

pub struct Vm<'a> {
    pub code: &'a Code,
    /// Only `host` gives it.
    outside: &'a dyn Host,
    /// Belongs to the whole run, with all of its threads.
    cut: &'a work::Cut,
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
    pub text: String,
}

struct Frame<'a> {
    proto: &'a Proto,
    pc: usize,
    base: usize,
    d: R,
}

/// An open `try`
struct Handler {
    frames: usize,
    d: R,
    to: usize,
    save: usize,
}

impl<'a> Vm<'a> {
    pub fn new(code: &'a Code, host: &'a dyn Host, limits: &'a Limits, until: Option<Instant>, cut: &'a work::Cut) -> Self {
        let left = limits.steps.min(LOOK);
        Vm {
            code,
            outside: host,
            cut,
            limits,
            until,
            depth: 0,
            worker: false,
            maps: usize::MAX,
            inside: false,
            left,
            rest: limits.steps - left,
            owes: false,
            text: String::new(),
        }
    }

    /// Another one for the same run, on a thread of its own
    pub fn worker(&self) -> Vm<'a> {
        let mut vm = Vm::new(self.code, self.outside, self.limits, self.until, self.cut);
        vm.depth = self.depth;
        vm.alone(self.maps);
        vm.inside = true;
        vm
    }

    /// Counts what this thread goes through, for this run.
    pub fn watch(&self) -> work::Watch<'a> {
        work::watch(self.until, self.cut)
    }

    /// Something in this run was cut short, here or on a thread that has ended. Then it is over for good.
    pub fn cut_short(&self) -> bool {
        work::over() || self.cut.happened()
    }

    /// The only way to the world outside. No call may be made with what comes from work that was cut short.
    /// What the host does for itself, such as comparing two values, is no work of the program: it is never cut short.
    fn host<T>(&self, call: impl FnOnce(&'a dyn Host) -> T) -> Result<T, Fault> {
        debug_assert!(!work::over(), "an instruction went on after something was cut short");
        if self.cut_short() {
            return Err(self.late());
        }
        Ok(work::paused(|| call(self.outside)))
    }

    /// From here on it starts no threads, and lets this many `par_map` run inside of each other.
    pub fn alone(&mut self, maps: usize) {
        self.worker = true;
        self.maps = maps;
    }

    pub fn is_alone(&self) -> bool {
        self.worker
    }

    /// The steps that were counted so far. When the limit was passed, this is the limit.
    pub fn used(&self) -> u64 {
        self.limits.steps - self.left - self.rest
    }

    pub fn look(&mut self) -> Result<(), Fault> {
        let all = self.left + self.rest;
        self.left = all.min(LOOK);
        self.rest = all - self.left;
        if self.cut_short() || self.until.is_some_and(|until| Instant::now() >= until) {
            return Err(self.late());
        }
        Ok(())
    }

    #[cold]
    pub fn late(&self) -> Fault {
        error("R009", format!("it took more than {} s", self.limits.seconds))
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
        Ok(())
    }

    /// Work that does not count, because it only comes from how this machine does it. The clock is looked at sooner.
    fn hurry(&mut self, work: usize) {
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

    pub fn run(&mut self, stack: &mut Vec<Value>, func: u32, mut base: usize) -> Result<Value, Fault> {
        let code = self.code;
        let ops = &code.ops[..];
        let mut proto = &code.protos[func as usize];
        let mut pc = proto.start;
        let mut frames: Vec<Frame> = vec![];
        let room = self.limits.depth.saturating_sub(self.depth);
        let mut trys: Vec<Handler> = vec![];
        if stack.len() < base + proto.regs {
            stack.resize(base + proto.regs, Value::Unit);
        }
        let mut regs = &mut stack[base..base + proto.regs];

        loop {
            // The inner loop only ends with an error, or by returning from the whole run. Everything in it is small, so that what it
            // needs all the time stays in the registers of the processor. The rest is in `other`.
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
                macro_rules! put {
                    ($d:expr, $kind:ident, $x:expr) => {{
                        let x = $x;
                        // Most of the time the register had a value of this kind, and there is nothing to free.
                        match &mut r!($d) {
                            Value::$kind(old) => *old = x,
                            other => *other = Value::$kind(x),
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
                            ok!(self.more());
                        }
                        self.left -= 1;
                    };
                }
                macro_rules! jump {
                    ($to:expr, $yes:expr) => {
                        if $yes {
                            pc = $to as usize;
                        }
                    };
                }
                macro_rules! call {
                    ($callee:expr, $start:expr, $d:expr) => {
                        step!();
                        if frames.len() >= room {
                            break 'fail too_deep(self.limits.depth);
                        }
                        frames.push(Frame { proto, pc, base, d: $d });
                        base += $start as usize;
                        proto = $callee;
                        pc = proto.start;
                        if stack.len() < base + proto.regs {
                            grow(stack, base + proto.regs);
                        }
                        regs = &mut stack[base..base + proto.regs];
                    };
                }

                loop {
                    // SAFETY: `Code::verify` made sure that every jump stays inside, and that the last instruction does not go on.
                    let op = unsafe { ops.get_unchecked(pc) };
                    pc += 1;
                    match *op {
                        Op::Copy(d, a) => r!(d) = at!(a).clone(),
                        Op::Move(d, a) => r!(d) = take_value(&mut r!(a)),
                        Op::Clear(a) => {
                            if owns(at!(a)) {
                                r!(a) = Value::Unit;
                            }
                        }
                        Op::Const(d, k) => r!(d) = code.consts[k as usize].clone(),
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
                        Op::AddFloat(d, a, b) => floats!(Add, d, a, b),
                        Op::SubFloat(d, a, b) => floats!(Sub, d, a, b),
                        Op::MulFloat(d, a, b) => floats!(Mul, d, a, b),
                        Op::DivFloat(d, a, b) => floats!(Div, d, a, b),
                        Op::Jump { to } => pc = to as usize,
                        Op::Loop { to } => {
                            step!();
                            pc = to as usize;
                        }
                        Op::JumpTrue { a, to } => match *at!(a) {
                            Value::Bool(true) => pc = to as usize,
                            Value::Bool(false) => {}
                            _ => break 'fail fault("Bool"),
                        },
                        Op::JumpFalse { a, to } => match *at!(a) {
                            Value::Bool(false) => pc = to as usize,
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
                        Op::JumpEqConst { free, a, k, to } => {
                            let yes = *at!(a) == code.consts[k as usize];
                            if free {
                                r!(a) = Value::Unit;
                            }
                            // One that was cut short can say yes or no.
                            if work::over() {
                                break 'fail self.late();
                            }
                            jump!(to, yes);
                        }
                        Op::JumpNeConst { free, a, k, to } => {
                            let yes = *at!(a) != code.consts[k as usize];
                            if free {
                                r!(a) = Value::Unit;
                            }
                            if work::over() {
                                break 'fail self.late();
                            }
                            jump!(to, yes);
                        }
                        Op::JumpOutside { a, k, to } => match (at!(a), &code.consts[k as usize]) {
                            (Value::Int(x), Value::Range(from, last)) if from <= x && x <= last => {}
                            _ => pc = to as usize,
                        },
                        Op::JumpNot { a, variant: v, to } => jump!(to, variant(at!(a)) != Some(v as u32)),

                        Op::NextInt { s, d, to } => {
                            let (from, end) = (int!(s), int!(s + 1));
                            if from < end {
                                step!();
                                put!(s, Int, from + 1);
                                put!(d, Int, from);
                                pc = to as usize;
                            }
                        }
                        Op::NextItem { s, d, to } => {
                            let at = int!(s + 1) as usize;
                            let Value::List(list) = at!(s) else { break 'fail fault("a list") };
                            if let Some(item) = list.get(at).cloned() {
                                r!(d) = item;
                                put!(s + 1, Int, at as i64 + 1);
                                step!();
                                pc = to as usize;
                            }
                        }

                        Op::NextPair { to, .. } | Op::NextChar { to, .. } => {
                            if ok!(next(op, regs)) {
                                step!();
                                pc = to as usize;
                            }
                        }
                        Op::JumpCmp { to, .. } => {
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
                            let Some(frame) = frames.pop() else { return Ok(value) };
                            Frame { proto, pc, base, .. } = frame;
                            regs = &mut stack[base..base + proto.regs];
                            r!(frame.d) = value;
                        }
                        Op::ParMap { d, list, f } => {
                            let (list, f) = (take_value(&mut r!(list)), at!(f).clone());
                            let outer = self.depth;
                            self.depth += frames.len() + 1;
                            let result = self.par_map(stack, base + proto.regs, list, f);
                            self.depth = outer;
                            regs = &mut stack[base..base + proto.regs];
                            r!(d) = ok!(result);
                        }
                        Op::Push(d, a) => {
                            let value = take_value(&mut r!(a));
                            if let Err(error) = self.push(&mut r!(d), value) {
                                break 'fail self.settled(error, pc - 1, regs);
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
                                (from, at) => {
                                    let found = index(from, at);
                                    // Two keys can look equal when their comparison was cut short.
                                    if work::over() {
                                        break 'fail self.late();
                                    }
                                    ok!(found)
                                }
                            }
                        }
                        Op::Try { d, to } => {
                            let save = ok!(self.host(|host| host.savepoint()));
                            trys.push(Handler { frames: frames.len(), d, to: to as usize, save })
                        }
                        Op::EndTry => drop(trys.pop()),
                        _ => {
                            if let Err(error) = self.other(op, regs) {
                                break 'fail self.settled(error, pc - 1, regs);
                            }
                            // What it went through may have been cut short.
                            if work::over() {
                                break 'fail self.late();
                            }
                        }
                    }
                }
            };

            if self.cut_short() {
                // Whatever it says may come from work that was cut short.
                error = Fault::from(Error { span: error.span, ..*self.late() });
            }
            if error.span.is_none() {
                error.span = Some(code.spans[pc - 1]);
            }
            if error.code == "R009" {
                return Err(error);
            }
            let Some(handler) = trys.pop() else { return Err(error) };
            while frames.len() > handler.frames {
                if let Some(frame) = frames.pop() {
                    Frame { proto, base, .. } = frame;
                }
            }
            if let Err(mut worse) = self.host(|host| host.rollback(handler.save))? {
                worse.span = worse.span.or(error.span);
                return Err(worse.into());
            }
            // What failed may have taken long, also when its arguments weigh nothing: the host looked for something, or the message names
            // long keys. The next step looks at the clock.
            self.hurry(usize::MAX);
            clear(&mut stack[base + proto.regs..]);
            regs = &mut stack[base..base + proto.regs];
            regs[handler.d as usize] = Value::Err(Arc::new(Value::str(error.msg)));
            pc = handler.to;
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

            Op::NegInt(d, a) => r!(d) = Value::Int(whole(BinOp::Sub, 0, int_of(&r!(a))?)?),
            Op::RemFloat(d, a, b) => r!(d) = Value::Float(float_of(&r!(a))? % float_of(&r!(b))?),
            Op::NegFloat(d, a) => r!(d) = Value::Float(-float_of(&r!(a))?),
            Op::ToFloat(d, a) => r!(d) = Value::Float(int_of(&r!(a))? as f64),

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
                let args = &regs[start as usize..start as usize + call.args];
                let price = args.iter().map(weight).sum::<usize>();
                // It costs nothing when it fails, and has gone through its arguments anyway.
                self.hurry(price);
                let value = match call.lib {
                    Some(Lib::Pure(run)) => run(args, &call.types)?,
                    Some(Lib::Typed(run)) => run(args, &call.types, &code.types)?,
                    _ => return Err(fault("a builtin")),
                };
                self.fits(&value)?;
                if call.cost != Cost::Free {
                    self.pay(price + weight(&value))?;
                }
                r!(d) = value;
            }
            Op::Host { d, start, call } => {
                let call = &code.calls[call as usize];
                let args = &regs[start as usize..start as usize + call.args];
                let value = self.host(|host| host.call(call.builtin.name, args, &call.types))??;
                self.fits(&value)?;
                self.pay(args.iter().map(weight).sum::<usize>() + weight(&value))?;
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
                    .and_then(|()| Ok(self.host(|host| host.foreign(&call.function, &mut regs[args]))??));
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
                // Out of its register while it changes, so that it has only one owner.
                let mut root = take_value(&mut r!(slot));
                let (mut cost, mut price) = (0, 0);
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
                    let value = run(place, &regs[start as usize..start as usize + call.args])?;
                    match &*place {
                        Value::List(items) if items.len() > self.limits.items => Err(too_large(self.limits.items)),
                        Value::Map(map) if map.len() > self.limits.items => Err(too_large(self.limits.items)),
                        _ => Ok(value),
                    }
                });
                r!(slot) = root;
                if let (Ok(_), "json.set") = (&result, call.builtin.name) {
                    nested(&regs[start as usize + 1], call.above, &mut cost)?;
                }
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
                    Value::Str(text) => self.host(|host| host.print(text))?,
                    other => {
                        // Making the text is work of the program.
                        let text = tanda_std::text(other);
                        if work::over() {
                            return Err(self.late());
                        }
                        self.host(|host| host.print(&text))?;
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
                let key = tanda_core::value::Key(r!(k).clone());
                let Value::Map(map) = &mut r!(map) else { return Err(fault("a map")) };
                let mut cost = 0;
                let map = entries(map, &mut cost);
                map.insert(key, value);
                if map.len() > self.limits.items {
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
                let Value::Map(map) = &r!(map) else { return Err(fault("a map")) };
                r!(d) = Value::option(map.get(&tanda_core::value::Key(r!(k).clone())).cloned());
            }
            Op::MapGetOr { d, map, k, other } => {
                let Value::Map(map) = &r!(map) else { return Err(fault("a map")) };
                r!(d) = map.get(&tanda_core::value::Key(r!(k).clone())).unwrap_or(&r!(other)).clone();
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
                let SetCode { path, op, json } = &code.sets[path as usize];
                let value = take_value(&mut r!(v));
                let mut root = take_value(&mut r!(slot));
                let mut cost = 0;
                let deep = json.map_or(Ok(()), |above| nested(&value, above, &mut cost));
                let result = set(&mut root, path, *op, value, regs, self.limits, &mut cost);
                self.hurry(cost);
                r!(slot) = root;
                result.and(deep)?;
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
        if work::over() {
            return Err(self.late());
        }
        self.pay(cost)?;
        Ok(yes)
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
fn next(op: &Op, regs: &mut [Value]) -> Result<bool, Fault> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;
    use tanda_core::{hir, Change, Need, Type};

    #[derive(Default)]
    struct Lines(Mutex<Vec<String>>);

    impl Host for Lines {
        fn call(&self, _: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
            Ok(Value::Unit)
        }
        fn declare(&self, _: &[Need]) -> Result<(), Error> {
            Ok(())
        }
        fn savepoint(&self) -> usize {
            0
        }
        fn rollback(&self, _: usize) -> Result<(), Error> {
            Ok(())
        }
        fn commit(&self) -> Result<Vec<Change>, Error> {
            Ok(vec![])
        }
        fn print(&self, line: &str) {
            self.0.lock().unwrap().push(line.into());
        }
    }

    /// Dropping a watch puts the time of the one around it back. The run still knows.
    #[test]
    fn a_cut_inside_of_an_inner_watch_ends_the_run() {
        let unit = hir::Expr { kind: hir::ExprKind::Const(Value::Int(7)), ty: Type::Int, span: Default::default() };
        let main = hir::Func {
            name: "main".into(),
            params: 0,
            types: vec![],
            slots: 0,
            result: Type::Int,
            requires: vec![],
            ensures: vec![],
            result_slot: 0,
            body: unit,
            span: Default::default(),
        };
        let types = Default::default();
        let program = hir::Program { types, needs: vec![], externs: vec![], funcs: vec![], main, tests: vec![] };
        let code = crate::compile::compile(&program, &program.main).unwrap();
        let (host, limits) = (Lines::default(), Limits::default());
        for late in [true, false] {
            let cut = work::Cut::default();
            let mut vm = Vm::new(&code, &host, &limits, None, &cut);
            let outer = vm.watch();
            let until = Instant::now() + Duration::from_secs(if late { 0 } else { 3600 });
            let inner = work::watch(Some(until), vm.cut);
            assert_eq!(work::went(work::EACH), !late);
            drop(inner);
            assert!(!work::over());
            let mut regs = [Value::str("a line")];
            let done = vm.other(&Op::Print(0), &mut regs).map_err(|e| e.to_string());
            let lines = std::mem::take(&mut *host.0.lock().unwrap());
            assert_eq!((done.is_err(), lines.is_empty(), vm.look().is_err()), (late, late, late));
            drop(outer);
            let end = crate::Machine::default().enter(vm, 0, []).map_err(|e| e.to_string());
            assert_eq!(end, if late { Err("R009 it took more than 60 s".into()) } else { Ok(Value::Int(7)) });
        }
    }
}
