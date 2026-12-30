//! Sums that a loop carries, such as `even += 1` in `for i in 0..n`, lose their check of overflow when the turns of the loop are few
//! enough for every value on the way to fit.
//!
//! - **Turns.** A parameter `i` of the first block of a loop begins with a known number, gets `i + 1` on every way back, and every way back
//!   goes through the side of a branch where `i < bound` holds. So there are at most `bound - i0` ways back, with the largest `Int` as
//!   `bound` when it is not known.
//! - **Sum.** Another parameter `s` begins with a known number, and gets on every way back `s` and something of known limits, through any
//!   number of `+`, `-` and places where branches meet. A sum that an inner loop carries on is not followed.
//! - **Proof.** After `k` ways back `s` is between `s0 + k * low` and `s0 + k * high`, where `low` and `high` are the least and most that
//!   one turn adds, and 0. Every `+` and `-` on the way is looked at with its own limits on top of that, with `k` one less where `i < bound`
//!   is known to hold. Only when all of them fit for the largest `k`, the sum is proven. The numbers are exact, in 128 bits, so it does not
//!   matter which of the checks are still there.
use crate::flow::Flow;
use crate::*;

/// A larger function stays as it is.
const MOST_BLOCKS: usize = 10_000;
/// So many values are looked at in one function at most.
const MOST_WORK: usize = 100_000;

/// The least and the most, both of them included
type Limits = (i128, i128);

const INT: Limits = (i64::MIN as i128, i64::MAX as i128);

fn join(a: Limits, b: Limits) -> Limits {
    (a.0.min(b.0), a.1.max(b.1))
}

pub(crate) fn proven(module: &mut Module) {
    module.funcs.iter_mut().for_each(one);
}

struct Loops<'f> {
    func: &'f Func,
    flow: Flow,
    /// Where each value is made: the block and its operation, which is `usize::MAX` for a parameter
    made: Vec<(usize, usize)>,
    /// What comes into each block: from which one, and with what
    ways: Vec<Vec<(usize, Vec<Val>)>>,
    /// A parameter that only ever gets one other value is that value.
    same: Vec<Val>,
    work: usize,
}

/// A `+` or `-` on the way of a sum: where it is, and what it has added to the sum of this turn when it is done
struct Node {
    block: usize,
    inst: usize,
    added: Limits,
}

impl Loops<'_> {
    fn new(func: &Func) -> Loops<'_> {
        let flow = Flow::new(func);
        let mut made = vec![(0, usize::MAX); func.kinds.len()];
        let mut ways = vec![vec![]; func.blocks.len()];
        for (b, block) in func.blocks.iter().enumerate() {
            block.params.iter().for_each(|v| made[*v as usize] = (b, usize::MAX));
            for (i, inst) in block.insts.iter().enumerate() {
                inst.out.iter().for_each(|v| made[*v as usize] = (b, i));
            }
            if flow.reached(b as Block) {
                block.end.ways(&mut |to| ways[to.block as usize].push((b, to.args.clone())));
            }
        }
        let same = (0..func.kinds.len() as Val).collect();
        let mut loops = Loops { func, flow, made, ways, same, work: 0 };
        loops.alike();
        loops
    }

    fn alike(&mut self) {
        for _ in 0..8 {
            let mut changed = false;
            for (b, block) in self.func.blocks.iter().enumerate().skip(1) {
                for (at, &param) in block.params.iter().enumerate() {
                    if self.same[param as usize] != param {
                        continue;
                    }
                    let mut others = self.ways[b].iter().map(|(_, args)| self.is(args[at])).filter(|v| *v != param);
                    if let Some(first) = others.next() {
                        if others.all(|v| v == first) {
                            self.same[param as usize] = first;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn is(&self, mut v: Val) -> Val {
        while self.same[v as usize] != v {
            v = self.same[v as usize];
        }
        v
    }

    fn op(&self, v: Val) -> Option<&Op> {
        let (b, i) = self.made[v as usize];
        self.func.blocks[b].insts.get(i).map(|inst| &inst.op)
    }

    fn number(&self, v: Val) -> Option<i64> {
        match self.op(self.is(v)) {
            Some(Op::Int(n)) => Some(*n),
            _ => None,
        }
    }

    /// The limits of a value, where the operation that makes it says them
    fn limits(&self, v: Val, deep: usize) -> Option<Limits> {
        if let Some(n) = self.number(v) {
            return Some((n as i128, n as i128));
        }
        if deep > 4 {
            return None;
        }
        match self.op(self.is(v))? {
            // The remainder is nearer to 0 than what it was divided by.
            Op::Bin(IntOp::Rem, _, by) => {
                let by = (self.number(*by)? as i128).abs();
                (by > 0).then_some((1 - by, by - 1))
            }
            // What has no bit above those of a number that is not negative is between 0 and it.
            Op::Bin(IntOp::And, a, b) => {
                let most = self.number(*a).filter(|n| *n >= 0).or_else(|| self.number(*b).filter(|n| *n >= 0))?;
                Some((0, most as i128))
            }
            Op::One(One::Word, _) => Some((0, 1)),
            Op::Select(_, a, b) => Some(join(self.limits(*a, deep + 1)?, self.limits(*b, deep + 1)?)),
            _ => None,
        }
    }

    /// What `v` has more than `sum`, the parameter of `head`, when it is made of it by `+` and `-` and by branches that meet. `known` has
    /// what was looked at already, with None while it is looked at, so that a way in a circle ends.
    fn added(
        &mut self,
        v: Val,
        sum: Val,
        head: usize,
        known: &mut std::collections::BTreeMap<Val, Option<Limits>>,
        nodes: &mut Vec<Node>,
        deep: usize,
    ) -> Option<Limits> {
        let v = self.is(v);
        if v == sum {
            return Some((0, 0));
        }
        if let Some(found) = known.get(&v) {
            return *found;
        }
        self.work += 1;
        if self.work > MOST_WORK || deep > 64 {
            return None;
        }
        known.insert(v, None);
        let (block, inst) = self.made[v as usize];
        // What is not made after the first block of the loop cannot be made of the sum.
        if block == head && inst == usize::MAX || !self.flow.dominates(head as Block, block as Block) {
            return None;
        }
        let func = self.func;
        let found = if inst == usize::MAX {
            let at = func.blocks[block].params.iter().position(|p| *p == v)?;
            let args: Vec<Val> = self.ways[block].iter().map(|(_, args)| args[at]).collect();
            let mut all: Option<Limits> = None;
            for arg in args {
                let one = self.added(arg, sum, head, known, nodes, deep + 1)?;
                all = Some(all.map_or(one, |all| join(all, one)));
            }
            all
        } else {
            let (less, a, b) = match func.blocks[block].insts[inst].op {
                Op::Bin(IntOp::Add, a, b) | Op::Over(OverOp::Add, a, b) => (false, a, b),
                Op::Bin(IntOp::Sub, a, b) | Op::Over(OverOp::Sub, a, b) => (true, a, b),
                _ => return None,
            };
            let (from, by) = match self.added(a, sum, head, known, nodes, deep + 1) {
                Some(from) => (from, self.limits(b, 0)?),
                None if !less => (self.added(b, sum, head, known, nodes, deep + 1)?, self.limits(a, 0)?),
                None => return None,
            };
            let added = if less { (from.0 - by.1, from.1 - by.0) } else { (from.0 + by.0, from.1 + by.1) };
            // Far out of what an Int holds, there is nothing to prove.
            if added.0 < INT.0 || added.1 > INT.1 {
                return None;
            }
            nodes.push(Node { block, inst, added });
            Some(added)
        };
        known.insert(v, found);
        found
    }

    /// The least and most that a parameter of `head` begins with, when every way into the loop brings a known number
    fn begins(&self, head: usize, at: usize) -> Option<Limits> {
        let mut all: Option<Limits> = None;
        for (from, args) in &self.ways[head] {
            if !self.flow.dominates(head as Block, *from as Block) {
                let n = self.number(args[at])? as i128;
                all = Some(all.map_or((n, n), |all| join(all, (n, n))));
            }
        }
        all
    }

    fn backs(&self, head: usize, at: usize) -> Vec<(usize, Val)> {
        let back = |(from, _): &&(usize, Vec<Val>)| self.flow.dominates(head as Block, *from as Block);
        self.ways[head].iter().filter(back).map(|(from, args)| (*from, args[at])).collect()
    }

    /// The most ways back that the loop of `head` can take, with the block that is only reached when its counter is below the bound
    fn turns(&self, head: usize) -> Option<(i128, usize)> {
        let mut best: Option<(i128, usize)> = None;
        for (at, &counter) in self.func.blocks[head].params.iter().enumerate() {
            let Some((first, _)) = self.begins(head, at) else { continue };
            let backs = self.backs(head, at);
            let one_more = |v: Val| match self.op(self.is(v)) {
                Some(Op::Bin(IntOp::Add, a, b) | Op::Over(OverOp::Add, a, b)) => self.is(*a) == counter && self.number(*b) == Some(1),
                _ => false,
            };
            if backs.is_empty() || !backs.iter().all(|(_, v)| one_more(*v)) {
                continue;
            }
            for block in &self.func.blocks {
                let End::Branch(c, yes, no) = &block.end else { continue };
                let Some(Op::Cmp(Cmp::Lt, a, bound)) = self.op(self.is(*c)) else { continue };
                let inside = yes.block as usize;
                let only = yes.block != no.block && self.ways[inside].len() == 1;
                // The counter goes up only there too, so that it cannot wrap.
                let below = |v: Val| self.flow.dominates(yes.block, self.made[self.is(v) as usize].0 as Block);
                let all_below = |(from, v): &(usize, Val)| self.flow.dominates(yes.block, *from as Block) && below(*v);
                if self.is(*a) != counter || !only || !backs.iter().all(all_below) {
                    continue;
                }
                let bound = self.number(*bound).map_or(INT.1, i128::from);
                let turns = (bound - first).max(0);
                if best.is_none_or(|(n, _)| turns < n) {
                    best = Some((turns, inside));
                }
            }
        }
        best
    }

    /// The `+` and `-` whose result is proven to fit: blocks and operations
    fn fitting(&mut self) -> Vec<(usize, usize)> {
        let func = self.func;
        let mut all = vec![];
        for head in 0..func.blocks.len() {
            let dominated = |(from, _): &(usize, Vec<Val>)| self.flow.dominates(head as Block, *from as Block);
            if !self.ways[head].iter().any(dominated) {
                continue;
            }
            let Some((turns, inside)) = self.turns(head) else { continue };
            for (at, &sum) in func.blocks[head].params.iter().enumerate() {
                if func.kinds[sum as usize] != Kind::Int {
                    continue;
                }
                let Some(begins) = self.begins(head, at) else { continue };
                let (mut known, mut nodes) = (Default::default(), vec![]);
                let turn = self
                    .backs(head, at)
                    .into_iter()
                    .try_fold((0, 0), |turn, (_, v)| self.added(v, sum, head, &mut known, &mut nodes, 0).map(|added| join(turn, added)));
                let Some(turn) = turn else { continue };
                let fits = nodes.iter().all(|node| {
                    let below = self.flow.dominates(inside as Block, node.block as Block);
                    let before = if below { (turns - 1).max(0) } else { turns };
                    let at_most = |a: i128, b: i128, c: i128| a.checked_add(before.checked_mul(b)?)?.checked_add(c);
                    at_most(begins.0, turn.0, node.added.0).is_some_and(|n| n >= INT.0)
                        && at_most(begins.1, turn.1, node.added.1).is_some_and(|n| n <= INT.1)
                });
                if fits {
                    all.extend(nodes.iter().map(|node| (node.block, node.inst)));
                }
            }
        }
        all
    }
}

fn one(func: &mut Func) {
    if func.blocks.len() > MOST_BLOCKS {
        return;
    }
    let mut all = Loops::new(func).fitting();
    // From the end of each block, so that the places before stay as they are
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.dedup();
    for (block, at) in all {
        let insts = &mut func.blocks[block].insts;
        let Op::Over(op, a, b) = insts[at].op else { continue };
        let op = if op == OverOp::Add { IntOp::Add } else { IntOp::Sub };
        let flag = insts[at].out.pop().expect("`Over` has two results");
        insts[at].op = Op::Bin(op, a, b);
        insts.insert(at + 1, Inst { op: Op::Bool(false), out: vec![flag] });
    }
}
