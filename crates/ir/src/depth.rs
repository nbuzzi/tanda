//! Which calls can never be too deep: an `enter` that says so for sure is not asked.
//!
//! At each place a number of calls inside of each other is known to be allowed, counted from the beginning of the function: as many as an
//! `enter` on every way to it found, or as were known to be left where the function was called. `enter` and `leave` stay, because they
//! say how deep a call is.
use crate::flow::Flow;
use crate::*;

/// As many as anybody wants
const ALL: i64 = i64::MAX;

/// `limit` is how many calls inside of each other the run allows. Without it, nothing is known at the beginning of a function. That is also
/// for a run whose stack may end before: `enter` looks at the stack too, and only within one function that is always the same.
pub fn known(module: &mut Module, limit: Option<usize>) {
    let count = module.funcs.len();
    let mut asked = vec![false; count];
    let mut callers = vec![0usize; count];
    for inst in module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts) {
        match inst.op {
            Op::Func(f) => asked[f as usize] = true,
            Op::Call(f, _) => callers[f as usize] += 1,
            _ => {}
        }
    }
    module.exports.iter().skip(1).for_each(|f| asked[*f as usize] = true);
    // What is allowed at the beginning of each function. One that calls itself, on whatever way, always has a caller that was not looked at.
    let mut from: Vec<i64> = asked.iter().map(|asked| if *asked { 0 } else { ALL }).collect();
    match (module.exports.first(), limit) {
        (Some(main), Some(limit)) if callers[*main as usize] == 0 && !asked[*main as usize] => {
            from[*main as usize] = i64::try_from(limit).unwrap_or(ALL);
        }
        (Some(main), _) => from[*main as usize] = 0,
        _ => {}
    }
    let mut todo: Vec<usize> = (0..count).filter(|f| callers[*f] == 0).collect();
    let mut done = vec![false; count];
    let mut next = 0;
    loop {
        // Those that call each other come last.
        let Some(f) = todo.pop().or_else(|| {
            while next < count && done[next] {
                next += 1;
            }
            (next < count).then_some(next)
        }) else {
            break;
        };
        if std::mem::replace(&mut done[f], true) {
            continue;
        }
        let first = if callers[f] > 0 || limit.is_none() { 0 } else { from[f] };
        within(&mut module.funcs[f], first, &mut |callee, allowed| {
            let callee = callee as usize;
            from[callee] = from[callee].min(allowed);
            callers[callee] -= 1;
            if callers[callee] == 0 {
                todo.push(callee);
            }
        });
    }
}

/// Looks at one function, and tells for each of its calls how many more are allowed inside of it.
fn within(func: &mut Func, first: i64, call: &mut dyn FnMut(u32, i64)) {
    let flow = Flow::new(func);
    // For each block, how many `enter` are open, and how many are known to be allowed
    let mut open = vec![0i64; func.blocks.len()];
    let mut allowed = vec![ALL; func.blocks.len()];
    allowed[0] = first;
    let mut again = true;
    while again {
        again = false;
        for b in &flow.order {
            let block = &func.blocks[*b as usize];
            let (mut now, known) = (open[*b as usize], allowed[*b as usize]);
            let mut last = None;
            for inst in &block.insts {
                match inst.op {
                    Op::Enter => {
                        now += 1;
                        last = Some((inst.out[0], now));
                    }
                    Op::Leave => now -= 1,
                    _ => {}
                }
            }
            let mut tell = |to: Block, known: i64| {
                open[to as usize] = now;
                if known < allowed[to as usize] {
                    allowed[to as usize] = known;
                    again = true;
                }
            };
            match (&block.end, last) {
                (End::Branch(when, deep, on), Some((v, level))) if v == *when && deep.block != on.block => {
                    tell(deep.block, known);
                    tell(on.block, known.max(level));
                }
                (end, _) => end.ways(&mut |to| tell(to.block, known)),
            }
        }
    }
    for (b, block) in func.blocks.iter_mut().enumerate() {
        let (mut now, known) = (open[b], allowed[b]);
        let mut last = None;
        for inst in &block.insts {
            match inst.op {
                Op::Enter => {
                    now += 1;
                    last = Some((inst.out[0], now));
                }
                Op::Leave => now -= 1,
                Op::Call(f, _) => {
                    // A call that does not count may stand where nothing was asked.
                    let left = if known == ALL { ALL } else { (known - now).max(0) };
                    call(f, if flow.reached(b as Block) { left } else { ALL });
                }
                _ => {}
            }
        }
        if let (End::Branch(when, _, on), Some((v, level))) = (&block.end, last) {
            if v == *when && level <= known {
                block.end = End::Jump(on.clone());
            }
        }
    }
}
