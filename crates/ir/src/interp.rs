//! Runs the IR as `docs/ir.md` says it, one instruction after the other. It is slow and simple: it is there to tell a mistake of the
//! lowering from a mistake of the machine code.
//!
//! Memory is real memory, so that the same functions of the runtime work for it and for machine code. What cannot be checked is an
//! address that is wrong. What can be checked stops the run with a message: a division that the IR does not allow, a Bool that is neither
//! 0 nor 1, code that nobody gets to, an address that is not one of a function.
use crate::*;
use std::cell::UnsafeCell;

/// The code of a function of the runtime: `extern "C" fn(context, word, ...) -> word`.
pub type Address = usize;

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The results, one word each
    Done(Vec<u64>),
    /// The error is in the context.
    Failed,
}

/// A module with its data in memory and the addresses of the runtime.
pub struct Program<'m> {
    pub module: &'m Module,
    data: Vec<Box<[UnsafeCell<u128>]>>,
    /// The address of the n-th cell stands for the code of the n-th function.
    code: Box<[u64]>,
    runtime: Vec<Address>,
    drop: Address,
}

/// What a number is that means nothing, such as the result of an addition that does not fit, or memory that nobody wrote. Machine code has
/// something else there, so a program that uses it is found.
const NOTHING: u64 = 0xbad0_bad0_bad0_bad0;

struct Frame<'m> {
    func: &'m Func,
    block: Block,
    /// The next instruction
    at: usize,
    vals: Vec<u64>,
    slots: Vec<Box<[UnsafeCell<u128>]>>,
}

fn memory(bytes: usize, fill: u128) -> Box<[UnsafeCell<u128>]> {
    (0..bytes.div_ceil(16).max(1)).map(|_| UnsafeCell::new(fill)).collect()
}

/// Puts data in memory and looks up the functions of the runtime by their names. The module has passed `verify`.
pub fn load<'m>(module: &'m Module, find: &dyn Fn(&str) -> Option<Address>) -> Result<Program<'m>, String> {
    let find = |name: &str| find(name).ok_or_else(|| format!("the runtime has no function {name}"));
    let runtime = module.runtime.iter().map(|r| find(&r.name)).collect::<Result<Vec<_>, _>>()?;
    let drop = module.runtime(DROP).map_or(0, |f| runtime[f as usize]);
    let code: Box<[u64]> = module.funcs.iter().map(|_| 0).collect();
    let data: Vec<_> = module.data.iter().map(|d| memory(d.size(), 0)).collect();
    let program = Program { module, data, code, runtime, drop };
    for (d, data) in module.data.iter().enumerate() {
        let mut to = program.data_at(d as u32);
        for item in &data.items {
            let word = match item {
                Item::I64(x) => *x as u64,
                Item::F64(bits) => *bits,
                Item::Code(f) => program.code_at(*f),
                Item::Data(d) => program.data_at(*d) as u64,
                Item::Bytes(bytes) => {
                    // SAFETY: `memory` made room for all items of this data.
                    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) };
                    to = to.wrapping_add(bytes.len());
                    continue;
                }
            };
            // SAFETY: as above.
            unsafe { to.cast::<u64>().write_unaligned(word) };
            to = to.wrapping_add(8);
        }
    }
    Ok(program)
}

impl<'m> Program<'m> {
    fn data_at(&self, d: u32) -> *mut u8 {
        self.data[d as usize].as_ptr() as *mut u8
    }
    fn code_at(&self, f: u32) -> u64 {
        &self.code[f as usize] as *const u64 as u64
    }

    fn frame(&self, func: u32, args: &[u64]) -> Frame<'m> {
        let func = &self.module.funcs[func as usize];
        let mut vals = vec![NOTHING; func.values.len()];
        func.params().iter().zip(args).for_each(|(p, x)| vals[*p as usize] = *x);
        let nothing = (NOTHING as u128) << 64 | NOTHING as u128;
        let slots = func.slots.iter().map(|bytes| memory(*bytes as usize, nothing)).collect();
        Frame { func, block: 0, at: 0, vals, slots }
    }

    /// Calls a function with one word for each argument: a Float is its bits, a Bool 0 or 1. `budget` is how many instructions may run, so
    /// that a loop without end is noticed. Err is a mistake in the module or in the interpreter, never an error of the program.
    ///
    /// # Safety
    /// `context` leads to at least `context::SIZE` bytes that the functions of the runtime know, and the module has passed `verify` and
    /// uses addresses correctly.
    pub unsafe fn run(&self, context: *mut u8, func: u32, args: &[u64], budget: &mut u64) -> Result<Outcome, String> {
        let func = self.module.funcs.get(func as usize).map(|_| func).ok_or("there is no such function")?;
        if self.module.funcs[func as usize].params().len() != args.len() {
            return Err(format!("@{} does not take {} arguments", self.module.funcs[func as usize].name, args.len()));
        }
        let mut frames = vec![self.frame(func, args)];
        loop {
            let depth = frames.len() - 1;
            let frame = &mut frames[depth];
            let (func, block) = (frame.func, frame.block);
            let here = |msg: String| format!("@{} ^{block}: {msg}", func.name);
            *budget = budget.checked_sub(1).ok_or_else(|| here("it runs for too long".into()))?;
            let code = &func.blocks[block as usize];
            if let Some(inst) = code.insts.get(frame.at) {
                frame.at += 1;
                let callee = match &inst.op {
                    Op::Call(f, args) => Some((*f, args)),
                    Op::CallIndirect(code, sig, args) => {
                        let (at, first) = (frame.vals[*code as usize], self.code.as_ptr() as u64);
                        let f = at.wrapping_sub(first) / 8;
                        if !at.wrapping_sub(first).is_multiple_of(8) || f as usize >= self.code.len() {
                            return Err(here(format!("%{code} is not the address of a function")));
                        }
                        if self.module.funcs[f as usize].sig() != self.module.sigs[*sig as usize] {
                            return Err(here(format!("@{} has another signature", self.module.funcs[f as usize].name)));
                        }
                        Some((f as u32, args))
                    }
                    _ => None,
                };
                if let Some((f, args)) = callee {
                    let args: Vec<u64> = args.iter().map(|v| frame.vals[*v as usize]).collect();
                    frames.push(self.frame(f, &args));
                    continue;
                }
                // SAFETY: what the caller promised.
                unsafe { self.inst(context, frame, inst) }.map_err(here)?;
                continue;
            }

            let val = |v: &Val| frame.vals[*v as usize];
            let to = match &code.end {
                End::Jump(t) => t,
                End::Branch { cond, yes, no } => {
                    if val(cond) == 1 {
                        yes
                    } else {
                        no
                    }
                }
                End::Switch { value, cases, other } => cases.iter().find(|(x, _)| *x as u64 == val(value)).map_or(other, |(_, t)| t),
                End::Unreachable => return Err(here("nobody should get here".into())),
                End::Return(_) | End::Fail => {
                    let (mut results, failed) = match &code.end {
                        End::Return(values) => (values.iter().map(val).collect(), false),
                        _ => (vec![NOTHING; func.results.len()], true),
                    };
                    frames.pop();
                    let Some(caller) = frames.last_mut() else {
                        return Ok(if failed { Outcome::Failed } else { Outcome::Done(results) });
                    };
                    if func.fails {
                        results.push(failed as u64);
                    }
                    let inst = &caller.func.blocks[caller.block as usize].insts[caller.at - 1];
                    inst.results().zip(results).for_each(|(v, x)| caller.vals[v as usize] = x);
                    continue;
                }
            };
            // All at once: a parameter can be an argument of the same jump.
            let args: Vec<u64> = to.args.iter().map(val).collect();
            func.blocks[to.block as usize].params.iter().zip(args).for_each(|(p, x)| frame.vals[*p as usize] = x);
            (frame.block, frame.at) = (to.block, 0);
        }
    }

    /// Everything but the calls of functions of the module.
    unsafe fn inst(&self, context: *mut u8, frame: &mut Frame, inst: &Inst) -> Result<(), String> {
        let val = |v: &Val| frame.vals[*v as usize];
        let int = |v: &Val| frame.vals[*v as usize] as i64;
        let float = |v: &Val| f64::from_bits(frame.vals[*v as usize]);
        let ptr = |v: &Val| frame.vals[*v as usize] as *mut u8;
        let cell = |at: i32| context.wrapping_offset(at as isize).cast::<u64>();
        // The number and whether it is wrong
        let checked = |x: Option<i64>| [x.map_or(NOTHING, |x| x as u64), x.is_none() as u64];
        let mut second = None;
        let first = match &inst.op {
            Op::Int(x) => *x as u64,
            Op::Float(bits) => *bits,
            Op::Bool(b) => *b as u64,
            Op::Null => 0,
            Op::Data(d, at) => self.data_at(*d).wrapping_offset(*at as isize) as u64,
            Op::Code(f) => self.code_at(*f),
            Op::Slot(s) => frame.slots[*s as usize].as_ptr() as u64,
            Op::Bin(op, a, b) => bin(*op, int(a), int(b))? as u64,
            Op::Checked(op, a, b) => {
                let (a, b) = (int(a), int(b));
                let [x, wrong] = checked(match op {
                    Checked::Add => a.checked_add(b),
                    Checked::Sub => a.checked_sub(b),
                    Checked::Mul => a.checked_mul(b),
                    Checked::Div => a.checked_div(b),
                    Checked::Rem if b == -1 => Some(0),
                    Checked::Rem => a.checked_rem(b),
                });
                second = Some(wrong);
                x
            }
            Op::Logic(op, a, b) => match op {
                Logic::And => val(a) & val(b),
                Logic::Or => val(a) | val(b),
                Logic::Xor => val(a) ^ val(b),
            },
            Op::Compare(op, a, b) => {
                let (x, y) = (int(a), int(b));
                let (ux, uy) = (val(a), val(b));
                (match op {
                    Cmp::Eq => x == y,
                    Cmp::Ne => x != y,
                    Cmp::Lt => x < y,
                    Cmp::Le => x <= y,
                    Cmp::Gt => x > y,
                    Cmp::Ge => x >= y,
                    Cmp::Below => ux < uy,
                    Cmp::BelowEq => ux <= uy,
                    Cmp::Above => ux > uy,
                    Cmp::AboveEq => ux >= uy,
                }) as u64
            }
            Op::FloatBin(op, a, b) => {
                let (a, b) = (float(a), float(b));
                (match op {
                    FloatBin::Add => a + b,
                    FloatBin::Sub => a - b,
                    FloatBin::Mul => a * b,
                    FloatBin::Div => a / b,
                })
                .to_bits()
            }
            // Only the sign changes, also of what is not a number.
            Op::FloatUn(FloatUn::Neg, a) => val(a) ^ 1 << 63,
            Op::FloatUn(FloatUn::Abs, a) => val(a) & !(1 << 63),
            Op::FloatUn(FloatUn::Sqrt, a) => float(a).sqrt().to_bits(),
            Op::FloatCompare(op, a, b) => {
                let (a, b) = (float(a), float(b));
                (match op {
                    Cmp::Eq => a == b,
                    Cmp::Ne => a != b,
                    Cmp::Lt => a < b,
                    Cmp::Le => a <= b,
                    Cmp::Gt => a > b,
                    Cmp::Ge => a >= b,
                    _ => return Err("a Float always has a sign".into()),
                }) as u64
            }
            Op::Select(_, c, a, b) => {
                if val(c) == 1 {
                    val(a)
                } else {
                    val(b)
                }
            }
            Op::Convert(Convert::IntToFloat, a) => (int(a) as f64).to_bits(),
            Op::Convert(Convert::BoolToInt | Convert::FloatBits | Convert::BitsFloat, a) => val(a),
            Op::FloatToInt(a) => {
                const LIMIT: f64 = 9_223_372_036_854_775_808.0;
                let x = float(a);
                let [x, wrong] = checked((-LIMIT..LIMIT).contains(&x).then_some(x as i64));
                second = Some(wrong);
                x
            }
            Op::Address { base, index, scale, at } => {
                let index = index.map_or(0, |i| int(&i).wrapping_mul(*scale as i64));
                val(base).wrapping_add(index as u64).wrapping_add(*at as i64 as u64)
            }
            Op::Load { mem, base, at } => {
                let from = ptr(base).wrapping_offset(*at as isize);
                aligned(from, *mem)?;
                // SAFETY: the module uses addresses correctly.
                unsafe {
                    match mem {
                        Mem::I64 | Mem::F64 | Mem::Ptr => from.cast::<u64>().read(),
                        Mem::U32 => from.cast::<u32>().read() as u64,
                        Mem::U8 => from.read() as u64,
                        Mem::Bool => match from.read() {
                            b @ (0 | 1) => b as u64,
                            other => return Err(format!("a Bool in memory is {other}")),
                        },
                    }
                }
            }
            Op::Store { mem, base, at, value } => {
                let to = ptr(base).wrapping_offset(*at as isize);
                aligned(to, *mem)?;
                // SAFETY: as above.
                unsafe {
                    match mem {
                        Mem::I64 | Mem::F64 | Mem::Ptr => to.cast::<u64>().write(val(value)),
                        Mem::U32 => to.cast::<u32>().write(val(value) as u32),
                        Mem::U8 | Mem::Bool => to.write(val(value) as u8),
                    }
                }
                0
            }
            Op::CallRuntime(f, args) => {
                let args: Vec<u64> = args.iter().map(val).collect();
                let sig = &self.module.runtime[*f as usize].sig;
                // SAFETY: the address is the one of a function with this signature.
                let mut word = unsafe { call(self.runtime[*f as usize], context, &args)? };
                if sig.fails {
                    if word > 1 {
                        return Err(format!("the runtime said {word} and not 0 or 1"));
                    }
                    let failed = word;
                    // SAFETY: the cell is in the context.
                    word = if failed == 1 { NOTHING } else { unsafe { cell(context::OUT).read() } };
                    if sig.results.is_empty() {
                        word = failed;
                    } else {
                        second = Some(failed);
                    }
                }
                if sig.results.first() == Some(&Type::Bool) && word > 1 && word != NOTHING {
                    return Err(format!("the runtime gave the Bool {word}"));
                }
                word
            }
            Op::Retain { object, maybe } => {
                if !(*maybe && val(object) == 0) {
                    let count = ptr(object).cast::<u64>();
                    // SAFETY: it is an object, which begins with the number of its owners.
                    unsafe { count.write(count.read().wrapping_add(1)) };
                }
                0
            }
            Op::Release { object, ty, maybe } => {
                if !(*maybe && val(object) == 0) {
                    let count = ptr(object).cast::<u64>();
                    // SAFETY: as above, and `verify` made sure that `drop` is there.
                    unsafe {
                        let left = count.read().wrapping_sub(1);
                        count.write(left);
                        if left == 0 {
                            call(self.drop, context, &[val(object), *ty as u64])?;
                        }
                    }
                }
                0
            }
            // SAFETY: as above.
            Op::Unique(a) => unsafe { (ptr(a).cast::<u64>().read() == 1) as u64 },
            // SAFETY: the cells are in the context, for all that follow.
            Op::Step(n) => unsafe { take(cell(context::FUEL), val(n)) },
            Op::Enter => unsafe { take(cell(context::ROOM), 1) },
            Op::Leave => unsafe {
                cell(context::ROOM).write(cell(context::ROOM).read().wrapping_add(1));
                0
            },
            Op::Place(p) => unsafe {
                if cell(context::PLACE).read() == 0 {
                    cell(context::PLACE).write(p.cell());
                }
                0
            },
            Op::Call(..) | Op::CallIndirect(..) => return Err("a call in the wrong place".into()),
        };
        for (v, x) in inst.results().zip([Some(first), second].into_iter().flatten()) {
            frame.vals[v as usize] = x;
        }
        Ok(())
    }
}

/// Takes so much from a cell. 1 when there is less, and then it stays as it is.
unsafe fn take(cell: *mut u64, n: u64) -> u64 {
    // SAFETY: what the caller promised.
    unsafe {
        let Some(left) = cell.read().checked_sub(n) else { return 1 };
        cell.write(left);
    }
    0
}

fn aligned(at: *mut u8, mem: Mem) -> Result<(), String> {
    if (at as usize) < 4096 {
        return Err(format!("memory at {at:?}"));
    }
    if !(at as usize).is_multiple_of(mem.size() as usize) {
        return Err(format!("{mem:?} at {at:?}, which {} does not divide", mem.size()));
    }
    Ok(())
}

fn bin(op: Bin, a: i64, b: i64) -> Result<i64, String> {
    Ok(match op {
        Bin::Add => a.wrapping_add(b),
        Bin::Sub => a.wrapping_sub(b),
        Bin::Mul => a.wrapping_mul(b),
        Bin::MulHigh => ((a as i128 * b as i128) >> 64) as i64,
        Bin::Div | Bin::Rem if b == 0 || b == -1 => return Err(format!("idiv and irem do not allow {b}")),
        Bin::Div => a / b,
        Bin::Rem => a % b,
        Bin::And => a & b,
        Bin::Or => a | b,
        Bin::Xor => a ^ b,
        Bin::Shl => a.wrapping_shl(b as u32 & 63),
        Bin::Shr => a.wrapping_shr(b as u32 & 63),
        Bin::ShrZero => ((a as u64) >> (b as u32 & 63)) as i64,
    })
}

/// Calls a function with the convention of the runtime: the context, then words, and one word back.
///
/// # Safety
/// The address is the one of an `extern "C"` function with one argument for the context and one for each word.
pub unsafe fn call(f: Address, context: *mut u8, a: &[u64]) -> Result<u64, String> {
    use std::mem::transmute;
    type C = *mut u8;
    type W = u64;
    // SAFETY: what the caller promised.
    Ok(unsafe {
        match a.len() {
            0 => transmute::<Address, unsafe extern "C" fn(C) -> W>(f)(context),
            1 => transmute::<Address, unsafe extern "C" fn(C, W) -> W>(f)(context, a[0]),
            2 => transmute::<Address, unsafe extern "C" fn(C, W, W) -> W>(f)(context, a[0], a[1]),
            3 => transmute::<Address, unsafe extern "C" fn(C, W, W, W) -> W>(f)(context, a[0], a[1], a[2]),
            4 => transmute::<Address, unsafe extern "C" fn(C, W, W, W, W) -> W>(f)(context, a[0], a[1], a[2], a[3]),
            5 => transmute::<Address, unsafe extern "C" fn(C, W, W, W, W, W) -> W>(f)(context, a[0], a[1], a[2], a[3], a[4]),
            6 => transmute::<Address, unsafe extern "C" fn(C, W, W, W, W, W, W) -> W>(f)(context, a[0], a[1], a[2], a[3], a[4], a[5]),
            7 => transmute::<Address, unsafe extern "C" fn(C, W, W, W, W, W, W, W) -> W>(f)(
                context, a[0], a[1], a[2], a[3], a[4], a[5], a[6],
            ),
            n => return Err(format!("a function of the runtime with {n} arguments")),
        }
    })
}
