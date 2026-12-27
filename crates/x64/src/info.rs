//! What is known about a function before registers are given out: the order of its blocks, how often each runs, which instructions
//! nobody needs, and which values never need a place of their own because the instruction that uses them makes them on the way.
use crate::enc::{Reg, R15, RAX, RCX, RDX};
use tanda_ir::{Block, Cmp, End, FloatOp, Func, IntOp, One, Op, Val};

/// Where a value is while the code runs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loc {
    Reg(Reg),
    Xmm(Reg),
    /// 8 bytes at a register and so many bytes: the frame at rsp, or the context at r15
    At(Reg, i32),
}

/// What a value can be made of
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Src {
    Loc(Loc),
    Int(i64),
    /// Its bits
    Float(u64),
    Static(u32),
    Func(u32),
}

/// How a value gets to those that use it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Nobody uses it.
    Dead,
    /// It has a register or a place in the frame.
    Place,
    /// Made again at each use
    Const(Src),
    /// Made where the only one asks who uses it: a comparison for a branch or `select`, or a rest that is compared with 0
    Cond,
    /// An address that is a part of each `load` and `store` that uses it
    Addr,
    /// The flags of the last instruction before the branch
    Flags,
}

/// Instead of the position of an instruction: the value is a parameter of the block.
pub const PARAM: u32 = u32::MAX;

pub struct Info {
    /// The blocks that can be reached, as they stand in the code: rare ones at the end
    pub order: Vec<Block>,
    /// For each block: runs often
    pub hot: Vec<bool>,
    /// For each block, how often it runs, as a guess
    pub weight: Vec<u64>,
    pub preds: Vec<Vec<Block>>,
    pub how: Vec<How>,
    /// The block and the instruction that make a value
    pub def: Vec<(Block, u32)>,
    /// For each instruction of each block: nobody needs it.
    pub skip: Vec<Vec<bool>>,
    /// How many `enter` are open where each block begins. That never depends on the way that led there.
    pub open: Vec<i32>,
}

/// What a block that runs once counts, one that runs rarely, and ten times that for each loop around
pub const ONCE: u64 = 100;
pub const RARELY: u64 = 1;

pub fn look(func: &Func) -> Info {
    let blocks = func.blocks.len();
    let mut preds: Vec<Vec<Block>> = vec![Vec::new(); blocks];
    let hot = reach(func, true, &mut preds);
    for p in &mut preds {
        p.clear();
    }
    let reached = reach(func, false, &mut preds);
    let loops = loops(func, &hot, &preds);
    let mut depth = vec![0u32; blocks];
    for (_, body) in &loops {
        for b in body {
            depth[*b as usize] += 1;
        }
    }
    let weight = (0..blocks).map(|b| if hot[b] { ONCE * 10u64.pow(depth[b].min(8)) } else { RARELY }).collect();
    let mut order: Vec<Block> = (0..blocks as u32).filter(|b| hot[*b as usize]).collect();
    turn(func, &loops, &mut order);
    order.extend((0..blocks as u32).filter(|b| reached[*b as usize] && !hot[*b as usize]));

    let mut info = Info {
        order,
        hot,
        weight,
        preds,
        how: vec![How::Dead; func.kinds.len()],
        def: vec![(0, 0); func.kinds.len()],
        skip: Vec::new(),
        open: open(func),
    };
    decide(func, &mut info);
    info
}

fn open(func: &Func) -> Vec<i32> {
    let mut open = vec![None; func.blocks.len()];
    open[0] = Some(0);
    let mut todo: Vec<Block> = vec![0];
    while let Some(b) = todo.pop() {
        let insts = &func.blocks[b as usize].insts;
        let more: i32 = insts.iter().map(|inst| i32::from(inst.op == Op::Enter) - i32::from(inst.op == Op::Leave)).sum();
        let now = open[b as usize].map(|n| n + more);
        func.blocks[b as usize].end.ways(&mut |to| {
            if open[to.block as usize].is_none() {
                open[to.block as usize] = now;
                todo.push(to.block);
            }
        });
    }
    open.into_iter().map(|n| n.unwrap_or(0)).collect()
}

/// Which blocks can be reached, without going through those that run rarely when `hot`. Writes down who jumps to whom.
fn reach(func: &Func, hot: bool, preds: &mut [Vec<Block>]) -> Vec<bool> {
    let mut seen = vec![false; func.blocks.len()];
    seen[0] = true;
    let mut todo = vec![0u32];
    while let Some(b) = todo.pop() {
        func.blocks[b as usize].end.ways(&mut |to| {
            let t = to.block as usize;
            if hot && func.blocks[t].cold {
                return;
            }
            if preds[t].last() != Some(&b) {
                preds[t].push(b);
            }
            if !seen[t] {
                seen[t] = true;
                todo.push(to.block);
            }
        });
    }
    seen
}

/// The first block of each loop and all its blocks, inner loops first. A loop is whatever leads back to a block that is still open when
/// going down from the entry. For loops with two entries this is only a guess, and nothing but the order and the weights depend on it.
fn loops(func: &Func, hot: &[bool], preds: &[Vec<Block>]) -> Vec<(Block, Vec<Block>)> {
    let blocks = func.blocks.len();
    // 0 not seen, 1 open, 2 done
    let mut state = vec![0u8; blocks];
    let ways: Vec<Vec<Block>> = func
        .blocks
        .iter()
        .map(|b| {
            let mut to = Vec::new();
            b.end.ways(&mut |t| to.push(t.block));
            to
        })
        .collect();
    let mut stack = vec![(0u32, 0usize)];
    state[0] = 1;
    let mut found: Vec<(Block, Vec<Block>)> = Vec::new();
    while let Some((b, next)) = stack.pop() {
        let Some(&to) = ways[b as usize].get(next) else {
            state[b as usize] = 2;
            continue;
        };
        stack.push((b, next + 1));
        let t = to as usize;
        if !hot[t] {
            continue;
        }
        if state[t] == 1 {
            match found.iter_mut().find(|(head, _)| *head == to) {
                Some((_, from)) => from.push(b),
                None => found.push((to, vec![b])),
            }
        } else if state[t] == 0 {
            state[t] = 1;
            stack.push((to, 0));
        }
    }
    let mut stamp = vec![u32::MAX; blocks];
    let mut loops = Vec::new();
    for (i, (head, from)) in found.into_iter().enumerate() {
        let mut body = vec![head];
        stamp[head as usize] = i as u32;
        let mut todo = from;
        while let Some(b) = todo.pop() {
            if stamp[b as usize] != i as u32 {
                stamp[b as usize] = i as u32;
                body.push(b);
                todo.extend(preds[b as usize].iter().filter(|p| hot[**p as usize]));
            }
        }
        loops.push((head, body));
    }
    loops.sort_by_key(|(_, body)| body.len());
    loops
}

/// Puts the blocks of each loop together, and its first block, which asks whether to go on, behind its last one, which only jumps back to
/// it. This saves a jump in each turn.
fn turn(func: &Func, loops: &[(Block, Vec<Block>)], order: &mut [Block]) {
    let mut at = vec![0; func.blocks.len()];
    let place = |order: &[Block], from: usize, at: &mut [usize]| {
        for (i, b) in order.iter().enumerate() {
            at[*b as usize] = from + i;
        }
    };
    place(order, 0, &mut at);
    let mut inside = vec![false; func.blocks.len()];
    for (head, body) in loops {
        let first = at[*head as usize];
        let last = body.iter().map(|b| at[*b as usize]).max().unwrap();
        if *head == 0 || body.iter().any(|b| at[*b as usize] < first) {
            continue;
        }
        for b in body {
            inside[*b as usize] = true;
        }
        // Those that leave the loop stand after it.
        let part = &mut order[first..=last];
        part.sort_by_key(|b| !inside[*b as usize]);
        for b in body {
            inside[*b as usize] = false;
        }
        let turns = &mut part[..body.len()];
        let back = matches!(&func.blocks[turns[turns.len() - 1] as usize].end, End::Jump(to) if to.block == *head);
        if let End::Branch(_, a, b) = &func.blocks[*head as usize].end {
            // When somebody falls into the loop, that costs one jump for all turns together.
            if back && turns.len() > 1 && body.contains(&a.block) != body.contains(&b.block) {
                turns.rotate_left(1);
            }
        }
        place(part, first, &mut at);
    }
}

/// Does nothing but make its results
fn is_pure(op: &Op) -> bool {
    !matches!(
        op,
        Op::Store(..)
            | Op::Retain(_)
            | Op::Release(_)
            | Op::Step(_)
            | Op::StepBy(_)
            | Op::Enter
            | Op::Leave
            | Op::Call(..)
            | Op::CallPtr(..)
            | Op::Rt(..)
    )
}

pub fn constant(op: &Op) -> Option<Src> {
    Some(match op {
        Op::Int(n) => Src::Int(*n),
        Op::Bool(b) => Src::Int(i64::from(*b)),
        Op::Float(bits) => Src::Float(*bits),
        Op::Null => Src::Int(0),
        Op::Static(s) => Src::Static(*s),
        Op::Func(f) => Src::Func(*f),
        Op::Context => Src::Loc(Loc::Reg(R15)),
        _ => return None,
    })
}

/// Fills in `how`, `def` and `skip`.
fn decide(func: &Func, info: &mut Info) {
    let values = func.kinds.len();
    let mut uses = vec![0u32; values];
    let mut count = |v: Val| uses[v as usize] += 1;
    for &b in &info.order {
        let code = &func.blocks[b as usize];
        for &p in &code.params {
            info.def[p as usize] = (b, PARAM);
        }
        for (i, inst) in code.insts.iter().enumerate() {
            for &v in &inst.out {
                info.def[v as usize] = (b, i as u32);
            }
            inst.op.uses(&mut count);
        }
        code.end.uses(&mut count);
    }
    info.skip = func.blocks.iter().map(|b| vec![false; b.insts.len()]).collect();

    // What nobody uses, and then what only that used
    let mut todo: Vec<Val> = info.order.iter().flat_map(|b| values_of(func, *b)).filter(|v| uses[*v as usize] == 0).collect();
    while let Some(v) = todo.pop() {
        let (b, i) = info.def[v as usize];
        let code = &func.blocks[b as usize];
        let mut less: Vec<Val> = Vec::new();
        if i == PARAM {
            let n = code.params.iter().position(|p| *p == v).unwrap();
            for &p in &info.preds[b as usize] {
                func.blocks[p as usize].end.ways(&mut |to| {
                    if to.block == b {
                        less.push(to.args[n]);
                    }
                });
            }
        } else {
            let inst = &code.insts[i as usize];
            let skip = &mut info.skip[b as usize][i as usize];
            if !*skip && is_pure(&inst.op) && inst.out.iter().all(|v| uses[*v as usize] == 0) {
                *skip = true;
                inst.op.uses(&mut |v| less.push(v));
            }
        }
        for v in less {
            uses[v as usize] -= 1;
            if uses[v as usize] == 0 {
                todo.push(v);
            }
        }
    }

    // How often a value is the address of a `load` or `store` in the block that makes it, with a distance that can be written
    let mut address = vec![0u32; values];
    for &b in &info.order {
        for (i, inst) in func.blocks[b as usize].insts.iter().enumerate() {
            if let Op::Load(_, p, n) | Op::Store(_, p, n, _) = &inst.op {
                let (at, made) = info.def[*p as usize];
                if !info.skip[b as usize][i] && at == b && made != PARAM {
                    let op = &func.blocks[b as usize].insts[made as usize].op;
                    if folded(func, info, op, *n).is_some() {
                        address[*p as usize] += 1;
                    }
                }
            }
        }
    }

    for &b in &info.order {
        let code = &func.blocks[b as usize];
        for &p in &code.params {
            info.how[p as usize] = if uses[p as usize] == 0 { How::Dead } else { How::Place };
        }
        // Backwards, so that what becomes of `not x` is known before `x`. `asked`: conditions of a branch or `select` of this block.
        let mut asked: Vec<Val> = Vec::new();
        // What is only compared with 0
        let mut zeros: Vec<Val> = Vec::new();
        let mut last = true;
        if let End::Branch(c, ..) = code.end {
            asked.push(c);
        }
        let branch = asked.first().copied();
        for (i, inst) in code.insts.iter().enumerate().rev() {
            if info.skip[b as usize][i] {
                continue;
            }
            for &v in &inst.out {
                let used = uses[v as usize];
                info.how[v as usize] = if let Some(src) = constant(&inst.op) {
                    How::Const(src)
                } else if used == 0 {
                    How::Dead
                } else {
                    let once = used == 1 && asked.contains(&v);
                    match &inst.op {
                        Op::Cmp(..) | Op::FloatCmp(..) if once => How::Cond,
                        Op::One(One::Not, a) if once => {
                            asked.push(*a);
                            How::Cond
                        }
                        Op::Bin(IntOp::Rem, _, by) if used == 1 && zeros.contains(&v) && bits(func, info, *by).is_some() => How::Cond,
                        Op::Item { .. } | Op::Offset(..) if address[v as usize] == used => How::Addr,
                        Op::Over(..) | Op::Step(_) | Op::StepBy(_) | Op::Enter
                            if used == 1 && branch == Some(v) && last && inst.out.last() == Some(&v) =>
                        {
                            How::Flags
                        }
                        _ => How::Place,
                    }
                };
            }
            match inst.op {
                Op::Select(c, ..) => asked.push(c),
                Op::Cmp(Cmp::Eq | Cmp::Ne, a, b) if whole(func, info, b) == Some(0) => zeros.push(a),
                _ => {}
            }
            // Instructions that write nothing here leave the flags alone.
            let silent = |v: &Val| matches!(info.how[*v as usize], How::Const(_) | How::Cond | How::Addr);
            last &= inst.op == Op::Leave || !inst.out.is_empty() && inst.out.iter().all(silent);
        }
    }
}

fn values_of(func: &Func, b: Block) -> impl Iterator<Item = Val> + '_ {
    let code = &func.blocks[b as usize];
    code.params.iter().chain(code.insts.iter().flat_map(|i| &i.out)).copied()
}

/// An address with parts
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    pub base: Val,
    /// A value, and by which power of 2
    pub index: Option<(Val, u8)>,
    pub disp: i32,
}

/// The parts of `op` and `n` more bytes, when one instruction can add them all
pub fn folded(func: &Func, info: &Info, op: &Op, n: i32) -> Option<Parts> {
    let (base, index, size, more) = match *op {
        Op::Item { base, index, size, more } => (base, index, size, more),
        Op::Offset(base, by) => (base, by, 1, 0),
        _ => return None,
    };
    if let Some(i) = whole(func, info, index) {
        let disp = i.checked_mul(i64::from(size))?.checked_add(i64::from(more) + i64::from(n))?;
        return Some(Parts { base, index: None, disp: i32::try_from(disp).ok()? });
    }
    let shift = [1, 2, 4, 8].iter().position(|s| *s == size)?;
    Some(Parts { base, index: Some((index, shift as u8)), disp: more.checked_add(n)? })
}

/// The number, when a value is one that is known
pub fn whole(func: &Func, info: &Info, v: Val) -> Option<i64> {
    let (b, i) = info.def[v as usize];
    if i == PARAM {
        return None;
    }
    match func.blocks[b as usize].insts[i as usize].op {
        Op::Int(n) => Some(n),
        _ => None,
    }
}

/// Which bits of a number are its rest, for a constant that is a power of 2: the rest is 0 when all of them are, below 0 too.
pub fn bits(func: &Func, info: &Info, by: Val) -> Option<u32> {
    let by = whole(func, info, by)?.unsigned_abs();
    (by.is_power_of_two() && by <= 1 << 31).then(|| (by - 1) as u32)
}

impl Info {
    /// Calls `f` with each value that has to be in its place when a value is asked for.
    pub fn needs(&self, func: &Func, v: Val, f: &mut dyn FnMut(Val)) {
        match self.how[v as usize] {
            How::Place => f(v),
            How::Const(_) | How::Flags | How::Dead => {}
            How::Cond | How::Addr => {
                let (b, i) = self.def[v as usize];
                let op = &func.blocks[b as usize].insts[i as usize].op;
                op.uses(&mut |v| self.needs(func, v, f));
            }
        }
    }

    /// The sides of a float operation, a constant at the right, where it can be read from memory. With two NaN the result is the first
    /// one, so all others stay in their order.
    pub fn sides(&self, op: FloatOp, a: Val, b: Val) -> (Val, Val) {
        let is_number = matches!(self.how[a as usize], How::Const(Src::Float(bits)) if !f64::from_bits(bits).is_nan());
        if is_number && matches!(op, FloatOp::Add | FloatOp::Mul) {
            (b, a)
        } else {
            (a, b)
        }
    }

    /// Writes nothing where it stands
    pub fn is_silent(&self, func: &Func, b: Block, i: usize) -> bool {
        let out = &func.blocks[b as usize].insts[i].out;
        self.skip[b as usize][i]
            || func.blocks[b as usize].insts[i].op == Op::Leave
            || !out.is_empty() && out.iter().all(|v| matches!(self.how[*v as usize], How::Const(_) | How::Cond | How::Addr))
    }

    /// The registers that an instruction needs for itself
    pub fn spoils(&self, func: &Func, op: &Op) -> &'static [Reg] {
        match op {
            Op::Bin(IntOp::Div | IntOp::Rem, _, b) => match whole(func, self, *b) {
                Some(n) if n.unsigned_abs().is_power_of_two() => &[],
                _ => &[RAX, RDX],
            },
            Op::Bin(IntOp::Shl | IntOp::Shr | IntOp::Sar, _, b) if whole(func, self, *b).is_none() => &[RCX],
            _ => &[],
        }
    }
}

/// Whether something has to be called, so that only rbx, rbp and r12 to r15 are still there after it. `Some(true)`: only rarely.
pub fn calls(op: &Op) -> Option<bool> {
    match op {
        Op::Call(..) | Op::CallPtr(..) | Op::Rt(..) => Some(false),
        Op::Release(_) => Some(true),
        _ => None,
    }
}
