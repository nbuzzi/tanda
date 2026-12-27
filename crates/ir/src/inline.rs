//! Small functions become a part of whoever calls them.
//!
//! ```text
//! b4: s, r = call f1(a)          b4: the code of f1, with a for its parameter
//!     leave                          its `ret 0, x`:  jump b9(x)       its `ret 1, 0`:  jump b10
//!     c = ne s, 0          ──>   b9(r): leave; jump b5
//!     br c, b2, b5               b10 cold: leave; jump b2
//! ```
//!
//! `step` before the call, and `enter` and `leave` around it, stay as they are. So the steps are the same, and so are the call that is too
//! deep and the place of every error, which is a constant in the code.
use crate::flow::Flow;
use crate::*;

/// How far this goes. The numbers are about instructions that run often.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    /// A function that is not larger than this is small.
    pub small: usize,
    /// By how much a function may grow, beside twice its own size
    pub growth: usize,
    /// How many times a function may be in itself, one inside of the other
    pub itself: usize,
}

impl Default for Sizes {
    fn default() -> Sizes {
        Sizes { small: 45, growth: 300, itself: 2 }
    }
}

pub fn inline(module: &mut Module, sizes: Sizes) {
    let order = callees_first(module);
    let mut taken = vec![false; module.funcs.len()];
    for inst in module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts) {
        if let Op::Func(f) = inst.op {
            taken[f as usize] = true;
        }
    }
    let mut ready: Vec<Option<Callee>> = module.funcs.iter().map(|_| None).collect();
    let mut done = vec![false; module.funcs.len()];
    for at in order {
        let i = at as usize;
        let calls_itself = calls(&module.funcs[i]).any(|f| f == at);
        // The code of a function value does not own its first parameter.
        let itself = if taken[i] { None } else { Callee::of(&module.funcs[i], sizes.small) };
        let mut func = std::mem::take(&mut module.funcs[i]);
        let own = size(&func);
        let (mut now, most) = (own, 2 * own + sizes.growth);
        // The body that is in itself has its calls to itself twice as often each time.
        for _ in 0..sizes.itself {
            let find = |f: u32| match (f == at, done[f as usize]) {
                (true, _) => itself.as_ref(),
                (_, true) => ready[f as usize].as_ref(),
                // One of several functions that call each other
                (_, false) => None,
            };
            if !once(&mut func, &find, &mut now, most) {
                break;
            }
        }
        crate::tidy::fold(&mut func);
        done[i] = true;
        if !calls_itself && !taken[i] {
            ready[i] = Callee::of(&func, sizes.small);
        }
        module.funcs[i] = func;
    }
    forget(module, &taken);
}

fn calls(func: &Func) -> impl Iterator<Item = u32> + '_ {
    func.blocks.iter().flat_map(|b| &b.insts).filter_map(|inst| match inst.op {
        Op::Call(f, _) => Some(f),
        _ => None,
    })
}

/// Every function, after those that it calls, as far as that is possible
fn callees_first(module: &Module) -> Vec<u32> {
    let to: Vec<Vec<u32>> = module.funcs.iter().map(|f| calls(f).collect()).collect();
    let mut seen = vec![false; to.len()];
    let mut order = vec![];
    for first in 0..to.len() as u32 {
        if std::mem::replace(&mut seen[first as usize], true) {
            continue;
        }
        let mut open = vec![(first, 0)];
        while let Some((f, next)) = open.last_mut() {
            match to[*f as usize].get(*next) {
                Some(callee) => {
                    *next += 1;
                    if !std::mem::replace(&mut seen[*callee as usize], true) {
                        open.push((*callee, 0));
                    }
                }
                None => {
                    order.push(*f);
                    open.pop();
                }
            }
        }
    }
    order
}

/// Nobody gets to a function any more that was put everywhere where it was called. It keeps its position, and has no code.
fn forget(module: &mut Module, taken: &[bool]) {
    let mut needed = taken.to_vec();
    let mut todo = module.exports.clone();
    todo.extend((0..taken.len() as u32).filter(|f| taken[*f as usize]));
    module.exports.iter().for_each(|f| needed[*f as usize] = true);
    while let Some(f) = todo.pop() {
        for callee in calls(&module.funcs[f as usize]) {
            if !std::mem::replace(&mut needed[callee as usize], true) {
                todo.push(callee);
            }
        }
    }
    for func in module.funcs.iter_mut().zip(needed).filter(|(_, needed)| !needed).map(|(f, _)| f) {
        func.kinds = func.params.clone();
        func.blocks = vec![Code { params: (0..func.params.len() as Val).collect(), insts: vec![], end: End::Trap, cold: false }];
    }
}

/// About how many instructions this becomes
fn cost(op: &Op) -> usize {
    match op {
        Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context | Op::Leave => 0,
        Op::Retain(_) | Op::Release(_) => 5,
        Op::Call(_, args) | Op::CallPtr(_, args, _) | Op::Rt(_, args) => 5 + args.len(),
        _ => 1,
    }
}

fn size(func: &Func) -> usize {
    func.blocks.iter().filter(|b| !b.cold).map(|b| b.insts.iter().map(|i| cost(&i.op)).sum::<usize>() + 1).sum()
}

/// A function that can be a part of others
struct Callee {
    func: Func,
    size: usize,
    /// For each block, what its `ret` says: whether all went well, when that is known
    status: Vec<Option<bool>>,
}

impl Callee {
    fn of(func: &Func, small: usize) -> Option<Callee> {
        let size = size(func);
        if size > small || func.blocks.len() > 4 * small {
            return None;
        }
        let flow = Flow::new(func);
        let mut place = vec![usize::MAX; func.blocks.len()];
        flow.order.iter().enumerate().for_each(|(i, b)| place[*b as usize] = i);
        let is_back = |b: &Block| func.blocks[*b as usize].end.to_blocks().iter().any(|to| place[*to as usize] <= place[*b as usize]);
        if flow.order.iter().any(is_back) {
            return None;
        }
        let numbers = numbers(func);
        let status: Vec<Option<bool>> = func
            .blocks
            .iter()
            .map(|b| match &b.end {
                End::Ret(values) => numbers[values[0] as usize].map(|n| n == 0),
                _ => None,
            })
            .collect();
        // Behind a status that is only known now, the other results would be null, and nobody could see it.
        let has_ptr = func.results.contains(&Kind::Ptr);
        let is_open = |(b, status): (&Code, &Option<bool>)| matches!(b.end, End::Ret(_)) && status.is_none();
        if has_ptr && func.blocks.iter().zip(&status).any(is_open) {
            return None;
        }
        Some(Callee { func: func.clone(), size, status })
    }
}

fn numbers(func: &Func) -> Vec<Option<i64>> {
    let mut numbers = vec![None; func.kinds.len()];
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        if let Op::Int(n) = inst.op {
            numbers[inst.out[0] as usize] = Some(n);
        }
    }
    numbers
}

/// Where one goes after a call
struct After {
    good: To,
    /// With an error
    bad: To,
}

/// Puts functions into this one, wherever they are called now. What comes in with them is for the next time.
fn once<'c>(func: &mut Func, find: &dyn Fn(u32) -> Option<&'c Callee>, now: &mut usize, most: usize) -> bool {
    let mut places: Vec<(Block, usize, &Callee)> = vec![];
    for (b, block) in func.blocks.iter().enumerate().filter(|(_, b)| !b.cold) {
        // The last one of a block first, because what follows a call goes into another block.
        for (i, inst) in block.insts.iter().enumerate().rev() {
            if let Op::Call(f, _) = inst.op {
                if let Some(callee) = find(f).filter(|c| *now + c.size <= most) {
                    *now += callee.size;
                    places.push((b as Block, i, callee));
                }
            }
        }
    }
    if places.is_empty() {
        return false;
    }
    let flow = Flow::new(func);
    let numbers = numbers(func);
    let mut used: Vec<Vec<Block>> = vec![vec![]; func.kinds.len()];
    for (b, block) in func.blocks.iter().enumerate() {
        let mut note = |v: Val| {
            if used[v as usize].last() != Some(&(b as Block)) {
                used[v as usize].push(b as Block);
            }
        };
        block.insts.iter().for_each(|inst| inst.op.uses(&mut note));
        block.end.uses(&mut note);
    }
    let blocks = func.blocks.len();
    // For each block that was there, those that came in and stand after it
    let mut behind: Vec<Vec<Block>> = vec![vec![]; blocks];
    let mut before = None;
    let mut any = false;
    for (b, i, callee) in places {
        // Only the last call of a block has the end that was there before.
        let after = if before == Some(b) { None } else { after(func, &flow, &numbers, &used, b, i) };
        if crosses(func, b, i)
            || (after.is_none() && func.blocks[b as usize].insts[i].out.iter().any(|v| func.kinds[*v as usize] == Kind::Ptr))
        {
            continue;
        }
        let new = put(func, b, i, callee, after);
        behind[b as usize].splice(0..0, new);
        before = Some(b);
        any = true;
    }
    if any {
        sort(func, behind);
    }
    any
}

/// Whether an address that was made before the call is used by it or after it. It may not be used in another block.
fn crosses(func: &Func, b: Block, i: usize) -> bool {
    let block = &func.blocks[b as usize];
    let is_near = |inst: &&Inst| matches!(inst.op, Op::Item { .. } | Op::Offset(..));
    let near: Vec<Val> = block.insts[..i].iter().filter(is_near).map(|inst| inst.out[0]).collect();
    if near.is_empty() {
        return false;
    }
    let mut found = false;
    let mut look = |v: Val| found |= near.contains(&v);
    block.insts[i..].iter().for_each(|inst| inst.op.uses(&mut look));
    block.end.uses(&mut look);
    found
}

/// Where the program goes after a call, when nothing stands between it and the question whether there was an error.
fn after(func: &Func, flow: &Flow, numbers: &[Option<i64>], used: &[Vec<Block>], b: Block, i: usize) -> Option<After> {
    let block = &func.blocks[b as usize];
    let (status, results) = block.insts[i].out.split_first()?;
    let End::Branch(when, yes, no) = &block.end else { return None };
    let (last, rest) = block.insts[i + 1..].split_last()?;
    if last.out != [*when] || !rest.iter().all(|inst| matches!(inst.op, Op::Leave | Op::Int(_))) {
        return None;
    }
    let (good, bad) = match last.op {
        Op::Cmp(Cmp::Eq, s, zero) if s == *status && numbers[zero as usize] == Some(0) => (yes, no),
        Op::Cmp(Cmp::Ne, s, zero) if s == *status && numbers[zero as usize] == Some(0) => (no, yes),
        _ => return None,
    };
    // What the call and the operations behind it make is there only on the good way from now on.
    let only_good = |v: &Val| !bad.args.contains(v) && used[*v as usize].iter().all(|u| *u == b || flow.dominates(good.block, *u));
    let comes_in = |p: &Block| *p == b || flow.dominates(good.block, *p);
    let made = rest.iter().flat_map(|inst| &inst.out);
    let fits = good.block != bad.block
        && used[*status as usize] == [b]
        && used[*when as usize] == [b]
        && !good.args.contains(when)
        && !good.args.contains(status)
        && !bad.args.contains(when)
        && !bad.args.contains(status)
        && flow.before[good.block as usize].iter().all(comes_in)
        && results.iter().chain(made).all(only_good);
    fits.then(|| After { good: good.clone(), bad: bad.clone() })
}

/// Puts the function where it is called, and gives the blocks that are new.
fn put(func: &mut Func, b: Block, i: usize, callee: &Callee, after: Option<After>) -> Vec<Block> {
    let first = func.blocks.len() as Block;
    let from = &callee.func;
    let block = &mut func.blocks[b as usize];
    let mut tail = block.insts.split_off(i);
    let call = tail.remove(0);
    let Op::Call(_, args) = call.op else { unreachable!("only calls are looked for") };
    let end = std::mem::replace(&mut block.end, End::Trap);

    // Values: the parameters are the arguments, and all others are new.
    let mut name: Vec<Val> = vec![Val::MAX; from.kinds.len()];
    from.blocks[0].params.iter().zip(&args).for_each(|(p, a)| name[*p as usize] = *a);
    for (v, kind) in from.kinds.iter().enumerate().filter(|(v, _)| name[*v] == Val::MAX).collect::<Vec<_>>() {
        name[v] = func.kinds.len() as Val;
        func.kinds.push(*kind);
    }
    // Its first block goes on where the call was, and the others are new ones.
    let good = first + from.blocks.len() as Block - 1;
    let bad = good + 1;
    let place = |to: Block| first + to - 1;
    for (at, code) in from.blocks.iter().enumerate() {
        let mut insts = code.insts.clone();
        for inst in &mut insts {
            inst.op.change(&mut |v| *v = name[*v as usize]);
            inst.out.iter_mut().for_each(|v| *v = name[*v as usize]);
        }
        let mut end = code.end.clone();
        end.change(&mut |v| *v = name[*v as usize]);
        end.change_ways(&mut |to| to.block = place(to.block));
        if let End::Ret(values) = &end {
            let results = values[1..].to_vec();
            end = match (&after, callee.status[at]) {
                (None, _) => End::Jump(To { block: good, args: values.clone() }),
                (Some(_), Some(true)) => End::Jump(To { block: good, args: results }),
                (Some(_), Some(false)) => End::Jump(To { block: bad, args: vec![] }),
                (Some(_), None) => {
                    let (zero, is_bad) = (func.kinds.len() as Val, func.kinds.len() as Val + 1);
                    func.kinds.extend([Kind::Int, Kind::Bool]);
                    insts.push(Inst { op: Op::Int(0), out: vec![zero] });
                    insts.push(Inst { op: Op::Cmp(Cmp::Ne, values[0], zero), out: vec![is_bad] });
                    End::Branch(is_bad, To { block: bad, args: vec![] }, To { block: good, args: results })
                }
            };
        }
        if at == 0 {
            let block = &mut func.blocks[b as usize];
            block.insts.extend(insts);
            block.end = end;
        } else {
            let params = code.params.iter().map(|p| name[*p as usize]).collect();
            func.blocks.push(Code { params, insts, end, cold: code.cold });
        }
    }
    let Some(After { good: to_good, bad: to_bad }) = after else {
        func.blocks.push(Code { params: call.out, insts: tail, end, cold: false });
        return (first..=good).collect();
    };
    // The comparison is not asked any more.
    tail.pop();
    let mut again = tail.clone();
    let mut to_bad = to_bad;
    for inst in &mut again {
        for v in &mut inst.out {
            let new = func.kinds.len() as Val;
            func.kinds.push(func.kinds[*v as usize]);
            to_bad.args.iter_mut().filter(|a| *a == v).for_each(|a| *a = new);
            *v = new;
        }
    }
    func.blocks.push(Code { params: call.out[1..].to_vec(), insts: tail, end: End::Jump(to_good), cold: false });
    func.blocks.push(Code { params: vec![], insts: again, end: End::Jump(to_bad), cold: true });
    (first..=bad).collect()
}

/// Puts the new blocks behind those that they came from.
fn sort(func: &mut Func, behind: Vec<Vec<Block>>) {
    let order: Vec<Block> = behind.into_iter().enumerate().flat_map(|(b, new)| std::iter::once(b as Block).chain(new)).collect();
    let mut place = vec![0; func.blocks.len()];
    order.iter().enumerate().for_each(|(i, b)| place[*b as usize] = i as Block);
    let mut blocks: Vec<Option<Code>> = std::mem::take(&mut func.blocks).into_iter().map(Some).collect();
    for b in order {
        let mut block = blocks[b as usize].take().expect("each block once");
        block.end.change_ways(&mut |to| to.block = place[to.block as usize]);
        func.blocks.push(block);
    }
}
