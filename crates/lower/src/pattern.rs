//! Patterns: `match`, and the names that `let` and `for` make.
//!
//! A pattern looks at a value without owning it. Only when the whole pattern fits, the names get their values: they are taken out of a
//! value that belongs to the `match` alone, or they look into one that belongs to a variable for as long as nothing changes that.
use crate::func::{Fun, V};
use tanda_core::hir::{Arm, Expr, Pat};
use tanda_core::{Span, Value};
use tanda_ir::{Block, Cmp, End, Mem, Op, Val};
use tanda_rt::layout::{Field, Kind, Ty};

/// A name and its value. `at`: its first part in the whole value. Without it, it is in a box.
struct Bind {
    slot: u32,
    v: V,
    at: Option<usize>,
}

impl<'e> Fun<'_, 'e> {
    /// Goes to `no` when the pattern does not fit. `at` is where `v` begins in the whole value.
    fn test(&mut self, pat: &Pat, v: &V, at: Option<usize>, no: Block, binds: &mut Vec<Bind>, span: Span) {
        if self.s.dead() {
            return;
        }
        match pat {
            Pat::Any | Pat::Literal(Value::Unit) => {}
            Pat::Bind(slot) => binds.push(Bind { slot: *slot, v: V { temp: false, ..v.clone() }, at }),
            Pat::Literal(value) => {
                let mark = self.mark();
                let k = self.constant(value, v.ty, span);
                self.hold(&k);
                let fits = self.same(v, &k);
                self.end(mark);
                self.go_on(fits, no);
            }
            Pat::Range(from, to) => {
                let (x, from, to) = (self.one(v), self.s.int(*from), self.s.int(*to));
                let fits = if self.kind(v.ty) == Kind::Json {
                    self.rt("json_between", &[x, from, to]).0
                } else {
                    let (a, b) = (self.s.compare(Cmp::Le, from, x), self.s.compare(Cmp::Le, x, to));
                    self.both(a, b)
                };
                self.go_on(fits, no);
            }
            Pat::Tuple(pats) => {
                for (i, pat) in pats.iter().enumerate() {
                    self.inner(pat, v, self.field_of(v.ty, i), at, no, binds, span);
                }
            }
            Pat::Record(fields) => {
                for (i, pat) in fields {
                    self.inner(pat, v, self.field_of(v.ty, *i as usize), at, no, binds, span);
                }
            }
            Pat::Variant(variant, pats) => {
                let fits = self.is_variant(v, *variant);
                self.go_on(fits, no);
                for (i, pat) in pats.iter().enumerate() {
                    self.inner(pat, v, self.payload_of(v.ty, *variant, i), at, no, binds, span);
                }
            }
            Pat::Or(pats) => {
                let yes = self.s.block(&[]);
                for pat in pats {
                    let next = self.s.block(&[]);
                    self.test(pat, v, at, next, binds, span);
                    self.s.jump(yes, &[]);
                    self.s.enter(next);
                }
                self.s.jump(no, &[]);
                self.s.enter(yes);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn inner(&mut self, pat: &Pat, v: &V, field: Option<Field>, at: Option<usize>, no: Block, binds: &mut Vec<Bind>, span: Span) {
        if matches!(pat, Pat::Any) || self.s.dead() {
            return;
        }
        let boxed = matches!(self.kind(v.ty), Kind::Boxed(_));
        let at = at.zip(field).filter(|_| !boxed).map(|(at, field)| at + field.first as usize);
        let piece = self.part(v, field);
        self.test(pat, &piece, at, no, binds, span);
    }

    fn go_on(&mut self, fits: Val, no: Block) {
        let next = self.s.block(&[]);
        self.s.branch(fits, next, no);
        self.s.enter(next);
    }

    /// Gives the names their values. What an owned value has besides them is released; it is not held any more. `own`: the names need
    /// owners, because the variable that they look into changes.
    fn bind(&mut self, binds: Vec<Bind>, whole: &V, own: bool) {
        if self.s.dead() {
            // Something that nobody gets to can still read them.
            for b in binds {
                self.scope.vars[b.slot as usize] = self.new_var(b.v.ty, &b.v.parts, true);
            }
            return;
        }
        if !whole.temp {
            for Bind { slot, v, .. } in binds {
                let own = own || self.scope.live.changed[slot as usize];
                self.scope.vars[slot as usize] = if own {
                    self.retain(v.ty, &v.parts);
                    self.owner(v.ty, &v.parts)
                } else {
                    self.new_var(v.ty, &v.parts, false)
                };
            }
            return;
        }
        let null = self.s.op(Op::Null);
        let mut rest = whole.parts.clone();
        for b in &binds {
            match b.at {
                Some(at) => {
                    let end = at + b.v.parts.len();
                    let objects: Vec<bool> = self.parts_of(whole.ty)[at..end].iter().map(|p| p.object.is_some()).collect();
                    rest[at..end].iter_mut().zip(objects).filter(|(_, object)| *object).for_each(|(p, _)| *p = null);
                }
                None => self.retain(b.v.ty, &b.v.parts),
            }
        }
        self.release(whole.ty, &rest);
        for Bind { slot, v, .. } in binds {
            self.scope.vars[slot as usize] = self.owner(v.ty, &v.parts);
        }
    }

    /// `let`. The checker made sure that the pattern always fits.
    pub fn bind_let(&mut self, pat: &'e Pat, value: &'e Expr) {
        if let Pat::Any = pat {
            return self.run(value);
        }
        let v = self.own(value);
        self.bind_sure(pat, &v, value.span);
    }
    /// The item of a loop
    pub fn bind_item(&mut self, pat: &'e Pat, item: V, span: Span) {
        self.bind_sure(pat, &item, span);
    }
    fn bind_sure(&mut self, pat: &'e Pat, v: &V, span: Span) {
        let mut binds = vec![];
        let never = self.s.cold();
        self.test(pat, v, Some(0), never, &mut binds, span);
        if self.s.dead() {
            crate::live::names(pat, &mut |slot| {
                let ty = self.up.tables.types.add(&tanda_core::Type::Unit);
                self.scope.vars[slot as usize] = self.new_var(ty, &[], true);
            });
            return;
        }
        self.bind(binds, v, false);
        let here = self.s.b.block;
        self.s.enter(never);
        self.s.end_with(End::Unreachable);
        self.s.go(here);
    }

    /// `out`: the type of the value and the variables that get it, when somebody asks for it.
    pub fn matches(&mut self, value: &'e Expr, arms: &'e [Arm], out: Option<(Ty, &[u32])>, span: Span) {
        let mark = self.mark();
        let guards: Vec<&Expr> = arms.iter().filter_map(|arm| arm.guard.as_ref()).collect();
        let v = self.lend(value, &guards);
        self.hold(&v);
        let end = self.s.block(&[]);
        let view = V { temp: false, ..v.clone() };
        for arm in arms {
            if self.s.dead() {
                break;
            }
            let (next, mut binds) = (self.s.block(&[]), vec![]);
            self.test(&arm.pat, &view, Some(0), next, &mut binds, value.span);
            if let Some(guard) = &arm.guard {
                for b in &binds {
                    // Nobody owns them yet, so that nothing has to be given back when the guard says no.
                    self.scope.vars[b.slot as usize] = self.new_var(b.v.ty, &b.v.parts, false);
                    if self.scope.live.changed[b.slot as usize] && self.heap(b.v.ty) {
                        self.up.refuse("a guard behind a name that changes", span);
                    }
                }
                let yes = self.s.block(&[]);
                self.cond(guard, yes, next);
                self.s.enter(yes);
            }
            let held = self.owned.clone();
            if !self.s.dead() {
                self.forget(mark);
                let own = !v.temp && Self::root(value).is_some_and(|slot| self.disturbed(slot, &[&arm.body]));
                self.bind(binds, &v, own);
                match out {
                    Some((ty, vars)) => {
                        let parts = self.own_as(&arm.body, ty);
                        self.write_all(vars, &parts);
                    }
                    None => self.run(&arm.body),
                }
                self.end(mark);
                self.s.jump(end, &[]);
            }
            self.owned = held;
            self.s.enter(next);
        }
        self.forget(mark);
        self.s.end_with(End::Unreachable);
        self.s.enter(end);
    }

    /// Reads the entry of a map at this position, and gives what lies in it for the key and for the value.
    pub fn entry(&mut self, map: Val, i: Val, entry: Ty) -> (V, V) {
        let entries = self.s.load(Mem::Ptr, map, tanda_rt::layout::objects::ENTRIES);
        let at = self.address(entries, i, entry);
        let v = V { ty: entry, parts: self.get(at, 0, entry), temp: false };
        (self.part(&v, self.field_of(entry, 0)), self.part(&v, self.field_of(entry, 1)))
    }
}
