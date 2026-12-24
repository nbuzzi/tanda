//! Runs a module by looking at one operation after the other: slow and simple, so that it is right. It tells a mistake of `lower` from one
//! of the machine code, because it works on the same memory, with the same context and the same functions of the runtime.
//!
//! It gives an `Err` only when the module breaks a promise of docs/ir.md, such as a division by 0 or a load through null. An error of the
//! program is a status like any other result. A function of the runtime that finds such a broken promise says so with a panic that has a text.
use crate::abi::{self, Function, TABLE};
use crate::text::{print_end, print_inst};
use crate::*;
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::ptr;

/// What `func fN` gives is this and N. It is an address that no processor can go to, so machine code that gets one stops at once.
pub const CODE: u64 = 0x4952_0000_0000_0000;
/// What a constant has as its count
pub const CONSTANT: i64 = -1;
/// More open calls than this can only be a function that calls itself and does not ask `enter`.
const MOST_FRAMES: usize = 1 << 20;

type Res<T = ()> = Result<T, String>;

/// A module that is ready to run, with its constants in memory. They live as long as this does.
pub struct Run<'m> {
    module: &'m Module,
    table: &'m [Function],
    statics: Vec<Box<[u64]>>,
    /// How many operations one `call` may do, for modules that may never end
    pub most: u64,
    /// Writes each operation and what it gave to the standard error output.
    pub trace: bool,
    done: Cell<u64>,
    broken: RefCell<Option<String>>,
}

struct Frame {
    func: usize,
    block: usize,
    /// How many of its operations are done. One that called a function counts only when that came back.
    at: usize,
    values: Vec<u64>,
}

thread_local! {
    /// The run that works on this thread, for `invoke`
    static NOW: Cell<*const ()> = const { Cell::new(ptr::null()) };
}

/// Puts back what was there before, also when a function of the runtime unwinds.
struct Before(*const ());
impl Drop for Before {
    fn drop(&mut self) {
        NOW.set(self.0);
    }
}

/// The bytes of a constant block, as they have to lie in memory at a multiple of 16
pub fn static_block(module: &Module, at: u32) -> Vec<u8> {
    let Static::Text(block, bytes) = &module.statics[at as usize];
    let marks = if bytes.is_ascii() { ASCII } else { 0 };
    let mut out = CONSTANT.to_le_bytes().to_vec();
    out.extend(block.to_le_bytes());
    out.extend(marks.to_le_bytes());
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend(bytes);
    out
}

impl<'m> Run<'m> {
    /// `table` has a function for each line of `abi::TABLE`. The module has to pass `verify`, and this looks.
    pub fn new(module: &'m Module, table: &'m [Function]) -> Res<Run<'m>> {
        verify(module)?;
        if table.len() != TABLE.len() {
            return Err(format!("the runtime has {} functions and not {}", table.len(), TABLE.len()));
        }
        let words = |at: usize| {
            let mut bytes = static_block(module, at as u32);
            bytes.resize(bytes.len().next_multiple_of(16), 0);
            bytes.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or_default())).collect()
        };
        let statics = (0..module.statics.len()).map(words).collect();
        Ok(Run { module, table, statics, most: u64::MAX, trace: false, done: Cell::new(0), broken: RefCell::new(None) })
    }

    /// Calls a function with a word for each argument and gives a word for each result, the status first. Floats are their bits.
    ///
    /// # Safety
    /// `context` is one as docs/ir.md describes it, with room for `module.area()` words, and every ptr among the arguments is null or a block.
    /// The module is as `lower` makes it: this looks at each address, but it cannot know whether memory that was freed is used.
    pub unsafe fn call(&self, context: *mut u8, func: u32, args: &[u64]) -> Res<Vec<u64>> {
        self.done.set(0);
        self.broken.replace(None);
        let depth = context.add(abi::DEPTH as usize).cast::<i64>();
        let before = depth.read();
        match catch_unwind(AssertUnwindSafe(|| self.run(context, func, args))) {
            Ok(result) => result,
            Err(_) => {
                depth.write(before);
                // A function that cannot go on: the error stands in the context (docs/ir.md, "The runtime").
                let results = self.module.funcs[func as usize].results.len();
                Ok((0..results).map(|i| (i == 0) as u64).collect())
            }
        }
    }

    unsafe fn run(&self, context: *mut u8, func: u32, args: &[u64]) -> Res<Vec<u64>> {
        let _before = Before(NOW.replace(ptr::from_ref(self).cast()));
        let depth = context.add(abi::DEPTH as usize).cast::<i64>();
        let mut left = depth.read();
        let start = self.enter(func, args)?;
        let mut frames = vec![start];
        loop {
            let last = frames.len() - 1;
            let frame = &mut frames[last];
            let code = &self.module.funcs[frame.func].blocks[frame.block];
            self.done.set(self.done.get() + 1);
            if self.done.get() > self.most {
                return Err(self.at(frame, &format!("more than {} operations", self.most)));
            }
            let given = match code.insts.get(frame.at) {
                Some(inst) => match self.inst(context, frame, inst, &mut left).map_err(|e| self.at(frame, &e))? {
                    Next::Values(values) => {
                        self.say(frame, &values);
                        values
                    }
                    Next::Call(func, args) => {
                        if frames.len() > MOST_FRAMES {
                            return Err(self.at(&frames[last], "too many open calls, and `enter` did not stop them"));
                        }
                        let next = self.enter(func, &args).map_err(|e| self.at(&frames[last], &e))?;
                        frames.push(next);
                        continue;
                    }
                },
                None => match self.end(frame, &code.end).map_err(|e| self.at(frame, &e))? {
                    None => continue,
                    Some(results) => {
                        frames.pop();
                        if frames.is_empty() {
                            depth.write(left);
                            return Ok(results);
                        }
                        self.say(&frames[last - 1], &results);
                        results
                    }
                },
            };
            // What an operation gave, or the function that it called
            let Some(frame) = frames.last_mut() else { continue };
            let inst = &self.module.funcs[frame.func].blocks[frame.block].insts[frame.at];
            inst.out.iter().zip(given).for_each(|(v, x)| frame.values[*v as usize] = x);
            frame.at += 1;
        }
    }

    fn enter(&self, func: u32, args: &[u64]) -> Res<Frame> {
        let Some(f) = self.module.funcs.get(func as usize) else { return Err(format!("there is no f{func}")) };
        if args.len() != f.params.len() {
            return Err(format!("f{func} gets {} arguments and has {} parameters", args.len(), f.params.len()));
        }
        self.bools(&f.params, args)?;
        let mut values = vec![0; f.kinds.len()];
        f.blocks[0].params.iter().zip(args).for_each(|(v, x)| values[*v as usize] = *x);
        Ok(Frame { func: func as usize, block: 0, at: 0, values })
    }

    fn bools(&self, kinds: &[Kind], values: &[u64]) -> Res {
        match kinds.iter().zip(values).find(|(k, x)| **k == Kind::Bool && **x > 1) {
            Some((_, x)) => Err(format!("a bool is {x:#x}")),
            None => Ok(()),
        }
    }

    fn at(&self, frame: &Frame, text: &str) -> String {
        let func = &self.module.funcs[frame.func];
        let code = &func.blocks[frame.block];
        let known: Vec<_> = func.kinds.iter().map(|k| Some(*k)).collect();
        let (line, reads) = match code.insts.get(frame.at) {
            Some(inst) => (print_inst(self.module, func, inst, &known), inst.op.reads()),
            None => (print_end(&code.end), code.end.reads()),
        };
        let with: Vec<String> =
            reads.iter().map(|v| format!("v{v} = {}", self.show(func.kinds[*v as usize], frame.values[*v as usize]))).collect();
        format!("f{} \"{}\" b{}, `{line}`: {text} ({})", frame.func, func.name.escape_debug(), frame.block, with.join(", "))
    }

    fn show(&self, kind: Kind, x: u64) -> String {
        match kind {
            Kind::Int => (x as i64).to_string(),
            Kind::Bool => x.to_string(),
            Kind::Float => format!("{:?}", f64::from_bits(x)),
            Kind::Ptr | Kind::Addr => format!("{x:#x}"),
        }
    }

    fn say(&self, frame: &Frame, values: &[u64]) {
        if !self.trace {
            return;
        }
        let func = &self.module.funcs[frame.func];
        let inst = &func.blocks[frame.block].insts[frame.at];
        let known: Vec<_> = func.kinds.iter().map(|k| Some(*k)).collect();
        let gave: Vec<String> = inst.out.iter().zip(values).map(|(v, x)| self.show(func.kinds[*v as usize], *x)).collect();
        eprintln!("f{} b{}  {}  ; {}", frame.func, frame.block, print_inst(self.module, func, inst, &known), gave.join(", "));
    }

    fn end(&self, frame: &mut Frame, end: &End) -> Res<Option<Vec<u64>>> {
        let get = |v: &Val| frame.values[*v as usize];
        let to = match end {
            End::Jump(to) => to,
            End::Branch(c, a, b) => {
                if get(c) == 1 {
                    a
                } else {
                    b
                }
            }
            End::Switch(v, cases, other) => cases.iter().find(|(n, _)| *n as u64 == get(v)).map_or(other, |(_, to)| to),
            End::Ret(all) => {
                let results: Vec<u64> = all.iter().map(get).collect();
                status(&results, 1)?;
                return Ok(Some(results));
            }
            End::Trap => return Err("this cannot be reached, and it was".into()),
        };
        // All at once: a parameter may be the value of another one.
        let given: Vec<u64> = to.args.iter().map(get).collect();
        let params = &self.module.funcs[frame.func].blocks[to.block as usize].params;
        params.iter().zip(given).for_each(|(v, x)| frame.values[*v as usize] = x);
        frame.block = to.block as usize;
        frame.at = 0;
        Ok(None)
    }

    unsafe fn inst(&self, context: *mut u8, frame: &Frame, inst: &Inst, left: &mut i64) -> Res<Next> {
        let get = |v: Val| frame.values[v as usize];
        let int = |v: Val| frame.values[v as usize] as i64;
        let float = |v: Val| f64::from_bits(frame.values[v as usize]);
        let all = |args: &[Val]| args.iter().map(|v| get(*v)).collect::<Vec<u64>>();
        let one = match &inst.op {
            Op::Int(n) => *n as u64,
            Op::Bool(x) => *x as u64,
            Op::Float(bits) => *bits,
            Op::Null => 0,
            Op::Static(s) => self.statics[*s as usize].as_ptr() as u64,
            Op::Func(f) => CODE + *f as u64,
            Op::Context => context as u64,
            Op::Bin(o, a, b) => whole(*o, int(*a), int(*b))? as u64,
            Op::Over(o, a, b) => {
                let (a, b) = (int(*a), int(*b));
                let (x, over) = match o {
                    OverOp::Add => a.overflowing_add(b),
                    OverOp::Sub => a.overflowing_sub(b),
                    OverOp::Mul => a.overflowing_mul(b),
                };
                return Ok(Next::Values(vec![x as u64, over as u64]));
            }
            Op::Cmp(o, a, b) => {
                let (a, b) = (int(*a), int(*b));
                (match o {
                    Cmp::Eq => a == b,
                    Cmp::Ne => a != b,
                    Cmp::Lt => a < b,
                    Cmp::Le => a <= b,
                    Cmp::Gt => a > b,
                    Cmp::Ge => a >= b,
                    Cmp::Ult => (a as u64) < b as u64,
                }) as u64
            }
            Op::Float2(o, a, b) => floats(*o, float(*a), float(*b)),
            Op::FloatCmp(o, a, b) => {
                let (a, b) = (float(*a), float(*b));
                (match o {
                    FloatCmp::Eq => a == b,
                    FloatCmp::Ne => a != b,
                    FloatCmp::Lt => a < b,
                    FloatCmp::Le => a <= b,
                    FloatCmp::Gt => a > b,
                    FloatCmp::Ge => a >= b,
                }) as u64
            }
            Op::One(o, a) => self::one(*o, get(*a))?,
            Op::Select(c, a, b) => get(if get(*c) == 1 { *a } else { *b }),
            Op::Load(mem, p, n) => {
                let from = place(get(*p), *n as i64, mem.size())?;
                match mem {
                    Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => from.cast::<u64>().read(),
                    Mem::Tag => from.cast::<u32>().read() as u64,
                    Mem::Bool => match from.read() {
                        x @ (0 | 1) => x as u64,
                        x => return Err(format!("there is no bool, but {x:#x}")),
                    },
                }
            }
            Op::Store(mem, p, n, a) => {
                let to = place(get(*p), *n as i64, mem.size())?;
                match mem {
                    Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => to.cast::<u64>().write(get(*a)),
                    Mem::Tag => match u32::try_from(get(*a)) {
                        Ok(x) => to.cast::<u32>().write(x),
                        Err(_) => return Err("the tag needs more than 32 bits".into()),
                    },
                    Mem::Bool => to.write(get(*a) as u8),
                }
                return Ok(Next::Values(vec![]));
            }
            Op::Offset(p, a) => get(*p).wrapping_add(get(*a)),
            Op::Item { base, index, size, more } => {
                get(*base).wrapping_add(get(*index).wrapping_mul(*size as u64)).wrapping_add(*more as i64 as u64)
            }
            Op::Retain(p) | Op::Release(p) => {
                if get(*p) != 0 {
                    let count = place(get(*p), 0, 8)?.cast::<i64>();
                    match (count.read(), &inst.op) {
                        (..0, _) => {}
                        (0, _) => return Err("the block is freed already".into()),
                        (n, Op::Retain(_)) => count.write(n + 1),
                        (n, _) => {
                            count.write(n - 1);
                            if n == 1 {
                                let free = abi::find("free").ok_or("no `free`")?;
                                self.rt(context, free, &[get(*p)], 0, *left)?;
                            }
                        }
                    }
                }
                return Ok(Next::Values(vec![]));
            }
            Op::Step(_) | Op::StepBy(_) => {
                let n = match &inst.op {
                    Op::Step(n) => *n as i64,
                    Op::StepBy(a) => int(*a),
                    _ => 0,
                };
                if n < 0 {
                    return Err("a negative number of steps".into());
                }
                let steps = context.add(abi::LEFT as usize).cast::<i64>();
                let now = steps.read().wrapping_sub(n);
                steps.write(now);
                (now < 0) as u64
            }
            Op::Enter => {
                *left -= 1;
                // Our own frames are not on the stack, but what called us is, and the functions of the runtime will be.
                let here = 0u8;
                let end = context.add(abi::STACK_END as usize).cast::<u64>().read();
                (*left < 0 || (ptr::from_ref(&here) as u64) < end) as u64
            }
            Op::Leave => {
                *left += 1;
                return Ok(Next::Values(vec![]));
            }
            Op::Call(f, args) => return Ok(Next::Call(*f, all(args))),
            Op::CallPtr(p, args, results) => {
                let at = get(*p).wrapping_sub(CODE);
                let Some(func) = usize::try_from(at).ok().and_then(|at| self.module.funcs.get(at)) else {
                    return Err("this is not the code of a function that this interpreter knows".into());
                };
                let kinds: Vec<Kind> = args.iter().map(|v| self.module.funcs[frame.func].kinds[*v as usize]).collect();
                if func.params != kinds || func.results != *results {
                    return Err(format!("f{at} \"{}\" has other parameters or results", func.name.escape_debug()));
                }
                return Ok(Next::Call(at as u32, all(args)));
            }
            Op::Rt(at, args) => {
                return self.rt(context, *at, &all(args), inst.out.len(), *left).and_then(|values| {
                    let kinds: Vec<Kind> = inst.out.iter().map(|v| self.module.funcs[frame.func].kinds[*v as usize]).collect();
                    self.bools(&kinds, &values)?;
                    Ok(Next::Values(values))
                })
            }
        };
        Ok(Next::Values(vec![one]))
    }

    unsafe fn rt(&self, context: *mut u8, at: u16, args: &[u64], results: usize, left: i64) -> Res<Vec<u64>> {
        let rt = &TABLE[at as usize];
        let area = context.add(abi::AREA as usize).cast::<u64>();
        let (fixed, more) = args.split_at(rt.args.len());
        more.iter().enumerate().for_each(|(i, x)| area.add(i).write(*x));
        let arg = |i: usize| fixed.get(i).copied().unwrap_or(0);
        // For a function that calls back: see `invoke`.
        context.add(abi::DEPTH as usize).cast::<i64>().write(left);
        let pair = catch_unwind(AssertUnwindSafe(|| self.table[at as usize](context, arg(0), arg(1), arg(2), arg(3), arg(4))));
        if let Some(text) = self.broken.take() {
            return Err(text);
        }
        let pair = match pair {
            Ok(pair) => pair,
            Err(reason) => match reason.downcast_ref::<String>().map(|s| s.as_str()).or(reason.downcast_ref::<&str>().copied()) {
                Some(text) => return Err(format!("the runtime stopped: {text}")),
                None => resume_unwind(reason),
            },
        };
        let fixed = rt.results.len();
        let result = |i: usize| match i {
            0 if fixed > 0 => pair.a,
            1 if fixed > 1 => pair.b,
            _ => area.add(i - fixed).read(),
        };
        let results: Vec<u64> = (0..results).map(result).collect();
        if rt.fails {
            // The place that `change` took comes back in any case.
            let kept = if rt.name == "change" { args[2].min(results.len() as u64) as usize } else { 0 };
            status(&results, 1 + kept).map_err(|e| format!("the runtime: {e}"))?;
        }
        Ok(results)
    }
}

/// Calls the code of a function value from a function of the runtime while a `Run` works on this thread. docs/ir.md, "Calling back".
///
/// # Safety
/// `context` is the one that the function of the runtime got, and the arguments stand in its `area`.
#[cfg(target_arch = "x86_64")]
pub unsafe extern "sysv64-unwind" fn invoke(context: *mut u8, code: u64) -> u64 {
    call_back(context, code)
}
/// # Safety
/// See the one for x86-64.
#[cfg(not(target_arch = "x86_64"))]
pub unsafe extern "C-unwind" fn invoke(context: *mut u8, code: u64) -> u64 {
    call_back(context, code)
}

unsafe fn call_back(context: *mut u8, code: u64) -> u64 {
    let now = NOW.get().cast::<Run>();
    assert!(!now.is_null(), "no module is interpreted on this thread");
    let run = &*now;
    let at = code.wrapping_sub(CODE);
    let area = context.add(abi::AREA as usize).cast::<u64>();
    let params = usize::try_from(at).ok().and_then(|at| run.module.funcs.get(at)).map(|f| f.params.len());
    let result = match params {
        None => Err(format!("the runtime calls {code:#x}, which is no code of this module")),
        Some(n) => {
            let args: Vec<u64> = (0..n).map(|i| area.add(i).read()).collect();
            run.run(context, at as u32, &args)
        }
    };
    match result {
        Ok(results) => {
            results[1..].iter().enumerate().for_each(|(i, x)| area.add(i).write(*x));
            results[0]
        }
        Err(text) => {
            // The runtime may catch what unwinds, so it is kept here as well.
            run.broken.replace(Some(text.clone()));
            resume_unwind(Box::new(text))
        }
    }
}

enum Next {
    Values(Vec<u64>),
    Call(u32, Vec<u64>),
}

/// With status 1 nothing else is given, except for the first `kept` results.
fn status(results: &[u64], kept: usize) -> Res {
    match results.first() {
        Some(0) => Ok(()),
        Some(1) if results.iter().skip(kept).all(|x| *x == 0) => Ok(()),
        Some(1) => Err("the status is 1, and another result is not 0".into()),
        _ => Err("the status is neither 0 nor 1".into()),
    }
}

/// The memory at `base + n`, when this can be an address of `size` bytes
fn place(base: u64, n: i64, size: u32) -> Res<*mut u8> {
    let at = base.wrapping_add(n as u64);
    if base < 4096 || at < 4096 {
        return Err("null is no place in memory".into());
    }
    if at >= 1 << 47 {
        return Err(format!("{at:#x} is no address"));
    }
    if !at.is_multiple_of(size as u64) {
        return Err(format!("{at:#x} is no multiple of {size}"));
    }
    Ok(at as *mut u8)
}

fn whole(op: IntOp, a: i64, b: i64) -> Res<i64> {
    if matches!(op, IntOp::Div | IntOp::Rem) && (b == 0 || (a == i64::MIN && b == -1)) {
        return Err("this cannot be divided".into());
    }
    if matches!(op, IntOp::Shl | IntOp::Shr | IntOp::Sar) && !(0..64).contains(&b) {
        return Err("a shift is 0 to 63".into());
    }
    Ok(match op {
        IntOp::Add => a.wrapping_add(b),
        IntOp::Sub => a.wrapping_sub(b),
        IntOp::Mul => a.wrapping_mul(b),
        IntOp::Div => a / b,
        IntOp::Rem => a % b,
        IntOp::And => a & b,
        IntOp::Or => a | b,
        IntOp::Xor => a ^ b,
        IntOp::Shl => a << b,
        IntOp::Shr => ((a as u64) >> b) as i64,
        IntOp::Sar => a >> b,
    })
}

const QUIET: u64 = 1 << 51;
const NEW_NAN: u64 = 0xfff8_0000_0000_0000;

fn floats(op: FloatOp, a: f64, b: f64) -> u64 {
    // Rust does not say which NaN comes out, and docs/ir.md does.
    if a.is_nan() || b.is_nan() {
        return if a.is_nan() { a } else { b }.to_bits() | QUIET;
    }
    let x = match op {
        FloatOp::Add => a + b,
        FloatOp::Sub => a - b,
        FloatOp::Mul => a * b,
        FloatOp::Div => a / b,
    };
    if x.is_nan() {
        NEW_NAN
    } else {
        x.to_bits()
    }
}

fn one(op: One, x: u64) -> Res<u64> {
    let float = f64::from_bits(x);
    Ok(match op {
        One::FloatNeg => x ^ (1 << 63),
        One::FloatAbs => x & !(1 << 63),
        One::Sqrt if float.is_nan() => x | QUIET,
        One::Sqrt if float < 0.0 => NEW_NAN,
        One::Sqrt => float.sqrt().to_bits(),
        One::ToFloat => (x as i64 as f64).to_bits(),
        One::ToInt => {
            // 2^63 is a Float, and the largest Int is not.
            if !(float >= i64::MIN as f64 && float < -(i64::MIN as f64)) {
                return Err("the Float does not fit into an Int".into());
            }
            float as i64 as u64
        }
        One::Bits | One::Unbits | One::Word => x,
        One::Not => 1 - x,
    })
}
