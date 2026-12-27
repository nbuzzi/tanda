//! One function: from its instructions and the places of its values to bytes.
//!
//! r10, r11, xmm14 and xmm15 are free within one instruction, and hold nothing between two. A value that is used for the last time may
//! be in the same register as the result, so nothing is written to the result while an operand is still to be read.
use crate::divide::{by_constant, Divide};
use crate::enc::*;
use crate::info::{bits, calls, folded, whole, How, Info, Loc, Src, ONCE};
use crate::moves::in_order;
use crate::regs::{area, between, runtime, Regs, ARGS, RESULTS, RT_ARGS, RT_RESULTS};
use crate::{Constants, Options};
use tanda_ir::{abi, Block, Cmp, End, FloatCmp, FloatOp, Func, IntOp, Kind, Mem, Module, One, Op, OverOp, To, Val};

/// Floats that no value lives in
const X14: Reg = 14;
const X15: Reg = 15;

const PAGE: i32 = 4096;

/// What the flags have to say for a Bool to be true
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Test {
    Always(bool),
    Cc(Cc),
    /// Of two floats: equal, and none of them NaN. Two flags have to be looked at.
    Equal,
    Differ,
    /// The first half of `enter` is done: less is too deep, and otherwise the stack is looked at.
    Deep,
}

/// What is written after the rest of the function
enum Late {
    /// Frees the block of `release`, and goes back
    Free { from: Label, back: Label, block: Src, saves: Vec<(Loc, Loc)> },
    /// Gives values to the parameters of a block, and goes there
    Way { from: Label, moves: Vec<(Loc, Src)>, to: Block },
}

/// What a function is written from
pub struct Work<'a> {
    pub module: &'a Module,
    pub func: &'a Func,
    pub info: &'a Info,
    pub regs: &'a Regs,
    /// For each block: it runs before there is a frame.
    pub bare: &'a [bool],
    pub options: Options,
}

struct Emit<'a> {
    module: &'a Module,
    func: &'a Func,
    info: &'a Info,
    regs: &'a Regs,
    bare: &'a [bool],
    options: Options,
    asm: &'a mut Asm,
    constants: &'a mut Constants,
    /// Of each block
    labels: Vec<Label>,
    /// Where one ends up who jumps to a block: further, when it does nothing but jump.
    goto: Vec<Block>,
    /// The block that is written after this one
    next: Option<Block>,
    /// How many calls were written
    call: usize,
    flags: Option<Test>,
    /// The status of the call that was just written: the flags say whether it is 0, until anything else is written.
    status: Option<Val>,
    /// How many `enter` are open. r14 only has them while something is called.
    open: i32,
    late: Vec<Late>,
    frame: i32,
}

/// Writes the function, and gives the place of each of its blocks.
pub fn function(work: Work, asm: &mut Asm, constants: &mut Constants) -> Vec<(u32, Block)> {
    let Work { module, func, info, regs, bare, options } = work;
    let labels = func.blocks.iter().map(|_| asm.label()).collect();
    // rsp is a multiple of 16 before the call that led here, and has to be at the next one.
    let pushed = 1 + regs.kept.len() as u32;
    let unused = if !regs.saves.is_empty() && (pushed + regs.slots) % 2 == 1 { 1 } else { 0 };
    let frame = 8 * (regs.slots + unused) as i32;
    let goto = (0..func.blocks.len() as u32).collect();
    let mut e = Emit {
        module,
        func,
        info,
        regs,
        bare,
        options,
        asm,
        constants,
        labels,
        goto,
        next: None,
        call: 0,
        flags: None,
        status: None,
        open: 0,
        late: Vec::new(),
        frame,
    };
    e.shortcuts();
    e.enter();
    let written: Vec<Block> = info.order.iter().copied().filter(|b| *b == 0 || e.goto[*b as usize] == *b).collect();
    let mut position = vec![u32::MAX; func.blocks.len()];
    for (i, b) in written.iter().enumerate() {
        position[*b as usize] = i as u32;
    }
    let mut places = Vec::new();
    for (i, b) in written.iter().enumerate() {
        e.next = written.get(i + 1).copied();
        let is_loop = info.weight[*b as usize] > ONCE && {
            let is_behind = |p: &Block| info.hot[*p as usize] && position[*p as usize] != u32::MAX && position[*p as usize] >= i as u32;
            info.preds[*b as usize].iter().any(is_behind)
        };
        if is_loop {
            e.asm.align(16);
        }
        e.asm.here(e.labels[*b as usize]);
        places.push((e.asm.at(), *b));
        e.block(*b);
    }
    e.next = None;
    for late in std::mem::take(&mut e.late) {
        e.late(late);
    }
    places
}

impl Emit<'_> {
    /// Finds the blocks that do nothing but jump on.
    fn shortcuts(&mut self) {
        let func = self.func;
        let next: Vec<Option<Block>> = (0..func.blocks.len() as u32)
            .map(|b| match &func.blocks[b as usize].end {
                End::Jump(to)
                    if !self.info.preds[b as usize].is_empty()
                        && self.bare[b as usize] == self.bare[to.block as usize]
                        && (0..func.blocks[b as usize].insts.len()).all(|i| self.info.is_silent(func, b, i))
                        && self.edge(to).is_empty() =>
                {
                    Some(to.block)
                }
                _ => None,
            })
            .collect();
        for b in 0..func.blocks.len() as u32 {
            let (mut at, mut hops) = (b, 0);
            while let Some(to) = next[at as usize] {
                at = to;
                hops += 1;
                if hops > func.blocks.len() {
                    // Blocks that jump around in a circle have to stay.
                    at = b;
                    break;
                }
            }
            self.goto[b as usize] = at;
        }
    }

    fn enter(&mut self) {
        if !self.bare[0] {
            self.begin();
        }
        let from = between(self.func.params.iter().copied(), &ARGS);
        let params = &self.func.blocks[0].params;
        let moves: Vec<_> = params.iter().zip(from).filter_map(|(p, from)| Some((self.out(*p)?, Src::Loc(from)))).collect();
        self.moves(&moves);
    }

    /// Makes the frame.
    fn begin(&mut self) {
        for r in &self.regs.kept {
            self.asm.push(*r);
        }
        // The system gives the stack more memory only when the pages are touched one after another.
        let mut left = self.frame;
        while left >= PAGE {
            self.asm.alu_imm(Alu::Sub, Rm::Reg(RSP), PAGE);
            self.asm.alu_imm(Alu::Or, Rm::At(RSP, 0), 0);
            left -= PAGE;
        }
        if left > 0 {
            self.asm.alu_imm(Alu::Sub, Rm::Reg(RSP), left);
        }
    }

    /// Gives the frame back.
    fn leave(&mut self) {
        if self.frame > 0 {
            self.asm.alu_imm(Alu::Add, Rm::Reg(RSP), self.frame);
        }
        for r in self.regs.kept.iter().rev() {
            self.asm.pop(*r);
        }
    }

    fn block(&mut self, b: Block) {
        let func = self.func;
        let code = &func.blocks[b as usize];
        self.open = self.info.open[b as usize];
        self.status = None;
        for (i, inst) in code.insts.iter().enumerate() {
            if !self.info.is_silent(func, b, i) {
                self.status = None;
                self.inst(&inst.op, &inst.out);
            }
            self.open += i32::from(inst.op == Op::Enter) - i32::from(inst.op == Op::Leave);
        }
        match &code.end {
            End::Jump(to) => {
                let moves = self.edge(to);
                if self.bare[b as usize] && !self.bare[to.block as usize] {
                    // Nothing comes from the frame yet, and something may go there.
                    self.begin();
                }
                self.go(&moves, to.block);
            }
            End::Branch(c, a, b) => self.branch(*c, a, b),
            End::Switch(v, cases, other) => self.switch(*v, cases, other),
            End::Ret(values) => {
                let places = between(func.results.iter().copied(), &RESULTS);
                let mut moves: Vec<_> = values.iter().zip(places).map(|(v, to)| (to, self.src(*v))).collect();
                let is_known = moves[0].1 == Src::Int(0);
                if is_known {
                    moves.remove(0);
                }
                self.moves(&moves);
                if !self.bare[b as usize] {
                    self.leave();
                }
                // Whoever called finds in the flags whether the status is 0.
                if is_known {
                    self.asm.zero(RAX);
                } else {
                    self.asm.test(RAX, RAX);
                }
                self.asm.ret();
            }
            End::Trap => self.asm.trap(),
        }
        debug_assert!(self.flags.is_none());
    }

    fn late(&mut self, late: Late) {
        match late {
            Late::Free { from, back, block, saves } => {
                self.asm.here(from);
                for (loc, to) in &saves {
                    self.copy(*to, Src::Loc(*loc));
                }
                self.copy(Loc::Reg(RSI), block);
                self.copy(Loc::Reg(RDI), Src::Loc(Loc::Reg(R15)));
                self.call_runtime(abi::find("free").unwrap());
                for (loc, to) in &saves {
                    self.copy(*loc, Src::Loc(*to));
                }
                self.asm.jmp(back);
            }
            Late::Way { from, moves, to } => {
                self.asm.here(from);
                self.go(&moves, to);
            }
        }
    }

    // Values

    fn src(&self, v: Val) -> Src {
        match self.info.how[v as usize] {
            How::Const(src) => src,
            How::Place => Src::Loc(self.regs.at[v as usize]),
            how => unreachable!("v{v} is {how:?} and has no place"),
        }
    }
    /// The place of a result, when anybody needs it
    fn out(&self, v: Val) -> Option<Loc> {
        (self.info.how[v as usize] == How::Place).then(|| self.regs.at[v as usize])
    }
    fn whole(&self, v: Val) -> Option<i64> {
        whole(self.func, self.info, v)
    }
    fn small(&self, v: Val) -> Option<i32> {
        match self.info.how[v as usize] {
            How::Const(Src::Int(n)) => i32::try_from(n).ok(),
            _ => None,
        }
    }
    fn is_at(&self, v: Val, loc: Loc) -> bool {
        self.info.how[v as usize] == How::Place && self.regs.at[v as usize] == loc
    }
    fn is_whole(&self, v: Val) -> bool {
        self.func.kinds[v as usize] != Kind::Float
    }

    /// A register with the value: its own, or `spare`. Leaves the flags alone, as everything here does.
    fn reg(&mut self, v: Val, spare: Reg) -> Reg {
        match self.src(v) {
            Src::Loc(Loc::Reg(r)) => r,
            src => {
                self.copy(Loc::Reg(spare), src);
                spare
            }
        }
    }
    /// The value where it is, or in `spare` when it is nowhere
    fn rm(&mut self, v: Val, spare: Reg) -> Rm {
        match self.src(v) {
            Src::Loc(Loc::At(base, disp)) => Rm::At(base, disp),
            _ => Rm::Reg(self.reg(v, spare)),
        }
    }
    fn float(&mut self, v: Val, spare: Reg) -> Reg {
        match self.src(v) {
            Src::Loc(Loc::Xmm(r)) => r,
            src => {
                self.copy(Loc::Xmm(spare), src);
                spare
            }
        }
    }
    fn float_rm(&mut self, v: Val) -> Rm {
        match self.src(v) {
            Src::Loc(Loc::Xmm(r)) => Rm::Reg(r),
            Src::Loc(Loc::At(base, disp)) => Rm::At(base, disp),
            Src::Float(bits) => Rm::Const(self.constants.float(bits)),
            src => unreachable!("{src:?} is no float"),
        }
    }
    /// A register to make a result in, which `done` then brings to its place
    fn target(&self, out: Val, spare: Reg) -> Reg {
        match self.out(out) {
            Some(Loc::Reg(r) | Loc::Xmm(r)) => r,
            _ => spare,
        }
    }
    fn done(&mut self, out: Val, r: Reg) {
        if let Some(to) = self.out(out) {
            let from = if self.is_whole(out) { Loc::Reg(r) } else { Loc::Xmm(r) };
            self.copy(to, Src::Loc(from));
        }
    }

    /// Leaves the flags alone. Between two places in memory it goes through r10.
    fn copy(&mut self, to: Loc, from: Src) {
        if from == Src::Loc(to) {
            return;
        }
        match (to, from) {
            (Loc::Reg(to), Src::Loc(Loc::Reg(from))) => self.asm.mov(to, Rm::Reg(from)),
            (Loc::Reg(to), Src::Loc(Loc::Xmm(from))) => self.asm.bits_out(to, from),
            (Loc::Reg(to), Src::Loc(Loc::At(base, disp))) => self.asm.mov(to, Rm::At(base, disp)),
            (Loc::Reg(to), Src::Int(n)) => self.asm.imm(to, n),
            (Loc::Reg(to), Src::Float(bits)) => self.asm.imm(to, bits as i64),
            (Loc::Reg(to), Src::Static(s)) => {
                let at = self.constants.texts[s as usize];
                self.asm.lea(to, Rm::Const(at));
            }
            (Loc::Reg(to), Src::Func(f)) => self.asm.lea_func(to, f),
            (Loc::Xmm(to), Src::Loc(Loc::Reg(from))) => self.asm.bits_in(to, from),
            (Loc::Xmm(to), Src::Loc(Loc::Xmm(from))) => self.asm.fmov(to, Rm::Reg(from)),
            (Loc::Xmm(to), Src::Loc(Loc::At(base, disp))) => self.asm.fmov(to, Rm::At(base, disp)),
            (Loc::Xmm(to), Src::Float(0) | Src::Int(0)) => self.asm.xorps(to, Rm::Reg(to)),
            (Loc::Xmm(to), Src::Float(bits)) => {
                let at = self.constants.float(bits);
                self.asm.fmov(to, Rm::Const(at));
            }
            (Loc::Xmm(to), Src::Int(n)) => {
                let at = self.constants.float(n as u64);
                self.asm.fmov(to, Rm::Const(at));
            }
            (Loc::At(base, disp), Src::Loc(Loc::Reg(from))) => self.asm.store(Rm::At(base, disp), from),
            (Loc::At(base, disp), Src::Loc(Loc::Xmm(from))) => self.asm.fstore(Rm::At(base, disp), from),
            (Loc::At(base, disp), from) => {
                let n = match from {
                    Src::Int(n) => Some(n),
                    Src::Float(bits) => Some(bits as i64),
                    _ => None,
                };
                if let Some(n) = n.and_then(|n| i32::try_from(n).ok()) {
                    self.asm.store_imm(Rm::At(base, disp), n);
                } else {
                    self.copy(Loc::Reg(R10), from);
                    self.asm.store(Rm::At(base, disp), R10);
                }
            }
            (Loc::Xmm(_), Src::Static(_) | Src::Func(_)) => unreachable!("an address is no float"),
        }
    }

    /// All at the same time. The flags are lost.
    fn moves(&mut self, moves: &[(Loc, Src)]) {
        for (to, from) in in_order(moves) {
            match (to, from) {
                (Loc::Reg(r), Src::Int(0)) => self.asm.zero(r),
                _ => self.copy(to, from),
            }
        }
    }

    // Ways out of a block

    /// What the parameters of a block get
    fn edge(&self, to: &To) -> Vec<(Loc, Src)> {
        let params = &self.func.blocks[to.block as usize].params;
        let all = params.iter().zip(&to.args).filter_map(|(p, a)| Some((self.out(*p)?, self.src(*a))));
        all.filter(|(to, from)| *from != Src::Loc(*to)).collect()
    }
    fn go(&mut self, moves: &[(Loc, Src)], to: Block) {
        self.moves(moves);
        let to = self.goto[to as usize];
        if self.next != Some(to) {
            self.asm.jmp(self.labels[to as usize]);
        }
    }
    /// A label from which one gets to a block with the right values, apart from the rest of the code
    fn way(&mut self, moves: Vec<(Loc, Src)>, to: Block) -> Label {
        if moves.is_empty() {
            return self.labels[self.goto[to as usize] as usize];
        }
        let from = self.asm.label();
        self.late.push(Late::Way { from, moves, to });
        from
    }

    fn branch(&mut self, c: Val, a: &To, b: &To) {
        let test = self.test(c);
        let (yes, no) = (self.edge(a), self.edge(b));
        if let Test::Always(which) = test {
            let (moves, to) = if which { (yes, a.block) } else { (no, b.block) };
            return self.go(&moves, to);
        }
        let to = |e: &Self, t: &To| e.goto[t.block as usize];
        let (la, lb) = (to(self, a), to(self, b));
        let hot = |e: &Self, t: Block| e.info.hot[t as usize];
        // One way goes on right here, and the other one jumps. That is better the one that is rare, or that has nothing to do before.
        let jump_when = if hot(self, a.block) != hot(self, b.block) {
            hot(self, b.block)
        } else if yes.is_empty() != no.is_empty() {
            yes.is_empty()
        } else {
            self.next != Some(la) || self.next == Some(lb)
        };
        let (moves, far, rest, near) = if jump_when { (yes, a, no, b) } else { (no, b, yes, a) };
        if moves.is_empty() || !hot(self, far.block) {
            let label = self.way(moves, far.block);
            self.jump(test, jump_when, label);
            self.go(&rest, near.block);
        } else {
            let here = self.asm.label();
            self.jump(test, !jump_when, here);
            let next = self.next.take();
            self.go(&moves, far.block);
            self.next = next;
            self.asm.here(here);
            self.go(&rest, near.block);
        }
    }

    fn switch(&mut self, v: Val, cases: &[(i64, To)], other: &To) {
        let mut seen: Vec<i64> = Vec::new();
        let mut ways: Vec<(i64, Label)> = Vec::new();
        for (n, to) in cases {
            if !seen.contains(n) {
                seen.push(*n);
                let moves = self.edge(to);
                ways.push((*n, self.way(moves, to.block)));
            }
        }
        let r = self.reg(v, R10);
        let least = ways.iter().map(|w| w.0).min().unwrap_or(0);
        let most = ways.iter().map(|w| w.0).max().unwrap_or(0);
        let wide = i128::from(most) - i128::from(least) + 1;
        let is_dense = ways.len() > 4 && wide <= 4 * ways.len() as i128 && least.checked_neg().is_some_and(|n| i32::try_from(n).is_ok());
        if is_dense {
            let otherwise = self.asm.label();
            self.asm.lea(R11, Rm::At(r, -least as i32));
            self.asm.alu_imm(Alu::Cmp, Rm::Reg(R11), wide as i32);
            self.asm.jcc(AE, otherwise);
            let table: Vec<Label> = (0..wide as i64).map(|i| ways.iter().find(|w| w.0 == least + i).map_or(otherwise, |w| w.1)).collect();
            let table = self.constants.table(table);
            self.asm.lea(R10, Rm::Const(table));
            self.asm.movsx4(R11, Rm::Index(R10, R11, 2, 0));
            self.asm.alu(Alu::Add, R10, Rm::Reg(R11));
            self.asm.jmp_to(Rm::Reg(R10));
            self.asm.here(otherwise);
        } else {
            for (n, label) in ways {
                match i32::try_from(n) {
                    Ok(0) => self.asm.test(r, r),
                    Ok(n) => self.asm.alu_imm(Alu::Cmp, Rm::Reg(r), n),
                    Err(_) => {
                        self.asm.imm(R11, n);
                        self.asm.alu(Alu::Cmp, r, Rm::Reg(R11));
                    }
                }
                self.asm.jcc(E, label);
            }
        }
        let moves = self.edge(other);
        self.go(&moves, other.block);
    }

    // Conditions

    /// Sets the flags, and says what they mean.
    fn test(&mut self, c: Val) -> Test {
        match self.info.how[c as usize] {
            How::Const(Src::Int(n)) => Test::Always(n != 0),
            How::Flags => self.flags.take().unwrap(),
            How::Cond => {
                let (b, i) = self.info.def[c as usize];
                match &self.func.blocks[b as usize].insts[i as usize].op {
                    Op::Cmp(op, a, b) => self.compare(*op, *a, *b),
                    Op::FloatCmp(op, a, b) => self.compare_floats(*op, *a, *b),
                    Op::One(One::Not, a) => opposite(self.test(*a)),
                    op => unreachable!("{op:?} is no condition"),
                }
            }
            _ => {
                match self.rm(c, R10) {
                    Rm::Reg(r) => self.asm.test(r, r),
                    at => self.asm.alu_imm(Alu::Cmp, at, 0),
                }
                Test::Cc(NE)
            }
        }
    }

    fn compare(&mut self, op: Cmp, a: Val, b: Val) -> Test {
        if self.info.how[a as usize] == How::Cond {
            // `x % 8 == 0` looks at three bits.
            let (block, i) = self.info.def[a as usize];
            let Op::Bin(IntOp::Rem, x, by) = self.func.blocks[block as usize].insts[i as usize].op else { unreachable!() };
            let bits = bits(self.func, self.info, by).unwrap();
            let from = self.rm(x, R10);
            self.asm.test4_imm(from, bits);
            return Test::Cc(if op == Cmp::Eq { E } else { NE });
        }
        if self.status == Some(a) && self.whole(b) == Some(0) && matches!(op, Cmp::Eq | Cmp::Ne) {
            return Test::Cc(if op == Cmp::Eq { E } else { NE });
        }
        let (mut a, mut b) = (a, b);
        let mut cc = match op {
            Cmp::Eq => E,
            Cmp::Ne => NE,
            Cmp::Lt => L,
            Cmp::Le => LE,
            Cmp::Gt => G,
            Cmp::Ge => GE,
            Cmp::Ult => B,
        };
        if self.small(a).is_some() && self.small(b).is_none() {
            (a, b) = (b, a);
            cc = match cc {
                L => G,
                G => L,
                LE => GE,
                GE => LE,
                B => crate::enc::A,
                same => same,
            };
        }
        let left = self.rm(a, R10);
        match (left, self.small(b)) {
            (Rm::Reg(r), Some(0)) if cc != B => self.asm.test(r, r),
            (_, Some(n)) => self.asm.alu_imm(Alu::Cmp, left, n),
            (Rm::Reg(r), None) => {
                let right = self.rm(b, R11);
                self.asm.alu(Alu::Cmp, r, right);
            }
            (_, None) => {
                let r = self.reg(b, R11);
                self.asm.alu_to(Alu::Cmp, left, r);
            }
        }
        Test::Cc(cc)
    }

    fn compare_floats(&mut self, op: FloatCmp, a: Val, b: Val) -> Test {
        // With a NaN "below" is set. So everything is asked as "above", and the sides change places for that.
        let (a, b, test) = match op {
            FloatCmp::Eq => (a, b, Test::Equal),
            FloatCmp::Ne => (a, b, Test::Differ),
            FloatCmp::Gt => (a, b, Test::Cc(crate::enc::A)),
            FloatCmp::Ge => (a, b, Test::Cc(AE)),
            FloatCmp::Lt => (b, a, Test::Cc(crate::enc::A)),
            FloatCmp::Le => (b, a, Test::Cc(AE)),
        };
        let left = self.float(a, X15);
        let right = self.float_rm(b);
        self.asm.ucomisd(left, right);
        test
    }

    /// Jumps when the test says `when`.
    fn jump(&mut self, test: Test, when: bool, to: Label) {
        match (test, when) {
            (Test::Always(is), _) => {
                if is == when {
                    self.asm.jmp(to);
                }
            }
            (Test::Cc(cc), true) => self.asm.jcc(cc, to),
            (Test::Cc(cc), false) => self.asm.jcc(cc ^ 1, to),
            (Test::Equal, true) | (Test::Differ, false) => {
                let not = self.asm.label();
                self.asm.jcc_short(NE, not);
                self.asm.jcc(NP, to);
                self.asm.here(not);
            }
            (Test::Equal, false) | (Test::Differ, true) => {
                self.asm.jcc(NE, to);
                self.asm.jcc(P, to);
            }
            (Test::Deep, true) => {
                self.asm.jcc(L, to);
                self.asm.alu(Alu::Cmp, RSP, Rm::At(R15, abi::STACK_END));
                self.asm.jcc(B, to);
            }
            (Test::Deep, false) => {
                let deep = self.asm.label();
                self.asm.jcc_short(L, deep);
                self.asm.alu(Alu::Cmp, RSP, Rm::At(R15, abi::STACK_END));
                self.asm.jcc(AE, to);
                self.asm.here(deep);
            }
        }
    }

    /// Makes a Bool out of the flags.
    fn set(&mut self, out: Val, test: Test) {
        let to = self.target(out, R10);
        let two = |e: &mut Self, first: Cc, second: Cc, op: Alu| {
            e.asm.setcc(first, to);
            e.asm.setcc(second, R11);
            e.asm.alu(op, to, Rm::Reg(R11));
        };
        match test {
            Test::Always(is) => {
                self.asm.imm(to, i64::from(is));
                return self.done(out, to);
            }
            Test::Cc(cc) => self.asm.setcc(cc, to),
            Test::Equal => two(self, E, NP, Alu::And),
            Test::Differ => two(self, NE, P, Alu::Or),
            Test::Deep => {
                self.asm.setcc(L, to);
                self.asm.alu(Alu::Cmp, RSP, Rm::At(R15, abi::STACK_END));
                self.asm.setcc(B, R11);
                self.asm.alu(Alu::Or, to, Rm::Reg(R11));
            }
        }
        self.asm.mov1(to, Rm::Reg(to));
        self.done(out, to);
    }

    /// The flags are set, and say what `out` is.
    fn flag(&mut self, out: Val, test: Test) {
        match self.info.how[out as usize] {
            How::Flags => self.flags = Some(test),
            How::Dead => {}
            _ => self.set(out, test),
        }
    }

    // Instructions

    fn inst(&mut self, op: &Op, out: &[Val]) {
        match op {
            Op::Bin(op, a, b) => self.bin(*op, out[0], *a, *b),
            Op::Over(op, a, b) => {
                match op {
                    OverOp::Add => self.arith(Alu::Add, out[0], *a, *b),
                    OverOp::Sub => self.arith(Alu::Sub, out[0], *a, *b),
                    OverOp::Mul => self.mul(out[0], *a, *b),
                }
                self.flag(out[1], Test::Cc(O));
            }
            Op::Cmp(op, a, b) => {
                let test = self.compare(*op, *a, *b);
                self.set(out[0], test);
            }
            Op::FloatCmp(op, a, b) => {
                let test = self.compare_floats(*op, *a, *b);
                self.set(out[0], test);
            }
            Op::Float2(op, a, b) => {
                let (a, b) = self.info.sides(*op, *a, *b);
                let op = match op {
                    FloatOp::Add => Sse::Add,
                    FloatOp::Sub => Sse::Sub,
                    FloatOp::Mul => Sse::Mul,
                    FloatOp::Div => Sse::Div,
                };
                let to = self.target(out[0], X15);
                let via = if self.is_at(b, Loc::Xmm(to)) && !self.is_at(a, Loc::Xmm(to)) { X14 } else { to };
                let first = self.src(a);
                self.copy(Loc::Xmm(via), first);
                let second = self.float_rm(b);
                self.asm.sse(op, via, second);
                self.done(out[0], via);
            }
            Op::One(op, a) => self.one(*op, out[0], *a),
            Op::Select(c, a, b) => self.select(out[0], *c, *a, *b),
            Op::Load(mem, p, n) => {
                let from = self.address(*p, *n);
                match (mem, self.out(out[0])) {
                    (Mem::Float, Some(Loc::Xmm(to))) => self.asm.fmov(to, from),
                    _ => {
                        let to = match self.out(out[0]) {
                            Some(Loc::Reg(r)) => r,
                            _ => R10,
                        };
                        match mem {
                            Mem::Tag => self.asm.mov4(to, from),
                            Mem::Bool => self.asm.mov1(to, from),
                            Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => self.asm.mov(to, from),
                        }
                        if let Some(loc) = self.out(out[0]) {
                            self.copy(loc, Src::Loc(Loc::Reg(to)));
                        }
                    }
                }
            }
            Op::Store(mem, p, n, a) => self.store(*mem, *p, *n, *a),
            Op::Offset(..) | Op::Item { .. } => self.place(op, out[0]),
            Op::Retain(p) => {
                if let Src::Loc(_) = self.src(*p) {
                    let back = self.asm.label();
                    let r = self.reg(*p, R10);
                    self.asm.test(r, r);
                    self.asm.jcc_short(E, back);
                    self.asm.mov(R11, Rm::At(r, 0));
                    self.asm.test(R11, R11);
                    self.asm.jcc_short(S, back);
                    self.asm.alu_imm(Alu::Add, Rm::Reg(R11), 1);
                    self.asm.store(Rm::At(r, 0), R11);
                    self.asm.here(back);
                }
            }
            Op::Release(p) => {
                let saves = self.saves(op);
                if let block @ Src::Loc(_) = self.src(*p) {
                    let (from, back) = (self.asm.label(), self.asm.label());
                    let r = self.reg(*p, R10);
                    self.asm.test(r, r);
                    self.asm.jcc_short(E, back);
                    self.asm.mov(R11, Rm::At(r, 0));
                    self.asm.test(R11, R11);
                    self.asm.jcc_short(S, back);
                    self.asm.alu_imm(Alu::Sub, Rm::Reg(R11), 1);
                    self.asm.store(Rm::At(r, 0), R11);
                    self.asm.jcc(E, from);
                    self.asm.here(back);
                    self.late.push(Late::Free { from, back, block, saves });
                }
            }
            Op::Step(n) => {
                self.asm.alu_imm(Alu::Sub, Rm::At(R15, abi::LEFT), *n as i32);
                self.flag(out[0], Test::Cc(S));
            }
            Op::StepBy(n) => {
                if let Some(n) = self.small(*n) {
                    self.asm.alu_imm(Alu::Sub, Rm::At(R15, abi::LEFT), n);
                } else {
                    let r = self.reg(*n, R10);
                    self.asm.alu_to(Alu::Sub, Rm::At(R15, abi::LEFT), r);
                }
                self.flag(out[0], Test::Cc(S));
            }
            Op::Enter => {
                if self.info.how[out[0] as usize] != How::Dead {
                    self.asm.alu_imm(Alu::Cmp, Rm::Reg(R14), self.open + 1);
                    self.flag(out[0], if self.options.enough_stack { Test::Cc(L) } else { Test::Deep });
                }
            }
            Op::Call(f, args) => {
                let to = &self.module.funcs[*f as usize];
                let places = (between(to.params.iter().copied(), &ARGS), between(to.results.iter().copied(), &RESULTS));
                self.call(op, args, out, places, &mut |e| e.asm.call(*f));
            }
            Op::CallPtr(_, args, results) => {
                let kinds = args.iter().map(|a| self.func.kinds[*a as usize]);
                let places = (between(kinds, &ARGS), between(results.iter().copied(), &RESULTS));
                self.call(op, args, out, places, &mut |e| e.asm.call_to(Rm::Reg(RAX)));
            }
            Op::Rt(n, args) => {
                let rt = &abi::TABLE[*n as usize];
                let places = (runtime(rt.args.len(), args.len(), &RT_ARGS), runtime(rt.results.len(), out.len(), &RT_RESULTS));
                self.call(op, args, out, places, &mut |e| e.call_runtime(*n));
            }
            Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context | Op::Leave => {
                unreachable!("nothing is written for {op:?}")
            }
        }
    }

    fn bin(&mut self, op: IntOp, out: Val, a: Val, b: Val) {
        match op {
            IntOp::Add | IntOp::Sub => {
                let to = self.target(out, R10);
                let (left, right) = (self.src(a), self.src(b));
                let less = op == IntOp::Sub;
                let by = self.small(b).and_then(|n| if less { n.checked_neg() } else { Some(n) });
                match (left, right, by) {
                    (Src::Loc(Loc::Reg(a)), _, Some(n)) if a != to => {
                        self.asm.lea(to, Rm::At(a, n));
                        self.done(out, to);
                    }
                    (Src::Loc(Loc::Reg(a)), Src::Loc(Loc::Reg(b)), _) if a != to && b != to && !less => {
                        self.asm.lea(to, Rm::Index(a, b, 0, 0));
                        self.done(out, to);
                    }
                    _ => self.arith(if less { Alu::Sub } else { Alu::Add }, out, a, b),
                }
            }
            IntOp::And => self.arith(Alu::And, out, a, b),
            IntOp::Or => self.arith(Alu::Or, out, a, b),
            IntOp::Xor => self.arith(Alu::Xor, out, a, b),
            IntOp::Mul => {
                let (a, b) = if self.whole(a).is_some() { (b, a) } else { (a, b) };
                match self.whole(b) {
                    Some(n) if n > 0 && n & (n - 1) == 0 => self.shift(Shift::Shl, out, a, n.trailing_zeros() as u8),
                    _ => self.mul(out, a, b),
                }
            }
            IntOp::Div | IntOp::Rem => self.divide(op == IntOp::Rem, out, a, b),
            IntOp::Shl | IntOp::Shr | IntOp::Sar => {
                let op = match op {
                    IntOp::Shl => Shift::Shl,
                    IntOp::Shr => Shift::Shr,
                    _ => Shift::Sar,
                };
                if let Some(n) = self.whole(b) {
                    return self.shift(op, out, a, n as u8 & 63);
                }
                let (value, by) = (self.src(a), self.src(b));
                self.copy(Loc::Reg(R10), value);
                self.copy(Loc::Reg(RCX), by);
                self.asm.shift_cl(op, Rm::Reg(R10));
                self.done(out, R10);
            }
        }
    }

    fn shift(&mut self, op: Shift, out: Val, a: Val, by: u8) {
        let to = self.target(out, R10);
        let from = self.src(a);
        self.copy(Loc::Reg(to), from);
        if by > 0 {
            self.asm.shift(op, Rm::Reg(to), by);
        }
        self.done(out, to);
    }

    /// Leaves the flags of the operation.
    fn arith(&mut self, op: Alu, out: Val, a: Val, b: Val) {
        let to = self.target(out, R10);
        let at = Loc::Reg(to);
        let (mut a, mut b) = (a, b);
        if op != Alu::Sub && self.small(b).is_none() && (self.small(a).is_some() || self.is_at(b, at)) {
            (a, b) = (b, a);
        }
        let via = if self.is_at(b, at) && !self.is_at(a, at) { R10 } else { to };
        let first = self.src(a);
        self.copy(Loc::Reg(via), first);
        if let Some(n) = self.small(b) {
            self.asm.alu_imm(op, Rm::Reg(via), n);
        } else {
            let second = self.rm(b, R11);
            self.asm.alu(op, via, second);
        }
        self.done(out, via);
    }

    fn mul(&mut self, out: Val, a: Val, b: Val) {
        let to = self.target(out, R10);
        let (mut a, mut b) = (a, b);
        if self.small(b).is_none() && (self.small(a).is_some() || self.is_at(b, Loc::Reg(to))) {
            (a, b) = (b, a);
        }
        if let Some(n) = self.small(b) {
            let from = self.rm(a, R11);
            self.asm.imul_imm(to, from, n);
        } else {
            let first = self.src(a);
            self.copy(Loc::Reg(to), first);
            let second = self.rm(b, R11);
            self.asm.imul(to, second);
        }
        self.done(out, to);
    }

    fn divide(&mut self, rest: bool, out: Val, a: Val, b: Val) {
        let Some(by) = self.whole(b) else {
            // rax and rdx are lost, so what is there is there for the last time.
            let mut by = self.rm(b, R10);
            if by == Rm::Reg(RAX) || by == Rm::Reg(RDX) {
                self.asm.mov(R10, by);
                by = Rm::Reg(R10);
            }
            let first = self.src(a);
            self.copy(Loc::Reg(RAX), first);
            self.asm.cqo();
            self.asm.idiv(by);
            return self.done(out, if rest { RDX } else { RAX });
        };
        if by == 0 {
            // A branch before this one goes somewhere else, or the module broke its promise.
            return self.asm.trap();
        }
        // The number itself stays in r11, the quotient is made in r10.
        let first = self.src(a);
        let from = match first {
            Src::Loc(Loc::Reg(r)) if r != RAX && r != RDX => r,
            _ => {
                self.copy(Loc::Reg(R11), first);
                R11
            }
        };
        // A negative number needs 2^k - 1 more, to be cut toward zero.
        let cut = |e: &mut Self, k: u8| {
            e.asm.mov(R10, Rm::Reg(from));
            if k > 1 {
                e.asm.shift(Shift::Sar, Rm::Reg(R10), 63);
            }
            e.asm.shift(Shift::Shr, Rm::Reg(R10), 64 - k);
            e.asm.alu(Alu::Add, R10, Rm::Reg(from));
        };
        let way = by_constant(by);
        match way {
            Divide::Shift(0) if rest => self.asm.imm(R10, 0),
            Divide::Shift(0) => self.asm.mov(R10, Rm::Reg(from)),
            Divide::Shift(k) if rest => {
                // The upper bits of that are what can be divided.
                cut(self, k);
                if k < 32 {
                    self.asm.alu_imm(Alu::And, Rm::Reg(R10), (-1i64 << k) as i32);
                } else {
                    self.asm.shift(Shift::Shr, Rm::Reg(R10), k);
                    self.asm.shift(Shift::Shl, Rm::Reg(R10), k);
                }
            }
            Divide::Shift(k) => {
                cut(self, k);
                self.asm.shift(Shift::Sar, Rm::Reg(R10), k);
            }
            Divide::Multiply { by: m, add, shift } => {
                self.asm.imm(RAX, m);
                self.asm.imul_long(Rm::Reg(from));
                if add {
                    self.asm.alu(Alu::Add, RDX, Rm::Reg(from));
                }
                if shift > 0 {
                    self.asm.shift(Shift::Sar, Rm::Reg(RDX), shift);
                }
                self.asm.mov(R10, Rm::Reg(from));
                self.asm.shift(Shift::Shr, Rm::Reg(R10), 63);
                self.asm.alu(Alu::Add, R10, Rm::Reg(RDX));
            }
        }
        // That was by the number without its sign. The rest does not depend on the sign.
        if !rest {
            if by < 0 {
                self.asm.neg(Rm::Reg(R10));
            }
            return self.done(out, R10);
        }
        if by == 1 || by == -1 {
            return self.done(out, R10);
        }
        if let Divide::Multiply { .. } = way {
            let by = by.unsigned_abs() as i64;
            if let Ok(by) = i32::try_from(by) {
                self.asm.imul_imm(R10, Rm::Reg(R10), by);
            } else {
                self.asm.imm(RAX, by);
                self.asm.imul(R10, Rm::Reg(RAX));
            }
        }
        let to = self.target(out, R11);
        self.copy(Loc::Reg(to), Src::Loc(Loc::Reg(from)));
        self.asm.alu(Alu::Sub, to, Rm::Reg(R10));
        self.done(out, to);
    }

    fn one(&mut self, op: One, out: Val, a: Val) {
        match op {
            One::Bits | One::Unbits | One::Word => {
                let from = self.src(a);
                if let Some(to) = self.out(out) {
                    self.copy(to, from);
                }
            }
            One::Not => {
                let to = self.target(out, R10);
                let from = self.src(a);
                self.copy(Loc::Reg(to), from);
                self.asm.alu_imm(Alu::Xor, Rm::Reg(to), 1);
                self.done(out, to);
            }
            One::FloatNeg | One::FloatAbs => {
                let to = self.target(out, X15);
                let from = self.src(a);
                self.copy(Loc::Xmm(to), from);
                if op == One::FloatNeg {
                    self.asm.xorps(to, Rm::Const(Constants::SIGN));
                } else {
                    self.asm.andps(to, Rm::Const(Constants::NO_SIGN));
                }
                self.done(out, to);
            }
            One::Sqrt => {
                let to = self.target(out, X15);
                let from = self.float_rm(a);
                self.fresh(to, from);
                self.asm.sse(Sse::Sqrt, to, from);
                self.done(out, to);
            }
            One::ToFloat => {
                let to = self.target(out, X15);
                let from = self.rm(a, R10);
                self.asm.xorps(to, Rm::Reg(to));
                self.asm.from_int(to, from);
                self.done(out, to);
            }
            One::ToInt => {
                let to = self.target(out, R10);
                let from = self.float_rm(a);
                self.asm.to_int(to, from);
                self.done(out, to);
            }
        }
    }
    /// These instructions keep the upper half of the register, and would wait for whoever wrote it last.
    fn fresh(&mut self, to: Reg, from: Rm) {
        if from != Rm::Reg(to) {
            self.asm.xorps(to, Rm::Reg(to));
        }
    }

    fn select(&mut self, out: Val, c: Val, a: Val, b: Val) {
        let (mut a, mut b) = (a, b);
        let mut test = self.test(c);
        if let Test::Always(is) = test {
            let from = self.src(if is { a } else { b });
            if let Some(to) = self.out(out) {
                self.copy(to, from);
            }
            return;
        }
        match (self.small(a), self.small(b)) {
            (Some(1), Some(0)) => return self.set(out, test),
            (Some(0), Some(1)) => return self.set(out, opposite(test)),
            _ => {}
        }
        let is_whole = self.is_whole(out);
        let to = self.target(out, if is_whole { R10 } else { X15 });
        let at = if is_whole { Loc::Reg(to) } else { Loc::Xmm(to) };
        // The result is `a`, and then perhaps `b`.
        if test == Test::Differ || matches!(test, Test::Cc(_)) && self.is_at(b, at) {
            (a, b) = (b, a);
            test = opposite(test);
        }
        let via = match (self.is_at(b, at) && !self.is_at(a, at), is_whole) {
            (true, true) => R10,
            (true, false) => X14,
            (false, _) => to,
        };
        let first = self.src(a);
        if is_whole {
            self.copy(Loc::Reg(via), first);
            let second = self.rm(b, R11);
            match test {
                Test::Cc(cc) => self.asm.cmov(cc ^ 1, via, second),
                _ => {
                    self.asm.cmov(NE, via, second);
                    self.asm.cmov(P, via, second);
                }
            }
        } else {
            self.copy(Loc::Xmm(via), first);
            let second = self.src(b);
            let (end, other) = (self.asm.label(), self.asm.label());
            match test {
                Test::Cc(cc) => self.asm.jcc_short(cc, end),
                _ => {
                    self.asm.jcc_short(NE, other);
                    self.asm.jcc_short(NP, end);
                }
            }
            self.asm.here(other);
            self.copy(Loc::Xmm(via), second);
            self.asm.here(end);
        }
        self.done(out, via);
    }

    // Memory

    /// Uses r10 and r11 when it has to.
    fn address(&mut self, p: Val, n: i32) -> Rm {
        if self.info.how[p as usize] != How::Addr {
            return Rm::At(self.reg(p, R10), n);
        }
        let (b, i) = self.info.def[p as usize];
        let parts = folded(self.func, self.info, &self.func.blocks[b as usize].insts[i as usize].op, n).unwrap();
        self.parts(parts)
    }
    fn parts(&mut self, parts: crate::info::Parts) -> Rm {
        let base = self.reg(parts.base, R10);
        match parts.index {
            None => Rm::At(base, parts.disp),
            Some((index, shift)) => Rm::Index(base, self.reg(index, R11), shift, parts.disp),
        }
    }

    fn store(&mut self, mem: Mem, p: Val, n: i32, a: Val) {
        let mut to = self.address(p, n);
        let from = self.src(a);
        let number = match from {
            Src::Int(n) => Some(n),
            Src::Float(bits) => Some(bits as i64),
            _ => None,
        };
        match (mem, number.map(i32::try_from), from) {
            (Mem::Tag, Some(_), _) => self.asm.store4_imm(to, number.unwrap() as u32),
            (Mem::Bool, Some(_), _) => self.asm.store1_imm(to, number.unwrap() as u8),
            (_, Some(Ok(n)), _) => self.asm.store_imm(to, n),
            (_, _, Src::Loc(Loc::Xmm(r))) => self.asm.fstore(to, r),
            _ => {
                let (ten, eleven) = match to {
                    Rm::At(base, _) => (base == R10, false),
                    Rm::Index(base, index, ..) => (base == R10, index == R11),
                    _ => (false, false),
                };
                if ten && eleven {
                    self.asm.lea(R10, to);
                    to = Rm::At(R10, 0);
                }
                let r = self.reg(a, if eleven && !ten { R10 } else { R11 });
                match mem {
                    Mem::Tag => self.asm.store4(to, r),
                    Mem::Bool => self.asm.store1(to, r),
                    Mem::Int | Mem::Float | Mem::Ptr | Mem::Addr => self.asm.store(to, r),
                }
            }
        }
    }

    /// `item` and `offset` whose result is needed
    fn place(&mut self, op: &Op, out: Val) {
        let to = self.target(out, R10);
        if let Some(parts) = folded(self.func, self.info, op, 0) {
            match self.parts(parts) {
                Rm::At(base, 0) => self.copy(Loc::Reg(to), Src::Loc(Loc::Reg(base))),
                from => self.asm.lea(to, from),
            }
            return self.done(out, to);
        }
        let (base, index, size, more) = match *op {
            Op::Item { base, index, size, more } => (base, index, size, more),
            Op::Offset(base, by) => (base, by, 1, 0),
            _ => unreachable!(),
        };
        let mut scale = 0;
        let mut disp = more;
        if let Some(i) = self.whole(index) {
            self.asm.imm(R11, i.wrapping_mul(i64::from(size)).wrapping_add(i64::from(more)));
            disp = 0;
        } else if let Some((first, second)) = two_steps(size) {
            let i = self.reg(index, R11);
            self.asm.lea(R11, Rm::Index(i, i, first, 0));
            scale = second;
        } else if let Ok(size) = i32::try_from(size) {
            let i = self.rm(index, R11);
            self.asm.imul_imm(R11, i, size);
        } else {
            self.asm.imm(R11, i64::from(size));
            let i = self.rm(index, R10);
            self.asm.imul(R11, i);
        }
        let base = self.reg(base, R10);
        self.asm.lea(to, Rm::Index(base, R11, scale, disp));
        self.done(out, to);
    }

    // Calls

    /// What has to be saved around this call
    fn saves(&mut self, op: &Op) -> Vec<(Loc, Loc)> {
        debug_assert!(calls(op).is_some());
        self.call += 1;
        self.regs.saves[self.call - 1].clone()
    }

    fn call(&mut self, op: &Op, args: &[Val], out: &[Val], places: (Vec<Loc>, Vec<Loc>), call: &mut dyn FnMut(&mut Self)) {
        let saves = self.saves(op);
        for (loc, to) in &saves {
            self.copy(*to, Src::Loc(*loc));
        }
        let mut moves: Vec<_> = args.iter().zip(places.0).map(|(a, to)| (to, self.src(*a))).collect();
        match op {
            Op::CallPtr(p, ..) => moves.push((Loc::Reg(RAX), self.src(*p))),
            Op::Rt(..) => moves.push((Loc::Reg(RDI), Src::Loc(Loc::Reg(R15)))),
            _ => {}
        }
        self.moves(&moves);
        let is_ours = !matches!(op, Op::Rt(..));
        if is_ours && self.open > 0 {
            self.asm.alu_imm(Alu::Sub, Rm::Reg(R14), self.open);
        }
        call(self);
        if is_ours && self.open > 0 {
            // This leaves the flags alone.
            self.asm.lea(R14, Rm::At(R14, self.open));
        }
        let moves: Vec<_> = out.iter().zip(places.1).filter_map(|(v, from)| Some((self.out(*v)?, Src::Loc(from)))).collect();
        self.moves(&moves);
        for (loc, to) in &saves {
            self.copy(*loc, Src::Loc(*to));
        }
        if is_ours {
            self.status = Some(out[0]);
        }
    }

    fn call_runtime(&mut self, n: u16) {
        self.asm.mov(R10, Rm::At(R15, abi::FUNCTIONS));
        self.asm.call_to(Rm::At(R10, 8 * i32::from(n)));
    }
}

/// `size` as (1 + 2^first) * 2^second, which the processor can multiply by without a multiplication
fn two_steps(size: u32) -> Option<(u8, u8)> {
    (1..=3).flat_map(|first| (0..=3).map(move |second| (first, second))).find(|(first, second)| (1 + (1 << first)) << second == size)
}

fn opposite(test: Test) -> Test {
    match test {
        Test::Always(is) => Test::Always(!is),
        Test::Cc(cc) => Test::Cc(cc ^ 1),
        Test::Equal => Test::Differ,
        Test::Differ => Test::Equal,
        Test::Deep => unreachable!("only a branch asks this"),
    }
}

/// So that a function of the program can be called from outside: takes the arguments out of `area` and puts the results there.
pub fn stub(func: &Func, position: u32, asm: &mut Asm) {
    const KEEP: [Reg; 6] = [RBX, RBP, R12, R13, R14, R15];
    let copy = |asm: &mut Asm, to: Loc, from: Loc| match (to, from) {
        (Loc::Reg(to), Loc::At(base, disp)) => asm.mov(to, Rm::At(base, disp)),
        (Loc::Xmm(to), Loc::At(base, disp)) => asm.fmov(to, Rm::At(base, disp)),
        (Loc::At(base, disp), Loc::Reg(from)) => asm.store(Rm::At(base, disp), from),
        (Loc::At(base, disp), Loc::Xmm(from)) => asm.fstore(Rm::At(base, disp), from),
        (Loc::At(to, there), Loc::At(from, here)) if to != from || there != here => {
            asm.mov(R10, Rm::At(from, here));
            asm.store(Rm::At(to, there), R10);
        }
        _ => {}
    };
    for r in KEEP {
        asm.push(r);
    }
    asm.alu_imm(Alu::Sub, Rm::Reg(RSP), 8);
    asm.mov(R15, Rm::Reg(RDI));
    asm.mov(R14, Rm::At(R15, abi::DEPTH));
    // What goes on through `area` only moves toward its beginning, so forwards nothing is written over that is still to be read.
    for (i, to) in between(func.params.iter().copied(), &ARGS).into_iter().enumerate() {
        copy(asm, to, area(i));
    }
    asm.call(position);
    // And backwards here. First what is in `area` already.
    let results = between(func.results.iter().copied(), &RESULTS);
    for in_area in [true, false] {
        for (i, from) in results.iter().enumerate().skip(1).rev() {
            if matches!(from, Loc::At(..)) == in_area {
                copy(asm, area(i - 1), *from);
            }
        }
    }
    asm.store(Rm::At(R15, abi::DEPTH), R14);
    asm.alu_imm(Alu::Add, Rm::Reg(RSP), 8);
    for r in KEEP.iter().rev() {
        asm.pop(*r);
    }
    asm.ret();
}
