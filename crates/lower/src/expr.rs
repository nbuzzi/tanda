//! Expressions, conditions, calls, errors and `try`.
use crate::own::Held;
use crate::{Around, Job, Lower};
use std::mem::replace;
use std::sync::Arc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Expr, ExprKind, Part, Pat};
use tanda_core::{Type, Value};
use tanda_ir::{abi, Block, Cmp, End, Kind, Mem, One, Op, To, Val, CAPTURED, CODE, LEN};
use tanda_layout::{Check, What};

/// A list with more items than this is written like one that grows, which looks at the limit, as in the interpreter.
const LONG: usize = 64;

/// What is called
pub enum Callee {
    Func(u32),
    /// The block of a function value
    Value(Val),
}

impl<'e> Lower<'e> {
    /// Runs `e`. Whoever asked has the value.
    pub fn go(&mut self, e: &'e Expr) -> Option<Vec<Val>> {
        let (span, mark) = (replace(&mut self.span, e.span), self.held.len());
        let mut out = self.expr(e);
        if out.is_some() && e.ty == Type::Never {
            self.b.end(End::Trap);
            out = None;
        }
        if out.is_none() {
            self.held.truncate(mark);
        }
        self.span = span;
        out
    }

    /// The same for a place that wants this type, which may only differ in names, or be `()`.
    pub fn go_as(&mut self, e: &'e Expr, ty: &Type) -> Option<Vec<Val>> {
        let vals = self.go(e)?;
        let want = self.kinds(ty);
        if vals.iter().map(|v| self.b.kind(*v)).eq(want.iter().copied()) {
            return Some(vals);
        }
        if want.is_empty() {
            self.release(&vals);
            return Some(vec![]);
        }
        self.broken("a value of another type")
    }

    /// Runs `e` and gives back its value. None when nothing follows.
    fn discard(&mut self, e: &'e Expr) -> Option<()> {
        if !matches!(e.kind, ExprKind::Const(_) | ExprKind::Local(_) | ExprKind::FuncRef(_)) {
            let vals = self.go(e)?;
            self.release(&vals);
        }
        Some(())
    }

    /// Runs `e` to read its value after `later` has run. It stays with who has it, or waits in `held`: whoever asks gives back what was
    /// added there when all is read. A value in the variable `avoid` is never read in place, because that one changes meanwhile.
    pub fn look(&mut self, e: &'e Expr, later: &[&'e Expr], avoid: Option<u32>) -> Option<Vec<Val>> {
        let (span, mark) = (replace(&mut self.span, e.span), self.held.len());
        let out = self.look_at(e, later, avoid);
        if out.is_none() {
            self.held.truncate(mark);
        }
        self.span = span;
        out
    }

    fn look_at(&mut self, e: &'e Expr, later: &[&'e Expr], avoid: Option<u32>) -> Option<Vec<Val>> {
        match &e.kind {
            ExprKind::Local(slot) if avoid != Some(*slot) && self.scope.info.stays(e, *slot, later) => Some(self.values(*slot)),
            ExprKind::Field(a, i) => {
                let vals = self.look(a, later, avoid)?;
                let id = self.id(&a.ty);
                let (from, n, _) = self.field(id, *i as usize);
                Some(self.inside(id, &vals, from, n))
            }
            ExprKind::Index(a, i) if matches!(a.ty, Type::List(_)) => {
                let after = [&[&**i], later].concat();
                let list = self.look(a, &after, avoid)?;
                let at = self.scalar(i, &[])?;
                let id = self.id(&a.ty);
                let at = self.position(list[0], at);
                Some(self.item(id, list[0], at))
            }
            _ => {
                let vals = self.go(e)?;
                self.hold(&vals);
                Some(vals)
            }
        }
    }

    /// The only component of a value that has no reference in it: Bool, Int or Float.
    pub fn scalar(&mut self, e: &'e Expr, later: &[&'e Expr]) -> Option<Val> {
        let mark = self.held.len();
        let vals = self.look(e, later, None)?;
        self.give_back(mark);
        vals.first().copied().or_else(|| self.broken("a value without components"))
    }

    /// Makes these values, which were read out of what waits since `mark`, belong to who asks.
    pub fn adopt(&mut self, mark: usize, vals: &[Val]) {
        for v in vals {
            match self.held[mark..].iter().position(|h| *h == Held::Val(*v)) {
                Some(i) => drop(self.held.remove(mark + i)),
                None => self.retain(&[*v]),
            }
        }
    }

    /// The same, and gives back the rest of that.
    pub fn take_out(&mut self, mark: usize, vals: &[Val]) {
        self.adopt(mark, vals);
        self.give_back(mark);
    }

    // Where several ways meet

    /// Goes to the block where all ways meet, which has one parameter for each component.
    pub fn meet(&mut self, end: &mut Option<Block>, vals: Vec<Val>) {
        let block = end.unwrap_or_else(|| {
            let block = self.b.block();
            for v in &vals {
                self.b.param(block, self.b.kind(*v));
            }
            block
        });
        *end = Some(block);
        self.b.jump(block, vals);
    }

    /// Goes on there. None when nobody came.
    pub fn met(&mut self, end: Option<Block>) -> Option<Vec<Val>> {
        let block = end?;
        self.enter(block);
        Some(self.b.params(block))
    }

    /// Goes on in a block to which nobody jumps any more.
    pub fn enter(&mut self, block: Block) {
        self.b.seal(block);
        self.b.go_to(block);
    }

    // Expressions

    fn expr(&mut self, e: &'e Expr) -> Option<Vec<Val>> {
        if self.error.is_some() || self.b.size() > crate::MAX_SIZE {
            if self.error.is_none() {
                self.too_big();
            }
            self.b.end(End::Trap);
            return None;
        }
        let mark = self.held.len();
        match &e.kind {
            ExprKind::Const(value) => Some(self.constant(value, &e.ty)),
            ExprKind::Local(slot) => Some(if self.scope.info.takes(e, *slot) { self.take(*slot) } else { self.copy(*slot) }),
            ExprKind::FuncRef(index) => {
                let code = self.wrapper(*index);
                Some(vec![self.function_value(code, &[])])
            }
            ExprKind::Lambda(lambda) => {
                let ids: Vec<u32> = lambda.captures.iter().map(|slot| self.slot(*slot).ty).collect();
                let name = self.lambda_name();
                let code = self.reach(Job::Lambda(lambda, &e.ty, ids, name));
                Some(vec![self.function_value(code, &lambda.captures)])
            }
            ExprKind::Block { items, value } => {
                let (last, first) = match items.split_last() {
                    Some((last, first)) if *value => (Some(last), first),
                    _ => (None, &items[..]),
                };
                for item in first {
                    self.discard(item)?;
                }
                let vals = match last {
                    Some(last) => self.go_as(last, &e.ty)?,
                    None => vec![],
                };
                self.give_back(mark);
                Some(vals)
            }
            ExprKind::Let { pat, value } => {
                match pat {
                    Pat::Any => self.discard(value)?,
                    Pat::Bind(slot) => {
                        let vals = self.go(value)?;
                        self.bind(*slot, &value.ty, vals, true);
                    }
                    _ => {
                        let vals = self.look(value, &[], None)?;
                        let id = self.id(&value.ty);
                        self.names(pat, id, &vals, mark);
                    }
                }
                Some(vec![])
            }
            ExprKind::Assign { place, op, value } => {
                self.assign(place, *op, value)?;
                Some(vec![])
            }
            ExprKind::Unary(UnOp::Not, a) => {
                let v = self.scalar(a, &[])?;
                Some(vec![self.b.one(Op::One(One::Not, v), Kind::Bool)])
            }
            ExprKind::Unary(UnOp::Neg, a) => {
                let v = self.scalar(a, &[])?;
                Some(vec![self.negative(v)])
            }
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let first = self.scalar(a, &[])?;
                let (other, end) = (self.b.block(), self.b.block());
                self.b.param(end, Kind::Bool);
                let (known, more) = (To { block: end, args: vec![first] }, To { block: other, args: vec![] });
                self.b.end(if *op == BinOp::Or { End::Branch(first, known, more) } else { End::Branch(first, more, known) });
                self.enter(other);
                if let Some(v) = self.scalar(b, &[]) {
                    self.b.jump(end, vec![v]);
                }
                self.met(Some(end))
            }
            ExprKind::Binary(op, a, b) => self.binary(e, *op, a, b),
            ExprKind::IntToFloat(a) => match a.kind {
                ExprKind::Const(Value::Int(i)) => Some(self.constant(&Value::Float(i as f64), &Type::Float)),
                _ => {
                    let v = self.scalar(a, &[])?;
                    Some(vec![self.b.one(Op::One(One::ToFloat, v), Kind::Float)])
                }
            },
            ExprKind::RangeToList(a) => {
                let ends = self.look(a, &[], None)?;
                Some(vec![self.range_list(&ends, true)])
            }
            ExprKind::ToJson(a) => self.json(e, a),
            ExprKind::Call(func, args) => {
                let f = &self.hir.funcs[*func as usize];
                let vals = self.args(args, &f.types)?;
                let id = self.func(*func);
                Some(self.invoke(Callee::Func(id), vals, &f.result))
            }
            ExprKind::CallValue(f, args) => {
                let later: Vec<&Expr> = args.iter().collect();
                let block = self.look(f, &later, None)?;
                let Type::Fn(types, result) = &f.ty else { return self.broken("a call of something that is no function") };
                let vals = self.args(args, types)?;
                let out = self.invoke(Callee::Value(block[0]), vals, result);
                self.give_back(mark);
                Some(out)
            }
            ExprKind::Builtin { id, types, change, args } => self.builtin(*id, types, change.as_ref(), args, &e.ty),
            ExprKind::List(items) => self.list(&e.ty, items),
            ExprKind::Map(pairs) => self.map(&e.ty, pairs),
            ExprKind::Tuple(items) | ExprKind::Record(items) => {
                let mut all = vec![];
                for item in items {
                    let vals = self.go(item)?;
                    self.hold(&vals);
                    all.extend(vals);
                }
                self.forget(mark);
                let id = self.id(&e.ty);
                Some(self.whole(id, all))
            }
            ExprKind::Update { base, fields } => self.update(base, fields),
            ExprKind::Variant(variant, args) => {
                let mut all = vec![];
                for arg in args {
                    let vals = self.go(arg)?;
                    self.hold(&vals);
                    all.extend(vals);
                }
                self.forget(mark);
                let id = self.id(&e.ty);
                Some(self.variant(id, *variant, all))
            }
            ExprKind::Range { from, to, inclusive } => {
                let a = self.scalar(from, &[to])?;
                let b = self.scalar(to, &[])?;
                Some(vec![a, if *inclusive { self.plus_one(b) } else { b }])
            }
            ExprKind::Field(..) => {
                let vals = self.look(e, &[], None)?;
                self.take_out(mark, &vals);
                Some(vals)
            }
            ExprKind::Index(a, _) if matches!(a.ty, Type::List(_)) => {
                let vals = self.look(e, &[], None)?;
                self.take_out(mark, &vals);
                Some(vals)
            }
            ExprKind::Index(a, i) | ExprKind::Slice(a, i) => {
                let vals = self.look(a, &[i], None)?;
                let at = self.look(i, &[], None)?;
                let what = if matches!(e.kind, ExprKind::Index(..)) { What::Index } else { What::Slice };
                let (a, i, id) = (self.id(&a.ty), self.id(&i.ty), self.id(&e.ty));
                let out = self.call(what, &[(a, vals), (i, at)], id);
                self.give_back(mark);
                Some(out)
            }
            ExprKind::JsonField(a, name) => {
                let vals = self.look(a, &[], None)?;
                let (a, id) = (self.id(&a.ty), self.id(&e.ty));
                let out = self.call(What::JsonField(name.clone()), &[(a, vals)], id);
                self.give_back(mark);
                Some(out)
            }
            ExprKind::Propagate { value, leaves } => self.propagate(value, *leaves),
            ExprKind::If(cond, yes, no) => {
                let (first, second) = (self.b.block(), self.b.block());
                self.cond(cond, first, second);
                let mut end = None;
                self.b.seal(first);
                if self.b.reached(first) {
                    self.b.go_to(first);
                    if let Some(vals) = self.go_as(yes, &e.ty) {
                        self.meet(&mut end, vals);
                    }
                }
                self.b.seal(second);
                if self.b.reached(second) {
                    self.b.go_to(second);
                    let vals = match no {
                        Some(no) => self.go_as(no, &e.ty),
                        None => Some(vec![]),
                    };
                    if let Some(vals) = vals {
                        self.meet(&mut end, vals);
                    }
                }
                self.met(end)
            }
            ExprKind::Match { value, arms } => self.matches(value, arms, &e.ty),
            ExprKind::While(cond, body) => self.while_(cond, body),
            ExprKind::For { pat, iter, body } => self.for_(pat, iter, body),
            ExprKind::Break | ExprKind::Continue => {
                let around = self.scope.loops.last().map(|a: &Around| (a.base, a.again, a.out));
                let Some((base, again, out)) = around else { return self.broken("no loop here") };
                self.leave(base);
                self.b.jump(if matches!(e.kind, ExprKind::Break) { out } else { again }, vec![]);
                None
            }
            ExprKind::Return(value) => {
                let vals = match (value, self.scope.exit.ty) {
                    (Some(value), Some(ty)) => self.go_as(value, ty)?,
                    _ => vec![],
                };
                self.go_out(vals)
            }
            ExprKind::Try(body) => self.try_(&e.ty, body),
            ExprKind::Assert { cond, msg, text } => {
                self.check(cond, msg.as_deref(), "R005", text.clone())?;
                Some(vec![])
            }
            ExprKind::Interp(parts) => self.interp(parts),
        }
    }

    /// Leaves the function, or the lambda that became part of it, with this value.
    fn go_out(&mut self, vals: Vec<Val>) -> Option<Vec<Val>> {
        self.leave(self.scope.exit.base);
        let mut block = self.scope.exit.block;
        self.meet(&mut block, vals);
        self.scope.exit.block = block;
        None
    }

    fn propagate(&mut self, value: &'e Expr, leaves: bool) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let vals = self.look(value, &[], None)?;
        let id = self.id(&value.ty);
        let option = matches!(value.ty, Type::Option(_));
        let (empty, full) = if option { (0, 1) } else { (1, 0) };
        let bad = self.is_variant(id, &vals, empty);
        let (no, yes) = (if leaves { self.b.block() } else { self.b.rare() }, self.b.next());
        self.b.branch(bad, no, yes);
        self.enter(no);
        // The function gives back the same kind, perhaps with another value inside.
        let mut inside = vec![];
        let mut ty = 0;
        if !option {
            (ty, inside) = self.payload(id, &vals, empty, 0);
        }
        if leaves {
            self.retain(&inside);
            let to = self.scope.exit.ty.map_or(0, |ty| self.id(ty));
            let out = self.variant(to, empty, inside);
            self.go_out(out);
        } else if option {
            let site = self.site();
            self.fail("fail_none", vec![site]);
        } else {
            let mut args = vec![self.b.int(ty as i64), self.site()];
            args.extend(self.words(&inside));
            self.fail("fail_err", args);
        }
        self.b.go_to(yes);
        let (_, inside) = self.payload(id, &vals, full, 0);
        self.take_out(mark, &inside);
        Some(inside)
    }

    fn try_(&mut self, ty: &'e Type, body: &'e Expr) -> Option<Vec<Val>> {
        let Type::Result(good, _) = ty else { return self.broken("a try without its type") };
        let id = self.id(ty);
        let save = self.rt("savepoint", vec![], &[])[0];
        self.open_try();
        let vals = self.go_as(body, good);
        let failed = self.close_try();
        let mut end = None;
        if let Some(vals) = vals {
            let out = self.variant(id, 0, vals);
            self.meet(&mut end, out);
        }
        if let Some(failed) = failed {
            self.b.go_to(failed);
            let caught = self.rt("catch", vec![save], &[]);
            self.ok(caught[0]);
            let out = self.variant(id, 1, vec![caught[1]]);
            self.meet(&mut end, out);
        }
        self.met(end)
    }

    fn interp(&mut self, parts: &'e [Part]) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let values: Vec<&Expr> = parts.iter().filter_map(|p| if let Part::Value(e, _) = p { Some(e) } else { None }).collect();
        let mut vals = vec![];
        for (i, e) in values.iter().enumerate() {
            vals.push(self.look(e, &values[i + 1..], None)?);
        }
        let mut vals = vals.into_iter();
        let mut texts = vec![];
        for part in parts {
            let text = match part {
                Part::Text(text) => self.text(text),
                Part::Value(e, format) => {
                    let vals = vals.next().unwrap_or_default();
                    match format {
                        None if e.ty == Type::Str => vals[0],
                        None => {
                            let mut args = vec![self.b.int(0)];
                            let id = self.id(&e.ty);
                            args[0] = self.b.int(id as i64);
                            args.extend(self.words(&vals));
                            let text = self.rt("show", args, &[])[0];
                            self.hold(&[text]);
                            text
                        }
                        Some(format) => {
                            let id = self.id(&e.ty);
                            let mut args = vec![self.b.int(id as i64), self.text(format), self.site()];
                            args.extend(self.words(&vals));
                            let out = self.rt("format", args, &[]);
                            self.ok(out[0]);
                            self.hold(&out[1..]);
                            out[1]
                        }
                    }
                }
            };
            texts.push(text);
        }
        let text = self.join(&texts, 1);
        self.give_back(mark);
        Some(vec![text])
    }

    /// One text of several. `costs` as `text_join` has it.
    pub fn join(&mut self, texts: &[Val], costs: i64) -> Val {
        let mut args = vec![self.b.int(texts.len() as i64), self.b.int(costs), self.site()];
        args.extend(texts);
        let out = self.rt("text_join", args, &[]);
        self.ok(out[0]);
        out[1]
    }

    fn json(&mut self, e: &'e Expr, a: &'e Expr) -> Option<Vec<Val>> {
        if a.ty == Type::Json {
            return self.go(a);
        }
        // One that cannot become Json is an error when it runs.
        if let ExprKind::Const(value) = &a.kind {
            if let Some(data) = Self::data(value) {
                return Some(self.constant(&data, &Type::Json));
            }
        }
        let mark = self.held.len();
        let vals = self.look(a, &[], None)?;
        let (from, to) = (self.id(&a.ty), self.id(&e.ty));
        let out = self.call(What::ToJson, &[(from, vals)], to);
        self.give_back(mark);
        Some(out)
    }

    fn list(&mut self, ty: &Type, items: &'e [Expr]) -> Option<Vec<Val>> {
        let Type::List(item) = ty else { return self.broken("a list without its type") };
        let (id, mark) = (self.id(ty), self.held.len());
        let long = items.len() > LONG;
        let room = self.b.int(if long { 0 } else { items.len() as i64 });
        let list = self.new_list(id, room);
        // Its length is always right, so that an error gives back what is there.
        if long {
            let var = self.temp(list);
            let mut spot = Self::var_spot(var, id);
            for e in items {
                let vals = self.go_as(e, item)?;
                self.push(&mut spot, &vals);
            }
            let list = self.b.get(var);
            self.forget(mark);
            return Some(vec![list]);
        }
        self.hold(&[list]);
        for (i, e) in items.iter().enumerate() {
            let vals = self.go_as(e, item)?;
            let at = self.b.int(i as i64);
            self.put_item(id, list, at, &vals);
            let len = self.b.int(i as i64 + 1);
            self.b.store(Mem::Int, list, LEN, len);
        }
        self.forget(mark);
        Some(vec![list])
    }

    fn update(&mut self, base: &'e Expr, fields: &'e [(u32, Expr)]) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let id = self.id(&base.ty);
        let mut whole = self.go(base)?;
        self.hold(&whole);
        let mut new = vec![];
        for (i, e) in fields {
            let vals = self.go(e)?;
            self.hold(&vals);
            new.push((*i as usize, vals));
        }
        self.forget(mark);
        match self.boxed(id) {
            None => {
                for (i, vals) in new {
                    let (from, n, _) = self.field(id, i);
                    let old: Vec<Val> = whole.splice(from..from + n, vals).collect();
                    self.release(&old);
                }
            }
            Some(layout) => {
                whole = self.rt("block_own", whole, &[]);
                for (i, vals) in new {
                    let (from, _, _) = self.field(id, i);
                    for (part, v) in (from..).zip(vals) {
                        let old = self.load_part(layout, part, whole[0], tanda_ir::HEAD);
                        self.store_part(layout, part, whole[0], tanda_ir::HEAD, v);
                        self.release(&[old]);
                    }
                }
            }
        }
        Some(whole)
    }

    // Calls

    /// The block of a function value, with the values that it captures.
    fn function_value(&mut self, code: u32, captures: &[u32]) -> Val {
        let ids: Vec<u32> = captures.iter().map(|slot| self.slot(*slot).ty).collect();
        let block = self.tables.types.func_block(&ids);
        let layout = self.block_layout(block);
        let vals: Vec<Val> = captures.iter().flat_map(|slot| self.copy(*slot)).collect();
        let block = self.b.int(block as i64);
        let new = self.rt("block_new", vec![block], &[])[0];
        let code = self.b.one(Op::Func(code), Kind::Addr);
        self.b.store(Mem::Addr, new, CODE, code);
        for (i, v) in vals.into_iter().enumerate() {
            self.store_part(layout, i, new, CAPTURED, v);
        }
        new
    }

    fn args(&mut self, args: &'e [Expr], types: &[Type]) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let mut all = vec![];
        for (arg, ty) in args.iter().zip(types) {
            let vals = self.go_as(arg, ty)?;
            self.hold(&vals);
            all.extend(vals);
        }
        self.forget(mark);
        Some(all)
    }

    /// Something that is a call: a step, one more call inside of others, and an error that comes out of it. It takes the arguments.
    pub fn invoke(&mut self, callee: Callee, args: Vec<Val>, result: &Type) -> Vec<Val> {
        let mark = self.held.len();
        self.hold(&args);
        self.step();
        let deep = self.b.one(Op::Enter, Kind::Bool);
        let (bad, next) = (self.b.cold(), self.b.next());
        self.b.branch(deep, bad, next);
        self.b.go_to(bad);
        self.b.none(Op::Leave);
        let site = self.site();
        self.fail("too_deep", vec![site]);
        self.b.go_to(next);
        self.forget(mark);
        let mut kinds = vec![Kind::Int];
        let result = self.kinds(result);
        kinds.extend(&result);
        let mut out = match callee {
            Callee::Func(id) => self.b.many(Op::Call(id, args), &kinds),
            Callee::Value(block) => {
                let code = self.b.load(Mem::Addr, block, CODE);
                self.b.many(Op::CallPtr(code, [vec![block], args].concat(), kinds.clone()), &kinds)
            }
        };
        self.b.none(Op::Leave);
        self.ok(out[0]);
        out.remove(0);
        out
    }

    // Steps and errors

    /// Counts one step here.
    pub fn step(&mut self) {
        let over = self.b.one(Op::Step(1), Kind::Bool);
        self.steps(over, None);
    }

    /// Counts this many.
    pub fn steps_by(&mut self, n: Val) {
        let over = self.b.one(Op::StepBy(n), Kind::Bool);
        self.steps(over, Some(n));
    }

    fn steps(&mut self, over: Val, n: Option<Val>) {
        let (look, next) = (self.b.cold(), self.b.next());
        self.b.branch(over, look, next);
        self.b.go_to(look);
        let n = n.unwrap_or_else(|| self.b.int(1));
        let site = self.site();
        let status = self.rt("look", vec![n, site], &[])[0];
        self.ok(status);
        self.b.jump(next, vec![]);
        self.b.go_to(next);
    }

    /// Goes on when this status is 0, and leaves with the error otherwise.
    pub fn ok(&mut self, status: Val) {
        let zero = self.b.int(0);
        let bad = self.b.cmp(Cmp::Ne, status, zero);
        let out = self.unwind();
        let next = self.b.next();
        self.b.branch(bad, out, next);
        self.b.go_to(next);
    }

    /// Calls a function of the runtime that makes an error, and leaves with it.
    pub fn fail(&mut self, name: &str, args: Vec<Val>) {
        debug_assert!(abi::find(name).is_some_and(|at| abi::TABLE[at as usize].fails));
        self.rt(name, args, &[]);
        let out = self.unwind();
        self.b.jump(out, vec![]);
    }

    /// Fails with what this makes when the condition holds, and goes on otherwise.
    pub fn fail_when(&mut self, bad: Val, fail: impl FnOnce(&mut Self)) {
        let (no, next) = (self.b.cold(), self.b.next());
        self.b.branch(bad, no, next);
        self.b.go_to(no);
        fail(self);
        self.b.go_to(next);
    }

    // Conditions

    /// Goes to one of the two blocks. Not to one of them when that cannot be, and to neither when nothing follows.
    pub fn cond(&mut self, e: &'e Expr, yes: Block, no: Block) {
        let span = replace(&mut self.span, e.span);
        match &e.kind {
            ExprKind::Const(Value::Bool(b)) => self.b.jump(if *b { yes } else { no }, vec![]),
            ExprKind::Unary(UnOp::Not, a) => self.cond(a, no, yes),
            ExprKind::Block { items, value: true } if items.len() == 1 => self.cond(&items[0], yes, no),
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let more = self.b.block();
                if *op == BinOp::And {
                    self.cond(a, more, no);
                } else {
                    self.cond(a, yes, more);
                }
                self.b.seal(more);
                if self.b.reached(more) {
                    self.b.go_to(more);
                    self.cond(b, yes, no);
                }
            }
            _ => {
                if let Some(v) = self.scalar(e, &[]) {
                    self.b.branch(v, yes, no);
                }
            }
        }
        self.span = span;
    }

    /// Stops with this error when the condition does not hold. A comparison also tells both sides.
    pub fn check(&mut self, e: &'e Expr, msg: Option<&'e Expr>, code: &'static str, text: Arc<str>) -> Option<()> {
        let (span, mark) = (replace(&mut self.span, e.span), self.held.len());
        let (good, bad) = (self.b.block(), self.b.rare());
        let mut sides = None;
        match &e.kind {
            ExprKind::Binary(op, a, b) if !matches!(op, BinOp::And | BinOp::Or) => {
                // The message runs before the sides are shown, and may change or take what they read.
                let later: Vec<&'e Expr> = [&**b].into_iter().chain(msg).collect();
                let both = self.look(a, &later, None).and_then(|x| Some((x, self.look(b, &later[1..], None)?)));
                if let Some((x, y)) = both {
                    let id = self.id(&a.ty);
                    let holds = self.compare(*op, id, &x, &y, false);
                    self.b.branch(holds, good, bad);
                    sides = Some((id, [x, y].concat()));
                }
            }
            _ => self.cond(e, good, bad),
        }
        self.b.seal(bad);
        if self.b.reached(bad) {
            self.b.go_to(bad);
            let held = self.held.len();
            let why = msg.map(|m| self.look(m, &[], None));
            if why != Some(None) {
                let why = why.flatten();
                let check = Check { code, text, sides: sides.as_ref().map(|(id, _)| *id), message: why.is_some() };
                self.tables.checks.push(check);
                let mut args = vec![self.b.int(self.tables.checks.len() as i64 - 1), self.site()];
                for vals in [sides.map(|(_, vals)| vals), why].into_iter().flatten() {
                    args.extend(self.words(&vals));
                }
                self.fail("fail_check", args);
            }
            self.held.truncate(held);
        }
        self.b.seal(good);
        self.span = span;
        if !self.b.reached(good) {
            self.held.truncate(mark);
            return None;
        }
        self.b.go_to(good);
        self.give_back(mark);
        Some(())
    }

    // Loops of the program

    fn while_(&mut self, cond: &'e Expr, body: &'e Expr) -> Option<Vec<Val>> {
        let (top, inside, again, out) = (self.b.block(), self.b.block(), self.b.block(), self.b.block());
        self.b.jump(top, vec![]);
        self.b.go_to(top);
        self.cond(cond, inside, out);
        self.b.seal(inside);
        if self.b.reached(inside) {
            self.b.go_to(inside);
            self.scope.loops.push(Around { base: self.held.len(), again, out });
            if let Some(vals) = self.go(body) {
                self.release(&vals);
                self.b.jump(again, vec![]);
            }
            self.scope.loops.pop();
        }
        self.b.seal(again);
        if self.b.reached(again) {
            self.b.go_to(again);
            self.step();
            self.b.jump(top, vec![]);
        }
        self.b.seal(top);
        self.b.seal(out);
        if !self.b.reached(out) {
            return None;
        }
        self.b.go_to(out);
        Some(vec![])
    }
}
