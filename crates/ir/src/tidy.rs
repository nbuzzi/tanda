//! Small repairs of one function, before and after others become a part of it.
use crate::flow::Flow;
use crate::*;

/// A block that only gives results is so small that each who jumps there has its own. Then a way that needs nothing else is a short one, and
/// when the function is put into another one, each of its ends leads to the right place at once.
pub fn ends(func: &mut Func) {
    let is_end = |b: &Code| {
        let small = b.insts.len() <= 4 && b.insts.iter().all(|inst| is_constant(&inst.op));
        small && matches!(b.end, End::Ret(_))
    };
    let ends: Vec<Option<Code>> = func.blocks.iter().map(|b| is_end(b).then(|| b.clone())).collect();
    let mut comes_from = vec![0u32; func.blocks.len()];
    func.blocks.iter().for_each(|b| b.end.ways(&mut |to| comes_from[to.block as usize] += 1));
    for b in 0..ends.len() {
        if func.blocks[b].cold {
            continue;
        }
        if let End::Jump(to) = &func.blocks[b].end {
            if let Some(end) = &ends[to.block as usize] {
                let args = to.args.clone();
                let end = again(&mut func.kinds, end, &args);
                func.blocks[b].insts.extend(end.insts);
                func.blocks[b].end = end.end;
            }
            continue;
        }
        let mut end = std::mem::replace(&mut func.blocks[b].end, End::Trap);
        end.change_ways(&mut |to| {
            let Some(one) = &ends[to.block as usize] else { return };
            if one.cold || comes_from[to.block as usize] == 1 {
                return;
            }
            comes_from[to.block as usize] -= 1;
            let new = again(&mut func.kinds, one, &to.args);
            *to = To { block: func.blocks.len() as Block, args: vec![] };
            func.blocks.push(new);
        });
        func.blocks[b].end = end;
    }
}

/// The same block with new names, and these values for its parameters
fn again(kinds: &mut Vec<Kind>, block: &Code, args: &[Val]) -> Code {
    let mut names: Vec<(Val, Val)> = block.params.iter().copied().zip(args.iter().copied()).collect();
    let mut insts = block.insts.clone();
    for v in insts.iter_mut().flat_map(|inst| &mut inst.out) {
        kinds.push(kinds[*v as usize]);
        names.push((*v, kinds.len() as Val - 1));
        *v = kinds.len() as Val - 1;
    }
    let mut end = block.end.clone();
    end.change(&mut |v| *v = names.iter().find(|(old, _)| old == v).map_or(*v, |n| n.1));
    Code { params: vec![], insts, end, cold: block.cold }
}

fn is_constant(op: &Op) -> bool {
    matches!(op, Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context)
}

/// Works out what is known already, and takes away the ways that nobody goes. Most of that comes from arguments that are constants.
pub fn fold(func: &mut Func) {
    for _ in 0..3 {
        if !fold_once(func) {
            break;
        }
    }
}

fn fold_once(func: &mut Func) -> bool {
    let flow = Flow::new(func);
    // The value that stands for another one, which is itself when there is none
    let mut name: Vec<Val> = (0..func.kinds.len() as Val).collect();
    let mut known: Vec<Option<Op>> = vec![None; func.kinds.len()];
    let mut shorter = false;
    for &b in &flow.order {
        if let [p] = flow.before[b as usize][..] {
            alias(func, &mut name, p, b);
        }
        let block = &mut func.blocks[b as usize];
        let mut insts = Vec::with_capacity(block.insts.len());
        for mut inst in std::mem::take(&mut block.insts) {
            inst.op.change(&mut |v| *v = name[*v as usize]);
            if let Op::Over(op, a, b) = inst.op {
                if let (Some(Op::Int(a)), Some(Op::Int(b))) = (&known[a as usize], &known[b as usize]) {
                    let (value, over) = match op {
                        OverOp::Add => a.overflowing_add(*b),
                        OverOp::Sub => a.overflowing_sub(*b),
                        OverOp::Mul => a.overflowing_mul(*b),
                    };
                    for (op, v) in [Op::Int(value), Op::Bool(over)].into_iter().zip(inst.out) {
                        known[v as usize] = Some(op.clone());
                        insts.push(Inst { op, out: vec![v] });
                    }
                    continue;
                }
            }
            if let Some(op) = value(&inst.op, &known) {
                inst.op = op;
            }
            if is_constant(&inst.op) {
                known[inst.out[0] as usize] = Some(inst.op.clone());
            }
            insts.push(inst);
        }
        block.insts = insts;
        block.end.change(&mut |v| *v = name[*v as usize]);
        let way = match &block.end {
            End::Branch(when, yes, no) => match known[*when as usize] {
                Some(Op::Bool(is)) => Some(if is { yes } else { no }),
                _ => None,
            },
            End::Switch(v, cases, other) => match known[*v as usize] {
                Some(Op::Int(n)) => Some(cases.iter().find(|(case, _)| *case == n).map_or(other, |(_, to)| to)),
                _ => None,
            },
            _ => None,
        };
        if let Some(way) = way.cloned() {
            block.end = End::Jump(way);
            shorter = true;
        }
    }
    // What nobody gets to keeps its place, and has nothing any more.
    for (b, block) in func.blocks.iter_mut().enumerate().skip(1).filter(|(b, _)| !flow.reached(*b as Block)) {
        shorter |= !block.insts.is_empty();
        debug_assert!(b > 0);
        block.insts.clear();
        block.end = End::Trap;
    }
    shorter
}

/// The parameters of a block that is reached from one place only are the values that come from there.
fn alias(func: &mut Func, name: &mut [Val], from: Block, b: Block) {
    let mut args = vec![];
    func.blocks[from as usize].end.ways(&mut |to| {
        if to.block == b {
            args.clone_from(&to.args);
        }
    });
    // An address may be used only in the block that made it.
    let params = func.blocks[b as usize].params.clone();
    let stays: Vec<bool> = params.iter().map(|p| func.kinds[*p as usize] == Kind::Addr).collect();
    if stays.iter().all(|s| *s) {
        return;
    }
    for ((p, a), _) in params.iter().zip(&args).zip(&stays).filter(|(_, stays)| !**stays) {
        name[*p as usize] = name[*a as usize];
    }
    let keep = |values: &mut Vec<Val>| {
        let mut stays = stays.iter();
        values.retain(|_| *stays.next().expect("a value for each parameter"));
    };
    keep(&mut func.blocks[b as usize].params);
    for block in &mut func.blocks {
        block.end.change_ways(&mut |to| {
            if to.block == b {
                keep(&mut to.args);
            }
        });
    }
}

fn value(op: &Op, known: &[Option<Op>]) -> Option<Op> {
    let of = |v: &Val| known[*v as usize].as_ref();
    let int = |v: &Val| match of(v) {
        Some(Op::Int(n)) => Some(*n),
        _ => None,
    };
    Some(match op {
        Op::Bin(op, a, b) => {
            let (a, b) = (int(a)?, int(b)?);
            Op::Int(match op {
                IntOp::Add => a.wrapping_add(b),
                IntOp::Sub => a.wrapping_sub(b),
                IntOp::Mul => a.wrapping_mul(b),
                IntOp::And => a & b,
                IntOp::Or => a | b,
                IntOp::Xor => a ^ b,
                IntOp::Div | IntOp::Rem | IntOp::Shl | IntOp::Shr | IntOp::Sar => return None,
            })
        }
        Op::Cmp(cmp, a, b) => {
            let (a, b) = (int(a)?, int(b)?);
            Op::Bool(match cmp {
                Cmp::Eq => a == b,
                Cmp::Ne => a != b,
                Cmp::Lt => a < b,
                Cmp::Le => a <= b,
                Cmp::Gt => a > b,
                Cmp::Ge => a >= b,
                Cmp::Ult => (a as u64) < b as u64,
            })
        }
        Op::One(One::ToFloat, a) => Op::Float((int(a)? as f64).to_bits()),
        Op::One(One::Not, a) => match of(a)? {
            Op::Bool(is) => Op::Bool(!is),
            _ => return None,
        },
        Op::One(One::Word, a) => match of(a)? {
            Op::Bool(is) => Op::Int(i64::from(*is)),
            _ => return None,
        },
        _ => return None,
    })
}
