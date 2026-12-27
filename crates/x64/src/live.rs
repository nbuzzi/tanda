//! From where to where each value is needed.
//!
//! Places in a function are numbers. The blocks lie one after another in the order of `Info`, and each instruction has four numbers: at
//! the first it reads its values, at the second everything is lost that a call loses, at the third it makes its results. So a value
//! that is used for the last time and one that is made there do not meet, and may have the same register.
use crate::enc::Reg;
use crate::info::{calls, Info, RARELY};
use tanda_ir::{Block, Func, Op, Val};

pub const LOST: u32 = 1;
pub const MADE: u32 = 2;
pub const NEXT: u32 = 4;

/// From, and up to but not including
pub type Range = (u32, u32);

pub struct Call {
    pub at: u32,
    pub weight: u64,
}

pub struct Live {
    /// For each value, in order. Those that touch are one.
    pub ranges: Vec<Vec<Range>>,
    /// How much it is used: the weights of the blocks where it is made and used
    pub uses: Vec<u64>,
    pub calls: Vec<Call>,
    /// Registers that an instruction needs for itself, and where
    pub spoiled: Vec<(Reg, u32)>,
}

pub fn look(func: &Func, info: &Info) -> Live {
    let values = func.kinds.len();
    let (into, out) = across(func, info);
    let mut live = Live { ranges: vec![Vec::new(); values], uses: vec![0; values], calls: Vec::new(), spoiled: Vec::new() };
    let mut from = vec![0u32; values];
    let mut to = vec![0u32; values];
    let mut here: Vec<Val> = Vec::new();
    let mut at = 0;
    for &b in &info.order {
        let code = &func.blocks[b as usize];
        let weight = info.weight[b as usize];
        here.clear();
        for &v in into[b as usize].iter().chain(code.params.iter().filter(|p| info.how[**p as usize] == crate::info::How::Place)) {
            from[v as usize] = at;
            to[v as usize] = at + 1;
            here.push(v);
        }
        for &p in &code.params {
            live.uses[p as usize] += weight;
        }
        at += NEXT;
        for (i, inst) in code.insts.iter().enumerate() {
            if info.is_silent(func, b, i) {
                continue;
            }
            inst.op.uses(&mut |v| {
                info.needs(func, v, &mut |v| {
                    to[v as usize] = at + 1;
                    live.uses[v as usize] += weight;
                })
            });
            for r in info.spoils(func, &inst.op) {
                live.spoiled.push((*r, at + LOST));
            }
            if let Some(rarely) = calls(&inst.op) {
                // To free a block is rare, and more often so in a loop that is hot.
                live.calls.push(Call { at: at + LOST, weight: if rarely { (weight / 20).max(RARELY) } else { weight } });
            }
            for &v in &inst.out {
                if info.how[v as usize] == crate::info::How::Place {
                    from[v as usize] = at + MADE;
                    to[v as usize] = at + MADE + 1;
                    live.uses[v as usize] += weight;
                    here.push(v);
                }
            }
            at += NEXT;
        }
        code.end.uses(&mut |v| {
            info.needs(func, v, &mut |v| {
                to[v as usize] = at + 1;
                live.uses[v as usize] += weight;
            })
        });
        at += NEXT;
        for &v in &out[b as usize] {
            to[v as usize] = at;
        }
        for &v in &here {
            let ranges = &mut live.ranges[v as usize];
            match ranges.last_mut() {
                Some(last) if last.1 == from[v as usize] => last.1 = to[v as usize],
                _ => ranges.push((from[v as usize], to[v as usize])),
            }
        }
    }
    live
}

/// For each block, the values that it needs from before, and those that somebody needs after it. Each value goes from its uses back to
/// where it is made, so this costs no more than there is to write down.
fn across(func: &Func, info: &Info) -> (Vec<Vec<Val>>, Vec<Vec<Val>>) {
    let values = func.kinds.len();
    let mut used: Vec<Vec<Block>> = vec![Vec::new(); values];
    for &b in &info.order {
        let code = &func.blocks[b as usize];
        let mut note = |v: Val| {
            info.needs(func, v, &mut |v| {
                if info.def[v as usize].0 != b && used[v as usize].last() != Some(&b) {
                    used[v as usize].push(b);
                }
            })
        };
        for (i, inst) in code.insts.iter().enumerate() {
            if !info.is_silent(func, b, i) {
                inst.op.uses(&mut note);
            }
        }
        // What is given to a parameter that nobody uses is counted here too. That is never wrong, only sometimes too long.
        code.end.uses(&mut note);
    }
    let mut into: Vec<Vec<Val>> = vec![Vec::new(); func.blocks.len()];
    let mut out: Vec<Vec<Val>> = vec![Vec::new(); func.blocks.len()];
    let mut todo: Vec<Block> = Vec::new();
    for v in 0..values as u32 {
        for b in std::mem::take(&mut used[v as usize]) {
            if into[b as usize].last() != Some(&v) {
                into[b as usize].push(v);
                todo.push(b);
            }
            while let Some(b) = todo.pop() {
                for &p in &info.preds[b as usize] {
                    if out[p as usize].last() != Some(&v) {
                        out[p as usize].push(v);
                    }
                    if info.def[v as usize].0 != p && into[p as usize].last() != Some(&v) {
                        into[p as usize].push(v);
                        todo.push(p);
                    }
                }
            }
        }
    }
    (into, out)
}

/// Calls `f` with each instruction that writes something, in the order in which the code is written.
pub fn each(func: &Func, info: &Info, f: &mut dyn FnMut(Block, &Op, &[Val])) {
    for &b in &info.order {
        for (i, inst) in func.blocks[b as usize].insts.iter().enumerate() {
            if !info.is_silent(func, b, i) {
                f(b, &inst.op, &inst.out);
            }
        }
    }
}
