//! Expressions, statements and places.
use crate::calls::{is_mathematics, mistaken, Arg, Recv};
use crate::effects;
use crate::lends::Head;
use crate::operators;
use crate::settle::Job;
use crate::typing::{bad, cst, ex, is_postfix, list, option, same_names, two_names, unit, Kind, Local, Loop, Origin, HOLE};
use crate::uses::{self, Doubt};
use crate::wants::Want;
use crate::Cx;
use std::sync::Arc;
use tanda_core::ast::{self, BinOp, Block, ExprKind as A, Name, PatKind, Stmt, UnOp};
use tanda_core::hir::{Arm, Expr, ExprKind, Lambda, Part, Pat, Place, Step};
use tanda_core::types::Shape;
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
}

/// A place that can change: a variable, and the way from it.
#[derive(Clone)]
pub struct Spot {
    slot: u32,
    root: Type,
    pub walks: Vec<(Walk, Type)>,
    pub ty: Type,
    pub span: Span,
    /// Why it cannot change
    pub problem: Option<Diag>,
    /// The turn or arm in which the variable stands for a part of another place, and its slot
    pub part: Option<(usize, u32)>,
}

impl Spot {
    pub fn read(self) -> Expr {
        let mut e = ex(ExprKind::Local(self.slot), self.root, self.span);
        for (walk, ty) in self.walks {
            e = walk.on(e, ty, self.span);
        }
        e
    }

    pub fn place(self) -> Place {
        let path = self.walks.into_iter().map(|(walk, _)| match walk {
            Walk::Field(i) => Step::Field(i),
            Walk::Json(name) => Step::Index(cst(Value::Str(name), Type::Str, self.span)),
            Walk::Index(e) => Step::Index(e),
        });
        Place { slot: self.slot, path: path.collect(), span: self.span }
    }
}

impl Walk {
    fn on(self, e: Expr, ty: Type, span: Span) -> Expr {
        let e = Box::new(e);
        let kind = match self {
            Walk::Field(i) => ExprKind::Field(e, i),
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
        let e = self.any(e, hint);
        self.bounded(e)
    }

    fn any(&mut self, e: &ast::Expr, hint: Option<&Type>) -> Expr {
        let span = e.span;
        let hint = hint.map(|t| self.shallow(t)).filter(|t| !matches!(t, Type::Var(_) | Type::Never));
        let hint = hint.as_ref();
        let discard = std::mem::take(&mut self.discard) || hint == Some(&Type::Unit);
        let inside = std::mem::take(&mut self.f.inside);
        if !self.f.open.is_empty() && is_place(e) {
            if !inside {
                self.touch(e);
            }
            self.f.inside = !matches!(e.kind, A::Name(_));
        }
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
            A::Lent(e) => self.expr(e, hint),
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
                // `v * 2` with a Float on the right of the `mul` of `v`
                let own = self.right_of(*op, &left);
                let r = self.expr(
                    r,
                    own.as_ref()
                        .or(same)
                        .or(Some(&left).filter(|t| matches!(t, Type::Record(_) | Type::Option(_) | Type::List(_) | Type::Json))),
                );
                if matches!(op, BinOp::And | BinOp::Or) {
                    let (l, r) = (self.coerce(l, &Type::Bool), self.coerce(r, &Type::Bool));
                    return ex(ExprKind::Binary(*op, Box::new(l), Box::new(r)), Type::Bool, span);
                }
                self.binary_or_later(*op, l, r, span)
            }
            A::Call { func, types, args } => self.call(func, types, args, hint, span),
            A::Method { recv, name, types, args } => self.method(recv, name, types, args, hint, span),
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
            A::IfLet { pat, value, then, other } => {
                let head = self.head(value, false);
                let (value, lending) = self.looked_at(value, head.as_ref());
                let ty = self.known(&value.ty);
                let mut join = self.join(hint, discard);
                let mark = self.frame().locals.len();
                let pat = self.pattern(pat, &ty, false, true);
                self.named_by(mark, Origin::Case(front(then)));
                let turn = self.case(head.as_ref(), lending, &pat, mark);
                self.f.open.extend(turn);
                let mut parts = vec![self.branch(&mut join, |cx, hint, discard| cx.block(then, hint, discard))];
                turn.and_then(|_| self.f.open.pop());
                self.frame().locals.truncate(mark);
                match other {
                    Some(other) => parts.push(self.branch(&mut join, |cx, hint, discard| cx.other(other, hint, discard))),
                    None => {
                        let Some(then) = self.no_else(parts.remove(0), &join, span) else { return bad(span) };
                        parts = vec![then, unit(span)];
                    }
                }
                let (parts, ty) = self.joined(join, parts);
                let arms = [pat, Pat::Any].into_iter().zip(parts).map(|(pat, body)| Arm { pat, guard: None, body });
                let e = ex(ExprKind::Match { value: Box::new(value), arms: arms.collect() }, ty, span);
                lending.map_or(e.clone(), |id| self.lent_later(id, e))
            }
            A::Match { value, arms } => {
                let head = self.head(value, false);
                let (value, lending) = self.looked_at(value, head.as_ref());
                let ty = self.known(&value.ty);
                let mut join = self.join(hint, discard);
                let (mut heads, mut bodies, mut rows) = (vec![], vec![], vec![]);
                for arm in arms {
                    let mark = self.frame().locals.len();
                    let pat = self.pattern(&arm.pat, &ty, false, true);
                    self.named_by(mark, Origin::Case(None));
                    let turn = self.case(head.as_ref(), lending, &pat, mark);
                    turn.iter().for_each(|t| self.guarded(*t, true));
                    let guard = arm.guard.as_ref().map(|g| self.check(g, &Type::Bool));
                    turn.iter().for_each(|t| self.guarded(*t, false));
                    self.named_by(mark, Origin::Case(front_of(&arm.body)));
                    self.f.open.extend(turn);
                    if guard.is_none() {
                        rows.push(pat.clone());
                    }
                    bodies.push(self.branch(&mut join, |cx, hint, discard| cx.other(&arm.body, hint, discard)));
                    turn.and_then(|_| self.f.open.pop());
                    heads.push((pat, guard));
                    self.frame().locals.truncate(mark);
                }
                if ty != Type::Never {
                    self.f.matches.push((ty, rows, span, true));
                }
                let (bodies, ty) = if arms.is_empty() { (vec![], Type::Never) } else { self.joined(join, bodies) };
                let arms = heads.into_iter().zip(bodies).map(|((pat, guard), body)| Arm { pat, guard, body });
                let e = ex(ExprKind::Match { value: Box::new(value), arms: arms.collect() }, ty, span);
                lending.map_or(e.clone(), |id| self.lent_later(id, e))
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
                let head = self.head(value, false);
                let (value, lending) = self.looked_at(value, head.as_ref());
                self.frame().loops.pop();
                let ty = self.known(&value.ty);
                let mark = self.frame().locals.len();
                let pat = self.pattern(pat, &ty, false, true);
                self.named_by(mark, Origin::Case(front(body)));
                let lent = self.case(head.as_ref(), lending, &pat, mark);
                self.f.open.extend(lent);
                let (body, _) = self.pass(Loop { label, word: "while", ..Loop::default() }, body);
                lent.and_then(|_| self.f.open.pop());
                self.frame().locals.truncate(mark);
                let ends = ex(ExprKind::Break(0), Type::Never, span);
                let arms = [(pat, body), (Pat::Any, ends)].map(|(pat, body)| Arm { pat, guard: None, body });
                let turn = ex(ExprKind::Match { value: Box::new(value), arms: arms.into() }, Type::Unit, span);
                // What is lent goes back after each turn, and the place is looked for again.
                let turn = lending.map_or(turn.clone(), |id| self.lent_later(id, turn));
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
                let (head, written) = (self.head(iter, true), iter.span);
                let (iter, lending) = match &head {
                    Some(head) if head.marked => self.over_place(head, iter),
                    _ => (self.expr(iter, None), None),
                };
                let over = self.shallow(&iter.ty);
                let (iter, item) = if let Type::Var(_) = self.known(&iter.ty) {
                    let (item, at) = (self.fresh(), iter.span);
                    (self.later(Job::Each(iter), item.clone(), at), item)
                } else {
                    self.each(iter)
                };
                let mark = self.frame().locals.len();
                let pat = self.pattern(pat, &item, false, false);
                self.named_by(mark, Origin::Item);
                let turn = match (&head, lending) {
                    (Some(head), Some(id)) => Some(self.turns(id, head, &pat, mark)),
                    (Some(head), None) if matches!(self.shallow(&iter.ty), Type::List(_) | Type::Map(..)) => {
                        self.could_be_lent(head, &pat, mark, Some(&over));
                        None
                    }
                    _ => None,
                };
                if head.is_none() && self.text(written).contains(".iter_mut()") {
                    let why =
                        "is a copy: only .iter_mut() and .iter_mut().enumerate() lend the items, so go over that, with an if in the loop";
                    self.frame().locals[mark..].iter_mut().for_each(|local| local.why = Some((why.to_string(), None)));
                }
                self.f.open.extend(turn);
                let (body, _) = self.pass(Loop { label, word: "for", ..Loop::default() }, body);
                turn.and_then(|_| self.f.open.pop());
                self.frame().locals.truncate(mark);
                let e = ex(ExprKind::For { pat, iter: Box::new(iter), body: Box::new(body) }, Type::Unit, span);
                lending.map_or(e.clone(), |id| self.lent_later(id, e))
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

    /// What `match` looks at. With a place that can be lent, also the number of its lending.
    fn looked_at(&mut self, value: &ast::Expr, head: Option<&Head>) -> (Expr, Option<usize>) {
        let Some(head) = head.filter(|head| head.marked) else { return (self.expr(value, None), None) };
        let Some(mut spot) = self.spot(head.place) else { return (bad(value.span), None) };
        spot.ty = self.known(&spot.ty);
        (spot.clone().read(), Some(self.lending(spot)))
    }

    /// The names of an arm or `if let`, whose pattern was read. Gives its turn when they can be lent.
    fn case(&mut self, head: Option<&Head>, lending: Option<usize>, pat: &Pat, from: usize) -> Option<usize> {
        let head = head?;
        if lending.is_none() {
            self.could_be_lent(head, pat, from, None);
        }
        lending.map(|id| self.arm(id, head, pat, from))
    }

    /// What a `for` goes over when it says that it changes the parts of a place.
    fn over_place(&mut self, head: &Head, iter: &ast::Expr) -> (Expr, Option<usize>) {
        let Some(mut spot) = self.spot(head.place) else { return (bad(iter.span), None) };
        spot.ty = self.known(&spot.ty);
        let ty = spot.ty.clone();
        let mut e = spot.clone().read();
        let name = |text: &str| Name { text: text.to_string(), span: iter.span };
        if head.values {
            e = self.method_on(Recv::Value(e), &name("values"), vec![], vec![], None, iter.span);
        }
        if head.counts {
            if let (Type::Map(..), false) = (&ty, head.values) {
                e = self.method_on(Recv::Value(e), &name("pairs"), vec![], vec![], None, iter.span);
            }
            e = self.method_on(Recv::Value(e), &name("enumerate"), vec![], vec![], None, iter.span);
        }
        let parts = matches!(ty, Type::Map(..)) || matches!(ty, Type::List(_)) && !head.values;
        (e, parts.then(|| self.lending(spot)))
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
                    let place = Place { slot, path: vec![], span: nowhere };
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
        let hint = if join.json { Some(&Type::Json) } else { join.seen.as_ref() };
        let e = make(self, hint, false);
        let ty = self.shallow(&e.ty);
        // Int and Range may still become Float and a list, so they say nothing about the next value.
        if join.seen.is_none() && !matches!(ty, Type::Never | Type::Int | Type::Range | Type::Var(_)) {
            join.seen = Some(ty);
        }
        e
    }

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
                Stmt::Let { pat, mutable, ty, value: written, span } => {
                    let value = written;
                    let (value, ty) = match ty {
                        Some(ty) => {
                            let ty = self.type_of(ty, true);
                            (self.check(value, &ty), ty)
                        }
                        None => {
                            let value = self.expr(value, None);
                            let ty = value.ty.clone();
                            (value, ty)
                        }
                    };
                    ends |= self.shallow(&value.ty) == Type::Never;
                    let binds = matches!(pat.kind, PatKind::Bind(_));
                    let pat = self.pattern(pat, &ty, *mutable, false);
                    if let (A::Lent(of), true) = (&written.kind, binds) {
                        let place = is_place(of) && self.peek(root(of)).is_some();
                        if let Some(local) = self.frame().locals.last_mut().filter(|_| place) {
                            local.copy_of = Some(of.plain().span);
                        }
                    }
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
        if let Some(&index) = self.funcs.get(name) {
            return self.func_ref(index, A::Name(name.into()), hint, span);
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
        self.no_name(name, span);
        bad(span)
    }

    /// A function of the program as a value. `func` is how it was written.
    fn func_ref(&mut self, index: u32, func: A, hint: Option<&Type>, span: Span) -> Expr {
        let sig = &self.sigs[index as usize];
        if let Some(param) = sig.changed() {
            let msg = format!("{} changes its {param}, and a function that is a value gets copies: call it in a for", sig.name);
            self.error("C030", span, msg);
            return bad(span);
        }
        let count = sig.params.len();
        let (params, result, id) = self.used(index, &[], span);
        let ty = Type::Fn(params.into_iter().map(|p| p.1).collect(), Box::new(result));
        if hint.is_none_or(|h| self.try_unify(&ty, h)) {
            self.f.touch.call(index, span);
            return ex(ExprKind::FuncRef(id), ty, span);
        }
        self.wrapped(func, count, hint, span)
    }

    fn no_name(&mut self, name: &str, span: Span) {
        let mut names: Vec<String> = self.f.frames.iter().flat_map(|f| f.locals.iter().map(|l| l.name.clone())).collect();
        names.extend(self.const_names());
        names.extend(self.funcs.keys().chain(self.externs.keys()).map(|n| n.to_string()));
        names.extend(tanda_core::builtins::ALL.iter().map(|b| b.name.to_string()).filter(|n| !n.contains('.') && !is_mathematics(name)));
        names.retain(|other| mistaken(name, other));
        names.sort();
        names.dedup();
        if let Some(full) = self.variant_path(name) {
            if self.errors.iter().all(|d| d.span != span) {
                let diag = Diag::new("C010", span, format!("no name \"{name}\": write {full}")).fix(span, full);
                self.errors.push(diag);
            }
            return;
        }
        let hint = match name {
            "null" | "nullptr" | "NULL" if !self.externs.is_empty() => "the null of a library is Ptr::NULL",
            "null" | "nil" | "undefined" | "NULL" => "there is no null, what may be missing is an Option: None",
            "self" | "this" if self.f.no_self => "this function has no self: write it as its first parameter, as in fn f(self)",
            "self" | "this" => "self is what a method of an impl was called on, and is only there",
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
        if let Some(index) = self.own(&of.text, &name.text) {
            return self.func_ref(index, A::Path(of.clone(), name.clone()), hint, span);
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
                    return Some((Walk::Field(i as u32), shape.fields[i].1.clone()));
                }
                if let Some(index) = self.method_for(ty, &name.text) {
                    let call = format!("{}({})", name.text, if self.sigs[index as usize].params.len() > 1 { "..." } else { "" });
                    let mut diag =
                        Diag::new("C020", name.span, format!("{ty} has no field \"{}\": it is a method: write {call}", name.text));
                    if !call.contains('.') {
                        diag = diag.fix(name.span, call);
                    }
                    self.errors.push(diag);
                    return None;
                }
                let names: Vec<&str> = shape.fields.iter().map(|(n, _)| &**n).collect();
                let hint = format!("it has {}", names.join(", "));
                self.unknown("C020", &format!("{ty} has no field \"{}\"", name.text), &name.text, name.span, &names, &hint);
                return None;
            }
            Type::Json => return Some((Walk::Json(Arc::from(&*name.text)), Type::Json)),
            Type::Map(k, _) if **k == Type::Str => format!("write [\"{}\"] for a key of a map", name.text),
            Type::Option(t) | Type::Result(t, _) if matches!(self.shallow(t), Type::Record(_) | Type::Json) => {
                format!("take the {} out first with ? or .or(...)", self.full(t))
            }
            Type::List(t) if matches!(self.shallow(t), Type::Record(_) | Type::Json) => {
                format!("its items may have it, as in .map(|x| x.{})", name.text)
            }
            Type::Letter(letter) => {
                format!("it can be any type, so take a function as a parameter, as in {}: fn({letter}) -> Int", name.text)
            }
            Type::Tuple(_) => "the parts of a tuple are .0, .1 and so on".to_string(),
            _ if self.has_method(ty, &name.text) || self.method_for(ty, &name.text).is_some() => {
                format!("it is a method: write {}()", name.text)
            }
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
        if let Some(index) = self.minus(&ty) {
            return self.call_func(index, &[], vec![Arg::Done(e)], true, None, span);
        }
        match (&ty, &e.kind) {
            (Type::Int, ExprKind::Const(Value::Int(i))) if *i != i64::MIN => cst(Value::Int(-i), ty, span),
            (Type::Float, ExprKind::Const(Value::Float(f))) => cst(Value::Float(-f), ty, span),
            (Type::Letter(_), _) => {
                self.want(Want::Number, &ty, span);
                ex(ExprKind::Unary(UnOp::Neg, Box::new(e)), ty, span)
            }
            (Type::Int | Type::Float | Type::Never, _) => ex(ExprKind::Unary(UnOp::Neg, Box::new(e)), ty, span),
            _ => {
                let hint = match ty {
                    Type::Str => ": to sort from the end use .rev() after it",
                    Type::Json => ": take the number out with .int() or .float()",
                    Type::Bool => ": write !",
                    _ => "",
                };
                let ty = self.full(&ty);
                let hint = if operators::is_own(&ty) { self.no_minus(&ty) } else { hint.to_string() };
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
        // What is on the right of an operator of the program has a type of its own, and so has what is on the left.
        if self.operator(op, &a).is_some() {
            return self.binary(op, l, r, span);
        }
        if arithmetic(op) && operators::is_own(&b) {
            let ty = self.fresh();
            return self.later(Job::Binary(op, l, r), ty, span);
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

    pub fn unlike(&mut self, op: BinOp, l: &Expr, r: &Expr, span: Span) -> Expr {
        if let Some(diag) = self.no_operator(op, l, r, span) {
            self.errors.push(diag);
            return bad(span);
        }
        let (a, b) = (self.full(&l.ty), self.full(&r.ty));
        let hint = match (&a, &b) {
            (Type::Letter(_), _) | (_, Type::Letter(_)) => ": what T will be is not known here, so it only goes together with another T",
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
        if let Some(index) = self.operator(op, &a) {
            return self.operate(index, op, l, r, span);
        }
        let number = |t: &Type| matches!(t, Type::Int | Type::Float);
        let (l, r) = if number(&a) && number(&b) && a != b { (self.coerce(l, &Type::Float), self.coerce(r, &Type::Float)) } else { (l, r) };
        let (a, b) = (self.shallow(&l.ty), self.shallow(&r.ty));
        if arithmetic(op) {
            if number(&a) && a == b {
                return build(l, r, a);
            }
            if a == b && matches!(a, Type::Letter(_)) {
                self.want(Want::Number, &a, span);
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
            Some(name) => match self.named(&name.text, name.span) {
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
            (None, None, Some(Type::Record(shape))) => {
                let same = fields.len() == shape.fields.len() && fields.iter().all(|(n, _)| shape.index(&n.text).is_some());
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
            let ty = Type::Record(Arc::new(Shape { name: None, fields: types }));
            return ex(ExprKind::Record(values), ty, span);
        };
        let ty = Type::Record(shape.clone());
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
        self.named_by(0, Origin::Lambda(front_of(body)));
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
        let lambda = Lambda { params: params.len() as u32, captures, slots: id as u32, body: value };
        ex(ExprKind::Lambda(Arc::new(lambda)), Type::Fn(own, Box::new(ret)), span)
    }

    // ---- changes ----

    /// The place that an expression stands for, when `is_place` says that it is one. Errors in it are reported.
    pub fn spot(&mut self, e: &ast::Expr) -> Option<Spot> {
        self.touch(e);
        self.way_to(e)
    }

    fn way_to(&mut self, e: &ast::Expr) -> Option<Spot> {
        let span = e.span;
        let (mut spot, walk) = match &e.kind {
            A::Name(name) => {
                let found = self.find(name)?;
                let local = found.local;
                self.changed.insert(span);
                let problem = if found.captured {
                    let msg = format!("{name} was captured: a lambda works on a copy, so use for, or .fold(...), to change it");
                    Some(Diag::new("C031", span, msg))
                } else if self.f.touch.contract && local.param_of.is_some() {
                    Some(Diag::new(
                        "C030",
                        span,
                        "a contract cannot change anything: requires sees what came, and ensures what is there at the end",
                    ))
                } else if let Some(of) = local.copy_of {
                    let place = self.text(of).to_string();
                    let first = place.split(['.', '[']).next().unwrap_or_default();
                    let copy = format!("{name} is a copy of {place}, there are no references");
                    if first == name {
                        // `let t = &mut t.at`: here the name of the place means the copy.
                        let msg = format!("{copy}: give it another name, and write {place} here");
                        Some(Diag::new("C030", span, msg))
                    } else {
                        let same = self.peek(first).is_some_and(|l| l.mutable);
                        let diag = Diag::new("C030", span, format!("{copy}: write {place} here"));
                        if same {
                            self.doubts.push(Doubt { at: span, name: local.span, kind: uses::Kind::Alias(place.clone()) });
                        }
                        Some(if same { diag.fix(span, place) } else { diag })
                    }
                } else if let Some(turn) = local.part {
                    self.part_problem(&local, turn, span)
                } else if local.mutable {
                    None
                } else if local.param_of.is_some() {
                    Some(self.fixed_param(&local, span))
                } else {
                    Some(self.stays_so(&local, span))
                };
                let part = local.part.map(|turn| (turn, local.slot));
                return Some(Spot { slot: local.slot, root: local.ty.clone(), walks: vec![], ty: local.ty, span, problem, part });
            }
            A::Lent(e) => return self.way_to(e),
            A::Field(e, name) => {
                let spot = self.way_to(e)?;
                let ty = self.known(&spot.ty);
                let walk = self.walk_field(&ty, name);
                (spot, walk)
            }
            A::TupleField(e, index) => {
                let spot = self.way_to(e)?;
                let ty = self.known(&spot.ty);
                let walk = self.walk_tuple(&ty, *index, span);
                (spot, walk)
            }
            A::Index(e, index) => {
                let spot = self.way_to(e)?;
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
            }
            None => spot.ty = Type::Never,
        }
        Some(spot)
    }

    fn named_by(&mut self, first: usize, origin: Origin) {
        self.frame().locals[first..].iter_mut().for_each(|local| local.origin = origin);
    }

    /// A name of a `let`, a pattern or a lambda that is changed and cannot be.
    fn stays_so(&mut self, local: &Local, span: Span) -> Diag {
        let name = &local.name;
        if let Some((why, repair)) = &local.why {
            let diag = Diag::new("C030", span, format!("{name} {why}"));
            self.doubts.push(Doubt { at: span, name: local.span, kind: uses::Kind::Part });
            return match repair {
                Some((at, text)) => diag.fix(*at, *text),
                None => diag,
            };
        }
        let (what, front) = match local.origin {
            Origin::Let => {
                let at = Span { start: local.span.start, end: local.span.start };
                let alone = self.source[..at.start as usize].trim_end().ends_with("let");
                let repair = if alone { format!("let mut {name}") } else { format!("mut {name} in its let") };
                let diag = Diag::new("C030", span, format!("{name} cannot change: write {repair}"));
                return if self.text(local.span) == name { diag.fix(at, "mut ") } else { diag };
            }
            Origin::Item => {
                let msg = format!("{name} is a copy of the item: change xs[i] in for i in 0..xs.len(), or make a new list with .map(...)");
                return Diag::new("C030", span, msg);
            }
            Origin::Lambda(front) => ("is a parameter of a lambda", front),
            Origin::Case(front) => ("is from a pattern", front),
        };
        let copy = format!("let mut {name} = {name};");
        let diag = Diag::new("C030", span, format!("{name} {what} and cannot change: write {copy} before this, to change a copy"));
        self.doubts.push(Doubt { at: span, name: local.span, kind: uses::Kind::Copy(None) });
        match front {
            Some(at) => diag.fix(Span { start: at, end: at }, format!(" {copy}")),
            None => diag,
        }
    }

    /// A parameter that is changed, and has no mark that allows it.
    fn fixed_param(&mut self, local: &Local, span: Span) -> Diag {
        let name = &local.name;
        let at = local.span;
        let before = |text: &str| self.text(Span { start: at.start.saturating_sub(text.len() as u32), end: at.start }) == text;
        let insert = |at: u32| Span { start: at, end: at };
        // The result says what the change is for: a copy that is given back, or nothing but the change.
        let result = self.f.rets.first().map(|t| self.shallow(t));
        if name == "self" {
            if result.as_ref() == Some(&local.ty) {
                let diag =
                    Diag::new("C030", span, "self cannot change: write mut self to change a copy, or &mut self to change the caller's");
                let from = if before("&") { at.start - 1 } else { at.start };
                return diag.fix(Span { start: from, end: at.start }, "mut ");
            }
            let from = if before("&") { at.start - 1 } else { at.start };
            let copy = Fix { span: Span { start: from, end: at.start }, text: "mut ".into() };
            let lent = if before("&") { "mut " } else { "&mut " };
            self.doubts.push(Doubt { at: span, name: at, kind: uses::Kind::Lent(copy) });
            let msg = "self cannot change: write &mut self to change the caller's, or mut self to change a copy";
            return Diag::new("C030", span, msg).fix(insert(at.start), lent);
        }
        let ty = self.full(&local.ty);
        let after = |rest: &str| format!("{name} is a parameter and cannot change: write {rest}");
        // Everybody takes a number or a text for a copy: `while n > 0 { n -= 1; }`.
        if matches!(ty, Type::Int | Type::Float | Type::Bool | Type::Str) {
            let msg = after(&format!("mut {name} to change a copy, or {name}: &mut {ty} to change the caller's"));
            let lost = format!(
                "{name} is a copy that changes here, and nothing reads it after that: write {name}: &mut {ty}, and &mut in front of it in each call, to change the caller's, or mut {name} if that is meant"
            );
            let diag = Diag::new("C030", span, msg).fix(insert(at.start), "mut ");
            self.doubts.push(Doubt { at: span, name: at, kind: uses::Kind::Copy(Some(lost)) });
            return diag;
        }
        let msg =
            after(&format!("{name}: &mut {ty}, and &mut in front of it in each call, to change the caller's, or mut {name} for a copy"));
        let diag = Diag::new("C030", span, msg);
        // Only a function that gives the same type back can mean the copy. In any other one the change would be lost without a word.
        if result.map(|t| self.full(&t)) == Some(ty) {
            return diag.fix(insert(at.start), "mut ");
        }
        let rest = self.text(Span { start: at.end, end: local.param_of.map_or(at.end, |body| body.start) });
        let gap = rest.len() - rest.trim_start_matches([':', ' ']).len();
        let lent = rest[gap..].starts_with('&');
        let copy = Fix { span: insert(at.start), text: "mut ".into() };
        self.doubts.push(Doubt { at: span, name: at, kind: uses::Kind::Lent(copy) });
        diag.fix(insert(at.end + gap as u32 + u32::from(lent)), if lent { "mut " } else { "&mut " })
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
            None => self.check(value, &ty),
            Some(op) => {
                let right = self.right_of(op, &ty);
                let value = self.expr(value, Some(right.as_ref().unwrap_or(&ty)));
                if let Some(index) = self.operator(op, &ty) {
                    if let Some(problem) = spot.problem {
                        self.problem(problem);
                        return bad(span);
                    }
                    return self.assign_own(index, op, spot, value, span);
                }
                self.stepped(op, &ty, value, span)
            }
        };
        if let Some(problem) = spot.problem {
            self.problem(problem);
            return bad(span);
        }
        if op.is_none() {
            self.given_anew(place.span);
        }
        ex(ExprKind::Assign { place: self.taken(spot), op, value: Box::new(value) }, Type::Unit, span)
    }

    /// The place that a function of a library writes into. `lent` has the variables that this call already writes into.
    pub fn lent(&mut self, e: &ast::Expr, func: &str, lent: &mut Vec<u32>) -> Option<Place> {
        let e = e.plain();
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
        Some(self.taken(spot))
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
            Type::Int | Type::Float => true,
            Type::Letter(_) => {
                self.want(Want::Number, ty, span);
                true
            }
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
    fn variant_path(&self, name: &str) -> Option<String> {
        self.types.values().find_map(|t| match t {
            crate::Named::Done(Type::Enum(e)) if e.variants.iter().any(|(n, _)| &**n == name) => Some(format!("{}::{name}", e.name)),
            _ => None,
        })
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

/// Where a statement can be put in front of the others. Only in a block with a value: from another one the change of a copy would be lost.
fn front(b: &Block) -> Option<u32> {
    b.tail.as_ref().filter(|tail| tail.span.start > b.span.start).map(|_| b.span.start + 1)
}

fn front_of(e: &ast::Expr) -> Option<u32> {
    if let A::Block(b) = &e.kind {
        front(b)
    } else {
        None
    }
}

/// A variable and fields or items of it.
pub fn is_place(e: &ast::Expr) -> bool {
    match &e.kind {
        A::Name(_) => true,
        A::Field(e, _) | A::TupleField(e, _) | A::Lent(e) => is_place(e),
        A::Index(e, index) => is_place(e) && !matches!(index.kind, A::Range { .. }),
        _ => false,
    }
}

/// The variable that a place begins with
pub fn root(e: &ast::Expr) -> &str {
    match &e.kind {
        A::Name(name) => name,
        A::Field(e, _) | A::TupleField(e, _) | A::Index(e, _) | A::Lent(e) => root(e),
        _ => "",
    }
}

pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
