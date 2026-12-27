//! `match`, and the names that a pattern gives. Looking at a value changes nothing, so all tests of a pattern come first and its names get
//! their values when it fits.
use crate::own::Held;
use crate::Lower;
use tanda_core::hir::{Arm, Expr, Pat};
use tanda_core::{Type, Value};
use tanda_ir::{Block, Cmp, End, Kind, Val};

/// A name of a pattern: its slot, its type and its value
pub type Name = (u32, u32, Vec<Val>);

impl<'e> Lower<'e> {
    pub fn matches(&mut self, value: &'e Expr, arms: &'e [Arm], ty: &Type) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let guards: Vec<&Expr> = arms.iter().filter_map(|arm| arm.guard.as_ref()).collect();
        let vals = self.look(value, &guards, None)?;
        let id = self.id(&value.ty);
        let waits = self.held[mark..].to_vec();
        let mut end = None;
        for arm in arms {
            self.held.truncate(mark);
            self.held.extend(&waits);
            let no = self.b.block();
            let mut names = vec![];
            self.test(&arm.pat, id, &vals, no, &mut names);
            match &arm.guard {
                None => self.give_names(names, mark),
                Some(guard) => {
                    for (slot, ty, vals) in names {
                        self.retain(&vals);
                        self.bind_id(slot, ty, vals, true);
                    }
                    let (yes, but) = (self.b.block(), self.b.block());
                    self.cond(guard, yes, but);
                    self.b.seal(but);
                    if self.b.reached(but) {
                        self.b.go_to(but);
                        self.leave(mark + waits.len());
                        self.b.jump(no, vec![]);
                    }
                    self.b.seal(yes);
                    if self.b.reached(yes) {
                        self.b.go_to(yes);
                        // The names stay, and the value has done its work.
                        let own = self.held.split_off(mark + waits.len());
                        self.give_back(mark);
                        self.held.extend(own);
                    }
                }
            }
            if self.b.here() != crate::NOWHERE {
                if let Some(vals) = self.go_as(&arm.body, ty) {
                    self.give_back(mark);
                    self.meet(&mut end, vals);
                }
            }
            self.b.seal(no);
            if !self.b.reached(no) {
                break;
            }
            self.b.go_to(no);
        }
        // The checker made sure that one of them fits.
        if self.b.here() != crate::NOWHERE {
            self.b.end(End::Trap);
        }
        self.held.truncate(mark);
        self.met(end)
    }

    /// Names of a pattern that always fits, for a value that waits since `mark`, which is given back.
    pub fn names(&mut self, pat: &'e Pat, id: u32, vals: &[Val], mark: usize) {
        let names = self.fits(pat, id, vals);
        self.give_names(names, mark);
    }

    /// The names of a pattern that always fits.
    pub fn fits(&mut self, pat: &'e Pat, id: u32, vals: &[Val]) -> Vec<Name> {
        let mut names = vec![];
        let never = self.b.block();
        self.test(pat, id, vals, never, &mut names);
        self.b.seal(never);
        if self.b.reached(never) {
            let here = self.b.here();
            self.b.go_to(never);
            self.b.end(End::Trap);
            self.b.back(here);
        }
        names
    }

    /// Each name gets its part of what waits since `mark`, and the rest is given back.
    pub fn give_names(&mut self, names: Vec<Name>, mark: usize) {
        let mut waits = self.held.split_off(mark);
        for (slot, ty, vals) in names {
            for v in &vals {
                match waits.iter().position(|h| *h == Held::Val(*v)) {
                    Some(i) => drop(waits.remove(i)),
                    None => self.retain(&[*v]),
                }
            }
            self.bind_id(slot, ty, vals, true);
        }
        let own = std::mem::replace(&mut self.held, waits);
        self.give_back(0);
        self.held = own;
    }

    /// Goes on when the value has the form of the pattern, and to `no` otherwise.
    fn test(&mut self, pat: &'e Pat, id: u32, vals: &[Val], no: Block, names: &mut Vec<Name>) {
        match pat {
            Pat::Any | Pat::Literal(Value::Unit) => {}
            Pat::Bind(slot) => names.push((*slot, id, vals.to_vec())),
            Pat::Literal(value) => {
                let ty = self.type_of(id);
                let want = self.constant(value, &ty);
                let yes = if ty == Type::Str {
                    self.rt("text_equal", vec![vals[0], want[0]], &[])[0]
                } else if self.flat(id) {
                    self.equal_parts(vals, &want)
                } else {
                    let mut args = vec![self.b.int(id as i64)];
                    args.extend(self.words(vals));
                    args.extend(self.words(&want));
                    let yes = self.rt("same", args, &[])[0];
                    self.release(&want);
                    yes
                };
                self.go_on(yes, no);
            }
            Pat::Range(from, to) => {
                for (cmp, end) in [(Cmp::Ge, *from), (Cmp::Le, *to)] {
                    let end = self.b.int(end);
                    let yes = self.b.cmp(cmp, vals[0], end);
                    self.go_on(yes, no);
                }
            }
            Pat::Tuple(pats) => {
                for (i, pat) in pats.iter().enumerate() {
                    self.test_field(pat, i, id, vals, no, names);
                }
            }
            Pat::Record(fields) => {
                for (i, pat) in fields {
                    self.test_field(pat, *i as usize, id, vals, no, names);
                }
            }
            Pat::Variant(variant, pats) => {
                let yes = self.is_variant(id, vals, *variant);
                self.go_on(yes, no);
                for (i, pat) in pats.iter().enumerate() {
                    if !matches!(pat, Pat::Any) {
                        let (ty, inside) = self.payload(id, vals, *variant, i);
                        self.test(pat, ty, &inside, no, names);
                    }
                }
            }
            Pat::Or(pats) => {
                let yes = self.b.next();
                for (i, pat) in pats.iter().enumerate() {
                    if i + 1 == pats.len() {
                        self.test(pat, id, vals, no, names);
                    } else {
                        let other = self.b.next();
                        self.test(pat, id, vals, other, names);
                        self.b.jump(yes, vec![]);
                        self.b.go_to(other);
                    }
                }
                self.b.jump(yes, vec![]);
                self.b.go_to(yes);
            }
        }
    }

    fn test_field(&mut self, pat: &'e Pat, i: usize, id: u32, vals: &[Val], no: Block, names: &mut Vec<Name>) {
        if !matches!(pat, Pat::Any) {
            let (from, n, ty) = self.field(id, i);
            let inside = self.inside(id, vals, from, n);
            self.test(pat, ty, &inside, no, names);
        }
    }

    fn go_on(&mut self, yes: Val, no: Block) {
        debug_assert!(self.b.kind(yes) == Kind::Bool);
        let next = self.b.next();
        self.b.branch(yes, next, no);
        self.b.go_to(next);
    }
}
