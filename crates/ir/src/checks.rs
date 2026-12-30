//! What is known already is not asked again: loads, comparisons and addresses whose answer cannot have changed go away, and with them the
//! ways that nobody can take any more, such as the one for an index that is outside. docs/ir.md, "Passes", has the rules.
//!
//! What is known at a place is a list of cells of memory with their values, and a list of facts about values. It goes from block to block:
//! where several ways meet, only that stays on which all agree, with the names of the parameters for what each way gave them. Around a
//! loop it is first believed that everything stays, and this is looked at again until nothing changes. So each belief rests on what came
//! before it in the run of the program, never on itself.
//!
//! Nothing is moved, and nothing is taken away that somebody could see: only operations that do nothing but make a value, and ways that
//! cannot be taken.
use crate::abi::TABLE;
use crate::flow::Flow;
use crate::*;
use std::collections::BTreeMap;
use std::rc::Rc;

/// A function with more blocks than this stays as it is, because what is known has to be kept for each of them.
const MOST_BLOCKS: usize = 10_000;
/// More cells or facts than this are not kept at one place.
const MOST: usize = 160;
/// When it is not settled after so many rounds, the function stays as it is.
const MOST_ROUNDS: usize = 20;

/// Asks nothing twice, in every function. The module has to be one that `verify` and `verify_ownership` accept, and is one afterwards. Its
/// functions give the same as before, with the same steps, errors and calls of the runtime.
pub fn fewer_checks(module: &mut Module) {
    // Whose address is taken gets the block of a function value first, without owning it.
    let mut codes = vec![false; module.funcs.len()];
    for inst in module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts) {
        if let Op::Func(f) = inst.op {
            codes[f as usize] = true;
        }
    }
    for (at, func) in module.funcs.iter_mut().enumerate() {
        // Where a block became one with the next, addresses in it are known that were not before.
        for _ in 0..4 {
            if func.blocks.len() > MOST_BLOCKS || !one_round(func, &codes, at) {
                break;
            }
        }
    }
}

/// Gives whether another round may find more.
fn one_round(func: &mut Func, codes: &[bool], at: usize) -> bool {
    let mut known = Known::new(func, codes, at);
    if !known.settle() {
        return false;
    }
    let (is, goes) = (known.is, known.goes);
    change(func, &is, &goes)
}

/// What a value is: an older one, or a number that is known
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Is {
    // Numbers come first, so that they are taken before names.
    Int(i64),
    Bool(bool),
    /// Its bits
    Float(u64),
    Null,
    Val(Val),
}

/// A place inside of a block on the heap
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    /// A ptr
    root: Val,
    /// The index of an `item`, which is not negative, and its size
    index: Option<(Val, u32)>,
    at: i64,
    /// `Mem` as a number, to have an order
    mem: u8,
}

const MEMS: [Mem; 6] = [Mem::Int, Mem::Tag, Mem::Bool, Mem::Float, Mem::Ptr, Mem::Addr];

fn number(mem: Mem) -> u8 {
    MEMS.iter().position(|m| *m == mem).unwrap_or(0) as u8
}

impl Cell {
    fn size(&self) -> i64 {
        MEMS[self.mem as usize].size() as i64
    }

    /// How many references the block has
    fn is_count(&self) -> bool {
        self.index.is_none() && self.at < 8
    }

    /// Whether the two may be, or have in common, the same bytes. Two blocks have nothing in common, so when the roots are not the same, it
    /// is asked for the case that they are two names of one block.
    fn meets(&self, other: &Cell) -> bool {
        let far = other.at.wrapping_sub(self.at);
        let exact = far < self.size() && -far < other.size();
        if self.root == other.root && self.index == other.index {
            return exact;
        }
        let size = match (self.index, other.index) {
            (None, None) => return exact,
            // What is before the first item cannot be an item.
            (None, Some(_)) if self.at + self.size() <= other.at => return false,
            (Some(_), None) if other.at + other.size() <= self.at => return false,
            (Some((_, a)), Some((_, b))) => common(a, b),
            (Some((_, a)), None) | (None, Some((_, a))) => a,
        } as i64;
        // Whatever the indexes are, the distance is `far` and some times `size`.
        if size == 0 {
            return exact;
        }
        let far = far.rem_euclid(size);
        far < self.size() || size - far < other.size()
    }
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        common(b, a % b)
    }
}

/// Something that holds
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fact {
    NotNegative(Is),
    /// A Bool that is this
    Bool(Is, bool),
    Eq(Is, Is),
    Ne(Is, Is),
    Lt(Is, Is),
    Le(Is, Is),
    /// Without sign
    Ult(Is, Is),
    NotUlt(Is, Is),
}

impl Fact {
    fn with(self, f: &dyn Fn(Is) -> Is) -> Fact {
        match self {
            Fact::NotNegative(a) => Fact::NotNegative(f(a)),
            Fact::Bool(a, is) => Fact::Bool(f(a), is),
            Fact::Eq(a, b) => Fact::Eq(f(a), f(b)),
            Fact::Ne(a, b) => Fact::Ne(f(a), f(b)),
            Fact::Lt(a, b) => Fact::Lt(f(a), f(b)),
            Fact::Le(a, b) => Fact::Le(f(a), f(b)),
            Fact::Ult(a, b) => Fact::Ult(f(a), f(b)),
            Fact::NotUlt(a, b) => Fact::NotUlt(f(a), f(b)),
        }
    }
}

/// What is known at one place, both lists in order. A cell may be there with several names for its value.
///
/// Each list is shared by the places that know the same, and copied only by the one that changes it. Every way out of every block keeps what
/// is known there, and most blocks, such as those that give a value back after an error, change nothing.
#[derive(Debug, Clone, PartialEq, Default)]
struct Here {
    cells: Rc<Vec<(Cell, Is)>>,
    facts: Rc<Vec<Fact>>,
}

/// Puts `x` at `at` of this list, which others that share it keep as it is.
fn insert<T: Copy>(list: &mut Rc<Vec<T>>, at: usize, x: T) {
    match Rc::get_mut(list) {
        Some(own) => own.insert(at, x),
        None => {
            let mut new = Vec::with_capacity(list.len() + 4);
            new.extend_from_slice(&list[..at]);
            new.push(x);
            new.extend_from_slice(&list[at..]);
            *list = Rc::new(new);
        }
    }
}

/// Like `Vec::retain`, which asks once about each in order. The list is only copied when something goes.
fn keep<T: Copy>(list: &mut Rc<Vec<T>>, mut stays: impl FnMut(&T) -> bool) {
    let Some(first) = list.iter().position(|x| !stays(x)) else { return };
    match Rc::get_mut(list) {
        Some(own) => {
            let mut at = 0;
            own.retain(|x| {
                let kept = at < first || at > first && stays(x);
                at += 1;
                kept
            });
        }
        None => {
            let mut new = list[..first].to_vec();
            new.extend(list[first + 1..].iter().copied().filter(|x| stays(x)));
            *list = Rc::new(new);
        }
    }
}

impl Here {
    fn cell(&self, cell: &Cell) -> Option<Is> {
        let at = self.cells.partition_point(|(c, _)| c < cell);
        self.cells.get(at).filter(|(c, _)| c == cell).map(|(_, is)| *is)
    }

    fn note(&mut self, cell: Cell, is: Is) {
        if let (Err(i), true) = (self.cells.binary_search(&(cell, is)), self.cells.len() < MOST) {
            insert(&mut self.cells, i, (cell, is));
        }
    }

    fn holds(&self, fact: Fact) -> bool {
        self.facts.binary_search(&fact).is_ok()
    }

    fn learn(&mut self, fact: Fact) {
        if let (Err(i), true) = (self.facts.binary_search(&fact), self.facts.len() < MOST) {
            insert(&mut self.facts, i, fact);
        }
    }

    /// Something is stored in this place.
    fn write(&mut self, to: &Cell) {
        keep(&mut self.cells, |(cell, _)| !cell.meets(to));
    }

    fn not_negative(&self, a: Is) -> bool {
        match a {
            Is::Int(n) => n >= 0,
            _ => self.holds(Fact::NotNegative(a)),
        }
    }

    /// Whether there is a number above it, so that one more fits
    fn has_above(&self, a: Is) -> bool {
        // The facts stand in the order of their kinds and then of their first value.
        let from = self.facts.partition_point(|f| *f < Fact::Lt(a, Is::Int(i64::MIN)));
        matches!(self.facts.get(from), Some(Fact::Lt(b, _)) if *b == a)
    }

    fn less(&self, a: Is, b: Is) -> Option<bool> {
        if a == b || self.holds(Fact::Le(b, a)) || self.holds(Fact::Lt(b, a)) || self.holds(Fact::Eq(a, b)) || self.holds(Fact::Eq(b, a)) {
            return Some(false);
        }
        if self.holds(Fact::Lt(a, b)) {
            return Some(true);
        }
        match (a, b) {
            (Is::Int(a), Is::Int(b)) => return Some(a < b),
            (_, Is::Int(n)) if n <= 0 && self.not_negative(a) => return Some(false),
            (Is::Int(n), _) if n < 0 && self.not_negative(b) => return Some(true),
            _ => {}
        }
        // Next to another number
        for fact in self.facts.iter() {
            match (*fact, a, b) {
                (Fact::Lt(x, Is::Int(m)), _, Is::Int(n)) if x == a && m <= n => return Some(true),
                (Fact::Le(x, Is::Int(m)), _, Is::Int(n)) if x == a && m < n => return Some(true),
                (Fact::Lt(Is::Int(m), x), Is::Int(n), _) if x == b && m >= n => return Some(true),
                (Fact::Le(Is::Int(m), x), Is::Int(n), _) if x == b && m > n => return Some(true),
                _ => {}
            }
        }
        None
    }

    fn equal(&self, a: Is, b: Is) -> Option<bool> {
        match (a, b) {
            _ if a == b || self.holds(Fact::Eq(a, b)) || self.holds(Fact::Eq(b, a)) => Some(true),
            (Is::Int(_), Is::Int(_)) | (Is::Bool(_), Is::Bool(_)) => Some(false),
            _ if self.holds(Fact::Ne(a, b)) || self.holds(Fact::Ne(b, a)) => Some(false),
            _ if self.holds(Fact::Lt(a, b)) || self.holds(Fact::Lt(b, a)) => Some(false),
            _ => None,
        }
    }

    fn compare(&self, op: Cmp, a: Is, b: Is) -> Option<bool> {
        match op {
            Cmp::Eq => self.equal(a, b),
            Cmp::Ne => self.equal(a, b).map(|x| !x),
            Cmp::Lt => self.less(a, b),
            Cmp::Gt => self.less(b, a),
            Cmp::Le => self.less(b, a).map(|x| !x),
            Cmp::Ge => self.less(a, b).map(|x| !x),
            Cmp::Ult => match (a, b) {
                (Is::Int(a), Is::Int(b)) => Some((a as u64) < b as u64),
                _ if a == b || self.holds(Fact::NotUlt(a, b)) => Some(false),
                _ if self.holds(Fact::Ult(a, b)) => Some(true),
                // What is below a number and not negative is below it without sign too, because then that one is not negative either.
                _ if self.not_negative(a) => match self.less(a, b) {
                    Some(false) if !self.not_negative(b) => None,
                    less => less,
                },
                _ => None,
            },
        }
    }

    /// This comparison gives `yes`.
    fn compared(&mut self, op: Cmp, a: Is, b: Is, yes: bool) {
        match (op, yes) {
            (Cmp::Eq, true) | (Cmp::Ne, false) => {
                for (x, y) in [(a, b), (b, a)] {
                    // The value is this number from here on, also where it stands in memory.
                    if let (Is::Val(_), Is::Int(_) | Is::Bool(_) | Is::Null) = (x, y) {
                        let cells: Vec<Cell> = self.cells.iter().filter(|(_, is)| *is == x).map(|(c, _)| *c).collect();
                        cells.into_iter().for_each(|c| self.note(c, y));
                    }
                }
                // `truth` looks for a fact of its own about a Bool.
                if !matches!(b, Is::Bool(_)) {
                    self.learn(Fact::Eq(a, b));
                }
            }
            (Cmp::Eq, false) | (Cmp::Ne, true) => self.learn(Fact::Ne(a, b)),
            (Cmp::Lt, true) | (Cmp::Ge, false) => self.below(a, b),
            (Cmp::Gt, true) | (Cmp::Le, false) => self.below(b, a),
            (Cmp::Lt, false) | (Cmp::Ge, true) => self.at_most(b, a),
            (Cmp::Gt, false) | (Cmp::Le, true) => self.at_most(a, b),
            (Cmp::Ult, true) => {
                self.learn(Fact::Ult(a, b));
                if self.not_negative(b) {
                    self.learn(Fact::NotNegative(a));
                    self.learn(Fact::Lt(a, b));
                }
            }
            (Cmp::Ult, false) => self.learn(Fact::NotUlt(a, b)),
        }
    }

    fn below(&mut self, a: Is, b: Is) {
        self.learn(Fact::Lt(a, b));
        if self.not_negative(a) || matches!(a, Is::Int(n) if n >= -1) {
            self.learn(Fact::NotNegative(b));
        }
    }

    fn at_most(&mut self, a: Is, b: Is) {
        self.learn(Fact::Le(a, b));
        if self.not_negative(a) {
            self.learn(Fact::NotNegative(b));
        }
    }

    /// Only that stays which the other one says too.
    fn join(&mut self, other: &Here) {
        both(&mut self.cells, &other.cells);
        both(&mut self.facts, &other.facts);
    }
}

/// Keeps what is in the other list too. Both are in order.
fn both<T: Copy + Ord>(list: &mut Rc<Vec<T>>, other: &Rc<Vec<T>>) {
    if Rc::ptr_eq(list, other) {
        return;
    }
    let mut at = 0;
    keep(list, |x| {
        while other.get(at).is_some_and(|y| y < x) {
            at += 1;
        }
        other.get(at) == Some(x)
    });
}

/// An operation that depends on nothing but its operands: which one, and what it is given
type Key = (u8, u8, [Is; 3], i64);

struct Known<'f> {
    func: &'f Func,
    codes: &'f [bool],
    flow: Flow,
    /// The blocks that lead to each one, each once
    before: Vec<Vec<Block>>,
    /// The position of each block in `flow.order`
    place: Vec<usize>,
    /// Where each value is made: the block and its operation, which is `u32::MAX` for a parameter
    made: Vec<(Block, u32)>,
    /// A ptr that comes with a reference, which stays with the values of this function and is never put into memory
    ours: Vec<bool>,
    is: Vec<Is>,
    /// Block parameters that already widened from a constant to themselves (never narrow back).
    widened: Vec<bool>,
    /// For each block, what is known on each way out. None when that is never taken.
    goes: Vec<Vec<Option<Here>>>,
    /// What was known at the beginning of each block to which a later one leads
    begins: Vec<Option<Here>>,
    /// Operations that were seen in this round, with their first results
    seen: BTreeMap<Key, (Block, Val)>,
    /// How many calls the block has had so far
    calls: i64,
    changed: bool,
}

const PARAM: u32 = u32::MAX;

impl<'f> Known<'f> {
    fn new(func: &'f Func, codes: &'f [bool], at: usize) -> Known<'f> {
        let flow = Flow::new(func);
        let mut before = flow.before.clone();
        for list in &mut before {
            list.sort_unstable();
            list.dedup();
        }
        let mut place = vec![usize::MAX; func.blocks.len()];
        flow.order.iter().enumerate().for_each(|(i, b)| place[*b as usize] = i);
        let mut made = vec![(0, PARAM); func.kinds.len()];
        for (b, block) in func.blocks.iter().enumerate() {
            block.params.iter().for_each(|v| made[*v as usize] = (b as Block, PARAM));
            for (i, inst) in block.insts.iter().enumerate() {
                inst.out.iter().for_each(|v| made[*v as usize] = (b as Block, i as u32));
            }
        }
        let is = (0..func.kinds.len() as Val).map(Is::Val).collect();
        let widened = vec![false; func.kinds.len()];
        let (goes, begins) = (vec![vec![]; func.blocks.len()], vec![None; func.blocks.len()]);
        let ours = ours(func, codes[at]);
        let mut known = Known {
            func,
            codes,
            flow,
            before,
            place,
            made,
            ours,
            is,
            widened,
            goes,
            begins,
            seen: BTreeMap::new(),
            calls: 0,
            changed: true,
        };
        known.counters();
        known
    }

    /// What a loop counts up or down is not the number that it begins with, whatever that is. To find this out one loop after the other
    /// cost a round for each, so it is said before the first one.
    fn counters(&mut self) {
        let func = self.func;
        for &b in &self.flow.order {
            for &p in &self.before[b as usize] {
                if self.place[p as usize] < self.place[b as usize] {
                    continue;
                }
                for to in ways_of(&func.blocks[p as usize].end).into_iter().filter(|to| to.block == b) {
                    for (&param, &arg) in func.blocks[b as usize].params.iter().zip(&to.args) {
                        let steps = self.steps(arg, param, 0);
                        self.widened[param as usize] |= steps;
                    }
                }
            }
        }
    }

    /// Whether `v` is `param` and something more or less, at least on one way to where the branches of a loop meet
    fn steps(&self, v: Val, param: Val, deep: usize) -> bool {
        if deep > 4 {
            return false;
        }
        match self.op(v) {
            Some(Op::Over(OverOp::Add | OverOp::Sub, x, by) | Op::Bin(IntOp::Add | IntOp::Sub, x, by)) => {
                !matches!(self.op(*by), Some(Op::Int(0))) && (*x == param || self.steps(*x, param, deep + 1))
            }
            Some(_) => false,
            None => {
                let b = self.made[v as usize].0;
                let Some(at) = self.func.blocks[b as usize].params.iter().position(|p| *p == v) else { return false };
                let ways = self.before[b as usize].iter().flat_map(|p| ways_of(&self.func.blocks[*p as usize].end));
                v != param && ways.filter(|to| to.block == b).any(|to| self.steps(to.args[at], param, deep + 1))
            }
        }
    }

    fn settle(&mut self) -> bool {
        // Without a way back, each block is looked at after all that lead to it, and one round says everything.
        let turns =
            self.flow.order.iter().any(|b| self.before[*b as usize].iter().any(|p| self.place[*p as usize] >= self.place[*b as usize]));
        for _ in 0..MOST_ROUNDS {
            self.changed = false;
            self.seen.clear();
            for at in 0..self.flow.order.len() {
                self.block(self.flow.order[at]);
            }
            if !self.changed || !turns {
                return true;
            }
        }
        false
    }

    fn op(&self, v: Val) -> Option<&'f Op> {
        let (b, i) = self.made[v as usize];
        self.func.blocks[b as usize].insts.get(i as usize).map(|inst| &inst.op)
    }

    fn is(&self, v: Val) -> Is {
        self.is[v as usize]
    }

    fn set(&mut self, v: Val, is: Is) {
        if self.is[v as usize] != is {
            self.is[v as usize] = is;
            self.changed = true;
        }
    }

    fn block(&mut self, b: Block) {
        let Some(mut here) = self.begin(b) else {
            self.goes[b as usize].clear();
            return;
        };
        let func = self.func;
        let block = &func.blocks[b as usize];
        self.calls = 0;
        for inst in &block.insts {
            self.inst(&mut here, b, inst);
        }
        let goes = self.ways(here, &block.end);
        let old = std::mem::replace(&mut self.goes[b as usize], goes);
        let new = &self.goes[b as usize];
        self.changed |= old.len() != new.len() || old.iter().zip(new).any(|(a, b)| a.is_some() != b.is_some());
    }

    // The beginning of a block

    /// What all ways that can be taken agree on. None when there is none yet.
    fn begin(&mut self, b: Block) -> Option<Here> {
        if b == 0 {
            return Some(Here::default());
        }
        let func = self.func;
        let params = &func.blocks[b as usize].params;
        let mut from: Vec<(Block, usize, &'f To)> = vec![];
        for p in &self.before[b as usize] {
            for (i, to) in ways_of(&func.blocks[*p as usize].end).into_iter().enumerate() {
                if to.block == b && matches!(self.goes[*p as usize].get(i), Some(Some(_))) {
                    from.push((*p, i, to));
                }
            }
        }
        if from.is_empty() {
            return None;
        }
        // A parameter that gets the same on every way is that.
        let mut widened_const = false;
        for (i, param) in params.iter().enumerate() {
            if self.widened[*param as usize] {
                continue;
            }
            let mut only = None;
            let mut several = false;
            for (_, _, to) in &from {
                let arg = self.is(to.args[i]);
                if arg != Is::Val(*param) {
                    several |= only.is_some_and(|o| o != arg);
                    only = Some(arg);
                }
            }
            let next = if several { Is::Val(*param) } else { only.unwrap_or(Is::Val(*param)) };
            if self.is[*param as usize] != Is::Val(*param) && next == Is::Val(*param) {
                self.widened[*param as usize] = true;
                widened_const = true;
            }
            self.set(*param, next);
        }
        // When a parameter is no more what it came with at first (a number, or another value), what was found in the loop on that
        // belief is forgotten, and it is never narrowed back.
        let at = self.place[b as usize];
        let has_back = from.iter().any(|(p, _, _)| self.place[*p as usize] >= at);
        if widened_const && has_back && from.iter().any(|(p, _, _)| self.place[*p as usize] < at) {
            // Only what is inside of this loop. What comes after it is looked at again anyway, and to begin that anew too cost one round
            // for each loop of the function, until there were none left.
            let mut inside: Vec<Block> = from.iter().map(|(p, _, _)| *p).filter(|p| self.place[*p as usize] >= at).collect();
            let mut seen = vec![false; self.goes.len()];
            seen[b as usize] = true;
            while let Some(k) = inside.pop() {
                if !std::mem::replace(&mut seen[k as usize], true) {
                    inside.extend_from_slice(&self.before[k as usize]);
                }
            }
            for (k, goes) in self.goes.iter_mut().enumerate() {
                if seen[k] {
                    goes.clear();
                }
            }
            from.retain(|(p, _, _)| self.place[*p as usize] < at);
        }
        let mut all: Option<Here> = None;
        let mut turns = false;
        for (p, i, to) in from {
            let back = self.place[p as usize] >= self.place[b as usize];
            turns |= back;
            let Some(here) = &self.goes[p as usize][i] else { continue };
            let here = self.renamed(here.clone(), params, &to.args, back);
            match &mut all {
                Some(all) => all.join(&here),
                None => all = Some(here),
            }
        }
        if turns {
            self.changed |= self.begins[b as usize] != all;
            self.begins[b as usize] = all.clone();
        }
        all
    }

    /// What was known of the arguments, for the parameters too
    fn renamed(&self, mut here: Here, params: &[Val], args: &[Val], back: bool) -> Here {
        if back {
            // What was known of the parameters of the last turn
            let old = |is: Is| matches!(is, Is::Val(v) if params.contains(&v));
            keep(&mut here.cells, |(c, is)| !params.contains(&c.root) && !c.index.is_some_and(|(v, _)| params.contains(&v)) && !old(*is));
            keep(&mut here.facts, |f| {
                let found = std::cell::Cell::new(false);
                f.with(&|is| {
                    found.set(found.get() || old(is));
                    is
                });
                !found.get()
            });
        }
        let new: Vec<(Is, Val)> =
            params.iter().zip(args).filter(|(p, _)| self.is(**p) == Is::Val(**p)).map(|(p, a)| (self.is(*a), *p)).collect();
        if new.is_empty() {
            return here;
        }
        let name = |v: Val| new.iter().find(|(is, _)| *is == Is::Val(v)).map_or(v, |(_, p)| *p);
        let is = |is: Is| if let Is::Val(v) = is { Is::Val(name(v)) } else { is };
        // Only what has another name by this is new. Most has not, and what is there already would only be looked for.
        let facts: Vec<Fact> = here.facts.iter().filter_map(|f| Some(f.with(&is)).filter(|new| new != f)).collect();
        facts.into_iter().for_each(|f| here.learn(f));
        let named = |(cell, value): &(Cell, Is)| {
            let mut new = *cell;
            (new.root, new.index) = (name(cell.root), cell.index.map(|(v, size)| (name(v), size)));
            (new != *cell || is(*value) != *value).then_some((new, *value))
        };
        let cells: Vec<(Cell, Is)> = here.cells.iter().filter_map(named).collect();
        for (cell, value) in cells {
            here.note(cell, value);
            here.note(cell, is(value));
        }
        for (a, p) in &new {
            if here.not_negative(*a) {
                here.learn(Fact::NotNegative(Is::Val(*p)));
            }
        }
        here
    }

    // Operations

    /// The place at an address and so many bytes more
    fn place(&self, p: Val, more: i64, mem: Mem) -> Option<Cell> {
        type Place = (Val, Option<(Val, u32)>, i64);
        fn go(known: &Known, p: Val, deep: usize) -> Option<Place> {
            let Is::Val(p) = known.is(p) else { return None };
            match known.op(p) {
                Some(Op::Item { base, index, size, more }) if deep < 8 => {
                    let (root, inside, at) = go(known, *base, deep + 1)?;
                    let at = at.checked_add(*more as i64)?;
                    match known.is(*index) {
                        Is::Int(n) => Some((root, inside, at.checked_add(n.checked_mul(*size as i64)?)?)),
                        Is::Val(v) if inside.is_none() => Some((root, Some((v, *size)), at)),
                        _ => None,
                    }
                }
                Some(Op::Offset(base, by)) if deep < 8 => {
                    let (root, inside, at) = go(known, *base, deep + 1)?;
                    let Is::Int(n) = known.is(*by) else { return None };
                    Some((root, inside, at.checked_add(n)?))
                }
                _ => (known.func.kinds[p as usize] == Kind::Ptr).then_some((p, None, 0)),
            }
        }
        let (root, index, at) = go(self, p, 0)?;
        Some(Cell { root, index, at: at.checked_add(more)?, mem: number(mem) })
    }

    /// Whether an address surely is one inside of the state that the functions get
    fn outside(&self, mut p: Val) -> bool {
        for _ in 0..8 {
            match self.op(p) {
                Some(Op::Context) => return true,
                Some(Op::Offset(base, _) | Op::Item { base, .. }) => p = *base,
                _ => return false,
            }
        }
        false
    }

    fn pointers(&self, args: &[Val]) -> Vec<Val> {
        let one = |v: &Val| match self.is(*v) {
            Is::Val(v) if self.func.kinds[v as usize] == Kind::Ptr && !matches!(self.op(v), Some(Op::Static(_))) => Some(v),
            _ => None,
        };
        args.iter().filter_map(one).collect()
    }

    fn inst(&mut self, here: &mut Here, b: Block, inst: &'f Inst) {
        let first = inst.out.first().copied().unwrap_or(0);
        match &inst.op {
            Op::Int(n) => self.set(first, Is::Int(*n)),
            Op::Bool(x) => self.set(first, Is::Bool(*x)),
            Op::Float(bits) => self.set(first, Is::Float(*bits)),
            Op::Null => self.set(first, Is::Null),
            Op::Static(_) | Op::Func(_) | Op::Context | Op::Step(_) | Op::StepBy(_) | Op::Enter | Op::Leave => {
                inst.out.iter().for_each(|v| self.set(*v, Is::Val(*v)));
            }
            Op::Load(mem, p, n) => {
                let cell = self.place(*p, *n as i64, *mem);
                // Pointer loads carry ownership identities for `owner.rs` (e.g. `inherit` on overwrite) and must not be merged.
                match cell.filter(|_| *mem != Mem::Ptr).and_then(|c| here.cell(&c)) {
                    Some(is) => self.set(first, is),
                    None => {
                        self.set(first, Is::Val(first));
                        if *mem != Mem::Ptr {
                            if let Some(cell) = cell {
                                here.note(cell, Is::Val(first));
                            }
                        }
                        if *mem == Mem::Tag {
                            here.learn(Fact::NotNegative(Is::Val(first)));
                        }
                    }
                }
            }
            Op::Store(mem, p, n, a) => match self.place(*p, *n as i64, *mem) {
                // The state of the run is no block.
                None if self.outside(*p) => {}
                None => keep(&mut here.cells, |_| false),
                Some(cell) => {
                    here.write(&cell);
                    // Only the lower half of a tag is stored; storing a pointer moves its reference into the block.
                    let is = self.is(*a);
                    if *mem != Mem::Ptr && (*mem != Mem::Tag || matches!(is, Is::Int(n) if n >> 32 == 0)) {
                        here.note(cell, is);
                    }
                }
            },
            Op::Retain(p) => {
                if let [v] = self.pointers(&[*p])[..] {
                    // Memory has a reference of its own to what was loaded from there, so that is no block that has only one, and that one
                    // with a value of this function.
                    let loaded = matches!(self.op(v), Some(Op::Load(..)));
                    self.counts(here, |root| loaded && root != v, true);
                }
            }
            // Fewer references: who had one alone still does, or is gone.
            Op::Release(_) => self.counts(here, |_| true, false),
            Op::Call(f, args) => {
                let args = self.pointers(args);
                let code = self.codes[*f as usize];
                self.counts(here, |root| !code && !args.contains(&root), true);
                self.calls += 1;
                inst.out.iter().for_each(|v| self.set(*v, Is::Val(*v)));
            }
            Op::CallPtr(..) => {
                self.counts(here, |_| false, true);
                self.calls += 1;
                inst.out.iter().for_each(|v| self.set(*v, Is::Val(*v)));
            }
            Op::Rt(at, args) => {
                self.calls += 1;
                inst.out.iter().for_each(|v| self.set(*v, Is::Val(*v)));
                self.runtime(here, *at, args, &inst.out);
            }
            _ => self.pure(here, b, inst),
        }
    }

    /// Of the counts of references only those stay that are 1, for these blocks. With `ours` the one reference has to be with a value of
    /// this function.
    fn counts(&self, here: &mut Here, stays: impl Fn(Val) -> bool, ours: bool) {
        keep(&mut here.cells, |(c, is)| !c.is_count() || *is == Is::Int(1) && stays(c.root) && (!ours || self.ours[c.root as usize]));
    }

    /// A function of the runtime changes no block that anybody else has. It may keep a reference to what it is given when it gives blocks.
    fn runtime(&self, here: &mut Here, at: u16, args: &[Val], out: &[Val]) {
        let rt = &TABLE[at as usize];
        let given = self.pointers(args);
        let keeps = !rt.plain && (rt.more_results || rt.results.contains(&Kind::Ptr)) && !given.is_empty();
        self.counts(here, |root| !keeps || !given.contains(&root), keeps);
        let one = |root: Val, at: u32| Cell { root, index: None, at: at as i64, mem: number(Mem::Int) };
        // What a new block has of the old one: everything but its head, and how much room there is.
        let (new, copied): (Val, fn(&Cell) -> bool) = match rt.name {
            "block_new" => (out[0], |_| false),
            "list_new" => {
                here.note(one(out[0], LEN), Is::Int(0));
                (out[0], |_| false)
            }
            "block_own" => (out[0], |c| c.index.is_some() || c.at >= HEAD as i64),
            "list_own" => (out[0], |c| c.index.is_some() || c.at >= HEAD as i64 && c.at != ROOM as i64),
            "list_room" => (out[1], |c| c.index.is_some() || c.at >= HEAD as i64 && c.at != ROOM as i64),
            _ => return,
        };
        if let Some(Is::Val(old)) = args.first().map(|v| self.is(*v)) {
            let cells: Vec<_> = here.cells.iter().filter(|(c, _)| c.root == old && copied(c)).copied().collect();
            cells.into_iter().for_each(|(c, is)| here.note(Cell { root: new, ..c }, is));
        }
        here.note(one(new, 0), Is::Int(1));
    }

    /// An operation that only makes a value
    fn pure(&mut self, here: &mut Here, b: Block, inst: &'f Inst) {
        let v = inst.out[0];
        if let Op::Over(op, x, y) = &inst.op {
            return self.over(here, b, *op, (*x, *y), &inst.out);
        }
        let is = self.simple(here, &inst.op, v).unwrap_or_else(|| match self.key(&inst.op) {
            Some((key, near)) => match self.seen.get(&key).copied() {
                Some((from, old)) if from == b || !near && self.flow.dominates(from, b) => Is::Val(old),
                _ => {
                    self.seen.insert(key, (b, v));
                    Is::Val(v)
                }
            },
            None => Is::Val(v),
        });
        self.set(v, is);
        if matches!(is, Is::Val(_)) && self.func.kinds[v as usize] == Kind::Int && self.positive(here, &inst.op) {
            here.learn(Fact::NotNegative(is));
        }
    }

    /// `a + b`, `a - b` or `a * b` that may not fit
    fn over(&mut self, here: &Here, b: Block, op: OverOp, (x, y): (Val, Val), out: &[Val]) {
        let (a, c) = (self.is(x), self.is(y));
        let known = match (op, a, c) {
            (_, Is::Int(a), Is::Int(b)) => {
                let (n, wrong) = match op {
                    OverOp::Add => a.overflowing_add(b),
                    OverOp::Sub => a.overflowing_sub(b),
                    OverOp::Mul => a.overflowing_mul(b),
                };
                Some((Is::Int(n), Is::Bool(wrong)))
            }
            (OverOp::Add | OverOp::Sub, a, Is::Int(0)) | (OverOp::Add, Is::Int(0), a) => Some((a, Is::Bool(false))),
            _ => {
                let key = (1, op as u8, [a, c, Is::Null], 0);
                match self.seen.get(&key).copied() {
                    // The second one is of use only when it is known that the first one did fit.
                    Some((from, old)) if self.flow.dominates(from, b) => {
                        let (at, i) = self.made[old as usize];
                        let flag = self.func.blocks[at as usize].insts[i as usize].out[1];
                        (self.truth(here, flag, 0) == Some(false)).then_some((Is::Val(old), Is::Bool(false)))
                    }
                    _ => {
                        self.seen.insert(key, (b, out[0]));
                        None
                    }
                }
            }
        };
        let (sum, wrong) = known.unwrap_or((Is::Val(out[0]), Is::Val(out[1])));
        self.set(out[0], sum);
        self.set(out[1], wrong);
    }

    /// What the operation gives, when that needs no operation
    fn simple(&self, here: &Here, op: &Op, v: Val) -> Option<Is> {
        match op {
            Op::Bin(op, a, b) => match (*op, self.is(*a), self.is(*b)) {
                (op, Is::Int(a), Is::Int(b)) => Some(Is::Int(match op {
                    IntOp::Add => a.wrapping_add(b),
                    IntOp::Sub => a.wrapping_sub(b),
                    IntOp::Mul => a.wrapping_mul(b),
                    IntOp::And => a & b,
                    IntOp::Or => a | b,
                    IntOp::Xor => a ^ b,
                    IntOp::Shl => a.wrapping_shl(b as u32),
                    IntOp::Shr => (a as u64).wrapping_shr(b as u32) as i64,
                    IntOp::Sar => a.wrapping_shr(b as u32),
                    IntOp::Div | IntOp::Rem => return None,
                })),
                (IntOp::Add | IntOp::Sub | IntOp::Or | IntOp::Xor, a, Is::Int(0))
                | (IntOp::Add | IntOp::Or | IntOp::Xor, Is::Int(0), a) => Some(a),
                (IntOp::Mul, a, Is::Int(1)) | (IntOp::Mul, Is::Int(1), a) => Some(a),
                _ => None,
            },
            Op::Cmp(op, a, b) => here.compare(*op, self.is(*a), self.is(*b)).map(Is::Bool),
            Op::One(One::Not, a) => self.truth(here, *a, 0).map(|x| Is::Bool(!x)),
            Op::One(One::Word, a) => self.truth(here, *a, 0).map(|x| Is::Int(x as i64)),
            Op::Select(c, a, b) if self.func.kinds[v as usize] != Kind::Addr => {
                let (a, b) = (self.is(*a), self.is(*b));
                match self.truth(here, *c, 0) {
                    Some(true) => Some(a),
                    Some(false) => Some(b),
                    None if a == b => Some(a),
                    None if (a, b) == (Is::Bool(true), Is::Bool(false)) => Some(self.is(*c)),
                    None => None,
                }
            }
            _ => None,
        }
    }

    /// The same key means the same value. The second is true when it may only be used again in the same block. None for comparisons, which
    /// are best made where somebody asks.
    fn key(&self, op: &Op) -> Option<(Key, bool)> {
        Some(match op {
            Op::Bin(op, a, b) => {
                let (mut a, mut b) = (self.is(*a), self.is(*b));
                if matches!(op, IntOp::Add | IntOp::Mul | IntOp::And | IntOp::Or | IntOp::Xor) && b < a {
                    (a, b) = (b, a);
                }
                ((0, *op as u8, [a, b, Is::Null], 0), false)
            }
            Op::Float2(op, a, b) => ((2, *op as u8, [self.is(*a), self.is(*b), Is::Null], 0), false),
            Op::One(op, a) if *op != One::Not => ((3, *op as u8, [self.is(*a), Is::Null, Is::Null], 0), false),
            Op::Select(c, a, b) => ((4, 0, [self.is(*c), self.is(*a), self.is(*b)], 0), false),
            Op::Offset(p, a) => ((5, 0, [self.is(*p), self.is(*a), Is::Null], self.calls), true),
            Op::Item { base, index, size, more } => {
                let far = (*size as i64) << 32 | (*more as u32) as i64;
                ((6, 0, [self.is(*base), self.is(*index), Is::Int(far)], self.calls), true)
            }
            _ => return None,
        })
    }

    /// Whether a number is surely not negative
    fn positive(&self, here: &Here, op: &Op) -> bool {
        let good = |v: Val| here.not_negative(self.is(v));
        match op {
            Op::Bin(IntOp::Add, a, b) => {
                let one = |a: Val, b: Val| self.is(b) == Is::Int(1) && good(a) && here.has_above(self.is(a));
                one(*a, *b) || one(*b, *a)
            }
            Op::Bin(IntOp::And, a, b) => good(*a) || good(*b),
            Op::Bin(IntOp::Or | IntOp::Xor | IntOp::Div, a, b) => good(*a) && good(*b),
            Op::Bin(IntOp::Rem | IntOp::Sar, a, _) => good(*a),
            Op::Bin(IntOp::Shr, a, b) => good(*a) || matches!(self.is(*b), Is::Int(1..=63)),
            Op::One(One::Word, _) => true,
            Op::Select(_, a, b) => good(*a) && good(*b),
            _ => false,
        }
    }

    // Conditions

    /// Whether a Bool is true, when that is known here
    fn truth(&self, here: &Here, c: Val, deep: usize) -> Option<bool> {
        let is = self.is(c);
        let v = match is {
            Is::Bool(x) => return Some(x),
            Is::Val(v) => v,
            _ => return None,
        };
        for x in [false, true] {
            if here.holds(Fact::Bool(is, x)) {
                return Some(x);
            }
        }
        if deep > 8 {
            return None;
        }
        match self.op(v)? {
            Op::Cmp(op, a, b) => here.compare(*op, self.is(*a), self.is(*b)),
            Op::One(One::Not, a) => self.truth(here, *a, deep + 1).map(|x| !x),
            Op::Select(c, a, b) => match self.truth(here, *c, deep + 1) {
                Some(true) => self.truth(here, *a, deep + 1),
                Some(false) => self.truth(here, *b, deep + 1),
                None => self.truth(here, *a, deep + 1).filter(|a| self.truth(here, *b, deep + 1) == Some(*a)),
            },
            _ => None,
        }
    }

    /// From here on a Bool is `yes`.
    fn learn(&self, here: &mut Here, c: Val, yes: bool, deep: usize) {
        let is @ Is::Val(v) = self.is(c) else { return };
        here.compared(Cmp::Eq, is, Is::Bool(yes), true);
        here.learn(Fact::Bool(is, yes));
        if deep > 8 {
            return;
        }
        match self.op(v) {
            Some(Op::Cmp(op, a, b)) => here.compared(*op, self.is(*a), self.is(*b), yes),
            Some(Op::One(One::Not, a)) => self.learn(here, *a, !yes, deep + 1),
            // `a && b` and `a || b` without a branch: when one side cannot be it, it was the other one.
            Some(Op::Select(c, a, b)) => {
                for (side, this, other) in [(false, *a, *b), (true, *b, *a)] {
                    if self.truth(here, this, 0) == Some(!yes) {
                        self.learn(here, *c, side, deep + 1);
                        self.learn(here, other, yes, deep + 1);
                    }
                }
            }
            Some(Op::Over(op, a, b)) if !yes => {
                let (at, i) = self.made[v as usize];
                let sum = self.is(self.func.blocks[at as usize].insts[i as usize].out[0]);
                let (a, b) = (self.is(*a), self.is(*b));
                if *op != OverOp::Sub && here.not_negative(a) && here.not_negative(b) {
                    here.learn(Fact::NotNegative(sum));
                }
                if let (OverOp::Add, Is::Int(1..)) = (op, b) {
                    here.learn(Fact::Lt(a, sum));
                }
            }
            _ => {}
        }
    }

    /// What is known on each way out
    fn ways(&self, here: Here, end: &End) -> Vec<Option<Here>> {
        match end {
            End::Jump(_) => vec![Some(here)],
            End::Branch(c, ..) => match self.truth(&here, *c, 0) {
                Some(true) => vec![Some(here), None],
                Some(false) => vec![None, Some(here)],
                None => {
                    let (mut yes, mut no) = (here.clone(), here);
                    self.learn(&mut yes, *c, true, 0);
                    self.learn(&mut no, *c, false, 0);
                    vec![Some(yes), Some(no)]
                }
            },
            End::Switch(v, cases, _) => {
                let is = self.is(*v);
                let equal: Vec<Option<bool>> = cases.iter().map(|(n, _)| here.equal(is, Is::Int(*n))).collect();
                if let Some(at) = equal.iter().position(|x| *x == Some(true)) {
                    return (0..=cases.len()).map(|i| (i == at).then(|| here.clone())).collect();
                }
                let mut all: Vec<Option<Here>> = vec![];
                for ((n, _), equal) in cases.iter().zip(equal) {
                    all.push((equal != Some(false)).then(|| {
                        let mut here = here.clone();
                        here.compared(Cmp::Eq, is, Is::Int(*n), true);
                        here
                    }));
                }
                all.push(Some(here));
                all
            }
            End::Ret(_) | End::Trap => vec![],
        }
    }
}

fn ways_of(end: &End) -> Vec<&To> {
    match end {
        End::Jump(to) => vec![to],
        End::Branch(_, a, b) => vec![a, b],
        End::Switch(_, cases, other) => cases.iter().map(|(_, to)| to).chain([other]).collect(),
        End::Ret(_) | End::Trap => vec![],
    }
}

/// Pointers whose reference is with a value of this function for as long as it lives there: they came with one, and neither they nor the
/// parameters that they are given to are ever put into memory, or stand for one that was loaded from there.
fn ours(func: &Func, code: bool) -> Vec<bool> {
    let count = func.kinds.len();
    let mut bad: Vec<bool> = func.kinds.iter().map(|k| *k != Kind::Ptr).collect();
    // Those that are given from one to the other have the same answer.
    let mut like: Vec<Val> = (0..count as Val).collect();
    fn end(like: &mut [Val], mut v: Val) -> Val {
        while like[v as usize] != v {
            like[v as usize] = like[like[v as usize] as usize];
            v = like[v as usize];
        }
        v
    }
    let mut free = vec![false; count];
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        match &inst.op {
            Op::Null | Op::Static(_) => free[inst.out[0] as usize] = true,
            Op::Load(..) | Op::Select(..) => bad[inst.out[0] as usize] = true,
            Op::Store(Mem::Ptr, _, _, a) => bad[*a as usize] = true,
            _ => {}
        }
    }
    if let (true, Some(first)) = (code, func.blocks.first().and_then(|b| b.params.first())) {
        bad[*first as usize] = true;
    }
    for block in &func.blocks {
        for to in ways_of(&block.end) {
            for (p, a) in func.blocks[to.block as usize].params.iter().zip(&to.args) {
                if func.kinds[*p as usize] == Kind::Ptr && !free[*a as usize] {
                    let (p, a) = (end(&mut like, *p), end(&mut like, *a));
                    like[a as usize] = p;
                    bad[p as usize] |= bad[a as usize];
                }
            }
        }
    }
    (0..count as Val).map(|v| !bad[end(&mut like, v) as usize]).collect()
}

// Changing the function

/// Puts in what values are, and takes away the ways that are never taken and what nobody needs then. Gives whether blocks were joined.
fn change(func: &mut Func, is: &[Is], goes: &[Vec<Option<Here>>]) -> bool {
    let mut reached = vec![false; func.blocks.len()];
    reached[0] = true;
    for (block, goes) in func.blocks.iter().zip(goes) {
        ways_of(&block.end).iter().zip(goes).filter(|(_, here)| here.is_some()).for_each(|(to, _)| reached[to.block as usize] = true);
    }
    let same = |v: Val| is[v as usize] == Is::Val(v);
    let constant = |op: &Op| matches!(op, Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null);
    let news = func.blocks.iter().zip(&reached).zip(goes).any(|((block, reached), goes)| {
        let insts = || block.insts.iter().filter(|inst| !constant(&inst.op)).flat_map(|inst| &inst.out);
        !reached || goes.iter().any(|here| here.is_none()) || block.params.iter().chain(insts()).any(|v| !same(*v))
    });
    if !news {
        return false;
    }
    let is_now = |mut v: Val| {
        while let Is::Val(to) = is[v as usize] {
            if to == v {
                break;
            }
            v = to;
        }
        v
    };
    let stays: Vec<Vec<bool>> =
        func.blocks.iter().enumerate().map(|(b, block)| block.params.iter().map(|p| b == 0 || same(*p)).collect()).collect();
    for (b, block) in func.blocks.iter_mut().enumerate() {
        if !reached[b] {
            *block = Code { params: vec![], insts: vec![], end: End::Trap, cold: true };
            continue;
        }
        for inst in &mut block.insts {
            let only = inst.out.len() == 1 && is_quiet(&inst.op) && !constant(&inst.op);
            match inst.out.first().filter(|_| only).and_then(|v| made(is[*v as usize])) {
                Some(op) => inst.op = op,
                None => inst.op.uses_mut(&mut |v| *v = is_now(*v)),
            }
        }
        let numbers = block.params.iter().filter_map(|p| Some(Inst { op: made(is[*p as usize])?, out: vec![*p] }));
        let numbers: Vec<Inst> = if b == 0 { vec![] } else { numbers.collect() };
        block.insts.splice(0..0, numbers);
        if b > 0 {
            block.params.retain(|p| same(*p));
        }
        // A way that is the only one is taken without a question.
        let taken: Vec<usize> = goes[b].iter().enumerate().filter(|(_, here)| here.is_some()).map(|(i, _)| i).collect();
        if let ([one], End::Branch(..) | End::Switch(..)) = (&taken[..], &block.end) {
            block.end = End::Jump(ways_of(&block.end)[*one].clone());
        }
        if let End::Switch(_, cases, _) = &mut block.end {
            let mut goes = goes[b].iter();
            cases.retain(|_| goes.next().is_some_and(|here| here.is_some()));
        }
        block.end.ways_mut(&mut |to| {
            let mut stays = stays[to.block as usize].iter();
            to.args.retain(|_| *stays.next().unwrap_or(&true));
        });
        block.end.uses_mut(&mut |v| *v = is_now(*v));
        if let End::Branch(_, a, b) = &block.end {
            if a == b {
                block.end = End::Jump(a.clone());
            }
        }
    }
    unused(func);
    let joined = straight(func);
    numbered(func);
    joined
}

/// The operation that makes a known number
fn made(is: Is) -> Option<Op> {
    match is {
        Is::Int(n) => Some(Op::Int(n)),
        Is::Bool(x) => Some(Op::Bool(x)),
        Is::Float(bits) => Some(Op::Float(bits)),
        Is::Null => Some(Op::Null),
        Is::Val(_) => None,
    }
}

/// It only makes its values.
fn is_quiet(op: &Op) -> bool {
    let changes = matches!(op, Op::Store(..) | Op::Retain(_) | Op::Release(_) | Op::Step(_) | Op::StepBy(_) | Op::Enter | Op::Leave);
    !changes && !matches!(op, Op::Call(..) | Op::CallPtr(..) | Op::Rt(..))
}

/// Takes away operations that only make values which nobody reads, and parameters like that.
fn unused(func: &mut Func) {
    let mut used = vec![false; func.kinds.len()];
    let mut made: Vec<Option<(usize, usize)>> = vec![None; func.kinds.len()];
    let mut before: Vec<Vec<usize>> = vec![vec![]; func.blocks.len()];
    let mut todo = vec![];
    for (b, block) in func.blocks.iter().enumerate() {
        block.params.iter().enumerate().for_each(|(i, v)| made[*v as usize] = Some((b, block.insts.len() + i)));
        for (i, inst) in block.insts.iter().enumerate() {
            inst.out.iter().for_each(|v| made[*v as usize] = Some((b, i)));
            if !is_quiet(&inst.op) {
                inst.op.uses(&mut |v| todo.push(v));
            }
        }
        match &block.end {
            End::Branch(v, ..) | End::Switch(v, ..) => todo.push(*v),
            End::Ret(values) => todo.extend(values),
            End::Jump(_) | End::Trap => {}
        }
        ways_of(&block.end).iter().for_each(|to| before[to.block as usize].push(b));
    }
    while let Some(v) = todo.pop() {
        if std::mem::replace(&mut used[v as usize], true) {
            continue;
        }
        let Some((b, i)) = made[v as usize] else { continue };
        match func.blocks[b].insts.get(i) {
            Some(inst) => inst.op.uses(&mut |v| todo.push(v)),
            None => {
                let i = i - func.blocks[b].insts.len();
                for from in &before[b] {
                    ways_of(&func.blocks[*from].end).iter().filter(|to| to.block as usize == b).for_each(|to| todo.push(to.args[i]));
                }
            }
        }
    }
    // Those of the first block are the parameters of the function.
    let stays: Vec<Vec<bool>> =
        func.blocks.iter().enumerate().map(|(b, block)| block.params.iter().map(|v| b == 0 || used[*v as usize]).collect()).collect();
    for (b, block) in func.blocks.iter_mut().enumerate() {
        block.insts.retain(|inst| !is_quiet(&inst.op) || inst.out.iter().any(|v| used[*v as usize]));
        let mut keep = stays[b].iter();
        block.params.retain(|_| *keep.next().unwrap_or(&true));
        block.end.ways_mut(&mut |to| {
            let mut keep = stays[to.block as usize].iter();
            to.args.retain(|_| *keep.next().unwrap_or(&true));
        });
    }
}

/// Joins a block with the only one that follows it, when nobody else goes there. What is left of that one is never reached.
fn straight(func: &mut Func) -> bool {
    let mut ways = vec![0; func.blocks.len()];
    func.blocks.iter().flat_map(|b| ways_of(&b.end)).for_each(|to| ways[to.block as usize] += 1);
    let mut joined = false;
    for b in 0..func.blocks.len() {
        while let End::Jump(to) = &func.blocks[b].end {
            let next = to.block as usize;
            if next == b || next == 0 || ways[next] != 1 || !func.blocks[next].params.is_empty() {
                break;
            }
            let next = std::mem::replace(&mut func.blocks[next], Code { params: vec![], insts: vec![], end: End::Trap, cold: true });
            func.blocks[b].insts.extend(next.insts);
            func.blocks[b].end = next.end;
            joined = true;
        }
    }
    joined
}

/// Only the blocks that are reached, in their order, and the values as they appear
fn numbered(func: &mut Func) {
    let mut place: Vec<Option<Block>> = vec![None; func.blocks.len()];
    let mut todo = vec![0];
    while let Some(b) = todo.pop() {
        if place[b as usize].replace(0).is_none() {
            ways_of(&func.blocks[b as usize].end).iter().for_each(|to| todo.push(to.block));
        }
    }
    place.iter_mut().flatten().enumerate().for_each(|(i, to)| *to = i as Block);
    let blocks = std::mem::take(&mut func.blocks);
    func.blocks = blocks.into_iter().zip(&place).filter(|(_, place)| place.is_some()).map(|(block, _)| block).collect();
    let mut number = vec![Val::MAX; func.kinds.len()];
    let mut kinds = vec![];
    for block in &func.blocks {
        for v in block.params.iter().chain(block.insts.iter().flat_map(|inst| &inst.out)) {
            number[*v as usize] = kinds.len() as Val;
            kinds.push(func.kinds[*v as usize]);
        }
    }
    func.kinds = kinds;
    let new = |v: &mut Val| *v = number[*v as usize];
    for block in &mut func.blocks {
        block.params.iter_mut().for_each(new);
        for inst in &mut block.insts {
            inst.op.uses_mut(&mut |v| new(v));
            inst.out.iter_mut().for_each(new);
        }
        block.end.uses_mut(&mut |v| new(v));
        block.end.ways_mut(&mut |to| to.block = place[to.block as usize].unwrap_or(0));
    }
}

impl Op {
    /// Calls `f` with each value that it reads, in order, to put another one there.
    pub fn uses_mut(&mut self, f: &mut dyn FnMut(&mut Val)) {
        match self {
            Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context => {}
            Op::Step(_) | Op::Enter | Op::Leave => {}
            Op::Bin(_, a, b) | Op::Over(_, a, b) | Op::Cmp(_, a, b) | Op::Float2(_, a, b) | Op::FloatCmp(_, a, b) | Op::Offset(a, b) => {
                f(a);
                f(b);
            }
            Op::One(_, a) | Op::Load(_, a, _) | Op::Retain(a) | Op::Release(a) | Op::StepBy(a) => f(a),
            Op::Store(_, p, _, a) => {
                f(p);
                f(a);
            }
            Op::Select(c, a, b) => {
                f(c);
                f(a);
                f(b);
            }
            Op::Item { base, index, .. } => {
                f(base);
                f(index);
            }
            Op::Call(_, args) | Op::Rt(_, args) => args.iter_mut().for_each(f),
            Op::CallPtr(p, args, _) => {
                f(p);
                args.iter_mut().for_each(f);
            }
        }
    }
}

impl End {
    pub fn uses_mut(&mut self, f: &mut dyn FnMut(&mut Val)) {
        match self {
            End::Branch(v, ..) | End::Switch(v, ..) => f(v),
            End::Ret(values) => values.iter_mut().for_each(&mut *f),
            End::Jump(_) | End::Trap => {}
        }
        self.ways_mut(&mut |to| to.args.iter_mut().for_each(&mut *f));
    }

    pub fn ways_mut(&mut self, f: &mut dyn FnMut(&mut To)) {
        match self {
            End::Jump(to) => f(to),
            End::Branch(_, a, b) => {
                f(a);
                f(b);
            }
            End::Switch(_, cases, other) => {
                cases.iter_mut().for_each(|(_, to)| f(to));
                f(other);
            }
            End::Ret(_) | End::Trap => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `keep` is `Vec::retain`, also for a list that is shared, which stays as it was for the others.
    #[test]
    fn keep_takes_away_what_retain_does() {
        for gone in 0..32u32 {
            for shared in [false, true] {
                let mut list = Rc::new(vec![0, 1, 2, 3, 4]);
                let other = shared.then(|| list.clone());
                let mut asked = vec![];
                keep(&mut list, |x| {
                    asked.push(*x);
                    gone & 1 << x == 0
                });
                assert_eq!(*list, (0..5).filter(|x| gone & 1 << x == 0).collect::<Vec<u32>>());
                assert_eq!(asked, [0, 1, 2, 3, 4], "each is asked about once, in order");
                if let Some(other) = other {
                    assert_eq!(*other, [0, 1, 2, 3, 4]);
                    assert_eq!(Rc::ptr_eq(&list, &other), gone == 0, "copied only when something goes");
                }
            }
        }
    }

    #[test]
    fn insert_leaves_the_shared_list_alone() {
        for at in 0..=3 {
            let mut list = Rc::new(vec![1, 2, 3]);
            let other = list.clone();
            insert(&mut list, at, 9);
            assert_eq!(list[at], 9);
            assert_eq!((list.len(), &other[..]), (4, &[1, 2, 3][..]));
            insert(&mut list, 0, 8);
            assert_eq!((list[0], list.len()), (8, 5));
        }
    }
}
