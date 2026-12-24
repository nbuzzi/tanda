//! Builtins. Those that are used all the time, and those that are given a function, are written out here. All others go to the runtime,
//! which knows them by their number.
use crate::expr::Over;
use crate::func::{Fun, Own, V};
use crate::place::Loc;
use tanda_core::builtins::ALL;
use tanda_core::hir::{Expr, ExprKind, Lambda, Place};
use tanda_core::{Span, Type};
use tanda_ir::object::LEN;
use tanda_ir::{Bin, Block, Cmp, Convert, FloatUn, Mem, Op, Val};
use tanda_rt::layout::{Kind, Ty};

/// A function given to a builtin such as `map`. A lambda that is written there becomes part of the loop.
#[derive(Clone)]
enum Callee<'e> {
    Inline(&'e Lambda),
    Direct(u32),
    Value(V, Vec<Ty>, Ty),
}

/// The function, and the type of what it gives
struct Given<'e> {
    callee: Callee<'e>,
    result: Ty,
}

impl<'e> Fun<'_, 'e> {
    pub fn builtin(&mut self, e: &'e Expr, id: u16, types: &[Type], change: Option<&'e Place>, args: &'e [Expr], ty: Ty) -> V {
        let span = e.span;
        let name = ALL.get(id as usize).map_or("", |b| b.name);
        let mark = self.mark();
        if let Some(place) = change {
            let v = self.changes(name, id, types, place, args, ty, span);
            self.end(mark);
            return v;
        }
        if let Some(v) = self.machine(name, args, ty, span) {
            self.end(mark);
            return v;
        }
        let later: Vec<&Expr> = args.iter().collect();
        let mut values = vec![];
        for (i, e) in args.iter().enumerate() {
            let v = self.lend(e, &later[i + 1..]);
            self.hold(&v);
            values.push(v);
        }
        if self.s.dead() {
            self.forget(mark);
            return self.undef(ty);
        }
        let v = match self.known(name, &values, id, types, args, ty, span) {
            // What it gives can be a piece of an argument, which is released now.
            Some(v) => V { ty: v.ty, parts: self.keep(v), temp: true },
            None => self.generic(id, types, args, &values, ty, span),
        };
        self.end(mark);
        v
    }

    /// The arguments of a call side by side in memory, and their type
    fn row(&mut self, args: &'e [Expr], values: &[V], span: Span) -> (u32, Val, Ty) {
        let types: Vec<Type> = args.iter().map(|a| a.ty.clone()).collect();
        let row = self.up.tables.types.add_fields(&types);
        let (slot, at) = self.room(self.size(row));
        if let Kind::Fields(fields) = self.kind(row) {
            for (field, v) in fields.iter().zip(values) {
                let v = self.fit(V { temp: false, ..v.clone() }, field.ty, span);
                self.put(at, field.at as i32, field.ty, &v.parts);
            }
        }
        (slot, at, row)
    }

    /// Calls the runtime, which converts what it has to and counts the steps.
    fn generic(&mut self, id: u16, types: &[Type], args: &'e [Expr], values: &[V], ty: Ty, span: Span) -> V {
        let (slot, at, row) = self.row(args, values, span);
        let call = self.table_call(id, types, row, None, ty);
        let (result, to) = self.room(self.size(ty));
        self.call("builtin", &[call, at, to], span);
        let parts = self.get(to, 0, ty);
        self.give_back(slot);
        self.give_back(result);
        V { ty, parts, temp: true }
    }

    // Those that change something

    #[allow(clippy::too_many_arguments)]
    fn changes(&mut self, name: &str, id: u16, types: &[Type], place: &'e Place, args: &'e [Expr], ty: Ty, span: Span) -> V {
        let later: Vec<&Expr> = args.iter().collect();
        let keys = self.keys(place, &later);
        match (name, args) {
            ("list.push", [value]) => {
                let height = self.mark();
                let v = self.own(value);
                self.hold(&v);
                if self.s.dead() {
                    return self.unit();
                }
                let (loc, _) = self.walk(place, &keys, false, span);
                let Kind::List(item) = self.kind(loc.ty()) else { return self.unit() };
                self.forget(height);
                let v = self.fit(v, item, span);
                let parts = self.keep(v);
                self.push_at(loc, &parts, span);
                return self.unit();
            }
            ("map.insert", [key, value]) => {
                let height = self.mark();
                let k = self.own(key);
                self.hold(&k);
                let v = self.own(value);
                self.hold(&v);
                if self.s.dead() {
                    return self.unit();
                }
                let (loc, _) = self.walk(place, &keys, false, span);
                let Kind::Map(entry) = self.kind(loc.ty()) else { return self.unit() };
                let Kind::Fields(fields) = self.kind(entry) else { return self.unit() };
                let v = self.fit(v, fields[1].ty, span);
                let value = self.keep(v);
                let k = self.fit(k, fields[0].ty, span);
                let key = self.keep(k);
                self.forget(height);
                self.insert_at(loc, (fields[0].ty, &key), (fields[1].ty, &value), span);
                return self.unit();
            }
            ("list.extend", [more]) => {
                let v = self.lend(more, &[]);
                // The same list at both ends: it needs an owner of its own while it changes.
                let v = V { ty: v.ty, parts: self.keep(v), temp: true };
                self.hold(&v);
                if self.s.dead() {
                    return self.unit();
                }
                let (loc, _) = self.walk(place, &keys, false, span);
                self.append_at(loc, v.parts[0], span);
                self.pay(&v, span);
                return self.unit();
            }
            _ => {}
        }
        let mut values = vec![];
        for (i, e) in args.iter().enumerate() {
            let own = Self::root(e).is_some_and(|slot| self.var(slot) == self.var(place.slot));
            let v = if own { self.own(e) } else { self.lend(e, &later[i + 1..]) };
            self.hold(&v);
            values.push(v);
        }
        if self.s.dead() {
            return self.undef(ty);
        }
        let (loc, left) = self.walk(place, &keys, false, span);
        let (slot, at, row) = self.row(args, &values, span);
        let call = self.table_call(id, types, row, Some(loc.ty()), ty);
        let (result, to) = self.room(self.size(ty));
        let v = if left == 0 {
            self.through(loc, "builtin_change", span, |place| vec![call, place, at, to]);
            V { ty, parts: self.get(to, 0, ty), temp: true }
        } else {
            // A piece of Json data: it is taken out, changed and put back.
            let (path, count) = self.json_keys(&keys[keys.len() - left..], span);
            let root = self.load(loc)[0];
            let piece = self.call("json_walk", &[root, path, count], span);
            let height = self.mark();
            let var = self.owner(loc.ty(), &[piece]);
            self.through(Loc::Part(var, 0, loc.ty()), "builtin_change", span, |place| vec![call, place, at, to]);
            let v = V { ty, parts: self.get(to, 0, ty), temp: true };
            let piece = self.take(var, 0, 1)[0];
            self.forget(height);
            self.hold(&v);
            self.json_put(loc, (path, count), piece, span);
            self.forget(height);
            v
        };
        self.give_back(slot);
        self.give_back(result);
        v
    }

    // Those that need nothing from the runtime, or one function of it. The arguments are held.

    #[allow(clippy::too_many_arguments)]
    fn known(&mut self, name: &str, v: &[V], id: u16, types: &[Type], args: &'e [Expr], ty: Ty, span: Span) -> Option<V> {
        let bool = |out: Val| Some(V { ty, parts: vec![out], temp: false });
        let zero = self.s.int(0);
        match (name, v) {
            ("print", [v]) => {
                let ((slot, at), number) = (self.spill(v.ty, &v.parts), self.number(v.ty));
                self.call("print", &[at, number], span);
                self.give_back(slot);
                Some(self.unit())
            }
            ("fail", [v]) => {
                let text = self.one(v);
                self.raise("fail_text", &[text], span);
                Some(self.undef(ty))
            }
            ("str", [v]) if self.kind(v.ty) == Kind::Int => {
                let x = self.one(v);
                let out = self.call("str_int", &[x], span);
                Some(self.object(ty, out))
            }
            ("list.len" | "map.len" | "bytes.len", [v]) => bool(self.length(v)),
            ("list.is_empty" | "map.is_empty" | "str.is_empty", [v]) => {
                let length = self.length(v);
                bool(self.s.compare(Cmp::Eq, length, zero))
            }
            ("str.len", [v]) => {
                let text = self.one(v);
                let count = self.s.var(tanda_ir::Type::I64);
                let known = self.s.load(Mem::I64, text, tanda_ir::object::INFO);
                self.s.write(count, known);
                let unknown = self.s.compare(Cmp::Lt, known, zero);
                self.seldom(unknown, |me| {
                    let n = me.rt("str_len", &[text]).0;
                    me.s.write(count, n);
                });
                self.pay(v, span);
                bool(self.s.read(count))
            }
            ("list.first" | "list.last" | "list.get", [list, ..]) => {
                let Kind::List(item) = self.kind(list.ty) else { return None };
                let (object, length) = (self.one(list), self.length(list));
                let i = match name {
                    "list.first" => zero,
                    "list.last" => {
                        let one = self.s.int(1);
                        self.s.bin(Bin::Sub, length, one)
                    }
                    _ => {
                        let i = self.one(&v[1]);
                        let from_end = self.s.bin(Bin::Add, i, length);
                        let negative = self.s.compare(Cmp::Lt, i, zero);
                        self.s.op(Op::Select(tanda_ir::Type::I64, negative, from_end, i))
                    }
                };
                let there = self.s.compare(Cmp::Below, i, length);
                Some(self.perhaps(there, ty, span, |me| {
                    let from = me.address(object, i, item);
                    V { ty: item, parts: me.get(from, tanda_ir::object::BODY, item), temp: false }
                }))
            }
            ("map.get" | "map.has", [map, key]) => {
                let Kind::Map(entry) = self.kind(map.ty) else { return None };
                let key = self.fit(V { temp: false, ..key.clone() }, self.field_of(entry, 0)?.ty, span);
                let ((slot, at), number, object) = (self.spill(key.ty, &key.parts), self.number(map.ty), self.one(map));
                let i = self.rt("map_find", &[object, number, at]).0;
                self.give_back(slot);
                let there = self.s.compare(Cmp::Ge, i, zero);
                if name == "map.has" {
                    return bool(there);
                }
                Some(self.perhaps(there, ty, span, |me| me.entry(object, i, entry).1))
            }
            ("option.is_some" | "result.is_err", [v]) => bool(self.is_variant(v, 1)),
            ("option.is_none" | "result.is_ok", [v]) => bool(self.is_variant(v, 0)),
            ("option.or" | "result.or", [v, other]) => {
                let full = if name == "option.or" { 1 } else { 0 };
                let there = self.is_variant(v, full);
                let parts = self.either(
                    there,
                    ty,
                    |me| me.piece(v, full, ty, span),
                    |me| {
                        let other = me.fit(V { temp: false, ..other.clone() }, ty, span);
                        me.keep(other)
                    },
                );
                Some(V { ty, parts, temp: true })
            }
            ("option.expect", [v, words]) => {
                let (there, words) = (self.is_variant(v, 1), self.one(words));
                let missing = self.not(there);
                self.seldom(missing, |me| me.raise("fail_text", &[words], span));
                Some(V { ty, parts: self.piece(v, 1, ty, span), temp: true })
            }
            ("option.ok_or", [v, other]) => {
                let there = self.is_variant(v, 1);
                let [good, bad] = [0, 1].map(|variant| self.payload_of(ty, variant, 0).map_or(ty, |f| f.ty));
                let parts = self.either(
                    there,
                    ty,
                    |me| {
                        let inside = me.piece(v, 1, good, span);
                        me.variant(ty, 0, &[inside], span).parts
                    },
                    |me| {
                        let other = me.fit(V { temp: false, ..other.clone() }, bad, span);
                        let other = me.keep(other);
                        me.variant(ty, 1, &[other], span).parts
                    },
                );
                Some(V { ty, parts, temp: true })
            }
            ("result.ok" | "result.err", [v]) => {
                let variant = if name == "result.ok" { 0 } else { 1 };
                let there = self.is_variant(v, variant);
                Some(self.perhaps(there, ty, span, |me| {
                    let field = me.payload_of(v.ty, variant, 0);
                    me.part(&V { temp: false, ..v.clone() }, field)
                }))
            }
            ("min" | "max", [a, b]) => {
                let (x, y) = (self.one(a), self.one(b));
                let (kx, ky) = match self.kind(a.ty) {
                    Kind::Int => (x, y),
                    // The order that `sort` uses: as whole numbers, when the bits of negative ones are turned over
                    Kind::Float => (self.total(x), self.total(y)),
                    _ => return None,
                };
                let second = self.s.compare(if name == "min" { Cmp::Lt } else { Cmp::Gt }, ky, kx);
                let reg = self.up.regs(ty)[0];
                bool(self.s.op(Op::Select(reg, second, y, x)))
            }
            ("int.abs", [v]) => {
                let x = self.one(v);
                let least = self.s.int(i64::MIN);
                let wrong = self.s.compare(Cmp::Eq, x, least);
                self.seldom(wrong, |me| {
                    me.generic(id, types, args, std::slice::from_ref(v), ty, span);
                });
                let (minus, negative) = (self.s.bin(Bin::Sub, zero, x), self.s.compare(Cmp::Lt, x, zero));
                bool(self.s.op(Op::Select(tanda_ir::Type::I64, negative, minus, x)))
            }
            ("int.float", [v]) => {
                let x = self.one(v);
                bool(self.s.op(Op::Convert(Convert::IntToFloat, x)))
            }
            ("float.abs" | "float.sqrt", [v]) => {
                let x = self.one(v);
                bool(self.s.op(Op::FloatUn(if name == "float.abs" { FloatUn::Abs } else { FloatUn::Sqrt }, x)))
            }
            ("float.floor" | "float.ceil" | "float.round", [v]) => {
                let x = self.one(v);
                // Without its fraction, and then one more or less.
                let cut = self.s.op(Op::FloatToInt(x));
                let out = self.s.var(tanda_ir::Type::I64);
                self.s.write(out, cut);
                // Not a number, or too large: the library finds the words, or a result after all.
                self.seldom(cut + 1, |me| {
                    let v = me.generic(id, types, args, std::slice::from_ref(v), ty, span);
                    let n = me.one(&v);
                    me.s.write(out, n);
                });
                let n = self.s.read(out);
                let whole = self.s.op(Op::Convert(Convert::IntToFloat, n));
                let (more, less) = match name {
                    "float.floor" => (None, Some(self.s.op(Op::FloatCompare(Cmp::Lt, x, whole)))),
                    "float.ceil" => (Some(self.s.op(Op::FloatCompare(Cmp::Gt, x, whole))), None),
                    _ => {
                        let rest = self.s.op(Op::FloatBin(tanda_ir::FloatBin::Sub, x, whole));
                        let [up, down] = [0.5f64, -0.5].map(|x| self.s.op(Op::Float(x.to_bits())));
                        let more = self.s.op(Op::FloatCompare(Cmp::Ge, rest, up));
                        (Some(more), Some(self.s.op(Op::FloatCompare(Cmp::Le, rest, down))))
                    }
                };
                let mut n = n;
                for (which, op) in [(more, Bin::Add), (less, Bin::Sub)] {
                    if let Some(which) = which {
                        let one = self.s.op(Op::Convert(Convert::BoolToInt, which));
                        n = self.s.bin(op, n, one);
                    }
                }
                bool(n)
            }
            _ => None,
        }
    }

    fn length(&mut self, v: &V) -> Val {
        let object = self.one(v);
        self.s.load(Mem::I64, object, LEN)
    }

    /// A whole number that has the place of this Float in the order of all of them
    fn total(&mut self, x: Val) -> Val {
        let bits = self.s.op(Op::Convert(Convert::FloatBits, x));
        let (far, one) = (self.s.int(63), self.s.int(1));
        let sign = self.s.bin(Bin::Shr, bits, far);
        let mask = self.s.bin(Bin::ShrZero, sign, one);
        self.s.bin(Bin::Xor, bits, mask)
    }

    /// What a variant of a value that is lent carries, with an owner of its own
    fn piece(&mut self, v: &V, variant: u32, ty: Ty, span: Span) -> Vec<Val> {
        let field = self.payload_of(v.ty, variant, 0);
        let piece = self.part(&V { temp: false, ..v.clone() }, field);
        let piece = self.fit(piece, ty, span);
        self.keep(piece)
    }

    /// `Some` of something that is lent, or None
    fn perhaps(&mut self, there: Val, ty: Ty, span: Span, value: impl FnOnce(&mut Self) -> V) -> V {
        let inside = self.payload_of(ty, 1, 0).map_or(ty, |f| f.ty);
        let parts = self.either(
            there,
            ty,
            |me| {
                let v = value(me);
                let v = me.fit(v, inside, span);
                let parts = me.keep(v);
                me.variant(ty, 1, &[parts], span).parts
            },
            |me| me.variant(ty, 0, &[], span).parts,
        );
        V { ty, parts, temp: true }
    }

    // Those that are given a function

    /// The function stays held until `owned` is short again.
    fn given(&mut self, f: &'e Expr) -> Given<'e> {
        let result = match &f.ty {
            Type::Fn(_, result) => self.ty(result),
            _ => self.ty(&Type::Never),
        };
        let callee = match (&f.kind, &f.ty) {
            (ExprKind::Lambda(lambda), _) => Callee::Inline(lambda),
            (ExprKind::FuncRef(i), _) => Callee::Direct(*i),
            _ => self.given_value(f),
        };
        Given { callee, result }
    }
    fn given_value(&mut self, f: &'e Expr) -> Callee<'e> {
        let v = self.lend(f, &[]);
        self.hold(&v);
        let (params, result) = match &f.ty {
            Type::Fn(params, result) => (params.iter().map(|ty| self.ty(ty)).collect(), self.ty(result)),
            _ => (vec![], v.ty),
        };
        Callee::Value(v, params, result)
    }

    /// Calls it. Arguments that are owned are handed over, and the result is owned.
    fn apply(&mut self, f: &Given<'e>, args: Vec<V>, steps: i64, span: Span) -> V {
        let (params, result) = match &f.callee {
            Callee::Inline(lambda) => {
                let parts = self.inline(lambda, args, f.result);
                return V { ty: f.result, parts, temp: true };
            }
            Callee::Direct(i) => self.up.types_of(*i),
            Callee::Value(_, params, result) => (params.clone(), *result),
        };
        let mark = self.mark();
        // All that are owned are held before the first one is converted.
        let places: Vec<usize> = args.iter().map(|v| (self.mark(), self.hold(v)).0).collect();
        let mut parts = vec![];
        for ((v, ty), place) in args.into_iter().zip(&params).zip(places) {
            if v.temp && self.heap(v.ty) {
                self.owned[place] = Own::Temp(v.ty, vec![]);
            }
            let v = self.fit(v, *ty, span);
            let v = V { ty: *ty, parts: self.keep(v), temp: true };
            self.hold(&v);
            parts.extend(v.parts);
        }
        let v = match &f.callee {
            Callee::Direct(i) => self.call_func(*i, parts, mark, span),
            Callee::Value(v, ..) => self.call_value(v, (&params, result), parts, steps, mark, span),
            Callee::Inline(_) => return self.undef(f.result),
        };
        let v = self.fit(v, f.result, span);
        V { ty: f.result, parts: self.keep(v), temp: true }
    }

    /// Goes to one of the blocks, as the function says about this item.
    fn ask(&mut self, f: &Given<'e>, item: &V, yes: Block, no: Block, span: Span) {
        let v = self.apply(f, vec![V { temp: false, ..item.clone() }], 1, span);
        let answer = self.one(&v);
        self.s.branch(answer, yes, no);
    }

    fn machine(&mut self, name: &str, args: &'e [Expr], ty: Ty, span: Span) -> Option<V> {
        match (name, args) {
            ("list.map" | "list.filter" | "list.filter_map" | "list.flat_map" | "list.each", [list, f]) => {
                let (over, f) = (self.over(list, &[f], true, span), self.given(f));
                if self.s.dead() {
                    return Some(self.undef(ty));
                }
                let empty = if name == "list.each" { vec![] } else { vec![self.new_list(name, &over, ty, span)] };
                let out = self.owner(ty, &empty);
                let loc = Loc::Part(out, 0, ty);
                let element = if let Kind::List(item) = self.kind(ty) { item } else { ty };
                self.each(over, span, |me, item, _, _| match name {
                    "list.filter" => {
                        let (yes, no) = (me.s.block(&[]), me.s.block(&[]));
                        me.ask(&f, &item, yes, no, span);
                        me.s.enter(yes);
                        let item = me.fit(item, element, span);
                        let parts = me.keep(item);
                        me.push_at(loc, &parts, span);
                        me.s.jump(no, &[]);
                        me.s.enter(no);
                    }
                    _ => {
                        let v = me.apply(&f, vec![item], 1, span);
                        if me.s.dead() {
                            return;
                        }
                        match name {
                            "list.each" => me.done(&v),
                            "list.map" => {
                                let v = me.fit(v, element, span);
                                let parts = me.keep(v);
                                me.push_at(loc, &parts, span);
                            }
                            "list.filter_map" => {
                                let (yes, no) = (me.s.block(&[]), me.s.block(&[]));
                                let some = me.is_variant(&v, 1);
                                me.s.branch(some, yes, no);
                                me.s.enter(yes);
                                let field = me.payload_of(v.ty, 1, 0);
                                let v = me.unpack(&v, field);
                                let v = me.fit(v, element, span);
                                let parts = me.keep(v);
                                me.push_at(loc, &parts, span);
                                me.s.jump(no, &[]);
                                me.s.enter(no);
                            }
                            _ => {
                                let mark = me.mark();
                                let v = me.fit(v, ty, span);
                                me.hold(&v);
                                me.append_at(loc, v.parts[0], span);
                                me.pay(&v, span);
                                me.end(mark);
                            }
                        }
                    }
                });
                let parts = self.taken(out, ty);
                Some(V { ty, parts, temp: true })
            }
            ("list.par_map", [list, f]) => {
                let list = if let ExprKind::RangeToList(range) = &list.kind { range } else { list };
                let v = self.lend(list, &[f]);
                self.hold(&v);
                let result = if let Type::Fn(_, result) = &f.ty { self.ty(result) } else { ty };
                let callee = self.given_value(f);
                if self.s.dead() {
                    return Some(self.undef(ty));
                }
                let f = Given { callee, result };
                let v = if self.kind(v.ty) == Kind::Range {
                    let made = self.call("list_range", &[v.parts[0], v.parts[1]], span);
                    let ty = self.ty(&Type::List(Box::new(Type::Int)));
                    let v = self.object(ty, made);
                    self.hold(&v);
                    v
                } else {
                    v
                };
                let (Kind::List(item), Kind::List(element)) = (self.kind(v.ty), self.kind(ty)) else { return None };
                let over = Over::Items(v, item);
                let new = self.new_list("list.map", &over, ty, span);
                let out = self.owner(ty, &[new]);
                self.each_with(over, None, span, |me, item, _, _| {
                    let v = me.apply(&f, vec![item], 2, span);
                    let v = me.fit(v, element, span);
                    let parts = me.keep(v);
                    me.push_at(Loc::Part(out, 0, ty), &parts, span);
                });
                let parts = self.taken(out, ty);
                Some(V { ty, parts, temp: true })
            }
            ("list.fold", [list, init, f]) => {
                let over = self.over(list, &[init, f], true, span);
                let first = self.own_as(init, ty);
                let acc = self.owner(ty, &first);
                let f = self.given(f);
                if self.s.dead() {
                    return Some(self.undef(ty));
                }
                self.each(over, span, |me, item, _, _| {
                    let v = V { ty, parts: me.taken(acc, ty), temp: true };
                    let v = me.apply(&f, vec![v, item], 1, span);
                    let v = me.fit(v, ty, span);
                    let parts = me.keep(v);
                    me.write(acc, &parts);
                });
                let parts = self.taken(acc, ty);
                Some(V { ty, parts, temp: true })
            }
            ("list.any" | "list.all" | "list.count", [list, f]) => {
                let (over, f) = (self.over(list, &[f], true, span), self.given(f));
                let out = self.result_vars(ty);
                let first = if name == "list.count" { self.s.int(0) } else { self.s.op(Op::Bool(name == "list.all")) };
                self.write_all(&out, &[first]);
                self.each(over, span, |me, item, end, _| {
                    let (yes, no) = (me.s.block(&[]), me.s.block(&[]));
                    me.ask(&f, &item, yes, no, span);
                    // The block that decides, and the one that goes on
                    let (last, on) = if name == "list.all" { (no, yes) } else { (yes, no) };
                    me.s.enter(last);
                    if name == "list.count" {
                        let (n, one) = (me.s.read(out[0]), me.s.int(1));
                        let n = me.s.bin(Bin::Add, n, one);
                        me.s.write(out[0], n);
                        me.s.jump(on, &[]);
                    } else {
                        let answer = me.s.op(Op::Bool(name == "list.any"));
                        me.s.write(out[0], answer);
                        me.s.jump(end, &[]);
                    }
                    me.s.enter(on);
                });
                Some(V { ty, parts: self.read_all(&out), temp: false })
            }
            ("list.find" | "list.position", [list, f]) => {
                let (over, f) = (self.over(list, &[f], name == "list.find", span), self.given(f));
                if self.s.dead() {
                    return Some(self.undef(ty));
                }
                let (out, at) = (self.result_vars(ty), self.s.var(tanda_ir::Type::I64));
                let none = self.variant(ty, 0, &[], span);
                self.write_all(&out, &none.parts);
                let zero = self.s.int(0);
                self.s.write(at, zero);
                self.each(over, span, |me, item, end, _| {
                    let (yes, no) = (me.s.block(&[]), me.s.block(&[]));
                    me.ask(&f, &item, yes, no, span);
                    me.s.enter(yes);
                    let inside = me.payload_of(ty, 1, 0).map_or(ty, |f| f.ty);
                    let parts = if name == "list.find" {
                        let v = me.fit(item, inside, span);
                        me.keep(v)
                    } else {
                        vec![me.s.read(at)]
                    };
                    let v = me.variant(ty, 1, &[parts], span);
                    me.write_all(&out, &v.parts);
                    me.s.jump(end, &[]);
                    me.s.enter(no);
                    let (i, one) = (me.s.read(at), me.s.int(1));
                    let i = me.s.bin(Bin::Add, i, one);
                    me.s.write(at, i);
                });
                Some(V { ty, parts: self.read_all(&out), temp: true })
            }
            ("list.sort_by" | "list.min_by" | "list.max_by" | "list.group_by" | "list.partition", [list, f]) => {
                let how = match name {
                    "list.sort_by" => 0,
                    "list.min_by" => 1,
                    "list.max_by" => 2,
                    "list.group_by" => 3,
                    _ => 4,
                };
                let (over, f) = (self.over(list, &[f], false, span), self.given(f));
                let Over::Items(v, item) = &over else { return Some(self.undef(ty)) };
                if self.s.dead() {
                    return Some(self.undef(ty));
                }
                let (v, item) = (v.clone(), *item);
                let type_of = |me: &Self, ty: Ty| me.up.tables.types.get(ty).ty.clone();
                let keys = Type::List(Box::new(type_of(self, f.result)));
                let types = [Type::List(Box::new(type_of(self, item))), keys.clone()];
                let (keys, row) = (self.ty(&keys), self.up.tables.types.add_fields(&types));
                let new = self.new_list("list.map", &over, keys, span);
                let out = self.owner(keys, &[new]);
                self.each(over, span, |me, item, _, _| {
                    let key = me.apply(&f, vec![item], 1, span);
                    me.push_at(Loc::Part(out, 0, keys), &key.parts, span);
                });
                let id = ALL.iter().position(|b| b.name == name).unwrap_or(0) as u16;
                let (call, how) = (self.table_call(id, &[], row, None, ty), self.s.int(how));
                let (list, keys) = (self.one(&v), self.read(out)[0]);
                let (slot, to) = self.room(self.size(ty));
                self.call("combine", &[how, list, keys, call, to], span);
                let result = V { ty, parts: self.get(to, 0, ty), temp: true };
                self.give_back(slot);
                let mark = self.mark();
                self.hold(&result);
                self.pay(&v, span);
                self.forget(mark);
                Some(result)
            }
            ("option.map" | "option.and_then" | "result.map", [value, f]) => {
                let full = if name == "result.map" { 0 } else { 1 };
                let v = self.lend(value, &[f]);
                let place = self.mark();
                self.hold(&v);
                let f = self.given(f);
                if self.s.dead() {
                    return Some(self.undef(ty));
                }
                let there = self.is_variant(&v, full);
                if v.temp && self.heap(v.ty) {
                    // Each of the two ways takes it.
                    self.owned[place] = Own::Temp(v.ty, vec![]);
                }
                let parts = self.either(
                    there,
                    ty,
                    |me| {
                        let field = me.payload_of(v.ty, full, 0);
                        let item = me.unpack(&v, field);
                        let out = me.apply(&f, vec![item], 1, span);
                        if name == "option.and_then" {
                            let out = me.fit(out, ty, span);
                            return me.keep(out);
                        }
                        let inside = me.payload_of(ty, full, 0).map_or(ty, |f| f.ty);
                        let out = me.fit(out, inside, span);
                        let out = me.keep(out);
                        me.variant(ty, full, &[out], span).parts
                    },
                    |me| {
                        if name != "result.map" {
                            me.done(&v);
                            return me.variant(ty, 0, &[], span).parts;
                        }
                        let field = me.payload_of(v.ty, 1, 0);
                        let bad = me.unpack(&v, field);
                        let inside = me.payload_of(ty, 1, 0).map_or(ty, |f| f.ty);
                        let bad = me.fit(bad, inside, span);
                        let bad = me.keep(bad);
                        me.variant(ty, 1, &[bad], span).parts
                    },
                );
                Some(V { ty, parts, temp: true })
            }
            _ => None,
        }
    }

    /// Everything that is in a variable
    fn taken(&mut self, var: u32, ty: Ty) -> Vec<Val> {
        let count = self.parts_of(ty).len();
        self.take(var, 0, count)
    }

    /// An empty list for the results of a loop. When there will be one for each item of a list it gets its room at once: that list is not
    /// longer than the limit, so this one is not either.
    fn new_list(&mut self, name: &str, over: &Over, ty: Ty, span: Span) -> Val {
        let (Over::Items(v, _), "list.map") = (over, name) else { return self.empty(ty) };
        let (number, room) = (self.number(ty), self.length(v));
        self.call("list_new", &[number, room], span)
    }
}
