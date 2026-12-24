//! Random functions of the IR: the interpreter and the machine code have to agree on the results, on the error and its place, on the
//! steps, on the open calls and on the memory. Each case follows from its number alone.
//!
//! `RANDOM_FROM` and `RANDOM_COUNT` choose other cases, and `RANDOM_KEEP` writes each one to `random.tir` in the folder for temporary files
//! of the target before it is run, for one that ends the process.
mod common;
use common::{machine, SYSTEMS};
use tanda_ir::build::Builder;
use tanda_ir::{interp, text, toy, verify, *};
use Type::*;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())]
    }
    fn int(&mut self) -> i64 {
        match self.below(6) {
            0 => self.of(&[i64::MIN, i64::MIN + 1, i64::MAX, i64::MAX - 1, -1, 0, 1]),
            1 => self.of(&[i32::MIN as i64, i32::MIN as i64 - 1, i32::MAX as i64, i32::MAX as i64 + 1, u32::MAX as i64, 1 << 32]),
            2 => 1 << self.below(64),
            3 => self.next() as i64,
            _ => self.below(200) as i64 - 60,
        }
    }
    fn float(&mut self) -> f64 {
        match self.below(4) {
            0 => self.of(&[0.0, -0.0, 1.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, f64::MAX, f64::MIN_POSITIVE, 5e-324]),
            1 => self.of(&[9223372036854775807.0, -9223372036854775808.0, 9223372036854774784.0, -9223372036854777856.0, 0.5, -0.5]),
            2 => f64::from_bits(self.next()),
            _ => (self.below(2000) as f64 - 1000.0) / 8.0,
        }
    }
    fn word(&mut self, ty: Type) -> u64 {
        match ty {
            I64 => self.int() as u64,
            F64 => self.float().to_bits(),
            Bool => self.next() & 1,
            Ptr => 0,
        }
    }
}

/// How the functions of one case look
#[derive(Clone, Copy)]
struct Shape {
    /// Statements in the outermost block
    size: usize,
    /// Of ten choices of a value, so many go to an old one instead of a new one: this keeps many alive.
    old: usize,
    floats: usize,
    calls: usize,
}

struct Gen<'a> {
    r: &'a mut Random,
    m: &'a mut Module,
    b: Builder,
    shape: Shape,
    /// What can be used here: whole numbers, floats, bools
    vals: [Vec<Val>; 3],
    slots: Vec<(Val, u32)>,
    depth: usize,
    loops: usize,
    /// Position in the module
    index: usize,
}

const TYPES: [Type; 3] = [I64, F64, Bool];
const BINS: [Bin; 10] =
    [Bin::Add, Bin::Sub, Bin::Mul, Bin::MulHigh, Bin::And, Bin::Or, Bin::Xor, Bin::Shl, Bin::Shr, Bin::ShrZero];
const CMPS: [Cmp; 10] =
    [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::Gt, Cmp::Ge, Cmp::Below, Cmp::BelowEq, Cmp::Above, Cmp::AboveEq];

fn class(ty: Type) -> usize {
    match ty {
        I64 => 0,
        F64 => 1,
        _ => 2,
    }
}

impl Gen<'_> {
    fn keep(&mut self, v: Val) -> Val {
        self.vals[class(self.b.func.values[v as usize])].push(v);
        v
    }

    fn op(&mut self, op: Op) -> Val {
        let v = self.b.op(op);
        self.keep(v)
    }

    fn val(&mut self, ty: Type) -> Val {
        let list = &self.vals[class(ty)];
        if list.is_empty() || self.r.one_in(8) {
            return match ty {
                I64 => Op::Int(self.r.int()),
                F64 => Op::Float(self.r.float().to_bits()),
                _ => Op::Bool(self.r.one_in(2)),
            }
            .made(&mut self.b);
        }
        let len = list.len();
        let at = if self.r.below(10) < self.shape.old { self.r.below(len) } else { len - 1 - self.r.below(len.min(4)) };
        self.vals[class(ty)][at]
    }

    fn some(&mut self, types: &[Type]) -> Vec<Val> {
        types.iter().map(|t| self.val(*t)).collect()
    }

    fn cold(&mut self, inside: impl FnOnce(&mut Self)) -> Block {
        let block = self.b.cold_block(&[]);
        let here = std::mem::replace(&mut self.b.block, block);
        inside(self);
        self.b.block = here;
        block
    }

    /// Leaves the function with an error.
    fn fail(&mut self) {
        let start = self.r.below(100_000) as u32;
        let place = Place { start, end: start + self.r.below(50) as u32 };
        if !self.b.func.fails {
            let results = self.b.func.results.clone();
            let results = self.some(&results);
            return self.b.end(End::Return(results));
        }
        if self.r.one_in(2) {
            let args = self.some(&[I64, I64, I64]);
            let f = self.m.runtime("fail_int").unwrap();
            self.b.emit(Op::CallRuntime(f, args), &[]);
        }
        self.b.op(Op::Place(place));
        self.b.end(End::Fail);
    }

    /// Goes on only when the value is false.
    fn guard(&mut self, bad: Val) {
        let lens = self.vals.each_ref().map(Vec::len);
        let cold = self.cold(|g| g.fail());
        self.cut(lens);
        self.b.leave_if(bad, cold);
    }

    fn cut(&mut self, lens: [usize; 3]) {
        self.vals.iter_mut().zip(lens).for_each(|(v, len)| v.truncate(len));
    }

    fn checked(&mut self) {
        let op = self.r.of(&[Checked::Add, Checked::Sub, Checked::Mul, Checked::Div, Checked::Rem]);
        let args = self.some(&[I64, I64]);
        let v = self.b.op(Op::Checked(op, args[0], args[1]));
        match self.r.below(4) {
            // The result is only used when it means something.
            0 => {
                let other = self.val(I64);
                self.op(Op::Select(I64, v + 1, other, v));
                self.keep(v + 1);
            }
            1 => {
                // The cold block gives another number.
                let next = self.b.new_block(&[I64]);
                let cold = self.cold(|g| {
                    let list = g.some(&[I64, I64]);
                    let x = g.b.op(Op::Bin(Bin::Xor, list[0], list[1]));
                    g.b.jump(next, &[x]);
                });
                let to = |block, args: &[Val]| Target { block, args: args.to_vec() };
                self.b.end(End::Branch { cond: v + 1, yes: to(cold, &[]), no: to(next, &[v]) });
                self.b.block = next;
                let p = self.b.param(next, 0);
                self.keep(p);
            }
            _ => {
                self.guard(v + 1);
                self.keep(v);
            }
        }
    }

    fn call(&mut self) {
        let step = self.r.one_in(3);
        if step {
            let x = self.b.int(self.r.clone_small());
            let out = self.b.op(Op::Step(x));
            let next = self.b.new_block(&[]);
            let cold = self.b.cold_block(&[]);
            self.b.branch(out, cold, next);
            self.b.block = cold;
            let more = self.m.runtime("more").unwrap();
            let bad = self.b.emit(Op::CallRuntime(more, vec![x]), &[Bool]);
            let end = self.cold(|g| g.fail());
            self.b.branch(bad, end, next);
            self.b.block = next;
        }
        if self.index == 0 || self.r.one_in(3) {
            return self.runtime();
        }
        let deep = self.r.one_in(2);
        if deep {
            let bad = self.b.op(Op::Enter);
            self.guard(bad);
        }
        let f = self.r.below(self.index) as u32;
        let sig = self.m.funcs[f as usize].sig();
        let args = self.some(&sig.params);
        let first = if self.r.one_in(3) {
            let code = self.b.op(Op::Code(f));
            let n = self.m.sig(sig.clone());
            self.b.emit(Op::CallIndirect(code, n, args), &sig.outs())
        } else {
            self.b.emit(Op::Call(f, args), &sig.outs())
        };
        if deep {
            self.b.op(Op::Leave);
        }
        if sig.fails {
            self.guard(first + sig.results.len() as u32);
        }
        for i in 0..sig.results.len() as u32 {
            self.keep(first + i);
        }
    }

    fn runtime(&mut self) {
        let find = |m: &Module, name: &str| m.runtime(name).unwrap();
        match self.r.below(4) {
            0 => {
                let args = self.some(&[I64; 7]);
                let args: Vec<Val> = args.into_iter().map(|x| self.small(x, 9)).collect();
                let v = self.b.emit(Op::CallRuntime(find(self.m, "digits"), args), &[I64]);
                self.keep(v);
            }
            1 => {
                let x = self.val(I64);
                let v = self.b.emit(Op::CallRuntime(find(self.m, "half"), vec![x]), &[I64, Bool]);
                self.guard(v + 1);
                self.keep(v);
            }
            _ => {
                let x = self.val(I64);
                let v = self.b.emit(Op::CallRuntime(find(self.m, "noise"), vec![x]), &[I64]);
                self.keep(v);
            }
        }
    }

    /// The lowest bits of a number: at most `max`, which is one less than a power of 2 or 9
    fn small(&mut self, x: Val, max: i64) -> Val {
        let mask = self.b.int(max);
        self.b.op(Op::Bin(Bin::And, x, mask))
    }

    fn memory(&mut self) {
        if self.slots.is_empty() || self.r.one_in(6) && self.b.block == 0 {
            let words = self.r.of(&[1u32, 2, 4, 8, 32]);
            let slot = self.b.slot(8 * words);
            let at = self.b.op(Op::Slot(slot));
            // Nothing is read before it is written.
            for w in 0..words {
                let x = self.val(I64);
                self.b.store(Mem::I64, at, 8 * w as i32, x);
            }
            self.slots.push((at, words));
            return;
        }
        let n = self.r.below(self.slots.len());
        let (base, words) = self.slots[n];
        let mem = self.r.of(&[Mem::I64, Mem::I64, Mem::F64, Mem::U8, Mem::U32]);
        let size = match mem {
            Mem::U8 => 1,
            Mem::U32 => 4,
            _ => 8,
        };
        let count = 8 * words as i64 / size;
        let (base, at) = if self.r.one_in(2) {
            let index = self.val(I64);
            let index = self.small(index, count - 1);
            (self.b.op(Op::Address { base, index: Some(index), scale: size as i32, at: 0 }), 0)
        } else {
            (base, (self.r.below(count as usize) as i64 * size) as i32)
        };
        if self.r.one_in(2) {
            let v = self.val(mem.ty());
            self.b.store(mem, base, at, v);
        } else {
            let v = self.b.load(mem, base, at);
            self.keep(v);
        }
        // Reading, changing and writing the same place
        if mem == Mem::I64 && self.r.one_in(3) {
            let (old, x) = (self.b.load(mem, base, at), self.val(I64));
            let op = self.r.of(&[Bin::Add, Bin::Sub, Bin::And, Bin::Or, Bin::Xor]);
            let new = self.b.op(Op::Bin(op, old, x));
            self.b.store(mem, base, at, new);
        }
    }

    /// A counter with owners. At the end nobody is left.
    fn object(&mut self) {
        let size = self.b.int(16);
        let new = self.m.runtime("new").unwrap();
        let object = self.b.emit(Op::CallRuntime(new, vec![size]), &[Ptr, Bool]);
        let x = self.val(I64);
        self.b.store(Mem::I64, object, object::BODY, x);
        let maybe = self.r.one_in(2);
        let extra = self.r.below(3);
        for _ in 0..extra {
            self.b.op(Op::Retain { object, maybe });
        }
        self.op(Op::Unique(object));
        if self.r.one_in(2) {
            let null = self.b.op(Op::Null);
            let cond = self.val(Bool);
            let other = self.b.op(Op::Select(Ptr, cond, object, null));
            self.b.op(Op::Retain { object: other, maybe: true });
            self.op(Op::Compare(Cmp::Eq, other, null));
            self.b.op(Op::Release { object: other, ty: 0, maybe: true });
        }
        let v = self.b.load(Mem::I64, object, object::BODY);
        self.keep(v);
        for _ in 0..=extra {
            self.b.op(Op::Release { object, ty: 0, maybe });
        }
    }

    fn plain(&mut self) {
        if self.r.below(10) < self.shape.floats {
            let a = self.some(&[F64, F64]);
            let (a, b) = (a[0], a[1]);
            match self.r.below(9) {
                0..=3 => {
                    let op = self.r.of(&[FloatBin::Add, FloatBin::Sub, FloatBin::Mul, FloatBin::Div]);
                    self.op(Op::FloatBin(op, a, b))
                }
                4 => {
                    let op = self.r.of(&[FloatUn::Neg, FloatUn::Abs, FloatUn::Sqrt]);
                    self.op(Op::FloatUn(op, a))
                }
                5 => {
                    let cmp = self.r.of(&CMPS[..6]);
                    self.op(Op::FloatCompare(cmp, a, b))
                }
                6 => {
                    let x = self.val(I64);
                    let kind = self.r.of(&[Convert::IntToFloat, Convert::BitsFloat]);
                    self.op(Op::Convert(kind, x))
                }
                7 => self.op(Op::Convert(Convert::FloatBits, a)),
                _ => {
                    let v = self.b.op(Op::FloatToInt(a));
                    let zero = self.b.int(0);
                    self.keep(v + 1);
                    self.op(Op::Select(I64, v + 1, zero, v))
                }
            };
            return;
        }
        let a = self.some(&[I64, I64]);
        let (a, b) = (a[0], a[1]);
        match self.r.below(12) {
            0..=4 => {
                let op = self.r.of(&BINS);
                self.op(Op::Bin(op, a, b));
            }
            5 => {
                let op = self.r.of(&[Bin::Div, Bin::Rem]);
                // Neither 0 nor -1
                let by = if self.r.one_in(2) {
                    let by = match self.r.int() {
                        0 | -1 => 7,
                        by => by,
                    };
                    self.b.int(by)
                } else {
                    let (one, by) = (self.b.int(2), self.b.op(Op::Bin(Bin::And, b, a)));
                    let mask = self.b.int(!1);
                    let even = self.b.op(Op::Bin(Bin::And, by, mask));
                    self.b.op(Op::Bin(Bin::Or, even, one))
                };
                self.op(Op::Bin(op, a, by));
            }
            6 => {
                let cmp = self.r.of(&CMPS);
                self.op(Op::Compare(cmp, a, b));
            }
            7 => {
                let c = self.some(&[Bool, Bool]);
                let op = self.r.of(&[Logic::And, Logic::Or, Logic::Xor]);
                self.op(Op::Logic(op, c[0], c[1]));
            }
            8 => {
                let c = self.val(Bool);
                self.op(Op::Convert(Convert::BoolToInt, c));
            }
            9 | 10 => {
                let ty = self.r.of(&TYPES);
                let v = self.some(&[Bool, ty, ty]);
                self.op(Op::Select(ty, v[0], v[1], v[2]));
            }
            _ => {
                // The smaller or the larger one
                let cmp = self.r.of(&CMPS[2..6]);
                let c = self.b.op(Op::Compare(cmp, a, b));
                self.op(Op::Select(I64, c, a, b));
            }
        }
    }

    fn types(&mut self, max: usize) -> Vec<Type> {
        let count = self.r.below(max + 1);
        (0..count).map(|_| if self.r.below(10) < self.shape.floats { F64 } else { self.r.of(&[I64, I64, I64, Bool]) }).collect()
    }

    /// Two or more ways that come together again. Each hands something over.
    fn fork(&mut self) {
        let types = self.types(4);
        let next = self.b.new_block(&types);
        let ways = if self.r.one_in(2) { 2 } else { 2 + self.r.below(9) };
        let mut targets = vec![];
        let lens = self.vals.each_ref().map(Vec::len);
        let slots = self.slots.len();
        let (here, cond, value) = (self.b.block, self.val(Bool), self.val(I64));
        for _ in 0..ways {
            if self.r.one_in(4) {
                self.b.block = here;
                targets.push(Target { block: next, args: self.some(&types) });
                continue;
            }
            // Some blocks take what the jump hands over.
            let wants = self.types(2);
            self.b.block = here;
            let args = self.some(&wants);
            let block = if self.r.one_in(5) { self.b.cold_block(&wants) } else { self.b.new_block(&wants) };
            targets.push(Target { block, args });
            let inside = self.vals.each_ref().map(Vec::len);
            self.b.block = block;
            for i in 0..wants.len() {
                let p = self.b.param(block, i);
                self.keep(p);
            }
            self.block(self.shape.size / 3);
            let args = self.some(&types);
            self.b.jump(next, &args);
            self.cut(inside);
            self.slots.truncate(slots);
        }
        self.b.block = here;
        let other = targets.pop().unwrap();
        let end = if ways == 2 && self.r.one_in(2) {
            End::Branch { cond, yes: targets.pop().unwrap(), no: other }
        } else {
            let first = self.r.int().clamp(i64::MIN + 100, i64::MAX - 1000);
            let far = if self.r.one_in(2) { 1 } else { 1 + self.r.below(50) as i64 };
            let value = if self.r.one_in(3) {
                value
            } else {
                // So that it is often one of the cases
                let (low, base, far) = (self.small(value, 7), self.b.int(first), self.b.int(far));
                let low = self.b.op(Op::Bin(Bin::Mul, low, far));
                self.b.op(Op::Bin(Bin::Add, low, base))
            };
            End::Switch { value, cases: targets.into_iter().enumerate().map(|(i, t)| (first + i as i64 * far, t)).collect(), other }
        };
        self.b.end(end);
        // What was made here for the jumps does not matter behind them.
        self.cut(lens);
        self.b.block = next;
        for i in 0..types.len() {
            let p = self.b.param(next, i);
            self.keep(p);
        }
    }

    /// Runs a few times and hands values around, often in another order.
    fn round(&mut self) {
        let mut types = vec![I64];
        types.extend(self.types(6));
        let (head, body, out) = (self.b.new_block(&types), self.b.new_block(&[]), self.b.new_block(&[]));
        let times = 1 + self.r.below(6) as i64;
        let mut args = vec![self.b.int(times)];
        args.extend(self.some(&types[1..]));
        self.b.jump(head, &args);
        self.b.block = head;
        let count = self.b.param(head, 0);
        for i in 1..types.len() {
            let p = self.b.param(head, i);
            self.keep(p);
        }
        let zero = self.b.int(0);
        let more = self.b.op(Op::Compare(Cmp::Gt, count, zero));
        self.b.branch(more, body, out);
        self.b.block = body;
        let lens = self.vals.each_ref().map(Vec::len);
        let slots = self.slots.len();
        self.keep(count);
        self.loops += 1;
        self.block(self.shape.size / 2);
        self.loops -= 1;
        let one = self.b.int(1);
        let mut args = vec![self.b.op(Op::Bin(Bin::Sub, count, one))];
        for (i, ty) in types.iter().enumerate().skip(1) {
            let same: Vec<Val> = (1..types.len()).filter(|j| types[*j] == *ty).map(|j| self.b.param(head, j)).collect();
            args.push(match self.r.below(3) {
                0 => self.val(*ty),
                1 => self.r.of(&same),
                _ => self.b.param(head, i),
            });
        }
        self.b.jump(head, &args);
        self.cut(lens);
        self.slots.truncate(slots);
        self.b.block = out;
    }

    fn block(&mut self, size: usize) {
        self.depth += 1;
        for _ in 0..self.r.below(size + 1) {
            match self.r.below(20) {
                0 | 1 if self.depth < 4 => self.fork(),
                2 if self.depth < 4 && self.loops < 2 => self.round(),
                3..=5 => self.checked(),
                6..=8 if self.r.below(10) < self.shape.calls => self.call(),
                9..=11 => self.memory(),
                12 if self.r.below(10) < self.shape.calls => self.object(),
                _ => self.plain(),
            }
        }
        self.depth -= 1;
    }
}

trait Made {
    fn made(self, b: &mut Builder) -> Val;
}

impl Made for Op {
    fn made(self, b: &mut Builder) -> Val {
        b.op(self)
    }
}

impl Random {
    /// How much a step costs
    fn clone_small(&mut self) -> i64 {
        1 + self.below(4) as i64
    }
}

fn module(r: &mut Random) -> Module {
    // The functions of the toy runtime as an example declares them
    let all = "rt @noise(i64) -> (i64) limits\nrt @digits(i64, i64, i64, i64, i64, i64, i64) -> (i64) pure\nrt @half(i64) -> (i64) fails\n\
        rt @more(i64) fails limits\nrt @fail_int(i64, i64, i64)\nrt @new(i64) -> (ptr) fails\nrt @drop(ptr, i64)\n";
    let mut m = text::parse(all).expect("the declarations");
    let shape = Shape { size: r.of(&[2, 4, 8, 20, 40]), old: r.of(&[0, 3, 10]), floats: r.of(&[0, 3, 7]), calls: r.of(&[0, 3, 10]) };
    let count = 1 + r.below(4);
    for index in 0..count {
        let size = if index + 1 == count { shape.size } else { shape.size.min(8) };
        let max = r.of(&[2, 5, 16]);
        let some = |r: &mut Random, max: usize| -> Vec<Type> {
            let count = r.below(max + 1);
            (0..count).map(|_| if r.below(10) < shape.floats { F64 } else { r.of(&[I64, I64, Bool]) }).collect()
        };
        let (params, results) = (some(r, max), some(r, max));
        let fails = !r.one_in(4);
        let b = Builder::new(&format!("f{index}"), &params, &results, fails);
        let shape = Shape { size, ..shape };
        let mut g = Gen { r, m: &mut m, b, shape, vals: Default::default(), slots: vec![], depth: 0, loops: 0, index };
        for i in 0..params.len() {
            let p = g.b.param(0, i);
            g.keep(p);
        }
        // Many values that live until the end
        let many = if g.r.one_in(3) { 5 + g.r.below(35) } else { 0 };
        let mut kept = vec![];
        for _ in 0..many {
            let ty = if g.r.below(10) < shape.floats { F64 } else { I64 };
            let v = g.some(&[ty, ty]);
            kept.push(match ty {
                F64 => g.op(Op::FloatBin(FloatBin::Add, v[0], v[1])),
                _ => g.op(Op::Bin(Bin::Sub, v[0], v[1])),
            });
        }
        g.block(size);
        if g.r.one_in(10) {
            g.fail();
        } else {
            let mut sum = g.b.int(0);
            for v in kept {
                let v = if g.b.func.values[v as usize] == F64 { g.b.op(Op::Convert(Convert::FloatBits, v)) } else { v };
                sum = g.b.op(Op::Bin(Bin::Xor, sum, v));
            }
            g.keep(sum);
            let mut out = g.some(&results);
            if let Some(i) = results.iter().position(|t| *t == I64) {
                out[i] = sum;
            }
            g.b.end(End::Return(out));
        }
        let func = g.b.func;
        m.funcs.push(func);
        m.doors.push(index as u32);
    }
    m
}

/// What can be seen of a run from outside
#[derive(Debug, PartialEq)]
struct Seen {
    results: Option<Vec<u64>>,
    fuel: u64,
    rest: u64,
    room: u64,
    place: u64,
    objects: i64,
    code: &'static str,
}

fn seen(results: Option<Vec<u64>>, c: &toy::Context) -> Seen {
    Seen { results, fuel: c.fuel, rest: c.rest, room: c.room, place: c.place, objects: c.objects, code: c.code }
}

#[derive(Default)]
struct Tally {
    runs: u32,
    failed: u32,
    skipped: u32,
    bytes: usize,
}

fn case(number: u64, tally: &mut Tally) {
    let mut r = Random(number.wrapping_mul(0x1234_5678_9abc_def1));
    let m = module(&mut r);
    let print = || {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("random.tir");
        std::fs::write(&path, text::print(&m)).unwrap();
        path
    };
    if std::env::var_os("RANDOM_KEEP").is_some() {
        print();
        eprintln!("case {number}");
    }
    if let Err(e) = verify::verify(&m) {
        panic!("case {number}, {}: {e}", print().display());
    }
    let machines = SYSTEMS.map(|s| machine(&m, s).unwrap_or_else(|e| panic!("case {number}, {s:?}, {}: {e}", print().display())));
    tally.bytes += machines[0].object.code.len();
    let program = interp::load(&m, &toy::find).unwrap();
    for _ in 0..4 {
        let func = if r.one_in(4) { r.below(m.funcs.len()) } else { m.funcs.len() - 1 } as u32;
        let args: Vec<u64> = m.funcs[func as usize].sig().params.iter().map(|t| r.word(*t)).collect();
        let limit = if r.one_in(3) { Some(r.below(60) as u64) } else { None };
        let new = |r: &Random| {
            let mut c = toy::Context::new(limit);
            // Sometimes nearly no room for calls
            if r.0.is_multiple_of(5) {
                c.room = r.0 / 5 % 3;
            }
            c
        };
        let mut c = new(&r);
        let mut budget = 300_000;
        // SAFETY: the generator only makes addresses of slots and objects, inside of them.
        let right = match unsafe { program.run(std::ptr::from_mut(&mut c).cast(), func, &args, &mut budget) } {
            Ok(interp::Outcome::Done(results)) => seen(Some(results), &c),
            Ok(interp::Outcome::Failed) => seen(None, &c),
            Err(_) if budget == 0 => {
                tally.skipped += 1;
                continue;
            }
            Err(e) => panic!("case {number}, {}: {e}", print().display()),
        };
        tally.runs += 1;
        tally.failed += right.results.is_none() as u32;
        for (machine, system) in machines.iter().zip(SYSTEMS) {
            let mut c = new(&r);
            let results = machine.call(&m, std::ptr::from_mut(&mut c).cast(), func, &args);
            let found = seen(results, &c);
            if found != right {
                panic!("case {number}, {system:?}, {}\n@f{func}{args:x?} limit {limit:?}\nis    {found:x?}\nnot   {right:x?}", print().display());
            }
        }
    }
}

fn setting(name: &str) -> Option<u64> {
    std::env::var(name).ok().map(|x| x.parse().expect("a number"))
}

#[test]
fn machine_code_does_what_the_interpreter_does() {
    let from = setting("RANDOM_FROM").unwrap_or(0);
    let count = setting("RANDOM_COUNT").unwrap_or(1500);
    let mut tally = Tally::default();
    (from..from + count).for_each(|n| case(n, &mut tally));
    println!("{} runs, {} ended with an error, {} were too long, {} bytes of code", tally.runs, tally.failed, tally.skipped, tally.bytes);
    // A generator that makes nothing useful would find nothing.
    assert!(tally.runs as u64 > count * 2 && tally.failed < tally.runs / 2);
}
