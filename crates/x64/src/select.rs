//! Which instructions a function becomes. One block after the other, each from its beginning to its end; `facts` has decided before what
//! is not made where it stands. A block of the IR can become several here: a division has ways of its own for odd numbers, and the last
//! owner of an object calls the runtime out of the way.
use crate::convention::*;
use crate::encode::{Alu, Cc, One, Shift, Size, Sse, RAX, RCX, RDX};
use crate::facts::{At, Facts, Kind};
use crate::machine::{Callee, Code, Cond, Edge, From, Ins, Label, Mem, Piece, Reg, Spot, Src, Tail, VIRTUAL};
use crate::pool::Pool;
use tanda_ir::*;

pub struct Select<'a> {
    module: &'a Module,
    func: &'a Func,
    facts: &'a Facts,
    pool: &'a mut Pool,
    pins: Pins,
    outside: Outside,
    code: Code,
    /// The block that is being written
    now: Label,
    /// How the last instruction said that something is wrong, when its second result is only in the flags
    flags: Option<Cond>,
    /// It did not happen, whatever the flags say.
    never: bool,
    /// What has to be taken back on the way of true
    undo: Option<Ins>,
    /// The memory of each address that is only a part of others
    parts: Vec<Option<Mem>>,
}

const MINUS_2_63: u64 = 0xc3e0_0000_0000_0000;
const A: Reg = RAX as Reg;
const C: Reg = RCX as Reg;
const D: Reg = RDX as Reg;

fn context(at: i32) -> Mem {
    Mem { base: Spot::Reg(CONTEXT), index: None, at }
}

fn size(mem: tanda_ir::Mem) -> Size {
    match mem.size() {
        1 => Size::B1,
        4 => Size::B4,
        _ => Size::B8,
    }
}

fn cc(cmp: Cmp) -> Cc {
    match cmp {
        Cmp::Eq => Cc::Equal,
        Cmp::Ne => Cc::NotEqual,
        Cmp::Lt => Cc::Less,
        Cmp::Le => Cc::LessEq,
        Cmp::Gt => Cc::Greater,
        Cmp::Ge => Cc::GreaterEq,
        Cmp::Below => Cc::Below,
        Cmp::BelowEq => Cc::BelowEq,
        Cmp::Above => Cc::Above,
        Cmp::AboveEq => Cc::AboveEq,
    }
}

pub fn select(module: &Module, func: &Func, facts: &Facts, pool: &mut Pool, pins: Pins, outside: Outside) -> Result<Code, String> {
    let blocks =
        func.blocks.iter().map(|b| Piece { params: b.params.iter().map(|v| v + VIRTUAL).collect(), cold: b.cold, ..Piece::default() });
    let floats = func.values.iter().map(|ty| *ty == Type::F64).collect();
    let code = Code { blocks: blocks.collect(), floats, out: 0, calls: false };
    let parts = vec![None; func.values.len()];
    let mut s = Select { module, func, facts, pool, pins, outside, code, now: 0, flags: None, never: false, undo: None, parts };
    s.entry();
    for b in &facts.graph.order {
        s.now = *b;
        let block = &func.blocks[*b as usize];
        for inst in &block.insts {
            s.inst(inst, *b)?;
        }
        s.end(*b, &block.end)?;
    }
    Ok(s.code)
}

impl Select<'_> {
    fn put(&mut self, ins: Ins) {
        self.code.blocks[self.now as usize].ins.push(ins);
    }
    fn tail(&mut self, tail: Tail) {
        self.code.blocks[self.now as usize].tail = tail;
    }
    fn temp(&mut self, float: bool) -> Reg {
        self.code.floats.push(float);
        self.code.floats.len() as Reg - 1 + VIRTUAL
    }
    fn int(&mut self) -> Reg {
        self.temp(false)
    }
    fn block(&mut self, params: Vec<Reg>, cold: bool) -> Label {
        let cold = cold || self.code.blocks[self.now as usize].cold;
        self.code.blocks.push(Piece { params, cold, ..Piece::default() });
        self.code.blocks.len() as Label - 1
    }
    fn moves(&mut self, to: Reg, from: From) {
        self.put(Ins::Moves(vec![(to, from)]));
    }
    fn go(to: Label) -> Edge {
        Edge { to, args: vec![] }
    }

    // Values

    fn made(&self, v: Val) -> Option<&Op> {
        let (b, i) = self.facts.made[v as usize];
        self.func.blocks[b as usize].insts.get(i as usize).map(|i| &i.op)
    }
    fn kind(&self, v: Val) -> Kind {
        self.facts.kinds[v as usize]
    }
    fn used(&self, v: Val) -> bool {
        !self.facts.users[v as usize].is_empty()
    }

    fn number(&self, v: Val) -> Option<i64> {
        match self.made(v)? {
            Op::Int(x) => Some(*x),
            Op::Bool(b) => Some(*b as i64),
            Op::Null => Some(0),
            _ => None,
        }
    }

    /// A register that has the value here
    fn reg(&mut self, v: Val) -> Reg {
        match self.kind(v) {
            Kind::Plain => v + VIRTUAL,
            Kind::Again | Kind::Part | Kind::Late | Kind::Folded => {
                let r = self.temp(self.func.values[v as usize] == Type::F64);
                self.make(v, r);
                r
            }
            // The verifier has seen that everything is made before it is used.
            Kind::Dead | Kind::Flags => unreachable!("%{v} is used after all"),
        }
    }

    /// Puts a value that is not made where it stands into this register.
    fn make(&mut self, v: Val, to: Reg) {
        if let Some(x) = self.number(v) {
            return self.moves(to, From::Int(x));
        }
        match self.made(v).cloned() {
            Some(Op::Float(bits)) => self.moves(to, From::Float(bits)),
            Some(Op::Code(f)) => self.put(Ins::LeaCode(to, f)),
            Some(Op::Load { mem, .. }) => {
                let from = self.folded(v);
                self.put(Ins::Load(size(mem), mem == tanda_ir::Mem::F64, to, from));
            }
            Some(Op::Data(..) | Op::Slot(_) | Op::Address { .. }) => {
                let from = self.at(v, 0);
                self.put(Ins::Lea(to, from));
            }
            _ => {
                let cond = self.cond(v);
                self.put(Ins::Set(cond, to));
            }
        }
    }

    fn from(&mut self, v: Val) -> From {
        if let Some(x) = self.number(v) {
            return From::Int(x);
        }
        if let Some(Op::Float(bits)) = self.made(v) {
            return From::Float(*bits);
        }
        From::Reg(self.reg(v))
    }

    fn small(&self, v: Val) -> Option<i32> {
        i32::try_from(self.number(v)?).ok()
    }

    /// As the second operand: a number, memory or a register
    fn src(&mut self, v: Val) -> Src {
        if let Some(x) = self.small(v) {
            return Src::Int(x);
        }
        if self.kind(v) == Kind::Folded {
            return Src::Mem(self.folded(v));
        }
        if let Some(Op::Float(bits)) = self.made(v) {
            let at = self.pool.word(*bits);
            return Src::Mem(Mem { base: Spot::Data(at), index: None, at: 0 });
        }
        Src::Reg(self.reg(v))
    }

    fn folded(&mut self, v: Val) -> Mem {
        let Some(Op::Load { base, at, .. }) = self.made(v).cloned() else { unreachable!("only loads are folded") };
        self.at(base, at)
    }

    /// The memory at this address, and so many bytes behind it
    fn at(&mut self, v: Val, plus: i32) -> Mem {
        let simple = |base: Spot, at: i32| Mem { base, index: None, at };
        let known = match self.made(v).cloned() {
            Some(Op::Null) => Some(simple(Spot::None, 0)),
            Some(Op::Slot(s)) => Some(simple(Spot::Slot(s), 0)),
            Some(Op::Data(d, at)) => Some(simple(Spot::Data(self.pool.data[d as usize]), at)),
            Some(Op::Address { .. }) => self.parts[v as usize],
            _ => None,
        };
        let Some(mem) = known else { return simple(Spot::Reg(self.reg(v)), plus) };
        // Room for the slots and what lies around them is added later.
        const FAR: i32 = 1 << 30;
        match mem.at.checked_add(plus) {
            Some(at) if (-FAR..FAR).contains(&at) => Mem { at, ..mem },
            _ => {
                let r = self.int();
                self.put(Ins::Lea(r, mem));
                simple(Spot::Reg(r), plus)
            }
        }
    }

    /// The memory that an `addr` leads to. What has to be calculated for it is calculated here.
    fn address(&mut self, base: Val, index: Option<Val>, scale: i32, at: i32) -> Mem {
        let mut mem = self.at(base, at);
        let Some(index) = index else { return mem };
        if let Some(x) = self.number(index) {
            let far = x.wrapping_mul(scale as i64).wrapping_add(mem.at as i64);
            if let Ok(at) = i32::try_from(far) {
                if at.unsigned_abs() < 1 << 30 {
                    return Mem { at, ..mem };
                }
            }
        }
        if matches!(mem.base, Spot::Data(_)) {
            let r = self.int();
            self.put(Ins::Lea(r, Mem { at: 0, ..mem }));
            mem.base = Spot::Reg(r);
        }
        let i = self.reg(index);
        if let Some(by) = [8, 4, 2, 1].into_iter().find(|by| scale == *by) {
            return Mem { index: Some((i, by as u8)), ..mem };
        }
        // 24 is 3 * 8: one instruction and the rest in the address.
        let r = self.int();
        for by in [8, 4, 2, 1] {
            if scale % by == 0 && matches!(scale / by, 3 | 5 | 9) {
                self.put(Ins::Lea(r, Mem { base: Spot::Reg(i), index: Some((i, (scale / by) as u8 - 1)), at: 0 }));
                return Mem { index: Some((r, by as u8)), ..mem };
            }
        }
        self.times(r, i, scale as i64);
        Mem { index: Some((r, 1)), ..mem }
    }

    // Conditions

    fn cond(&mut self, v: Val) -> Cond {
        if self.kind(v) == Kind::Flags {
            return self.flags.take().expect("set by the instruction before");
        }
        if self.kind(v) == Kind::Late {
            match self.made(v).cloned() {
                Some(Op::Compare(op, a, b)) => return self.compare(op, a, b),
                Some(Op::FloatCompare(op, a, b)) => return self.float_compare(op, a, b),
                Some(Op::Unique(p)) => {
                    let count = self.at(p, 0);
                    self.put(Ins::Cmp(Src::Mem(count), Src::Int(1)));
                    return Cond::Cc(Cc::Equal);
                }
                _ => {}
            }
        }
        let r = self.reg(v);
        self.put(Ins::Cmp(Src::Reg(r), Src::Int(0)));
        Cond::Cc(Cc::NotEqual)
    }

    fn compare(&mut self, op: Cmp, a: Val, b: Val) -> Cond {
        let mut cc = cc(op);
        let (mut a, mut b) = (a, b);
        // A number goes to the right, and memory too when nothing else is there.
        if self.small(a).is_some() && self.small(b).is_none() || self.kind(a) == Kind::Folded && self.small(b).is_none() {
            (a, b) = (b, a);
            cc = cc.turned();
        }
        let left = if self.kind(a) == Kind::Folded { Src::Mem(self.folded(a)) } else { Src::Reg(self.reg(a)) };
        let right = self.src(b);
        self.put(Ins::Cmp(left, right));
        Cond::Cc(cc)
    }

    /// `ucomisd` sets the flags as if both were numbers without sign, and all three when one is not a number. So only "above" is
    /// false then, and "less" asks the other way round.
    fn float_compare(&mut self, op: Cmp, a: Val, b: Val) -> Cond {
        let (a, b, cond) = match op {
            Cmp::Lt => (b, a, Cond::Cc(Cc::Above)),
            Cmp::Le => (b, a, Cond::Cc(Cc::AboveEq)),
            Cmp::Gt => (a, b, Cond::Cc(Cc::Above)),
            Cmp::Ge => (a, b, Cond::Cc(Cc::AboveEq)),
            Cmp::Eq => (a, b, Cond::FloatEqual),
            _ => (a, b, Cond::FloatUnequal),
        };
        let left = self.reg(a);
        let right = self.src(b);
        self.put(Ins::FloatCmp(left, right));
        cond
    }

    fn edge(&mut self, t: &Target) -> Edge {
        Edge { to: t.block, args: t.args.iter().map(|v| self.from(*v)).collect() }
    }

    fn branch(&mut self, cond: Val, mut yes: Edge, no: Edge) {
        if std::mem::take(&mut self.never) {
            return self.tail(Tail::Jump(no));
        }
        if let Some(x) = self.number(cond) {
            return self.tail(Tail::Jump(if x == 1 { yes } else { no }));
        }
        if self.kind(cond) == Kind::Late {
            if let Some(Op::Logic(op, a, b)) = self.made(cond).cloned() {
                let next = self.block(vec![], false);
                if op == Logic::And {
                    self.branch(a, Self::go(next), no.clone());
                } else {
                    self.branch(a, yes.clone(), Self::go(next));
                }
                self.now = next;
                return self.branch(b, yes, no);
            }
        }
        let cond = self.cond(cond);
        if let Some(undo) = self.undo.take() {
            let back = self.block(vec![], true);
            let block = &mut self.code.blocks[back as usize];
            block.ins.push(undo);
            block.tail = Tail::Jump(yes);
            yes = Self::go(back);
        }
        self.tail(Tail::Branch(cond, yes, no));
    }

    // Functions

    fn entry(&mut self) {
        let types: Vec<Type> = self.func.params().iter().map(|v| self.func.values[*v as usize]).collect();
        let (places, _) = places(&types, 0);
        let params: Vec<Reg> = std::mem::take(&mut self.code.blocks[0].params);
        let mut moves = vec![];
        let mut loads = vec![];
        for ((to, place), v) in params.into_iter().zip(places).zip(self.func.params()) {
            match place {
                _ if !self.used(*v) => {}
                Where::Reg(r) => moves.push((to, From::Reg(r))),
                Where::Stack(at) => loads.push(Ins::Arg(to, at / 8)),
            }
        }
        self.put(Ins::Moves(moves));
        loads.into_iter().for_each(|ins| self.put(ins));
    }

    /// Writes values to registers and to the stack. Gives the registers.
    fn hand(&mut self, values: &[From], floats: &[bool], places: &[Where], base: Spot) -> Vec<Reg> {
        let mut moves = vec![];
        for ((from, float), place) in values.iter().zip(floats).zip(places) {
            match place {
                Where::Reg(r) => moves.push((*r, *from)),
                Where::Stack(at) => {
                    let mem = Mem { base, index: None, at: *at as i32 };
                    let src = match from {
                        From::Reg(r) => Src::Reg(*r),
                        From::Int(x) if i32::try_from(*x).is_ok() => Src::Int(*x as i32),
                        _ => {
                            let r = self.temp(*float);
                            self.moves(r, *from);
                            Src::Reg(r)
                        }
                    };
                    let float = *float && !matches!(src, Src::Int(_));
                    self.put(Ins::Store(Size::B8, float, mem, src));
                }
            }
        }
        let registers = moves.iter().map(|m| m.0).collect();
        self.put(Ins::Moves(moves));
        registers
    }

    /// A call of a function of the module. `outs` are the results in registers of the caller.
    fn call(&mut self, to: Callee, sig: &Sig, args: &[Val], inst: &Inst) {
        let (arg_places, args_end) = places(&sig.params, 0);
        let (result_places, end) = places(&sig.results, args_end);
        let values: Vec<From> = args.iter().map(|v| self.from(*v)).collect();
        let floats: Vec<bool> = sig.params.iter().map(|ty| *ty == Type::F64).collect();
        let uses = self.hand(&values, &floats, &arg_places, Spot::Out);
        self.code.calls = true;
        self.code.out = self.code.out.max(end);
        // Which registers it loses is known later, in `kills`.
        self.put(Ins::Call { to, uses, kills: u32::MAX });
        let mut moves = vec![];
        let mut loads = vec![];
        for ((v, place), ty) in inst.results().zip(&result_places).zip(&sig.results) {
            match place {
                _ if !self.used(v) => {}
                Where::Reg(r) => moves.push((v + VIRTUAL, From::Reg(*r))),
                Where::Stack(at) => {
                    let mem = Mem { base: Spot::Out, index: None, at: *at as i32 };
                    loads.push(Ins::Load(Size::B8, *ty == Type::F64, v + VIRTUAL, mem));
                }
            }
        }
        self.put(Ins::Moves(moves));
        let failed = inst.out + sig.results.len() as Val;
        if sig.fails && self.used(failed) {
            if self.kind(failed) == Kind::Flags {
                self.flags = Some(Cond::Cc(Cc::Below));
            } else {
                self.put(Ins::Set(Cond::Cc(Cc::Below), failed + VIRTUAL));
            }
        }
        loads.into_iter().for_each(|ins| self.put(ins));
    }

    /// A call of the runtime, up to the word that it returns in rax.
    fn runtime(&mut self, f: u32, args: Vec<From>) {
        let limits = self.module.runtime[f as usize].limits && self.pins.fuel;
        let fuel = context(context::FUEL);
        if limits {
            self.put(Ins::Store(Size::B8, false, fuel, Src::Reg(FUEL)));
        }
        let (registers, shadow) = (self.outside.args, self.outside.shadow);
        let place = |i: usize| match registers.get(i) {
            Some(r) => Where::Reg(*r as Reg),
            None => Where::Stack(shadow + (i - registers.len()) as u32 * 8),
        };
        let values: Vec<From> = [From::Reg(CONTEXT)].into_iter().chain(args).collect();
        let places: Vec<Where> = (0..values.len()).map(place).collect();
        let uses = self.hand(&values, &vec![false; values.len()], &places, Spot::Out);
        self.code.calls = true;
        self.code.out = self.code.out.max(shadow + values.len().saturating_sub(registers.len()) as u32 * 8);
        let kills = self.outside.kills;
        self.put(Ins::Call { to: Callee::Runtime(self.pool.runtime[f as usize]), uses, kills });
        if limits {
            self.put(Ins::Load(Size::B8, false, FUEL, fuel));
        }
    }

    fn end(&mut self, b: Block, end: &End) -> Result<(), String> {
        match end {
            End::Jump(t) => {
                let edge = self.edge(t);
                self.tail(Tail::Jump(edge));
            }
            End::Branch { cond, yes, no } => {
                // A constant that a way needs in a register does not change the flags, but a comparison is made last anyway.
                let (yes, no) = (self.edge(yes), self.edge(no));
                self.branch(*cond, yes, no);
                self.flags = None;
            }
            End::Switch { value, cases, other } => {
                let mut ways: Vec<(i64, Edge)> = cases.iter().map(|(x, t)| (*x, self.edge(t))).collect();
                let other = self.edge(other);
                if let Some(x) = self.number(*value) {
                    let way = ways.iter().find(|w| w.0 == x).map_or(&other, |w| &w.1).clone();
                    self.tail(Tail::Jump(way));
                    return Ok(());
                }
                ways.sort_by_key(|w| w.0);
                let r = self.reg(*value);
                self.switch(r, &ways, &other);
            }
            End::Return(values) => {
                let types: Vec<Type> = self.func.params().iter().map(|v| self.func.values[*v as usize]).collect();
                let (_, args_end) = places(&types, 0);
                let (places, _) = places(&self.func.results, args_end);
                let floats: Vec<bool> = self.func.results.iter().map(|ty| *ty == Type::F64).collect();
                let values: Vec<From> = values.iter().map(|v| self.from(*v)).collect();
                let registers = self.hand(&values, &floats, &places, Spot::In);
                self.tail(Tail::Return(registers, self.func.fails.then_some(false)));
            }
            End::Fail => self.tail(Tail::Return(vec![], Some(true))),
            End::Unreachable => self.tail(Tail::Trap),
        }
        debug_assert!(self.undo.is_none() && !self.never, "^{b}");
        Ok(())
    }

    /// Compares `r` with a number that need not be small.
    fn compare_int(&mut self, r: Reg, x: i64) {
        let right = match i32::try_from(x) {
            Ok(x) => Src::Int(x),
            Err(_) => {
                let big = self.int();
                self.moves(big, From::Int(x));
                Src::Reg(big)
            }
        };
        self.put(Ins::Cmp(Src::Reg(r), right));
    }

    /// The cases are in order.
    fn switch(&mut self, r: Reg, ways: &[(i64, Edge)], other: &Edge) {
        let next = |s: &mut Self, cc: Cc, yes: Edge| {
            let next = s.block(vec![], false);
            s.tail(Tail::Branch(Cond::Cc(cc), yes, Self::go(next)));
            s.now = next;
        };
        if ways.len() < 5 {
            for (x, way) in ways {
                self.compare_int(r, *x);
                next(self, Cc::Equal, way.clone());
            }
            return self.tail(Tail::Jump(other.clone()));
        }
        let (first, last) = (ways[0].0, ways[ways.len() - 1].0);
        let count = last as i128 - first as i128 + 1;
        if count <= ways.len() as i128 * 3 {
            // A table with the address for each number
            let i = self.int();
            self.moves(i, From::Reg(r));
            if first != 0 {
                let by = match i32::try_from(first) {
                    Ok(x) => Src::Int(x),
                    Err(_) => {
                        let big = self.int();
                        self.moves(big, From::Int(first));
                        Src::Reg(big)
                    }
                };
                self.put(Ins::Alu(Alu::Sub, i, by));
            }
            self.put(Ins::Cmp(Src::Reg(i), Src::Int(count as i32 - 1)));
            next(self, Cc::Above, other.clone());
            let at = self.pool.room(count as usize * 8, 8);
            let table = self.int();
            self.put(Ins::Lea(table, Mem { base: Spot::Data(at), index: None, at: 0 }));
            let all = (0..count).map(|n| {
                let x = (first as i128 + n) as i64;
                ways.binary_search_by_key(&x, |w| w.0).map_or(other, |i| &ways[i].1).clone()
            });
            return self.tail(Tail::Table(Mem { base: Spot::Reg(table), index: Some((i, 8)), at: 0 }, at, all.collect()));
        }
        let half = ways.len() / 2;
        self.compare_int(r, ways[half].0);
        let below = self.block(vec![], false);
        next(self, Cc::Less, Self::go(below));
        self.switch(r, &ways[half..], other);
        self.now = below;
        self.switch(r, &ways[..half], other);
    }

    // Instructions

    fn inst(&mut self, inst: &Inst, b: Block) -> Result<(), String> {
        let out = inst.out;
        if inst.outs > 0 && !matches!(self.kind(out), Kind::Plain | Kind::Flags) {
            if let (Kind::Part, Op::Address { base, index, scale, at }) = (self.kind(out), &inst.op) {
                self.parts[out as usize] = Some(self.address(*base, *index, *scale, *at));
            }
            return Ok(());
        }
        let to = out.wrapping_add(VIRTUAL);
        match &inst.op {
            // Made again at each use
            Op::Int(_) | Op::Float(_) | Op::Bool(_) | Op::Null | Op::Data(..) | Op::Code(_) | Op::Slot(_) => {}
            Op::Bin(op, x, y) => self.bin(*op, *x, *y, to, b),
            Op::Checked(op, x, y) => self.checked(*op, *x, *y, inst, b),
            Op::Logic(op, x, y) => {
                let op = match op {
                    Logic::And => Alu::And,
                    Logic::Or => Alu::Or,
                    Logic::Xor => Alu::Xor,
                };
                self.commute(op, *x, *y, to, b);
            }
            Op::Compare(op, x, y) => {
                let cond = self.compare(*op, *x, *y);
                self.put(Ins::Set(cond, to));
            }
            Op::FloatCompare(op, x, y) => {
                let cond = self.float_compare(*op, *x, *y);
                self.put(Ins::Set(cond, to));
            }
            Op::FloatBin(op, x, y) => {
                // Never the other way round: which of two that are no numbers comes out depends on the order.
                let op = match op {
                    FloatBin::Add => Sse::Add,
                    FloatBin::Sub => Sse::Sub,
                    FloatBin::Mul => Sse::Mul,
                    FloatBin::Div => Sse::Div,
                };
                let right = self.src(*y);
                let left = self.from(*x);
                self.moves(to, left);
                self.put(Ins::Float(op, to, right));
            }
            Op::FloatUn(op, x) => {
                let (alu, bits) = match op {
                    FloatUn::Neg => (Alu::Xor, 1 << 63),
                    FloatUn::Abs => (Alu::And, !(1 << 63)),
                    FloatUn::Sqrt => {
                        // It keeps the upper half of `to`, so it would wait for whatever was there.
                        self.moves(to, From::Float(0));
                        let from = self.src(*x);
                        self.put(Ins::Float(Sse::Sqrt, to, from));
                        return Ok(());
                    }
                };
                let from = self.from(*x);
                self.moves(to, from);
                let at = self.pool.pair(bits);
                self.put(Ins::FloatBits(alu, to, at));
            }
            Op::Select(ty, c, x, y) => self.pick(*ty, *c, *x, *y, to),
            Op::Convert(Convert::IntToFloat, x) => {
                let from = match self.src(*x) {
                    Src::Int(_) => Src::Reg(self.reg(*x)),
                    other => other,
                };
                self.put(Ins::IntToFloat(to, from));
            }
            Op::Convert(_, x) => {
                let from = match self.from(*x) {
                    // The same bits for a register of the other kind
                    From::Float(bits) => From::Int(bits as i64),
                    From::Int(x) if self.func.values[out as usize] == Type::F64 => From::Float(x as u64),
                    other => other,
                };
                self.moves(to, from);
            }
            Op::FloatToInt(x) => self.float_to_int(*x, inst),
            Op::Address { base, index, scale, at } => {
                let from = self.address(*base, *index, *scale, *at);
                self.put(Ins::Lea(to, from));
            }
            Op::Load { mem, base, at } => {
                let from = self.at(*base, *at);
                self.put(Ins::Load(size(*mem), *mem == tanda_ir::Mem::F64, to, from));
            }
            Op::Store { mem, base, at, value } => {
                let to = self.at(*base, *at);
                let (from, float) = match self.from(*value) {
                    From::Int(x) if mem.size() < 8 => (Src::Int(x as i32), false),
                    From::Int(x) if i32::try_from(x).is_ok() => (Src::Int(x as i32), false),
                    From::Float(0) => (Src::Int(0), false),
                    From::Float(bits) => {
                        let r = self.int();
                        self.moves(r, From::Int(bits as i64));
                        (Src::Reg(r), false)
                    }
                    From::Int(x) => {
                        let r = self.int();
                        self.moves(r, From::Int(x));
                        (Src::Reg(r), false)
                    }
                    From::Reg(r) => (Src::Reg(r), *mem == tanda_ir::Mem::F64),
                };
                self.put(Ins::Store(size(*mem), float, to, from));
            }
            Op::Call(f, args) => {
                let sig = self.module.funcs[*f as usize].sig();
                self.call(Callee::Func(*f), &sig, args, inst);
            }
            Op::CallIndirect(code, sig, args) => {
                let to = Callee::Code(self.reg(*code));
                self.call(to, &self.module.sigs[*sig as usize].clone(), args, inst);
            }
            Op::CallRuntime(f, args) => self.call_runtime(*f, args, inst),
            Op::Retain { object, maybe } => {
                if *maybe {
                    let r = self.reg(*object);
                    self.put(Ins::CountMaybe(r));
                } else {
                    let count = self.at(*object, 0);
                    self.put(Ins::AluMem(Alu::Add, count, Src::Int(1)));
                }
            }
            Op::Release { object, ty, maybe } => {
                let next = self.block(vec![], false);
                let object = self.reg(*object);
                if *maybe {
                    self.put(Ins::Cmp(Src::Reg(object), Src::Int(0)));
                    let there = self.block(vec![], false);
                    self.tail(Tail::Branch(Cond::Cc(Cc::Equal), Self::go(next), Self::go(there)));
                    self.now = there;
                }
                let count = Mem { base: Spot::Reg(object), index: None, at: 0 };
                self.put(Ins::AluMem(Alu::Sub, count, Src::Int(1)));
                let last = self.block(vec![], true);
                self.tail(Tail::Branch(Cond::Cc(Cc::Equal), Self::go(last), Self::go(next)));
                self.now = last;
                let drop = self.module.runtime(DROP).ok_or("release without the function drop")?;
                self.runtime(drop, vec![From::Reg(object), From::Int(*ty as i64)]);
                self.tail(Tail::Jump(Self::go(next)));
                self.now = next;
            }
            Op::Unique(p) => {
                let count = self.at(*p, 0);
                self.put(Ins::Cmp(Src::Mem(count), Src::Int(1)));
                self.put(Ins::Set(Cond::Cc(Cc::Equal), to));
            }
            Op::Step(n) => {
                let by = match self.number(*n) {
                    Some(n) if (0..=i32::MAX as i64).contains(&n) => Src::Int(n as i32),
                    _ => Src::Reg(self.reg(*n)),
                };
                self.take(FUEL, by, out);
            }
            Op::Enter => self.take(ROOM, Src::Int(1), out),
            Op::Leave => self.put(Ins::Lea(ROOM, Mem { base: Spot::Reg(ROOM), index: None, at: 1 })),
            Op::Place(place) => {
                let (old, new) = (self.int(), self.int());
                self.put(Ins::Load(Size::B8, false, old, context(context::PLACE)));
                self.moves(new, From::Int(place.cell() as i64));
                self.put(Ins::Test(old, Src::Reg(old)));
                self.put(Ins::Cmov(Cc::NotEqual, new, old));
                self.put(Ins::Store(Size::B8, false, context(context::PLACE), Src::Reg(new)));
            }
        }
        Ok(())
    }

    /// Takes so much from a counter. True when there was less, and then it stays as it is.
    fn take(&mut self, counter: Reg, by: Src, out: Val) {
        if self.kind(out) == Kind::Flags {
            self.put(Ins::Alu(Alu::Sub, counter, by));
            self.flags = Some(Cond::Cc(Cc::Below));
            self.undo = Some(Ins::Alu(Alu::Add, counter, by));
            return;
        }
        let left = self.int();
        self.moves(left, From::Reg(counter));
        self.put(Ins::Alu(Alu::Sub, left, by));
        self.put(Ins::Cmov(Cc::AboveEq, counter, left));
        if self.used(out) {
            self.put(Ins::Set(Cond::Cc(Cc::Below), out + VIRTUAL));
        }
    }

    fn call_runtime(&mut self, f: u32, args: &[Val], inst: &Inst) {
        let sig = &self.module.runtime[f as usize].sig;
        let values = args.iter().map(|v| self.from(*v)).collect();
        self.runtime(f, values);
        let first = inst.out.wrapping_add(VIRTUAL);
        if !sig.fails {
            if inst.outs > 0 && self.used(inst.out) {
                self.moves(first, From::Reg(A));
            }
            return;
        }
        if !sig.results.is_empty() && self.used(inst.out) {
            // Also after a failure, where it means nothing.
            self.put(Ins::Load(Size::B8, false, first, context(context::OUT)));
        }
        let failed = inst.out + inst.outs - 1;
        if self.used(failed) {
            if self.kind(failed) == Kind::Flags {
                self.put(Ins::Test(A, Src::Reg(A)));
                self.flags = Some(Cond::Cc(Cc::NotEqual));
            } else {
                self.moves(failed + VIRTUAL, From::Reg(A));
            }
        }
    }

    /// The operand that `d` gets first, and the other one. Best is one that nobody needs afterwards, because then nothing is moved.
    fn first(&self, x: Val, y: Val, d: Val, b: Block) -> (Val, Val) {
        if self.number(x).is_some() || self.kind(x) == Kind::Folded {
            return (y, x);
        }
        if self.number(y).is_some() || self.kind(y) == Kind::Folded {
            return (x, y);
        }
        // Around a loop the result becomes this parameter.
        let becomes = |v: Val| {
            let (block, at) = self.facts.made[v as usize];
            at == u32::MAX
                && self.facts.graph.before[block as usize].iter().any(|from| {
                    let i = self.func.blocks[block as usize].params.iter().position(|p| *p == v);
                    let ways = targets(&self.func.blocks[*from as usize].end);
                    ways.iter().any(|t| t.block == block && i.is_some_and(|i| t.args.get(i) == Some(&d)))
                })
        };
        let order = |v: Val| {
            let (block, at) = self.facts.made[v as usize];
            (self.facts.graph.at[block as usize], at.wrapping_add(1))
        };
        let rank = |v: Val| (becomes(v), self.facts.dies(v, b), order(v));
        if rank(y) > rank(x) {
            (y, x)
        } else {
            (x, y)
        }
    }

    fn commute(&mut self, op: Alu, x: Val, y: Val, to: Reg, b: Block) {
        let (x, y) = self.first(x, y, to - VIRTUAL, b);
        let right = self.src(y);
        let left = self.from(x);
        self.moves(to, left);
        self.put(Ins::Alu(op, to, right));
    }

    fn bin(&mut self, op: Bin, x: Val, y: Val, to: Reg, b: Block) {
        let alu = match op {
            Bin::Add => {
                let (x, y) = self.first(x, y, to - VIRTUAL, b);
                if self.number(x).is_none() && self.kind(y) != Kind::Folded {
                    let base = Spot::Reg(self.reg(x));
                    if let Some(at) = self.small(y) {
                        return self.put(Ins::Lea(to, Mem { base, index: None, at }));
                    }
                    if !self.facts.dies(x, b) {
                        let index = Some((self.reg(y), 1));
                        return self.put(Ins::Lea(to, Mem { base, index, at: 0 }));
                    }
                }
                Alu::Add
            }
            Bin::Sub => {
                if let (Some(at), None) = (self.small(y).and_then(i32::checked_neg), self.number(x)) {
                    let base = Spot::Reg(self.reg(x));
                    return self.put(Ins::Lea(to, Mem { base, index: None, at }));
                }
                let right = self.src(y);
                let left = self.from(x);
                self.moves(to, left);
                return self.put(Ins::Alu(Alu::Sub, to, right));
            }
            Bin::And => Alu::And,
            Bin::Or => Alu::Or,
            Bin::Xor => Alu::Xor,
            Bin::Mul => {
                let (x, y) = self.first(x, y, to - VIRTUAL, b);
                if let Some(by) = self.number(y) {
                    let x = self.reg(x);
                    return self.times(to, x, by);
                }
                let right = self.src(y);
                let left = self.from(x);
                self.moves(to, left);
                return self.put(Ins::Mul(to, right));
            }
            Bin::MulHigh => {
                let (left, right) = (self.from(x), self.reg(y));
                return self.high(to, left, right);
            }
            Bin::Div | Bin::Rem => return self.divide(op == Bin::Rem, x, y, to),
            Bin::Shl | Bin::Shr | Bin::ShrZero => {
                let op = match op {
                    Bin::Shl => Shift::Left,
                    Bin::Shr => Shift::Signed,
                    _ => Shift::Right,
                };
                let left = self.from(x);
                if let Some(by) = self.number(y) {
                    self.moves(to, left);
                    if by & 63 != 0 {
                        self.put(Ins::Shift(op, to, Some(by as u8 & 63)));
                    }
                    return;
                }
                let by = self.from(y);
                self.moves(to, left);
                self.moves(C, by);
                return self.put(Ins::Shift(op, to, None));
            }
        };
        self.commute(alu, x, y, to, b);
    }

    /// to = from * by, cut off to 64 bits
    fn times(&mut self, to: Reg, from: Reg, by: i64) {
        let scaled = |scale: u8| Mem { base: Spot::Reg(from), index: Some((from, scale)), at: 0 };
        match by {
            0 => self.moves(to, From::Int(0)),
            1 => self.moves(to, From::Reg(from)),
            -1 => {
                self.moves(to, From::Reg(from));
                self.put(Ins::One(One::Neg, to));
            }
            2 | 3 | 5 | 9 => self.put(Ins::Lea(to, scaled(by as u8 - 1))),
            _ if by.count_ones() == 1 => {
                self.moves(to, From::Reg(from));
                self.put(Ins::Shift(Shift::Left, to, Some(by.trailing_zeros() as u8)));
            }
            _ => match i32::try_from(by) {
                Ok(by) => self.put(Ins::MulInt(to, Src::Reg(from), by)),
                Err(_) => {
                    let big = self.int();
                    self.moves(big, From::Int(by));
                    self.moves(to, From::Reg(from));
                    self.put(Ins::Mul(to, Src::Reg(big)));
                }
            },
        }
    }

    /// The upper half of the product
    fn high(&mut self, to: Reg, left: From, right: Reg) {
        self.moves(A, left);
        self.put(Ins::Wide(One::WideMul, true, right));
        self.moves(to, From::Reg(D));
    }

    /// The second result of an instruction that is never wrong
    fn right(&mut self, wrong: Val) {
        if self.kind(wrong) == Kind::Flags {
            self.never = true;
        } else if self.used(wrong) {
            self.moves(wrong + VIRTUAL, From::Int(0));
        }
    }

    fn checked(&mut self, op: Checked, x: Val, y: Val, inst: &Inst, b: Block) {
        let (to, wrong) = (inst.out + VIRTUAL, inst.out + 1);
        let alu = match op {
            Checked::Add => Alu::Add,
            Checked::Sub => Alu::Sub,
            Checked::Mul => {
                let (x, y) = self.first(x, y, inst.out, b);
                if let (Some(by), None) = (self.small(y), self.number(x)) {
                    let from = self.reg(x);
                    self.put(Ins::MulInt(to, Src::Reg(from), by));
                } else {
                    let right = match self.src(y) {
                        Src::Int(_) => Src::Reg(self.reg(y)),
                        other => other,
                    };
                    let left = self.from(x);
                    self.moves(to, left);
                    self.put(Ins::Mul(to, right));
                }
                return self.overflow(wrong);
            }
            Checked::Div | Checked::Rem => return self.checked_divide(op == Checked::Rem, x, y, inst),
        };
        let (x, y) = if op == Checked::Add { self.first(x, y, inst.out, b) } else { (x, y) };
        let right = self.src(y);
        let left = self.from(x);
        self.moves(to, left);
        self.put(Ins::Alu(alu, to, right));
        self.overflow(wrong);
    }

    fn overflow(&mut self, wrong: Val) {
        if self.kind(wrong) == Kind::Flags {
            self.flags = Some(Cond::Cc(Cc::Overflow));
        } else if self.used(wrong) {
            self.put(Ins::Set(Cond::Cc(Cc::Overflow), wrong + VIRTUAL));
        }
    }

    /// The divisor is neither 0 nor -1.
    fn divide(&mut self, rem: bool, x: Val, y: Val, to: Reg) {
        if let Some(by) = self.number(y).filter(|by| !matches!(by, 0 | -1)) {
            let x = self.reg(x);
            return self.divide_by(rem, x, by, to);
        }
        let (x, y) = (self.reg(x), self.reg(y));
        let out = self.int();
        let after = self.block(vec![out], false);
        self.quotient(rem, x, y, after, None);
        self.now = after;
        self.moves(to, From::Reg(out));
    }

    /// Divides and jumps to `after`, whose parameter gets the result. Dividing 64 bits takes several times as long as 32 on many
    /// processors, and most numbers are small, so both ways are there. `special`: where to go when the divisor is -1.
    fn quotient(&mut self, rem: bool, x: Reg, y: Reg, after: Label, special: Option<Label>) {
        let result = From::Reg(if rem { D } else { A });
        let done = |s: &mut Self| {
            let out = s.int();
            s.moves(out, result);
            let mut args = vec![From::Reg(out)];
            // Not wrong, when somebody asks
            if s.code.blocks[after as usize].params.len() == 2 {
                args.push(From::Int(0));
            }
            s.tail(Tail::Jump(Edge { to: after, args }));
        };
        let upper = self.int();
        self.moves(upper, From::Reg(x));
        self.put(Ins::Alu(Alu::Or, upper, Src::Reg(y)));
        self.put(Ins::Shift(Shift::Right, upper, Some(32)));
        let (short, long) = (self.block(vec![], false), self.block(vec![], false));
        self.tail(Tail::Branch(Cond::Cc(Cc::NotEqual), Self::go(long), Self::go(short)));

        self.now = short;
        self.moves(A, From::Reg(x));
        self.put(Ins::NoSign);
        self.put(Ins::Wide(One::Div, false, y));
        done(self);

        self.now = long;
        if let Some(special) = special {
            self.put(Ins::Cmp(Src::Reg(y), Src::Int(-1)));
            let next = self.block(vec![], false);
            self.tail(Tail::Branch(Cond::Cc(Cc::Equal), Self::go(special), Self::go(next)));
            self.now = next;
        }
        self.moves(A, From::Reg(x));
        self.put(Ins::Sign);
        self.put(Ins::Wide(One::Idiv, true, y));
        done(self);
    }

    fn checked_divide(&mut self, rem: bool, x: Val, y: Val, inst: &Inst) {
        let (to, wrong) = (inst.out + VIRTUAL, inst.out + 1);
        match self.number(y) {
            Some(0) => {
                self.moves(to, From::Int(0));
                if self.kind(wrong) == Kind::Flags {
                    // Always: a comparison that is true
                    self.put(Ins::Cmp(Src::Reg(to), Src::Int(0)));
                    self.flags = Some(Cond::Cc(Cc::Equal));
                } else if self.used(wrong) {
                    self.moves(wrong + VIRTUAL, From::Int(1));
                }
                return;
            }
            Some(-1) if rem => {
                self.moves(to, From::Int(0));
                return self.right(wrong);
            }
            Some(-1) => {
                let from = self.from(x);
                self.moves(to, from);
                self.put(Ins::One(One::Neg, to));
                return self.overflow(wrong);
            }
            Some(by) => {
                let x = self.reg(x);
                self.divide_by(rem, x, by, to);
                return self.right(wrong);
            }
            None => {}
        }
        let (x, y) = (self.reg(x), self.reg(y));
        // When only the branch behind this asks, and nobody looks at the number on the wrong way, the wrong ways lead there directly.
        let direct = self.kind(wrong) == Kind::Flags && self.only_when_right(inst.out);
        let cond = !direct && self.used(wrong);
        let mut params = vec![self.int()];
        if cond {
            params.push(self.int());
        }
        let after = self.block(params.clone(), false);
        let bad = if direct {
            let way = self.wrong_way(inst.out);
            let bad = self.block(vec![], true);
            self.code.blocks[bad as usize].tail = Tail::Jump(way);
            bad
        } else {
            let bad = self.block(vec![], true);
            let args = if cond { vec![From::Int(0), From::Int(1)] } else { vec![From::Int(0)] };
            self.code.blocks[bad as usize].tail = Tail::Jump(Edge { to: after, args });
            bad
        };
        let (good, minus) = (self.block(vec![], false), self.block(vec![], true));
        self.put(Ins::Cmp(Src::Reg(y), Src::Int(0)));
        self.tail(Tail::Branch(Cond::Cc(Cc::Equal), Self::go(bad), Self::go(good)));
        self.now = good;
        self.quotient(rem, x, y, after, Some(minus));

        self.now = minus;
        let mut args = vec![From::Int(0)];
        if !rem {
            let out = self.int();
            self.moves(out, From::Reg(x));
            self.put(Ins::One(One::Neg, out));
            let fine = self.block(vec![], true);
            self.tail(Tail::Branch(Cond::Cc(Cc::Overflow), Self::go(bad), Self::go(fine)));
            self.now = fine;
            args = vec![From::Reg(out)];
        }
        if cond {
            args.push(From::Int(0));
        }
        self.tail(Tail::Jump(Edge { to: after, args }));

        self.now = after;
        if self.used(inst.out) {
            self.moves(to, From::Reg(params[0]));
        }
        if direct {
            self.never = true;
        } else if self.kind(wrong) == Kind::Flags {
            self.put(Ins::Cmp(Src::Reg(params[1]), Src::Int(0)));
            self.flags = Some(Cond::Cc(Cc::NotEqual));
        } else if cond {
            self.moves(wrong + VIRTUAL, From::Reg(params[1]));
        }
    }

    /// Where the branch behind an instruction goes when something is wrong
    fn wrong_way(&mut self, v: Val) -> Edge {
        let b = self.facts.made[v as usize].0;
        let func = self.func;
        let End::Branch { yes, .. } = &func.blocks[b as usize].end else { unreachable!("Kind::Flags is for branches") };
        self.edge(yes)
    }

    /// Whether every use of the first result is where the branch behind its instruction goes when nothing is wrong.
    fn only_when_right(&self, v: Val) -> bool {
        let b = self.facts.made[v as usize].0;
        let End::Branch { yes, no, .. } = &self.func.blocks[b as usize].end else { return false };
        if yes.args.contains(&v) {
            return false;
        }
        let graph = &self.facts.graph;
        let alone = graph.before[no.block as usize].len() == 1;
        self.facts.users[v as usize].iter().all(|(x, at)| if *x == b { *at == At::End } else { alone && graph.dominates(no.block, *x) })
    }

    /// Division by a number that is known: multiplication and shifts. The number is neither 0 nor -1.
    fn divide_by(&mut self, rem: bool, x: Reg, by: i64, to: Reg) {
        if by == 1 {
            return self.moves(to, if rem { From::Int(0) } else { From::Reg(x) });
        }
        let quotient = self.int();
        let size = by.unsigned_abs();
        if size.is_power_of_two() {
            let bits = size.trailing_zeros() as u8;
            // Toward zero: a negative number gets the divisor less one added before.
            let sum = self.int();
            self.moves(sum, From::Reg(x));
            if bits > 1 {
                self.put(Ins::Shift(Shift::Signed, sum, Some(63)));
            }
            self.put(Ins::Shift(Shift::Right, sum, Some(64 - bits)));
            self.put(Ins::Alu(Alu::Add, sum, Src::Reg(x)));
            if rem && bits < 31 {
                self.put(Ins::Alu(Alu::And, sum, Src::Int(-(size as i64) as i32)));
                self.moves(to, From::Reg(x));
                return self.put(Ins::Alu(Alu::Sub, to, Src::Reg(sum)));
            }
            self.moves(quotient, From::Reg(sum));
            self.put(Ins::Shift(Shift::Signed, quotient, Some(bits)));
            if by < 0 {
                self.put(Ins::One(One::Neg, quotient));
            }
        } else {
            let (factor, shift) = magic(by);
            let high = self.int();
            self.high(high, From::Int(factor), x);
            self.moves(quotient, From::Reg(high));
            if by > 0 && factor < 0 {
                self.put(Ins::Alu(Alu::Add, quotient, Src::Reg(x)));
            } else if by < 0 && factor > 0 {
                self.put(Ins::Alu(Alu::Sub, quotient, Src::Reg(x)));
            }
            if shift > 0 {
                self.put(Ins::Shift(Shift::Signed, quotient, Some(shift)));
            }
            // One more when it is negative
            let sign = self.int();
            self.moves(sign, From::Reg(quotient));
            self.put(Ins::Shift(Shift::Right, sign, Some(63)));
            self.put(Ins::Alu(Alu::Add, quotient, Src::Reg(sign)));
        }
        if !rem {
            return self.moves(to, From::Reg(quotient));
        }
        let product = self.int();
        self.times(product, quotient, by);
        self.moves(to, From::Reg(x));
        self.put(Ins::Alu(Alu::Sub, to, Src::Reg(product)));
    }

    fn pick(&mut self, ty: Type, c: Val, x: Val, y: Val, to: Reg) {
        if let Some(c) = self.number(c) {
            let from = self.from(if c == 1 { x } else { y });
            return self.moves(to, from);
        }
        if ty == Type::F64 {
            // `minsd` and `maxsd` are exactly "a if a < b else b" and "a if a > b else b", also for what is not a number and for -0.0.
            if let (Kind::Late, Some(Op::FloatCompare(op, a, b))) = (self.kind(c), self.made(c).cloned()) {
                let sse = match op {
                    Cmp::Lt if (a, b) == (x, y) => Some(Sse::Min),
                    Cmp::Gt if (a, b) == (x, y) => Some(Sse::Max),
                    // "b if a < b else a" is "b if b > a else a".
                    Cmp::Lt if (b, a) == (x, y) => Some(Sse::Max),
                    Cmp::Gt if (b, a) == (x, y) => Some(Sse::Min),
                    _ => None,
                };
                if let (Some(sse), true) = (sse, a != b) {
                    let right = self.src(y);
                    let left = self.from(x);
                    self.moves(to, left);
                    return self.put(Ins::Float(sse, to, right));
                }
            }
        }
        let no = self.from(y);
        let yes = self.reg(x);
        if ty == Type::F64 {
            let cond = self.cond(c);
            self.moves(to, no);
            return self.put(Ins::Pick(cond, to, yes));
        }
        let cond = self.cond(c);
        if let Cond::Cc(cc) = cond {
            self.moves(to, no);
            return self.put(Ins::Cmov(cc, to, yes));
        }
        // Constants do not change the flags.
        let no = match no {
            From::Reg(r) => r,
            _ => self.reg(y),
        };
        match cond {
            // Equal: neither "not equal" nor "no number"
            Cond::FloatEqual => {
                self.moves(to, From::Reg(yes));
                self.put(Ins::Cmov(Cc::NotEqual, to, no));
                self.put(Ins::Cmov(Cc::Parity, to, no));
            }
            _ => {
                self.moves(to, From::Reg(no));
                self.put(Ins::Cmov(Cc::NotEqual, to, yes));
                self.put(Ins::Cmov(Cc::Parity, to, yes));
            }
        }
    }

    /// The instruction gives -2^63 for everything that does not fit, and for -2^63 itself.
    fn float_to_int(&mut self, x: Val, inst: &Inst) {
        let (to, wrong) = (inst.out + VIRTUAL, inst.out + 1);
        let from = self.reg(x);
        self.put(Ins::FloatToInt(to, Src::Reg(from)));
        if !self.used(wrong) {
            return;
        }
        let limit = Src::Mem(Mem { base: Spot::Data(self.pool.word(MINUS_2_63)), index: None, at: 0 });
        // Only for that number minus 1 overflows.
        self.put(Ins::Cmp(Src::Reg(to), Src::Int(1)));
        if self.kind(wrong) == Kind::Flags {
            let bad = self.wrong_way(inst.out);
            let (perhaps, after) = (self.block(vec![], true), self.block(vec![], false));
            self.tail(Tail::Branch(Cond::Cc(Cc::Overflow), Self::go(perhaps), Self::go(after)));
            self.now = perhaps;
            self.put(Ins::FloatCmp(from, limit));
            self.tail(Tail::Branch(Cond::FloatUnequal, bad, Self::go(after)));
            self.now = after;
            self.never = true;
            return;
        }
        let (perhaps, other) = (self.int(), wrong + VIRTUAL);
        self.put(Ins::Set(Cond::Cc(Cc::Overflow), perhaps));
        self.put(Ins::FloatCmp(from, limit));
        self.put(Ins::Set(Cond::FloatUnequal, other));
        self.put(Ins::Alu(Alu::And, other, Src::Reg(perhaps)));
    }
}

/// The factor and the shift that divide by a number: Hacker's Delight, "Signed division by divisors <= -2 and >= 2". Not for powers of two.
fn magic(by: i64) -> (i64, u8) {
    const HALF: u64 = 1 << 63;
    let size = by.unsigned_abs();
    let t = HALF + (by as u64 >> 63);
    let limit = t - 1 - t % size;
    let mut p = 63;
    let (mut q1, mut r1) = (HALF / limit, HALF % limit);
    let (mut q2, mut r2) = (HALF / size, HALF % size);
    loop {
        p += 1;
        (q1, r1) = (q1.wrapping_mul(2), r1.wrapping_mul(2));
        if r1 >= limit {
            (q1, r1) = (q1.wrapping_add(1), r1.wrapping_sub(limit));
        }
        (q2, r2) = (q2.wrapping_mul(2), r2.wrapping_mul(2));
        if r2 >= size {
            (q2, r2) = (q2.wrapping_add(1), r2.wrapping_sub(size));
        }
        let delta = size - r2;
        if q1 >= delta && !(q1 == delta && r1 == 0) {
            break;
        }
    }
    let factor = q2.wrapping_add(1) as i64;
    (if by < 0 { factor.wrapping_neg() } else { factor }, (p - 64) as u8)
}

#[cfg(test)]
mod tests {
    use super::magic;

    #[test]
    fn division_by_multiplication() {
        let mut divisors: Vec<i64> = (3..200).chain([1000, 3600, 1_000_000_007, i64::MAX, i64::MAX - 1, i64::MIN + 1]).collect();
        divisors.retain(|d| !d.unsigned_abs().is_power_of_two());
        divisors.extend(divisors.clone().iter().map(|d| -d));
        for by in divisors {
            let (factor, shift) = magic(by);
            let near = [
                0,
                1,
                by.wrapping_sub(1),
                by,
                by.wrapping_add(1),
                by.wrapping_mul(1000),
                i64::MAX,
                i64::MIN,
                i64::MIN + 1,
                i64::MAX / by * by,
            ];
            for x in near.iter().flat_map(|x| [*x, x.wrapping_neg(), x.wrapping_sub(1)]) {
                let mut q = ((factor as i128 * x as i128) >> 64) as i64;
                if by > 0 && factor < 0 {
                    q = q.wrapping_add(x);
                } else if by < 0 && factor > 0 {
                    q = q.wrapping_sub(x);
                }
                q >>= shift;
                q += (q as u64 >> 63) as i64;
                assert_eq!(q, x / by, "{x} / {by}");
            }
        }
    }
}
