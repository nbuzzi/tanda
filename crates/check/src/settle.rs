//! What waits for a type, and the last walk over a body: holes are filled in, slots get their numbers and types are final.
use crate::calls::{Arg, Recv};
use crate::expr::arithmetic;
use crate::typing::{bad, Kind, CAPTURED, HOLE};
use crate::wants::Want;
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
    fn blocker(&self) -> &Type {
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

    fn ready(&self, job: &Job) -> bool {
        match job {
            Job::Binary(_, l, r) => !self.open(&l.ty) && !self.open(&r.ty),
            _ => !self.open(job.blocker()),
        }
    }

    /// Does what was waiting and can be done now.
    pub fn solve(&mut self) {
        loop {
            self.look_back(false);
            let (now, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.f.pending).into_iter().partition(|p| self.ready(&p.job));
            self.f.pending = wait;
            if now.is_empty() {
                return;
            }
            for p in now {
                self.run(p);
            }
        }
    }

    /// What a job gives can be known before its operands, from a pattern such as `match i % 3 { 0 => ... }`. An Int only comes from Ints, and a
    /// text only from texts. Without this, `i` could still become a Float, which then does not fit.
    /// When a type of the program has an operator that gives an Int, `i` could be one of these, so that is only tried `at_last`.
    /// Says whether it found something out.
    fn look_back(&mut self, at_last: bool) -> bool {
        let mut found = false;
        for i in 0..self.f.pending.len() {
            let given = self.shallow(&self.f.pending[i].ty);
            let (sides, own) = match &self.f.pending[i].job {
                Job::Binary(op, l, r) if given == Type::Int && arithmetic(*op) || given == Type::Str && *op == BinOp::Add => {
                    (vec![l.ty.clone(), r.ty.clone()], self.gives(Some(*op), &given))
                }
                Job::Neg(e) if given == Type::Int => (vec![e.ty.clone()], self.gives(None, &given)),
                _ => continue,
            };
            // The type on the left decides. In `a * 3` the 3 says nothing about `a`.
            if own && !at_last && self.shallow(&sides[0]) != given {
                continue;
            }
            // With another type on one side the message is about that one.
            if sides.iter().all(|side| self.open(side) || self.shallow(side) == given) {
                for side in &sides {
                    found |= self.open(side);
                    self.unify(side, &given);
                }
            }
        }
        found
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
            if self.guess() || self.look_back(true) {
                continue;
            }
            for p in std::mem::take(&mut self.f.pending) {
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
    fn guess(&mut self) -> bool {
        for i in 0..self.f.pending.len() {
            let pair = match &self.f.pending[i].job {
                Job::Binary(_, l, r) => Some((l.ty.clone(), r.ty.clone())),
                _ => None,
            };
            let blocker = self.f.pending[i].job.blocker().clone();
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
            let method = match &self.f.pending[i].job {
                Job::Method { name, args, .. } => Some((name.text.clone(), args.len())),
                _ => None,
            };
            if let Some((name, args)) = method {
                if let Some(ty) = self.only_type(&name, args) {
                    // In an `impl` of a type that does not exist, `self` is Never. That fits everything and would answer nothing.
                    if let (Type::Never, Type::Var(v)) = (&ty, self.shallow(&blocker)) {
                        self.fill(v, ty);
                        return true;
                    }
                    if self.unify(&blocker, &ty) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The type with this method, when there is only one.
    fn only_type(&mut self, name: &str, args: usize) -> Option<Type> {
        let mut found = builtins::ALL.iter().enumerate().filter(|(id, b)| {
            b.name.split_once('.').is_some_and(|(_, n)| n == name) && crate::signature(*id as u16).params.len() == args + 1
        });
        let (id, more) = (found.next().map(|(id, _)| id), found.next().is_some());
        if more || self.funcs.contains_key(name) {
            return None;
        }
        let mut own = self.with_method(name).into_iter();
        match (id, own.next(), own.next()) {
            (Some(id), None, _) => Some(self.instance(id as u16).0.remove(0)),
            (None, Some(index), None) => self.sigs[index as usize].params.first().map(|(_, ty)| ty.clone()),
            _ => None,
        }
    }

    /// The end of a body: every question is answered or reported.
    pub fn close(&mut self, before: usize) {
        self.finish_jobs(before);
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
        self.check_turns();
        self.check_wants();
        for (name, ty, span) in std::mem::take(&mut self.f.must) {
            if let Type::Var(v) = self.shallow(&ty) {
                if self.f.vars[v as usize].default.is_none() && self.errors.len() == before {
                    self.error("C024", span, format!("the type of {name} cannot be found out: write it, as in |{name}: Int|"));
                }
            }
        }
        let clean = self.errors.len() == before;
        self.f.clean = clean;
        for (spec, ty, span) in std::mem::take(&mut self.f.formats) {
            let known = self.closed(&ty);
            // A type that nobody knows was reported already.
            if let (true, Type::Letter(letter)) = (clean, &known) {
                self.needs(Want::Format(Arc::from(&*spec)), letter.clone(), span);
            } else if clean {
                if let Err(error) = tanda_std::check_format(&spec, &known) {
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
        if let ExprKind::Within { parts, body } = &mut e.kind {
            if let Some(lending) = parts.first().map(|one| one.slot).filter(|slot| slot & HOLE != 0) {
                let body = std::mem::replace(&mut **body, bad(e.span));
                *e = self.lower(lending as usize & !HOLE as usize, body, at);
                return self.settle(e, at);
            }
        }
        // A type can grow after its place, when an open one in it is found out.
        if self.is_huge(&e.ty) {
            let huge = Expr { kind: ExprKind::Break(0), ty: e.ty.clone(), span: e.span };
            *e = self.bounded(huge);
            return;
        }
        e.ty = self.closed(&e.ty);
        match &mut e.kind {
            ExprKind::Const(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {}
            ExprKind::FuncRef(id) => *id = self.site(*id),
            ExprKind::Local(slot) => *slot = self.place(*slot, at),
            ExprKind::Block { items, .. }
            | ExprKind::List(items)
            | ExprKind::Tuple(items)
            | ExprKind::Record(items)
            | ExprKind::Variant(_, items) => items.iter_mut().for_each(|i| self.settle(i, at)),
            ExprKind::Call(id, args) => {
                *id = self.site(*id);
                args.iter_mut().for_each(|a| self.settle(a, at));
            }
            ExprKind::Let { pat, value } => {
                self.settle_pat(pat, at);
                self.settle(value, at);
            }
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
            ExprKind::Extern(_, args) => self.settle_args(args, at),
            ExprKind::Lend(id, args) => {
                *id = self.site(*id);
                self.settle_args(args, at);
            }
            ExprKind::Within { parts, body } => {
                for one in parts {
                    one.slot = self.place(one.slot, at);
                    self.settle_place(&mut one.place, at);
                }
                self.settle(body, at);
            }
            ExprKind::Lambda(lambda) => {
                let lambda: &mut Lambda = Arc::make_mut(lambda);
                // Until here `slots` is the number of its frame.
                let inner = lambda.slots as usize;
                lambda.captures.iter_mut().for_each(|s| *s = self.place(*s, at));
                self.settle(&mut lambda.body, inner);
                lambda.slots = self.f.slots[inner] + self.f.captured[inner];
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

    fn settle_args(&mut self, args: &mut [hir::Arg], at: usize) {
        args.iter_mut().for_each(|a| match a {
            hir::Arg::Value(e) => self.settle(e, at),
            hir::Arg::Place(p) => self.settle_place(p, at),
        });
    }

    fn settle_place(&mut self, place: &mut Place, at: usize) {
        place.slot = self.place(place.slot, at);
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
