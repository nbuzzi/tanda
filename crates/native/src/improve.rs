//! What happens to a module between `lower` and whoever runs it: the same program with fewer calls and fewer questions.
use crate::stack::ENOUGH;
use tanda_ir::abi::STACK_ROOM;
use tanda_ir::inline::Sizes;
use tanda_ir::Module;

/// `limit` is the one of calls inside of each other. The answer says what the code generator may count on in a run with this limit.
pub fn improve(module: &mut Module, limit: usize) -> tanda_x64::Options {
    improve_with(module, limit).0
}

/// Like `improve`, and also says how many bytes of stack the run may need at most (clipped above `ENOUGH`).
pub(crate) fn improve_with(module: &mut Module, limit: usize) -> (tanda_x64::Options, usize) {
    let mut need = ENOUGH.saturating_add(1);
    let mut enough_stack = false;
    tanda_ir::improve(module, Sizes::default(), |module| {
        need = stack_need(module, limit);
        enough_stack = need <= ENOUGH;
        enough_stack.then_some(limit)
    });
    (tanda_x64::Options { enough_stack }, need)
}

/// Upper bound on stack bytes for `module` with call depth `limit`, including runtime margin.
fn stack_need(module: &Module, limit: usize) -> usize {
    // A value has at most a place in the frame and one more where it is saved, and a few get a second name later. Then there are saved registers, and the address to go back to.
    let frame = |f: &tanda_ir::Func| 24 * f.kinds.len() + 64;
    let margin = 2 * STACK_ROOM;
    let Some(&main_id) = module.exports.first() else {
        return margin;
    };
    let main_idx = main_id as usize;
    let has_indirect = module.exports.len() > 1
        || module
            .funcs
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i.op, tanda_ir::Op::CallPtr(..) | tanda_ir::Op::Func(_)));
    if !has_indirect {
        // Try exact DAG longest path first (no recursion, no indirect calls).
        // State: 0 = unvisited, 1 = visiting (cycle), 2 = done.
        fn dfs(
            module: &Module,
            frame: &impl Fn(&tanda_ir::Func) -> usize,
            id: usize,
            state: &mut [u8],
            memo: &mut [usize],
        ) -> Option<usize> {
            match state[id] {
                2 => return Some(memo[id]),
                1 => return None,
                _ => {}
            }
            state[id] = 1;
            let mut deepest = 0usize;
            for inst in module.funcs[id].blocks.iter().flat_map(|b| &b.insts) {
                if let tanda_ir::Op::Call(callee, _) = inst.op {
                    deepest = deepest.max(dfs(module, frame, callee as usize, state, memo)?);
                }
            }
            let total = frame(&module.funcs[id]).saturating_add(deepest);
            memo[id] = total;
            state[id] = 2;
            Some(total)
        }
        let mut state = vec![0u8; module.funcs.len()];
        let mut memo = vec![0usize; module.funcs.len()];
        if let Some(exact) = dfs(module, &frame, main_idx, &mut state, &mut memo) {
            return exact.saturating_add(margin);
        }
    }
    let main = frame(&module.funcs[main_idx]);
    let calls_main = |inst: &tanda_ir::Inst| matches!(inst.op, tanda_ir::Op::Call(f, _) if f == main_id);
    let others = module.funcs.iter().enumerate().filter(|(i, _)| *i != main_idx);
    let mut most = others.map(|(_, f)| frame(f)).max().unwrap_or(0);
    if module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts).any(calls_main) {
        most = most.max(main);
    }
    // A named function that is used as a value has a small one around it, which calls it without counting.
    let calls = limit.saturating_mul(2).saturating_add(2);
    calls.saturating_mul(most).saturating_add(main).saturating_add(margin)
}
