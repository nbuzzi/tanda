//! What selection wants to know about a function before it begins: who uses a value, what is not needed, and what can become a part of
//! the instruction that uses it.
use tanda_ir::graph::{graph, Graph};
use tanda_ir::*;

/// Where a value is used: at an instruction, or at the end of a block, as its condition or in another way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    Inst(u32),
    Condition,
    End,
}

/// How a value gets to those who use it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// In a register, made where it stands
    Plain,
    /// Nobody needs it.
    Dead,
    /// A constant or an address that is always the same: made again at each use
    Again,
    /// An address that becomes a part of each `load` and `store` that uses it
    Part,
    /// A comparison, or `and` and `or` of some, made at the branch or `select` of the same block that uses it
    Late,
    /// Read from memory by the only instruction that uses it
    Folded,
    /// The second result of an instruction right before the branch that uses it: only in the flags
    Flags,
}

pub struct Facts {
    pub graph: Graph,
    /// Loops around each block
    pub depth: Vec<u32>,
    pub kinds: Vec<Kind>,
    pub users: Vec<Vec<(Block, At)>>,
    /// Block and position of the instruction, `u32::MAX` for a parameter
    pub made: Vec<(Block, u32)>,
}

/// Loops around each block. Only loops with one entrance count.
pub fn depths(graph: &Graph) -> Vec<u32> {
    let mut depth = vec![0; graph.at.len()];
    let mut inside = vec![u32::MAX; graph.at.len()];
    for head in &graph.order {
        let mut open: Vec<Block> = graph.before[*head as usize].iter().copied().filter(|b| graph.dominates(*head, *b)).collect();
        if open.is_empty() {
            continue;
        }
        inside[*head as usize] = *head;
        depth[*head as usize] += 1;
        while let Some(b) = open.pop() {
            if inside[b as usize] != *head {
                inside[b as usize] = *head;
                depth[b as usize] += 1;
                open.extend(&graph.before[b as usize]);
            }
        }
    }
    depth
}

/// An instruction that can change memory that a `load` reads
pub fn writes(module: &Module, op: &Op) -> bool {
    match op {
        Op::CallRuntime(f, _) => !module.runtime[*f as usize].pure,
        Op::Store { .. } | Op::Call(..) | Op::CallIndirect(..) | Op::Retain { .. } | Op::Release { .. } => true,
        _ => false,
    }
}

fn who_uses(func: &Func, graph: &Graph, module: &Module) -> (Vec<Vec<(Block, At)>>, Vec<Kind>) {
    let mut users = vec![vec![]; func.values.len()];
    let mut kinds = vec![Kind::Plain; func.values.len()];
    // From the end, so that what only a dead instruction uses is dead as well.
    for b in graph.order.iter().rev() {
        let block = &func.blocks[*b as usize];
        let mut see = |v: Val, at: At| users[v as usize].push((*b, at));
        match &block.end {
            End::Branch { cond, .. } => see(*cond, At::Condition),
            End::Switch { value, .. } => see(*value, At::End),
            End::Return(values) => values.iter().for_each(|v| see(*v, At::End)),
            _ => {}
        }
        targets(&block.end).iter().flat_map(|t| &t.args).for_each(|v| see(*v, At::End));
        for (i, inst) in block.insts.iter().enumerate().rev() {
            if module.pure(&inst.op) && inst.results().all(|v| users[v as usize].is_empty()) {
                inst.results().for_each(|v| kinds[v as usize] = Kind::Dead);
                continue;
            }
            uses(&inst.op, |v| users[v as usize].push((*b, At::Inst(i as u32))));
        }
    }
    (users, kinds)
}

/// Where each value is made: `Facts::made`
fn made(func: &Func) -> Vec<(Block, u32)> {
    let mut made = vec![(0, u32::MAX); func.values.len()];
    for (b, block) in func.blocks.iter().enumerate() {
        block.params.iter().for_each(|v| made[*v as usize] = (b as Block, u32::MAX));
        for (i, inst) in block.insts.iter().enumerate() {
            inst.results().for_each(|v| made[v as usize] = (b as Block, i as u32));
        }
    }
    made
}

/// Whether `d = x + y` had better be made in the register of x than in that of y, when nobody needs either of them afterwards: when d becomes
/// x around a loop, and else when x was made later, because the older one is more often on the stack.
pub fn better(func: &Func, graph: &Graph, made: &[(Block, u32)], d: Val, x: Val, y: Val) -> bool {
    let becomes = |v: Val| {
        let (block, at) = made[v as usize];
        let i = func.blocks[block as usize].params.iter().position(|p| *p == v);
        at == u32::MAX
            && graph.before[block as usize].iter().any(|from| {
                let ways = targets(&func.blocks[*from as usize].end);
                ways.iter().any(|t| t.block == block && i.is_some_and(|i| t.args.get(i) == Some(&d)))
            })
    };
    let rank = |v: Val| {
        let (block, at) = made[v as usize];
        (becomes(v), graph.at[block as usize], at.wrapping_add(1))
    };
    rank(x) > rank(y)
}

/// When `d = a + b` does not fit, the block for that often wants `a` again, for the words of the error. Then `a` would have to be kept in a
/// second register in the good case, for nothing. But the sum is there, cut off to 64 bits, so `a` is `d - b`: it is calculated again.
pub fn recover(func: &mut Func, module: &Module) {
    let graph = graph(func);
    let (users, _) = who_uses(func, &graph, module);
    let made = made(func);
    for b in graph.order.clone() {
        let block = &func.blocks[b as usize];
        let End::Branch { cond, yes, .. } = &block.end else { continue };
        let (cond, bad) = (*cond, yes.block);
        let Some(inst) = block.insts.iter().rev().find(|i| i.results().contains(&cond)) else { continue };
        let Op::Checked(op @ (Checked::Add | Checked::Sub), a, c) = inst.op else { continue };
        if inst.out + 1 != cond || users[cond as usize].len() != 1 || a == c {
            continue;
        }
        if !func.blocks[bad as usize].cold || graph.before[bad as usize].len() != 1 {
            continue;
        }
        let d = inst.out;
        let (first, second) = if op == Checked::Add && better(func, &graph, &made, d, c, a) { (c, a) } else { (a, c) };
        for (lost, other) in [(first, second), (second, first)] {
            if lost as usize >= users.len() {
                continue;
            }
            let after = |x: Block| x != b && graph.dominates(b, x);
            let there = |x: Block| graph.dominates(bad, x);
            // Used in the bad case, and not afterwards in the good one.
            let all = &users[lost as usize];
            if !all.iter().any(|(x, _)| there(*x)) || all.iter().any(|(x, _)| after(*x) && !there(*x)) {
                continue;
            }
            // Around a loop it is used again.
            if all.iter().any(|(x, at)| *x == b && *at == At::End) {
                continue;
            }
            let again = match (op, lost == a) {
                (Checked::Add, _) => Op::Bin(Bin::Sub, d, other),
                (_, true) => Op::Bin(Bin::Add, d, other),
                (_, false) => Op::Bin(Bin::Sub, other, d),
            };
            let new = func.value(Type::I64);
            for x in graph.order.iter().filter(|x| there(**x)) {
                let block = &mut func.blocks[*x as usize];
                let swap = |v: &mut Val| {
                    if *v == lost {
                        *v = new;
                    }
                };
                block.insts.iter_mut().for_each(|i| uses_mut(&mut i.op, swap));
                end_uses_mut(&mut block.end, swap);
            }
            func.blocks[bad as usize].insts.insert(0, Inst { op: again, out: new, outs: 1 });
            // The other one is needed to calculate this one.
            break;
        }
    }
}

pub fn facts(func: &Func, module: &Module) -> Facts {
    let graph = graph(func);
    let (users, kinds) = who_uses(func, &graph, module);
    let made = made(func);
    let depth = depths(&graph);
    let mut f = Facts { graph, depth, kinds, users, made };
    for b in f.graph.order.clone() {
        parts(func, b, &mut f);
        late(func, module, b, &mut f);
    }
    for b in f.graph.order.clone() {
        fold(func, module, b, &mut f);
        flags(func, b, &mut f);
    }
    f
}

fn parts(func: &Func, b: Block, f: &mut Facts) {
    for inst in &func.blocks[b as usize].insts {
        if inst.outs == 0 || f.kinds[inst.out as usize] == Kind::Dead {
            continue;
        }
        match &inst.op {
            Op::Int(_) | Op::Float(_) | Op::Bool(_) | Op::Null | Op::Data(..) | Op::Code(_) | Op::Slot(_) => {
                f.kinds[inst.out as usize] = Kind::Again;
            }
            Op::Address { .. } => {
                let only = f.users[inst.out as usize].iter().all(|(x, at)| {
                    let At::Inst(i) = at else { return false };
                    match &func.blocks[*x as usize].insts[*i as usize].op {
                        Op::Load { .. } => true,
                        Op::Store { value, .. } => *value != inst.out,
                        _ => false,
                    }
                });
                if only {
                    f.kinds[inst.out as usize] = Kind::Part;
                }
            }
            _ => {}
        }
    }
}

/// Whether something between position `i` and the end of the block can write to memory
fn quiet(func: &Func, module: &Module, b: Block, from: u32, to: Option<u32>) -> bool {
    let insts = &func.blocks[b as usize].insts;
    let to = to.map_or(insts.len(), |i| i as usize);
    !insts[from as usize + 1..to].iter().any(|i| writes(module, &i.op))
}

fn late(func: &Func, module: &Module, b: Block, f: &mut Facts) {
    // From the end: `and` is late before the comparisons in it are.
    for (i, inst) in func.blocks[b as usize].insts.iter().enumerate().rev() {
        if inst.outs == 0 || f.kinds[inst.out as usize] != Kind::Plain {
            continue;
        }
        let users = &f.users[inst.out as usize];
        let at_branch = |(x, at): &(Block, At)| {
            *x == b
                && match at {
                    At::Condition => true,
                    At::Inst(j) => {
                        let user = &func.blocks[b as usize].insts[*j as usize];
                        matches!(user.op, Op::Logic(..)) && f.kinds[user.out as usize] == Kind::Late
                    }
                    At::End => false,
                }
        };
        let ok = match &inst.op {
            Op::Compare(..) | Op::FloatCompare(..) => users.iter().all(|user| {
                let select = |j: u32| match func.blocks[b as usize].insts[j as usize].op {
                    Op::Select(_, c, x, y) => c == inst.out && x != inst.out && y != inst.out,
                    _ => false,
                };
                at_branch(user) || matches!(user, (x, At::Inst(j)) if *x == b && select(*j))
            }),
            Op::Unique(_) => users.len() == 1 && at_branch(&users[0]) && quiet(func, module, b, i as u32, None),
            Op::Logic(Logic::And | Logic::Or, x, y) => {
                // Worth it when one side is a comparison and not a Bool that exists already.
                let compares = |v: &Val| {
                    let (x, i) = f.made[*v as usize];
                    let op = func.blocks[x as usize].insts.get(i as usize).map(|i| &i.op);
                    x == b
                        && f.users[*v as usize].len() == 1
                        && matches!(op, Some(Op::Compare(..) | Op::FloatCompare(..) | Op::Unique(_) | Op::Logic(..)))
                };
                x != y && users.len() == 1 && at_branch(&users[0]) && (compares(x) || compares(y))
            }
            _ => false,
        };
        if ok {
            f.kinds[inst.out as usize] = Kind::Late;
        }
    }
}

fn fold(func: &Func, module: &Module, b: Block, f: &mut Facts) {
    let insts = &func.blocks[b as usize].insts;
    for (j, inst) in insts.iter().enumerate() {
        if inst.outs == 0 || f.kinds[inst.out as usize] == Kind::Dead {
            continue;
        }
        let late = f.kinds[inst.out as usize] == Kind::Late;
        // Which operand can be in memory, the better one first. The other one has to be in a register.
        let (first, second) = match &inst.op {
            Op::Bin(Bin::Add | Bin::And | Bin::Or | Bin::Xor | Bin::Mul, a, c) | Op::Checked(Checked::Add | Checked::Mul, a, c) => {
                (Some(*c), Some(*a))
            }
            Op::Bin(Bin::Sub, _, c) | Op::Checked(Checked::Sub, _, c) | Op::FloatBin(_, _, c) => (Some(*c), None),
            Op::Compare(_, a, c) => (Some(*c), Some(*a)),
            Op::FloatCompare(Cmp::Lt | Cmp::Le, a, _) => (Some(*a), None),
            Op::FloatCompare(_, _, c) => (Some(*c), None),
            Op::FloatUn(FloatUn::Sqrt, a) | Op::Convert(Convert::IntToFloat, a) | Op::FloatToInt(a) => (Some(*a), None),
            _ => continue,
        };
        // A comparison that happens at the branch reads there. In a `select` it is not worth the thought.
        let branch = |at: &At| match at {
            At::Condition => true,
            At::Inst(i) => matches!(insts[*i as usize].op, Op::Logic(..)),
            At::End => false,
        };
        if late && !f.users[inst.out as usize].iter().all(|(_, at)| branch(at)) {
            continue;
        }
        let number = |v: Val| f.kinds[v as usize] == Kind::Again;
        let compare = matches!(inst.op, Op::Compare(..));
        for v in [first, second].into_iter().flatten() {
            let (x, i) = f.made[v as usize];
            if x != b || i == u32::MAX || f.users[v as usize].len() != 1 || f.kinds[v as usize] != Kind::Plain {
                continue;
            }
            // Together with a constant the other operand has to be the register.
            if !compare && second.is_some() && [first, second].into_iter().flatten().any(|o| o != v && number(o)) {
                continue;
            }
            if matches!(insts[i as usize].op, Op::Load { mem: Mem::I64 | Mem::F64 | Mem::Ptr, .. })
                && quiet(func, module, b, i, if late { None } else { Some(j as u32) })
            {
                f.kinds[v as usize] = Kind::Folded;
                break;
            }
        }
    }
}

/// The second result of the last instruction before the branch can stay in the flags.
fn flags(func: &Func, b: Block, f: &mut Facts) {
    let block = &func.blocks[b as usize];
    let End::Branch { cond, .. } = &block.end else { return };
    let (x, i) = f.made[*cond as usize];
    if x != b || i == u32::MAX || f.users[*cond as usize].len() != 1 {
        return;
    }
    let inst = &block.insts[i as usize];
    let can = match &inst.op {
        // The results of these have places of their own, and moving them there does not change the flags.
        Op::Checked(..) | Op::FloatToInt(_) | Op::Step(_) | Op::Enter => true,
        Op::Call(..) | Op::CallIndirect(..) | Op::CallRuntime(..) => inst.out + inst.outs - 1 == *cond,
        _ => false,
    };
    let silent = |inst: &Inst| {
        matches!(inst.op, Op::Leave)
            || inst.outs > 0 && inst.results().all(|v| matches!(f.kinds[v as usize], Kind::Dead | Kind::Again | Kind::Late))
    };
    if can && block.insts[i as usize + 1..].iter().all(silent) {
        f.kinds[*cond as usize] = Kind::Flags;
    }
}

impl Facts {
    /// Whether nobody needs the value after the instruction at this place that uses it. No means: perhaps somebody does.
    pub fn dies(&self, v: Val, b: Block) -> bool {
        self.users[v as usize].len() == 1 && self.depth[self.made[v as usize].0 as usize] >= self.depth[b as usize]
    }
}
