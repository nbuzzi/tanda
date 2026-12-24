//! The order of the blocks: loops together, what seldom runs at the end. The allocator goes through the function in this order, and `emit`
//! puts the blocks nearly like this into memory.
use crate::facts::depths;
use crate::machine::*;
use std::collections::BinaryHeap;
use tanda_ir::graph::{graph, NOWHERE};
use tanda_ir::{BlockData, End, Func, Target};

pub struct Order {
    /// Only the blocks that can be reached
    pub blocks: Vec<Label>,
    /// By label: how much an instruction there costs, compared with others
    pub weight: Vec<u64>,
    pub depth: Vec<u32>,
    /// By label: a loop begins here
    pub head: Vec<bool>,
    /// How many of `blocks` are not cold. The others come behind them.
    pub hot: usize,
}

/// Gives every way that needs instructions of its own a block: those that hand something over at a branch, and those from a block with
/// several ways out to one with several ways in.
pub fn split(code: &mut Code) {
    let mut before = vec![0u32; code.blocks.len()];
    before[0] = 1;
    for block in &code.blocks {
        edges(&block.tail).iter().for_each(|e| before[e.to as usize] += 1);
    }
    for b in 0..code.blocks.len() {
        if matches!(code.blocks[b].tail, Tail::Jump(_)) {
            continue;
        }
        let cold = code.blocks[b].cold;
        let mut tail = std::mem::take(&mut code.blocks[b].tail);
        for edge in edges_mut(&mut tail) {
            if edge.args.is_empty() && before[edge.to as usize] == 1 {
                continue;
            }
            let cold = cold || code.blocks[edge.to as usize].cold;
            let label = code.blocks.len() as Label;
            let way = std::mem::replace(edge, Edge { to: label, args: vec![] });
            code.blocks.push(Piece { tail: Tail::Jump(way), cold, ..Piece::default() });
        }
        code.blocks[b].tail = tail;
    }
}

pub fn order(code: &Code) -> Order {
    // The graph of the IR does all the work. It only looks at the ends of the blocks.
    let shape = code.blocks.iter().map(|b| {
        let mut ways: Vec<Target> = edges(&b.tail).iter().map(|e| Target { block: e.to, args: vec![] }).collect();
        let end = match ways.pop() {
            Some(other) => End::Switch { value: 0, cases: ways.into_iter().map(|t| (0, t)).collect(), other },
            None => End::Unreachable,
        };
        BlockData { end, ..BlockData::default() }
    });
    let shape = Func { blocks: shape.collect(), ..Func::default() };
    let graph = graph(&shape);
    let depth = depths(&graph);
    let count = code.blocks.len();
    // A block that only cold ones lead to is cold, too.
    let mut cold: Vec<bool> = code.blocks.iter().map(|b| b.cold).collect();
    for b in graph.order.iter().skip(1) {
        cold[*b as usize] |=
            graph.before[*b as usize].iter().filter(|p| graph.at[**p as usize] < graph.at[*b as usize]).all(|p| cold[*p as usize]);
    }
    cold[0] = false;

    let back = |from: Label, to: Label| graph.dominates(to, from);
    let mut head = vec![false; count];
    // How many blocks have to come before this one
    let mut waits = vec![0u32; count];
    for b in &graph.order {
        for from in &graph.before[*b as usize] {
            if back(*from, *b) {
                head[*b as usize] = true;
            } else if !cold[*from as usize] {
                waits[*b as usize] += 1;
            }
        }
    }
    let mut blocks: Vec<Label> = vec![];
    let mut placed = vec![false; count];
    // The deepest loop first, and in it the block that was reached last
    let mut ready: BinaryHeap<(u32, u32, Label)> = BinaryHeap::new();
    let mut number = 0;
    let mut rest = graph.order.iter().filter(|b| !cold[**b as usize]);
    loop {
        // When nothing is ready but something is left, there is a loop with two entrances.
        let Some(b) = ready.pop().map(|r| r.2).or_else(|| rest.find(|b| !placed[**b as usize]).copied()) else { break };
        if placed[b as usize] {
            continue;
        }
        placed[b as usize] = true;
        blocks.push(b);
        for edge in edges(&code.blocks[b as usize].tail).iter().rev() {
            let to = edge.to;
            if cold[to as usize] || placed[to as usize] || back(b, to) {
                continue;
            }
            waits[to as usize] = waits[to as usize].saturating_sub(1);
            if waits[to as usize] == 0 {
                number += 1;
                ready.push((depth[to as usize], number, to));
            }
        }
    }
    let hot = blocks.len();
    blocks.extend(graph.order.iter().filter(|b| cold[**b as usize]));
    let weight = (0..count).map(|b| if cold[b] || graph.at[b] == NOWHERE { 1 } else { 16 << (3 * depth[b].min(12)) });
    Order { blocks, weight: weight.collect(), depth, head, hot }
}
