//! Places: `x.a[i].b = v`, `+=`, and what a builtin such as `push` changes.
//!
//! A path is followed step by step. As long as it only goes through records and tuples it stays in registers, and an assignment is
//! nothing but another number for a variable. Behind an index it is an address inside of an object, which has one owner from then on, so
//! that nobody else sees the change.
use crate::expr::chain;
use crate::func::{Fun, Own, V};
use tanda_core::ast::BinOp;
use tanda_core::hir::{Expr, Place, Step};
use tanda_core::{Span, Type};
use tanda_ir::object::{BODY, CAP, LEN};
use tanda_ir::{Cmp, Mem, Op, Val};
use tanda_rt::layout::{Kind, Ty};

/// Where a value is that can change
#[derive(Debug, Clone, Copy)]
pub enum Loc {
    /// Parts of a variable, from the first one on
    Part(u32, usize, Ty),
    /// An address, and bytes behind it
    Mem(Val, i32, Ty),
}

impl Loc {
    pub fn ty(self) -> Ty {
        match self {
            Loc::Part(_, _, ty) | Loc::Mem(_, _, ty) => ty,
        }
    }
}

impl<'e> Fun<'_, 'e> {
    pub fn load(&mut self, loc: Loc) -> Vec<Val> {
        match loc {
            Loc::Part(var, first, ty) => {
                let count = self.parts_of(ty).len();
                (first..first + count).map(|i| self.s.read(self.vars[var as usize].parts[i])).collect()
            }
            Loc::Mem(base, at, ty) => self.get(base, at, ty),
        }
    }
    pub fn save(&mut self, loc: Loc, parts: &[Val]) {
        match loc {
            Loc::Part(var, first, _) => {
                for (i, v) in parts.iter().enumerate() {
                    self.s.write(self.vars[var as usize].parts[first + i], *v);
                }
            }
            Loc::Mem(base, at, ty) => self.put(base, at, ty, parts),
        }
    }
    /// Puts a value there, and releases the one that was there.
    fn replace(&mut self, loc: Loc, parts: &[Val]) {
        let old = self.load(loc);
        self.save(loc, parts);
        self.release(loc.ty(), &old);
    }

    /// Calls a function of the runtime that changes the object at this place, and may put another one there.
    pub fn through(&mut self, loc: Loc, name: &str, span: Span, args: impl FnOnce(Val) -> Vec<Val>) -> Val {
        let (out, failed) = match loc {
            Loc::Mem(base, at, _) => {
                let place = self.s.op(Op::Address { base, index: None, scale: 1, at });
                self.rt(name, &args(place))
            }
            Loc::Part(_, _, ty) => {
                let parts = self.load(loc);
                let (slot, at) = self.spill(ty, &parts);
                let done = self.rt(name, &args(at));
                let parts = self.get(at, 0, ty);
                self.save(loc, &parts);
                self.give_back(slot);
                done
            }
        };
        if failed != tanda_ir::NONE {
            self.leave_if(failed, Some(span));
        }
        out
    }

    /// A field of a record or tuple. A box on the way gets one owner.
    fn field_at(&mut self, loc: Loc, i: usize, span: Span) -> Loc {
        let Some(field) = self.field_of(loc.ty(), i) else { return loc };
        match (loc, self.kind(loc.ty())) {
            (_, Kind::Boxed(inner)) => {
                let old = self.load(loc);
                let target = self.up.own_box(loc.ty(), inner);
                let out = self.s.b.emit(Op::Call(target, old), &[tanda_ir::Type::Ptr, tanda_ir::Type::Bool]);
                self.leave_if(out + 1, Some(span));
                self.save(loc, &[out]);
                Loc::Mem(out, BODY + field.at as i32, field.ty)
            }
            (Loc::Part(var, first, _), _) => Loc::Part(var, first + field.first as usize, field.ty),
            (Loc::Mem(base, at, _), _) => Loc::Mem(base, at + field.at as i32, field.ty),
        }
    }

    /// An item of a list or the value of a key, to write there. The object gets one owner.
    fn index_at(&mut self, loc: Loc, key: &V, span: Span) -> Loc {
        let number = self.number(loc.ty());
        match self.kind(loc.ty()) {
            Kind::List(item) => {
                let (list, i) = (self.load(loc)[0], self.one(key));
                let (unique, length) = (self.s.op(Op::Unique(list)), self.s.load(Mem::I64, list, LEN));
                let inside = self.s.compare(Cmp::Below, i, length);
                let quick = self.both(unique, inside);
                let (near, far, end) = (self.s.block(&[]), self.s.cold(), self.s.block(&[]));
                let out = self.s.var(tanda_ir::Type::Ptr);
                self.s.branch(quick, near, far);
                self.s.enter(near);
                let scale = self.size(item) as i32;
                let at = self.s.op(Op::Address { base: list, index: Some(i), scale, at: BODY });
                self.s.write(out, at);
                self.s.jump(end, &[]);
                self.s.enter(far);
                let at = self.through(loc, "list_change", span, |place| vec![place, number, i]);
                self.s.write(out, at);
                self.s.jump(end, &[]);
                self.s.enter(end);
                Loc::Mem(self.s.read(out), 0, item)
            }
            Kind::Map(entry) => {
                let Kind::Fields(fields) = self.kind(entry) else { return loc };
                let (slot, at) = self.spill(key.ty, &key.parts);
                let entry = self.through(loc, "map_change", span, |place| vec![place, number, at]);
                self.give_back(slot);
                Loc::Mem(entry, fields[1].at as i32, fields[1].ty)
            }
            _ => {
                self.up.refuse("a place inside of this type", span);
                loc
            }
        }
    }

    /// An item of a list or the value of a key, to read it: an address, bytes behind it, and the type.
    pub fn item(&mut self, from: &V, key: &V, span: Span) -> (Val, i32, Ty) {
        if self.s.dead() {
            return (self.s.op(Op::Null), 0, from.ty);
        }
        let (object, number) = (self.one(from), self.number(from.ty));
        match self.kind(from.ty) {
            Kind::List(item) => {
                let (i, length) = (self.one(key), self.s.load(Mem::I64, object, LEN));
                let inside = self.s.compare(Cmp::Below, i, length);
                let (near, far, end) = (self.s.block(&[]), self.s.cold(), self.s.block(&[]));
                let out = self.s.var(tanda_ir::Type::Ptr);
                self.s.branch(inside, near, far);
                self.s.enter(near);
                let scale = self.size(item) as i32;
                let at = self.s.op(Op::Address { base: object, index: Some(i), scale, at: BODY });
                self.s.write(out, at);
                self.s.jump(end, &[]);
                self.s.enter(far);
                let at = self.call("list_at", &[object, number, i], span);
                self.s.write(out, at);
                self.s.jump(end, &[]);
                self.s.enter(end);
                (self.s.read(out), 0, item)
            }
            Kind::Map(entry) => {
                let Kind::Fields(fields) = self.kind(entry) else { return (object, 0, entry) };
                let key = V { temp: false, ..key.clone() };
                let key = self.fit(key, fields[0].ty, span);
                let (slot, at) = self.spill(key.ty, &key.parts);
                let entry = self.call("map_at", &[object, number, at], span);
                self.give_back(slot);
                (entry, fields[1].at as i32, fields[1].ty)
            }
            _ => (object, 0, from.ty),
        }
    }

    /// Runs the indexes of a path, and holds them.
    pub fn keys(&mut self, place: &'e Place, later: &[&'e Expr]) -> Vec<V> {
        let mut exprs = crate::live::indexes(place);
        let count = exprs.len();
        exprs.extend(later);
        let one = |i: usize| {
            let v = self.lend(exprs[i], &exprs[i + 1..]);
            self.hold(&v);
            v
        };
        (0..count).map(one).collect()
    }

    /// Follows a path, but not into Json data: how many steps are left is the second result. With `put` it also stops before the last
    /// step when that is a key of a map, because the key does not have to be there.
    pub fn walk(&mut self, place: &'e Place, keys: &[V], put: bool, span: Span) -> (Loc, usize) {
        let var = self.var(place.slot);
        let (mut loc, mut keys) = (Loc::Part(var, 0, self.vars[var as usize].ty), keys.iter());
        for (i, step) in place.path.iter().enumerate() {
            let left = place.path.len() - i;
            match (step, self.kind(loc.ty())) {
                (_, Kind::Json) => return (loc, left),
                (_, Kind::Map(_)) if put && left == 1 => return (loc, left),
                (Step::Field(i), _) => loc = self.field_at(loc, *i as usize, span),
                (Step::Index(_), _) => {
                    let Some(key) = keys.next() else { return (loc, 0) };
                    loc = self.index_at(loc, key, span);
                }
            }
        }
        (loc, 0)
    }

    /// The last keys of a path, which lead into Json data, side by side in memory. They are held.
    pub fn json_keys(&mut self, keys: &[V], span: Span) -> (Val, Val) {
        let mut all = vec![];
        for key in keys {
            let parts = self.keep(V { temp: false, ..key.clone() });
            let json = if self.kind(key.ty) == Kind::Json { V { ty: key.ty, parts, temp: true } } else { self.to_json(key.ty, &parts, span) };
            self.hold(&json);
            all.push(json.parts[0]);
        }
        let (_, at) = self.room(8 * all.len() as u32);
        for (i, key) in all.iter().enumerate() {
            self.s.store(Mem::Ptr, at, 8 * i as i32, *key);
        }
        (at, self.s.int(all.len() as i64))
    }

    /// `root[a][b] = value` in Json data. It takes the value, which nobody may hold any more.
    pub fn json_put(&mut self, loc: Loc, (keys, count): (Val, Val), value: Val, span: Span) {
        self.through(loc, "json_set", span, |place| vec![place, keys, count, value]);
    }

    /// `m[key] = value`. It takes both, which nobody may hold any more.
    pub fn insert_at(&mut self, loc: Loc, key: (Ty, &[Val]), value: (Ty, &[Val]), span: Span) {
        let ((ks, k), (vs, v)) = (self.spill(key.0, key.1), self.spill(value.0, value.1));
        let number = self.number(loc.ty());
        self.through(loc, "map_put", span, |place| vec![place, number, k, v]);
        self.give_back(ks);
        self.give_back(vs);
    }
    pub fn insert(&mut self, var: u32, first: usize, ty: Ty, key: (Ty, &[Val]), value: (Ty, &[Val]), span: Span) {
        self.insert_at(Loc::Part(var, first, ty), key, value, span);
    }

    /// Adds at the end of the text or list there. `more` stays with its owner.
    pub fn append_at(&mut self, loc: Loc, more: Val, span: Span) {
        let old = self.load(loc)[0];
        // What is there belongs to the runtime now, also when it fails.
        let empty = self.empty(loc.ty());
        self.save(loc, &[empty]);
        let new = if self.kind(loc.ty()) == Kind::Str {
            self.call("str_concat", &[old, more], span)
        } else {
            let number = self.number(loc.ty());
            self.call("list_concat", &[old, more, number], span)
        };
        self.save(loc, &[new]);
    }

    /// Adds an item at the end of the list there. It takes the item, which nobody may hold any more.
    pub fn push_at(&mut self, loc: Loc, parts: &[Val], span: Span) {
        let Kind::List(item) = self.kind(loc.ty()) else { return };
        let old = self.load(loc)[0];
        let (unique, length) = (self.s.op(Op::Unique(old)), self.s.load(Mem::I64, old, LEN));
        let room = self.s.load(Mem::I64, old, CAP);
        let fits = self.s.compare(Cmp::Lt, length, room);
        let quick = self.both(unique, fits);
        let list = self.s.var(tanda_ir::Type::Ptr);
        self.s.write(list, old);
        let slow = self.not(quick);
        self.seldom(slow, |me| {
            let mark = me.mark();
            me.hold(&V { ty: item, parts: parts.to_vec(), temp: true });
            let (empty, number, one) = (me.empty(loc.ty()), me.number(loc.ty()), me.s.int(1));
            me.save(loc, &[empty]);
            let new = me.call("list_room", &[old, number, one], span);
            me.forget(mark);
            me.save(loc, &[new]);
            me.s.write(list, new);
        });
        let list = self.s.read(list);
        let at = self.address(list, length, item);
        self.put(at, BODY, item, parts);
        let one = self.s.int(1);
        let length = self.s.bin(tanda_ir::Bin::Add, length, one);
        self.s.store(Mem::I64, list, LEN, length);
    }

    /// Fields of a record that is in a variable. The values are held from `height` on.
    pub fn replace_fields(&mut self, var: u32, values: Vec<(u32, Vec<Val>)>, height: usize, span: Span) {
        if self.s.dead() {
            return self.forget(height);
        }
        let ty = self.vars[var as usize].ty;
        let ready: Vec<_> = values.into_iter().map(|(i, v)| (self.field_at(Loc::Part(var, 0, ty), i as usize, span), v)).collect();
        self.forget(height);
        for (loc, parts) in ready {
            self.replace(loc, &parts);
        }
    }

    /// Evaluates what is added to a text or list: parts of a chain, and the items of a short list one by one. Then adds them, and counts
    /// what each one weighs.
    pub fn grow(&mut self, slot: Option<u32>, parts: &[&'e Expr], ty: Ty, span: Span, place: impl FnOnce(&mut Self) -> (Loc, Span), pay_first: bool) {
        use tanda_core::hir::ExprKind;
        let mark = self.mark();
        // The parts, the type when it is an item, and where it is held
        let mut ready = vec![];
        for (i, e) in parts.iter().enumerate() {
            match (&e.kind, self.kind(ty)) {
                (ExprKind::List(items), Kind::List(item)) if items.len() <= 8 => {
                    for e in items {
                        let parts = self.own_as(e, item);
                        let height = self.mark();
                        self.hold(&V { ty: item, parts: parts.clone(), temp: true });
                        ready.push((parts, true, height));
                    }
                }
                _ => {
                    // The variable itself changes before its turn comes.
                    let own = slot.is_some() && Self::root(e).map(|slot| self.var(slot)) == slot;
                    let v = if own { self.own(e) } else { self.lend(e, &parts[i + 1..]) };
                    let v = self.fit(v, ty, span);
                    let height = self.mark();
                    self.hold(&v);
                    ready.push((v.parts, false, height));
                }
            }
        }
        if self.s.dead() {
            return self.forget(mark);
        }
        let whole = |parts: &Vec<Val>| V { ty, parts: parts.clone(), temp: false };
        if pay_first {
            ready.iter().filter(|r| !r.1).for_each(|r| self.pay(&whole(&r.0), span));
        }
        let (loc, at) = place(self);
        for (parts, item, height) in ready {
            if item {
                // It belongs to the list now, and nothing is held at this height any more.
                if matches!(self.kind(ty), Kind::List(item) if self.heap(item)) {
                    self.owned[height] = Own::Temp(ty, vec![]);
                }
                self.push_at(loc, &parts, at);
            } else {
                self.append_at(loc, parts[0], at);
                if !pay_first {
                    self.pay(&whole(&parts), span);
                }
            }
        }
        self.end(mark);
    }

    pub fn assign(&mut self, place: &'e Place, op: Option<BinOp>, value: &'e Expr, span: Span) {
        let var = self.var(place.slot);
        let whole = Loc::Part(var, 0, self.vars[var as usize].ty);
        let grows = op == Some(BinOp::Add) && matches!(value.ty, Type::Str | Type::List(_));
        let mut parts = vec![];
        if grows {
            chain(value, &mut parts);
        }
        if place.path.is_empty() {
            match op {
                None => {
                    let parts = self.own_as(value, whole.ty());
                    if !self.s.dead() {
                        self.replace(whole, &parts);
                    }
                }
                Some(_) if grows => self.grow(Some(var), &parts, whole.ty(), span, |_| (whole, span), false),
                Some(op) => {
                    let out = self.arithmetic(op, &value.ty, |me| me.load(whole)[0], value, span);
                    if !self.s.dead() {
                        self.save(whole, &[out]);
                    }
                }
            }
            return;
        }
        let mark = self.mark();
        let later = if grows { parts.clone() } else { vec![value] };
        let keys = self.keys(place, &later);
        if grows {
            let ty = self.ty(&value.ty);
            let to = |me: &mut Self| {
                let (loc, left) = me.walk(place, &keys, false, place.span);
                if left > 0 {
                    me.up.refuse("+= in Json data", place.span);
                }
                (loc, place.span)
            };
            self.grow(Some(var), &parts, ty, span, to, true);
            return self.end(mark);
        }
        let height = self.mark();
        let v = self.own(value);
        self.hold(&v);
        if self.s.dead() {
            return self.forget(mark);
        }
        let (loc, left) = self.walk(place, &keys, op.is_none(), place.span);
        match (op, self.kind(loc.ty())) {
            (Some(op), Kind::Int | Kind::Float) => {
                let (a, b) = (self.load(loc)[0], self.one(&v));
                let out = if value.ty == Type::Int { self.whole(op, a, b, None, place.span) } else { self.floats(op, a, b) };
                self.save(loc, &[out]);
            }
            (Some(_), _) => self.up.refuse("an operator with = on this type", place.span),
            (None, Kind::Json) if left > 0 => {
                let last = self.json_keys(&keys[keys.len() - left..], place.span);
                // The keys are held above the value.
                self.owned[height] = Own::Temp(loc.ty(), vec![]);
                self.json_put(loc, last, v.parts[0], place.span);
            }
            (None, Kind::Map(entry)) if left > 0 => {
                let Kind::Fields(fields) = self.kind(entry) else { return };
                self.forget(height);
                let parts = self.fit_held(v, fields[1].ty, place.span);
                self.hold(&V { ty: fields[1].ty, parts: parts.clone(), temp: true });
                let key = keys[keys.len() - 1].clone();
                let key = self.fit(V { temp: false, ..key }, fields[0].ty, place.span);
                let key = self.keep(key);
                self.forget(height);
                self.insert_at(loc, (fields[0].ty, &key), (fields[1].ty, &parts), place.span);
            }
            (None, _) => {
                self.forget(height);
                let parts = self.fit_held(v, loc.ty(), place.span);
                self.replace(loc, &parts);
            }
        }
        self.end(mark);
    }

    fn fit_held(&mut self, v: V, ty: Ty, span: Span) -> Vec<Val> {
        let v = self.fit(v, ty, span);
        self.keep(v)
    }
}
