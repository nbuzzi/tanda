//! Steps that are counted one after the other, with nothing between them that anybody could see, are counted together.
//!
//! ```text
//! b1: o = step 1;  br o, b8, b2             b1: o = step 2;  br o, b20, b2
//! b2: ... only makes values ...       ──>   b2: ...
//!     p = step 1;  br p, b9, b3                 jump b3
//! ```
//!
//! When that is too many, `b20` gives back what the first one did not count, and then each is counted and looked at for itself. So the
//! program ends at the same number of steps and at the same place, as decision 003 asks.
use crate::flow::Flow;
use crate::*;

/// One place where steps are counted
struct Count {
    block: Block,
    steps: u32,
    /// Where `look` says that they were counted
    site: i64,
    /// Where the program goes on
    next: Block,
}

pub fn together(func: &mut Func) {
    let flow = Flow::new(func);
    let look = abi::find("look").expect("it is in the table");
    let mut numbers: Vec<Option<i64>> = vec![None; func.kinds.len()];
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        if let Op::Int(n) = inst.op {
            numbers[inst.out[0] as usize] = Some(n);
        }
    }
    let mut taken = vec![false; func.blocks.len()];
    for &b in flow.order.iter().filter(|b| !func.blocks[**b as usize].cold).collect::<Vec<_>>() {
        if taken[b as usize] {
            continue;
        }
        let Some(first) = count(func, &numbers, look, b) else { continue };
        let Some(bad) = Bad::of(func, &flow, look, &first) else { continue };
        let mut rest: Vec<Count> = vec![];
        let mut at = first.next;
        // The only blocks that may lead to the next one: the one before, and where one comes back from `look`
        let mut from = vec![b, bad.back];
        while flow.before[at as usize].iter().all(|p| from.contains(p)) && only_values(&func.blocks[at as usize]) && rest.len() < 8 {
            if let Some(more) = count(func, &numbers, look, at) {
                let Some(bad) = Bad::of(func, &flow, look, &more) else { break };
                from = vec![at, bad.back];
                at = more.next;
                rest.push(more);
            } else if let End::Jump(to) = &func.blocks[at as usize].end {
                from = vec![at];
                at = to.block;
            } else {
                break;
            }
        }
        if rest.is_empty() {
            continue;
        }
        rest.iter().for_each(|c| taken[c.block as usize] = true);
        join(func, &first, bad, &rest, look);
    }
}

/// The block ends with the question whether a `step` was too much, and that leads to `look`.
fn count(func: &Func, numbers: &[Option<i64>], look: u16, b: Block) -> Option<Count> {
    let block = &func.blocks[b as usize];
    let End::Branch(when, over, on) = &block.end else { return None };
    let Some(Inst { op: Op::Step(steps), out }) = block.insts.last() else { return None };
    let cold = &func.blocks[over.block as usize];
    if out[0] != *when || !cold.cold || !over.args.is_empty() || !on.args.is_empty() || over.block == on.block {
        return None;
    }
    let site = cold.insts.iter().find_map(|inst| match &inst.op {
        Op::Rt(at, args) if *at == look && numbers[args[0] as usize] == Some(i64::from(*steps)) => numbers[args[1] as usize],
        _ => None,
    })?;
    Some(Count { block: b, steps: *steps, site, next: on.block })
}

/// Everything in it could as well stand after the next `step`.
fn only_values(block: &Code) -> bool {
    let insts = match (&block.end, block.insts.split_last()) {
        (End::Branch(..), Some((Inst { op: Op::Step(_), .. }, before))) => before,
        _ => &block.insts[..],
    };
    insts.iter().all(|inst| inst.op.is_pure() || matches!(inst.op, Op::Enter | Op::Leave))
}

/// What happens when the first steps are too many
struct Bad {
    look: Block,
    /// The block that comes back from there
    back: Block,
    /// Where an error goes
    out: To,
}

impl Bad {
    fn of(func: &Func, flow: &Flow, look: u16, count: &Count) -> Option<Bad> {
        let End::Branch(_, over, _) = &func.blocks[count.block as usize].end else { return None };
        let code = &func.blocks[over.block as usize];
        // The status is asked right after `look`.
        let status = code.insts.iter().find(|inst| matches!(inst.op, Op::Rt(at, _) if at == look))?.out[0];
        let End::Branch(when, yes, no) = &code.end else { return None };
        let asked = code.insts.iter().find(|inst| inst.out == [*when])?;
        let (out, good) = match asked.op {
            Op::Cmp(Cmp::Ne, s, _) if s == status => (yes, no),
            Op::Cmp(Cmp::Eq, s, _) if s == status => (no, yes),
            _ => return None,
        };
        let back = if good.block == count.next {
            over.block
        } else {
            let on = &func.blocks[good.block as usize];
            let goes_back = matches!(&on.end, End::Jump(to) if to.block == count.next && to.args.is_empty());
            (goes_back && on.insts.is_empty() && good.args.is_empty()).then_some(good.block)?
        };
        let fits = flow.before[over.block as usize].len() == 1
            && (back == over.block || flow.before[back as usize].len() == 1)
            && out.block != good.block
            && out.args.iter().all(|a| code.insts.iter().all(|inst| !inst.out.contains(a)));
        fits.then(|| Bad { look: over.block, back, out: out.clone() })
    }
}

fn join(func: &mut Func, first: &Count, bad: Bad, rest: &[Count], look: u16) {
    let more: u32 = rest.iter().map(|c| c.steps).sum();
    for c in rest {
        let block = &mut func.blocks[c.block as usize];
        block.insts.pop();
        block.end = End::Jump(To { block: c.next, args: vec![] });
    }
    let make = |kinds: &mut Vec<Kind>, insts: &mut Vec<Inst>, op: Op, kind: Kind| {
        kinds.push(kind);
        let v = kinds.len() as Val - 1;
        insts.push(Inst { op, out: vec![v] });
        v
    };
    let to = |block: Block| To { block, args: vec![] };
    let begin = func.blocks.len() as Block;

    // As if only the first ones had been counted
    let mut insts = vec![];
    let kinds = &mut func.kinds;
    let context = make(kinds, &mut insts, Op::Context, Kind::Addr);
    let left = make(kinds, &mut insts, Op::Load(Mem::Int, context, abi::LEFT), Kind::Int);
    let n = make(kinds, &mut insts, Op::Int(i64::from(more)), Kind::Int);
    let before = make(kinds, &mut insts, Op::Bin(IntOp::Add, left, n), Kind::Int);
    insts.push(Inst { op: Op::Store(Mem::Int, context, abi::LEFT, before), out: vec![] });
    let zero = make(kinds, &mut insts, Op::Int(0), Kind::Int);
    let over = make(kinds, &mut insts, Op::Cmp(Cmp::Lt, before, zero), Kind::Bool);
    func.blocks.push(Code { params: vec![], insts, end: End::Branch(over, to(bad.look), to(begin + 1)), cold: true });

    // Then the others, each for itself
    for (i, c) in rest.iter().enumerate() {
        let here = begin + 1 + 2 * i as Block;
        let after = if i + 1 == rest.len() { first.next } else { here + 2 };
        let kinds = &mut func.kinds;
        let mut insts = vec![];
        let over = make(kinds, &mut insts, Op::Step(c.steps), Kind::Bool);
        func.blocks.push(Code { params: vec![], insts, end: End::Branch(over, to(here + 1), to(after)), cold: true });
        let mut insts = vec![];
        let n = make(kinds, &mut insts, Op::Int(i64::from(c.steps)), Kind::Int);
        let site = make(kinds, &mut insts, Op::Int(c.site), Kind::Int);
        let status = make(kinds, &mut insts, Op::Rt(look, vec![n, site]), Kind::Int);
        let zero = make(kinds, &mut insts, Op::Int(0), Kind::Int);
        let is_bad = make(kinds, &mut insts, Op::Cmp(Cmp::Ne, status, zero), Kind::Bool);
        func.blocks.push(Code { params: vec![], insts, end: End::Branch(is_bad, bad.out.clone(), to(after)), cold: true });
    }
    func.blocks[bad.back as usize].end.change_ways(&mut |way| {
        if way.block == first.next {
            way.block = begin + 1;
        }
    });
    let block = &mut func.blocks[first.block as usize];
    if let Some(Inst { op: Op::Step(n), .. }) = block.insts.last_mut() {
        *n += more;
    }
    block.end.change_ways(&mut |way| {
        if way.block == bad.look {
            way.block = begin;
        }
    });
}
