//! What has to be known about the variables of a function before it is written: where each one is read for the last time, so that its value
//! can be moved instead of shared, and which ones change.
//!
//! It walks through the tree backwards, from the end of the function to its beginning, with the set of variables that are still needed. A
//! read of a variable that is not in the set is the last one on every way that goes on from there.
use std::collections::HashSet;
use tanda_core::hir::{Expr, ExprKind, Func, Lambda, Part, Pat, Place, Step};

/// A set of slots
#[derive(Debug, Clone, Default)]
struct Set(Vec<u64>);

impl Set {
    fn new(slots: u32) -> Set {
        Set(vec![0; (slots as usize).div_ceil(64)])
    }
    fn has(&self, slot: u32) -> bool {
        self.0[slot as usize / 64] >> (slot % 64) & 1 == 1
    }
    fn add(&mut self, slot: u32) {
        self.0[slot as usize / 64] |= 1 << (slot % 64);
    }
    fn remove(&mut self, slot: u32) {
        self.0[slot as usize / 64] &= !(1 << (slot % 64));
    }
    fn join(&mut self, other: &Set) {
        self.0.iter_mut().zip(&other.0).for_each(|(a, b)| *a |= b);
    }
}

/// An expression, by its address in the tree, which does not move while it is lowered.
fn name(e: &Expr) -> usize {
    e as *const Expr as usize
}

#[derive(Debug, Default)]
pub struct Live {
    /// Reads of a variable whose value nobody needs afterwards
    last: HashSet<usize>,
    /// Variables that are changed somewhere
    pub changed: Vec<bool>,
    /// Something leaves the function before its end.
    pub leaves: bool,
}

struct Walk {
    live: Live,
    slots: u32,
    now: Set,
    /// What is needed after `return`
    after: Set,
    /// What is needed after an error, which can happen everywhere: all that is read behind the `try` around it
    caught: Set,
    /// For each loop, what is needed after `break` and after `continue`
    loops: Vec<(Set, Set)>,
}

impl Live {
    pub fn of_func(f: &Func) -> Live {
        let mut w = Walk::new(f.slots);
        if !f.ensures.is_empty() {
            // The result leaves after them.
            w.now.add(f.result_slot);
        }
        f.ensures.iter().rev().for_each(|e| w.walk(e));
        w.after = w.now.clone();
        w.walk(&f.body);
        f.requires.iter().rev().for_each(|e| w.walk(e));
        w.live
    }

    /// What it captures stays with the function value.
    pub fn of_lambda(l: &Lambda) -> Live {
        let mut w = Walk::new(l.slots);
        (l.params..l.params + l.captures.len() as u32).for_each(|slot| w.after.add(slot));
        w.now = w.after.clone();
        w.walk(&l.body);
        w.live
    }

    pub fn last(&self, e: &Expr) -> bool {
        self.last.contains(&name(e))
    }

    /// Whether running `e` changes this variable or may take its value.
    pub fn disturbs(&self, e: &Expr, slot: u32) -> bool {
        let found = match &e.kind {
            ExprKind::Local(s) => *s == slot && self.last(e),
            ExprKind::Assign { place, .. } | ExprKind::Builtin { change: Some(place), .. } => place.slot == slot,
            _ => false,
        };
        found || parts(e).into_iter().any(|part| self.disturbs(part, slot))
    }
}

impl Walk {
    fn new(slots: u32) -> Walk {
        let live = Live { changed: vec![false; slots as usize], ..Live::default() };
        Walk { live, slots, now: Set::new(slots), after: Set::new(slots), caught: Set::new(slots), loops: vec![] }
    }

    /// The variable gets its value here.
    fn born(&mut self, slot: u32) {
        if !self.caught.has(slot) {
            self.now.remove(slot);
        }
    }

    fn jump(&mut self, to: Set) {
        self.now = to;
        self.now.join(&self.caught);
    }

    /// Something that runs or does not
    fn perhaps(&mut self, run: impl FnOnce(&mut Self)) {
        let without = self.now.clone();
        run(self);
        self.now.join(&without);
    }

    /// Something that runs again and again: whatever it reads is needed until its end.
    fn again(&mut self, parts: &[&Expr], pat: Option<&Pat>, run: impl FnOnce(&mut Self)) {
        let after = self.now.clone();
        let (mut read, mut made) = (Set::new(self.slots), vec![]);
        parts.iter().for_each(|e| reads(e, &mut read, &mut made));
        made.into_iter().for_each(|slot| read.remove(slot));
        if let Some(pat) = pat {
            names(pat, &mut |slot| read.remove(slot));
        }
        read.join(&after);
        self.loops.push((after, read.clone()));
        self.jump(read.clone());
        run(self);
        self.loops.pop();
        self.now.join(&read);
    }

    fn walk(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Local(slot) => {
                if !self.now.has(*slot) {
                    self.live.last.insert(name(e));
                }
                self.now.add(*slot);
            }
            ExprKind::Let { pat, value } => {
                names(pat, &mut |slot| self.born(slot));
                self.walk(value);
            }
            ExprKind::Assign { place, op, value } => {
                self.live.changed[place.slot as usize] = true;
                if place.path.is_empty() && op.is_none() {
                    self.born(place.slot);
                } else {
                    self.now.add(place.slot);
                }
                self.walk(value);
                self.steps(place);
            }
            ExprKind::Builtin { change: Some(place), args, .. } => {
                self.live.changed[place.slot as usize] = true;
                self.now.add(place.slot);
                args.iter().rev().for_each(|a| self.walk(a));
                self.steps(place);
            }
            ExprKind::Lambda(l) => l.captures.iter().for_each(|slot| self.now.add(*slot)),
            ExprKind::Binary(op, a, b) if matches!(op, tanda_core::ast::BinOp::And | tanda_core::ast::BinOp::Or) => {
                self.perhaps(|me| me.walk(b));
                self.walk(a);
            }
            ExprKind::If(cond, yes, no) => {
                let after = self.now.clone();
                self.walk(yes);
                let first = std::mem::replace(&mut self.now, after);
                no.iter().for_each(|no| self.walk(no));
                self.now.join(&first);
                self.walk(cond);
            }
            ExprKind::Match { value, arms } => {
                let after = self.now.clone();
                // What is needed when no arm before this one fits
                let mut next = self.caught.clone();
                for arm in arms.iter().rev() {
                    self.now = after.clone();
                    self.walk(&arm.body);
                    if let Some(guard) = &arm.guard {
                        self.now.join(&next);
                        self.walk(guard);
                    }
                    names(&arm.pat, &mut |slot| self.born(slot));
                    next.join(&self.now);
                }
                self.now = next;
                self.walk(value);
            }
            ExprKind::While(cond, body) => self.again(&[cond, body], None, |me| {
                me.walk(body);
                if let Some((after, _)) = me.loops.last() {
                    me.now.join(&after.clone());
                }
                me.walk(cond);
            }),
            ExprKind::For { pat, iter, body } => {
                self.again(&[body], Some(pat), |me| {
                    me.walk(body);
                    names(pat, &mut |slot| me.born(slot));
                });
                self.walk(iter);
            }
            ExprKind::Break | ExprKind::Continue => {
                if let Some((after, again)) = self.loops.last() {
                    let to = if matches!(e.kind, ExprKind::Break) { after } else { again };
                    self.jump(to.clone());
                }
            }
            ExprKind::Return(value) => {
                self.live.leaves = true;
                self.jump(self.after.clone());
                value.iter().for_each(|v| self.walk(v));
            }
            ExprKind::Propagate { value, leaves } => {
                self.live.leaves |= leaves;
                if *leaves {
                    self.now.join(&self.after);
                }
                self.walk(value);
            }
            ExprKind::Try(body) => {
                self.now.join(&self.caught);
                let outer = std::mem::replace(&mut self.caught, self.now.clone());
                self.walk(body);
                self.caught = outer;
            }
            ExprKind::Assert { cond, msg, .. } => {
                if let Some(msg) = msg {
                    let good = std::mem::replace(&mut self.now, self.caught.clone());
                    self.walk(msg);
                    self.now.join(&good);
                }
                self.walk(cond);
            }
            _ => parts(e).into_iter().rev().for_each(|part| self.walk(part)),
        }
    }

    fn steps(&mut self, place: &Place) {
        indexes(place).into_iter().rev().for_each(|e| self.walk(e));
    }
}

/// The names of a pattern
pub fn names(pat: &Pat, see: &mut dyn FnMut(u32)) {
    match pat {
        Pat::Bind(slot) => see(*slot),
        Pat::Tuple(pats) | Pat::Variant(_, pats) | Pat::Or(pats) => pats.iter().for_each(|p| names(p, see)),
        Pat::Record(fields) => fields.iter().for_each(|(_, p)| names(p, see)),
        Pat::Any | Pat::Literal(_) | Pat::Range(..) => {}
    }
}

/// The variables that something reads or changes, and those that begin inside of it.
fn reads(e: &Expr, read: &mut Set, made: &mut Vec<u32>) {
    match &e.kind {
        ExprKind::Local(slot) => read.add(*slot),
        ExprKind::Lambda(l) => l.captures.iter().for_each(|slot| read.add(*slot)),
        ExprKind::Assign { place, op, .. } if op.is_some() || !place.path.is_empty() => read.add(place.slot),
        ExprKind::Builtin { change: Some(place), .. } => read.add(place.slot),
        ExprKind::Let { pat, .. } | ExprKind::For { pat, .. } => names(pat, &mut |slot| made.push(slot)),
        ExprKind::Match { arms, .. } => arms.iter().for_each(|arm| names(&arm.pat, &mut |slot| made.push(slot))),
        _ => {}
    }
    parts(e).into_iter().for_each(|part| reads(part, read, made));
}

pub fn indexes(place: &Place) -> Vec<&Expr> {
    place.path.iter().filter_map(|step| if let Step::Index(e) = step { Some(e) } else { None }).collect()
}

/// The parts of an expression in the order in which they run. A lambda has none: its body belongs to another function.
fn parts(e: &Expr) -> Vec<&Expr> {
    use ExprKind::*;
    match &e.kind {
        Const(_) | Local(_) | FuncRef(_) | Lambda(_) | Break | Continue | Return(None) => vec![],
        Let { value: a, .. }
        | Unary(_, a)
        | IntToFloat(a)
        | RangeToList(a)
        | ToJson(a)
        | Field(a, _)
        | JsonField(a, _)
        | Propagate { value: a, .. }
        | Return(Some(a))
        | Try(a) => vec![a],
        Binary(_, a, b) | Range { from: a, to: b, .. } | Index(a, b) | Slice(a, b) | While(a, b) | For { iter: a, body: b, .. } => vec![a, b],
        Block { items, .. } | Call(_, items) | List(items) | Tuple(items) | Record(items) | Variant(_, items) => items.iter().collect(),
        Assign { place, value, .. } => indexes(place).into_iter().chain([&**value]).collect(),
        CallValue(f, args) => [&**f].into_iter().chain(args).collect(),
        Builtin { change, args, .. } => change.iter().flat_map(indexes).chain(args).collect(),
        Map(pairs) => pairs.iter().flat_map(|(k, v)| [k, v]).collect(),
        Update { base, fields } => [&**base].into_iter().chain(fields.iter().map(|(_, v)| v)).collect(),
        If(a, b, c) => [&**a, b].into_iter().chain(c.as_deref()).collect(),
        Match { value, arms } => {
            let arms = arms.iter().flat_map(|arm| arm.guard.iter().chain([&arm.body]));
            [&**value].into_iter().chain(arms).collect()
        }
        Assert { cond, msg, .. } => [&**cond].into_iter().chain(msg.as_deref()).collect(),
        Interp(parts) => parts.iter().filter_map(|p| if let Part::Value(e, _) = p { Some(e) } else { None }).collect(),
    }
}
