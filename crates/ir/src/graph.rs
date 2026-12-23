//! How the blocks of a function hang together: who comes before whom, and which block has always been passed when another one runs.
use crate::{targets, Block, Func};

/// The block has no parent here: it is the first one, or nothing leads to it.
pub const NOWHERE: Block = u32::MAX;

pub struct Graph {
    /// The blocks that can be reached, each one before those that it dominates
    pub order: Vec<Block>,
    /// The position of a block in `order`, `NOWHERE` when it cannot be reached
    pub at: Vec<u32>,
    /// Where a block is entered from, only from blocks that can be reached. A branch with both ways to one block counts twice.
    pub before: Vec<Vec<Block>>,
    /// The nearest block that every way from the start goes through
    pub parent: Vec<Block>,
}

pub fn graph(func: &Func) -> Graph {
    let count = func.blocks.len();
    let next: Vec<Vec<Block>> =
        func.blocks.iter().map(|b| targets(&b.end).iter().map(|t| t.block).filter(|b| (*b as usize) < count).collect()).collect();

    // Down first, and a block is written down when everything behind it is done. The other way round that is the order.
    let mut order = vec![];
    let mut seen = vec![false; count];
    let mut open: Vec<(Block, usize)> = vec![];
    if count > 0 {
        seen[0] = true;
        open.push((0, 0));
    }
    while let Some((block, i)) = open.pop() {
        match next[block as usize].get(i) {
            Some(to) => {
                open.push((block, i + 1));
                if !seen[*to as usize] {
                    seen[*to as usize] = true;
                    open.push((*to, 0));
                }
            }
            None => order.push(block),
        }
    }
    order.reverse();

    let mut at = vec![NOWHERE; count];
    order.iter().enumerate().for_each(|(i, b)| at[*b as usize] = i as u32);
    let mut before = vec![vec![]; count];
    for block in &order {
        next[*block as usize].iter().for_each(|to| before[*to as usize].push(*block));
    }

    // Cooper, Harvey and Kennedy, "A simple, fast dominance algorithm".
    let mut parent = vec![NOWHERE; count];
    if count > 0 {
        parent[0] = 0;
    }
    let mut changed = true;
    while changed {
        changed = false;
        for block in order.iter().skip(1) {
            let mut new = NOWHERE;
            for from in &before[*block as usize] {
                if parent[*from as usize] == NOWHERE {
                    continue;
                }
                new = if new == NOWHERE { *from } else { meet(&parent, &at, new, *from) };
            }
            if parent[*block as usize] != new {
                parent[*block as usize] = new;
                changed = true;
            }
        }
    }
    if count > 0 {
        parent[0] = NOWHERE;
    }
    Graph { order, at, before, parent }
}

fn meet(parent: &[Block], at: &[u32], mut a: Block, mut b: Block) -> Block {
    while a != b {
        while at[a as usize] > at[b as usize] {
            a = parent[a as usize];
        }
        while at[b as usize] > at[a as usize] {
            b = parent[b as usize];
        }
    }
    a
}

impl Graph {
    pub fn reached(&self, block: Block) -> bool {
        self.at[block as usize] != NOWHERE
    }

    /// Whether every way to `b` goes through `a`. A block dominates itself.
    pub fn dominates(&self, a: Block, b: Block) -> bool {
        let mut b = b;
        while b != NOWHERE && self.at[b as usize] > self.at[a as usize] {
            b = self.parent[b as usize];
        }
        a == b
    }
}
