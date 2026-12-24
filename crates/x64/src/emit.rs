//! From instructions with registers to bytes: the frame, moves that happen all at once, jumps, and the doors through which other programs
//! come in.
//!
//! A frame, from `rsp` up: what is handed to called functions, the slots of the IR, values that have no register, 8 bytes for a circle of
//! moves in memory. Above it are the return address and what the caller handed over. There is no frame pointer.
use crate::convention::*;
use crate::encode::*;
use crate::machine::{Callee, Cond, Edge, From, Ins, Label, Mem, Reg, Spot, Src, Tail, FLOATS, HOME, STACK};
use crate::order::Order;
use crate::pool::Pool;
use crate::System;
use tanda_ir::{context, Sig};

/// The finished code of one function. `Goal` in it is not filled in yet.
pub struct Done {
    pub code: Code,
    /// Bytes of the stack, with the return address
    pub frame: u32,
    /// What Windows wants to know to walk over the frame
    pub unwind: Unwind,
}

/// The instructions at the beginning that change the stack: where each one ends, and what it did.
#[derive(Debug, Clone, Default)]
pub struct Unwind {
    pub steps: Vec<(u8, Stack)>,
}

#[derive(Debug, Clone, Copy)]
pub enum Stack {
    Push(u8),
    Room(u32),
    /// The whole xmm register, so many bytes above rsp
    Save(u8, u32),
}

/// More than one page: Windows adds pages to the stack only one after the other. Such a function also changes rbp and r12.
pub const PROBE: u32 = 4096;
/// The top of a loop begins at a multiple of this.
const LOOP: usize = 32;

struct Emit<'a> {
    c: Code,
    pool: &'a mut Pool,
    /// Bytes of the frame, without the return address
    size: u32,
    slots: Vec<u32>,
    spills: u32,
    spare: u32,
}

fn float(r: Reg) -> bool {
    (FLOATS..FLOATS + 16).contains(&r)
}

fn x(r: Reg) -> u8 {
    debug_assert!(float(r), "{r}");
    (r - FLOATS) as u8
}

fn i(r: Reg) -> u8 {
    debug_assert!(r < FLOATS, "{r}");
    r as u8
}

const LAST: u8 = (SCRATCH - FLOATS) as u8;

/// One jump at the end of a block
type Jump = (Option<Cc>, Label);

pub fn function(
    index: u32,
    code: &crate::machine::Code,
    order: &Order,
    sizes: &[u32],
    spills: u32,
    pool: &mut Pool,
) -> Result<Done, String> {
    let mut at = code.out.next_multiple_of(16) as u64;
    let mut slots = vec![];
    for size in sizes {
        slots.push(at as u32);
        at += (*size as u64).next_multiple_of(16);
    }
    let spill = at;
    // One more for a circle of moves in memory. That is seldom, but known only at the end.
    let circle =
        code.blocks.iter().flat_map(|b| &b.ins).any(|ins| matches!(ins, Ins::Moves(m) if m.len() > 1 && m.iter().any(|m| m.0 >= STACK)));
    at += 8 * (spills as u64 + circle as u64);
    if at > 0 || code.calls {
        // The return address is there already.
        at = (at + 8).next_multiple_of(16) - 8;
    }
    let size = u32::try_from(at).ok().filter(|s| *s < 1 << 28).ok_or("the frame is too large")?;
    let mut e = Emit { c: Code::default(), pool, size, slots, spills: spill as u32, spare: spill as u32 + 8 * spills };

    let mut unwind = Unwind::default();
    e.open();
    if size > 0 {
        e.c.alu_int(Alu::Sub, true, Rm::Reg(RSP), size as i32);
        let end = u8::try_from(e.c.bytes.len()).map_err(|_| "the beginning is too long")?;
        unwind.steps.push((end, Stack::Room(size)));
    }
    let prologue = std::mem::take(&mut e.c);

    let mut bodies: Vec<Option<(Code, Vec<Jump>)>> = vec![None; code.blocks.len()];
    let mut tables = vec![];
    for b in &order.blocks {
        let block = &code.blocks[*b as usize];
        for (k, ins) in block.ins.iter().enumerate() {
            e.ins(ins, &block.ins[k + 1..], &block.tail)?;
        }
        let jumps = e.tail(&block.tail, &mut tables);
        bodies[*b as usize] = Some((std::mem::take(&mut e.c), jumps));
    }

    // A block without instructions is only a way to another one.
    let real = |mut b: Label| {
        for _ in 0..code.blocks.len() {
            match &bodies[b as usize] {
                Some((body, jumps)) if body.bytes.is_empty() && jumps.len() == 1 && jumps[0].0.is_none() => b = jumps[0].1,
                _ => break,
            }
        }
        b
    };
    let mut layout: Vec<Label> = order.blocks.iter().copied().filter(|b| real(*b) == *b).collect();
    let entry = real(0);
    let place = layout.iter().position(|b| *b == entry).expect("the entry is a block");
    layout[..=place].rotate_right(1);
    let ways: Vec<Vec<Jump>> = bodies.iter().map(|b| b.iter().flat_map(|b| &b.1).map(|(cc, to)| (*cc, real(*to))).collect()).collect();
    turn_loops(&mut layout, &ways, order);

    let out = assemble(prologue, &bodies, &ways, &layout, order);
    for (cells, targets) in tables {
        for (n, to) in targets.iter().enumerate() {
            e.pool.blocks.push((cells + 8 * n as u32, index, out.1[real(*to) as usize]));
        }
    }
    Ok(Done { code: out.0, frame: size + 8, unwind })
}

/// A loop that is tested at its beginning runs into a jump at its end each time. When the test stands at the end instead, that jump is
/// gone, and only the way into the loop has one.
fn turn_loops(layout: &mut [Label], ways: &[Vec<Jump>], order: &Order) {
    let mut found = vec![];
    for (end, b) in layout.iter().enumerate() {
        if let [(None, head)] = ways[*b as usize][..] {
            // A way back from cold code is no loop.
            if !order.head[head as usize] || order.weight[*b as usize] < order.weight[head as usize] {
                continue;
            }
            if let Some(start) = layout[1..=end].iter().position(|x| *x == head).map(|i| i + 1) {
                if start < end {
                    found.push((end - start, head, *b));
                }
            }
        }
    }
    // The inner ones first. Each is found again, because others have moved it.
    found.sort_unstable();
    for (_, head, last) in found {
        let find = |b: Label| layout.iter().position(|x| *x == b).expect("it was there");
        let (start, end) = (find(head), find(last));
        if start >= end {
            continue;
        }
        let inside = |b: Label| layout[start..=end].contains(&b);
        let ways = &ways[head as usize];
        // The next block has to be in the loop: then the test leads to it, and leaves the loop by going on.
        if ways.len() < 2 || !ways.iter().any(|w| w.1 == layout[start + 1]) || ways.iter().all(|w| inside(w.1)) {
            continue;
        }
        layout[start..=end].rotate_left(1);
    }
}

/// Puts the blocks behind each other, with jumps as short as they can be. Gives the code and where each block begins.
fn assemble(prologue: Code, bodies: &[Option<(Code, Vec<Jump>)>], ways: &[Vec<Jump>], layout: &[Label], order: &Order) -> (Code, Vec<u32>) {
    let count = bodies.len();
    let mut jumps: Vec<Vec<Jump>> = vec![];
    for (n, b) in layout.iter().enumerate() {
        let next = layout.get(n + 1).copied();
        let mut all = ways[*b as usize].clone();
        if let [.., (Some(cc), yes), (None, no)] = all[..] {
            let len = all.len();
            if yes == no {
                all.remove(len - 2);
            } else if Some(yes) == next {
                all[len - 2] = (Some(cc.not()), no);
                all[len - 1] = (None, yes);
            }
        }
        if all.last().is_some_and(|j| j.0.is_none() && Some(j.1) == next) {
            all.pop();
        }
        jumps.push(all);
    }
    // Loops that are entered from below begin at a good address. Nobody runs over the bytes in front, or only once.
    let mut position = vec![u32::MAX; count];
    layout.iter().enumerate().for_each(|(n, b)| position[*b as usize] = n as u32);
    let mut top = vec![false; count];
    for (n, all) in jumps.iter().enumerate() {
        for (_, to) in all {
            if position[*to as usize] <= n as u32 && order.depth[*to as usize] > 0 && order.weight[*to as usize] > 1 {
                top[*to as usize] = true;
            }
        }
    }
    let mut long: Vec<Vec<bool>> = jumps.iter().map(|all| vec![false; all.len()]).collect();
    let mut starts = vec![0u32; count];
    loop {
        // Every jump that is long now stays long, so this ends.
        let mut at = prologue.bytes.len();
        let mut ends = vec![];
        for (n, b) in layout.iter().enumerate() {
            if top[*b as usize] {
                at = at.next_multiple_of(LOOP);
            }
            starts[*b as usize] = at as u32;
            at += bodies[*b as usize].as_ref().map_or(0, |b| b.0.bytes.len());
            for ((cc, _), long) in jumps[n].iter().zip(&long[n]) {
                at += match (cc, long) {
                    (_, false) => 2,
                    (None, true) => 5,
                    (Some(_), true) => 6,
                };
                ends.push(at);
            }
        }
        let mut ends = ends.into_iter();
        let mut again = false;
        for (all, long) in jumps.iter().zip(&mut long) {
            for ((_, to), long) in all.iter().zip(long) {
                let distance = starts[*to as usize] as i64 - ends.next().expect("one for each jump") as i64;
                if !*long && i8::try_from(distance).is_err() {
                    (*long, again) = (true, true);
                }
            }
        }
        if !again {
            break;
        }
    }
    let mut out = prologue;
    for (n, b) in layout.iter().enumerate() {
        let body = &bodies[*b as usize].as_ref().expect("every block in the layout has code").0;
        out.nops(starts[*b as usize] as usize - out.bytes.len());
        let base = out.bytes.len() as u32;
        out.bytes.extend(&body.bytes);
        out.rels.extend(body.rels.iter().map(|r| Rel { at: r.at + base, ..*r }));
        for ((cc, to), long) in jumps[n].iter().zip(&long[n]) {
            let size = if !long { 2 } else { 5 + cc.is_some() as i32 };
            out.jump(*cc, *long, starts[*to as usize] as i32 - out.bytes.len() as i32 - size);
        }
    }
    (out, starts)
}

impl Emit<'_> {
    /// Touches each page of a large frame, from the top. `rsp` itself moves only once, so that Windows can always walk over the frame.
    fn open(&mut self) {
        if self.size + 8 < PROBE {
            return;
        }
        let pages = self.size / PROBE;
        // Reading is enough. No argument is in rbp or r12.
        if pages <= 8 {
            for page in 1..=pages {
                self.c.test(false, mem(RSP, -((page * PROBE) as i32)), RAX);
            }
            return;
        }
        self.c.lea(RBP, Addr { base: Base::Reg(RSP), index: None, at: -((pages * PROBE) as i32) });
        self.c.mov(R12, RSP);
        // again: r12 -= 4096; touch; compare; jump when there are more
        let again = self.c.bytes.len();
        self.c.alu_int(Alu::Sub, true, Rm::Reg(R12), PROBE as i32);
        self.c.test(false, mem(R12, 0), RAX);
        self.c.alu(Alu::Cmp, true, R12, Rm::Reg(RBP));
        let distance = again as i32 - self.c.bytes.len() as i32 - 2;
        self.c.jump(Some(Cc::NotEqual), false, distance);
    }

    fn stack(&self, r: Reg) -> Addr {
        let n = r & !(STACK | HOME);
        let at = if r & HOME != 0 { self.size + 8 + 8 * n } else { self.spills + 8 * n };
        Addr { base: Base::Reg(RSP), index: None, at: at as i32 }
    }

    fn addr(&self, m: &Mem) -> Addr {
        let rsp = |at: u32| (Base::Reg(RSP), at as i32);
        let (base, plus) = match m.base {
            Spot::Reg(r) => (Base::Reg(i(r)), 0),
            Spot::None => (Base::None, 0),
            Spot::Data(at) => (Base::Rip(Goal::Data(at)), 0),
            Spot::Out => rsp(0),
            Spot::In => rsp(self.size + 8),
            Spot::Slot(s) => rsp(self.slots[s as usize]),
        };
        Addr { base, index: m.index.map(|(r, scale)| (i(r), scale)), at: m.at + plus }
    }

    fn rm(&self, r: Reg) -> Rm {
        if r >= STACK {
            Rm::Mem(self.stack(r))
        } else if float(r) {
            Rm::Reg(x(r))
        } else {
            Rm::Reg(i(r))
        }
    }

    fn src(&self, s: &Src) -> Rm {
        match s {
            Src::Reg(r) => self.rm(*r),
            Src::Mem(m) => Rm::Mem(self.addr(m)),
            Src::Int(_) => unreachable!("a number stands in the instruction"),
        }
    }

    fn data(&self, at: u32) -> Addr {
        Addr { base: Base::Rip(Goal::Data(at)), index: None, at: 0 }
    }

    // Moves

    fn load(&mut self, to: Reg, from: Addr) {
        if float(to) {
            self.c.fload(x(to), from);
        } else {
            self.c.load(Size::B8, i(to), from);
        }
    }

    fn save(&mut self, to: Addr, from: Reg) {
        if float(from) {
            self.c.fstore(to, x(from));
        } else {
            self.c.store(Size::B8, to, i(from));
        }
    }

    /// `free`: the flags may be changed.
    fn one(&mut self, to: Reg, from: From, free: bool) {
        match from {
            From::Reg(from) => match (to >= STACK, from >= STACK) {
                (true, true) => {
                    let (to, from) = (self.stack(to), self.stack(from));
                    self.c.fload(LAST, from);
                    self.c.fstore(to, LAST);
                }
                (true, false) => self.save(self.stack(to), from),
                (false, true) => self.load(to, self.stack(from)),
                _ => match (float(to), float(from)) {
                    (false, false) => self.c.mov(i(to), i(from)),
                    (true, true) => self.c.fmov(x(to), x(from)),
                    (true, false) => self.c.bits_to_float(x(to), i(from)),
                    (false, true) => self.c.float_to_bits(i(to), x(from)),
                },
            },
            From::Int(bits) => self.constant(to, bits, free),
            From::Float(bits) => self.constant(to, bits as i64, free),
        }
    }

    fn constant(&mut self, to: Reg, bits: i64, free: bool) {
        if to >= STACK {
            let at = self.stack(to);
            if let Ok(small) = i32::try_from(bits) {
                return self.c.store_int(Size::B8, at, small);
            }
            self.c.store_int(Size::B4, at, bits as i32);
            return self.c.store_int(Size::B4, Addr { at: at.at + 4, ..at }, (bits >> 32) as i32);
        }
        if float(to) {
            if bits == 0 {
                return self.c.fxor(x(to), Rm::Reg(x(to)));
            }
            let at = self.pool.word(bits as u64);
            return self.c.fload(x(to), self.data(at));
        }
        if bits == 0 && free {
            return self.c.alu(Alu::Xor, false, i(to), Rm::Reg(i(to)));
        }
        self.c.mov_int(i(to), bits);
    }

    /// All at once: nothing is written before everybody who needs the old value has read it.
    fn moves(&mut self, moves: &[(Reg, From)], free: bool) {
        let mut open: Vec<(Reg, From)> = moves.iter().copied().filter(|(to, from)| *from != From::Reg(*to)).collect();
        while !open.is_empty() {
            let ready = open.iter().position(|(to, _)| !open.iter().any(|(_, from)| *from == From::Reg(*to)));
            if let Some(n) = ready {
                let (to, from) = open.swap_remove(n);
                self.one(to, from, free);
                continue;
            }
            // Only circles are left. In each, everybody is read by exactly one other.
            let (first, _) = open[0];
            let mut circle = vec![first];
            let mut now = first;
            while let Some((_, From::Reg(from))) = open.iter().find(|(to, _)| *to == now) {
                if *from == first {
                    break;
                }
                circle.push(*from);
                now = *from;
            }
            if circle.iter().all(|r| *r < FLOATS) {
                // Everybody gets what the next one has.
                for pair in circle.windows(2) {
                    self.c.xchg(i(pair[0]), i(pair[1]));
                }
                open.retain(|(to, _)| !circle.contains(to));
                continue;
            }
            if circle.iter().all(|r| float(*r)) {
                self.c.fmov(LAST, x(first));
                for pair in circle.windows(2) {
                    self.c.fmov(x(pair[0]), x(pair[1]));
                }
                self.c.fmov(x(circle[circle.len() - 1]), LAST);
                open.retain(|(to, _)| !circle.contains(to));
                continue;
            }
            let spare = Addr { base: Base::Reg(RSP), index: None, at: self.spare as i32 };
            if first >= STACK {
                self.c.fload(LAST, self.stack(first));
                self.c.fstore(spare, LAST);
            } else {
                self.save(spare, first);
            }
            for pair in circle.windows(2) {
                self.one(pair[0], From::Reg(pair[1]), free);
            }
            let last = circle[circle.len() - 1];
            if last >= STACK {
                self.c.fload(LAST, spare);
                self.c.fstore(self.stack(last), LAST);
            } else {
                self.load(last, spare);
            }
            open.retain(|(to, _)| !circle.contains(to));
        }
    }

    // Instructions

    fn ins(&mut self, ins: &Ins, rest: &[Ins], tail: &Tail) -> Result<(), String> {
        // Whether nobody looks at the flags before they are written again
        let free = || {
            for next in rest {
                if crate::machine::reads_flags(next) {
                    return false;
                }
                if crate::machine::changes_flags(next) {
                    return true;
                }
            }
            !matches!(tail, Tail::Branch(..))
        };
        match ins {
            Ins::Moves(moves) => self.moves(moves, free()),
            Ins::Lea(to, m) => {
                let (to, a) = (i(*to), self.addr(m));
                match (a.base, a.index) {
                    (Base::Reg(base), None) if a.at == 0 => {
                        if base != to {
                            self.c.mov(to, base);
                        }
                    }
                    // The same as an addition when the result goes to where one of the two is.
                    (Base::Reg(base), None) if base == to && free() => {
                        self.c.alu_int(Alu::Add, true, Rm::Reg(to), a.at);
                    }
                    (Base::Reg(base), Some((index, 1))) if a.at == 0 && (base == to || index == to) && free() => {
                        let other = if base == to { index } else { base };
                        self.c.alu(Alu::Add, true, to, Rm::Reg(other));
                    }
                    // rbp and r13 as the base need a distance, and then the instruction is slow on some processors.
                    (Base::Reg(base), Some((index, 1))) if a.at == 0 && base & 7 == RBP && index & 7 != RBP => {
                        self.c.lea(to, Addr { base: Base::Reg(index), index: Some((base, 1)), at: 0 });
                    }
                    (Base::None, None) => self.c.mov_int(to, a.at as i64),
                    _ => self.c.lea(to, a),
                }
            }
            Ins::LeaCode(to, f) => self.c.lea(i(*to), Addr { base: Base::Rip(Goal::Func(*f)), index: None, at: 0 }),
            Ins::Alu(op, to, Src::Int(n)) => self.c.alu_int(*op, true, Rm::Reg(i(*to)), *n),
            Ins::Alu(op, to, from) => self.c.alu(*op, true, i(*to), self.src(from)),
            Ins::AluMem(op, m, Src::Int(n)) => self.c.alu_int(*op, true, Rm::Mem(self.addr(m)), *n),
            Ins::AluMem(op, m, from) => {
                let Rm::Reg(from) = self.src(from) else { return Err("two operands in memory".into()) };
                self.c.alu_store(*op, self.addr(m), from);
            }
            Ins::Cmp(a, Src::Int(n)) => match self.src(a) {
                Rm::Reg(a) if *n == 0 => self.c.test(true, Rm::Reg(a), a),
                a => self.c.alu_int(Alu::Cmp, true, a, *n),
            },
            Ins::Cmp(a, b) => match (self.src(a), self.src(b)) {
                (Rm::Reg(a), b) => self.c.alu(Alu::Cmp, true, a, b),
                (Rm::Mem(a), Rm::Reg(b)) => self.c.alu_store(Alu::Cmp, a, b),
                _ => return Err("two operands in memory".into()),
            },
            Ins::Test(a, Src::Int(n)) => self.c.test_int(true, self.rm(*a), *n),
            Ins::Test(a, b) => self.c.test(true, self.src(b), i(*a)),
            Ins::Mul(to, from) => self.c.imul(i(*to), self.src(from)),
            Ins::MulInt(to, from, n) => self.c.imul_int(i(*to), self.src(from), *n),
            Ins::Wide(op, wide, by) => self.c.one(*op, *wide, self.rm(*by)),
            Ins::Sign => self.c.cqo(),
            Ins::NoSign => self.c.alu(Alu::Xor, false, RDX, Rm::Reg(RDX)),
            Ins::One(op, to) => self.c.one(*op, true, Rm::Reg(i(*to))),
            Ins::Shift(op, to, Some(by)) => self.c.shift(*op, Rm::Reg(i(*to)), *by),
            Ins::Shift(op, to, None) => self.c.shift_cl(*op, Rm::Reg(i(*to))),
            Ins::Set(cond, to) => self.set(*cond, i(*to)),
            Ins::Cmov(cc, to, from) => self.c.cmov(*cc, i(*to), self.rm(*from)),
            Ins::Pick(cond, to, from) => self.pick(*cond, *to, *from),
            Ins::Load(Size::B8, _, to, m) => self.load(*to, self.addr(m)),
            Ins::Load(size, _, to, m) => self.c.load(*size, i(*to), self.addr(m)),
            Ins::Store(size, _, m, Src::Int(n)) => self.c.store_int(*size, self.addr(m), *n),
            Ins::Store(size, true, m, Src::Reg(from)) => {
                debug_assert_eq!(*size, Size::B8);
                self.c.fstore(self.addr(m), x(*from));
            }
            Ins::Store(size, _, m, Src::Reg(from)) => self.c.store(*size, self.addr(m), i(*from)),
            Ins::Store(..) => return Err("two operands in memory".into()),
            Ins::Arg(to, n) => self.load(*to, self.stack(STACK | HOME | n)),
            Ins::CountMaybe(r) => {
                let mut add = Code::default();
                add.alu_int(Alu::Add, true, mem(i(*r), 0), 1);
                self.c.test(true, Rm::Reg(i(*r)), i(*r));
                self.c.jump(Some(Cc::Equal), false, add.bytes.len() as i32);
                self.c.bytes.extend(add.bytes);
            }
            Ins::Float(op, to, from) => self.c.fbin(*op, x(*to), self.src(from)),
            Ins::FloatCmp(a, b) => self.c.fcmp(x(*a), self.src(b)),
            Ins::FloatBits(Alu::Xor, to, at) => self.c.fxor(x(*to), Rm::Mem(self.data(*at))),
            Ins::FloatBits(_, to, at) => self.c.fand(x(*to), Rm::Mem(self.data(*at))),
            Ins::IntToFloat(to, from) => {
                // It keeps the upper half of the register, so without this it would wait for whatever was there.
                self.c.fxor(x(*to), Rm::Reg(x(*to)));
                self.c.int_to_float(x(*to), self.src(from));
            }
            Ins::FloatToInt(to, from) => self.c.float_to_int(i(*to), self.src(from)),
            Ins::Call { to, .. } => match to {
                Callee::Func(f) => self.c.call_func(*f),
                Callee::Code(r) => self.c.call(self.rm(*r)),
                Callee::Runtime(at) => self.c.call(Rm::Mem(self.data(*at))),
            },
        }
        Ok(())
    }

    fn set(&mut self, cond: Cond, to: u8) {
        if let Cond::Cc(cc) = cond {
            self.c.set(cc, to);
            return self.c.extend(to, to);
        }
        // Without an order (parity) the answer is known: they are not equal.
        let equal = cond == Cond::FloatEqual;
        let mut set = Code::default();
        set.set(if equal { Cc::Equal } else { Cc::NotEqual }, to);
        self.c.mov_int(to, !equal as i64);
        self.c.jump(Some(Cc::Parity), false, set.bytes.len() as i32);
        self.c.bytes.extend(set.bytes);
    }

    fn pick(&mut self, cond: Cond, to: Reg, from: Reg) {
        let before = std::mem::take(&mut self.c);
        self.one(to, From::Reg(from), false);
        let copy = std::mem::replace(&mut self.c, before);
        let size = copy.bytes.len() as i32;
        match cond {
            Cond::Cc(cc) => self.c.jump(Some(cc.not()), false, size),
            Cond::FloatEqual => {
                self.c.jump(Some(Cc::NotEqual), false, size + 2);
                self.c.jump(Some(Cc::Parity), false, size);
            }
            Cond::FloatUnequal => {
                self.c.jump(Some(Cc::NotEqual), false, 2);
                self.c.jump(Some(Cc::NoParity), false, size);
            }
        }
        debug_assert!(copy.rels.is_empty());
        self.c.bytes.extend(copy.bytes);
    }

    /// The jumps at the end. The last one is always taken.
    fn tail(&mut self, tail: &Tail, tables: &mut Vec<(u32, Vec<Label>)>) -> Vec<Jump> {
        let to = |e: &Edge| e.to;
        match tail {
            Tail::Jump(e) => vec![(None, to(e))],
            Tail::Branch(Cond::Cc(cc), yes, no) => vec![(Some(*cc), to(yes)), (None, to(no))],
            // Turned around in `assemble` only the last two change, which is right for both of these.
            Tail::Branch(Cond::FloatEqual, yes, no) => {
                vec![(Some(Cc::NotEqual), to(no)), (Some(Cc::NoParity), to(yes)), (None, to(no))]
            }
            Tail::Branch(Cond::FloatUnequal, yes, no) => {
                vec![(Some(Cc::NotEqual), to(yes)), (Some(Cc::Parity), to(yes)), (None, to(no))]
            }
            Tail::Table(m, cells, ways) => {
                self.c.jump_to(Rm::Mem(self.addr(m)));
                tables.push((*cells, ways.iter().map(to).collect()));
                vec![]
            }
            Tail::Return(_, failed) => {
                if self.size > 0 {
                    // This also clears the carry flag: nothing went wrong.
                    self.c.alu_int(Alu::Add, true, Rm::Reg(RSP), self.size as i32);
                } else if *failed == Some(false) {
                    self.c.clc();
                }
                if *failed == Some(true) {
                    self.c.stc();
                }
                self.c.ret();
                vec![]
            }
            Tail::Trap => {
                self.c.trap();
                vec![]
            }
        }
    }
}

/// `extern "C" fn(context, args: *const u64, results: *mut u64) -> u64`: 1 when the function failed. docs/ir.md, "From outside".
pub fn door(func: u32, sig: &Sig, kills: u32, pins: Pins, system: System) -> Done {
    let mut c = Code::default();
    let mut unwind = Unwind::default();
    let step = |c: &Code, unwind: &mut Unwind, s: Stack| unwind.steps.push((c.bytes.len() as u8, s));
    let outside = outside(system);
    // Registers that the C convention wants back, when something here changes them
    let changed = kills | 1 << CONTEXT | 1 << FUEL | 1 << ROOM | 1 << RBP | 1 << SCRATCH;
    let mut kept = !outside.kills & changed & !(1 << RSP);
    if !pins.fuel && kills >> FUEL & 1 == 0 {
        kept &= !(1 << FUEL);
    }
    if !pins.room && kills >> ROOM & 1 == 0 {
        kept &= !(1 << ROOM);
    }
    let ints: Vec<u8> = (0..16).filter(|r| kept >> r & 1 == 1).collect();
    let floats: Vec<u8> = (0..16).filter(|r| kept >> (FLOATS + *r as u32) & 1 == 1).collect();
    for r in &ints {
        c.push(*r);
        step(&c, &mut unwind, Stack::Push(*r));
    }
    let (args, args_end) = places(&sig.params, 0);
    let (results, end) = places(&sig.results, args_end);
    let saves = (end + 8).next_multiple_of(16);
    let mut size = saves + 16 * floats.len() as u32;
    if (8 + 8 * ints.len() as u32 + size) % 16 != 0 {
        size += 8;
    }
    // Arguments on the stack are few, but nobody promised that.
    let rsp = |at: u32| Addr { base: Base::Reg(RSP), index: None, at: at as i32 };
    let (context, from, to) = (outside.args[0], outside.args[1], outside.args[2]);
    for page in 1..=size / PROBE {
        c.test(false, mem(RSP, -((page * PROBE) as i32)), RAX);
    }
    c.alu_int(Alu::Sub, true, Rm::Reg(RSP), size as i32);
    step(&c, &mut unwind, Stack::Room(size));
    for (n, r) in floats.iter().enumerate() {
        c.fstore_all(rsp(saves + 16 * n as u32), *r);
        step(&c, &mut unwind, Stack::Save(*r, saves + 16 * n as u32));
    }

    c.store(Size::B8, rsp(end), to);
    c.mov(CONTEXT as u8, context);
    c.mov(RBP, from);
    let cell = |at: i32| Addr { base: Base::Reg(CONTEXT as u8), index: None, at };
    let word = |base: u8, n: usize| Addr { base: Base::Reg(base), index: None, at: 8 * n as i32 };
    for (n, place) in args.iter().enumerate() {
        if let Where::Stack(at) = place {
            c.load(Size::B8, RAX, word(RBP, n));
            c.store(Size::B8, rsp(*at), RAX);
        }
    }
    for (n, place) in args.iter().enumerate() {
        match place {
            Where::Reg(r) if float(*r) => c.fload(x(*r), word(RBP, n)),
            Where::Reg(r) => c.load(Size::B8, i(*r), word(RBP, n)),
            Where::Stack(_) => {}
        }
    }
    if pins.fuel {
        c.load(Size::B8, FUEL as u8, cell(context::FUEL));
    }
    if pins.room {
        c.load(Size::B8, ROOM as u8, cell(context::ROOM));
    }
    c.call_func(func);
    // None of these changes the flags.
    if pins.fuel {
        c.store(Size::B8, cell(context::FUEL), FUEL as u8);
    }
    if pins.room {
        c.store(Size::B8, cell(context::ROOM), ROOM as u8);
    }
    let mut good = Code::default();
    // No result comes in r11.
    let r11 = 11;
    if !results.is_empty() {
        good.load(Size::B8, r11, rsp(end));
    }
    for (n, place) in results.iter().enumerate() {
        match place {
            Where::Reg(r) if float(*r) => good.fstore(word(r11, n), x(*r)),
            Where::Reg(r) => good.store(Size::B8, word(r11, n), i(*r)),
            Where::Stack(at) => {
                good.load(Size::B8, RBP, rsp(*at));
                good.store(Size::B8, word(r11, n), RBP);
            }
        }
    }
    good.alu(Alu::Xor, false, RAX, Rm::Reg(RAX));
    if sig.fails {
        // Over the results, to `mov eax, 1`
        good.jump(None, false, 5);
        c.jump(Some(Cc::Below), true, good.bytes.len() as i32);
        c.bytes.extend(good.bytes);
        c.mov_int(RAX, 1);
    } else {
        c.bytes.extend(good.bytes);
    }
    for (n, r) in floats.iter().enumerate() {
        c.fload_all(*r, rsp(saves + 16 * n as u32));
    }
    c.alu_int(Alu::Add, true, Rm::Reg(RSP), size as i32);
    ints.iter().rev().for_each(|r| c.pop(*r));
    c.ret();
    Done { code: c, frame: 8 + 8 * ints.len() as u32 + size, unwind }
}
