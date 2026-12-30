//! `if c { n += 1 }` without a jump: n gets 1 or 0 more. A processor guesses each jump before it knows `c`, and where the numbers decide
//! it guesses wrong half of the time, which costs more than everything else in a short loop.
//!
//! ```text
//! b1: br c, b2, b4(n)                       b1: k' = select c, 5, 0
//! b2: m, o = add.over n, 5                      jump b2
//!     br o, FAIL(...), b3          ──>      b2: m, o = add.over n, k'
//! b3: jump b4(m)                                br o, FAIL(...), b3
//! ```
//!
//! With 0 the addition never fails and gives n, so what can be seen stays the same. The same for an addition that is not asked whether it
//! fits, because `ir::counters` has proven it.
use tanda_ir::{End, Func, Inst, IntOp, Kind, Op, OverOp, To, Val};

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
            let Some((at, n)) = addition(func, &comes_from, &numbers, more, none) else { continue };
            let f = new.get_or_insert_with(|| func.clone());
            let zero = f.kinds.len() as Val;
            let (k, by) = (zero + 1, zero + 2);
            f.kinds.extend([Kind::Int; 3]);
            let (yes, no) = if when { (k, zero) } else { (zero, k) };
            f.blocks[b].insts.push(Inst { op: Op::Int(0), out: vec![zero] });
            f.blocks[b].insts.push(Inst { op: Op::Int(n), out: vec![k] });
            f.blocks[b].insts.push(Inst { op: Op::Select(*c, yes, no), out: vec![by] });
            f.blocks[b].end = End::Jump(more.clone());
            if let Op::Over(_, _, k) | Op::Bin(_, _, k) = &mut f.blocks[more.block as usize].insts[at].op {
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

/// When `more` leads to nothing but an addition of a small number, and both ways then come together with the same values but for the sum:
/// where the addition stands, and the number. Constants may stand before it.
fn addition(func: &Func, comes_from: &[u32], numbers: &[Option<i64>], more: &To, none: &To) -> Option<(usize, i64)> {
    let code = &func.blocks[more.block as usize];
    if code.cold || !code.params.is_empty() || comes_from[more.block as usize] != 1 {
        return None;
    }
    let (last, before) = code.insts.split_last()?;
    if !before.iter().all(|i| matches!(i.op, Op::Int(_))) {
        return None;
    }
    let (n, k, sum, on) = match (&last.op, &code.end) {
        // With the question whether it fits, and the way to the error
        (Op::Over(OverOp::Add | OverOp::Sub, n, k), End::Branch(o, fail, on))
            if *o == last.out[1] && func.blocks[fail.block as usize].cold =>
        {
            (n, k, last.out[0], on)
        }
        (Op::Bin(IntOp::Add | IntOp::Sub, n, k), End::Jump(on)) => (n, k, last.out[0], on),
        _ => return None,
    };
    let known = numbers[*k as usize]?;
    if i32::try_from(known).is_err() || on.block == more.block || more.block == none.block {
        return None;
    }
    let (on, none) = (through(func, comes_from, on), through(func, comes_from, none));
    let same = on.block == none.block
        && on.args.contains(&sum)
        && on.args.iter().zip(&none.args).all(|(a, b)| a == b && *a != sum || *a == sum && b == n);
    same.then_some((before.len(), known))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `lower` makes the constant where the addition is, a pass may have moved it.
    #[test]
    fn it_finds_what_it_is_for_and_nothing_else() {
        let changes = |before: &str, body: &str, none: &str| {
            let text = format!(
                "func f0 \"f\" (bool, int, int) -> (int, int) {{\nb0(v0: bool, v1: int, v2: int):\n  v9 = int 0\n{before}  br v0, b1, b4\nb1:\n{body}\n  br v5, b2, b3
b2 cold:\n  ret v9, v9\nb3:\n  jump b5(v4)\nb4:\n  jump b5({none})\nb5(v6: int):\n  ret v9, v6\n}}\n"
            );
            let missing: Vec<String> =
                [3, 7, 8].iter().filter(|n| !text.contains(&format!("v{n}"))).map(|n| format!("v{n}: int")).collect();
            let text = if missing.is_empty() { text } else { text.replacen("{\n", &format!("{{\n  gone {}\n", missing.join(", ")), 1) };
            let mut module = tanda_ir::parse(&text).unwrap();
            tanda_ir::verify(&module).unwrap();
            let new = without_jumps(&module.funcs[0]);
            if let Some(func) = &new {
                module.funcs[0] = func.clone();
                tanda_ir::verify(&module).unwrap();
            }
            new.is_some()
        };
        assert!(changes("  v3 = int 1\n", "  v4, v5 = add.over v1, v3", "v1"));
        assert!(changes("", "  v3 = int -7\n  v4, v5 = sub.over v1, v3", "v1"));
        assert!(!changes("", "  v3 = int 1\n  v4, v5 = add.over v1, v3", "v2"));
        assert!(!changes("", "  v3 = int 1\n  v4, v5 = mul.over v1, v3", "v1"));
        assert!(!changes("", "  v4, v5 = add.over v1, v2", "v1"));
        assert!(!changes("", "  v3 = int 1\n  v7 = step 1\n  v4, v5 = add.over v1, v3", "v1"));
        // Proven to fit, with nothing asked
        let proven = |op: &str| {
            let text = format!(
                "func f0 \"f\" (bool, int) -> (int, int) {{\nb0(v0: bool, v1: int):\n  v2 = int 0\n  br v0, b1, b2\nb1:\n  v3 = int 1\n  v4 = {op} v1, v3\n  jump b3(v4)\nb2:\n  jump b3(v1)\nb3(v5: int):\n  ret v2, v5\n}}\n"
            );
            let mut module = tanda_ir::parse(&text).unwrap();
            tanda_ir::verify(&module).unwrap();
            without_jumps(&module.funcs[0]).map(|func| {
                module.funcs[0] = func;
                tanda_ir::verify(&module).unwrap();
            })
        };
        assert!(proven("add").is_some() && proven("sub").is_some() && proven("mul").is_none());
    }
}
