//! Random modules that keep every rule of docs/ir.md, for tests of whoever reads, changes, compiles or runs modules. They end after a
//! bounded number of operations, break no promise, and leave no block behind. What they do has no meaning, but it has what makes compilers
//! wrong: many values alive at once, more parameters and results than there are registers, loops that trade values, switches, blocks on the
//! heap with their counts, function values, errors that leave from the middle, limits, and numbers from the edges.
//!
//! They call only functions of the runtime that `fake` has.
use crate::abi;
use crate::*;

/// A module, and arguments for `f0`, which is exported. Its results are no pointers, so that two runs can be compared.
#[derive(Debug, Clone)]
pub struct Made {
    pub module: Module,
    pub args: Vec<Vec<u64>>,
}

/// Always the same for the same numbers. `size` is about how many statements each function has: 5 is small, 40 is large.
pub fn module(seed: u64, size: usize) -> Made {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x1234_5678_9abc_def0);
    let mut plan = Plan::new(&mut random);
    let count = plan.funcs.len();
    let mut funcs = vec![Func::default(); count];
    // The last one first: it calls nobody, and each one may call those behind it, because then their cost is known.
    for at in (0..count).rev() {
        let mut maker = Maker::new(&plan, &mut random, at);
        maker.body(size);
        let (func, cost) = (maker.func, maker.cost);
        funcs[at] = func;
        plan.funcs[at].cost = cost;
    }
    let args = (0..8).map(|_| plan.funcs[0].params.iter().map(|ty| random.word(*ty)).collect()).collect();
    plan.module.funcs = funcs;
    plan.module.exports = vec![0];
    Made { module: plan.module, args }
}

pub struct Random(pub u64);

impl Random {
    /// SplitMix64
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.bits() % n.max(1) as u64) as usize
    }
    /// True so many times in a hundred
    pub fn often(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    /// One that is near an edge as often as not
    pub fn int(&mut self) -> i64 {
        let edges =
            [0, 1, -1, 2, 7, 63, 64, 127, 128, -128, 255, 4096, i32::MAX as i64, i32::MIN as i64, u32::MAX as i64, i64::MAX, i64::MIN];
        match self.below(4) {
            0 => self.below(10) as i64,
            1 => self.bits() as i64 >> self.below(64),
            _ => edges[self.below(edges.len())].wrapping_add(self.below(3) as i64 - 1),
        }
    }
    /// The bits of one that is not usual as often as not
    pub fn float(&mut self) -> u64 {
        let edges = [
            0.0,
            1.0,
            0.5,
            0.1,
            f64::MAX,
            f64::MIN_POSITIVE,
            5e-324,
            f64::INFINITY,
            f64::EPSILON,
            9007199254740993.0,
            9223372036854775807.0,
            4294967296.5,
        ];
        let sign = (self.bits() & 1) << 63;
        match self.below(8) {
            0 => self.bits(),
            // NaN with something in it, which may be a loud one
            1 => sign | 0x7ff0_0000_0000_0000 | ((self.bits() & 1) << 51) | (1 + self.below(1000) as u64),
            2 => sign | 0x7ff8_0000_0000_0000,
            3 | 4 => (self.int() as f64 / 8.0).to_bits(),
            _ => sign | f64::to_bits(edges[self.below(edges.len())]),
        }
    }
    fn word(&mut self, ty: Ty) -> u64 {
        match ty {
            Ty::Int => self.int() as u64,
            Ty::Bool => self.bits() & 1,
            Ty::Float => self.float(),
            Ty::Ptr(..) => 0,
        }
    }
}

/// What this module knows about a value, which is more than its kind
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int,
    Bool,
    Float,
    /// To a block of this kind, and whether it may be null
    Ptr(u32, bool),
}

impl Ty {
    fn kind(self) -> Kind {
        match self {
            Ty::Int => Kind::Int,
            Ty::Bool => Kind::Bool,
            Ty::Float => Kind::Float,
            Ty::Ptr(..) => Kind::Ptr,
        }
    }
    /// Whether a value of this type can stand where the other one is wanted
    fn fits(self, want: Ty) -> bool {
        match (self, want) {
            (Ty::Ptr(a, null), Ty::Ptr(b, may)) => a == b && (may || !null),
            _ => self == want,
        }
    }
}

struct Signature {
    params: Vec<Ty>,
    /// Without the status
    results: Vec<Ty>,
    /// The block of the function value that this is the code of
    code: Option<u32>,
    /// About how many operations a call does
    cost: u64,
}

struct Plan {
    module: Module,
    /// The parts of each layout: how they lie, where, and what they are
    shapes: Vec<Vec<(Mem, u32, Ty)>>,
    funcs: Vec<Signature>,
}

impl Plan {
    fn new(random: &mut Random) -> Plan {
        let mut plan = Plan { module: Module { blocks: vec![BlockKind::Text], ..Default::default() }, shapes: vec![], funcs: vec![] };
        for _ in 0..1 + random.below(3) {
            let len = random.below(12);
            let any = random.often(30);
            let text = (0..len).map(|_| if any { random.bits() as u8 } else { b'a' + random.below(26) as u8 }).collect();
            plan.module.statics.push(Static::Text(0, text));
        }
        for _ in 0..2 + random.below(4) {
            let layout = plan.shape(random);
            plan.module.blocks.push(BlockKind::Box(layout));
            if random.often(60) {
                plan.module.blocks.push(BlockKind::List(layout));
            }
        }
        let count = 1 + random.below(6);
        for at in 0..count {
            let code = (at > 0 && random.often(30)).then(|| {
                let layout = plan.shape(random);
                plan.module.blocks.push(BlockKind::Func(layout));
                plan.module.blocks.len() as u32 - 1
            });
            let (most_params, most_results) = if random.often(30) { (24, 18) } else { (6, 4) };
            let mut params: Vec<Ty> = code.iter().map(|k| Ty::Ptr(*k, false)).collect();
            for _ in 0..random.below(most_params) {
                params.push(plan.ty(random, at > 0));
            }
            let results = (0..1 + random.below(most_results)).map(|_| plan.ty(random, at > 0)).collect();
            plan.funcs.push(Signature { params, results, code, cost: 0 });
            plan.module.sites.push(Site { start: at as u32, end: at as u32 + 1, func: at as u32 });
        }
        plan
    }

    fn ty(&self, random: &mut Random, pointers: bool) -> Ty {
        match random.below(if pointers { 9 } else { 7 }) {
            0..=2 => Ty::Int,
            3 => Ty::Bool,
            4..=6 => Ty::Float,
            _ => {
                let blocks: Vec<u32> =
                    (0..self.module.blocks.len() as u32).filter(|k| !matches!(self.kind(*k), BlockKind::Func(_))).collect();
                Ty::Ptr(blocks[random.below(blocks.len())], random.often(40))
            }
        }
    }

    fn kind(&self, block: u32) -> BlockKind {
        self.module.blocks[block as usize]
    }

    fn parts(&self, block: u32) -> &[(Mem, u32, Ty)] {
        match self.kind(block) {
            BlockKind::Box(l) | BlockKind::List(l) | BlockKind::Func(l) => &self.shapes[l as usize],
            _ => &[],
        }
    }

    /// A new layout, whose pointers go only to blocks that exist, so that no block can contain its own kind.
    fn shape(&mut self, random: &mut Random) -> u32 {
        let (mut parts, mut at, mut largest) = (vec![], 0u32, 1);
        let mut pointers = 0;
        for _ in 0..random.below(7) {
            let ty = self.ty(random, pointers < 2);
            let mem = match ty {
                Ty::Int if random.often(30) => Mem::Tag,
                Ty::Int => Mem::Int,
                Ty::Bool => Mem::Bool,
                Ty::Float => Mem::Float,
                Ty::Ptr(..) => Mem::Ptr,
            };
            pointers += (mem == Mem::Ptr) as usize;
            at = at.next_multiple_of(mem.size());
            parts.push((mem, at, ty));
            at += mem.size();
            largest = largest.max(mem.size());
        }
        let layout = parts.iter().map(|(mem, at, ty)| PartAt { mem: *mem, at: *at, nullable: matches!(ty, Ty::Ptr(_, true)) }).collect();
        self.module.layouts.push(Layout { size: at.next_multiple_of(largest), parts: layout });
        self.shapes.push(parts);
        self.shapes.len() as u32 - 1
    }
}

#[derive(Clone, Copy)]
struct Var {
    value: Val,
    ty: Ty,
    /// It has a reference that somebody has to use up. This is done where it was made, and never further inside.
    owned: bool,
    level: usize,
}

struct Maker<'p> {
    plan: &'p Plan,
    random: &'p mut Random,
    at: usize,
    func: Func,
    /// The block that gets the next operation
    now: usize,
    vars: Vec<Var>,
    level: usize,
    /// How often this place is run, at most
    weight: u64,
    cost: u64,
}

/// What one function may do, with everything that it calls
const MOST_COST: u64 = 30_000;

impl<'p> Maker<'p> {
    fn new(plan: &'p Plan, random: &'p mut Random, at: usize) -> Maker<'p> {
        let of = &plan.funcs[at];
        let results = [Kind::Int].into_iter().chain(of.results.iter().map(|t| t.kind())).collect();
        let func =
            Func { name: format!("random {at}"), params: of.params.iter().map(|t| t.kind()).collect(), results, ..Default::default() };
        Maker { plan, random, at, func, now: 0, vars: vec![], level: 0, weight: 1, cost: 1 }
    }

    fn body(&mut self, size: usize) {
        let of = &self.plan.funcs[self.at];
        self.now = self.block(&of.params, false);
        for (i, ty) in of.params.iter().enumerate() {
            let value = self.func.blocks[0].params[i];
            self.vars.push(Var { value, ty: *ty, owned: matches!(ty, Ty::Ptr(..)) && !(i == 0 && of.code.is_some()), level: 0 });
        }
        if self.random.often(35) {
            // These are all used at the end.
            for _ in 0..self.random.below(40) {
                if self.random.often(50) {
                    self.whole();
                } else {
                    self.float();
                }
            }
        }
        let statements = 1 + self.random.below(size);
        self.statements(statements);
        let mixed = self.mix();
        let mut results = vec![self.int(0)];
        for (i, ty) in of.results.iter().enumerate() {
            let value = if i == 0 && *ty == Ty::Int { mixed } else { self.owned(*ty) };
            results.push(value);
        }
        self.release_from(0);
        self.end(End::Ret(results));
    }

    // Blocks and operations

    fn block(&mut self, params: &[Ty], cold: bool) -> usize {
        let params = params.iter().map(|ty| self.value(ty.kind())).collect();
        self.func.blocks.push(Code { params, insts: vec![], end: End::Trap, cold });
        self.func.blocks.len() - 1
    }
    fn value(&mut self, kind: Kind) -> Val {
        self.func.kinds.push(kind);
        self.func.kinds.len() as Val - 1
    }
    fn emit(&mut self, op: Op, kinds: &[Kind]) -> Vec<Val> {
        self.cost += self.weight;
        let out: Vec<Val> = kinds.iter().map(|k| self.value(*k)).collect();
        self.func.blocks[self.now].insts.push(Inst { op, out: out.clone() });
        out
    }
    fn one(&mut self, op: Op, kind: Kind) -> Val {
        self.emit(op, &[kind])[0]
    }
    fn none(&mut self, op: Op) {
        self.emit(op, &[]);
    }
    fn rt(&mut self, name: &str, args: Vec<Val>, more: &[Kind]) -> Vec<Val> {
        let at = abi::find(name).unwrap_or_default();
        let kinds = [abi::TABLE[at as usize].results, more].concat();
        self.emit(Op::Rt(at, args), &kinds)
    }
    fn end(&mut self, end: End) {
        self.cost += self.weight;
        self.func.blocks[self.now].end = end;
    }
    fn to(&self, block: usize, args: Vec<Val>) -> To {
        To { block: block as Block, args }
    }
    fn int(&mut self, n: i64) -> Val {
        self.one(Op::Int(n), Kind::Int)
    }

    // Values

    fn add(&mut self, value: Val, ty: Ty, owned: bool) {
        self.vars.push(Var { value, ty, owned, level: self.level });
    }

    /// One to read. A pointer from here stays with whoever has it.
    fn pick(&mut self, ty: Ty) -> Val {
        let fitting: Vec<Val> = self.vars.iter().filter(|v| v.ty.fits(ty)).map(|v| v.value).collect();
        if !fitting.is_empty() && self.random.often(85) {
            // The newest ones more often, and old ones often enough to keep them alive
            let last = if self.random.often(50) { fitting.len().min(4) } else { fitting.len() };
            return fitting[fitting.len() - 1 - self.random.below(last)];
        }
        match ty {
            Ty::Int => {
                let n = self.random.int();
                self.int(n)
            }
            Ty::Bool => {
                let x = self.random.often(50);
                self.one(Op::Bool(x), Kind::Bool)
            }
            Ty::Float => {
                let bits = self.random.float();
                self.one(Op::Float(bits), Kind::Float)
            }
            Ty::Ptr(..) => {
                let value = self.owned(ty);
                self.add(value, ty, true);
                value
            }
        }
    }

    /// One that can be given away, with its reference
    fn owned(&mut self, ty: Ty) -> Val {
        let Ty::Ptr(block, nullable) = ty else { return self.pick(ty) };
        let fitting: Vec<usize> = (0..self.vars.len()).filter(|i| self.vars[*i].ty.fits(ty)).collect();
        if !fitting.is_empty() && self.random.often(75) {
            let at = fitting[self.random.below(fitting.len())];
            let var = self.vars[at];
            if var.owned && var.level == self.level && self.random.often(50) {
                self.vars.remove(at);
            } else {
                self.none(Op::Retain(var.value));
            }
            return var.value;
        }
        if nullable && self.random.often(50) {
            return self.one(Op::Null, Kind::Ptr);
        }
        let number = self.int(block as i64);
        match self.plan.kind(block) {
            BlockKind::List(_) => {
                let room = self.random.below(4) as i64;
                let room = self.int(room);
                self.rt("list_new", vec![number, room], &[])[0]
            }
            BlockKind::Box(_) => {
                let new = self.rt("block_new", vec![number], &[])[0];
                self.fill(new, new, HEAD, block);
                new
            }
            _ => {
                let at = self.random.below(self.plan.module.statics.len()) as u32;
                let text = self.one(Op::Static(at), Kind::Ptr);
                if self.random.often(30) {
                    self.none(Op::Retain(text));
                }
                text
            }
        }
    }

    /// Writes every part of a new block or item. Its owner is kept in sight, in case that something fails on the way.
    fn fill(&mut self, owner: Val, at: Val, more: u32, block: u32) {
        let plan = self.plan;
        for (mem, part, ty) in plan.parts(block) {
            let mut value = self.owned(*ty);
            if *mem == Mem::Tag {
                value = self.low(value, 0xffff_ffff);
            }
            // Everything that `owned` does goes on without a branch, so an address made before is still good.
            let _ = owner;
            self.none(Op::Store(*mem, at, (more + part) as i32, value));
        }
    }

    fn low(&mut self, value: Val, mask: i64) -> Val {
        let mask = self.int(mask);
        self.one(Op::Bin(IntOp::And, value, mask), Kind::Int)
    }

    fn release_from(&mut self, level: usize) {
        let owned: Vec<Val> = self.vars.iter().filter(|v| v.level >= level && v.owned).map(|v| v.value).collect();
        owned.iter().for_each(|v| self.none(Op::Release(*v)));
        self.vars.retain(|v| v.level < level);
    }

    /// Goes on in a new block when this is false. When it is true, the function ends there with status 1.
    fn fails_when(&mut self, wrong: Val, error: impl FnOnce(&mut Self)) {
        let (bad, good) = (self.block(&[], true), self.block(&[], false));
        let turned = self.random.often(30);
        if turned {
            let right = self.one(Op::One(One::Not, wrong), Kind::Bool);
            self.end(End::Branch(right, self.to(good, vec![]), self.to(bad, vec![])));
        } else {
            self.end(End::Branch(wrong, self.to(bad, vec![]), self.to(good, vec![])));
        }
        self.now = bad;
        let weight = std::mem::replace(&mut self.weight, 1);
        error(self);
        let vars = self.vars.clone();
        self.release_from(0);
        self.vars = vars;
        let mut results = vec![self.int(1)];
        for ty in &self.plan.funcs[self.at].results {
            results.push(match ty {
                Ty::Int => self.int(0),
                Ty::Bool => self.one(Op::Bool(false), Kind::Bool),
                Ty::Float => self.one(Op::Float(0), Kind::Float),
                Ty::Ptr(..) => self.one(Op::Null, Kind::Ptr),
            });
        }
        self.end(End::Ret(results));
        self.weight = weight;
        self.now = good;
    }

    fn fails_with_status(&mut self, status: Val) {
        let zero = self.int(0);
        let wrong = self.one(Op::Cmp(Cmp::Ne, status, zero), Kind::Bool);
        self.fails_when(wrong, |_| {});
    }

    // Statements

    fn statements(&mut self, count: usize) {
        for _ in 0..count {
            if self.cost > MOST_COST {
                return;
            }
            match self.random.below(100) {
                0..=24 => self.whole(),
                25..=39 => self.float(),
                40..=47 => self.compare(),
                48..=52 => self.select(),
                53..=58 => self.branch(),
                59..=64 => self.repeat(),
                65..=68 => self.switch(),
                69..=73 => self.steps(),
                74..=80 => self.read(),
                81..=85 => self.change(),
                86..=88 => self.may_fail(),
                89 => self.print(),
                _ => self.call(),
            }
        }
    }

    fn whole(&mut self) {
        let ops = [IntOp::Add, IntOp::Sub, IntOp::Mul, IntOp::And, IntOp::Or, IntOp::Xor];
        let shifts = [IntOp::Shl, IntOp::Shr, IntOp::Sar];
        let over = [OverOp::Add, OverOp::Sub, OverOp::Mul];
        let (a, b) = (self.pick(Ty::Int), self.pick(Ty::Int));
        let value = match self.random.below(10) {
            0..=4 => {
                let op = ops[self.random.below(ops.len())];
                self.one(Op::Bin(op, a, b), Kind::Int)
            }
            5 => {
                let by = if self.random.often(50) { self.random.below(64) as i64 } else { -1 };
                let by = if by >= 0 { self.int(by) } else { self.low(b, 63) };
                let op = shifts[self.random.below(shifts.len())];
                self.one(Op::Bin(op, a, by), Kind::Int)
            }
            6 => {
                // 1 in place of what nobody can divide by
                let (one, two) = (self.int(1), self.int(2));
                let near = self.one(Op::Bin(IntOp::Add, b, one), Kind::Int);
                let wrong = self.one(Op::Cmp(Cmp::Ult, near, two), Kind::Bool);
                let by = self.one(Op::Select(wrong, one, b), Kind::Int);
                let op = if self.random.often(50) { IntOp::Div } else { IntOp::Rem };
                self.one(Op::Bin(op, a, by), Kind::Int)
            }
            7 | 8 => {
                let op = over[self.random.below(over.len())];
                let out = self.emit(Op::Over(op, a, b), &[Kind::Int, Kind::Bool]);
                self.add(out[1], Ty::Bool, false);
                out[0]
            }
            _ => {
                let x = self.pick(Ty::Bool);
                self.one(Op::One(One::Word, x), Kind::Int)
            }
        };
        self.add(value, Ty::Int, false);
    }

    fn float(&mut self) {
        let ops = [FloatOp::Add, FloatOp::Sub, FloatOp::Mul, FloatOp::Div];
        let ones = [One::FloatNeg, One::FloatAbs, One::Sqrt];
        let (a, b) = (self.pick(Ty::Float), self.pick(Ty::Float));
        let (value, ty) = match self.random.below(10) {
            0..=4 => {
                let op = ops[self.random.below(ops.len())];
                (self.one(Op::Float2(op, a, b), Kind::Float), Ty::Float)
            }
            5 => {
                let op = ones[self.random.below(ones.len())];
                (self.one(Op::One(op, a), Kind::Float), Ty::Float)
            }
            6 => {
                let x = self.pick(Ty::Int);
                let op = if self.random.often(70) { One::ToFloat } else { One::Unbits };
                (self.one(Op::One(op, x), Kind::Float), Ty::Float)
            }
            7 => (self.one(Op::One(One::Bits, a), Kind::Int), Ty::Int),
            8 => {
                // 0 in place of what does not fit. -2^63 does.
                let high = self.one(Op::Float((-(i64::MIN as f64)).to_bits()), Kind::Float);
                let low = self.one(Op::Float((i64::MIN as f64).to_bits()), Kind::Float);
                let zero = self.one(Op::Float(0), Kind::Float);
                let below = self.one(Op::FloatCmp(FloatCmp::Lt, a, high), Kind::Bool);
                let a = self.one(Op::Select(below, a, zero), Kind::Float);
                let above = self.one(Op::FloatCmp(FloatCmp::Ge, a, low), Kind::Bool);
                let a = self.one(Op::Select(above, a, zero), Kind::Float);
                (self.one(Op::One(One::ToInt, a), Kind::Int), Ty::Int)
            }
            _ => {
                let (a, b) = (self.one(Op::One(One::Bits, a), Kind::Int), self.one(Op::One(One::Bits, b), Kind::Int));
                let bits = self.rt("float_rem", vec![a, b], &[])[0];
                // Which NaN this is, only the library knows that made it.
                let x = self.one(Op::One(One::Unbits, bits), Kind::Float);
                let same = self.one(Op::FloatCmp(FloatCmp::Eq, x, x), Kind::Bool);
                let zero = self.int(0);
                (self.one(Op::Select(same, bits, zero), Kind::Int), Ty::Int)
            }
        };
        self.add(value, ty, false);
    }

    fn compare(&mut self) {
        let whole = [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::Gt, Cmp::Ge, Cmp::Ult];
        let floats = [FloatCmp::Eq, FloatCmp::Ne, FloatCmp::Lt, FloatCmp::Le, FloatCmp::Gt, FloatCmp::Ge];
        let value = match self.random.below(8) {
            0..=2 => {
                let (a, b) = (self.pick(Ty::Int), self.pick(Ty::Int));
                let op = whole[self.random.below(whole.len())];
                self.one(Op::Cmp(op, a, b), Kind::Bool)
            }
            3..=5 => {
                let (a, b) = (self.pick(Ty::Float), self.pick(Ty::Float));
                let op = floats[self.random.below(floats.len())];
                self.one(Op::FloatCmp(op, a, b), Kind::Bool)
            }
            6 => {
                let a = self.pick(Ty::Bool);
                self.one(Op::One(One::Not, a), Kind::Bool)
            }
            _ => {
                let (a, b) = (self.pick(Ty::Bool), self.pick(Ty::Bool));
                let op = whole[self.random.below(2)];
                self.one(Op::Cmp(op, a, b), Kind::Bool)
            }
        };
        self.add(value, Ty::Bool, false);
    }

    fn select(&mut self) {
        let ty = self.plan.ty(self.random, true);
        let (c, a, b) = (self.pick(Ty::Bool), self.pick(ty), self.pick(ty));
        let value = self.one(Op::Select(c, a, b), ty.kind());
        let pointer = matches!(ty, Ty::Ptr(..));
        if pointer {
            self.none(Op::Retain(value));
        }
        self.add(value, ty, pointer);
    }

    fn some_types(&mut self, most: usize) -> Vec<Ty> {
        (0..self.random.below(most)).map(|_| self.plan.ty(self.random, true)).collect()
    }

    /// Runs something in a block of its own, which then gives values of these types to `after`.
    fn arm(&mut self, block: usize, types: &[Ty], after: usize, inside: impl FnOnce(&mut Self)) {
        self.now = block;
        self.level += 1;
        inside(self);
        let args = types.iter().map(|ty| self.owned(*ty)).collect();
        self.release_from(self.level);
        self.level -= 1;
        self.end(End::Jump(self.to(after, args)));
    }

    /// The parameters of a block become values that can be used.
    fn take_params(&mut self, block: usize, types: &[Ty]) {
        for (value, ty) in self.func.blocks[block].params.clone().into_iter().zip(types) {
            self.add(value, *ty, matches!(ty, Ty::Ptr(..)));
        }
    }

    fn branch(&mut self) {
        let types = self.some_types(5);
        let c = self.pick(Ty::Bool);
        let (a, b) = (self.block(&[], false), self.block(&[], self.random_cold()));
        let after = self.block(&types, false);
        self.end(End::Branch(c, self.to(a, vec![]), self.to(b, vec![])));
        for block in [a, b] {
            let count = self.random.below(4);
            self.arm(block, &types, after, |m| m.statements(count));
        }
        self.now = after;
        self.take_params(after, &types);
    }
    fn random_cold(&self) -> bool {
        self.func.kinds.len().is_multiple_of(5)
    }

    fn switch(&mut self) {
        let types = self.some_types(4);
        let v = self.pick(Ty::Int);
        let mut numbers: Vec<i64> = match self.random.below(3) {
            0 => (0..2 + self.random.below(8) as i64).collect(),
            1 => (-3..self.random.below(4) as i64).collect(),
            _ => (0..self.random.below(5)).map(|_| self.random.int()).collect(),
        };
        numbers.sort_unstable();
        numbers.dedup();
        // Often a number that is close to the cases
        let v = if self.random.often(70) { self.low(v, 7) } else { v };
        let after = self.block(&types, false);
        let arms: Vec<usize> = (0..1 + self.random.below(3)).map(|_| self.block(&[], false)).collect();
        let cases = numbers.iter().map(|n| (*n, To { block: arms[self.random.below(arms.len())] as Block, args: vec![] })).collect();
        self.end(End::Switch(v, cases, self.to(arms[0], vec![])));
        for block in arms {
            let count = self.random.below(3);
            self.arm(block, &types, after, |m| m.statements(count));
        }
        self.now = after;
        self.take_params(after, &types);
    }

    fn repeat(&mut self) {
        let turns = 1 + self.random.below(6) as u64;
        if self.weight * turns > 200 {
            return;
        }
        let types: Vec<Ty> = [Ty::Int].into_iter().chain(self.some_types(6)).collect();
        let most = if self.random.often(50) {
            self.int(turns as i64)
        } else {
            let n = self.pick(Ty::Int);
            let mask = [0, 1, 1, 3, 3, 3, 3][turns as usize];
            self.low(n, mask)
        };
        let mut first = vec![self.int(0)];
        first.extend(types[1..].iter().map(|ty| self.owned(*ty)).collect::<Vec<_>>());
        let head = self.block(&types, false);
        let (inside, after) = (self.block(&[], false), self.block(&[], false));
        self.end(End::Jump(self.to(head, first)));
        let weight = self.weight;
        self.weight *= turns + 1;
        self.now = head;
        let i = self.func.blocks[head].params[0];
        let more = self.one(Op::Cmp(Cmp::Lt, i, most), Kind::Bool);
        self.end(End::Branch(more, self.to(inside, vec![]), self.to(after, vec![])));

        self.now = inside;
        self.level += 1;
        self.take_params(head, &types);
        let count = self.random.below(6);
        self.statements(count);
        let one = self.int(1);
        let mut args = vec![self.one(Op::Bin(IntOp::Add, i, one), Kind::Int)];
        for ty in &types[1..] {
            args.push(self.owned(*ty));
        }
        // Values that trade places are what goes wrong most easily.
        for _ in 0..3 {
            let (a, b) = (1 + self.random.below(types.len()), 1 + self.random.below(types.len()));
            if a < types.len() && b < types.len() && types[a] == types[b] {
                args.swap(a, b);
            }
        }
        self.release_from(self.level);
        self.level -= 1;
        self.end(End::Jump(self.to(head, args)));
        self.weight = weight;
        self.now = after;
        self.take_params(head, &types);
    }

    fn steps(&mut self) {
        let below = if self.random.often(70) {
            let n = 1 + self.random.below(5) as u32;
            self.one(Op::Step(n), Kind::Bool)
        } else {
            let n = self.pick(Ty::Int);
            let n = self.low(n, 15);
            self.one(Op::StepBy(n), Kind::Bool)
        };
        self.fails_when(below, |m| {
            let (n, site) = (m.int(1), m.int(m.at as i64));
            m.rt("look", vec![n, site], &[]);
        });
    }

    fn may_fail(&mut self) {
        let ops = [OverOp::Add, OverOp::Sub, OverOp::Mul];
        let at = self.random.below(3);
        let (a, b) = (self.pick(Ty::Int), self.pick(Ty::Int));
        let out = self.emit(Op::Over(ops[at], a, b), &[Kind::Int, Kind::Bool]);
        self.fails_when(out[1], |m| {
            let (op, site) = (m.int(at as i64), m.int(m.at as i64));
            m.rt("fail_int", vec![op, a, b, site], &[]);
        });
        self.add(out[0], Ty::Int, false);
    }

    fn print(&mut self) {
        let types: Vec<Ty> = (0..self.random.below(12)).map(|_| self.plan.ty(self.random, false)).collect();
        // The small runtime takes the first number as how many values follow.
        let (count, site) = (self.int(types.len() as i64), self.int(self.at as i64));
        let args = [count, site].into_iter().chain(types.iter().map(|ty| self.pick(*ty)).collect::<Vec<_>>()).collect();
        let status = self.rt("print", args, &[])[0];
        self.fails_with_status(status);
    }

    /// Reads a part of a block, after a look at null where it is needed.
    fn read(&mut self) {
        let pointers: Vec<Var> = self.vars.iter().filter(|v| matches!(v.ty, Ty::Ptr(..))).copied().collect();
        if pointers.is_empty() {
            let ty = Ty::Ptr(self.random.below(2) as u32, false);
            self.pick(ty);
            return;
        }
        let var = pointers[self.random.below(pointers.len())];
        let Ty::Ptr(block, nullable) = var.ty else { return };
        let parts = self.plan.parts(block);
        if parts.is_empty() && self.plan.kind(block) != BlockKind::Text {
            return;
        }
        let part = parts.get(self.random.below(parts.len())).copied();
        let ty = part.map_or(Ty::Int, |p| p.2);
        // What is not there gets another value of the same type.
        let mut wrong = None;
        if nullable {
            let null = self.one(Op::Null, Kind::Ptr);
            wrong = Some(self.one(Op::Cmp(Cmp::Eq, var.value, null), Kind::Bool));
        }
        let after = self.block(&[ty], false);
        if let Some(wrong) = wrong {
            let (bad, good) = (self.block(&[], true), self.block(&[], false));
            self.end(End::Branch(wrong, self.to(bad, vec![]), self.to(good, vec![])));
            self.arm(bad, &[ty], after, |_| {});
            self.now = good;
        }
        let (mut place, mut more) = (var.value, HEAD);
        match self.plan.kind(block) {
            BlockKind::Func(_) => more = CAPTURED,
            BlockKind::List(layout) => {
                let len = self.one(Op::Load(Mem::Int, var.value, LEN as i32), Kind::Int);
                let index = self.pick(Ty::Int);
                let index = self.low(index, 3);
                let there = self.one(Op::Cmp(Cmp::Ult, index, len), Kind::Bool);
                let (bad, good) = (self.block(&[], false), self.block(&[], false));
                self.end(End::Branch(there, self.to(good, vec![]), self.to(bad, vec![])));
                self.arm(bad, &[ty], after, |_| {});
                self.now = good;
                let size = self.plan.module.layouts[layout as usize].size;
                more = self.random.below(2) as u32 * ITEMS;
                let item = Op::Item { base: var.value, index, size, more: (ITEMS - more) as i32 };
                place = self.one(item, Kind::Addr);
            }
            _ => {}
        }
        let value = match part {
            None => self.one(Op::Load(Mem::Int, var.value, LEN as i32), Kind::Int),
            Some((mem, at, ty)) => {
                if self.random.often(20) {
                    let n = self.int(at as i64);
                    place = self.one(Op::Offset(place, n), Kind::Addr);
                    more = more.wrapping_sub(at);
                }
                let value = self.one(Op::Load(mem, place, more.wrapping_add(at) as i32), ty.kind());
                if mem == Mem::Ptr {
                    self.none(Op::Retain(value));
                }
                value
            }
        };
        self.end(End::Jump(self.to(after, vec![value])));
        self.now = after;
        self.take_params(after, &[ty]);
    }

    /// Changes a box, or adds an item to a list, in place or in a copy.
    fn change(&mut self) {
        let blocks: Vec<u32> =
            (1..self.plan.module.blocks.len() as u32).filter(|k| !matches!(self.plan.kind(*k), BlockKind::Func(_))).collect();
        let block = blocks[self.random.below(blocks.len())];
        let ty = Ty::Ptr(block, false);
        let parts = self.plan.parts(block);
        let old = self.owned(ty);
        if let BlockKind::List(layout) = self.plan.kind(block) {
            let (one, site) = (self.int(1), self.int(self.at as i64));
            let out = self.rt("list_room", vec![old, one, site], &[]);
            self.fails_with_status(out[0]);
            let len = self.one(Op::Load(Mem::Int, out[1], LEN as i32), Kind::Int);
            let size = self.plan.module.layouts[layout as usize].size;
            let item = self.one(Op::Item { base: out[1], index: len, size, more: ITEMS as i32 }, Kind::Addr);
            self.fill(out[1], item, 0, block);
            let len = self.one(Op::Bin(IntOp::Add, len, one), Kind::Int);
            self.none(Op::Store(Mem::Int, out[1], LEN as i32, len));
            self.add(out[1], ty, true);
            return;
        }
        let new = self.rt("block_own", vec![old], &[])[0];
        for _ in 0..self.random.below(3) {
            if parts.is_empty() {
                break;
            }
            let (mem, at, ty) = parts[self.random.below(parts.len())];
            let at = (HEAD + at) as i32;
            let mut value = self.owned(ty);
            match mem {
                Mem::Ptr => {
                    let before = self.one(Op::Load(mem, new, at), Kind::Ptr);
                    self.none(Op::Store(mem, new, at, value));
                    self.none(Op::Release(before));
                    continue;
                }
                Mem::Tag => value = self.low(value, 0xffff_ffff),
                _ => {}
            }
            self.none(Op::Store(mem, new, at, value));
        }
        self.add(new, ty, true);
    }

    fn call(&mut self) {
        let below = self.plan.funcs.len() - self.at - 1;
        if below == 0 {
            return self.whole();
        }
        let to = self.at + 1 + self.random.below(below);
        let of = &self.plan.funcs[to];
        if self.cost + self.weight * of.cost > MOST_COST {
            return self.whole();
        }
        // They keep their references in sight until the call takes them, because `enter` may say no.
        let mut args = vec![];
        if let Some(block) = of.code {
            let number = self.int(block as i64);
            let new = self.rt("block_new", vec![number], &[])[0];
            let code = self.one(Op::Func(to as u32), Kind::Addr);
            self.none(Op::Store(Mem::Addr, new, CODE as i32, code));
            self.fill(new, new, CAPTURED, block);
            self.add(new, Ty::Ptr(block, false), true);
            args.push(new);
        }
        for ty in &of.params[args.len()..] {
            args.push(self.owned(*ty));
        }
        let given: Vec<Var> = (args.iter().zip(&of.params).enumerate())
            .filter(|(i, (_, ty))| matches!(ty, Ty::Ptr(..)) && !(*i == 0 && of.code.is_some()))
            .map(|(_, (value, ty))| Var { value: *value, ty: *ty, owned: true, level: self.level })
            .collect();
        let kept = self.vars.len();
        self.vars.extend(given);
        let deep = self.one(Op::Enter, Kind::Bool);
        self.fails_when(deep, |m| {
            m.none(Op::Leave);
            let site = m.int(m.at as i64);
            m.rt("too_deep", vec![site], &[]);
        });
        self.vars.truncate(kept);
        let kinds: Vec<Kind> = [Kind::Int].into_iter().chain(of.results.iter().map(|ty| ty.kind())).collect();
        let op = match of.code {
            None => Op::Call(to as u32, args),
            Some(_) => {
                let code = self.one(Op::Load(Mem::Addr, args[0], CODE as i32), Kind::Addr);
                Op::CallPtr(code, args, kinds.clone())
            }
        };
        self.cost += self.weight * of.cost;
        let out = self.emit(op, &kinds);
        self.none(Op::Leave);
        self.fails_with_status(out[0]);
        for (value, ty) in out[1..].iter().zip(&of.results) {
            self.add(*value, *ty, matches!(ty, Ty::Ptr(..)));
        }
    }

    /// One number that depends on every value that can be seen here
    fn mix(&mut self) -> Val {
        let mut sum = self.int(17);
        let factor = self.int(31);
        for var in self.vars.clone() {
            let x = match var.ty {
                Ty::Int => var.value,
                Ty::Bool => self.one(Op::One(One::Word, var.value), Kind::Int),
                Ty::Float => self.one(Op::One(One::Bits, var.value), Kind::Int),
                Ty::Ptr(..) => continue,
            };
            let y = self.one(Op::Bin(IntOp::Mul, sum, factor), Kind::Int);
            sum = self.one(Op::Bin(IntOp::Xor, y, x), Kind::Int);
        }
        sum
    }
}
