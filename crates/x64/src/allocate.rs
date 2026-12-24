//! Which value is in which register, and when on the stack: a linear scan that cuts lives into parts.
//!
//! **Positions.** The blocks stand one after the other, in the order of `order.rs`, and their instructions have numbers. Instruction k reads
//! at position 2k and writes at 2k + 1. The life of a register is a list of ranges, end not included: nothing is assumed about the way in
//! which blocks follow each other, so any order is right, and a good one gives good code.
//!
//! **Parts.** The scan takes one part after the other, by their beginnings, and finds the register where the part meets nobody, or where it
//! gets furthest. There it is cut, and the rest comes later. When an instruction needs a register and all are taken, the part that is needed
//! last gives its own back and is on the stack from there to its next use. A cut is moved to where it costs least, for example in front
//! of a loop. All parts of one value have the same place on the stack, and because a value never changes, that is written only once.
//!
//! **Moves.** A cut inside of a block is a move there. At the border of two blocks every value that is alive is moved from where the first
//! one leaves it to where the second one expects it, together with what the jump hands over.
//!
//! **Registers that instructions insist on**, such as rax for a division or everything that a call loses, are ranges that belong to nobody
//! (`NOBODY`) and are never cut.
use crate::convention::{usable, Pins};
use crate::machine::*;
use crate::order::Order;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

pub struct Placed {
    /// Every register in it is one of the processor or a place on the stack.
    pub code: Code,
    /// Places of 8 bytes on the stack
    pub slots: u32,
    /// Registers that are written, one bit for each
    pub writes: u32,
}

const NEVER: u32 = u32::MAX;
const NOBODY: u32 = u32::MAX;
const NOWHERE: Reg = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Need {
    /// A jump hands it over: any place will do.
    Any,
    /// Better in a register
    Want,
    Must,
}

#[derive(Debug, Clone, Default)]
struct Life {
    /// In order, without touching each other
    ranges: Vec<(u32, u32)>,
    /// Where it is read or written, in order
    uses: Vec<(u32, Need)>,
    /// Registers where it would like to be, because it is moved from or to there, and how much that saves
    hints: Vec<(Reg, u64)>,
    /// Position of the first and the last instruction that writes it. The beginning of the block for a parameter.
    first: u32,
    last: u32,
    /// Where it is defined, a position in `Order::blocks`
    block: u32,
    /// An argument that is on the stack already
    home: Option<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Part {
    v: u32,
    from: u32,
    to: u32,
    /// `STACK`: its place on the stack
    at: Reg,
}

struct Scan<'a> {
    code: &'a Code,
    order: &'a Order,
    /// First position of each block in the order, and the end of the last one
    starts: Vec<u32>,
    lives: Vec<Life>,
    parts: Vec<Part>,
    /// The parts of each value
    of: Vec<Vec<u32>>,
    /// For each register: beginning, end and part of each range that is taken
    taken: Vec<BTreeMap<u32, (u32, u32)>>,
    open: BinaryHeap<Reverse<(u32, u32)>>,
    usable: u32,
    /// Registers that some part has
    used: u32,
    /// Where the cold blocks begin
    cold: u32,
}

pub fn allocate(code: Code, order: &Order, pins: Pins) -> Result<Placed, String> {
    let mut scan = Scan {
        code: &code,
        order,
        starts: vec![],
        lives: vec![Life::default(); code.floats.len()],
        parts: vec![],
        of: vec![vec![]; code.floats.len()],
        taken: vec![BTreeMap::new(); VIRTUAL as usize],
        open: BinaryHeap::new(),
        usable: usable(pins),
        used: 0,
        cold: 0,
    };
    let inside = scan.lives()?;
    for v in 0..scan.lives.len() as u32 {
        let life = &scan.lives[v as usize];
        if let (Some(first), Some(last)) = (life.ranges.first(), life.ranges.last()) {
            let (from, to) = (first.0, last.1);
            scan.add(v, from, to);
        }
    }
    // Each step ends a part or goes on behind it, so this ends. A mistake must not hang the program that compiles.
    let mut budget = 1000 + 200 * (*scan.starts.last().unwrap() as u64 + scan.lives.len() as u64);
    while let Some(Reverse((_, part))) = scan.open.pop() {
        scan.place(part)?;
        budget = budget.checked_sub(1).ok_or("the registers were not given out in time")?;
    }
    Ok(scan.finish(&inside))
}

impl Scan<'_> {
    /// Finds the lives of all registers. Gives what is alive at the beginning of each block, without its parameters.
    fn lives(&mut self) -> Result<Vec<Vec<u32>>, String> {
        let code = self.code;
        let count = code.blocks.len();
        let mut at = 0u32;
        let mut place = vec![u32::MAX; count];
        for (i, b) in self.order.blocks.iter().enumerate() {
            if i == self.order.hot {
                self.cold = at;
            }
            place[*b as usize] = i as u32;
            self.starts.push(at);
            let len = code.blocks[*b as usize].ins.len() as u32 + 1;
            at = at.checked_add(2 * len).filter(|at| *at < 1 << 30).ok_or("the function is too large")?;
        }
        self.starts.push(at);
        if self.order.hot == self.order.blocks.len() {
            self.cold = at;
        }

        // Which blocks want a value that they do not make themselves
        let mut before: Vec<Vec<Label>> = vec![vec![]; count];
        let mut wanted: Vec<Vec<Label>> = vec![vec![]; code.floats.len()];
        let mut made = vec![u32::MAX; code.floats.len()];
        for b in &self.order.blocks {
            let block = &code.blocks[*b as usize];
            edges(&block.tail).iter().for_each(|e| before[e.to as usize].push(*b));
            block.params.iter().for_each(|p| made[(p - VIRTUAL) as usize] = *b);
            let mut see = |r: &mut Reg, role: Role| {
                if *r < VIRTUAL {
                    return;
                }
                let v = (*r - VIRTUAL) as usize;
                if matches!(role, Role::Def | Role::MustDef) {
                    made[v] = *b;
                } else if wanted[v].last() != Some(b) {
                    wanted[v].push(*b);
                }
            };
            for ins in &block.ins {
                registers(&mut ins.clone(), &mut see);
            }
            tail_registers(&mut block.tail.clone(), &mut see);
            for from in edges(&block.tail).iter().flat_map(|e| &e.args) {
                if let From::Reg(mut r) = *from {
                    see(&mut r, Role::Use);
                }
            }
        }
        let mut inside: Vec<Vec<u32>> = vec![vec![]; count];
        let mut seen = vec![u32::MAX; count];
        for (v, blocks) in wanted.into_iter().enumerate() {
            let mut open = blocks;
            while let Some(b) = open.pop() {
                if b == made[v] || seen[b as usize] == v as u32 {
                    continue;
                }
                if b == 0 || made[v] == u32::MAX {
                    return Err(format!("register {v} is read and never written"));
                }
                seen[b as usize] = v as u32;
                inside[b as usize].push(v as u32);
                open.extend(&before[b as usize]);
            }
        }

        // From the end to the beginning
        let mut end = vec![0u32; code.floats.len()];
        let mut fixed = [0u32; VIRTUAL as usize];
        let mut alive: Vec<u32> = vec![];
        for (i, b) in self.order.blocks.iter().enumerate().rev() {
            let block = &code.blocks[*b as usize];
            let (start, stop) = (self.starts[i], self.starts[i + 1]);
            let weight = self.order.weight[*b as usize];
            for edge in edges(&block.tail) {
                for v in &inside[edge.to as usize] {
                    if end[*v as usize] == 0 {
                        end[*v as usize] = stop;
                        alive.push(*v);
                    }
                }
                for (from, param) in edge.args.iter().zip(&code.blocks[edge.to as usize].params) {
                    let From::Reg(r) = *from else { continue };
                    if r < VIRTUAL {
                        continue;
                    }
                    let v = r - VIRTUAL;
                    if end[v as usize] == 0 {
                        end[v as usize] = stop;
                        alive.push(v);
                    }
                    self.lives[v as usize].uses.push((stop - 1, Need::Any));
                    self.lives[v as usize].hints.push((*param, weight));
                    self.lives[(param - VIRTUAL) as usize].hints.push((r, weight));
                }
            }
            for k in (0..=block.ins.len()).rev() {
                let at = start + 2 * k as u32;
                let mut all: Vec<(Reg, Role)> = vec![];
                let mut hidden_ones = (0, 0);
                if let Some(ins) = block.ins.get(k) {
                    registers(&mut ins.clone(), &mut |r, role| all.push((*r, role)));
                    hidden_ones = hidden(ins);
                    if let Ins::Moves(moves) = ins {
                        for (to, from) in moves {
                            let From::Reg(from) = *from else { continue };
                            if *to >= VIRTUAL {
                                self.lives[(to - VIRTUAL) as usize].hints.push((from, weight));
                            }
                            if from >= VIRTUAL {
                                self.lives[(from - VIRTUAL) as usize].hints.push((*to, weight));
                            }
                        }
                    }
                    if let Ins::Arg(to, n) = ins {
                        self.lives[(to - VIRTUAL) as usize].home = Some(*n);
                    }
                } else {
                    tail_registers(&mut block.tail.clone(), &mut |r, role| all.push((*r, role)));
                    if let Tail::Return(registers, _) = &block.tail {
                        hidden_ones.0 = registers.iter().fold(0, |all, r| all | 1 << r);
                    }
                }
                let writes = |role: Role| matches!(role, Role::Def | Role::MustDef);
                for (r, role) in &all {
                    if *r < VIRTUAL {
                        if writes(*role) {
                            hidden_ones.1 |= 1 << r;
                        } else {
                            hidden_ones.0 |= 1 << r;
                        }
                        continue;
                    }
                    let v = (r - VIRTUAL) as usize;
                    if *role == Role::Change {
                        // Read and written: it stays alive.
                        if end[v] == 0 {
                            end[v] = at + 2;
                            alive.push(v as u32);
                        }
                        let life = &mut self.lives[v];
                        life.uses.push((at + 1, Need::Must));
                        life.last = life.last.max(at + 1);
                    } else if writes(*role) {
                        let life = &mut self.lives[v];
                        life.ranges.push((at + 1, end[v].max(at + 2)));
                        life.uses.push((at + 1, if *role == Role::MustDef { Need::Must } else { Need::Want }));
                        life.first = at + 1;
                        life.last = life.last.max(at + 1);
                        life.block = i as u32;
                        end[v] = 0;
                    }
                }
                for r in 0..VIRTUAL {
                    let bit = 1 << r & self.usable;
                    if hidden_ones.1 & bit != 0 {
                        self.fix(r, at + 1, fixed[r as usize].max(at + 2));
                        fixed[r as usize] = 0;
                    }
                }
                for r in 0..VIRTUAL {
                    if hidden_ones.0 & 1 << r & self.usable != 0 && fixed[r as usize] == 0 {
                        fixed[r as usize] = at + 1;
                    }
                }
                for (r, role) in &all {
                    if *r < VIRTUAL || writes(*role) {
                        continue;
                    }
                    let v = (r - VIRTUAL) as usize;
                    if end[v] == 0 {
                        end[v] = at + 1;
                        alive.push(v as u32);
                    }
                    let need = if *role == Role::Use { Need::Want } else { Need::Must };
                    self.lives[v].uses.push((at, need));
                }
            }
            for r in 0..VIRTUAL {
                if fixed[r as usize] != 0 {
                    self.fix(r, start, fixed[r as usize]);
                    fixed[r as usize] = 0;
                }
            }
            for p in &block.params {
                let v = (p - VIRTUAL) as usize;
                let life = &mut self.lives[v];
                // Nobody reads it: it gets no part, and nothing is moved for it.
                if end[v] != 0 {
                    life.ranges.push((start, end[v]));
                }
                (life.first, life.last, life.block) = (start, start, i as u32);
                end[v] = 0;
            }
            for v in alive.drain(..) {
                if end[v as usize] != 0 {
                    self.lives[v as usize].ranges.push((start, end[v as usize]));
                    end[v as usize] = 0;
                }
            }
        }
        for life in &mut self.lives {
            // What an instruction needs most comes first and stays alone.
            life.uses.sort_unstable_by_key(|u| (u.0, Reverse(u.1)));
            life.uses.dedup_by_key(|u| u.0);
            // From the end to the beginning, and neighbors become one.
            let mut ranges: Vec<(u32, u32)> = vec![];
            for (from, to) in life.ranges.drain(..).rev() {
                match ranges.last_mut() {
                    Some(last) if last.1 == from => last.1 = to,
                    _ => ranges.push((from, to)),
                }
            }
            life.ranges = ranges;
        }
        Ok(inside)
    }

    /// A range that no value can have
    fn fix(&mut self, r: Reg, from: u32, to: u32) {
        let taken = &mut self.taken[r as usize];
        // They come from the end to the beginning.
        let to = match taken.first_key_value() {
            Some((next, (end, _))) if *next <= to => {
                let (next, end) = (*next, *end);
                taken.remove(&next);
                end.max(to)
            }
            _ => to,
        };
        taken.insert(from, (to, NOBODY));
    }

    fn add(&mut self, v: u32, from: u32, to: u32) {
        let id = self.parts.len() as u32;
        self.parts.push(Part { v, from, to, at: NOWHERE });
        self.of[v as usize].push(id);
        self.open.push(Reverse((from, id)));
    }

    /// The ranges of a part. A cut between reading and writing is made in front of the instruction, so the part has its register there too.
    fn ranges(&self, part: Part) -> Vec<(u32, u32)> {
        let life = &self.lives[part.v as usize];
        let early = part.from % 2 == 1 && part.from != life.first;
        let first = life.ranges.partition_point(|r| r.1 <= part.from);
        let mut all: Vec<(u32, u32)> = vec![];
        for (from, to) in &life.ranges[first..] {
            if *from >= part.to {
                break;
            }
            all.push(((*from).max(part.from), (*to).min(part.to)));
        }
        if let Some(range) = all.first_mut().filter(|r| early && r.0 == part.from) {
            range.0 -= 1;
        }
        all
    }

    /// The first position where somebody else has the register
    fn free_until(&self, r: Reg, ranges: &[(u32, u32)]) -> u32 {
        let taken = &self.taken[r as usize];
        for (from, to) in ranges {
            if taken.range(..=from).next_back().is_some_and(|(_, (end, _))| end > from) {
                return *from;
            }
            if let Some((next, _)) = taken.range(from + 1..*to).next() {
                return *next;
            }
        }
        NEVER
    }

    fn take(&mut self, id: u32, r: Reg) {
        self.parts[id as usize].at = r;
        for (from, to) in self.ranges(self.parts[id as usize]) {
            self.taken[r as usize].insert(from, (to, id));
        }
        self.used |= 1 << r;
    }

    fn give_back(&mut self, id: u32) {
        let part = self.parts[id as usize];
        for (from, _) in self.ranges(part) {
            self.taken[part.at as usize].remove(&from);
        }
    }

    /// The first use in this part at this position or later
    fn next_use(&self, part: Part, from: u32, least: Need) -> Option<(u32, Need)> {
        let uses = &self.lives[part.v as usize].uses;
        let first = uses.partition_point(|u| u.0 < from.max(part.from));
        uses[first..].iter().take_while(|u| u.0 < part.to).find(|u| u.1 >= least).copied()
    }

    /// The last use in this part before this position
    fn last_use(&self, part: Part, before: u32) -> Option<u32> {
        let uses = &self.lives[part.v as usize].uses;
        let end = uses.partition_point(|u| u.0 < before.min(part.to));
        uses[..end].last().map(|u| u.0).filter(|at| *at >= part.from)
    }

    /// Which block of the order a position is in
    fn block(&self, at: u32) -> usize {
        self.starts.partition_point(|s| *s <= at) - 1
    }

    /// The best place for a cut from `low` to `high`, both included
    fn cut(&self, low: u32, high: u32) -> u32 {
        let near = if high % 2 == 1 && high > low { high - 1 } else { high };
        if low >= high {
            return high;
        }
        let (first, last) = (self.block(low), self.block(high));
        let label = |i: usize| self.order.blocks[i] as usize;
        let mut best = (self.order.weight[label(last)], near);
        for i in (first..=last).rev() {
            let start = self.starts[i];
            if start < low {
                break;
            }
            // In front of a loop it costs what it costs there, not what it costs in the loop.
            let mut weight = self.order.weight[label(i)];
            if self.order.head[label(i)] {
                weight >>= 3;
            }
            if weight < best.0 {
                best = (weight, start);
            }
        }
        best.1
    }

    /// How much the uses before this position are worth
    fn covered(&self, part: Part, until: u32) -> u64 {
        let uses = &self.lives[part.v as usize].uses;
        let first = uses.partition_point(|u| u.0 < part.from);
        let (mut sum, mut block, mut weight) = (0u64, usize::MAX, 0);
        for (at, _) in uses[first..].iter().take_while(|u| u.0 < until.min(part.to)) {
            if block == usize::MAX || *at >= self.starts[block + 1] {
                block = self.block(*at);
                weight = self.order.weight[self.order.blocks[block] as usize];
            }
            sum = sum.saturating_add(weight);
        }
        sum
    }

    fn wishes(&self, v: u32) -> [u64; VIRTUAL as usize] {
        let mut wishes = [0u64; VIRTUAL as usize];
        for (r, weight) in &self.lives[v as usize].hints {
            if *r < VIRTUAL {
                wishes[*r as usize] += weight;
                continue;
            }
            for id in &self.of[(r - VIRTUAL) as usize] {
                let at = self.parts[*id as usize].at;
                if at < VIRTUAL {
                    wishes[at as usize] += weight;
                    break;
                }
            }
        }
        wishes
    }

    fn place(&mut self, id: u32) -> Result<(), String> {
        let part = self.parts[id as usize];
        let float = self.code.floats[part.v as usize];
        let class = self.usable & if float { 0xffff << 16 } else { 0xffff };
        let registers: Vec<Reg> = (0..VIRTUAL).filter(|r| class >> r & 1 == 1).collect();
        let first = self.next_use(part, part.from, Need::Any);
        let must = matches!(first, Some((at, Need::Must)) if at <= part.from);

        let ranges = self.ranges(part);
        let wishes = self.wishes(part.v);
        let free: Vec<u32> = registers.iter().map(|r| self.free_until(*r, &ranges)).collect();
        // One that is free all the time. One that was used before costs the callers of this function nothing new.
        let whole = |i: &usize| free[*i] == NEVER;
        let rank = |i: &usize| (wishes[registers[*i] as usize], self.used >> registers[*i] & 1, Reverse(*i));
        let mut best = (0..registers.len()).filter(whole).max_by_key(rank);
        // One that somebody else has only in cold code is better when it saves a move.
        let wish = best.map_or(0, |i| wishes[registers[i] as usize]);
        if self.cold > part.from {
            let nearly = (0..registers.len()).filter(|i| free[*i] >= self.cold && wishes[registers[*i] as usize] > wish);
            if let Some(i) = nearly.max_by_key(|i| wishes[registers[*i] as usize]) {
                best = Some(i);
            }
        }
        if best.is_none() {
            let start = ranges[0].0;
            let some = (0..registers.len()).filter(|i| free[*i] > start && free[*i] > part.from);
            best = some.max_by_key(|i| (self.covered(part, free[*i]), wishes[registers[*i] as usize], free[*i], Reverse(*i)));
            // Nothing is won when it is not used before it has to go.
            best = best.filter(|i| self.covered(part, free[*i]) > 0);
        }
        // It comes from the stack for one single use that can read it there.
        if let (Some((at, Need::Want)), Some(i)) = (first, best) {
            let until = free[i].min(part.to);
            let before = self.of[part.v as usize].iter().any(|p| {
                let p = self.parts[*p as usize];
                p.to == part.from && p.at == STACK
            });
            if at == part.from && before && self.next_use(part, at + 1, Need::Any).is_none_or(|next| next.0 >= until) {
                self.on_stack(id, part.from + 1);
                return Ok(());
            }
        }
        if let Some(i) = best {
            self.settle(id, registers[i], free[i]);
            return Ok(());
        }
        if !must {
            // In a loop it is worth it to send somebody away who is not needed there.
            let far = first.filter(|u| u.1 >= Need::Want).and_then(|u| self.loop_end(u.0));
            let far = far.filter(|end| self.loop_end(part.from) == Some(*end));
            if let Some((r, victim)) = far.and_then(|end| self.victim(part, &ranges, &registers, end)) {
                self.send_away(victim, part.from);
                let until = self.free_until(r, &ranges);
                self.settle(id, r, until);
                return Ok(());
            }
            self.on_stack(id, part.from + 1);
            return Ok(());
        }
        let Some((r, victim)) = self.victim(part, &ranges, &registers, 0) else {
            return Err("an instruction needs more registers than there are".into());
        };
        self.send_away(victim, part.from);
        let until = self.free_until(r, &ranges);
        self.settle(id, r, until);
        Ok(())
    }

    /// Where the innermost loop around a position ends
    fn loop_end(&self, at: u32) -> Option<u32> {
        let i = self.block(at);
        let depth = |i: usize| self.order.depth[self.order.blocks[i] as usize];
        if depth(i) == 0 || i >= self.order.hot {
            return None;
        }
        let after = (i + 1..self.order.hot).find(|j| depth(*j) < depth(i)).unwrap_or(self.order.hot);
        Some(self.starts[after])
    }

    /// The register whose owner is needed last, not before `least`, and which is free for the first instruction of the part when that one
    /// goes away.
    fn victim(&self, part: Part, ranges: &[(u32, u32)], registers: &[Reg], least: u32) -> Option<(Reg, u32)> {
        let first = (ranges[0].0, (part.from / 2 + 1) * 2);
        let mut best: Option<(u32, Reg, u32)> = None;
        for r in registers {
            let taken = &self.taken[*r as usize];
            let mut owners = taken.range(..first.1).rev().take_while(|(_, (end, _))| *end > first.0);
            let Some((_, (_, owner))) = owners.next() else { continue };
            if owners.next().is_some() || *owner == NOBODY {
                continue;
            }
            let other = self.parts[*owner as usize];
            // Somebody who begins or is used at this very instruction needs the register himself.
            let next = self.next_use(other, first.0 / 2 * 2, Need::Any).map_or(NEVER, |u| u.0);
            if next / 2 <= part.from / 2 || next < least || other.from > part.from {
                continue;
            }
            if best.is_none_or(|b| next > b.0) {
                best = Some((next, *r, *owner));
            }
        }
        best.map(|b| (b.1, b.2))
    }

    /// Cuts a part that has a register, so that the register is free from this position on. The rest comes back for its next use.
    fn send_away(&mut self, id: u32, at: u32) {
        let part = self.parts[id as usize];
        self.give_back(id);
        let low = self.last_use(part, at).map_or(part.from, |last| last + 1);
        let cut = self.cut(low, at);
        if cut <= part.from {
            return self.on_stack(id, at + 1);
        }
        self.parts[id as usize].to = cut;
        self.take(id, part.at);
        let rest = self.parts.len() as u32;
        self.parts.push(Part { from: cut, at: NOWHERE, ..part });
        self.of[part.v as usize].push(rest);
        self.on_stack(rest, at + 1);
    }

    /// Gives a part this register, until somebody else has it.
    fn settle(&mut self, id: u32, r: Reg, until: u32) {
        let part = self.parts[id as usize];
        if until < part.to {
            let low = self.last_use(part, until).map_or(part.from + 1, |last| last + 1);
            let cut = self.cut(low.min(until), until);
            self.parts[id as usize].to = cut;
            self.add(part.v, cut, part.to);
        }
        self.take(id, r);
    }

    /// The part is on the stack until its next use that wants a register, at `from` or later.
    fn on_stack(&mut self, id: u32, from: u32) {
        let part = self.parts[id as usize];
        self.parts[id as usize].at = STACK;
        if let Some((next, _)) = self.next_use(part, from, Need::Want) {
            let cut = self.cut(from, next);
            self.parts[id as usize].to = cut;
            self.add(part.v, cut, part.to);
        }
    }

    // What comes out

    fn finish(mut self, inside: &[Vec<u32>]) -> Placed {
        for parts in &mut self.of {
            parts.sort_unstable_by_key(|p| self.parts[*p as usize].from);
        }
        let mut writes = self.writes(inside);
        let slots = self.slots();
        let mut code = self.code.clone();
        let mut written = 0;
        for (i, b) in self.order.blocks.iter().enumerate() {
            let block = &mut code.blocks[*b as usize];
            let old = std::mem::take(&mut block.ins);
            let start = self.starts[i];
            let mut new = vec![];
            let put = |moves: Option<Vec<(Reg, From)>>, new: &mut Vec<Ins>| {
                let real = |m: Reg| self.real(m, &slots.at);
                let moves: Vec<(Reg, From)> = moves
                    .into_iter()
                    .flatten()
                    .map(|(to, from)| {
                        let from = if let From::Reg(r) = from { From::Reg(real(r)) } else { from };
                        (real(to), from)
                    })
                    .collect();
                if !moves.is_empty() {
                    new.push(Ins::Moves(moves));
                }
            };
            put(writes.start.remove(b), &mut new);
            put(writes.after.remove(&start), &mut new);
            for (k, mut ins) in old.into_iter().chain([Ins::Moves(vec![])]).enumerate() {
                let at = start + 2 * k as u32;
                let last = k == (self.starts[i + 1] - start) as usize / 2 - 1;
                put(writes.before.remove(&(at / 2)), &mut new);
                if last {
                    break;
                }
                registers(&mut ins, &mut |r, role| {
                    if *r >= VIRTUAL {
                        let writes = matches!(role, Role::Def | Role::MustDef | Role::Change);
                        *r = self.real(self.at(*r - VIRTUAL, at + writes as u32), &slots.at);
                    }
                    if *r < VIRTUAL && !matches!(role, Role::Use | Role::MustUse) {
                        written |= 1 << *r;
                    }
                });
                written |= hidden(&ins).1;
                new.push(ins);
                put(writes.after.remove(&(at + 1)), &mut new);
            }
            let at = self.starts[i + 1] - 2;
            tail_registers(&mut block.tail, &mut |r, _| *r = self.real(self.at(*r - VIRTUAL, at), &slots.at));
            put(writes.end.remove(b), &mut new);
            for edge in edges_mut(&mut block.tail) {
                edge.args.clear();
            }
            block.params.clear();
            for ins in &new {
                if let Ins::Moves(moves) = ins {
                    written |= moves.iter().filter(|m| m.0 < VIRTUAL).fold(0, |all, m| all | 1 << m.0);
                }
            }
            block.ins = new;
        }
        Placed { code, slots: slots.count, writes: written }
    }

    /// A register, or `STACK | v` for the place on the stack that `v` has
    fn at(&self, v: u32, at: u32) -> Reg {
        let parts = &self.of[v as usize];
        let i = parts.partition_point(|p| self.parts[*p as usize].from <= at);
        match self.parts[parts[i.max(1) - 1] as usize].at {
            STACK => STACK | v,
            r => r,
        }
    }

    fn real(&self, at: Reg, slots: &[u32]) -> Reg {
        if at & STACK == 0 {
            return at;
        }
        let v = (at & !STACK) as usize;
        match self.lives[v].home {
            Some(n) => STACK | HOME | n,
            None => STACK | slots[v],
        }
    }

    /// All moves that the cuts and the borders of blocks need
    fn writes(&self, inside: &[Vec<u32>]) -> Writes {
        let mut w = Writes::default();
        // For each value the moves from a register to its place on the stack: how much they cost together
        let mut cost: BTreeMap<u32, u64> = BTreeMap::new();
        let mut saves: Vec<(u32, Reg, Site)> = vec![];
        let mut add = |v: u32, from: Reg, to: Reg, site: Site, weight: u64, w: &mut Writes| {
            if from == to {
                return;
            }
            if to & STACK != 0 {
                *cost.entry(v).or_default() += weight;
                saves.push((v, from, site));
            } else {
                w.list(site).push((to, From::Reg(from)));
            }
        };
        for (v, parts) in self.of.iter().enumerate() {
            let life = &self.lives[v];
            for pair in parts.windows(2) {
                let cut = self.parts[pair[1] as usize].from;
                let i = self.block(cut);
                let first = life.ranges.partition_point(|r| r.1 <= cut);
                let through = life.ranges.get(first).is_some_and(|r| r.0 < cut);
                if self.starts[i] == cut || !through {
                    continue;
                }
                let v = v as u32;
                let weight = self.order.weight[self.order.blocks[i] as usize];
                add(v, self.at(v, cut - 1), self.at(v, cut), Site::Before(cut / 2), weight, &mut w);
            }
        }
        let mut place = vec![0; self.code.blocks.len()];
        self.order.blocks.iter().enumerate().for_each(|(i, b)| place[*b as usize] = i);
        for (i, b) in self.order.blocks.iter().enumerate() {
            let tail = &self.code.blocks[*b as usize].tail;
            let ways = edges(tail);
            for edge in &ways {
                let start = self.starts[place[edge.to as usize]];
                let end = self.starts[i + 1] - 1;
                // The other one has one way in when this one has several ways out: `order::split` made sure of that.
                let single = ways.len() == 1;
                let site = if single { Site::End(*b) } else { Site::Start(edge.to) };
                let weight = self.order.weight[if single { *b } else { edge.to } as usize];
                for v in &inside[edge.to as usize] {
                    add(*v, self.at(*v, end), self.at(*v, start), site, weight, &mut w);
                }
                for (from, param) in edge.args.iter().zip(&self.code.blocks[edge.to as usize].params) {
                    let param = param - VIRTUAL;
                    if self.of[param as usize].is_empty() {
                        continue;
                    }
                    let from = match *from {
                        From::Reg(r) if r >= VIRTUAL => From::Reg(self.at(r - VIRTUAL, end)),
                        other => other,
                    };
                    let to = self.at(param, start);
                    if from != From::Reg(to) {
                        w.list(site).push((to, from));
                    }
                }
            }
        }
        // A value never changes, so one write is enough: where it is made, when the others cost more together.
        let mut once: BTreeSet<u32> = BTreeSet::new();
        for (v, cost) in &cost {
            let life = &self.lives[*v as usize];
            let label = self.order.blocks[life.block as usize];
            let at = self.at(*v, life.last);
            let there = life.home.is_some() || at & STACK != 0;
            // Not for a little cold code more: perhaps the value is not needed on the most frequent way.
            let weight = self.order.weight[label as usize];
            if there || *cost >= weight + weight / 2 {
                once.insert(*v);
                if !there {
                    w.after.entry(life.last).or_default().push((STACK | v, From::Reg(at)));
                }
            }
        }
        for (v, from, site) in saves {
            let life = &self.lives[v as usize];
            // While it is still being made, it does change.
            let early = matches!(site, Site::Before(k) if 2 * k > life.first && 2 * k <= life.last);
            if early || !once.contains(&v) {
                w.list(site).push((STACK | v, From::Reg(from)));
            }
        }
        w
    }

    /// Gives each value that is on the stack at some time a place there. Two that are never alive at the same time can share one.
    fn slots(&self) -> Slots {
        let mut at = vec![0; self.lives.len()];
        let mut all: Vec<(u32, u32, u32)> = vec![];
        for (v, parts) in self.of.iter().enumerate() {
            let life = &self.lives[v];
            if life.home.is_none() && parts.iter().any(|p| self.parts[*p as usize].at == STACK) {
                all.push((life.ranges[0].0, life.ranges[life.ranges.len() - 1].1, v as u32));
            }
        }
        all.sort_unstable();
        let mut count = 0;
        let mut busy: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
        let mut free: Vec<u32> = vec![];
        for (from, to, v) in all {
            while busy.peek().is_some_and(|Reverse((end, _))| *end <= from) {
                free.push(busy.pop().unwrap().0 .1);
            }
            let slot = free.pop().unwrap_or_else(|| {
                count += 1;
                count - 1
            });
            at[v as usize] = slot;
            busy.push(Reverse((to, slot)));
        }
        Slots { at, count }
    }
}

struct Slots {
    at: Vec<u32>,
    count: u32,
}

/// Where moves are put in
#[derive(Debug, Clone, Copy)]
enum Site {
    /// In front of the instruction with this number
    Before(u32),
    /// At the beginning or in front of the jump at the end of this block
    Start(Label),
    End(Label),
}

type Moves = Vec<(Reg, From)>;

#[derive(Default)]
struct Writes {
    before: BTreeMap<u32, Moves>,
    /// Behind the write at this position, which is the beginning of a block for a parameter
    after: BTreeMap<u32, Moves>,
    start: BTreeMap<Label, Moves>,
    end: BTreeMap<Label, Moves>,
}

impl Writes {
    fn list(&mut self, site: Site) -> &mut Moves {
        match site {
            Site::Before(k) => self.before.entry(k).or_default(),
            Site::Start(b) => self.start.entry(b).or_default(),
            Site::End(b) => self.end.entry(b).or_default(),
        }
    }
}
