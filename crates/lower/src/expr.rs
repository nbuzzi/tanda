//! Expressions. `lend` gives a value to look at, without an owner of its own where that is possible; `own` gives one that belongs to the
//! code that asked for it; `run` is for what is only done. The order in which things happen, and the place of every error, are those of
//! `crates/vm`.
use crate::func::{Exit, Fun, Loop, V};
use crate::live::Live;
use crate::place::Loc;
use std::rc::Rc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Expr, ExprKind, Lambda, Part, Pat};
use tanda_core::types::Shape;
use tanda_core::{Span, Type, Value};
use tanda_ir::object::{BODY, LEN};
use tanda_ir::{Bin, Block, Checked, Cmp, Convert, FloatBin, FloatUn, Logic, Mem, Op, Val};
use tanda_rt::layout::{objects, Kind, Ty};

/// What a loop goes over
pub enum Over {
    Ints(Val, Val),
    /// The object, and the type of what lies in it side by side
    Items(V, Ty),
    Pairs(V, Ty),
    Chars(V),
}

/// `a + b + c` of texts or lists as its parts, in order.
pub fn chain<'e>(e: &'e Expr, parts: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary(BinOp::Add, a, b) if matches!(e.ty, Type::Str | Type::List(_)) => {
            chain(a, parts);
            chain(b, parts);
        }
        _ => parts.push(e),
    }
}

pub fn small(e: &Expr) -> Option<i64> {
    match e.kind {
        ExprKind::Const(Value::Int(k)) if e.ty == Type::Int => i32::try_from(k).ok().map(i64::from),
        _ => None,
    }
}

fn test_of(op: BinOp) -> Option<Cmp> {
    Some(match op {
        BinOp::Eq => Cmp::Eq,
        BinOp::Ne => Cmp::Ne,
        BinOp::Lt => Cmp::Lt,
        BinOp::Le => Cmp::Le,
        BinOp::Gt => Cmp::Gt,
        BinOp::Ge => Cmp::Ge,
        _ => return None,
    })
}

/// The type without the names of records, which say nothing about how a value lies
fn nameless(ty: &Type) -> Type {
    let all = |types: &[Type]| types.iter().map(nameless).collect();
    let inner = |ty: &Type| Box::new(nameless(ty));
    match ty {
        Type::List(item) => Type::List(inner(item)),
        Type::Map(k, v) => Type::Map(inner(k), inner(v)),
        Type::Option(item) => Type::Option(inner(item)),
        Type::Result(a, b) => Type::Result(inner(a), inner(b)),
        Type::Tuple(items) => Type::Tuple(all(items)),
        Type::Record(shape) => {
            let fields = shape.fields.iter().map(|(name, ty)| (name.clone(), nameless(ty))).collect();
            Type::Record(Shape { name: None, fields }.into())
        }
        Type::Fn(params, result) => Type::Fn(all(params), inner(result)),
        other => other.clone(),
    }
}

fn never_inside(ty: &Type) -> bool {
    match ty {
        Type::Never => true,
        Type::List(a) | Type::Option(a) => never_inside(a),
        Type::Map(a, b) | Type::Result(a, b) => never_inside(a) || never_inside(b),
        Type::Tuple(items) => items.iter().any(never_inside),
        Type::Record(shape) => shape.fields.iter().any(|(_, ty)| never_inside(ty)),
        _ => false,
    }
}

impl<'e> Fun<'_, 'e> {
    pub fn lend(&mut self, e: &'e Expr, later: &[&'e Expr]) -> V {
        let ty = self.ty(&e.ty);
        if self.s.dead() {
            return self.undef(ty);
        }
        let v = match &e.kind {
            ExprKind::Local(slot) => {
                let var = self.var(*slot);
                let of = self.vars[var as usize].ty;
                if self.heap(of) && self.disturbed(*slot, later) {
                    return self.own(e);
                }
                V { ty: of, parts: self.read(var), temp: false }
            }
            ExprKind::Field(a, i) => {
                let v = self.lend(a, later);
                let field = self.field_of(v.ty, *i as usize);
                self.unpack(&v, field)
            }
            ExprKind::Index(a, i) if matches!(a.ty, Type::List(_) | Type::Map(..)) => {
                let mark = self.mark();
                let all: Vec<&Expr> = [&**i].into_iter().chain(later.iter().copied()).collect();
                let from = self.lend(a, &all);
                self.hold(&from);
                let key = self.lend(i, &[]);
                self.hold(&key);
                let (base, at, item) = self.item(&from, &key, e.span);
                let v = V { ty: item, parts: self.get(base, at, item), temp: from.temp };
                if v.temp {
                    self.retain(item, &v.parts);
                }
                self.end(mark);
                v
            }
            ExprKind::Block { items, value: true } if items.len() == 1 => self.lend(&items[0], later),
            _ => self.compute(e, ty),
        };
        self.fit(v, ty, e.span)
    }

    pub fn own(&mut self, e: &'e Expr) -> V {
        let ty = self.ty(&e.ty);
        if self.s.dead() {
            return self.undef(ty);
        }
        let v = match self.movable(e) {
            Some((var, first, of)) => {
                let count = self.parts_of(of).len();
                V { ty: of, parts: self.take(var, first, count), temp: true }
            }
            None if Self::root(e).is_some() => match &e.kind {
                // Not `lend` for a variable: that one would come back here.
                ExprKind::Local(slot) => {
                    let var = self.var(*slot);
                    V { ty: self.vars[var as usize].ty, parts: self.read(var), temp: false }
                }
                _ => self.lend(e, &[]),
            },
            None => self.compute(e, ty),
        };
        let v = self.fit(v, ty, e.span);
        V { ty, parts: self.keep(v), temp: true }
    }

    /// The same, as a value of this type.
    pub fn own_as(&mut self, e: &'e Expr, ty: Ty) -> Vec<Val> {
        let v = self.own(e);
        let v = self.fit(v, ty, e.span);
        self.keep(v)
    }
    /// Runs it, and holds the value until `owned` is short again.
    fn held(&mut self, e: &'e Expr, ty: Ty) -> Vec<Val> {
        let parts = self.own_as(e, ty);
        self.hold(&V { ty, parts: parts.clone(), temp: true });
        parts
    }

    /// The parts of a variable that `e` reads for the last time: which one, the first part, and the type.
    fn movable(&self, e: &Expr) -> Option<(u32, usize, Ty)> {
        match &e.kind {
            ExprKind::Local(slot) => {
                let var = self.var(*slot);
                let known = &self.vars[var as usize];
                (known.owner && self.scope.live.last(e)).then_some((var, 0, known.ty))
            }
            ExprKind::Field(a, i) => {
                let (var, first, ty) = self.movable(a)?;
                let Kind::Fields(fields) = self.kind(ty) else { return None };
                let field = fields[*i as usize];
                Some((var, first + field.first as usize, field.ty))
            }
            ExprKind::Block { items, value: true } if items.len() == 1 => self.movable(&items[0]),
            _ => None,
        }
    }

    /// Runs it. Nobody asks for its value.
    pub fn run(&mut self, e: &'e Expr) {
        if self.s.dead() {
            return;
        }
        match &e.kind {
            ExprKind::Block { items, .. } => {
                let mark = self.mark();
                items.iter().for_each(|item| self.run(item));
                self.end(mark);
            }
            ExprKind::If(cond, yes, no) => {
                let (a, b, end) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
                self.cond(cond, a, b);
                self.s.enter(a);
                self.run(yes);
                self.s.jump(end, &[]);
                self.s.enter(b);
                no.iter().for_each(|no| self.run(no));
                self.s.jump(end, &[]);
                self.s.enter(end);
            }
            ExprKind::Match { value, arms } => self.matches(value, arms, None, e.span),
            ExprKind::Const(_) | ExprKind::Local(_) | ExprKind::FuncRef(_) => {}
            _ => {
                let v = self.lend(e, &[]);
                self.done(&v);
            }
        }
    }

    /// Everything that is not a path to something that is there already.
    fn compute(&mut self, e: &'e Expr, ty: Ty) -> V {
        let span = e.span;
        match &e.kind {
            ExprKind::Const(value) => return self.constant(value, ty, span),
            ExprKind::Local(_) => return self.own(e),
            ExprKind::Field(..) => return self.lend(e, &[]),
            ExprKind::FuncRef(i) => {
                let data = self.up.func_value(*i);
                return V { ty, parts: vec![self.s.data(data, 0)], temp: false };
            }
            ExprKind::Block { items, value } => {
                let mark = self.mark();
                let (last, first) = match items.split_last() {
                    Some((last, first)) if *value => (Some(last), first),
                    _ => (None, &items[..]),
                };
                first.iter().for_each(|item| self.run(item));
                let v = last.map(|last| self.own(last));
                self.end(mark);
                return v.unwrap_or_else(|| self.unit());
            }
            ExprKind::Let { pat, value } => self.bind_let(pat, value),
            ExprKind::Assign { place, op, value } => self.assign(place, *op, value, span),
            ExprKind::Unary(UnOp::Neg, a) => {
                let v = self.lend(a, &[]);
                let x = self.one(&v);
                let out = if a.ty == Type::Float {
                    self.s.op(Op::FloatUn(FloatUn::Neg, x))
                } else {
                    let zero = self.s.int(0);
                    self.whole(BinOp::Sub, zero, x, None, span)
                };
                return self.plain(&e.ty, out);
            }
            ExprKind::Unary(UnOp::Not, a) => {
                let v = self.lend(a, &[]);
                let x = self.one(&v);
                let out = self.not(x);
                return self.plain(&Type::Bool, out);
            }
            ExprKind::Binary(op, a, b) => return self.binary(e, *op, a, b, ty),
            ExprKind::IntToFloat(a) => {
                let out = match a.kind {
                    ExprKind::Const(Value::Int(i)) => self.s.op(Op::Float((i as f64).to_bits())),
                    _ => {
                        let v = self.lend(a, &[]);
                        let x = self.one(&v);
                        self.s.op(Op::Convert(Convert::IntToFloat, x))
                    }
                };
                return self.plain(&Type::Float, out);
            }
            ExprKind::RangeToList(a) => {
                let v = self.lend(a, &[]);
                if self.s.dead() {
                    return self.undef(ty);
                }
                let list = self.call("list_range", &[v.parts[0], v.parts[1]], span);
                let list = self.object(ty, list);
                return self.paid(list, span);
            }
            ExprKind::ToJson(a) => {
                let counts = !matches!(a.kind, ExprKind::Const(_));
                let from = self.ty(&a.ty);
                let parts = self.own_as(a, from);
                if self.s.dead() || a.ty == Type::Json {
                    return V { ty, parts, temp: true };
                }
                let json = self.to_json(from, &parts, span);
                if counts && !matches!(a.ty, Type::Int | Type::Bool | Type::Float | Type::Unit) {
                    return self.paid(json, span);
                }
                return json;
            }
            ExprKind::Call(func, args) => {
                let ((params, _), mark) = (self.up.types_of(*func), self.mark());
                let args: Vec<Vec<Val>> = args.iter().zip(&params).map(|(a, ty)| self.held(a, *ty)).collect();
                let v = self.call_func(*func, args.concat(), mark, span);
                self.forget(mark);
                return v;
            }
            ExprKind::CallValue(f, args) => {
                let (outer, later): (_, Vec<&Expr>) = (self.mark(), args.iter().collect());
                let of = self.lend(f, &later);
                self.hold(&of);
                let Type::Fn(params, result) = &f.ty else { return self.undef(ty) };
                let params: Vec<Ty> = params.iter().map(|ty| self.ty(ty)).collect();
                let (result, mark) = (self.ty(result), self.mark());
                let args: Vec<Vec<Val>> = args.iter().zip(&params).map(|(a, ty)| self.held(a, *ty)).collect();
                let v = self.call_value(&of, (&params, result), args.concat(), 1, mark, span);
                self.end(outer);
                return v;
            }
            ExprKind::Builtin { id, types, change, args } => return self.builtin(e, *id, types, change.as_ref(), args, ty),
            ExprKind::Lambda(lambda) => return self.closure(lambda, &e.ty, span),
            ExprKind::List(items) => {
                let Kind::List(item) = self.kind(ty) else { return self.undef(ty) };
                let known = items.iter().map(|e| if let ExprKind::Const(v) = &e.kind { Some(v.clone()) } else { None });
                if let (Some(known), false) = (known.collect::<Option<Vec<_>>>(), self.kind(item) == Kind::Json) {
                    return self.constant(&Value::list(known), ty, span);
                }
                let mark = self.mark();
                let items: Vec<Vec<Val>> = items.iter().map(|e| self.held(e, item)).collect();
                let list = self.list(ty, item, &items, span);
                self.forget(mark);
                return self.object(ty, list);
            }
            ExprKind::Map(pairs) => {
                let Kind::Map(entry) = self.kind(ty) else { return self.undef(ty) };
                let Kind::Fields(fields) = self.kind(entry) else { return self.undef(ty) };
                let (mark, number) = (self.mark(), self.number(ty));
                let map = self.call("map_new", &[number], span);
                let map = self.owner(ty, &[map]);
                for (k, v) in pairs {
                    let key = self.held(k, fields[0].ty);
                    let value = self.own_as(v, fields[1].ty);
                    self.forget(mark + 1);
                    self.insert(map, 0, ty, (fields[0].ty, &key), (fields[1].ty, &value), span);
                }
                let parts = self.take(map, 0, 1);
                self.forget(mark);
                return V { ty, parts, temp: true };
            }
            ExprKind::Tuple(items) | ExprKind::Record(items) => {
                let mark = self.mark();
                let mut parts = vec![];
                for (i, e) in items.iter().enumerate() {
                    let Some(field) = self.field_of(ty, i) else { continue };
                    parts.extend(self.held(e, field.ty));
                }
                self.forget(mark);
                return self.closed(ty, parts, span);
            }
            ExprKind::Update { base, fields } => {
                let mark = self.mark();
                let base = self.own_as(base, ty);
                let var = self.owner(ty, &base);
                let height = self.mark();
                let mut values = vec![];
                for (i, value) in fields {
                    let Some(field) = self.field_of(ty, *i as usize) else { continue };
                    values.push((*i, self.held(value, field.ty)));
                }
                self.replace_fields(var, values, height, span);
                let count = self.parts_of(ty).len();
                let parts = self.take(var, 0, count);
                self.forget(mark);
                return V { ty, parts, temp: true };
            }
            ExprKind::Variant(variant, args) => {
                let mark = self.mark();
                let mut parts = vec![];
                for (i, e) in args.iter().enumerate() {
                    let Some(field) = self.payload_of(ty, *variant, i) else { continue };
                    parts.push(self.held(e, field.ty));
                }
                self.forget(mark);
                return self.variant(ty, *variant, &parts, span);
            }
            ExprKind::Range { from, to, inclusive } => {
                let (a, b) = (self.lend(from, &[to]), self.lend(to, &[]));
                let (a, mut b) = (self.one(&a), self.one(&b));
                if *inclusive {
                    let one = self.s.int(1);
                    b = self.whole(BinOp::Add, b, one, None, span);
                }
                return V { ty, parts: vec![a, b], temp: false };
            }
            ExprKind::JsonField(a, name) => {
                let mark = self.mark();
                let from = self.lend(a, &[]);
                self.hold(&from);
                let (json, name) = (self.one(&from), self.text(name).parts[0]);
                let out = self.call("json_field", &[json, name], span);
                self.end(mark);
                return self.object(ty, out);
            }
            ExprKind::Index(a, i) => {
                let mark = self.mark();
                let from = self.lend(a, &[i]);
                self.hold(&from);
                let key = self.lend(i, &[]);
                self.hold(&key);
                let (json, number) = (self.one(&from), self.number(key.ty));
                let (slot, at) = self.spill(key.ty, &key.parts);
                let out = self.call("json_index", &[json, at, number], span);
                self.give_back(slot);
                self.end(mark);
                return self.object(ty, out);
            }
            ExprKind::Slice(a, i) => {
                let mark = self.mark();
                let from = self.lend(a, &[i]);
                self.hold(&from);
                let range = self.lend(i, &[]);
                if self.s.dead() {
                    return self.undef(ty);
                }
                let (object, number) = (self.one(&from), self.number(from.ty));
                let out = self.call("slice", &[object, number, range.parts[0], range.parts[1]], span);
                self.end(mark);
                let out = self.object(ty, out);
                return self.paid(out, span);
            }
            ExprKind::Propagate { value, leaves } => return self.propagate(value, *leaves, span),
            ExprKind::If(cond, yes, Some(no)) => {
                let (a, b, end) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
                let out = self.result_vars(ty);
                self.cond(cond, a, b);
                for (block, e) in [(a, yes), (b, no)] {
                    self.s.enter(block);
                    let parts = self.own_as(e, ty);
                    self.write_all(&out, &parts);
                    self.s.jump(end, &[]);
                }
                self.s.enter(end);
                return V { ty, parts: self.read_all(&out), temp: true };
            }
            ExprKind::If(_, _, None) => self.run(e),
            ExprKind::Match { value, arms } => {
                let out = self.result_vars(ty);
                self.matches(value, arms, Some((ty, &out)), span);
                return V { ty, parts: self.read_all(&out), temp: true };
            }
            ExprKind::While(cond, body) => {
                let (top, inside, out) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
                self.s.jump(top, &[]);
                self.s.go(top);
                self.cond(cond, inside, out);
                self.s.enter(inside);
                self.scope.loops.push(Loop { again: top, out, height: self.owned.len(), turn: Some(span) });
                self.run(body);
                self.scope.loops.pop();
                if !self.s.dead() {
                    self.steps(1, span);
                    self.s.jump(top, &[]);
                }
                self.s.seal(top);
                self.s.enter(out);
            }
            ExprKind::For { pat, iter, body } => {
                let mark = self.mark();
                let over = self.over(iter, &[body], true, span);
                self.each(over, span, |me, item, out, again| me.turn(pat, item, body, out, again));
                self.end(mark);
            }
            ExprKind::Break | ExprKind::Continue => {
                let Some(around) = self.scope.loops.last() else { return self.undef(ty) };
                let (again, out, height, turn) = (around.again, around.out, around.height, around.turn);
                self.clear(height);
                if let (ExprKind::Continue, Some(span)) = (&e.kind, turn) {
                    // Everything inside of the loop is released already.
                    let inside = self.owned.split_off(height);
                    self.steps(1, span);
                    self.owned.extend(inside);
                }
                self.s.jump(if matches!(e.kind, ExprKind::Break) { out } else { again }, &[]);
                let next = self.s.block(&[]);
                self.s.enter(next);
                return self.undef(ty);
            }
            ExprKind::Return(value) => {
                let result = self.scope.result;
                let parts = match value {
                    Some(value) => self.own_as(value, result),
                    None => self.undef(result).parts,
                };
                if !self.s.dead() {
                    self.leave(parts);
                }
                return self.undef(ty);
            }
            ExprKind::Try(body) => return self.attempt(body, ty, span),
            ExprKind::Assert { cond, msg, text } => self.check(cond, msg.as_deref(), "R005", text.to_string()),
            ExprKind::Interp(parts) => return self.interp(parts, ty, span),
        }
        self.unit()
    }

    /// Counts the weight of a new value. When that fails the value is released.
    pub fn paid(&mut self, v: V, span: Span) -> V {
        let mark = self.mark();
        self.hold(&v);
        self.pay(&v, span);
        self.forget(mark);
        v
    }

    /// The same value with the layout of another type that the checker takes for the same: where one has a part that never has a value, or
    /// a record without its name.
    pub fn fit(&mut self, v: V, ty: Ty, span: Span) -> V {
        if v.ty == ty {
            return v;
        }
        if self.s.dead() {
            return self.undef(ty);
        }
        let types = &self.up.tables.types;
        let (from, to) = (types.get(v.ty).clone(), types.get(ty).clone());
        let same = nameless(&from.ty) == nameless(&to.ty);
        if same && matches!(from.kind, Kind::Boxed(_)) == matches!(to.kind, Kind::Boxed(_)) {
            return V { ty, ..v };
        }
        if from.kind == Kind::Nothing {
            return self.undef(ty);
        }
        let v = V { ty: v.ty, parts: self.keep(v), temp: true };
        match (from.kind, to.kind) {
            (Kind::Boxed(inner), _) => {
                let (_, parts) = self.open(&v);
                self.retain(inner, &parts);
                self.done(&v);
                self.fit(V { ty: inner, parts, temp: true }, ty, span)
            }
            (_, Kind::Boxed(inner)) => {
                let v = self.fit(v, inner, span);
                let parts = self.keep(v);
                self.closed(ty, parts, span)
            }
            (Kind::Fields(a), Kind::Fields(b)) if a.len() == b.len() => {
                let mut parts = vec![];
                for (a, b) in a.into_iter().zip(b) {
                    let piece = V { ty: a.ty, parts: v.parts[self.range(a)].to_vec(), temp: true };
                    let piece = self.fit(piece, b.ty, span);
                    parts.extend(self.keep(piece));
                }
                V { ty, parts, temp: true }
            }
            (Kind::Option { .. }, Kind::Option { .. }) => {
                let some = self.is_variant(&v, 1);
                let again = |me: &mut Self, variant| me.refit(&v, ty, variant, span);
                let parts = self.either(some, ty, |me| again(me, 1), |me| again(me, 0));
                V { ty, parts, temp: true }
            }
            (Kind::Variants(all), Kind::Variants(_)) => {
                let (out, end) = (self.result_vars(ty), self.s.block(&[]));
                for variant in 0..all.len() as u32 {
                    let (yes, no) = (self.s.block(&[]), self.s.block(&[]));
                    let is = self.is_variant(&v, variant);
                    self.s.branch(is, yes, no);
                    self.s.enter(yes);
                    let parts = self.refit(&v, ty, variant, span);
                    self.write_all(&out, &parts);
                    self.s.jump(end, &[]);
                    self.s.enter(no);
                }
                self.s.stop(tanda_ir::End::Unreachable);
                self.s.enter(end);
                V { ty, parts: self.read_all(&out), temp: true }
            }
            (Kind::List(_), Kind::List(_)) if never_inside(&from.ty) => {
                self.done(&v);
                V { ty, parts: vec![self.empty(ty)], temp: false }
            }
            (Kind::Map(_), Kind::Map(_)) if never_inside(&from.ty) => {
                self.done(&v);
                let number = self.number(ty);
                let map = self.call("map_new", &[number], span);
                self.object(ty, map)
            }
            (Kind::Func, Kind::Func) if self.same_code(&from.ty, &to.ty) => V { ty, ..v },
            _ => {
                self.up.refuse(&format!("a value of type {} where {} is needed", from.ty, to.ty), span);
                self.undef(ty)
            }
        }
    }

    fn refit(&mut self, v: &V, ty: Ty, variant: u32, span: Span) -> Vec<Val> {
        let mut args = vec![];
        while let (Some(from), Some(to)) = (self.payload_of(v.ty, variant, args.len()), self.payload_of(ty, variant, args.len())) {
            if variant == 0 && matches!(self.kind(ty), Kind::Option { .. }) {
                break;
            }
            let piece = V { ty: from.ty, parts: v.parts[self.range(from)].to_vec(), temp: true };
            let piece = self.fit(piece, to.ty, span);
            args.push(self.keep(piece));
        }
        self.variant(ty, variant, &args, span).parts
    }

    /// Whether functions of both types get and give the same registers.
    fn same_code(&mut self, a: &Type, b: &Type) -> bool {
        let (Type::Fn(a, x), Type::Fn(b, y)) = (a, b) else { return false };
        let mut regs = |types: &[Type], result: &Type| {
            let types: Vec<Ty> = types.iter().map(|ty| self.ty(ty)).collect();
            let result = self.ty(result);
            self.up.sig(&types, result)
        };
        regs(a, x) == regs(b, y)
    }

    // Numbers and comparisons

    pub fn not(&mut self, x: Val) -> Val {
        let yes = self.s.op(Op::Bool(true));
        self.s.op(Op::Logic(Logic::Xor, x, yes))
    }
    pub fn both(&mut self, a: Val, b: Val) -> Val {
        self.s.op(Op::Logic(Logic::And, a, b))
    }

    /// Whole numbers, with R001 when the result does not fit. `words` is what the message says, when that is something else.
    pub fn whole(&mut self, op: BinOp, a: Val, b: Val, words: Option<(BinOp, Val, Val)>, span: Span) -> Val {
        if self.s.dead() {
            return a;
        }
        if let (BinOp::Div | BinOp::Rem, Some(crate::ssa::Known::Int(k))) = (op, self.s.known(b)) {
            if k != 0 && k != -1 {
                return self.s.bin(if op == BinOp::Div { Bin::Div } else { Bin::Rem }, a, b);
            }
        }
        let (checked, number) = match op {
            BinOp::Add => (Checked::Add, 0),
            BinOp::Sub => (Checked::Sub, 1),
            BinOp::Mul => (Checked::Mul, 2),
            BinOp::Div => (Checked::Div, 3),
            _ => (Checked::Rem, 4),
        };
        let out = self.s.op(Op::Checked(checked, a, b));
        self.seldom(out + 1, |me| {
            let (op, a, b) = words.unwrap_or((op, a, b));
            let number = match op {
                BinOp::Add => 0,
                BinOp::Sub => 1,
                _ => number,
            };
            let number = me.s.int(number);
            me.raise("fail_int", &[number, a, b], span);
        });
        out
    }

    /// `a op b` of numbers. `b` runs first, and then `a` is asked for. A small constant is told as `crates/vm` does it: `x - 3` and
    /// `x + -3` are the same there.
    pub fn arithmetic(&mut self, op: BinOp, ty: &Type, a: impl FnOnce(&mut Self) -> Val, b: &'e Expr, span: Span) -> Val {
        let right = self.lend(b, &[]);
        let (right, a) = (self.one(&right), a(self));
        if *ty != Type::Int {
            return self.floats(op, a, right);
        }
        if let (BinOp::Add | BinOp::Sub, Some(k)) = (op, small(b)) {
            let k = if op == BinOp::Sub { -k } else { k };
            if i32::try_from(k).is_ok() {
                let (sign, size) = (if k < 0 { BinOp::Sub } else { BinOp::Add }, self.s.int(k.abs()));
                return self.whole(op, a, right, Some((sign, a, size)), span);
            }
        }
        self.whole(op, a, right, None, span)
    }

    pub fn floats(&mut self, op: BinOp, a: Val, b: Val) -> Val {
        let op = match op {
            BinOp::Add => FloatBin::Add,
            BinOp::Sub => FloatBin::Sub,
            BinOp::Mul => FloatBin::Mul,
            BinOp::Div => FloatBin::Div,
            _ => {
                let bits = [a, b].map(|x| self.s.op(Op::Convert(Convert::FloatBits, x)));
                let out = self.rt("float_rem", &bits).0;
                return self.s.op(Op::Convert(Convert::BitsFloat, out));
            }
        };
        self.s.op(Op::FloatBin(op, a, b))
    }

    fn binary(&mut self, e: &'e Expr, op: BinOp, a: &'e Expr, b: &'e Expr, ty: Ty) -> V {
        let of = if a.ty == Type::Never { &b.ty } else { &a.ty };
        match (op, of) {
            (BinOp::And | BinOp::Or, _) => {
                let (yes, no, end) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
                let out = self.result_vars(ty);
                self.cond(e, yes, no);
                for (block, value) in [(yes, true), (no, false)] {
                    self.s.enter(block);
                    let value = self.s.op(Op::Bool(value));
                    self.write_all(&out, &[value]);
                    self.s.jump(end, &[]);
                }
                self.s.enter(end);
                V { ty, parts: self.read_all(&out), temp: false }
            }
            (BinOp::Add, Type::Str | Type::List(_)) => {
                let mut parts = vec![];
                chain(e, &mut parts);
                self.join(&parts, ty, e.span)
            }
            (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem, _) => {
                let out = if small(a).is_some() && matches!(op, BinOp::Add | BinOp::Mul) {
                    let v = self.lend(b, &[]);
                    let x = self.one(&v);
                    self.arithmetic(op, of, |_| x, a, e.span)
                } else {
                    let v = self.lend(a, &[b]);
                    let x = self.one(&v);
                    self.arithmetic(op, of, |_| x, b, e.span)
                };
                V { ty, parts: vec![out], temp: false }
            }
            _ => {
                let out = self.compared(op, a, b, e.span);
                V { ty, parts: vec![out], temp: false }
            }
        }
    }

    fn compared(&mut self, op: BinOp, a: &'e Expr, b: &'e Expr, span: Span) -> Val {
        let mark = self.mark();
        let x = self.lend(a, &[b]);
        self.hold(&x);
        let y = self.lend(b, &[]);
        self.hold(&y);
        let (out, ..) = self.compare(test_of(op).unwrap_or(Cmp::Eq), x, y, span);
        self.end(mark);
        out
    }

    /// Compares two values, and counts the weight of the lighter one. Also gives them as values of one type.
    fn compare(&mut self, test: Cmp, a: V, b: V, span: Span) -> (Val, V, V) {
        if self.s.dead() {
            return (self.s.op(Op::Bool(false)), a, b);
        }
        let ty = if never_inside(&self.up.tables.types.get(a.ty).ty) { b.ty } else { a.ty };
        let mark = self.mark();
        // A value that is owned is held already.
        let (a, b) = (V { temp: false, ..a }, V { temp: false, ..b });
        let a = self.fit(a, ty, span);
        self.hold(&a);
        let b = self.fit(b, ty, span);
        self.hold(&b);
        let out = match test {
            Cmp::Eq | Cmp::Ne => {
                let same = self.same(&a, &b);
                if test == Cmp::Ne { self.not(same) } else { same }
            }
            _ => self.order(test, &a, &b),
        };
        if let (Some(x), true) = (self.weight(&a), a.ty == b.ty) {
            if let Some(y) = self.weight(&b) {
                let less = self.s.compare(Cmp::Lt, x, y);
                let least = self.s.op(Op::Select(tanda_ir::Type::I64, less, x, y));
                self.step(least, span);
            }
        }
        self.end(mark);
        (out, a, b)
    }

    /// `a == b`, for free
    pub fn same(&mut self, a: &V, b: &V) -> Val {
        let parts = self.parts_of(a.ty);
        if let Kind::Str = self.kind(a.ty) {
            return self.same_text(a.parts[0], b.parts[0]);
        }
        if let Kind::Option { null: Some(at), .. } = self.kind(a.ty) {
            // Most of the time one of them is a None that is written there.
            for (x, y) in [(a, b), (b, a)] {
                if self.s.known(y.parts[at as usize]) == Some(crate::ssa::Known::Null) {
                    return self.is_variant(x, 0);
                }
            }
        }
        if parts.iter().any(|p| p.object.is_some()) {
            let ((sa, x), (sb, y)) = (self.spill(a.ty, &a.parts), self.spill(b.ty, &b.parts));
            let number = self.number(a.ty);
            let out = self.rt("equal", &[x, y, number]).0;
            self.give_back(sa);
            self.give_back(sb);
            return out;
        }
        let mut all = None;
        for (i, part) in parts.iter().enumerate() {
            let (x, y) = (a.parts[i], b.parts[i]);
            let one = if part.mem == Mem::F64 { self.s.op(Op::FloatCompare(Cmp::Eq, x, y)) } else { self.s.compare(Cmp::Eq, x, y) };
            all = Some(all.map_or(one, |all| self.both(all, one)));
        }
        all.unwrap_or_else(|| self.s.op(Op::Bool(true)))
    }

    /// The same object, or as long and with the same bytes
    fn same_text(&mut self, a: Val, b: Val) -> Val {
        let out = self.s.var(tanda_ir::Type::Bool);
        let (far, near, slow, end) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
        let same = self.s.compare(Cmp::Eq, a, b);
        self.s.write(out, same);
        self.s.branch(same, near, far);
        self.s.enter(near);
        self.s.jump(end, &[]);
        self.s.enter(far);
        let lengths = [a, b].map(|x| self.s.load(Mem::I64, x, LEN));
        let equal = self.s.compare(Cmp::Eq, lengths[0], lengths[1]);
        self.s.write(out, equal);
        let other = self.s.block(&[]);
        self.s.branch(equal, slow, other);
        self.s.enter(other);
        self.s.jump(end, &[]);
        self.s.enter(slow);
        let bytes = self.rt("str_equal", &[a, b]).0;
        self.s.write(out, bytes);
        self.s.jump(end, &[]);
        self.s.enter(end);
        self.s.read(out)
    }

    fn order(&mut self, test: Cmp, a: &V, b: &V) -> Val {
        let (x, y) = (self.one(a), self.one(b));
        let order = match self.kind(a.ty) {
            Kind::Int => return self.s.compare(test, x, y),
            Kind::Float => return self.s.op(Op::FloatCompare(test, x, y)),
            Kind::Bool => {
                let bits = [x, y].map(|x| self.s.op(Op::Convert(Convert::BoolToInt, x)));
                return self.s.compare(test, bits[0], bits[1]);
            }
            Kind::Str => self.rt("str_compare", &[x, y]).0,
            _ => {
                let ((sa, x), (sb, y)) = (self.spill(a.ty, &a.parts), self.spill(b.ty, &b.parts));
                let number = self.number(a.ty);
                let out = self.rt("compare", &[x, y, number]).0;
                self.give_back(sa);
                self.give_back(sb);
                out
            }
        };
        // -1, 0 or 1, and 2 when there is no order
        let (one, two) = (self.s.int(1), self.s.int(2));
        match test {
            Cmp::Lt => {
                let zero = self.s.int(0);
                self.s.compare(Cmp::Lt, order, zero)
            }
            Cmp::Le => self.s.compare(Cmp::Lt, order, one),
            Cmp::Gt => self.s.compare(Cmp::Eq, order, one),
            _ => self.s.compare(Cmp::Below, order, two),
        }
    }

    /// Goes to one of the two blocks. Whoever calls this goes on in them.
    pub fn cond(&mut self, e: &'e Expr, yes: Block, no: Block) {
        if self.s.dead() {
            return;
        }
        let test = match &e.kind {
            ExprKind::Const(Value::Bool(b)) => return self.s.jump(if *b { yes } else { no }, &[]),
            ExprKind::Unary(UnOp::Not, a) => return self.cond(a, no, yes),
            ExprKind::Block { items, value: true } if items.len() == 1 => return self.cond(&items[0], yes, no),
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let next = self.s.block(&[]);
                if *op == BinOp::And {
                    self.cond(a, next, no);
                } else {
                    self.cond(a, yes, next);
                }
                self.s.enter(next);
                return self.cond(b, yes, no);
            }
            ExprKind::Binary(op, a, b) if test_of(*op).is_some() => self.compared(*op, a, b, e.span),
            _ => {
                let v = self.lend(e, &[]);
                self.one(&v)
            }
        };
        self.s.branch(test, yes, no);
    }

    /// Stops with this error when the condition does not hold. A comparison also tells both sides.
    pub fn check(&mut self, e: &'e Expr, msg: Option<&'e Expr>, code: &'static str, text: String) {
        if self.s.dead() {
            return;
        }
        match &e.kind {
            ExprKind::Binary(op, a, b) if test_of(*op).is_some() => {
                let mark = self.mark();
                let x = self.lend(a, &[b]);
                self.hold(&x);
                let y = self.lend(b, &[]);
                self.hold(&y);
                let (good, x, y) = self.compare(test_of(*op).unwrap_or(Cmp::Eq), x, y, e.span);
                let bad = self.not(good);
                self.seldom(bad, |me| me.failed(e.span, msg, code, text, Some((x, y))));
                self.end(mark);
            }
            _ => {
                let (good, bad) = (self.s.block(&[]), self.s.cold());
                self.cond(e, good, bad);
                self.s.enter(bad);
                self.failed(e.span, msg, code, text, None);
                self.s.enter(good);
            }
        }
    }

    fn failed(&mut self, span: Span, msg: Option<&'e Expr>, code: &'static str, text: String, sides: Option<(V, V)>) {
        if self.s.dead() {
            return;
        }
        let mark = self.mark();
        let words = match msg {
            Some(msg) => {
                let v = self.lend(msg, &[]);
                self.hold(&v);
                let v = self.words(v, None, msg.span);
                self.hold(&v);
                self.one(&v)
            }
            None => self.s.op(Op::Null),
        };
        let check = self.table_check(code, text, sides.as_ref().map(|(a, _)| a.ty));
        let (left, right) = match sides {
            Some((a, b)) => (self.spill(a.ty, &a.parts).1, self.spill(b.ty, &b.parts).1),
            None => (self.s.op(Op::Null), self.s.op(Op::Null)),
        };
        self.raise("fail_check", &[check, left, right, words], span);
        self.forget(mark);
    }

    // Text

    /// A value as text: the value itself when it is one.
    fn words(&mut self, v: V, format: Option<&str>, span: Span) -> V {
        let text = self.ty(&Type::Str);
        let out = match (self.kind(v.ty), format) {
            (Kind::Str, None) => return V { temp: false, ..v },
            (Kind::Int, None) => {
                let x = self.one(&v);
                self.call("str_int", &[x], span)
            }
            (_, format) => {
                let ((slot, at), number) = (self.spill(v.ty, &v.parts), self.number(v.ty));
                let out = match format {
                    None => self.call("str_of", &[at, number], span),
                    Some(format) => {
                        let format = self.text(format).parts[0];
                        self.call("str_format", &[at, number, format], span)
                    }
                };
                self.give_back(slot);
                out
            }
        };
        self.object(text, out)
    }

    fn joined(&mut self, texts: &[Val], ty: Ty, span: Span) -> V {
        let (slot, at) = self.room(8 * texts.len() as u32);
        for (i, text) in texts.iter().enumerate() {
            self.s.store(Mem::Ptr, at, 8 * i as i32, *text);
        }
        let count = self.s.int(texts.len() as i64);
        let out = self.call("str_join", &[at, count], span);
        self.give_back(slot);
        self.object(ty, out)
    }

    fn interp(&mut self, parts: &'e [Part], ty: Ty, span: Span) -> V {
        let mark = self.mark();
        let exprs: Vec<&Expr> = parts.iter().filter_map(|p| if let Part::Value(e, _) = p { Some(e) } else { None }).collect();
        let mut values = vec![];
        for (i, e) in exprs.iter().enumerate() {
            let v = self.lend(e, &exprs[i + 1..]);
            self.hold(&v);
            values.push(v);
        }
        if self.s.dead() {
            self.forget(mark);
            return self.undef(ty);
        }
        let (mut texts, mut values) = (vec![], values.into_iter());
        for part in parts {
            let text = match part {
                Part::Text(text) if text.is_empty() => continue,
                Part::Text(text) => self.text(text),
                Part::Value(_, format) => {
                    let Some(v) = values.next() else { continue };
                    self.words(v, format.as_deref(), span)
                }
            };
            self.hold(&text);
            texts.push(text.parts[0]);
        }
        let out = self.joined(&texts, ty, span);
        self.end(mark);
        self.paid(out, span)
    }

    /// `a + b + c` of texts or lists: one operation, that counts the weight of all but the first.
    fn join(&mut self, parts: &[&'e Expr], ty: Ty, span: Span) -> V {
        let mark = self.mark();
        // The first one goes on when nobody else needs it.
        let grows = parts.len() == 2 || matches!(self.kind(ty), Kind::List(_)) || self.movable(parts[0]).is_some();
        if grows {
            let first = self.own_as(parts[0], ty);
            let var = self.owner(ty, &first);
            let place = Loc::Part(var, 0, ty);
            self.grow(None, &parts[1..], ty, span, |_| (place, span), false);
            let parts = self.take(var, 0, 1);
            self.forget(mark);
            return V { ty, parts, temp: true };
        }
        let mut values = vec![];
        for (i, e) in parts.iter().enumerate() {
            let v = self.lend(e, &parts[i + 1..]);
            self.hold(&v);
            values.push(v);
        }
        if self.s.dead() {
            self.forget(mark);
            return self.undef(ty);
        }
        let texts: Vec<Val> = values.iter().map(|v| v.parts[0]).collect();
        let out = self.joined(&texts, ty, span);
        self.hold(&out);
        values[1..].iter().for_each(|v| self.pay(v, span));
        self.owned.pop();
        self.end(mark);
        out
    }

    // Leaving, and coming back

    fn propagate(&mut self, value: &'e Expr, leaves: bool, span: Span) -> V {
        let v = self.lend(value, &[]);
        if self.s.dead() {
            return self.unit();
        }
        let option = matches!(value.ty, Type::Option(_));
        let (empty, full) = if option { (0, 1) } else { (1, 0) };
        let is = self.is_variant(&v, empty);
        let (out, good) = (if leaves { self.s.block(&[]) } else { self.s.cold() }, self.s.block(&[]));
        self.s.branch(is, out, good);
        self.s.enter(out);
        if leaves {
            let result = self.scope.result;
            let mut args = vec![];
            if !option {
                let field = self.payload_of(v.ty, 1, 0);
                let bad = self.unpack(&v, field);
                if let Some(field) = self.payload_of(result, 1, 0) {
                    let bad = self.fit(bad, field.ty, span);
                    args.push(self.keep(bad));
                }
            }
            let v = self.variant(result, empty, &args, span);
            self.leave(v.parts);
        } else {
            let mark = self.mark();
            self.hold(&v);
            if option {
                self.raise("fail_none", &[], span);
            } else {
                let field = self.payload_of(v.ty, 1, 0);
                let bad = self.part(&v, field);
                let (at, number) = (self.spill(bad.ty, &bad.parts).1, self.number(bad.ty));
                self.raise("fail_err", &[at, number], span);
            }
            self.forget(mark);
        }
        self.s.enter(good);
        let field = self.payload_of(v.ty, full, 0);
        let inside = self.unpack(&v, field);
        V { ty: inside.ty, parts: self.keep(inside), temp: true }
    }

    fn attempt(&mut self, body: &'e Expr, ty: Ty, span: Span) -> V {
        let save = self.rt("try_begin", &[]).0;
        let (caught, end, out) = (self.catch(), self.s.block(&[]), self.result_vars(ty));
        let inside = self.payload_of(ty, 0, 0).map(|f| f.ty);
        let parts = match inside {
            Some(inside) => self.own_as(body, inside),
            None => self.own(body).parts,
        };
        self.end_catch();
        let v = self.variant(ty, 0, &[parts], span);
        self.write_all(&out, &v.parts);
        self.s.jump(end, &[]);
        self.s.enter(caught);
        let (text, failed) = self.rt("try_caught", &[save]);
        self.leave_if(failed, None);
        let v = self.variant(ty, 1, &[vec![text]], span);
        self.write_all(&out, &v.parts);
        self.s.jump(end, &[]);
        self.s.enter(end);
        V { ty, parts: self.read_all(&out), temp: true }
    }

    // Loops

    /// Runs what a loop goes over, and holds it. A range is not made into a list when `lazy` is set.
    pub fn over(&mut self, list: &'e Expr, later: &[&'e Expr], lazy: bool, span: Span) -> Over {
        let list = if let ExprKind::RangeToList(range) = &list.kind { range } else { list };
        match (&list.ty, &list.kind) {
            (Type::Range, ExprKind::Range { from, to, inclusive }) if lazy => {
                let (a, b) = (self.lend(from, &[to]), self.lend(to, &[]));
                let (a, mut b) = (self.one(&a), self.one(&b));
                if *inclusive {
                    let one = self.s.int(1);
                    b = self.whole(BinOp::Add, b, one, None, span);
                }
                Over::Ints(a, b)
            }
            (Type::Range, _) => {
                let v = self.lend(list, &[]);
                let ends = if self.s.dead() { [self.s.int(0); 2] } else { [v.parts[0], v.parts[1]] };
                if lazy {
                    return Over::Ints(ends[0], ends[1]);
                }
                let made = self.call("list_range", &ends, list.span);
                let ty = self.ty(&Type::List(Box::new(Type::Int)));
                let v = self.object(ty, made);
                self.hold(&v);
                Over::Items(v, self.up.tables.types.add(&Type::Int))
            }
            _ => {
                let mut v = self.lend(list, later);
                self.hold(&v);
                if list.ty == Type::Json {
                    let json = self.one(&v);
                    let ty = self.ty(&Type::List(Box::new(Type::Json)));
                    let number = self.number(ty);
                    let items = self.call("json_items", &[json, number], span);
                    v = self.object(ty, items);
                    self.hold(&v);
                }
                match self.kind(v.ty) {
                    Kind::Str => Over::Chars(v),
                    Kind::Map(entry) => Over::Pairs(v, entry),
                    Kind::List(item) => Over::Items(v, item),
                    _ => {
                        let zero = self.s.int(0);
                        Over::Ints(zero, zero)
                    }
                }
            }
        }
    }

    /// Runs something for each item. It gets the item, the block behind the loop and the one that goes on with the next item.
    pub fn each(&mut self, over: Over, span: Span, run: impl FnOnce(&mut Self, V, Block, Block)) {
        self.each_with(over, Some(1), span, run);
    }
    /// The same with so many steps for each turn, or none.
    pub fn each_with(&mut self, over: Over, steps: Option<i64>, span: Span, run: impl FnOnce(&mut Self, V, Block, Block)) {
        if self.s.dead() {
            return;
        }
        let (top, inside, again, out) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
        let at = self.s.var(tanda_ir::Type::I64);
        let zero = self.s.int(0);
        let (first, end, base) = match &over {
            Over::Ints(from, to) => (*from, *to, None),
            Over::Items(v, _) => (zero, self.s.load(Mem::I64, v.parts[0], LEN), None),
            Over::Pairs(v, _) => {
                let entries = self.s.load(Mem::Ptr, v.parts[0], objects::ENTRIES);
                (zero, self.s.load(Mem::I64, v.parts[0], LEN), Some(entries))
            }
            Over::Chars(v) => (zero, self.s.load(Mem::I64, v.parts[0], LEN), None),
        };
        self.s.write(at, first);
        self.s.jump(top, &[]);
        self.s.go(top);
        let i = self.s.read(at);
        let more = self.s.compare(Cmp::Lt, i, end);
        self.s.branch(more, inside, out);
        self.s.enter(inside);
        if let Some(steps) = steps {
            self.steps(steps, span);
        }
        let mut next = None;
        let item = match &over {
            Over::Ints(..) => self.plain(&Type::Int, i),
            Over::Items(v, item) => {
                let from = self.address(v.parts[0], i, *item);
                V { ty: *item, parts: self.get(from, BODY, *item), temp: false }
            }
            Over::Pairs(_, entry) => {
                let from = self.address(base.unwrap_or(zero), i, *entry);
                V { ty: *entry, parts: self.get(from, 0, *entry), temp: false }
            }
            Over::Chars(v) => {
                let c = self.call("str_char", &[v.parts[0], i], span);
                let length = self.s.load(Mem::I64, c, LEN);
                next = Some(self.s.bin(Bin::Add, i, length));
                self.object(v.ty, c)
            }
        };
        let next = next.unwrap_or_else(|| {
            let one = self.s.int(1);
            self.s.bin(Bin::Add, i, one)
        });
        self.s.write(at, next);
        run(self, item, out, again);
        self.s.jump(again, &[]);
        self.s.enter(again);
        self.s.jump(top, &[]);
        self.s.seal(top);
        self.s.enter(out);
    }

    /// `base + i * size`
    pub fn address(&mut self, base: Val, i: Val, item: Ty) -> Val {
        let scale = self.size(item) as i32;
        self.s.op(Op::Address { base, index: Some(i), scale, at: 0 })
    }

    fn turn(&mut self, pat: &'e Pat, item: V, body: &'e Expr, out: Block, again: Block) {
        let mark = self.mark();
        self.bind_item(pat, item, body.span);
        self.scope.loops.push(Loop { again, out, height: mark, turn: None });
        self.run(body);
        self.scope.loops.pop();
        self.end(mark);
    }

    // Lambdas that become part of a loop

    /// Runs the body of a lambda here, with these arguments, and gives its value.
    pub fn inline(&mut self, lambda: &'e Lambda, args: Vec<V>, result: Ty) -> Vec<Val> {
        let live = Live::of_lambda(lambda);
        let mark = self.mark();
        let mut vars = vec![];
        for (slot, v) in args.into_iter().enumerate() {
            let owner = v.temp || live.changed[slot];
            vars.push(if owner {
                let (ty, parts) = (v.ty, self.keep(v));
                self.owner(ty, &parts)
            } else {
                self.new_var(v.ty, &v.parts, false)
            });
        }
        vars.extend(lambda.captures.iter().map(|slot| self.var(*slot)));
        vars.resize(lambda.slots as usize, crate::func::NO_VAR);
        let (block, out) = (self.s.block(&[]), self.result_vars(result));
        let exit = Exit::Jump { block, result: out.clone(), height: mark };
        let scope = crate::func::Scope { vars, live: Rc::new(live), exit, result, loops: vec![] };
        let outer = std::mem::replace(&mut self.scope, scope);
        let parts = self.own_as(&lambda.body, result);
        self.write_all(&out, &parts);
        self.end(mark);
        self.s.jump(block, &[]);
        self.s.enter(block);
        self.scope = outer;
        self.read_all(&out)
    }
}
