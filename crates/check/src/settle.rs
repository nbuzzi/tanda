//! What waits for a type, and the last walk over a body: holes are filled in, slots get their numbers and types are final.
use crate::calls::{Arg, Recv};
use crate::expr::arithmetic;
use crate::generics::{is_number, retyped, Use, GENERIC};
use crate::typing::{bad, Kind, CAPTURED, HOLE};
use crate::{pattern, Cx};
use std::sync::Arc;
use tanda_core::ast::{BinOp, Name};
use tanda_core::hir::{self, Expr, ExprKind, Lambda, Part, Pat, Place, Step};
use tanda_core::types::EnumType;
use tanda_core::value::{EnumValue, Record};
use tanda_core::{builtins, Span, Type, Value};

/// Something that could not be decided when it was read, because a type was still open.
pub enum Job {
    Method {
        recv: Recv,
        name: Name,
        types: Vec<Type>,
        args: Vec<Expr>,
    },
    Field(Expr, Name),
    TupleField(Expr, u32),
    Index(Expr, Expr),
    Binary(BinOp, Expr, Expr),
    Neg(Expr),
    /// What a `for` goes over. The type of the job is the type of one item.
    Each(Expr),
    /// `x?`, and whether it may leave the function
    Propagate(Expr, bool),
}

pub struct Pending {
    pub hole: usize,
    pub ty: Type,
    pub job: Job,
    pub span: Span,
    pub at: usize,
}

impl Job {
    pub fn blocker(&self) -> &Type {
        match self {
            Job::Method { recv, .. } => recv.ty(),
            Job::Binary(_, l, _) => &l.ty,
            Job::Field(e, _) | Job::TupleField(e, _) | Job::Index(e, _) | Job::Neg(e) | Job::Each(e) | Job::Propagate(e, _) => &e.ty,
        }
    }
}

impl Cx<'_> {
    fn open(&self, ty: &Type) -> bool {
        matches!(self.shallow(ty), Type::Var(_))
    }

    /// Asks only about types that `Waiting::add` watches.
    fn ready(&self, job: &Job) -> bool {
        match job {
            Job::Binary(_, l, r) => !self.open(&l.ty) && !self.open(&r.ty),
            _ => !self.open(job.blocker()),
        }
    }

    /// Does what was waiting and can be done now.
    pub fn solve(&mut self) {
        loop {
            self.look_back();
            let seen = std::mem::take(&mut self.f.pending.ready);
            let now: Vec<u32> = seen.into_iter().filter(|id| self.f.pending.get(*id).is_some_and(|p| self.ready(&p.job))).collect();
            if now.is_empty() {
                return;
            }
            let now: Vec<Pending> = now.into_iter().filter_map(|id| self.f.pending.remove(id)).collect();
            for p in now {
                self.run(p);
            }
        }
    }

    /// Notes which jobs the changes of the types are about.
    fn tell(&mut self) {
        let mut pending = std::mem::take(&mut self.f.pending);
        pending.tell(|var| !self.open(&Type::Var(var)));
        self.f.pending = pending;
    }

    /// What a job gives can be known before its operands, from a pattern such as `match i % 3 { 0 => ... }`. An Int only comes from Ints, and a
    /// text only from texts. Without this, `i` could still become a Float, which then does not fit.
    /// Asks only about types that `Waiting::add` watches.
    fn look_back(&mut self) {
        self.tell();
        let mut next = 0;
        while let Some(id) = self.f.pending.back.range(next..).next().copied() {
            self.f.pending.back.remove(&id);
            next = id + 1;
            let Some(p) = self.f.pending.get(id) else { continue };
            let given = self.shallow(&p.ty);
            let sides = match &p.job {
                Job::Binary(op, l, r) if given == Type::Int && arithmetic(*op) || given == Type::Str && *op == BinOp::Add => {
                    vec![l.ty.clone(), r.ty.clone()]
                }
                Job::Neg(e) if given == Type::Int => vec![e.ty.clone()],
                _ => continue,
            };
            // With another type on one side the message is about that one.
            if sides.iter().all(|side| self.open(side) || self.shallow(side) == given) {
                for side in &sides {
                    self.unify(side, &given);
                }
                self.tell();
            }
        }
    }

    fn run(&mut self, p: Pending) {
        let at = std::mem::replace(&mut self.f.at, p.at);
        let filled = match p.job {
            Job::Each(e) => {
                let (e, item) = self.each(e);
                self.unify(&p.ty, &item);
                e
            }
            job => {
                let e = match job {
                    Job::Method { recv, name, types, args } => {
                        let args = args.into_iter().map(Arg::Done).collect();
                        self.method_on(recv, &name, types, args, None, p.span)
                    }
                    Job::Field(e, name) => self.field(e, &name, p.span),
                    Job::TupleField(e, index) => self.tuple_field(e, index, p.span),
                    Job::Index(e, index) => self.index(e, Arg::Done(index), p.span),
                    Job::Binary(op, l, r) => self.binary(op, l, r, p.span),
                    Job::Neg(e) => self.negate(e, p.span),
                    Job::Propagate(e, may) => self.propagate(e, may, p.span),
                    Job::Each(e) => e,
                };
                self.coerce(e, &p.ty)
            }
        };
        self.f.holes[p.hole] = Some(filled);
        self.f.at = at;
    }

    /// Decides everything that still waits. `before` is the number of errors when the body began: after an error in it, types that
    /// stay open are no news.
    pub fn finish_jobs(&mut self, before: usize) {
        loop {
            self.solve();
            if self.f.pending.is_empty() {
                return;
            }
            if self.guess() {
                continue;
            }
            if cfg!(debug_assertions) {
                let left = self.f.pending.len();
                self.f.pending.all_again();
                self.solve();
                assert!(self.f.pending.len() == left && !self.guess(), "a job was not looked at again: see Waiting::add");
            }
            for p in self.f.pending.take() {
                if self.errors.len() == before {
                    let what = match &p.job {
                        Job::Method { name, .. } => format!("the type of what .{}() is called on cannot be found out", name.text),
                        Job::Field(_, name) => format!("the type of what has the field {} cannot be found out", name.text),
                        Job::Each(_) => "the type of what for goes over cannot be found out".to_string(),
                        _ => "this type cannot be found out".to_string(),
                    };
                    self.error("C024", p.span, format!("{what}: write it, as in |x: Str| or let x: Int"));
                }
                self.f.holes[p.hole] = Some(bad(p.span));
            }
        }
    }

    /// When nothing else is known: what a type is by default, what the other side of an operator is, or the only type that has a method.
    /// Asks only about types that `Waiting::add` watches.
    fn guess(&mut self) -> bool {
        self.tell();
        while let Some(id) = self.f.pending.guess.first().copied() {
            let Some(p) = self.f.pending.get(id) else {
                self.f.pending.guess.remove(&id);
                continue;
            };
            let pair = match &p.job {
                Job::Binary(_, l, r) => Some((l.ty.clone(), r.ty.clone())),
                _ => None,
            };
            let method = match &p.job {
                Job::Method { name, args, .. } => Some((name.text.clone(), args.len())),
                _ => None,
            };
            let blocker = p.job.blocker().clone();
            for ty in [Some(&blocker), pair.as_ref().map(|p| &p.1)].into_iter().flatten() {
                if let Type::Var(v) = self.shallow(ty) {
                    if let Some(default) = self.f.vars[v as usize].default.clone() {
                        self.fill(v, default);
                        return true;
                    }
                }
            }
            if let Some((l, r)) = pair {
                if self.open(&l) != self.open(&r) && self.unify(&l, &r) {
                    return true;
                }
            }
            if let Some((name, args)) = method {
                if let Some(ty) = self.only_type(&name, args) {
                    if self.unify(&blocker, &ty) {
                        return true;
                    }
                }
            }
            self.f.pending.guess.remove(&id);
        }
        false
    }

    /// The type with this method, when there is only one.
    fn only_type(&mut self, name: &str, args: usize) -> Option<Type> {
        let mut found = builtins::ALL.iter().enumerate().filter(|(id, b)| {
            b.name.split_once('.').is_some_and(|(_, n)| n == name)
                && !builtins::is_inner(b.name)
                && crate::signature(*id as u16).params.len() == args + 1
        });
        let (id, _) = found.next()?;
        if found.next().is_some() || self.funcs.contains_key(name) {
            return None;
        }
        Some(self.instance(id as u16).0.remove(0))
    }

    /// The end of a body: every question is answered or reported.
    pub fn close(&mut self, before: usize) {
        self.finish_jobs(before);
        self.solve_faces();
        self.close_uses();
        self.shorten();
        for (id, ty, span) in std::mem::take(&mut self.f.leaving) {
            let ret = self.f.rets[id].clone();
            if let (Type::Result(_, have), Type::Result(_, want)) = (self.shallow(&ty), self.shallow(&ret)) {
                if !self.unify(&have, &want) {
                    let (have, want) = (self.full(&have), self.full(&want));
                    self.error(
                        "C023",
                        span,
                        format!("? gives back an error of type {have} here, and the function one of type {want}: use match"),
                    );
                }
            }
        }
        self.check_wants();
        for (ty, span, in_test) in std::mem::take(&mut self.f.replaced) {
            let ty = ty.map(|ty| self.full(&ty));
            self.replaced.push((ty, span, in_test, self.index));
        }
        for (name, ty, span) in std::mem::take(&mut self.f.must) {
            if let Type::Var(v) = self.shallow(&ty) {
                if self.f.vars[v as usize].default.is_none() && self.errors.len() == before {
                    self.error("C024", span, format!("the type of {name} cannot be found out: write it, as in |{name}: Int|"));
                }
            }
        }
        let clean = self.errors.len() == before;
        for (spec, ty, span) in std::mem::take(&mut self.f.formats) {
            let known = self.closed(&ty);
            // A type that nobody knows was reported already.
            if clean {
                // A `T` may be any of these.
                let kinds = [Type::Int, Type::Float, Type::Str];
                let error = match &known {
                    Type::Own(_) if is_number(&known) => kinds[..2].iter().find_map(|t| tanda_std::check_format(&spec, t).err()),
                    Type::Own(_) => kinds.iter().find_map(|t| tanda_std::check_format(&spec, t).err()),
                    known => tanda_std::check_format(&spec, known).err(),
                };
                if let Some(error) = error {
                    self.error("C023", span, error.msg);
                }
            }
        }
        for (ty, pats, span, refutable) in std::mem::take(&mut self.f.matches) {
            let ty = self.closed(&ty);
            let missing = pattern::missing(&pats, &ty);
            if missing.is_empty() {
                continue;
            }
            let list = missing.join(", ");
            if refutable && list == "_" {
                self.error("C040", span, "match does not cover every value: add _ => ...");
            } else if refutable {
                self.error("C040", span, format!("match does not cover {list}: add these cases or _ => ..."));
            } else {
                self.error("C040", span, format!("this pattern does not cover {list}: use match or if let"));
            }
        }
    }

    fn place(&self, slot: u32, at: usize) -> u32 {
        if slot & CAPTURED != 0 {
            self.f.params[at] + (slot & !CAPTURED)
        } else if slot < self.f.params[at] {
            slot
        } else {
            slot + self.f.captured[at]
        }
    }

    pub fn slot_infos(&self, at: usize, fallback_scope: Span) -> Vec<hir::SlotInfo> {
        self.f
            .recorded
            .get(at)
            .into_iter()
            .flatten()
            .map(|(slot, name, ty, scope)| hir::SlotInfo {
                slot: self.place(*slot, at),
                name: name.clone(),
                ty: self.closed(ty),
                scope: if scope.start == 0 && scope.end == 0 { fallback_scope } else { *scope },
            })
            .collect()
    }

    /// The final form of an expression of the frame `at`.
    pub fn settle(&mut self, e: &mut Expr, at: usize) {
        while let ExprKind::Local(slot) = e.kind {
            if slot & HOLE == 0 {
                break;
            }
            let hole = self.f.holes.get_mut((slot & !HOLE) as usize).and_then(Option::take);
            // A hole is only empty after an error, and then nothing of this is used.
            *e = hole.unwrap_or_else(|| bad(e.span));
        }
        e.ty = self.closed(&e.ty);
        match &mut e.kind {
            ExprKind::Const(v) => {
                if self.f.retype {
                    *v = retyped(v, &e.ty);
                }
            }
            ExprKind::Break(_) | ExprKind::Continue(_) => {}
            ExprKind::FuncRef(index) => *index = self.settle_use(*index),
            ExprKind::Call(index, items) => {
                *index = self.settle_use(*index);
                items.iter_mut().for_each(|i| self.settle(i, at));
            }
            ExprKind::Local(slot) => *slot = self.place(*slot, at),
            ExprKind::Block { items, .. }
            | ExprKind::List(items)
            | ExprKind::Tuple(items)
            | ExprKind::Record(items)
            | ExprKind::Variant(_, items) => items.iter_mut().for_each(|i| self.settle(i, at)),
            ExprKind::Let { pat, value } => {
                self.settle_pat(pat, at);
                self.settle(value, at);
            }
            ExprKind::Take(place) => self.settle_place(place, at),
            ExprKind::Assign { place, value, .. } => {
                self.settle_place(place, at);
                self.settle(value, at);
            }
            ExprKind::Unary(_, a)
            | ExprKind::IntToFloat(a)
            | ExprKind::RangeToList(a)
            | ExprKind::ToJson(a)
            | ExprKind::Field(a, _)
            | ExprKind::JsonField(a, _)
            | ExprKind::Try(a) => self.settle(a, at),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Slice(a, b) | ExprKind::While(a, b) => {
                self.settle(a, at);
                self.settle(b, at);
            }
            ExprKind::Range { from, to, .. } => {
                self.settle(from, at);
                self.settle(to, at);
            }
            ExprKind::CallValue(f, args) => {
                self.settle(f, at);
                args.iter_mut().for_each(|a| self.settle(a, at));
            }
            ExprKind::Builtin { types, change, args, .. } => {
                types.iter_mut().for_each(|t| *t = self.closed(t));
                if let Some(place) = change {
                    self.settle_place(place, at);
                }
                args.iter_mut().for_each(|a| self.settle(a, at));
            }
            ExprKind::Extern(_, args) => args.iter_mut().for_each(|a| match a {
                hir::Arg::Value(e) => self.settle(e, at),
                hir::Arg::Place(p) => self.settle_place(p, at),
            }),
            ExprKind::Lambda(lambda) => {
                let lambda: &mut Lambda = Arc::make_mut(lambda);
                // Until here `slots` is the number of its frame.
                let inner = lambda.slots as usize;
                lambda.captures.iter_mut().for_each(|s| *s = self.place(*s, at));
                self.settle(&mut lambda.body, inner);
                lambda.slots = self.f.slots[inner] + self.f.captured[inner];
                lambda.slot_names = self.slot_infos(inner, e.span);
            }
            ExprKind::Map(items) => items.iter_mut().for_each(|(k, v)| {
                self.settle(k, at);
                self.settle(v, at);
            }),
            ExprKind::Update { base, fields } => {
                self.settle(base, at);
                fields.iter_mut().for_each(|(_, v)| self.settle(v, at));
            }
            ExprKind::Propagate { value, leaves } => {
                self.settle(value, at);
                *leaves &= matches!(self.f.kinds[at], Kind::Fn | Kind::Lambda)
                    && matches!(
                        (&value.ty, self.shallow(&self.f.rets[at])),
                        (Type::Option(_), Type::Option(_)) | (Type::Result(..), Type::Result(..))
                    );
            }
            ExprKind::If(cond, then, other) => {
                self.settle(cond, at);
                self.settle(then, at);
                if let Some(other) = other {
                    self.settle(other, at);
                }
            }
            ExprKind::Match { value, arms } => {
                self.settle(value, at);
                for arm in arms {
                    self.settle_pat(&mut arm.pat, at);
                    if let Some(guard) = &mut arm.guard {
                        self.settle(guard, at);
                    }
                    self.settle(&mut arm.body, at);
                }
            }
            ExprKind::For { pat, iter, body } => {
                self.settle_pat(pat, at);
                self.settle(iter, at);
                self.settle(body, at);
            }
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    self.settle(value, at);
                }
            }
            ExprKind::Assert { cond, msg, .. } => {
                self.settle(cond, at);
                if let Some(msg) = msg {
                    self.settle(msg, at);
                }
            }
            ExprKind::Interp(parts) => parts.iter_mut().for_each(|p| {
                if let Part::Value(e, _) = p {
                    self.settle(e, at);
                }
            }),
        }
        fold(e);
    }

    /// A use of a generic function gets its final types, and a number that holds for the whole program.
    fn settle_use(&mut self, index: u32) -> u32 {
        if index & GENERIC == 0 {
            return index;
        }
        let Use { func, types, span } = &self.f.uses[(index & !GENERIC) as usize];
        let types = types.iter().map(|t| self.closed(t)).collect();
        self.uses.push(Use { func: *func, types, span: *span });
        GENERIC | (self.uses.len() as u32 - 1)
    }

    fn settle_place(&mut self, place: &mut Place, at: usize) {
        place.slot = self.place(place.slot, at);
        for (_, ty) in &mut place.before {
            *ty = self.closed(ty);
        }
        for step in &mut place.path {
            if let Step::Index(e) = step {
                self.settle(e, at);
            }
        }
    }

    fn settle_pat(&mut self, pat: &mut Pat, at: usize) {
        match pat {
            Pat::Bind(slot) => *slot = self.place(*slot, at),
            Pat::Tuple(items) | Pat::Variant(_, items) | Pat::Or(items) => items.iter_mut().for_each(|p| self.settle_pat(p, at)),
            Pat::Record(fields) => fields.iter_mut().for_each(|(_, p)| self.settle_pat(p, at)),
            Pat::Any | Pat::Literal(_) | Pat::Range(..) => {}
        }
    }
}

/// A list, tuple, record or variant of constants is a constant, so the machine builds it once.
fn fold(e: &mut Expr) {
    let (ExprKind::List(items) | ExprKind::Tuple(items) | ExprKind::Record(items) | ExprKind::Variant(_, items)) = &mut e.kind else {
        return;
    };
    if !items.iter().all(|i| matches!(i.kind, ExprKind::Const(_)) && i.ty != Type::Never) {
        return;
    }
    let values = std::mem::take(items).into_iter().filter_map(|i| match i.kind {
        ExprKind::Const(v) => Some(v),
        _ => None,
    });
    let values = values.collect();
    let value = match &e.kind {
        ExprKind::Variant(n, _) => variant(*n, values, &e.ty),
        ExprKind::Record(_) => record(values, &e.ty),
        ExprKind::Tuple(_) => Some(Value::Tuple(Arc::new(values))),
        _ => Some(Value::list(values)),
    };
    // Without a value the type is one of an error, and the tree is not used.
    e.kind = ExprKind::Const(value.unwrap_or(Value::Unit));
}

pub fn record(fields: Vec<Value>, ty: &Type) -> Option<Value> {
    let Type::Record(shape) = ty else { return None };
    let names = shape.fields.iter().map(|(n, _)| n.clone()).collect();
    Some(Value::Record(Arc::new(Record { name: shape.name.clone(), names, fields })))
}

pub fn variant(index: u32, mut args: Vec<Value>, ty: &Type) -> Option<Value> {
    Some(match ty {
        Type::Option(_) if index == 0 => Value::None,
        Type::Option(_) => Value::some(args.pop()?),
        Type::Result(..) if index == 0 => Value::Ok(Arc::new(args.pop()?)),
        Type::Result(..) => Value::Err(Arc::new(args.pop()?)),
        Type::Enum(of) => {
            let of: Arc<EnumType> = of.clone();
            Value::Enum(Arc::new(EnumValue { of, variant: index, args }))
        }
        _ => return None,
    })
}
