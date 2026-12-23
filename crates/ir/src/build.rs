//! Writes a function block by block. It keeps the types right and gives the numbers, nothing else: `verify` says whether the result holds.
use crate::*;

/// The function under construction. `block` is where the next instruction goes.
pub struct Builder {
    pub func: Func,
    pub block: Block,
    /// Which blocks have their end
    ended: Vec<bool>,
}

impl Builder {
    /// Begins in block 0, whose parameters are those of the function.
    pub fn new(name: &str, params: &[Type], results: &[Type], fails: bool) -> Builder {
        let func = Func { name: name.to_string(), results: results.to_vec(), fails, ..Func::default() };
        let mut b = Builder { func, block: 0, ended: vec![] };
        b.new_block(params);
        b
    }

    pub fn new_block(&mut self, params: &[Type]) -> Block {
        let params = params.iter().map(|ty| self.func.value(*ty)).collect();
        self.func.blocks.push(BlockData { params, ..BlockData::default() });
        self.ended.push(false);
        self.func.blocks.len() as Block - 1
    }

    pub fn cold_block(&mut self, params: &[Type]) -> Block {
        let block = self.new_block(params);
        self.func.blocks[block as usize].cold = true;
        block
    }

    pub fn param(&self, block: Block, i: usize) -> Val {
        self.func.blocks[block as usize].params[i]
    }

    pub fn slot(&mut self, bytes: u32) -> u32 {
        self.func.slots.push(bytes);
        self.func.slots.len() as u32 - 1
    }

    /// Adds an instruction and gives its first result. `outs` are the types of its results, as `Module::outs` says them.
    pub fn emit(&mut self, op: Op, outs: &[Type]) -> Val {
        let out = if outs.is_empty() { NONE } else { self.func.values.len() as Val };
        self.func.values.extend(outs);
        self.func.blocks[self.block as usize].insts.push(Inst { op, out, outs: outs.len() as u32 });
        out
    }

    /// An instruction whose results do not depend on the module, which is every one but the calls.
    pub fn op(&mut self, op: Op) -> Val {
        let outs = Module::default().outs(&op).expect("not a call");
        self.emit(op, &outs)
    }

    pub fn int(&mut self, x: i64) -> Val {
        self.op(Op::Int(x))
    }
    pub fn float(&mut self, x: f64) -> Val {
        self.op(Op::Float(x.to_bits()))
    }
    pub fn load(&mut self, mem: Mem, base: Val, at: i32) -> Val {
        self.op(Op::Load { mem, base, at })
    }
    pub fn store(&mut self, mem: Mem, base: Val, at: i32, value: Val) {
        self.op(Op::Store { mem, base, at, value });
    }

    /// Whether the present block has its end already, so that nothing can be added.
    pub fn done(&self) -> bool {
        self.ended[self.block as usize]
    }
    pub fn end(&mut self, end: End) {
        self.func.blocks[self.block as usize].end = end;
        self.ended[self.block as usize] = true;
    }
    pub fn jump(&mut self, block: Block, args: &[Val]) {
        self.end(End::Jump(Target { block, args: args.to_vec() }));
    }
    /// Without arguments. For a branch that hands something over, use `end`.
    pub fn branch(&mut self, cond: Val, yes: Block, no: Block) {
        let to = |block| Target { block, args: vec![] };
        self.end(End::Branch { cond, yes: to(yes), no: to(no) });
    }
    /// Goes to `bad` when the condition is true, and goes on in a new block when not.
    pub fn leave_if(&mut self, bad: Val, to: Block) {
        let next = self.new_block(&[]);
        self.branch(bad, to, next);
        self.block = next;
    }
}
