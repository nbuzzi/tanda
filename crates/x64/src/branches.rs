//! `if c { n += 1 }` without a jump: n gets 1 or 0 more. A processor guesses each jump before it knows `c`, and where the numbers decide
//! it guesses wrong half of the time, which costs more than everything else in a short loop.
//!
//! ```text
//! b1: br c, b2, b4(n)                       b1: k' = select c, k, 0
//! b2: m, o = add.over n, k                      jump b2
//!     br o, FAIL(...), b3          ──>      b2: m, o = add.over n, k'
//! b3: jump b4(m)                                br o, FAIL(...), b3
//! ```
//!
//! With 0 the addition never fails and gives n, so what can be seen stays the same.
use tanda_ir::{End, Func, Inst, Kind, Op, OverOp, To, Val};

/// The function without such jumps, or nothing when it has none
pub fn without_jumps(func: &Func) -> Option<Func> {
    let mut comes_from = vec![0u32; func.blocks.len()];
    for code in &func.blocks {
        code.end.ways(&mut |to| comes_from[to.block as usize] += 1);
    }
    let mut numbers: Vec<Option<i64>> = vec![None; func.kinds.len()];
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        if let Op::Int(n) = inst.op {
            numbers[inst.out[0] as usize] = Some(n);
        }
    }
    let mut new: Option<Func> = None;
    for b in 0..func.blocks.len() {
        let End::Branch(c, first, second) = &func.blocks[b].end else { continue };
        for (more, none, when) in [(first, second, true), (second, first, false)] {
            let Some(k) = addition(func, &comes_from, &numbers, more, none) else { continue };
            let f = new.get_or_insert_with(|| func.clone());
            let (zero, by) = (f.kinds.len() as Val, f.kinds.len() as Val + 1);
            f.kinds.extend([Kind::Int, Kind::Int]);
            let (yes, no) = if when { (k, zero) } else { (zero, k) };
            f.blocks[b].insts.push(Inst { op: Op::Int(0), out: vec![zero] });
            f.blocks[b].insts.push(Inst { op: Op::Select(*c, yes, no), out: vec![by] });
            f.blocks[b].end = End::Jump(more.clone());
            if let Op::Over(_, _, k) = &mut f.blocks[more.block as usize].insts[0].op {
                *k = by;
            }
            break;
        }
    }
    new
}

/// Follows a jump through blocks that have only this way in and do nothing.
fn through<'f>(func: &'f Func, comes_from: &[u32], mut to: &'f To) -> &'f To {
    for _ in 0..func.blocks.len() {
        let code = &func.blocks[to.block as usize];
        match &code.end {
            End::Jump(next) if code.insts.is_empty() && code.params.is_empty() && comes_from[to.block as usize] == 1 => to = next,
            _ => break,
        }
    }
    to
}

/// When `more` leads to nothing but an addition of a small number, and both ways then come together with the same values but for the sum: the
/// number.
fn addition(func: &Func, comes_from: &[u32], numbers: &[Option<i64>], more: &To, none: &To) -> Option<Val> {
    let code = &func.blocks[more.block as usize];
    if code.cold || !code.params.is_empty() || comes_from[more.block as usize] != 1 {
        return None;
    }
    let [Inst { op: Op::Over(OverOp::Add | OverOp::Sub, n, k), out }] = &code.insts[..] else { return None };
    let (sum, over) = (out[0], out[1]);
    let known = numbers[*k as usize]?;
    let End::Branch(o, fail, on) = &code.end else { return None };
    if *o != over || !func.blocks[fail.block as usize].cold || i32::try_from(known).is_err() {
        return None;
    }
    if on.block == more.block || more.block == none.block {
        return None;
    }
    let (on, none) = (through(func, comes_from, on), through(func, comes_from, none));
    let same = on.block == none.block
        && on.args.contains(&sum)
        && on.args.iter().zip(&none.args).all(|(a, b)| a == b && *a != sum || *a == sum && b == n);
    same.then_some(*k)
}
