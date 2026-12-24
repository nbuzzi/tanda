//! Which blocks of code can be reached, in an order where each one comes after those that dominate it, and what dominates what.
use crate::{Block, Func};

/// Every block that is named must exist.
pub struct Flow {
    /// The blocks that can be reached: the first one, and each one before those it leads to, except for the ways back of loops
    pub order: Vec<Block>,
    /// The blocks that lead to each one. One that does so in two ways is there twice. Only blocks that can be reached.
    pub before: Vec<Vec<Block>>,
    /// The closest block that dominates each one. The first one, and those that are never reached, have themselves.
    pub above: Vec<Block>,
    /// When each block is entered and left on a walk through the tree of `above`. Both are 0 where nobody gets to.
    walk: Vec<(u32, u32)>,
}

impl Flow {
    pub fn new(func: &Func) -> Flow {
        let count = func.blocks.len();
        let mut flow = Flow { order: vec![], before: vec![vec![]; count], above: (0..count as u32).collect(), walk: vec![(0, 0); count] };
        if count == 0 {
            return flow;
        }
        let next: Vec<Vec<Block>> = func.blocks.iter().map(|b| b.end.to_blocks()).collect();
        let mut seen = vec![false; count];
        // The block, and which of its ways was taken last
        let mut open: Vec<(Block, usize)> = vec![(0, 0)];
        seen[0] = true;
        while let Some((block, way)) = open.last_mut() {
            match next[*block as usize].get(*way) {
                Some(to) => {
                    *way += 1;
                    if !std::mem::replace(&mut seen[*to as usize], true) {
                        open.push((*to, 0));
                    }
                }
                None => {
                    flow.order.push(*block);
                    open.pop();
                }
            }
        }
        flow.order.reverse();
        let mut place = vec![usize::MAX; count];
        for (i, b) in flow.order.iter().enumerate() {
            place[*b as usize] = i;
            next[*b as usize].iter().for_each(|to| flow.before[*to as usize].push(*b));
        }
        // "A Simple, Fast Dominance Algorithm" by Cooper, Harvey and Kennedy
        let mut known = vec![false; count];
        known[0] = true;
        let mut again = true;
        while again {
            again = false;
            for b in &flow.order[1..] {
                let mut best: Option<Block> = None;
                for p in flow.before[*b as usize].iter().filter(|p| known[**p as usize]) {
                    let Some(mut a) = best else {
                        best = Some(*p);
                        continue;
                    };
                    let mut c = *p;
                    while a != c {
                        if place[a as usize] > place[c as usize] {
                            a = flow.above[a as usize];
                        } else {
                            c = flow.above[c as usize];
                        }
                    }
                    best = Some(a);
                }
                // In this order, one of those before is always known.
                let best = best.unwrap_or(0);
                if !known[*b as usize] || flow.above[*b as usize] != best {
                    known[*b as usize] = true;
                    flow.above[*b as usize] = best;
                    again = true;
                }
            }
        }
        let mut below = vec![vec![]; count];
        flow.order[1..].iter().for_each(|b| below[flow.above[*b as usize] as usize].push(*b));
        let mut time = 1;
        flow.walk[0].0 = time;
        let mut open = vec![(0u32, 0usize)];
        while let Some((block, way)) = open.last_mut() {
            time += 1;
            match below[*block as usize].get(*way) {
                Some(to) => {
                    *way += 1;
                    flow.walk[*to as usize].0 = time;
                    open.push((*to, 0));
                }
                None => {
                    flow.walk[*block as usize].1 = time;
                    open.pop();
                }
            }
        }
        flow
    }

    pub fn reached(&self, block: Block) -> bool {
        self.walk[block as usize].0 > 0
    }

    /// Whether every way to `b` goes through `a`. A block dominates itself.
    pub fn dominates(&self, a: Block, b: Block) -> bool {
        let (a, b) = (self.walk[a as usize], self.walk[b as usize]);
        a.0 > 0 && a.0 <= b.0 && b.1 <= a.1
    }
}
