//! Values that live shorter, so that a number that is counted up can stay in one register.
//!
//! ```text
//! s, o = add.over n, k                  s, o = add.over n, k
//! br o, b1, b2                          br o, b1, b2
//! b1 cold: rt fail_int(0, n, k, 7)  ──> b1 cold: n' = sub s, k;  rt fail_int(0, n', k, 7)
//! ```
//!
//! Here `n` is not needed after the addition, and `s` can have its register. And `j = add i, 1` at the beginning of a turn goes to its end when
//! only the next turn asks for `j`.
use crate::flow::Flow;
use crate::*;

pub fn shorter(func: &mut Func) {
    let flow = Flow::new(func);
    let mut uses = vec![0u32; func.kinds.len()];
    let mut often = vec![0u32; func.kinds.len()];
    let mut constant = vec![false; func.kinds.len()];
    for &b in &flow.order {
        let block = &func.blocks[b as usize];
        let mut note = |v: Val| {
            uses[v as usize] += 1;
            often[v as usize] += u32::from(!block.cold);
        };
        block.insts.iter().for_each(|inst| inst.op.uses(&mut note));
        block.end.uses(&mut note);
        for inst in block.insts.iter().filter(|inst| matches!(inst.op, Op::Int(_))) {
            constant[inst.out[0] as usize] = true;
        }
    }
    for &b in &flow.order {
        go_back(func, &flow, &often, &constant, b);
        sink(func, &flow, &uses, &constant, b);
    }
}

/// The error of an addition says what was added, which can be found from the sum.
fn go_back(func: &mut Func, flow: &Flow, often: &[u32], constant: &[bool], b: Block) {
    let block = &func.blocks[b as usize];
    let End::Branch(when, bad, good) = &block.end else { return };
    let Some(Inst { op: Op::Over(op, x, y), out }) = block.insts.iter().rev().find(|inst| inst.out.contains(when)) else { return };
    let (op, x, y, sum) = (*op, *x, *y, out[0]);
    if out[1] != *when || op == OverOp::Mul || x == y || bad.block == good.block || !bad.args.is_empty() {
        return;
    }
    let bad = bad.block as usize;
    if !func.blocks[bad].cold || flow.before[bad].len() != 1 {
        return;
    }
    // One of the two is still needed for that: the one that is needed more often anyway.
    let first = !constant[x as usize] && (constant[y as usize] || often[x as usize] <= often[y as usize]);
    if !first && constant[y as usize] {
        return;
    }
    let (old, back) = match (op, first) {
        (OverOp::Add, true) => (x, Op::Bin(IntOp::Sub, sum, y)),
        (OverOp::Add, false) => (y, Op::Bin(IntOp::Sub, sum, x)),
        (_, true) => (x, Op::Bin(IntOp::Add, sum, y)),
        (_, false) => (y, Op::Bin(IntOp::Sub, x, sum)),
    };
    let new = func.kinds.len() as Val;
    let bad = &mut func.blocks[bad];
    let mut found = false;
    let mut change = |v: &mut Val| {
        if *v == old {
            *v = new;
            found = true;
        }
    };
    bad.insts.iter_mut().for_each(|inst| inst.op.change(&mut change));
    bad.end.change(&mut change);
    if found {
        bad.insts.insert(0, Inst { op: back, out: vec![new] });
        func.kinds.push(Kind::Int);
    }
}

/// `b` jumps back to the beginning of a loop, and gives it a number that was made earlier in the same turn.
fn sink(func: &mut Func, flow: &Flow, uses: &[u32], constant: &[bool], b: Block) {
    let End::Jump(to) = &func.blocks[b as usize].end else { return };
    if !flow.dominates(to.block, b) {
        return;
    }
    let (head, args) = (to.block, to.args.clone());
    for v in args.into_iter().filter(|v| uses[*v as usize] == 1) {
        // From here up to the beginning of the loop
        let mut at = b;
        loop {
            let insts = &mut func.blocks[at as usize].insts;
            let is_it = |inst: &Inst| {
                inst.out == [v] && matches!(inst.op, Op::Bin(IntOp::Add | IntOp::Sub, _, k) if constant[k as usize])
            };
            if let Some(i) = insts.iter().position(is_it) {
                let inst = insts.remove(i);
                func.blocks[b as usize].insts.push(inst);
                break;
            }
            if at == head {
                break;
            }
            at = flow.above[at as usize];
        }
    }
}
