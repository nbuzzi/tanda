//! One function while it is made. Whoever makes it reads and writes variables, and this gives every value a name of its own, with parameters
//! of blocks where several ways meet: Braun and others, "Simple and Efficient Construction of Static Single Assignment Form". A block is
//! sealed when every jump to it is known. At the end, what nobody needs goes away, so the other files do not have to look for that.
use std::collections::HashMap;
use tanda_ir::{Block, Cmp, Code, End, Func, Inst, Kind, Mem, Op, To, Val};

/// Something that can get another value: one component of a variable of the program, or a place for a result
pub type Var = u32;

/// No block: the code before ended, and nothing can follow.
pub const NOWHERE: Block = Block::MAX;

/// What is known about a value without looking for the instruction that made it
#[derive(Clone, Copy, PartialEq)]
enum Known {
    Nothing,
    /// Null or a constant block: nobody counts it
    Free,
}

#[derive(Default)]
struct Draft {
    params: Vec<Val>,
    insts: Vec<Inst>,
    end: Option<End>,
    cold: bool,
    preds: Vec<Block>,
    sealed: bool,
    /// Variables have here the values that they have at the end of this block, whatever way was taken.
    like: Option<Block>,
    /// Parameters that get their values when the block is sealed
    waiting: Vec<(Var, Val)>,
}

pub struct Build {
    kinds: Vec<Kind>,
    known: Vec<Known>,
    blocks: Vec<Draft>,
    vars: Vec<Kind>,
    defs: HashMap<(Var, Block), Val>,
    /// In the order in which they were written
    order: Vec<Block>,
    /// The first instructions of the function
    first: Vec<Inst>,
    now: Block,
}

impl Build {
    pub fn new() -> Build {
        let mut b = Build {
            kinds: vec![],
            known: vec![],
            blocks: vec![],
            vars: vec![],
            defs: HashMap::new(),
            order: vec![],
            first: vec![],
            now: NOWHERE,
        };
        let entry = b.block();
        b.seal(entry);
        b.go_to(entry);
        b
    }

    /// How large it is so far
    pub fn size(&self) -> usize {
        self.kinds.len() + self.blocks.len()
    }

    // Blocks

    /// A new block, which runs as rarely as this one.
    pub fn block(&mut self) -> Block {
        let cold = self.blocks.get(self.now as usize).is_some_and(|b| b.cold);
        self.blocks.push(Draft { cold, ..Draft::default() });
        self.blocks.len() as Block - 1
    }

    /// One that is only reached from here, and rarely
    pub fn cold(&mut self) -> Block {
        let block = self.block();
        self.blocks[block as usize].cold = true;
        self.seal(block);
        block
    }

    /// One that many places jump to, and rarely. It is never sealed when nobody reads a variable there.
    pub fn rare(&mut self) -> Block {
        let block = self.block();
        self.blocks[block as usize].cold = true;
        block
    }

    /// One that follows this one, perhaps after a detour that changes no variable
    pub fn next(&mut self) -> Block {
        let block = self.block();
        self.blocks[block as usize].like = Some(self.now);
        self.seal(block);
        block
    }

    pub fn go_to(&mut self, block: Block) {
        self.now = block;
        self.order.push(block);
    }

    pub fn here(&self) -> Block {
        self.now
    }

    /// Goes on in a block that was begun before.
    pub fn back(&mut self, block: Block) {
        self.now = block;
    }

    pub fn params(&self, block: Block) -> Vec<Val> {
        self.blocks[block as usize].params.clone()
    }

    /// Whether some jump goes there.
    pub fn reached(&self, block: Block) -> bool {
        !self.blocks[block as usize].preds.is_empty()
    }

    pub fn param(&mut self, block: Block, kind: Kind) -> Val {
        let v = self.val(kind, Known::Nothing);
        self.blocks[block as usize].params.push(v);
        v
    }

    pub fn end(&mut self, end: End) {
        let from = self.now;
        end.ways(&mut |to| self.blocks[to.block as usize].preds.push(from));
        self.blocks[from as usize].end = Some(end);
        self.now = NOWHERE;
    }

    pub fn jump(&mut self, block: Block, args: Vec<Val>) {
        self.end(End::Jump(To { block, args }));
    }

    pub fn branch(&mut self, when: Val, yes: Block, no: Block) {
        self.end(End::Branch(when, To { block: yes, args: vec![] }, To { block: no, args: vec![] }));
    }

    // Instructions

    fn val(&mut self, kind: Kind, known: Known) -> Val {
        self.kinds.push(kind);
        self.known.push(known);
        self.kinds.len() as Val - 1
    }

    pub fn many(&mut self, op: Op, kinds: &[Kind]) -> Vec<Val> {
        let out: Vec<Val> = kinds.iter().map(|k| self.val(*k, Known::Nothing)).collect();
        self.blocks[self.now as usize].insts.push(Inst { op, out: out.clone() });
        out
    }

    pub fn one(&mut self, op: Op, kind: Kind) -> Val {
        let known = if matches!(op, Op::Null | Op::Static(_)) { Known::Free } else { Known::Nothing };
        let v = self.val(kind, known);
        self.blocks[self.now as usize].insts.push(Inst { op, out: vec![v] });
        v
    }

    pub fn none(&mut self, op: Op) {
        self.blocks[self.now as usize].insts.push(Inst { op, out: vec![] });
    }

    pub fn int(&mut self, n: i64) -> Val {
        self.one(Op::Int(n), Kind::Int)
    }

    pub fn bool(&mut self, yes: bool) -> Val {
        self.one(Op::Bool(yes), Kind::Bool)
    }

    /// 0, 0.0, false or null
    pub fn zero(&mut self, kind: Kind) -> Val {
        self.one(zero(kind), kind)
    }

    pub fn cmp(&mut self, cmp: Cmp, a: Val, b: Val) -> Val {
        self.one(Op::Cmp(cmp, a, b), Kind::Bool)
    }

    pub fn load(&mut self, mem: Mem, from: Val, at: u32) -> Val {
        self.one(Op::Load(mem, from, at as i32), mem.kind())
    }

    pub fn store(&mut self, mem: Mem, to: Val, at: u32, v: Val) {
        self.none(Op::Store(mem, to, at as i32, v));
    }

    pub fn kind(&self, v: Val) -> Kind {
        self.kinds[v as usize]
    }

    /// Whether it is a reference that somebody has to give back.
    pub fn counts(&self, v: Val) -> bool {
        self.kinds[v as usize] == Kind::Ptr && self.known[v as usize] == Known::Nothing
    }

    // Variables

    pub fn var(&mut self, kind: Kind) -> Var {
        self.vars.push(kind);
        self.vars.len() as Var - 1
    }

    pub fn var_kind(&self, var: Var) -> Kind {
        self.vars[var as usize]
    }

    pub fn set(&mut self, var: Var, v: Val) {
        self.defs.insert((var, self.now), v);
    }

    pub fn get(&mut self, var: Var) -> Val {
        self.read(var, self.now)
    }

    /// The value of a variable at the end of a block. Where several ways meet it is a parameter, which gets a value from each of them.
    fn read(&mut self, var: Var, block: Block) -> Val {
        let mut open = vec![];
        let v = self.find(var, block, &mut open);
        while let Some(block) = open.pop() {
            self.fill(var, block, &mut open);
        }
        v
    }

    /// Gives the last parameter of a block, which stands for this variable, its value on each way.
    fn fill(&mut self, var: Var, block: Block, open: &mut Vec<Block>) {
        for pred in self.blocks[block as usize].preds.clone() {
            let v = self.find(var, pred, open);
            if let Some(end) = &mut self.blocks[pred as usize].end {
                ways(end, &mut |to| {
                    if to.block == block {
                        to.args.push(v);
                    }
                });
            }
        }
    }

    fn find(&mut self, var: Var, block: Block, open: &mut Vec<Block>) -> Val {
        let (mut at, mut far) = (block, 0);
        let v = loop {
            if let Some(v) = self.defs.get(&(var, at)) {
                break *v;
            }
            far += 1;
            let draft = &self.blocks[at as usize];
            if let Some(like) = draft.like {
                at = like;
                continue;
            }
            if !draft.sealed || draft.preds.len() > 1 {
                let sealed = draft.sealed;
                let v = self.param(at, self.vars[var as usize]);
                if sealed {
                    open.push(at);
                } else {
                    self.blocks[at as usize].waiting.push((var, v));
                }
                self.defs.insert((var, at), v);
                break v;
            }
            match draft.preds.first() {
                Some(pred) => at = *pred,
                None => {
                    // It never got a value on this way, so nobody looks at this one.
                    let kind = self.vars[var as usize];
                    let v = self.val(kind, if kind == Kind::Ptr { Known::Free } else { Known::Nothing });
                    self.first.push(Inst { op: zero(kind), out: vec![v] });
                    self.defs.insert((var, at), v);
                    break v;
                }
            }
        };
        // Remembered now and then, so that a long way is not gone again and again, and memory does not grow with every read.
        if far > 8 {
            self.defs.insert((var, block), v);
        }
        v
    }

    /// Every jump to it is known.
    pub fn seal(&mut self, block: Block) {
        let draft = &mut self.blocks[block as usize];
        draft.sealed = true;
        let waiting = std::mem::take(&mut draft.waiting);
        for (var, _) in waiting {
            let mut open = vec![];
            self.fill(var, block, &mut open);
            while let Some(block) = open.pop() {
                self.fill(var, block, &mut open);
            }
        }
    }

    // The end

    pub fn finish(mut self, name: String, params: Vec<Kind>, results: Vec<Kind>) -> Func {
        let first = std::mem::take(&mut self.first);
        self.blocks[0].insts.splice(0..0, first);
        self.same();
        self.unused();
        self.straight();
        self.numbered(name, params, results)
    }

    /// A parameter that gets the same value on every way is that value.
    fn same(&mut self) {
        let mut is: Vec<Val> = (0..self.kinds.len() as Val).collect();
        let end = |is: &[Val], mut v: Val| {
            while is[v as usize] != v {
                v = is[v as usize];
            }
            v
        };
        loop {
            let mut changed = false;
            for block in 1..self.blocks.len() {
                if self.blocks[block].params.is_empty() || self.blocks[block].end.is_none() {
                    continue;
                }
                // One value for each parameter as long as it is the only one
                let mut only: Vec<Option<Val>> = vec![None; self.blocks[block].params.len()];
                let mut several = vec![false; only.len()];
                for pred in &self.blocks[block].preds {
                    let Some(end_of) = &self.blocks[*pred as usize].end else { continue };
                    end_of.ways(&mut |to| {
                        if to.block as usize != block {
                            return;
                        }
                        for (i, arg) in to.args.iter().enumerate() {
                            let (arg, param) = (end(&is, *arg), self.blocks[block].params[i]);
                            if arg != param && only[i].is_some_and(|o| o != arg) {
                                several[i] = true;
                            } else if arg != param {
                                only[i] = Some(arg);
                            }
                        }
                    });
                }
                for i in (0..only.len()).rev() {
                    if let (Some(v), false) = (only[i], several[i]) {
                        let param = self.blocks[block].params.remove(i);
                        is[param as usize] = v;
                        changed = true;
                        self.drop_args(block, i);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for v in 0..is.len() as Val {
            is[v as usize] = end(&is, v);
        }
        for draft in &mut self.blocks {
            draft.insts.iter_mut().for_each(|inst| operands(&mut inst.op, &mut |v| *v = is[*v as usize]));
            // Only now it is known that some variables are always empty.
            let known = &self.known;
            draft.insts.retain(|inst| !matches!(inst.op, Op::Retain(v) | Op::Release(v) if known[v as usize] == Known::Free));
            if let Some(end) = &mut draft.end {
                end_operands(end, &mut |v| *v = is[*v as usize]);
            }
        }
    }

    /// Takes the value of the parameter `i` out of each jump to this block.
    fn drop_args(&mut self, block: usize, i: usize) {
        let mut preds = self.blocks[block].preds.clone();
        preds.sort_unstable();
        preds.dedup();
        for pred in preds {
            if let Some(end) = &mut self.blocks[pred as usize].end {
                ways(end, &mut |to| {
                    if to.block as usize == block {
                        to.args.remove(i);
                    }
                });
            }
        }
    }

    /// Takes away what has no effect and is never read.
    fn unused(&mut self) {
        #[derive(Clone, Copy)]
        enum From {
            Nothing,
            Inst(Block, usize),
            Param(Block, usize),
        }
        let mut from = vec![From::Nothing; self.kinds.len()];
        let mut used = vec![false; self.kinds.len()];
        let mut todo = vec![];
        for (b, draft) in self.blocks.iter().enumerate() {
            let Some(end) = &draft.end else { continue };
            draft.params.iter().enumerate().for_each(|(i, v)| from[*v as usize] = From::Param(b as Block, i));
            for (i, inst) in draft.insts.iter().enumerate() {
                inst.out.iter().for_each(|v| from[*v as usize] = From::Inst(b as Block, i));
                if !quiet(&inst.op) {
                    inst.op.uses(&mut |v| todo.push(v));
                }
            }
            match end {
                End::Branch(v, ..) | End::Switch(v, ..) => todo.push(*v),
                End::Ret(values) => todo.extend(values),
                End::Jump(_) | End::Trap => {}
            }
        }
        while let Some(v) = todo.pop() {
            if std::mem::replace(&mut used[v as usize], true) {
                continue;
            }
            match from[v as usize] {
                From::Nothing => {}
                From::Inst(b, i) => self.blocks[b as usize].insts[i].op.uses(&mut |v| todo.push(v)),
                From::Param(b, i) => {
                    for pred in &self.blocks[b as usize].preds {
                        if let Some(end) = &self.blocks[*pred as usize].end {
                            end.ways(&mut |to| {
                                if to.block == b {
                                    todo.push(to.args[i]);
                                }
                            });
                        }
                    }
                }
            }
        }
        for b in 0..self.blocks.len() {
            self.blocks[b].insts.retain(|inst| !quiet(&inst.op) || inst.out.iter().any(|v| used[*v as usize]));
            // Those of the first block are the parameters of the function.
            for i in (0..self.blocks[b].params.len()).rev() {
                if b > 0 && !used[self.blocks[b].params[i] as usize] {
                    self.blocks[b].params.remove(i);
                    self.drop_args(b, i);
                }
            }
        }
    }

    /// Joins a block with the only one that follows it, when nobody else goes there. From here on `preds` only says how many there are.
    fn straight(&mut self) {
        for b in 0..self.blocks.len() {
            while let Some(End::Jump(to)) = &self.blocks[b].end {
                let next = to.block as usize;
                if next == b || next == 0 || self.blocks[next].preds.len() != 1 || !self.blocks[next].params.is_empty() {
                    break;
                }
                let next = std::mem::take(&mut self.blocks[next]);
                self.blocks[b].insts.extend(next.insts);
                self.blocks[b].end = next.end;
            }
        }
    }

    /// The blocks that are reached, in the order in which they were written, and the values as they appear.
    fn numbered(mut self, name: String, params: Vec<Kind>, results: Vec<Kind>) -> Func {
        let mut seen = vec![false; self.blocks.len()];
        let mut todo = vec![0];
        while let Some(b) = todo.pop() {
            if !std::mem::replace(&mut seen[b as usize], true) {
                if let Some(end) = &self.blocks[b as usize].end {
                    end.ways(&mut |to| todo.push(to.block));
                }
            }
        }
        let order: Vec<Block> = self.order.iter().copied().filter(|b| seen[*b as usize]).collect();
        let mut place = vec![0; self.blocks.len()];
        order.iter().enumerate().for_each(|(i, b)| place[*b as usize] = i as Block);
        let mut number = vec![Val::MAX; self.kinds.len()];
        let mut kinds = vec![];
        for b in &order {
            let draft = &self.blocks[*b as usize];
            for v in draft.params.iter().chain(draft.insts.iter().flat_map(|inst| &inst.out)) {
                number[*v as usize] = kinds.len() as Val;
                kinds.push(self.kinds[*v as usize]);
            }
        }
        let mut blocks = vec![];
        for b in &order {
            let mut draft = std::mem::take(&mut self.blocks[*b as usize]);
            for inst in &mut draft.insts {
                operands(&mut inst.op, &mut |v| *v = number[*v as usize]);
                inst.out.iter_mut().for_each(|v| *v = number[*v as usize]);
            }
            let mut end = draft.end.unwrap_or(End::Trap);
            end_operands(&mut end, &mut |v| *v = number[*v as usize]);
            ways(&mut end, &mut |to| to.block = place[to.block as usize]);
            let params = draft.params.iter().map(|v| number[*v as usize]).collect();
            blocks.push(Code { params, insts: draft.insts, end, cold: draft.cold });
        }
        Func { name, params, results, kinds, blocks }
    }
}

fn zero(kind: Kind) -> Op {
    match kind {
        Kind::Int => Op::Int(0),
        Kind::Bool => Op::Bool(false),
        Kind::Float => Op::Float(0),
        Kind::Ptr | Kind::Addr => Op::Null,
    }
}

/// It only makes its values.
fn quiet(op: &Op) -> bool {
    match op {
        Op::Store(..) | Op::Retain(_) | Op::Release(_) | Op::Step(_) | Op::StepBy(_) | Op::Enter | Op::Leave => false,
        Op::Call(..) | Op::CallPtr(..) | Op::Rt(..) => false,
        _ => true,
    }
}

fn ways(end: &mut End, f: &mut dyn FnMut(&mut To)) {
    match end {
        End::Jump(to) => f(to),
        End::Branch(_, a, b) => {
            f(a);
            f(b);
        }
        End::Switch(_, cases, other) => {
            cases.iter_mut().for_each(|(_, to)| f(to));
            f(other);
        }
        End::Ret(_) | End::Trap => {}
    }
}

fn operands(op: &mut Op, f: &mut dyn FnMut(&mut Val)) {
    match op {
        Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context => {}
        Op::Step(_) | Op::Enter | Op::Leave => {}
        Op::Bin(_, a, b) | Op::Over(_, a, b) | Op::Cmp(_, a, b) | Op::Float2(_, a, b) | Op::FloatCmp(_, a, b) | Op::Offset(a, b) => {
            f(a);
            f(b);
        }
        Op::One(_, a) | Op::Load(_, a, _) | Op::Retain(a) | Op::Release(a) | Op::StepBy(a) => f(a),
        Op::Store(_, p, _, a) => {
            f(p);
            f(a);
        }
        Op::Select(c, a, b) => {
            f(c);
            f(a);
            f(b);
        }
        Op::Item { base, index, .. } => {
            f(base);
            f(index);
        }
        Op::Call(_, args) | Op::Rt(_, args) => args.iter_mut().for_each(f),
        Op::CallPtr(p, args, _) => {
            f(p);
            args.iter_mut().for_each(f);
        }
    }
}

fn end_operands(end: &mut End, f: &mut dyn FnMut(&mut Val)) {
    match end {
        End::Branch(v, ..) | End::Switch(v, ..) => f(v),
        End::Ret(values) => values.iter_mut().for_each(&mut *f),
        End::Jump(_) | End::Trap => {}
    }
    ways(end, &mut |to| to.args.iter_mut().for_each(&mut *f));
}
