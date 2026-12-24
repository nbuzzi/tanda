//! Who gets which register, and who gets a place in the frame.
//!
//! Each value has one place for its whole life. A value can have a register at a time when another one has a gap there. Those that are
//! used most for their length choose first, so an inner loop comes before everything else. A value that lives across a call takes a
//! register that calls keep, or one that they lose and is saved around each call when that costs less, which is so when all of these
//! calls are rare. Otherwise it goes to the frame, and is read from there.
//!
//! r10, r11, xmm14 and xmm15 belong to nobody: single instructions use them on the way.
use crate::enc::*;
use crate::info::{whole, How, Info, Loc, ONCE};
use crate::live::{each, Live, Range};
use tanda_ir::{abi, Func, IntOp, Kind, Op, OverOp, Val};

/// What calls lose comes first.
const WHOLE: [Reg; 11] = [RAX, RCX, RDX, RSI, RDI, R8, R9, RBX, RBP, R12, R13];
pub const KEPT: [Reg; 4] = [RBX, RBP, R12, R13];
const FLOATS: Reg = 14;

/// Of a function of the program
pub const ARGS: [Reg; abi::WHOLE_ARGS] = [RDI, RSI, RDX, RCX, R8, R9];
pub const RESULTS: [Reg; abi::WHOLE_RESULTS] = [RAX, RDX, RCX, RSI, RDI, R8, R9];
/// Of one of the runtime, after the context
pub const RT_ARGS: [Reg; abi::RT_ARGS] = [RSI, RDX, RCX, R8, R9];
pub const RT_RESULTS: [Reg; abi::RT_RESULTS] = [RAX, RDX];

pub struct Regs {
    /// For each value with How::Place
    pub at: Vec<Loc>,
    /// For each call, in the order of the code: what has to be saved, from where to where
    pub saves: Vec<Vec<(Loc, Loc)>>,
    /// Which of KEPT are used
    pub kept: Vec<Reg>,
    /// Places in the frame
    pub slots: u32,
}

pub fn slot(n: u32) -> Loc {
    Loc::At(RSP, 8 * n as i32)
}

/// Where values between functions go: a register each as long as there are some, then a word of `area` each.
pub fn between(kinds: impl Iterator<Item = Kind>, whole: &[Reg]) -> Vec<Loc> {
    let (mut w, mut f, mut a) = (0, 0, 0);
    kinds
        .map(|kind| {
            if kind == Kind::Float && f < abi::FLOAT_REGS {
                f += 1;
                Loc::Xmm(f as u8 - 1)
            } else if kind != Kind::Float && w < whole.len() {
                w += 1;
                Loc::Reg(whole[w - 1])
            } else {
                a += 1;
                area(a - 1)
            }
        })
        .collect()
}

pub fn area(n: usize) -> Loc {
    Loc::At(R15, abi::AREA + 8 * n as i32)
}

/// The same for a call of the runtime: the fixed ones in registers, all others through `area`
pub fn runtime(fixed: usize, all: usize, regs: &[Reg]) -> Vec<Loc> {
    (0..all).map(|i| if i < fixed { Loc::Reg(regs[i]) } else { area(i - fixed) }).collect()
}

fn meet(a: &[Range], b: &[Range]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].1 <= b[j].0 {
            i += 1;
        } else if b[j].1 <= a[i].0 {
            j += 1;
        } else {
            return true;
        }
    }
    false
}

/// When a register is taken, in order
#[derive(Default)]
struct Taken(Vec<Range>);

impl Taken {
    fn is_free(&self, ranges: &[Range]) -> bool {
        ranges.iter().all(|r| {
            let next = self.0.partition_point(|t| t.1 <= r.0);
            self.0.get(next).is_none_or(|t| t.0 >= r.1)
        })
    }
    fn take(&mut self, ranges: &[Range]) {
        for r in ranges {
            let next = self.0.partition_point(|t| t.1 <= r.0);
            let joins = next > 0 && self.0[next - 1].1 == r.0;
            if joins {
                self.0[next - 1].1 = r.1;
            } else {
                self.0.insert(next, *r);
            }
        }
    }
}

/// Two values that would like the same place, and how much, or one value and a register. Below 0: better not the same.
struct Wishes {
    values: Vec<Vec<(Val, i64)>>,
    regs: Vec<Vec<(Loc, i64)>>,
}

impl Wishes {
    fn same(&mut self, info: &Info, a: Val, b: Val, weight: i64) {
        if a != b && info.how[a as usize] == How::Place && info.how[b as usize] == How::Place {
            self.values[a as usize].push((b, weight));
            self.values[b as usize].push((a, weight));
        }
    }
    fn at(&mut self, v: Val, loc: Loc, weight: i64) {
        if !matches!(loc, Loc::At(..)) {
            self.regs[v as usize].push((loc, weight));
        }
    }
}

fn wishes(func: &Func, info: &Info) -> Wishes {
    let values = func.kinds.len();
    let mut w = Wishes { values: vec![Vec::new(); values], regs: vec![Vec::new(); values] };
    for (p, loc) in func.blocks[0].params.iter().zip(between(func.params.iter().copied(), &ARGS)) {
        w.at(*p, loc, ONCE as i64);
    }
    let kinds = |v: &[Val]| v.iter().map(|v| func.kinds[*v as usize]).collect::<Vec<_>>().into_iter();
    each(func, info, &mut |b, op, out| {
        let weight = info.weight[b as usize] as i64;
        let all = |w: &mut Wishes, values: &[Val], places: Vec<Loc>| {
            for (v, loc) in values.iter().zip(places) {
                w.at(*v, loc, weight);
            }
        };
        match op {
            Op::Bin(IntOp::Shl | IntOp::Shr | IntOp::Sar, a, by) => {
                w.same(info, out[0], *a, weight);
                w.at(*by, Loc::Reg(RCX), weight);
            }
            // The number itself is needed until the end, and these two registers are lost on the way.
            Op::Bin(IntOp::Div | IntOp::Rem, a, by) if whole(func, info, *by).is_some() => {
                w.at(*a, Loc::Reg(RAX), -weight);
                w.at(*a, Loc::Reg(RDX), -weight);
                w.same(info, out[0], *a, weight);
            }
            Op::Bin(op @ (IntOp::Div | IntOp::Rem), a, _) => {
                w.at(*a, Loc::Reg(RAX), weight);
                w.at(out[0], Loc::Reg(if *op == IntOp::Div { RAX } else { RDX }), weight);
            }
            Op::Bin(op, a, b) => {
                w.same(info, out[0], *a, weight);
                w.same(info, out[0], *b, if *op == IntOp::Sub { -weight } else { weight });
            }
            Op::Over(op, a, b) => {
                w.same(info, out[0], *a, weight);
                w.same(info, out[0], *b, if *op == OverOp::Sub { -weight } else { weight });
            }
            // The second one is in the way of the result.
            Op::Float2(op, a, b) => {
                let (a, b) = info.sides(*op, *a, *b);
                w.same(info, out[0], a, weight);
                if a != b {
                    w.same(info, out[0], b, -weight);
                }
            }
            Op::One(_, a) | Op::Select(_, a, _) => w.same(info, out[0], *a, weight),
            Op::Call(_, args) => {
                all(&mut w, args, between(kinds(args), &ARGS));
                all(&mut w, out, between(func_results(func, out), &RESULTS));
            }
            Op::CallPtr(_, args, results) => {
                all(&mut w, args, between(kinds(args), &ARGS));
                all(&mut w, out, between(results.iter().copied(), &RESULTS));
            }
            Op::Rt(n, args) => {
                let rt = &abi::TABLE[*n as usize];
                all(&mut w, args, runtime(rt.args.len(), args.len(), &RT_ARGS));
                all(&mut w, out, runtime(rt.results.len(), out.len(), &RT_RESULTS));
            }
            _ => {}
        }
    });
    for &b in &info.order {
        let code = &func.blocks[b as usize];
        code.end.ways(&mut |to| {
            // A way to a rare block is as rare as that one.
            let weight = info.weight[b as usize].min(info.weight[to.block as usize]) as i64;
            for (p, a) in func.blocks[to.block as usize].params.iter().zip(&to.args) {
                w.same(info, *p, *a, weight);
            }
        });
        if let tanda_ir::End::Ret(values) = &code.end {
            for (v, loc) in values.iter().zip(between(func.results.iter().copied(), &RESULTS)) {
                w.at(*v, loc, info.weight[b as usize] as i64);
            }
        }
    }
    w
}

fn func_results<'a>(func: &'a Func, out: &'a [Val]) -> impl Iterator<Item = Kind> + 'a {
    out.iter().map(|v| func.kinds[*v as usize])
}

/// `bare` has the blocks that run before there is a frame, if there are some: what is made there gets a register that calls lose. None when there
/// are not enough of them.
pub fn give(func: &Func, info: &Info, live: &Live, bare: Option<&[bool]>) -> Option<Regs> {
    let is_bare = |v: Val| bare.is_some_and(|bare| bare[info.def[v as usize].0 as usize]);
    let values = func.kinds.len();
    let mut wishes = wishes(func, info);
    for v in 0..values {
        // Two that are alive at the same time never have the same place.
        wishes.values[v].retain(|(o, _)| !meet(&live.ranges[v], &live.ranges[*o as usize]));
    }
    let mut taken: Vec<Taken> = (0..32).map(|_| Taken::default()).collect();
    for (r, at) in &live.spoiled {
        taken[*r as usize].take(&[(*at, *at + 1)]);
    }
    // What all calls before one cost together
    let mut costs = vec![0u64];
    for call in &live.calls {
        costs.push(costs[costs.len() - 1] + call.weight);
    }
    let lost = |ranges: &[Range]| -> u64 {
        ranges
            .iter()
            .map(|r| {
                let before = |at| costs[live.calls.partition_point(|c| c.at < at)];
                2 * (before(r.1) - before(r.0))
            })
            .sum()
    };

    let mut order: Vec<(u64, Val)> = (0..values as u32)
        .filter(|v| info.how[*v as usize] == How::Place && !live.ranges[*v as usize].is_empty())
        .map(|v| {
            let long: u64 = live.ranges[v as usize].iter().map(|r| u64::from(r.1 - r.0)).sum();
            (live.uses[v as usize].saturating_mul(1000) / (long + 8), v)
        })
        .collect();
    order.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut at: Vec<Option<Loc>> = vec![None; values];
    let mut kept: Vec<Reg> = Vec::new();
    let mut in_frame: Vec<Val> = Vec::new();
    let mut next = order.iter().map(|(_, v)| *v);
    // Friends of the one that was just served, as long as the register that it got is free for them
    let mut soon: Vec<Val> = Vec::new();
    let mut is_served = vec![false; values];
    while let Some(v) = soon.pop().or_else(|| next.next()) {
        if std::mem::replace(&mut is_served[v as usize], true) {
            continue;
        }
        let ranges = &live.ranges[v as usize];
        let uses = live.uses[v as usize];
        let calls = lost(ranges);
        let mut wished = [0i64; 32];
        // Values that would like the same register and have none yet: it should be free for them too.
        let mut friends: Vec<(Val, i64)> = Vec::new();
        for (other, weight) in &wishes.values[v as usize] {
            match at[*other as usize].map(number) {
                Some(Some(n)) => wished[n] += weight,
                None if *weight > 0 && friends.len() < 8 => friends.push((*other, *weight)),
                _ => {}
            }
        }
        for (loc, weight) in &wishes.regs[v as usize] {
            if let Some(n) = number(*loc) {
                wished[n] += weight;
            }
        }
        // The least cost, and among those the first one
        let mut best: Option<(i64, usize)> = None;
        let mut consider = |n: usize, cost: u64| {
            let mut cost = cost as i64 - wished[n];
            if cost < uses as i64 && best.is_none_or(|b| cost < b.0) && taken[n].is_free(ranges) {
                for (friend, weight) in &friends {
                    if !taken[n].is_free(&live.ranges[*friend as usize]) {
                        cost += weight;
                    }
                }
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, n));
                }
            }
        };
        if func.kinds[v as usize] == Kind::Float {
            for r in 0..FLOATS {
                consider(16 + r as usize, calls);
            }
        } else {
            for r in WHOLE.into_iter().filter(|r| !is_bare(v) || !KEPT.contains(r)) {
                // The first who uses such a register pays for keeping what the caller has in it.
                let cost = if !KEPT.contains(&r) {
                    calls
                } else if kept.contains(&r) {
                    0
                } else {
                    2 * ONCE
                };
                consider(r as usize, cost);
            }
        }
        match best {
            Some((_, n)) => {
                taken[n].take(ranges);
                let r = n as Reg;
                at[v as usize] = Some(if n >= 16 { Loc::Xmm(r - 16) } else { Loc::Reg(r) });
                if n < 16 && KEPT.contains(&r) && !kept.contains(&r) {
                    kept.push(r);
                }
                let close = friends.iter().filter(|(f, weight)| 4 * weight >= live.uses[*f as usize] as i64);
                soon.extend(close.map(|(f, _)| f).filter(|f| taken[n].is_free(&live.ranges[**f as usize])));
            }
            None if is_bare(v) => return None,
            None => in_frame.push(v),
        }
    }

    let mut slots: Vec<Taken> = Vec::new();
    // Where each value looks first. Those that are given on to a parameter try to have the same place, which saves copying.
    let mut home: Vec<u32> = vec![u32::MAX; values];
    let mut place = |v: Val| -> Loc {
        let ranges = &live.ranges[v as usize];
        let friend =
            wishes.values[v as usize].iter().map(|(o, _)| home[*o as usize]).find(|s| *s != u32::MAX && slots[*s as usize].is_free(ranges));
        let n = friend.or_else(|| slots.iter().position(|s| s.is_free(ranges)).map(|s| s as u32)).unwrap_or_else(|| {
            slots.push(Taken::default());
            slots.len() as u32 - 1
        });
        slots[n as usize].take(ranges);
        home[v as usize] = n;
        slot(n)
    };
    for v in in_frame {
        at[v as usize] = Some(place(v));
    }
    let mut saves: Vec<Vec<(Loc, Loc)>> = vec![Vec::new(); live.calls.len()];
    for (_, v) in &order {
        let loc = at[*v as usize].unwrap();
        let is_lost = match loc {
            Loc::Reg(r) => !KEPT.contains(&r),
            Loc::Xmm(_) => true,
            Loc::At(..) => false,
        };
        if !is_lost {
            continue;
        }
        let mut to = None;
        for r in &live.ranges[*v as usize] {
            let first = live.calls.partition_point(|c| c.at < r.0);
            let last = live.calls.partition_point(|c| c.at < r.1);
            for call in &mut saves[first..last] {
                let to = *to.get_or_insert_with(|| place(*v));
                call.push((loc, to));
            }
        }
    }
    kept.sort_unstable();
    // Who has no place is never asked for one.
    let at = at.into_iter().map(|loc| loc.unwrap_or(Loc::At(RSP, i32::MIN))).collect();
    Some(Regs { at, saves, kept, slots: slots.len() as u32 })
}

fn number(loc: Loc) -> Option<usize> {
    match loc {
        Loc::Reg(r) => Some(r as usize),
        Loc::Xmm(r) => Some(16 + r as usize),
        Loc::At(..) => None,
    }
}
