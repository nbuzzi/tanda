//! One function while it is written: blocks, and variables that change turned into values that do not.
//!
//! A variable has a number here for each of its parts. `write` says what it is from now on in the present block, `read` finds what it
//! is: in this block, or in the blocks that lead here. Where they disagree the block gets a parameter. That is the way of Braun, Buchwald
//! and others, "Simple and Efficient Construction of Static Single Assignment Form". A block is `seal`ed when no other jump to it will
//! come; before that a variable read there gets its parameter in advance.
//!
//! `finish` takes away what that leaves behind: parameters that are always the same value, code that nobody gets to, values that nobody
//! uses.
use std::collections::{HashMap, HashSet};
use tanda_ir::build::Builder;
use tanda_ir::{end_uses, end_uses_mut, targets, targets_mut, uses, uses_mut, Bin, Block, Cmp, End, Func, Inst, Mem, Module, Op, Place};
use tanda_ir::{Runtime, Target, Type, Val, NONE};

/// What is known about a value without running anything
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    Null,
    /// An object in the data of the image, of this length. Its owners need not be counted.
    Static(i64),
    Int(i64),
}

pub struct Ssa {
    pub b: Builder,
    /// Who jumps to each block: the block, and which of its ways
    preds: Vec<Vec<(Block, usize)>>,
    sealed: Vec<bool>,
    /// Parameters of blocks that are not sealed yet, whose arguments are still missing
    open: Vec<Vec<(u32, Val)>>,
    defs: HashMap<(Block, u32), Val>,
    vars: Vec<Type>,
    known: HashMap<Val, Known>,
    /// Blocks in the order in which they were written
    order: Vec<Block>,
}

impl Ssa {
    pub fn new(name: &str, params: &[Type], results: &[Type]) -> Ssa {
        let b = Builder::new(name, params, results, true);
        let (defs, known) = (HashMap::new(), HashMap::new());
        Ssa { b, preds: vec![vec![]], sealed: vec![true], open: vec![vec![]], defs, vars: vec![], known, order: vec![0] }
    }

    // Blocks

    pub fn block(&mut self, params: &[Type]) -> Block {
        self.preds.push(vec![]);
        self.sealed.push(false);
        self.open.push(vec![]);
        self.b.new_block(params)
    }

    pub fn cold(&mut self) -> Block {
        let block = self.block(&[]);
        self.b.func.blocks[block as usize].cold = true;
        block
    }

    /// What follows is written into this block.
    pub fn go(&mut self, block: Block) {
        self.b.block = block;
        self.order.push(block);
    }

    pub fn params(&self, block: Block) -> Vec<Val> {
        self.b.func.blocks[block as usize].params.clone()
    }

    /// Nobody gets to the present block.
    pub fn dead(&self) -> bool {
        let here = self.b.block as usize;
        here != 0 && self.sealed[here] && self.preds[here].is_empty()
    }

    /// The end of the present block, whatever it is.
    pub fn end_with(&mut self, end: End) {
        let (here, dead) = (self.b.block, self.dead());
        if dead {
            return self.b.end(End::Unreachable);
        }
        for (way, target) in targets(&end).into_iter().enumerate() {
            debug_assert!(!self.sealed[target.block as usize], "a jump to a block that is sealed");
            self.preds[target.block as usize].push((here, way));
        }
        self.b.end(end);
    }

    pub fn jump(&mut self, block: Block, args: &[Val]) {
        self.end_with(End::Jump(Target { block, args: args.to_vec() }));
    }

    pub fn branch(&mut self, cond: Val, yes: Block, no: Block) {
        let to = |block| Target { block, args: vec![] };
        self.end_with(End::Branch { cond, yes: to(yes), no: to(no) });
    }

    /// The end of a block that goes nowhere. What is written after it is thrown away.
    pub fn stop(&mut self, end: End) {
        self.end_with(end);
        let next = self.block(&[]);
        self.enter(next);
    }

    /// Goes on in this block, to which every jump is written already.
    pub fn enter(&mut self, block: Block) {
        self.seal(block);
        self.go(block);
    }

    /// No other jump to this block will come.
    pub fn seal(&mut self, block: Block) {
        self.sealed[block as usize] = true;
        for (var, _) in std::mem::take(&mut self.open[block as usize]) {
            self.hand_over(var, block);
        }
    }

    /// Every jump to the block gives it the value that the variable has there.
    fn hand_over(&mut self, var: u32, block: Block) -> Vec<Val> {
        let preds = self.preds[block as usize].clone();
        let mut all = vec![];
        for (from, way) in preds {
            let v = self.read_at(var, from);
            targets_mut(&mut self.b.func.blocks[from as usize].end)[way].args.push(v);
            all.push(v);
        }
        all
    }

    // Variables

    pub fn var(&mut self, ty: Type) -> u32 {
        self.vars.push(ty);
        self.vars.len() as u32 - 1
    }

    pub fn write(&mut self, var: u32, value: Val) {
        self.defs.insert((self.b.block, var), value);
    }

    pub fn read(&mut self, var: u32) -> Val {
        self.read_at(var, self.b.block)
    }

    fn read_at(&mut self, var: u32, start: Block) -> Val {
        let (mut at, mut passed) = (start, vec![]);
        let found = loop {
            if let Some(v) = self.defs.get(&(at, var)) {
                break *v;
            }
            let ty = self.vars[var as usize];
            if self.sealed[at as usize] {
                match self.preds[at as usize][..] {
                    [] => break self.nothing(ty, at),
                    [(one, _)] => {
                        passed.push(at);
                        at = one;
                        continue;
                    }
                    _ => {}
                }
            }
            let param = self.b.func.value(ty);
            self.b.func.blocks[at as usize].params.push(param);
            self.defs.insert((at, var), param);
            if !self.sealed[at as usize] {
                self.open[at as usize].push((var, param));
                break param;
            }
            let args = self.hand_over(var, at);
            // The same from everywhere, and nobody has seen the parameter.
            if args.iter().all(|a| *a == args[0]) && args[0] != param {
                self.b.func.blocks[at as usize].params.pop();
                for (from, way) in self.preds[at as usize].clone() {
                    targets_mut(&mut self.b.func.blocks[from as usize].end)[way].args.pop();
                }
                self.defs.insert((at, var), args[0]);
                break args[0];
            }
            break param;
        };
        for block in passed {
            self.defs.insert((block, var), found);
        }
        found
    }

    /// What a variable is where nobody gave it a value: in code that is never reached.
    fn nothing(&mut self, ty: Type, block: Block) -> Val {
        let op = zero(ty);
        let known = op == Op::Null;
        let out = self.b.func.value(ty);
        self.b.func.blocks[block as usize].insts.insert(0, Inst { op, out, outs: 1 });
        if known {
            self.known.insert(out, Known::Null);
        }
        out
    }

    // Instructions

    pub fn op(&mut self, op: Op) -> Val {
        let known = match &op {
            Op::Null => Some(Known::Null),
            Op::Int(x) => Some(Known::Int(*x)),
            _ => None,
        };
        let out = self.b.op(op);
        if let Some(known) = known {
            self.known.insert(out, known);
        }
        out
    }

    pub fn known(&self, v: Val) -> Option<Known> {
        self.known.get(&v).copied()
    }
    /// The address of an object in the data of the image.
    pub fn data(&mut self, data: u32, length: i64) -> Val {
        let out = self.op(Op::Data(data, 0));
        self.known.insert(out, Known::Static(length));
        out
    }
    /// Its owners are not counted: it is null, or in the data of the image.
    pub fn fixed(&self, v: Val) -> bool {
        matches!(self.known(v), Some(Known::Null | Known::Static(_)))
    }

    pub fn int(&mut self, x: i64) -> Val {
        self.op(Op::Int(x))
    }
    pub fn zero(&mut self, ty: Type) -> Val {
        self.op(zero(ty))
    }
    pub fn bin(&mut self, op: Bin, a: Val, b: Val) -> Val {
        self.op(Op::Bin(op, a, b))
    }
    pub fn compare(&mut self, op: Cmp, a: Val, b: Val) -> Val {
        self.op(Op::Compare(op, a, b))
    }
    pub fn load(&mut self, mem: Mem, base: Val, at: i32) -> Val {
        self.op(Op::Load { mem, base, at })
    }
    pub fn store(&mut self, mem: Mem, base: Val, at: i32, value: Val) {
        self.op(Op::Store { mem, base, at, value });
    }
    pub fn place(&mut self, start: u32, end: u32) {
        self.op(Op::Place(Place { start, end }));
    }

    // The end

    /// The function without what is of no use. `runtime` is the list of the module.
    pub fn finish(mut self, runtime: &[Runtime]) -> Func {
        for block in 0..self.sealed.len() {
            if !self.sealed[block] {
                self.seal(block as Block);
            }
        }
        let known = self.known;
        let mut f = self.b.func;
        let mut names = Names((0..f.values.len() as Val).collect());
        let mut reached = reach(&f);
        same_params(&mut f, &reached, &mut names);
        for block in &mut f.blocks {
            block.insts.iter_mut().for_each(|i| uses_mut(&mut i.op, |v| *v = names.get(*v)));
            end_uses_mut(&mut block.end, |v| *v = names.get(*v));
            // Owners that need not be counted
            block.insts.retain(|i| match i.op {
                Op::Retain { object, .. } | Op::Release { object, .. } => !matches!(known.get(&object), Some(Known::Null | Known::Static(_))),
                _ => true,
            });
        }
        join(&mut f, &mut reached);
        moved(&mut f, &reached);
        unused(&mut f, &reached, runtime);

        // Blocks and values get new numbers, without gaps.
        let mut place = vec![NONE; f.blocks.len()];
        let mut order = vec![];
        for block in self.order.into_iter().chain(0..f.blocks.len() as Block) {
            if reached[block as usize] && place[block as usize] == NONE {
                place[block as usize] = order.len() as Block;
                order.push(block);
            }
        }
        let mut number = vec![NONE; f.values.len()];
        let mut values = vec![];
        for block in &order {
            let b = &f.blocks[*block as usize];
            for v in b.params.iter().copied().chain(b.insts.iter().flat_map(Inst::results)) {
                number[v as usize] = values.len() as Val;
                values.push(f.values[v as usize]);
            }
        }
        let blocks = order.iter().map(|block| {
            let mut b = std::mem::take(&mut f.blocks[*block as usize]);
            b.params.iter_mut().for_each(|v| *v = number[*v as usize]);
            for inst in &mut b.insts {
                uses_mut(&mut inst.op, |v| *v = number[*v as usize]);
                if inst.outs > 0 {
                    inst.out = number[inst.out as usize];
                }
            }
            end_uses_mut(&mut b.end, |v| *v = number[*v as usize]);
            targets_mut(&mut b.end).into_iter().for_each(|t| t.block = place[t.block as usize]);
            b
        });
        let blocks = blocks.collect();
        Func { blocks, values, ..f }
    }
}

pub fn zero(ty: Type) -> Op {
    match ty {
        Type::I64 => Op::Int(0),
        Type::F64 => Op::Float(0),
        Type::Bool => Op::Bool(false),
        Type::Ptr => Op::Null,
    }
}

/// Values that stand for other ones
struct Names(Vec<Val>);

impl Names {
    fn get(&mut self, v: Val) -> Val {
        let mut end = v;
        while self.0[end as usize] != end {
            end = self.0[end as usize];
        }
        let mut at = v;
        while at != end {
            at = std::mem::replace(&mut self.0[at as usize], end);
        }
        end
    }
}

fn reach(f: &Func) -> Vec<bool> {
    let mut reached = vec![false; f.blocks.len()];
    let mut todo = vec![0];
    while let Some(block) = todo.pop() {
        if !std::mem::replace(&mut reached[block as usize], true) {
            todo.extend(targets(&f.blocks[block as usize].end).iter().map(|t| t.block));
        }
    }
    reached
}

/// Takes away the parameters that every jump gives the same value, or themselves.
fn same_params(f: &mut Func, reached: &[bool], names: &mut Names) {
    let mut from = vec![vec![]; f.blocks.len()];
    for (block, _) in reached.iter().enumerate().filter(|(_, r)| **r) {
        for (way, t) in targets(&f.blocks[block].end).into_iter().enumerate() {
            from[t.block as usize].push((block, way));
        }
    }
    loop {
        let mut changed = false;
        for block in 1..f.blocks.len() {
            if from[block].is_empty() {
                continue;
            }
            let mut gone = vec![];
            for i in 0..f.blocks[block].params.len() {
                let param = f.blocks[block].params[i];
                let (mut one, mut many) = (NONE, false);
                for (pred, way) in &from[block] {
                    let v = names.get(targets(&f.blocks[*pred].end)[*way].args[i]);
                    if v != param && v != one {
                        many = one != NONE;
                        one = v;
                        if many {
                            break;
                        }
                    }
                }
                if !many && one != NONE {
                    names.0[param as usize] = one;
                    gone.push(i);
                }
            }
            for i in gone.into_iter().rev() {
                changed = true;
                f.blocks[block].params.remove(i);
                for (pred, way) in &from[block] {
                    targets_mut(&mut f.blocks[*pred].end)[*way].args.remove(i);
                }
            }
        }
        if !changed {
            return;
        }
    }
}

/// A variable whose value was moved has null in it. Where such a null can arrive, `release` has to look.
fn moved(f: &mut Func, reached: &[bool]) {
    let mut null = vec![false; f.values.len()];
    loop {
        let mut changed = false;
        let mut say = |null: &mut Vec<bool>, v: Val| changed |= !std::mem::replace(&mut null[v as usize], true);
        for (_, block) in f.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for inst in &block.insts {
                match inst.op {
                    Op::Null => say(&mut null, inst.out),
                    Op::Select(_, _, a, b) if null[a as usize] || null[b as usize] => say(&mut null, inst.out),
                    _ => {}
                }
            }
            for t in targets(&block.end) {
                for (param, arg) in f.blocks[t.block as usize].params.iter().zip(&t.args) {
                    if null[*arg as usize] {
                        say(&mut null, *param);
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
        if let Op::Retain { object, maybe } | Op::Release { object, maybe, .. } = &mut inst.op {
            *maybe |= null[*object as usize];
        }
    }
}

/// A block that only one jump leads to becomes the end of the block that has it.
fn join(f: &mut Func, reached: &mut [bool]) {
    let mut ways = vec![0; f.blocks.len()];
    for (block, _) in reached.iter().enumerate().filter(|(_, r)| **r) {
        targets(&f.blocks[block].end).iter().for_each(|t| ways[t.block as usize] += 1);
    }
    let mut names = Names((0..f.values.len() as Val).collect());
    for block in 0..f.blocks.len() {
        while let (true, End::Jump(t)) = (reached[block], &f.blocks[block].end) {
            let (next, args) = (t.block as usize, t.args.clone());
            if ways[next] != 1 || next == block || next == 0 {
                break;
            }
            reached[next] = false;
            let taken = std::mem::take(&mut f.blocks[next]);
            taken.params.iter().zip(args).for_each(|(p, a)| names.0[*p as usize] = a);
            f.blocks[block].insts.extend(taken.insts);
            f.blocks[block].end = taken.end;
        }
    }
    for block in &mut f.blocks {
        block.insts.iter_mut().for_each(|i| uses_mut(&mut i.op, |v| *v = names.get(*v)));
        end_uses_mut(&mut block.end, |v| *v = names.get(*v));
    }
}

/// Takes away instructions without effect and parameters that nobody uses.
fn unused(f: &mut Func, reached: &[bool], runtime: &[Runtime]) {
    let module = Module::default();
    let pure = |op: &Op| match op {
        Op::CallRuntime(f, _) => runtime[*f as usize].pure,
        op => module.pure(op),
    };
    // Who makes each value: an instruction, or a parameter
    let mut maker: Vec<Option<(usize, usize, bool)>> = vec![None; f.values.len()];
    let mut from = vec![vec![]; f.blocks.len()];
    let mut todo: Vec<Val> = vec![];
    for (b, block) in f.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
        block.params.iter().enumerate().for_each(|(i, v)| maker[*v as usize] = Some((b, i, true)));
        for (i, inst) in block.insts.iter().enumerate() {
            inst.results().for_each(|v| maker[v as usize] = Some((b, i, false)));
            if !pure(&inst.op) {
                uses(&inst.op, |v| todo.push(v));
            }
        }
        for (way, t) in targets(&block.end).into_iter().enumerate() {
            from[t.block as usize].push((b, way));
        }
        match &block.end {
            End::Branch { cond, .. } => todo.push(*cond),
            End::Switch { value, .. } => todo.push(*value),
            end @ End::Return(_) => end_uses(end, |v| todo.push(v)),
            _ => {}
        }
    }
    let mut used = HashSet::new();
    while let Some(v) = todo.pop() {
        if !used.insert(v) {
            continue;
        }
        match maker[v as usize] {
            Some((b, i, true)) => todo.extend(from[b].iter().map(|(p, way)| targets(&f.blocks[*p].end)[*way].args[i])),
            Some((b, i, false)) => uses(&f.blocks[b].insts[i].op, |v| todo.push(v)),
            None => {}
        }
    }
    for b in 0..f.blocks.len() {
        f.blocks[b].insts.retain(|inst| !pure(&inst.op) || inst.results().any(|v| used.contains(&v)));
        if b == 0 {
            continue;
        }
        for i in (0..f.blocks[b].params.len()).rev() {
            if !used.contains(&f.blocks[b].params[i]) {
                f.blocks[b].params.remove(i);
                for (p, way) in &from[b] {
                    targets_mut(&mut f.blocks[*p].end)[*way].args.remove(i);
                }
            }
        }
    }
}
