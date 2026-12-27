//! What happens to a module between `lower` and whoever runs it: the same program with fewer calls and fewer questions.
use crate::stack::ENOUGH;
use tanda_ir::abi::STACK_ROOM;
use tanda_ir::inline::Sizes;
use tanda_ir::Module;

/// `limit` is the one of calls inside of each other. The answer says what the code generator may count on in a run with this limit.
pub fn improve(module: &mut Module, limit: usize) -> tanda_x64::Options {
    let mut enough_stack = false;
    tanda_ir::improve(module, Sizes::default(), |module| {
        enough_stack = fits(module, limit);
        enough_stack.then_some(limit)
    });
    tanda_x64::Options { enough_stack }
}

/// Whether the stack is large enough for any calls that the limit allows, so that nobody has to look at it.
fn fits(module: &Module, limit: usize) -> bool {
    // A value has at most a place in the frame and one more where it is saved, and a few get a second name later. Then there are saved registers, and the address to go back to.
    let frame = |f: &tanda_ir::Func| 24 * f.kinds.len() + 64;
    let main = module.exports.first().map_or(0, |f| frame(&module.funcs[*f as usize]));
    let calls_main = |inst: &tanda_ir::Inst| matches!(inst.op, tanda_ir::Op::Call(f, _) if Some(&f) == module.exports.first());
    let others = module.funcs.iter().enumerate().filter(|(i, _)| Some(&(*i as u32)) != module.exports.first());
    let mut most = others.map(|(_, f)| frame(f)).max().unwrap_or(0);
    if module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts).any(calls_main) {
        most = most.max(main);
    }
    // A named function that is used as a value has a small one around it, which calls it without counting.
    let calls = limit.saturating_mul(2).saturating_add(2);
    calls.saturating_mul(most).saturating_add(main) <= ENOUGH - 2 * STACK_ROOM
}
