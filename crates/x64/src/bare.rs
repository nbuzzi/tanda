//! Ways through a function that need no frame: up to the first call nothing has to be saved, and who only gives `n` back pays for nothing.
//!
//! ```text
//! b0: br c, b1, b2(x)                    b0: br c, b1, T(x)
//! b1: ret 0, n                           b1: ret 0, n
//! b2(y): ... call ... n                  T(x'): jump S(n, x')         here the frame begins
//!                                ──>     S(n', x''): jump b2(x'')
//!                                        b2(y): ... call ... n'
//! ```
//!
//! A value has one place for its whole life, so one that is needed on both sides gets a new name on the way.
use crate::info::{calls, constant};
use tanda_ir::flow::Flow;
use tanda_ir::{Block, Code, End, Func, Inst, Kind, To, Val};

pub struct Bare {
    pub func: Func,
    /// For each block: it runs before there is a frame.
    pub blocks: Vec<bool>,
}

struct Way {
    /// The block where the rest begins
    to: Block,
    /// Values from before that are used in the rest, and their new names
    names: Vec<(Val, Val)>,
    /// Nobody gets there but from here, so what was there before can have another name.
    alone: bool,
}

/// None when there is no such way, or when it would cost more than it saves.
pub fn split(func: &Func) -> Option<Bare> {
    let needs = |b: Block| func.blocks[b as usize].insts.iter().any(|inst| calls(&inst.op).is_some());
    let flow = Flow::new(func);
    let mut framed = vec![false; func.blocks.len()];
    let mut todo: Vec<Block> = flow.order.iter().copied().filter(|b| needs(*b)).collect();
    if todo.is_empty() {
        return None;
    }
    while let Some(b) = todo.pop() {
        if !std::mem::replace(&mut framed[b as usize], true) {
            todo.extend(func.blocks[b as usize].end.to_blocks());
        }
    }
    let bare = |b: Block| flow.reached(b) && !framed[b as usize];
    if !bare(0) {
        return None;
    }
    let mut ways: Vec<Way> = vec![];
    for t in flow.order.iter().copied().filter(|b| framed[*b as usize]) {
        let before = &flow.before[t as usize];
        if before.iter().any(|p| bare(*p)) {
            ways.push(Way { to: t, names: vec![], alone: before.iter().all(|p| bare(*p) || flow.dominates(t, *p)) });
        }
    }

    let mut made: Vec<Option<&Inst>> = vec![None; func.kinds.len()];
    let mut early = vec![false; func.kinds.len()];
    for b in flow.order.iter().copied().filter(|b| bare(*b)) {
        let block = &func.blocks[b as usize];
        block.params.iter().for_each(|p| early[*p as usize] = true);
        for inst in &block.insts {
            for v in &inst.out {
                early[*v as usize] = true;
                made[*v as usize] = Some(inst);
            }
        }
    }
    let mut new = func.clone();
    // Each way out of the bare part, and the names in what follows it
    for b in flow.order.iter().copied().filter(|b| framed[*b as usize]) {
        let way = ways.iter().position(|w| w.alone && flow.dominates(w.to, b));
        let kinds = &mut new.kinds;
        let mut lost = false;
        let mut rename = |v: &mut Val| {
            if !early[*v as usize] {
                return;
            }
            let Some(way) = way else {
                lost = true;
                return;
            };
            let names = &mut ways[way].names;
            *v = match names.iter().find(|(old, _)| old == v) {
                Some((_, name)) => *name,
                None => {
                    kinds.push(kinds[*v as usize]);
                    names.push((*v, kinds.len() as Val - 1));
                    kinds.len() as Val - 1
                }
            };
        };
        let block = &mut new.blocks[b as usize];
        block.insts.iter_mut().for_each(|inst| inst.op.change(&mut rename));
        block.end.change(&mut rename);
        if lost {
            return None;
        }
    }

    // The new blocks: two for each way, right before the one that it leads to
    let mut order: Vec<(Code, bool)> = vec![];
    let mut place = vec![0; func.blocks.len()];
    let mut entry = vec![Block::MAX; func.blocks.len()];
    for (b, code) in new.blocks.into_iter().enumerate() {
        if let Some(way) = ways.iter().find(|w| w.to == b as Block) {
            let kinds = &mut new.kinds;
            let mut fresh = |kind: Kind| {
                kinds.push(kind);
                kinds.len() as Val - 1
            };
            let first: Vec<Val> = code.params.iter().map(|p| fresh(func.kinds[*p as usize])).collect();
            let second: Vec<Val> = code.params.iter().map(|p| fresh(func.kinds[*p as usize])).collect();
            let (mut args, mut params, mut insts) = (first.clone(), second.clone(), vec![]);
            for (old, name) in &way.names {
                match made[*old as usize].filter(|inst| constant(&inst.op).is_some()) {
                    Some(inst) => insts.push(Inst { op: inst.op.clone(), out: vec![*name] }),
                    None => {
                        args.push(*old);
                        params.push(*name);
                    }
                }
            }
            entry[b] = order.len() as Block;
            let begin = To { block: order.len() as Block + 1, args };
            order.push((Code { params: first, insts: vec![], end: End::Jump(begin), cold: code.cold }, true));
            let on = To { block: order.len() as Block + 1, args: second };
            order.push((Code { params, insts, end: End::Jump(on), cold: code.cold }, false));
        }
        place[b] = order.len() as Block;
        order.push((code, bare(b as Block)));
    }
    let news: Vec<bool> = {
        let mut all = vec![true; order.len()];
        place.iter().for_each(|p| all[*p as usize] = false);
        all
    };
    let (mut blocks, mut is_bare) = (vec![], vec![]);
    for ((mut code, bare), is_new) in order.into_iter().zip(news) {
        if !is_new {
            // Whoever has no frame yet goes through the new ones.
            code.end.change_ways(&mut |to| {
                let t = to.block as usize;
                to.block = if bare && entry[t] != Block::MAX { entry[t] } else { place[t] };
            });
        }
        blocks.push(code);
        is_bare.push(bare);
    }
    new.blocks = blocks;
    Some(Bare { func: new, blocks: is_bare })
}
