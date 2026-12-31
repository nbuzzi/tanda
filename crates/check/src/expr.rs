//! Expressions, statements and places.
use crate::calls::{is_mathematics, mistaken, Arg};
use crate::effects;
use crate::generics::is_number;
use crate::habits;
use crate::settle::Job;
use crate::typing::{bad, cst, ex, is_postfix, list, option, same_names, two_names, unit, Kind, Loop, HOLE};
use crate::wants::Want;
use crate::Cx;
use std::collections::HashSet;
use std::sync::Arc;
use tanda_core::ast::{self, BinOp, Block, ExprKind as A, Name, PatKind, Stmt, UnOp};
use tanda_core::hir::{Arm, Expr, ExprKind, Lambda, Part, Pat, Place, Step};
use tanda_core::types::{Defaults, Guard, Shape};
use tanda_core::value::Key;
use tanda_core::{closest, Diag, Fix, Span, Type, Value};

/// Values that become one: the items of a list, the arms of a match.
#[derive(Clone)]
pub struct Join {
    /// What the place expects, when it expects something definite
    want: Option<Type>,
    /// The place takes any JSON, so different types are fine.
    json: bool,
    /// The type of the first value
    seen: Option<Type>,
    discard: bool,
}

/// One step into a value.
#[derive(Clone)]
pub enum Walk {
    Field(u32),
    Json(Arc<str>),
    Index(Expr),
    /// A field of an object that may be of several classes: for each, where it is, its type and a slot. It is only read.
    Case(Vec<(u32, Type, u32)>),
}

/// A place that can change: a variable, and the way from it.
pub struct Spot {
    slot: u32,
    root: Type,
    walks: Vec<(Walk, Type)>,
    /// Where the variable stands, and what there is after each step
    spans: Vec<Span>,
    pub ty: Type,
    pub span: Span,
    /// Why it cannot change
    pub problem: Option<Diag>,
}

impl Spot {
    pub fn read(self) -> Expr {
        let mut e = ex(ExprKind::Local(self.slot), self.root, self.spans[0]);
        for ((walk, ty), span) in self.walks.into_iter().zip(&self.spans[1..]) {
            e = walk.on(e, ty, *span);
        }
        e
    }

    pub fn place(self) -> Place {
        let types = std::iter::once(&self.root).chain(self.walks.iter().map(|(_, ty)| ty));
        let before = self.spans.iter().copied().zip(types.cloned()).take(self.walks.len()).collect();
        let path = self.walks.into_iter().map(|(walk, _)| match walk {
            Walk::Field(i) => Step::Field(i),
            Walk::Json(name) => Step::Index(cst(Value::Str(name), Type::Str, self.span)),
            // Its spot has a problem, so nothing is written there.
            Walk::Case(_) => Step::Field(0),
            Walk::Index(e) => Step::Index(e),
        });
        Place { slot: self.slot, path: path.collect(), span: self.span, before }
    }
}

impl Spot {
    /// The same place once more. Its steps are done, see `Cx::steady`.
    pub fn again(&self) -> Spot {
        let walks = self.walks.iter().map(|(walk, ty)| (walk.clone(), ty.clone())).collect();
        Spot {
            slot: self.slot,
            root: self.root.clone(),
            walks,
            spans: self.spans.clone(),
            ty: self.ty.clone(),
            span: self.span,
            problem: None,
        }
    }
}

impl Cx<'_> {
    /// Takes the steps to a place now, so that it can be read and set later.
    pub fn steady(&mut self, spot: &mut Spot) -> Vec<Expr> {
        let mut items = vec![];
        for (walk, _) in &mut spot.walks {
            if let Walk::Index(e) = walk {
                if !matches!(e.kind, ExprKind::Const(_)) {
                    let slot = self.slot();
                    let (ty, span) = (e.ty.clone(), e.span);
                    let value = std::mem::replace(e, ex(ExprKind::Local(slot), ty, span));
                    items.push(ex(ExprKind::Let { pat: Pat::Bind(slot), value: Box::new(value) }, Type::Unit, span));
                }
            }
        }
        items
    }
}

impl Walk {
    fn on(self, e: Expr, ty: Type, span: Span) -> Expr {
        if let Walk::Case(cases) = self {
            let arms = cases.into_iter().enumerate().map(|(i, (at, inner, slot))| {
                let value = ex(ExprKind::Local(slot), inner, span);
                let body = ex(ExprKind::Field(Box::new(value), at), ty.clone(), span);
                Arm { pat: Pat::Variant(i as u32, vec![Pat::Bind(slot)]), guard: None, body }
            });
            let arms: Vec<Arm> = arms.collect();
            return match arms.is_empty() {
                true => crate::methods::never(span),
                false => ex(ExprKind::Match { value: Box::new(e), arms }, ty, span),
            };
        }
        let e = Box::new(e);
        let kind = match self {
            Walk::Field(i) => ExprKind::Field(e, i),
            Walk::Case(_) => unreachable!("made above"),
            Walk::Json(name) => ExprKind::JsonField(e, name),
            Walk::Index(i) => ExprKind::Index(e, Box::new(i)),
        };
        ex(kind, ty, span)
    }
}

pub fn arithmetic(op: BinOp) -> bool {
    matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem)
}

pub fn sign(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

impl Cx<'_> {
    /// An expression where a type is expected.
    pub fn check(&mut self, e: &ast::Expr, want: &Type) -> Expr {
        let e = self.expr(e, Some(want));
        self.coerce(e, want)
    }

    /// `hint` is the type that the place will ask for. It helps with literals and lambdas, and the caller still has to `coerce`.
    pub fn expr(&mut self, e: &ast::Expr, hint: Option<&Type>) -> Expr {
        let span = e.span;
        let hint = hint.map(|t| self.shallow(t)).filter(|t| !matches!(t, Type::Var(_) | Type::Never));
        let hint = hint.as_ref();
        let discard = std::mem::take(&mut self.discard) || hint == Some(&Type::Unit);
        let label = self.label.take();
        match &e.kind {
            A::Unit => unit(span),
            A::Bool(b) => cst(Value::Bool(*b), Type::Bool, span),
            A::Int(i) => cst(Value::Int(*i), Type::Int, span),
            A::Float(f) => cst(Value::Float(*f), Type::Float, span),
            A::Str(s) => cst(Value::str(s), Type::Str, span),
            A::Interp(parts) => {
                let parts = parts.iter().map(|part| match part {
                    ast::Part::Text(text) => Part::Text(Arc::from(&**text)),
                    ast::Part::Value(e, format) => {
                        let value = self.expr(e, None);
                        self.want(Want::Show, &value.ty, value.span);
                        if let Some(format) = format {
                            self.f.formats.push((format.clone(), value.ty.clone(), value.span));
                        }
                        Part::Value(value, format.as_deref().map(Arc::from))
                    }
                });
                ex(ExprKind::Interp(parts.collect()), Type::Str, span)
            }
            A::Name(name) => self.name(name, span, hint),
            A::Path(of, name) => self.path(of, name, span, hint),
            A::List(items) => {
                let (items, ty) = self.items(items.iter(), hint, |t| if let Type::List(t) = t { Some(t) } else { None });
                ex(ExprKind::List(items), list(ty), span)
            }
            A::Map(pairs) => {
                let keys = pairs.iter().map(|p| &p.0);
                let (keys, k) =
                    self.items(keys, hint.filter(|t| **t != Type::Json), |t| if let Type::Map(k, _) = t { Some(k) } else { None });
                let before = self.errors.len();
                let (values, v) = self.items(pairs.iter().map(|p| &p.1), hint, |t| if let Type::Map(_, v) = t { Some(v) } else { None });
                if hint.is_none()
                    && k == Type::Str
                    && self.errors[before..].iter().any(|d| d.code == "C023" && values.iter().any(|v| v.span == d.span))
                {
                    self.errors.truncate(before);
                    let msg =
                        "the values of a map have one type: write a record, {name: value}, or say that it is Json, as in let x: Json = ...";
                    self.error("C023", span, msg);
                }
                self.want(Want::Key, &k, span);
                self.twice(&keys);
                let ty = Type::Map(Box::new(k), Box::new(v));
                ex(ExprKind::Map(keys.into_iter().zip(values).collect()), ty, span)
            }
            A::Record { ty, fields, base } => self.record(ty.as_ref(), fields, base.as_deref(), hint, span),
            A::Tuple(items) => {
                let hints: Vec<Option<Type>> = match hint {
                    Some(Type::Tuple(types)) if types.len() == items.len() => types.iter().cloned().map(Some).collect(),
                    _ => vec![hint.filter(|t| **t == Type::Json).cloned(); items.len()],
                };
                let items = items.iter().zip(&hints).map(|(e, hint)| match hint {
                    Some(t) if *t != Type::Json => self.check(e, t),
                    hint => self.expr(e, hint.as_ref()),
                });
                let items: Vec<Expr> = items.collect();
                let ty = Type::Tuple(items.iter().map(|e| e.ty.clone()).collect());
                ex(ExprKind::Tuple(items), ty, span)
            }
            A::Range { from, to, inclusive } => {
                let from = Box::new(self.check(from, &Type::Int));
                let to = Box::new(self.check(to, &Type::Int));
                ex(ExprKind::Range { from, to, inclusive: *inclusive }, Type::Range, span)
            }
            A::Unary(UnOp::Not, e) => {
                let e = self.check(e, &Type::Bool);
                ex(ExprKind::Unary(UnOp::Not, Box::new(e)), Type::Bool, span)
            }
            A::Unary(UnOp::Neg, e) => {
                let e = self.expr(e, hint);
                if let Type::Var(_) = self.known(&e.ty) {
                    let ty = self.fresh();
                    return self.later(Job::Neg(e), ty, span);
                }
                self.negate(e, span)
            }
            A::Binary(op, l, r) => {
                let same = hint.filter(|t| arithmetic(*op) && matches!(t, Type::Float | Type::List(_)));
                let l = self.expr(l, same);
                let left = self.shallow(&l.ty);
                let r = self
                    .expr(r, same.or(Some(&left).filter(|t| matches!(t, Type::Record(_) | Type::Option(_) | Type::List(_) | Type::Json))));
                if matches!(op, BinOp::And | BinOp::Or) {
                    let (l, r) = (self.coerce(l, &Type::Bool), self.coerce(r, &Type::Bool));
                    return ex(ExprKind::Binary(*op, Box::new(l), Box::new(r)), Type::Bool, span);
                }
                self.binary_or_later(*op, l, r, span)
            }
            A::Call { func, types, args } => self.call(func, types, args, hint, span),
            A::Method { recv, name, types, args } => self.method(recv, name, types, args, hint, span),
            // `State.Open`, as in C# and TypeScript
            A::Field(e, name) if self.type_before(e).is_some() => {
                let of = self.type_before(e).unwrap_or_else(|| name.clone());
                self.path(&of, name, span, hint)
            }
            A::Field(e, name) => {
                let e = self.expr(e, None);
                if let Type::Var(_) = self.known(&e.ty) {
                    let ty = self.fresh();
                    return self.later(Job::Field(e, name.clone()), ty, span);
                }
                self.field(e, name, span)
            }
            A::TupleField(e, index) => {
                let e = self.expr(e, None);
                if let Type::Var(_) = self.known(&e.ty) {
                    let ty = self.fresh();
                    return self.later(Job::TupleField(e, *index), ty, span);
                }
                self.tuple_field(e, *index, span)
            }
            A::Index(e, index) => {
                let e = self.expr(e, None);
                if let Type::Var(_) = self.known(&e.ty) {
                    let index = self.expr(index, None);
                    if self.shallow(&index.ty) == Type::Range {
                        self.unify(&e.ty, &Type::Str);
                        return self.index(e, Arg::Done(index), span);
                    }
                    let ty = self.fresh();
                    return self.later(Job::Index(e, index), ty, span);
                }
                self.index(e, Arg::Ast(index), span)
            }
            A::Else(e, other) => {
                let e = self.expr(e, None);
                self.or_else(e, other, hint, span)
            }
            A::Named(name, value) => {
                let msg = format!("only functions of the program have names for their arguments: leave out {}:", name.text);
                self.error("C022", name.span, msg);
                self.expr(value, hint)
            }
            A::Propagate(e) => {
                let e = self.expr(e, None);
                let frame = self.frame();
                let may = frame.tries == 0 && frame.kind != Kind::Contract;
                if let Type::Var(_) = self.known(&e.ty) {
                    let ty = self.fresh();
                    return self.later(Job::Propagate(e, may), ty, span);
                }
                self.propagate(e, may, span)
            }
            // `{}` where a map is expected can only be an empty one.
            A::Block(b) if b.stmts.is_empty() && b.tail.is_none() && matches!(hint, Some(Type::Map(..) | Type::Json)) => {
                let ty = match hint {
                    Some(t @ Type::Map(..)) => t.clone(),
                    _ => Type::Map(Box::new(Type::Str), Box::new(Type::Json)),
                };
                ex(ExprKind::Map(vec![]), ty, span)
            }
            A::Block(b) => self.block(b, hint, discard),
            A::If { cond, then, other } => {
                let cond = Box::new(self.check(cond, &Type::Bool));
                let mut join = self.join(hint, discard);
                let mut parts = vec![self.branch(&mut join, |cx, hint, discard| cx.block(then, hint, discard))];
                let Some(other) = other else {
                    let Some(then) = self.no_else(parts.remove(0), &join, span) else { return bad(span) };
                    return ex(ExprKind::If(cond, Box::new(then), None), Type::Unit, span);
                };
                parts.push(self.branch(&mut join, |cx, hint, discard| cx.other(other, hint, discard)));
                let (parts, ty) = self.joined(join, parts);
                let mut parts = parts.into_iter();
                let then = Box::new(parts.next().unwrap_or_else(|| bad(span)));
                ex(ExprKind::If(cond, then, parts.next().map(Box::new)), ty, span)
            }
            A::IfLet { pat, value: written, then, other } => {
                let value = self.expr(written, None);
                let value = self.looked_at(written, value, std::iter::once(pat));
                let ty = self.known(&value.ty);
                let mut join = self.join(hint, discard);
                let mark = self.frame().locals.len();
                let whole = self.slot();
                let (pat, name) = match self.narrowed(pat, &ty) {
                    Some(n) => (n.pat.clone(), Some(n)),
                    None => (self.pattern(pat, &ty, false, true), None),
                };
                let mut parts = vec![self.branch(&mut join, |cx, hint, discard| cx.block(then, hint, discard))];
                self.frame().locals.truncate(mark);
                match other {
                    Some(other) => parts.push(self.branch(&mut join, |cx, hint, discard| cx.other(other, hint, discard))),
                    None => {
                        let Some(then) = self.no_else(parts.remove(0), &join, span) else { return bad(span) };
                        parts = vec![then, unit(span)];
                    }
                }
                let (mut parts, ty) = self.joined(join, parts);
                let Some(name) = name else {
                    let arms = [pat, Pat::Any].into_iter().zip(parts).map(|(pat, body)| Arm { pat, guard: None, body });
                    return ex(ExprKind::Match { value: Box::new(value), arms: arms.collect() }, ty, span);
                };
                let of = value.ty.clone();
                if let Some(then) = parts.first_mut() {
                    let body = std::mem::replace(then, unit(span));
                    *then = self.after_narrowing(&name, whole, &of, body);
                }
                let keep = ex(ExprKind::Let { pat: Pat::Bind(whole), value: Box::new(value) }, Type::Unit, span);
                let read = Box::new(ex(ExprKind::Local(whole), of, span));
                let arms = [pat, Pat::Any].into_iter().zip(parts).map(|(pat, body)| Arm { pat, guard: None, body });
                let turn = ex(ExprKind::Match { value: read, arms: arms.collect() }, ty.clone(), span);
                ex(ExprKind::Block { items: vec![keep, turn], value: true }, ty, span)
            }
            A::Match { value: written, arms } => {
                let value = self.expr(written, None);
                let value = self.looked_at(written, value, arms.iter().map(|a| &a.pat));
                let ty = self.known(&value.ty);
                let (whole, mut narrows, mut seen) = (self.slot(), false, HashSet::new());
                let mut join = self.join(hint, discard);
                let (mut heads, mut bodies, mut rows) = (vec![], vec![], vec![]);
                for arm in arms {
                    let mark = self.frame().locals.len();
                    let narrowed = self.narrowed(&arm.pat, &ty);
                    let (pat, name) = match narrowed {
                        Some(n) => (n.pat.clone(), Some(n)),
                        None => (self.pattern(&arm.pat, &ty, false, true), None),
                    };
                    let mut guard = arm.guard.as_ref().map(|g| self.check(g, &Type::Bool));
                    if guard.is_none() {
                        rows.push(pat.clone());
                    }
                    self.taken(&ty, &pat, guard.is_some(), &mut seen, arm.pat.span);
                    let mut body = self.branch(&mut join, |cx, hint, discard| cx.other(&arm.body, hint, discard));
                    if let Some(name) = name {
                        narrows = true;
                        guard = guard.map(|g| self.after_narrowing(&name, whole, &ty, g));
                        body = self.after_narrowing(&name, whole, &ty, body);
                    }
                    bodies.push(body);
                    heads.push((pat, guard));
                    self.frame().locals.truncate(mark);
                }
                if ty != Type::Never {
                    self.f.matches.push((ty, rows, span, true));
                }
                let (bodies, ty) = if arms.is_empty() { (vec![], Type::Never) } else { self.joined(join, bodies) };
                let arms = heads.into_iter().zip(bodies).map(|((pat, guard), body)| Arm { pat, guard, body });
                if !narrows {
                    return ex(ExprKind::Match { value: Box::new(value), arms: arms.collect() }, ty, span);
                }
                let of = value.ty.clone();
                let keep = ex(ExprKind::Let { pat: Pat::Bind(whole), value: Box::new(value) }, Type::Unit, span);
                let read = ex(ExprKind::Local(whole), of, span);
                let turn = ex(ExprKind::Match { value: Box::new(read), arms: arms.collect() }, ty.clone(), span);
                ex(ExprKind::Block { items: vec![keep, turn], value: true }, ty, span)
            }
            A::While { cond, body } => {
                let cond = self.check(cond, &Type::Bool);
                let (body, _) = self.pass(Loop { label, word: "while", ..Loop::default() }, body);
                ex(ExprKind::While(Box::new(cond), Box::new(body)), Type::Unit, span)
            }
            // `loop { match value { pat => body, _ => break } }`
            A::WhileLet { pat, value, body } => {
                // For the program the value is outside of this loop, like the condition of a `while`.
                self.frame().loops.push(Loop { hidden: true, ..Loop::default() });
                let value = Box::new(self.expr(value, None));
                self.frame().loops.pop();
                let ty = self.known(&value.ty);
                let mark = self.frame().locals.len();
                let pat = self.pattern(pat, &ty, false, true);
                let (body, _) = self.pass(Loop { label, word: "while", ..Loop::default() }, body);
                self.frame().locals.truncate(mark);
                let ends = ex(ExprKind::Break(0), Type::Never, span);
                let arms = [(pat, body), (Pat::Any, ends)].map(|(pat, body)| Arm { pat, guard: None, body });
                let turn = ex(ExprKind::Match { value, arms: arms.into() }, Type::Unit, span);
                let forever = cst(Value::Bool(true), Type::Bool, span);
                ex(ExprKind::While(Box::new(forever), Box::new(turn)), Type::Unit, span)
            }
            A::Loop(body) => {
                let join = Some(self.join(hint, discard));
                let (body, around) = self.pass(Loop { label, word: "loop", join, ..Loop::default() }, body);
                let forever = Box::new(cst(Value::Bool(true), Type::Bool, span));
                let turns = move |ty| ex(ExprKind::While(forever, Box::new(body)), ty, span);
                match around.join {
                    Some(join) if !around.values.is_empty() => self.given(join, around.values, turns, span),
                    _ => turns(if around.stops { Type::Unit } else { Type::Never }),
                }
            }
            A::For { pat, iter, body } => {
                let iter = self.expr(iter, None);
                let (iter, item) = if let Type::Var(_) = self.known(&iter.ty) {
                    let (item, at) = (self.fresh(), iter.span);
                    (self.later(Job::Each(iter), item.clone(), at), item)
                } else {
                    self.each(iter)
                };
                let mark = self.frame().locals.len();
                let pat = self.pattern(pat, &item, false, false);
                self.frame().locals[mark..].iter_mut().for_each(|local| local.item = true);
                let (body, _) = self.pass(Loop { label, word: "for", ..Loop::default() }, body);
                self.frame().locals.truncate(mark);
                ex(ExprKind::For { pat, iter: Box::new(iter), body: Box::new(body) }, Type::Unit, span)
            }
            A::Label(name, inner) => {
                self.label = Some(name.text.clone());
                self.discard = discard;
                // The value stands where the label begins, as in the tree of the program.
                Expr { span, ..self.expr(inner, hint) }
            }
            A::Break(label, value) => {
                let Some(depth) = self.target("break", label.as_ref(), span) else { return bad(span) };
                self.leave_with(depth, value.as_deref(), span)
            }
            A::Continue(label) => {
                let Some(depth) = self.target("continue", label.as_ref(), span) else { return bad(span) };
                ex(ExprKind::Continue(depth as u32), Type::Never, span)
            }
            A::Return(value) => {
                let frame = self.frame();
                let (kind, id) = (frame.kind, frame.id);
                if matches!(kind, Kind::Const | Kind::Contract) {
                    self.error("C050", span, "return is not inside of a function");
                    return bad(span);
                }
                let ret = self.f.rets[id].clone();
                let value = match value {
                    Some(value) => Some(Box::new(self.check(value, &ret))),
                    None => {
                        self.coerce(unit(span), &ret);
                        None
                    }
                };
                ex(ExprKind::Return(value), Type::Never, span)
            }
            A::Lambda { params, body } => self.lambda(params, body, hint, span),
            A::Assign { op, place, value } => self.assign(*op, place, value, span),
            A::Try(body) => {
                let inside = match hint {
                    Some(Type::Result(t, _)) => Some(&**t),
                    _ => None,
                };
                self.frame().tries += 1;
                let mut body = self.block(body, inside, false);
                self.frame().tries -= 1;
                if let Some(t) = inside {
                    body = self.coerce(body, t);
                }
                let ty = if self.shallow(&body.ty) == Type::Never { self.fresh() } else { body.ty.clone() };
                ex(ExprKind::Try(Box::new(body)), Type::Result(Box::new(ty), Box::new(Type::Str)), span)
            }
            A::Assert { cond, msg } => {
                let text = Arc::from(self.text(cond.span));
                let cond = Box::new(self.check(cond, &Type::Bool));
                let msg = msg.as_ref().map(|m| Box::new(self.check(m, &Type::Str)));
                ex(ExprKind::Assert { cond, msg, text }, Type::Unit, span)
            }
        }
    }

    /// The body of an `else` or of an arm: its last value may be left out like that of a statement.
    fn other(&mut self, e: &ast::Expr, hint: Option<&Type>, discard: bool) -> Expr {
        self.discard = discard;
        let e = self.expr(e, hint);
        self.discard = false;
        e
    }

    /// A loop body, and what is known about the loop after it.
    fn pass(&mut self, around: Loop, body: &Block) -> (Expr, Loop) {
        self.frame().loops.push(around);
        let body = self.block(body, None, true);
        let around = self.frame().loops.pop().unwrap_or_default();
        (self.dropped(body), around)
    }

    /// `break` out of the loop with this many loops inside of it, and the value that it gives to that one.
    fn leave_with(&mut self, depth: usize, value: Option<&ast::Expr>, span: Span) -> Expr {
        let leaves = ex(ExprKind::Break(depth as u32), Type::Never, span);
        let at = self.frame().loops.len() - 1 - depth;
        let around = &self.frame().loops[at];
        let (word, join) = (around.word, around.join.clone());
        let Some(mut join) = join else {
            let Some(value) = value else { return leaves };
            let msg = format!("only a loop gets a value from break, and this is a {word}: put it in a variable before");
            self.error("C050", value.span, msg);
            return bad(span);
        };
        let given = self.branch(&mut join, |cx, hint, discard| match value {
            Some(value) => cx.other(value, hint, discard),
            None => unit(span),
        });
        let ends = self.shallow(&given.ty) != Type::Never;
        let hole = self.f.holes.len() as u32;
        let around = &mut self.frame().loops[at];
        around.stops |= ends;
        if join.discard {
            return if ends { after(given, leaves) } else { given };
        }
        // The values inside of this one were first.
        if let Some(mine) = around.join.as_mut().filter(|mine| mine.seen.is_none()) {
            mine.seen = join.seen;
        }
        around.values.push((hole, given, depth as u32));
        self.f.holes.push(None);
        ex(ExprKind::Local(HOLE | hole), Type::Never, span)
    }

    /// A `loop` whose value is used. It becomes a variable that is None until a `break` puts the value there.
    fn given(&mut self, join: Join, values: Vec<(u32, Expr, u32)>, turns: impl FnOnce(Type) -> Expr, span: Span) -> Expr {
        let places: Vec<(u32, u32)> = values.iter().map(|(hole, _, depth)| (*hole, *depth)).collect();
        let (values, ty) = self.joined(join, values.into_iter().map(|(_, value, _)| value).collect());
        let ty = self.shallow(&ty);
        let slot = if matches!(ty, Type::Unit | Type::Never) { None } else { Some(self.slot()) };
        // These have no text of their own.
        let nowhere = Span { start: span.start, end: span.start };
        for ((hole, depth), value) in places.into_iter().zip(values) {
            let leaves = ex(ExprKind::Break(depth), Type::Never, value.span);
            let filled = match slot {
                _ if self.shallow(&value.ty) == Type::Never => value,
                None => after(value, leaves),
                Some(slot) => {
                    let place = Place { slot, path: vec![], span: nowhere, before: vec![] };
                    let value = Box::new(ex(ExprKind::Variant(1, vec![value]), option(ty.clone()), nowhere));
                    after(ex(ExprKind::Assign { place, op: None, value }, Type::Unit, nowhere), leaves)
                }
            };
            self.f.holes[hole as usize] = Some(filled);
        }
        let Some(slot) = slot else { return turns(ty) };
        let none = Box::new(ex(ExprKind::Variant(0, vec![]), option(ty.clone()), nowhere));
        let start = ex(ExprKind::Let { pat: Pat::Bind(slot), value: none }, Type::Unit, nowhere);
        let found = Box::new(ex(ExprKind::Local(slot), option(ty.clone()), nowhere));
        let end = ex(ExprKind::Propagate { value: found, leaves: false }, ty.clone(), span);
        ex(ExprKind::Block { items: vec![start, turns(Type::Unit), end], value: true }, ty, span)
    }

    /// How many loops `break` or `continue` leaves before the one that it means.
    fn target(&mut self, word: &str, label: Option<&ast::Name>, span: Span) -> Option<usize> {
        let loops: &[Loop] = self.f.frames.last().map_or(&[], |f| &f.loops);
        let seen = || loops.iter().rev().enumerate().filter(|(_, l)| !l.hidden);
        let Some(name) = label else {
            let found = seen().next().map(|(depth, _)| depth);
            if found.is_none() {
                self.error("C050", span, format!("{word} is not inside of a loop"));
            }
            return found;
        };
        let is = |l: &Loop| l.label.as_deref() == Some(&name.text);
        if let Some((depth, _)) = seen().find(|(_, l)| is(l)) {
            return Some(depth);
        }
        let quoted = format!("'{}", name.text);
        if self.f.frames.iter().any(|f| f.loops.iter().any(is)) {
            let msg = format!("{word} cannot leave the function that it is in, and {quoted} is a loop around that one");
            self.error("C050", span, msg);
            return None;
        }
        let labels: Vec<&str> = seen().filter_map(|(_, l)| l.label.as_deref()).collect();
        let mut diag = Diag::new("C010", name.span, format!("no loop {quoted} around this"));
        if let Some(near) = closest(&name.text, labels.iter().copied()) {
            diag.msg.push_str(&format!(", did you mean '{near}?"));
            diag = diag.fix(name.span, format!("'{near}"));
        } else if !labels.is_empty() {
            let mut all: Vec<String> = labels.iter().map(|l| format!("'{l}")).collect();
            all.dedup();
            diag.msg.push_str(&format!(", only {}", all.join(", ")));
        }
        if self.unknown.insert(quoted) {
            self.errors.push(diag);
        }
        None
    }

    /// The only branch of an `if`. Nothing when it gives a value that would be missing without it.
    fn no_else(&mut self, then: Expr, join: &Join, span: Span) -> Option<Expr> {
        let ty = self.shallow(&then.ty);
        if !join.discard && !matches!(ty, Type::Unit | Type::Never | Type::Var(_)) {
            let ty = self.full(&ty);
            self.error("C023", span, format!("this if gives {ty}, and nothing when its condition is false: add an else"));
            return None;
        }
        Some(self.dropped(then))
    }

    /// Runs an expression only for what it does.
    pub fn dropped(&mut self, e: Expr) -> Expr {
        if matches!(self.shallow(&e.ty), Type::Unit | Type::Never) {
            return e;
        }
        let span = e.span;
        ex(ExprKind::Block { items: vec![e], value: false }, Type::Unit, span)
    }

    // ---- several values of one type ----

    fn join(&mut self, hint: Option<&Type>, discard: bool) -> Join {
        let json = hint == Some(&Type::Json);
        let want = hint.filter(|t| !json && !(discard && **t == Type::Unit)).cloned();
        Join { want, json, seen: None, discard }
    }

    fn branch(&mut self, join: &mut Join, make: impl FnOnce(&mut Self, Option<&Type>, bool) -> Expr) -> Expr {
        if join.discard {
            let e = make(self, None, true);
            return self.dropped(e);
        }
        if let Some(want) = &join.want {
            let e = make(self, Some(want), false);
            return self.coerce(e, want);
        }
        let seen = join.seen.as_ref().filter(|t| !self.extends(t));
        let hint = if join.json { Some(&Type::Json) } else { seen };
        let e = make(self, hint, false);
        let ty = self.shallow(&e.ty);
        // Int and Range may still become Float and a list, so they say nothing about the next value.
        if join.seen.is_none() && !matches!(ty, Type::Never | Type::Int | Type::Range | Type::Var(_)) {
            join.seen = Some(ty);
        }
        e
    }

    /// Decides the one type of all items at once, so an open type beside an Int is Int from here on, and `|b, a: Int| [b, a]` does not take a
    /// Float for `b`. To wait until the end instead would change what programs give, without a message:
    /// `let f = |a| { let v = [a, 1]; let x: Float = a; a / 2 }; f(7)` is 3, and would be 3.5, because `x` would make a Float of the open `a`.
    fn joined(&mut self, join: Join, items: Vec<Expr>) -> (Vec<Expr>, Type) {
        if items.iter().any(|e| matches!(self.shallow(&e.ty), Type::Var(_))) {
            self.solve();
        }
        let types: Vec<Type> = items.iter().map(|e| self.shallow(&e.ty)).filter(|t| *t != Type::Never).collect();
        if join.discard {
            let ty = if types.is_empty() && !items.is_empty() { Type::Never } else { Type::Unit };
            return (items, ty);
        }
        if let Some(want) = join.want {
            let ty = if types.is_empty() && !items.is_empty() { Type::Never } else { want };
            return (items, ty);
        }
        let Some(first) = types.first() else { return (items, Type::Never) };
        if let Some(target) = self.common_class(&types, items[0].span) {
            return (items.into_iter().map(|e| self.coerce(e, &target)).collect(), target);
        }
        let number = |t: &Type| matches!(t, Type::Int | Type::Float | Type::Var(_));
        let mut target = if types.contains(&Type::Json) {
            Type::Json
        } else if types.contains(&Type::Float) && types.iter().all(number) {
            Type::Float
        } else {
            let pick = types.iter().find(|t| matches!(t, Type::List(_)) && *first == Type::Range);
            pick.or(types.iter().find(|t| !matches!(t, Type::Var(_)))).unwrap_or(first).clone()
        };
        if join.json {
            let mark = self.mark();
            if !types.iter().all(|t| self.unify(t, &target)) {
                self.back(mark);
                target = Type::Json;
            }
        }
        (items.into_iter().map(|e| self.coerce(e, &target)).collect(), target)
    }

    /// The items of a literal, and their type.
    fn items<'e>(
        &mut self,
        items: impl Iterator<Item = &'e ast::Expr>,
        hint: Option<&Type>,
        inside: impl Fn(&Type) -> Option<&Type>,
    ) -> (Vec<Expr>, Type) {
        let hint = match hint {
            Some(Type::Json) => Some(Type::Json),
            Some(t) => inside(t).map(|t| self.shallow(t)).filter(|t| !matches!(t, Type::Var(_) | Type::Never)),
            None => None,
        };
        let mut join = Join { json: hint == Some(Type::Json), want: hint.filter(|t| *t != Type::Json), seen: None, discard: false };
        let out: Vec<Expr> = items.map(|e| self.branch(&mut join, |cx, hint, _| cx.expr(e, hint))).collect();
        let want = join.want.clone();
        let (out, ty) = self.joined(join, out);
        let ty = match (ty, want) {
            (Type::Never, Some(want)) => want,
            (Type::Never, None) => self.fresh(),
            (ty, _) => ty,
        };
        (out, ty)
    }

    /// `min(a, b)`: both become one type.
    pub fn pair(&mut self, items: Vec<Expr>) -> (Vec<Expr>, Type) {
        self.joined(Join { want: None, json: false, seen: None, discard: false }, items)
    }

    // ---- blocks ----

    pub fn block(&mut self, b: &Block, hint: Option<&Type>, discard: bool) -> Expr {
        let mark = self.frame().locals.len();
        let mut items = vec![];
        let mut ends = false;
        for stmt in &b.stmts {
            let item = match stmt {
                Stmt::Let { pat, mutable, ty, value, span } => {
                    let (value, ty) = match ty {
                        Some(ty) => {
                            let ty = self.type_of(ty, true);
                            (self.check(value, &ty), ty)
                        }
                        None => {
                            let outer = self.binding.clone();
                            if let (A::Lambda { .. }, PatKind::Bind(name)) = (&value.kind, &pat.kind) {
                                self.binding = Some(name.clone());
                            }
                            let value = self.expr(value, None);
                            self.binding = outer;
                            let ty = value.ty.clone();
                            (value, ty)
                        }
                    };
                    ends |= self.shallow(&value.ty) == Type::Never;
                    let pat = self.pattern(pat, &ty, *mutable, false);
                    ex(ExprKind::Let { pat, value: Box::new(value) }, Type::Unit, *span)
                }
                Stmt::Expr(e) => {
                    self.discard = true;
                    let item = self.expr(e, None);
                    self.discard = false;
                    self.unused(e, &item);
                    ends |= self.shallow(&item.ty) == Type::Never;
                    item
                }
            };
            items.push(item);
        }
        let tail = b.tail.as_ref().map(|t| self.other(t, hint, discard));
        self.frame().locals.truncate(mark);
        match tail {
            Some(tail) if items.is_empty() => tail,
            Some(tail) => {
                let ty = if ends { Type::Never } else { tail.ty.clone() };
                items.push(tail);
                ex(ExprKind::Block { items, value: true }, ty, b.span)
            }
            None => {
                let ty = if ends { Type::Never } else { Type::Unit };
                ex(ExprKind::Block { items, value: false }, ty, b.span)
            }
        }
    }

    /// `xs.sort();` changes nothing here, and somebody who writes it thinks that it does.
    fn unused(&mut self, source: &ast::Expr, e: &Expr) {
        let ExprKind::Builtin { id, change: None, .. } = &e.kind else { return };
        let b = &tanda_core::builtins::ALL[*id as usize];
        let sig = crate::signature(*id);
        let gives_same = sig.params.first() == Some(&sig.result) && b.name.contains('.');
        let A::Method { recv, name, .. } = &source.kind else { return };
        if !gives_same || b.effect != tanda_core::Effect::None {
            return;
        }
        let (place, whole) = (self.text(recv.span).to_string(), self.text(source.span).to_string());
        let mut diag = Diag::new(
            "C023",
            source.span,
            format!(".{}() gives back a new value and changes nothing, and this value is not used", name.text),
        );
        if is_place(recv) && !place.is_empty() {
            diag.msg.push_str(&format!(": write {place} = {whole}"));
            diag.fix = Some(Fix { span: source.span, text: format!("{place} = {whole}") });
        }
        self.errors.push(diag);
    }

    // ---- names ----

    fn name(&mut self, name: &str, span: Span, hint: Option<&Type>) -> Expr {
        if let Some(found) = self.find(name) {
            return ex(ExprKind::Local(found.local.slot), found.local.ty, span);
        }
        if let Some((value, ty)) = self.constant(name, span) {
            return cst(value, ty, span);
        }
        // A function that makes a class gives the class itself, which may be more than its record.
        if let Some(class) = self.classes.get(name).filter(|c| c.open) {
            let count = class.params.len();
            return self.wrapped(A::Name(name.into()), count, hint, span);
        }
        if let Some(&index) = self.funcs.get(name) {
            if !self.sigs[index as usize].generics.is_empty() {
                let (used, params, result) = self.use_generic(index, vec![], span);
                let (count, ty) = (params.len(), Type::Fn(params, Box::new(result)));
                if hint.is_none_or(|h| self.try_unify(&ty, h)) {
                    self.f.touch.call(index, span);
                    return ex(ExprKind::FuncRef(used), ty, span);
                }
                self.f.uses.pop();
                return self.wrapped(A::Name(name.into()), count, hint, span);
            }
            let sig = &self.sigs[index as usize];
            let ty = Type::Fn(sig.params.iter().map(|p| p.1.clone()).collect(), Box::new(sig.result.clone()));
            let count = sig.params.len();
            if hint.is_none_or(|h| self.try_unify(&ty, h)) {
                self.f.touch.call(index, span);
                return ex(ExprKind::FuncRef(index), ty, span);
            }
            return self.wrapped(A::Name(name.into()), count, hint, span);
        }
        if let Some(&index) = self.externs.get(name) {
            let what = self.foreign[index as usize].what.clone();
            if what.params.contains(&tanda_core::CType::Out) {
                self.error("C030", span, format!("{name} writes into its argument, so it can only be called, as {name}(...)"));
                return bad(span);
            }
            return self.wrapped(A::Name(name.into()), what.params.len(), hint, span);
        }
        if name == "None" {
            return ex(ExprKind::Variant(0, vec![]), option(self.fresh()), span);
        }
        if matches!(name, "Some" | "Ok" | "Err") {
            return self.wrapped(A::Name(name.into()), 1, hint, span);
        }
        if let Some(id) = crate::builtin(name).filter(|_| !name.contains('.')) {
            return self.wrapped(A::Name(name.into()), crate::signature(id).params.len(), hint, span);
        }
        if let Some(of) = self.enum_of_case(name, hint) {
            let at = |text: &str| Name { text: text.into(), span };
            return self.path(&at(&of), &at(name), span, hint);
        }
        self.no_name(name, span);
        bad(span)
    }

    /// The same key written twice would leave one of the values out without a word.
    fn twice(&mut self, keys: &[Expr]) {
        let mut seen = HashSet::new();
        for key in keys {
            // A Float cannot be a key at all, and that is said already.
            if let (ExprKind::Const(value), false) = (&key.kind, key.ty == Type::Float) {
                if !seen.insert(Key(value.clone())) {
                    let text = self.text(key.span).to_string();
                    self.error("C011", key.span, format!("the key {text} is there twice"));
                }
            }
        }
    }

    fn no_name(&mut self, name: &str, span: Span) {
        if let Some(hint) = habits::name(name) {
            self.unknown("C010", &format!("no name \"{name}\""), name, span, &[], hint);
            return;
        }
        let mut names: Vec<String> = self.f.frames.iter().flat_map(|f| f.locals.iter().map(|l| l.name.clone())).collect();
        names.extend(self.const_names());
        names.extend(self.funcs.keys().chain(self.externs.keys()).map(|n| n.to_string()));
        names.extend(tanda_core::builtins::ALL.iter().map(|b| b.name.to_string()).filter(|n| !n.contains('.') && !is_mathematics(name)));
        names.retain(|other| !other.ends_with('^') && mistaken(name, other));
        names.sort();
        names.dedup();
        let cases = self.paths_of_case(name);
        if !cases.is_empty() {
            if self.errors.iter().all(|d| d.span != span) {
                let diag = Diag::new("C010", span, format!("{name} is a case of several enums: write {}", cases.join(" or ")));
                self.errors.push(diag);
            }
            return;
        }
        let hint = match name {
            "null" | "nullptr" | "NULL" if !self.externs.is_empty() => "the null of a library is Ptr::NULL",
            "null" | "nil" | "undefined" | "NULL" => "there is no null, what may be missing is an Option: None",
            "self" | "this" => "there are no methods in structs: write a function, x.f(y) calls f(x, y)",
            _ if self.names_type(name) => "this is a type and not a value",
            _ if !self.f.frames.first().is_some_and(|f| f.kind == Kind::Main) => {
                "functions do not see the variables of the top level: pass it as an argument, or make it a const"
            }
            _ => "",
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.unknown("C010", &format!("no name \"{name}\""), name, span, &names, hint);
    }

    /// A function by its name where a value is expected: `xs.map(str)` is `xs.map(|x| str(x))`.
    pub fn wrapped(&mut self, func: A, count: usize, hint: Option<&Type>, span: Span) -> Expr {
        let node = |kind| ast::Expr { kind, span };
        let names: Vec<String> = (0..count).map(|i| format!("argument {}", i + 1)).collect();
        let args = names.iter().map(|n| node(A::Name(n.clone()))).collect();
        let params = names.iter().map(|n| (ast::Pat { kind: PatKind::Bind(n.clone()), span }, None)).collect::<Vec<_>>();
        let body = node(A::Call { func: Box::new(node(func)), types: vec![], args });
        self.lambda(&params, &body, hint, span)
    }

    fn path(&mut self, of: &Name, name: &Name, span: Span, hint: Option<&Type>) -> Expr {
        let number = crate::typing::plain_type(&of.text);
        let constant = match (number, name.text.as_str()) {
            (Some(Type::Int), "MAX") => Some((Value::Int(i64::MAX), Type::Int)),
            (Some(Type::Int), "MIN") => Some((Value::Int(i64::MIN), Type::Int)),
            (Some(Type::Float), "MAX") => Some((Value::Float(f64::MAX), Type::Float)),
            (Some(Type::Float), "MIN") => Some((Value::Float(f64::MIN), Type::Float)),
            (Some(Type::Float), "INFINITY") => Some((Value::Float(f64::INFINITY), Type::Float)),
            (Some(Type::Ptr), "NULL") => Some((Value::Ptr(0), Type::Ptr)),
            _ => None,
        };
        if let Some((value, ty)) = constant {
            return cst(value, ty, span);
        }
        if let Some(count) = self.path_arity(of, name) {
            if count > 0 {
                return self.wrapped(A::Path(of.clone(), name.clone()), count, hint, span);
            }
        }
        self.call_path(of, name, vec![], hint, span)
    }

    // ---- fields and indexes ----

    fn walk_field(&mut self, ty: &Type, name: &Name) -> Option<(Walk, Type)> {
        let problem = match ty {
            Type::Never => return None,
            Type::Record(shape) => {
                if let Some(i) = shape.index(&name.text) {
                    if self.private_use(ty, &name.text, name.span) {
                        return None;
                    }
                    return Some((Walk::Field(i as u32), shape.fields[i].1.clone()));
                }
                let names: Vec<&str> = shape.fields.iter().map(|(n, _)| &**n).collect();
                let hint = format!("it has {}", names.join(", "));
                self.unknown("C020", &format!("{ty} has no field \"{}\"", name.text), &name.text, name.span, &names, &hint);
                return None;
            }
            Type::Json => return Some((Walk::Json(Arc::from(&*name.text)), Type::Json)),
            Type::Enum(of) if of.name.ends_with('!') && !self.has_method(ty, &name.text) && self.method_of(ty, &name.text).is_none() => {
                return self.class_field(of, name);
            }
            Type::Option(t) | Type::Result(t, _) if matches!(self.shallow(t), Type::Record(_) | Type::Json) => {
                format!("take the {} out first with ? or .or(...)", self.full(t))
            }
            Type::List(t) if matches!(self.shallow(t), Type::Record(_) | Type::Json) => {
                format!("its items may have it, as in .map(|x| x.{})", name.text)
            }
            Type::Tuple(_) => "the parts of a tuple are .0, .1 and so on".to_string(),
            _ if self.has_method(ty, &name.text) || self.method_of(ty, &name.text).is_some() => {
                format!("it is a method: write {}()", name.text)
            }
            Type::Own(own) if own.faces.iter().any(|f| f.name.ends_with('!')) => {
                let class = own.faces.iter().find(|f| f.name.ends_with('!')).map_or("", |f| f.name.trim_end_matches('!'));
                format!("a class as a bound gives its methods: for a field, write the type {class} instead of {}", own.name)
            }
            Type::Map(k, _) if **k == Type::Str => format!("write [\"{}\"] for a key of a map", name.text),
            _ => String::new(),
        };
        let ty = self.full(ty);
        let mut diag = Diag::new("C020", name.span, format!("{ty} has no field \"{}\"", name.text));
        if !problem.is_empty() {
            diag.msg.push_str(&format!(": {problem}"));
        }
        let dot = name.span.start.saturating_sub(1);
        if problem.starts_with("write [") && self.source.as_bytes().get(dot as usize) == Some(&b'.') {
            diag = diag.fix(Span { start: dot, end: name.span.end }, format!("[\"{}\"]", name.text));
        }
        if problem.starts_with("it is a method") {
            diag = diag.fix(name.span, format!("{}()", name.text));
        }
        self.errors.push(diag);
        None
    }

    pub fn field(&mut self, e: Expr, name: &Name, span: Span) -> Expr {
        let ty = self.shallow(&e.ty);
        if ty == Type::Never {
            return e;
        }
        match self.walk_field(&ty, name) {
            Some((walk, ty)) => walk.on(e, ty, span),
            None => bad(span),
        }
    }

    fn walk_tuple(&mut self, ty: &Type, index: u32, span: Span) -> Option<(Walk, Type)> {
        match ty {
            Type::Never => {}
            Type::Tuple(items) if (index as usize) < items.len() => return Some((Walk::Field(index), items[index as usize].clone())),
            _ => {
                let ty = self.full(ty);
                let hint = match &ty {
                    Type::Option(t) | Type::Result(t, _) if matches!(**t, Type::Tuple(_)) => {
                        ": take the value out first with ? or .or(...)"
                    }
                    _ => "",
                };
                self.error("C020", span, format!("{ty} has no part .{index}{hint}"));
            }
        }
        None
    }

    pub fn tuple_field(&mut self, e: Expr, index: u32, span: Span) -> Expr {
        let ty = self.shallow(&e.ty);
        if ty == Type::Never {
            return e;
        }
        match self.walk_tuple(&ty, index, span) {
            Some((walk, ty)) => walk.on(e, ty, span),
            None => bad(span),
        }
    }

    /// `of` is not a Range and the index is not one either.
    fn walk_index(&mut self, of: &Type, index: Arg, span: Span) -> Option<(Walk, Type)> {
        match of {
            Type::List(item) => {
                let index = self.arg(index, &Type::Int);
                Some((Walk::Index(index), (**item).clone()))
            }
            Type::Map(k, v) => {
                let index = self.arg(index, k);
                Some((Walk::Index(index), (**v).clone()))
            }
            Type::Json => {
                let index = self.value(index);
                let ty = self.known(&index.ty);
                match ty {
                    Type::Int | Type::Str | Type::Never => return Some((Walk::Index(index), Type::Json)),
                    Type::Json => self.error("C023", index.span, "expected Int or Str, found Json: write .int() or .str() after it"),
                    _ => {
                        let ty = self.full(&ty);
                        self.error("C023", index.span, format!("expected Int or Str as an index of Json, found {ty}"));
                    }
                }
                None
            }
            Type::Never => {
                self.value(index);
                None
            }
            _ => {
                let index = self.value(index);
                let hint = match (of, &index.kind) {
                    (Type::Str, _) => ": write s[i..i+1] or s.chars()[i]".to_string(),
                    (Type::Bytes, _) => ": write b.get(i), or b[i..j] for a part".to_string(),
                    (Type::Tuple(_), ExprKind::Const(Value::Int(i))) => format!(": write .{i}"),
                    (Type::Record(_), ExprKind::Const(Value::Str(s))) => format!(": write .{s}"),
                    (Type::Option(_) | Type::Result(..), _) => ": take the value out first with ? or .or(...)".to_string(),
                    _ => String::new(),
                };
                let of = self.full(of);
                self.error("C023", span, format!("{of} has no index{hint}"));
                None
            }
        }
    }

    pub fn index(&mut self, e: Expr, index: Arg, span: Span) -> Expr {
        let mut e = e;
        if self.shallow(&e.ty) == Type::Range {
            e = self.coerce(e, &list(Type::Int));
        }
        let of = self.shallow(&e.ty);
        if of == Type::Never {
            self.value(index);
            return e;
        }
        let index = match index {
            Arg::Ast(a) => match &a.kind {
                // The parser writes `xs[2..]` as a range up to the largest number.
                A::Range { from, to, .. } if matches!(to.kind, A::Int(i64::MAX)) => {
                    return self.rest(e, from, a.span, span);
                }
                // The key of a map gets the hint of its type.
                _ if matches!(of, Type::Map(..)) => Arg::Ast(a),
                _ => Arg::Done(self.expr(a, None)),
            },
            done => done,
        };
        if let Arg::Done(i) = &index {
            if self.known(&i.ty) == Type::Range {
                if matches!(of, Type::List(_) | Type::Str | Type::Bytes) {
                    let i = self.value(index);
                    return ex(ExprKind::Slice(Box::new(e), Box::new(i)), of, span);
                }
                if !matches!(of, Type::Never | Type::Map(..)) {
                    let hint = if of == Type::Json { ": write .list() or .str() after it" } else { "" };
                    let of = self.full(&of);
                    self.error("C023", span, format!("{of} cannot be cut with a range{hint}"));
                    return bad(span);
                }
            }
        }
        match self.walk_index(&of, index, span) {
            Some((walk, ty)) => walk.on(e, ty, span),
            None => bad(span),
        }
    }

    /// `xs[2..]`: up to the length of the value, which is evaluated once.
    fn rest(&mut self, e: Expr, from: &ast::Expr, at: Span, span: Span) -> Expr {
        let of = self.shallow(&e.ty);
        let from = self.check(from, &Type::Int);
        let len = match of {
            Type::List(_) => "list.len",
            Type::Str => "str.len",
            Type::Bytes => "bytes.len",
            _ => {
                let of = self.full(&of);
                self.error("C023", span, format!("{of} cannot be cut with a range"));
                return bad(span);
            }
        };
        let Some(id) = crate::builtin(len) else { return bad(span) };
        let slot = self.slot();
        let whole = || ex(ExprKind::Local(slot), of.clone(), span);
        let to = ex(ExprKind::Builtin { id, types: vec![], change: None, args: vec![whole()] }, Type::Int, at);
        let range = ex(ExprKind::Range { from: Box::new(from), to: Box::new(to), inclusive: false }, Type::Range, at);
        let cut = ex(ExprKind::Slice(Box::new(whole()), Box::new(range)), of.clone(), span);
        let keep = ex(ExprKind::Let { pat: Pat::Bind(slot), value: Box::new(e) }, Type::Unit, span);
        ex(ExprKind::Block { items: vec![keep, cut], value: true }, of, span)
    }

    pub fn propagate(&mut self, e: Expr, may: bool, span: Span) -> Expr {
        let ty = match self.shallow(&e.ty) {
            Type::Option(t) => *t,
            whole @ Type::Result(..) => {
                if may {
                    self.f.leaving.push((self.f.at, whole.clone(), span));
                }
                match whole {
                    Type::Result(t, _) => *t,
                    other => other,
                }
            }
            // A builtin that fails stops the program by itself, so there is nothing to do.
            _ => return e,
        };
        ex(ExprKind::Propagate { value: Box::new(e), leaves: may }, ty, span)
    }

    /// `e ?? other`: what is in an Option or a Result, or the other value, which is only looked at when it is needed
    fn or_else(&mut self, e: Expr, other: &ast::Expr, hint: Option<&Type>, span: Span) -> Expr {
        let ty = self.known(&e.ty);
        let (index, inner) = match &ty {
            Type::Option(t) => (1, (**t).clone()),
            Type::Result(t, _) => (0, (**t).clone()),
            Type::Never => {
                self.expr(other, None);
                return e;
            }
            _ => {
                let shown = self.full(&ty);
                let msg = match ty {
                    Type::Json => "?? takes an Option, and this is Json: write j.get(\"name\") ?? other".to_string(),
                    _ => format!("{shown} always has a value, so ?? has nothing to do here. It reaches as far as ||: (x ?? 0) + 1"),
                };
                self.error("C023", e.span, msg);
                self.expr(other, None);
                return bad(span);
            }
        };
        let wanted = self.shallow(&inner);
        let other = self.expr(other, if let Type::Var(_) = wanted { hint } else { Some(&wanted) });
        let slot = self.slot();
        let value = ex(ExprKind::Local(slot), inner.clone(), e.span);
        // `a ?? b` where `b` may be missing too
        let still_open = matches!(self.shallow(&other.ty), Type::Option(_)) && !matches!(wanted, Type::Option(_) | Type::Var(_));
        let (found, other, ty) = match still_open {
            true => {
                let whole = option(inner);
                (ex(ExprKind::Variant(1, vec![value]), whole.clone(), e.span), self.coerce(other, &whole), whole)
            }
            false => (value, self.coerce(other, &inner), inner),
        };
        let found = Arm { pat: Pat::Variant(index, vec![Pat::Bind(slot)]), guard: None, body: found };
        let arms = vec![found, Arm { pat: Pat::Any, guard: None, body: other }];
        ex(ExprKind::Match { value: Box::new(e), arms }, ty, span)
    }

    /// The type that stands where a value is expected: `State` in `State.Open`
    pub fn type_before(&self, e: &ast::Expr) -> Option<Name> {
        let A::Name(name) = &e.kind else { return None };
        let hidden = self.peek(name).is_some() || self.consts.contains_key(name.as_str()) || self.funcs.contains_key(name.as_str());
        (!hidden && self.types.contains_key(name.as_str())).then(|| Name { text: name.clone(), span: e.span })
    }

    /// The enum whose case this name is: that of the type that is expected, or else the only one that has it.
    pub fn enum_of_case(&self, name: &str, hint: Option<&Type>) -> Option<String> {
        let has = |t: &Type| matches!(t, Type::Enum(e) if !e.interface && e.variants.iter().any(|(n, _)| &**n == name));
        if let Some(Type::Enum(e)) = hint.filter(|t| has(t)) {
            return Some(e.name.to_string());
        }
        let mut all = self.types.values().filter_map(|t| match t {
            crate::Named::Done(ty @ Type::Enum(e)) if has(ty) => Some(e.name.to_string()),
            _ => None,
        });
        all.next().filter(|first| all.all(|other| other == *first))
    }

    /// What a `for` goes over, and the type of one item.
    pub fn each(&mut self, e: Expr) -> (Expr, Type) {
        let span = e.span;
        let item = match self.shallow(&e.ty) {
            Type::List(t) => *t,
            Type::Range => Type::Int,
            Type::Str => Type::Str,
            Type::Map(k, v) => Type::Tuple(vec![*k, *v]),
            Type::Never => Type::Never,
            Type::Json => {
                let Some(id) = crate::builtin("json.list") else { return (bad(span), Type::Never) };
                return (ex(ExprKind::Builtin { id, types: vec![], change: None, args: vec![e] }, list(Type::Json), span), Type::Json);
            }
            ty => {
                let hint = match &ty {
                    Type::Int => ": write 0..n",
                    Type::Option(_) => ": use if let Some(x) = ...",
                    Type::Result(..) => ": take the value out first with ?",
                    _ => "",
                };
                let ty = self.full(&ty);
                self.error("C023", span, format!("for cannot go over {ty}{hint}"));
                Type::Never
            }
        };
        (e, item)
    }

    // ---- operators ----

    pub fn negate(&mut self, e: Expr, span: Span) -> Expr {
        let ty = self.shallow(&e.ty);
        match (&ty, &e.kind) {
            (Type::Int, ExprKind::Const(Value::Int(i))) if *i != i64::MIN => cst(Value::Int(-i), ty, span),
            (Type::Float, ExprKind::Const(Value::Float(f))) => cst(Value::Float(-f), ty, span),
            (Type::Own(_), ExprKind::Const(Value::Int(i))) if *i != i64::MIN => cst(Value::Int(-i), ty, span),
            _ if is_number(&ty) || ty == Type::Never => ex(ExprKind::Unary(UnOp::Neg, Box::new(e)), ty, span),
            _ => {
                let hint = match ty {
                    Type::Str => ": to sort from the end use .rev() after it",
                    Type::Json => ": take the number out with .int() or .float()",
                    Type::Bool => ": write !",
                    _ => "",
                };
                let ty = self.full(&ty);
                self.error("C023", span, format!("- does not work on {ty}{hint}"));
                bad(span)
            }
        }
    }

    pub fn binary_or_later(&mut self, op: BinOp, l: Expr, r: Expr, span: Span) -> Expr {
        let (a, b) = (self.known(&l.ty), self.known(&r.ty));
        let open = |t: &Type| matches!(t, Type::Var(_));
        if !open(&a) && !open(&b) || a == Type::Never || b == Type::Never {
            return self.binary(op, l, r, span);
        }
        // A number may still be converted to the other side. Everything else needs the same type on both.
        for (known, other) in [(&a, &b), (&b, &a)] {
            if open(other) && !open(known) && !matches!(known, Type::Int | Type::Float | Type::Json | Type::Range) {
                if !self.unify(known, other) {
                    return self.unlike(op, &l, &r, span);
                }
                return self.binary(op, l, r, span);
            }
        }
        let ty = if arithmetic(op) { self.fresh() } else { Type::Bool };
        self.later(Job::Binary(op, l, r), ty, span)
    }

    fn unlike(&mut self, op: BinOp, l: &Expr, r: &Expr, span: Span) -> Expr {
        let (a, b) = (self.full(&l.ty), self.full(&r.ty));
        let hint = match (&a, &b) {
            (Type::Json, _) | (_, Type::Json) => ": take the value out of the Json with .int(), .float() or .str()",
            (Type::Option(t), u) | (u, Type::Option(t)) if **t == *u => {
                ": take the value out of the Option with ? or .or(...), or write Some(...)"
            }
            (Type::Result(t, _), u) | (u, Type::Result(t, _)) if **t == *u => ": take the value out of the Result with ? or .or(...)",
            (Type::Tuple(_), _) | (_, Type::Tuple(_)) if a != b => ": take the parts of the pair, as in (k, v)",
            (Type::Bytes, Type::Str | Type::List(_)) | (Type::Str | Type::List(_), Type::Bytes) if op == BinOp::Add => {
                ": write .bytes() after the other one"
            }
            (Type::Str, _) | (_, Type::Str) if op == BinOp::Add => ": write f\"{a}{b}\", or str(...) around the other",
            (Type::Str, Type::Int) | (Type::Int, Type::Str) => ": write .int() after the text, or str(...) around the number",
            (Type::List(t), u) if op == BinOp::Add && **t == *u => ": write [...] around the item",
            _ if matches!(op, BinOp::Eq | BinOp::Ne) => ": they are never equal",
            _ => "",
        };
        let own = [&a, &b].into_iter().find(|t| matches!(t, Type::Own(_)) && !is_number(t));
        if let (Some(own), true) = (own, arithmetic(op)) {
            let bound = tanda_core::types::Bound::Number;
            let diag = Diag::new("C023", span, format!("{} does not work on every type: write {own}: Number", sign(op)));
            self.errors.push(self.with_bound(diag, own, bound));
            return bad(span);
        }
        let msg = if a == b {
            format!("{} does not work on {a}{hint}", sign(op))
        } else {
            format!("{} does not work on {a} and {b}{hint}", sign(op))
        };
        self.error("C023", span, msg);
        bad(span)
    }

    /// Both types are known on the outside.
    pub fn binary(&mut self, op: BinOp, l: Expr, r: Expr, span: Span) -> Expr {
        let (a, b) = (self.shallow(&l.ty), self.shallow(&r.ty));
        let build = |l, r, ty| ex(ExprKind::Binary(op, Box::new(l), Box::new(r)), ty, span);
        if a == Type::Never || b == Type::Never {
            return build(l, r, if arithmetic(op) { Type::Never } else { Type::Bool });
        }
        let number = is_number;
        // A whole number beside a `T: Number` is one too.
        let l = self.as_own(&l, &b).unwrap_or(l);
        let r = self.as_own(&r, &a).unwrap_or(r);
        let (a, b) = (self.shallow(&l.ty), self.shallow(&r.ty));
        let mixed = matches!(a, Type::Float) || matches!(b, Type::Float);
        let (l, r) =
            if number(&a) && number(&b) && a != b && mixed { (self.coerce(l, &Type::Float), self.coerce(r, &Type::Float)) } else { (l, r) };
        let (a, b) = (self.shallow(&l.ty), self.shallow(&r.ty));
        if arithmetic(op) {
            if number(&a) && a == b {
                return build(l, r, a);
            }
            if op == BinOp::Add {
                if a == b && matches!(a, Type::Str | Type::Bytes) {
                    return build(l, r, a);
                }
                let listed = |t: &Type| matches!(t, Type::List(_) | Type::Range);
                if listed(&a) && listed(&b) {
                    let ty = if a == Type::Range { list(Type::Int) } else { a.clone() };
                    let item = if let Type::List(t) = &b { t.clone() } else { Box::new(Type::Int) };
                    if self.try_unify(&ty, &Type::List(item)) {
                        let (l, r) = (self.coerce(l, &ty), self.coerce(r, &ty));
                        return build(l, r, ty);
                    }
                }
            }
            return self.unlike(op, &l, &r, span);
        }
        let equals = matches!(op, BinOp::Eq | BinOp::Ne);
        if (a == Type::Json) != (b == Type::Json) {
            if !equals {
                return self.unlike(op, &l, &r, span);
            }
            if let Type::Option(_) = if a == Type::Json { &b } else { &a } {
                self.error(
                    "C023",
                    span,
                    "Json is not an Option: use .is_null() for null, or .get(\"name\") for a field that may be missing",
                );
                return bad(span);
            }
            let (l, r) = (self.coerce(l, &Type::Json), self.coerce(r, &Type::Json));
            return build(l, r, Type::Bool);
        }
        if let Some(common) = self.common_class(&[a.clone(), b.clone()], span).filter(|_| equals) {
            let (l, r) = (self.coerce(l, &common), self.coerce(r, &common));
            return build(l, r, Type::Bool);
        }
        let (l, r) = match (&a, &b) {
            (Type::Range, Type::List(_)) => (self.coerce(l, &b), r),
            (Type::List(_), Type::Range) => {
                let r = self.coerce(r, &a);
                (l, r)
            }
            (Type::Record(x), Type::Record(y)) if same_names(x, y) && !two_names(x, y) => {
                let r = self.coerce(r, &a);
                (l, r)
            }
            _ => {
                if !self.try_unify(&a, &b) {
                    return self.unlike(op, &l, &r, span);
                }
                (l, r)
            }
        };
        self.want(if equals { Want::Same } else { Want::Ordered }, &l.ty.clone(), span);
        build(l, r, Type::Bool)
    }

    // ---- records ----

    fn record(
        &mut self,
        of: Option<&Name>,
        fields: &[(Name, ast::Expr)],
        base: Option<&ast::Expr>,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        let named = match of {
            None => None,
            Some(name) => match self.opened_named(&name.text, name.span) {
                Some(ty @ (Type::Record(_) | Type::Never)) => Some(ty),
                Some(ty) => {
                    self.error("C023", name.span, format!("{ty} is not a struct"));
                    Some(Type::Never)
                }
                None => {
                    let names = self.struct_names();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    self.unknown("C010", &format!("no struct \"{}\"", name.text), &name.text, name.span, &names, "");
                    Some(Type::Never)
                }
            },
        };
        let base = base.map(|b| match &named {
            Some(ty) => self.check(b, ty),
            None => self.expr(b, hint),
        });
        let shape = match (&named, &base, hint) {
            (Some(Type::Record(shape)), _, _) => Some(shape.clone()),
            (Some(_), _, _) => {
                fields.iter().for_each(|(_, e)| drop(self.expr(e, None)));
                return bad(span);
            }
            (None, Some(base), _) => match self.known(&base.ty) {
                Type::Record(shape) => Some(shape),
                Type::Never => None,
                ty => {
                    let ty = self.full(&ty);
                    self.error("C023", base.span, format!("..{ty}: only a record can fill in fields"));
                    None
                }
            },
            // Without a name, the expected record gives the types when it has the same fields.
            (None, None, Some(Type::Record(shape))) if shape.guard == Guard::Open => {
                let written = |i: usize| fields.iter().any(|(n, _)| shape.index(&n.text) == Some(i));
                let same = fields.iter().all(|(n, _)| shape.index(&n.text).is_some())
                    && (0..shape.fields.len()).all(|i| written(i) || shape.defaults.of(i).is_some());
                same.then(|| shape.clone())
            }
            _ => None,
        };
        let mut seen: Vec<&str> = vec![];
        for (name, _) in fields {
            if seen.contains(&&*name.text) {
                self.error("C011", name.span, format!("{} is there twice", name.text));
                return bad(span);
            }
            seen.push(&name.text);
        }
        let Some(shape) = shape else {
            if let Some(base) = base {
                // Either its error was reported, or it never gives a value.
                return ex(base.kind, Type::Never, span);
            }
            let inside = hint.filter(|t| **t == Type::Json);
            let mut types: Vec<(Arc<str>, Type)> = vec![];
            let mut values = vec![];
            for (name, value) in fields {
                let value = self.expr(value, inside);
                types.push((Arc::from(&*name.text), value.ty.clone()));
                values.push(value);
            }
            let ty = Type::Record(Arc::new(Shape {
                name: None,
                args: vec![],
                fields: types,
                defaults: Defaults::default(),
                guard: Guard::Open,
            }));
            return ex(ExprKind::Record(values), ty, span);
        };
        let ty = Type::Record(shape.clone());
        let class = shape.name.as_deref().filter(|_| shape.guard != Guard::Open);
        if let Some(class) = class.filter(|c| !(self.making && self.inside == Some(*c))) {
            let msg = format!("{class} is a class, and only its constructor makes one: write {class}(...)");
            let mut diag = Diag::new("C023", span, msg);
            let params = self.classes.get(class).map_or(&[][..], |c| &c.params);
            let written = |param: &String| fields.iter().find(|(n, _)| n.text == *param).map(|(_, e)| self.text(e.span).to_string());
            let args: Option<Vec<String>> = params.iter().map(written).collect();
            if let (Some(args), true, None) = (args, params.len() == fields.len(), &base) {
                if args.iter().all(|a| !a.is_empty()) {
                    diag = diag.fix(span, format!("{class}({})", args.join(", ")));
                }
            }
            self.errors.push(diag);
            fields.iter().for_each(|(_, e)| drop(self.expr(e, None)));
            return bad(span);
        }
        let mut given: Vec<(u32, Expr)> = vec![];
        let mut wrong = false;
        for (name, value) in fields {
            match shape.index(&name.text) {
                Some(i) => given.push((i as u32, self.check(value, &shape.fields[i].1))),
                None => {
                    wrong = true;
                    self.expr(value, None);
                    self.walk_field(&ty, name);
                }
            }
        }
        if wrong {
            return bad(span);
        }
        if let Some(base) = base {
            return ex(ExprKind::Update { base: Box::new(base), fields: given }, ty, span);
        }
        // What is left out has the value that stands in the struct, at a place without text.
        let nowhere = Span { start: span.end, end: span.end };
        for (i, (_, ty)) in shape.fields.iter().enumerate() {
            if let (Some(value), true) = (shape.defaults.of(i), given.iter().all(|(g, _)| *g as usize != i)) {
                given.push((i as u32, cst(value.clone(), ty.clone(), nowhere)));
            }
        }
        let missing: Vec<String> = (shape.fields.iter().enumerate())
            .filter(|(i, _)| !given.iter().any(|(g, _)| *g as usize == *i))
            .map(|(_, (n, t))| format!("{n}: {t}"))
            .collect();
        if !missing.is_empty() {
            self.error("C023", span, format!("{ty} needs {}", missing.join(", ")));
            return bad(span);
        }
        self.ordered(given, ty, span)
    }

    /// The fields in the order of the type, evaluated in the order in which they were written.
    fn ordered(&mut self, mut given: Vec<(u32, Expr)>, ty: Type, span: Span) -> Expr {
        let sorted = given.windows(2).all(|w| w[0].0 < w[1].0);
        let fixed = |e: &Expr| matches!(e.kind, ExprKind::Const(_) | ExprKind::FuncRef(_) | ExprKind::Lambda(_));
        let moving = given.iter().filter(|(_, e)| !fixed(e)).count();
        if sorted || moving < 2 || given.iter().all(|(_, e)| still(e)) {
            given.sort_by_key(|(i, _)| *i);
            return ex(ExprKind::Record(given.into_iter().map(|(_, e)| e).collect()), ty, span);
        }
        let mut items = vec![];
        let mut slots = vec![];
        for (i, e) in given {
            let slot = self.slot();
            slots.push((i, ex(ExprKind::Local(slot), e.ty.clone(), e.span)));
            items.push(ex(ExprKind::Let { pat: Pat::Bind(slot), value: Box::new(e) }, Type::Unit, span));
        }
        slots.sort_by_key(|(i, _)| *i);
        items.push(ex(ExprKind::Record(slots.into_iter().map(|(_, e)| e).collect()), ty.clone(), span));
        ex(ExprKind::Block { items, value: true }, ty, span)
    }

    // ---- lambdas ----

    fn lambda(&mut self, params: &[(ast::Pat, Option<ast::TypeExpr>)], body: &ast::Expr, hint: Option<&Type>, span: Span) -> Expr {
        let mut wrong = false;
        let (types, ret) = match hint {
            Some(Type::Fn(types, ret)) if types.len() == params.len() => (types.clone(), Some((**ret).clone())),
            Some(Type::Fn(types, _)) => {
                let want: Vec<String> = types.iter().map(|t| self.full(t).to_string()).collect();
                let hint = match types.first().map(|t| self.shallow(t)) {
                    Some(Type::Tuple(parts)) if types.len() == 1 && parts.len() == params.len() => ": write |(a, b)| for a pair",
                    _ => "",
                };
                self.error(
                    "C022",
                    span,
                    format!(
                        "this function gets {} ({}), and takes {}{hint}",
                        count(types.len(), "argument"),
                        want.join(", "),
                        params.len()
                    ),
                );
                wrong = true;
                (vec![Type::Never; params.len()], None)
            }
            _ => (vec![], None),
        };
        let ret = ret.unwrap_or_else(|| self.fresh());
        // Types of parameters belong to the place outside, where errors in them are reported once.
        let mut own = vec![];
        for (i, (pat, written)) in params.iter().enumerate() {
            let ty = match (written, types.get(i)) {
                (Some(t), expected) => {
                    let ty = self.type_of(t, true);
                    if let Some(expected) = expected {
                        if !self.try_unify(expected, &ty) {
                            let (have, want) = (self.full(&ty), self.full(expected));
                            self.error("C023", t.span, format!("this argument is {want}, not {have}"));
                        }
                    }
                    ty
                }
                (None, Some(expected)) => expected.clone(),
                (None, None) => {
                    let ty = self.fresh();
                    let name = if let PatKind::Bind(n) = &pat.kind { n.clone() } else { self.text(pat.span).to_string() };
                    self.f.must.push((name, ty.clone(), pat.span));
                    ty
                }
            };
            own.push(ty);
        }
        self.enter(Kind::Lambda, ret.clone());
        let id = self.f.at;
        let mut opened = vec![];
        for ((pat, _), ty) in params.iter().zip(&own) {
            if let PatKind::Bind(name) = &pat.kind {
                self.bind(name, ty.clone(), false, pat.span);
            } else {
                opened.push((self.slot(), pat, ty));
            }
        }
        self.seal(params.len() as u32);
        let mut items = vec![];
        for (slot, pat, ty) in opened {
            let value = Box::new(ex(ExprKind::Local(slot), ty.clone(), pat.span));
            let at = pat.span;
            let pat = self.pattern(pat, ty, false, false);
            items.push(ex(ExprKind::Let { pat, value }, Type::Unit, at));
        }
        let mut value = self.other(body, Some(&ret), false);
        // A function that gives nothing back may end with any value, as in xs.each(|x| ys.len()).
        value = if self.shallow(&ret) == Type::Unit { self.dropped(value) } else { self.coerce(value, &ret) };
        if !items.is_empty() {
            let (ty, at) = (value.ty.clone(), value.span);
            items.push(value);
            value = ex(ExprKind::Block { items, value: true }, ty, at);
        }
        let captures = self.leave();
        if wrong {
            return bad(span);
        }
        // `slots` is the number of the frame until `settle` knows how many slots it has.
        let lambda = Lambda { params: params.len() as u32, captures, slots: id as u32, body: value, slot_names: vec![] };
        ex(ExprKind::Lambda(Arc::new(lambda)), Type::Fn(own, Box::new(ret)), span)
    }

    // ---- changes ----

    /// The place that an expression stands for, when `is_place` says that it is one. Errors in it are reported.
    pub fn spot(&mut self, e: &ast::Expr) -> Option<Spot> {
        let span = e.span;
        let (mut spot, walk) = match &e.kind {
            A::Name(name) => {
                let found = self.find(name)?;
                let local = found.local;
                let problem = if found.captured {
                    let msg = format!("{name} was captured: a lambda works on a copy, so use for, or .fold(...), to change it");
                    Some(Diag::new("C031", span, msg))
                } else if local.mutable {
                    None
                } else if name == "self" && local.param_of.is_some() {
                    let mut diag = Diag::new("C030", span, "self cannot change here: write mut self in the head of the function");
                    if self.text(local.span) == "self" {
                        diag = diag.fix(Span { start: local.span.start, end: local.span.start }, "mut ");
                    }
                    Some(diag)
                } else if let Some(body) = local.param_of {
                    let msg =
                        format!("{name} is a parameter and cannot change: begin with let mut {name} = {name}, and give the new value back");
                    let mut diag = Diag::new("C030", span, msg);
                    // Without a result the function would change its own copy, and nobody would see it.
                    let gives = self.f.rets.first().is_some_and(|t| *t != Type::Unit);
                    if gives && self.source.as_bytes().get(body.start as usize) == Some(&b'{') {
                        let at = Span { start: body.start + 1, end: body.start + 1 };
                        diag = diag.fix(at, format!(" let mut {name} = {name};"));
                    }
                    Some(diag)
                } else if local.item {
                    let msg =
                        format!("{name} is a copy of the item: change xs[i] in for i in 0..xs.len(), or make a new list with .map(...)");
                    Some(Diag::new("C030", span, msg))
                } else {
                    let mut diag = Diag::new("C030", span, format!("{name} cannot change: write let mut {name}"));
                    let at = Span { start: local.span.start, end: local.span.start };
                    if self.text(local.span) == name && self.source[..at.start as usize].trim_end().ends_with("let") {
                        diag = diag.fix(at, "mut ");
                    }
                    Some(diag)
                };
                return Some(Spot {
                    slot: local.slot,
                    root: local.ty.clone(),
                    walks: vec![],
                    spans: vec![span],
                    ty: local.ty,
                    span,
                    problem,
                });
            }
            A::Field(e, name) => {
                let spot = self.spot(e)?;
                let ty = self.known(&spot.ty);
                let walk = self.walk_field(&ty, name);
                let mut spot = spot;
                if spot.problem.is_none() {
                    spot.problem = match &walk {
                        Some((Walk::Case(_), _)) => {
                            let msg = format!("this may be one of several classes: change {} in a method with mut self", name.text);
                            Some(Diag::new("C030", span, msg))
                        }
                        Some(_) => self.kept_field(&ty, &name.text, matches!(&e.kind, A::Name(n) if n == "self"), span),
                        None => None,
                    };
                }
                (spot, walk)
            }
            A::TupleField(e, index) => {
                let spot = self.spot(e)?;
                let ty = self.known(&spot.ty);
                let walk = self.walk_tuple(&ty, *index, span);
                (spot, walk)
            }
            A::Index(e, index) => {
                let spot = self.spot(e)?;
                let ty = self.known(&spot.ty);
                let walk = match ty {
                    Type::Range => self.walk_index(&list(Type::Int), Arg::Ast(index), span),
                    Type::Var(_) => {
                        self.error("C024", e.span, "the type of this cannot be found out: write it where it begins");
                        None
                    }
                    ty => self.walk_index(&ty, Arg::Ast(index), span),
                };
                (spot, walk)
            }
            _ => return None,
        };
        spot.span = span;
        match walk {
            Some((walk, ty)) => {
                spot.ty = ty.clone();
                spot.walks.push((walk, ty));
                spot.spans.push(span);
            }
            None => spot.ty = Type::Never,
        }
        Some(spot)
    }

    fn assign(&mut self, op: Option<BinOp>, place: &ast::Expr, value: &ast::Expr, span: Span) -> Expr {
        let spot = if is_place(place) { self.spot(place) } else { None };
        let Some(spot) = spot else {
            match &place.kind {
                A::Name(name) if self.is_constant(name) => {
                    self.error("C030", place.span, format!("{name} is a constant and cannot change"));
                }
                A::Name(name) => self.no_name(name, place.span),
                _ => self.error("C030", place.span, "only a variable, its fields and its items can be changed"),
            }
            self.expr(value, None);
            return bad(span);
        };
        let ty = self.known(&spot.ty);
        let value = match op {
            None if matches!(&place.kind, A::Name(n) if n == "self") && self.inside.is_some() => {
                let value = self.expr(value, Some(&ty));
                let have = self.shallow(&value.ty);
                match (self.class_of(&ty), self.class_of(&have)) {
                    (Some(mine), Some(_)) if have != ty => {
                        let mine = self.inside.unwrap_or(mine);
                        let msg = format!(
                            "self is an object of {mine} or of a class that extends it, and another object cannot take its place: change its fields"
                        );
                        self.error("C023", value.span, msg);
                        bad(span)
                    }
                    _ => self.coerce(value, &ty),
                }
            }
            None => self.check(value, &ty),
            Some(op) => {
                let value = self.expr(value, Some(&ty));
                self.stepped(op, &ty, value, span)
            }
        };
        if let Some(problem) = spot.problem {
            self.problem(problem);
            return bad(span);
        }
        ex(ExprKind::Assign { place: spot.place(), op, value: Box::new(value) }, Type::Unit, span)
    }

    /// The place that a function of a library writes into. `lent` has the variables that this call already writes into.
    pub fn lent(&mut self, e: &ast::Expr, func: &str, lent: &mut Vec<u32>) -> Option<Place> {
        let spot = if is_place(e) { self.spot(e) } else { None };
        let Some(spot) = spot else {
            match &e.kind {
                A::Name(name) if !self.is_constant(name) => self.no_name(name, e.span),
                _ => self.error("C030", e.span, format!("{func} writes into this, and it is only a value: put it in a let mut first")),
            }
            return None;
        };
        if let Some(problem) = spot.problem {
            self.problem(problem);
            return None;
        }
        if !self.unify(&spot.ty, &Type::Bytes) {
            let ty = self.full(&spot.ty);
            self.error("C023", e.span, format!("{func} writes into this: expected a variable of type Bytes, found {ty}"));
            return None;
        }
        if lent.contains(&spot.slot) {
            let msg = format!("{func} writes into this variable twice in one call: use two variables");
            self.error("C030", e.span, msg);
            return None;
        }
        lent.push(spot.slot);
        Some(spot.place())
    }

    /// The right side of `x += value`, as the type of x.
    fn stepped(&mut self, op: BinOp, ty: &Type, value: Expr, span: Span) -> Expr {
        let have = self.known(&value.ty);
        if *ty == Type::Never || have == Type::Never {
            return value;
        }
        if let Type::Var(_) = ty {
            // The first use says what the place holds.
            let value = if have == Type::Range { self.coerce(value, &list(Type::Int)) } else { value };
            if !self.unify(ty, &value.ty) {
                return self.unlike(op, &cst(Value::Unit, ty.clone(), span), &value, span);
            }
            let want = if op == BinOp::Add { Want::Adds } else { Want::Number };
            self.want(want, ty, span);
            return value;
        }
        let works = match ty {
            ty if is_number(ty) => true,
            Type::Str | Type::Bytes | Type::List(_) => op == BinOp::Add,
            _ => false,
        };
        if !works {
            let place = cst(Value::Unit, ty.clone(), span);
            return self.unlike(op, &place, &value, span);
        }
        if let (Type::List(item), true) = (ty, !matches!(have, Type::List(_) | Type::Range | Type::Var(_))) {
            if self.try_unify(item, &have) {
                self.error("C023", value.span, "+= joins two lists: use .push(...) for one item");
                return bad(span);
            }
        }
        self.coerce(value, ty)
    }

    /// A place that cannot change is reported once for each variable.
    pub fn problem(&mut self, diag: Diag) {
        if !self.errors.iter().any(|d| d.code == diag.code && d.msg == diag.msg && d.fix == diag.fix) {
            self.errors.push(diag);
        }
    }

    pub fn struct_names(&self) -> Vec<String> {
        self.types.iter().filter(|(_, t)| !matches!(t, crate::Named::Done(Type::Enum(_)))).map(|(n, _)| n.to_string()).collect()
    }

    pub fn names_type(&self, name: &str) -> bool {
        self.types.contains_key(name) || crate::typing::plain_type(name).is_some() || tanda_core::types::record(name).is_some()
    }

    fn const_names(&self) -> Vec<String> {
        self.consts.keys().map(|n| n.to_string()).collect()
    }

    /// `Shape::Circle` for `Circle`, when one enum of the program has it.
    fn paths_of_case(&self, name: &str) -> Vec<String> {
        let path = |t: &crate::Named| match t {
            crate::Named::Done(Type::Enum(e)) if e.variants.iter().any(|(n, _)| &**n == name) => Some(format!("{}::{name}", e.name)),
            _ => None,
        };
        let mut all: Vec<String> = self.types.values().filter_map(path).collect();
        all.sort();
        all.dedup();
        all
    }

    /// The text of an expression that a method can be called on.
    pub fn as_receiver(&self, span: Span) -> String {
        let text = self.text(span);
        if is_postfix(text) {
            text.to_string()
        } else {
            format!("({text})")
        }
    }

    pub fn use_effect(&mut self, use_: effects::Use) {
        let touch = &mut self.f.touch;
        if touch.contract {
            touch.contract_uses.push(use_)
        } else {
            touch.uses.push(use_)
        }
    }
}

/// Runs `e`, and then leaves a loop.
fn after(e: Expr, leaves: Expr) -> Expr {
    if let ExprKind::Const(_) = e.kind {
        return leaves;
    }
    let span = leaves.span;
    ex(ExprKind::Block { items: vec![e, leaves], value: true }, Type::Never, span)
}

/// Evaluating it does nothing, fails never and does not depend on when.
fn still(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Const(_) | ExprKind::FuncRef(_) | ExprKind::Lambda(_) => true,
        ExprKind::Local(slot) => slot & crate::typing::HOLE == 0,
        ExprKind::Field(e, _) | ExprKind::ToJson(e) | ExprKind::IntToFloat(e) => still(e),
        _ => false,
    }
}

/// A variable and fields or items of it.
pub fn is_place(e: &ast::Expr) -> bool {
    match &e.kind {
        A::Name(_) => true,
        A::Field(e, _) | A::TupleField(e, _) => is_place(e),
        A::Index(e, index) => is_place(e) && !matches!(index.kind, A::Range { .. }),
        _ => false,
    }
}

pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
