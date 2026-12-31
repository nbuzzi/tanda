//! The types of a program, also when the checker refuses it. The checker gives types only for a program without mistakes, so what it
//! complains about is taken out of the tree, piece by piece, until the rest passes. What was taken out keeps its parts:
//! `rows.siez.max()` becomes `{ let _ = rows; loop { } }`, and the type of `rows` is still found.
use crate::walk::{parts, pat_parts, type_parts, Node};
use std::collections::HashMap;
use tanda_core::ast::*;
use tanda_core::hir;
use tanda_core::{Diag, Span, Type};

/// A piece of a program that the checker can look at alone, because functions say their types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Piece {
    Main,
    Func(usize),
    Test(usize),
}

#[derive(Default)]
pub struct Types {
    /// By place: the type that an expression has by itself
    own: HashMap<Span, Type>,
    /// By place: the type that the place asked for, after conversions
    wanted: HashMap<Span, Type>,
    /// What the checker says about this piece, all of it
    pub errors: Vec<Diag>,
}

impl Types {
    pub fn of(&self, span: Span) -> Option<&Type> {
        self.own.get(&span).filter(|t| **t != Type::Never)
    }
    pub fn wanted(&self, span: Span) -> Option<&Type> {
        self.wanted.get(&span).filter(|t| **t != Type::Never)
    }
}

/// The checker stops at this many messages.
const CHECKER_STOPS: usize = 10;
const MOST_ROUNDS: usize = 40;

/// A panic of the checker is one message, and not the end of the server.
fn check(program: &Program, source: &str) -> Result<hir::Program, Vec<Diag>> {
    let run = std::panic::AssertUnwindSafe(|| tanda_check::check(program, source));
    std::panic::catch_unwind(run)
        .unwrap_or_else(|_| Err(vec![Diag::new("P000", Span::default(), "error inside of tanda: the checker cannot read this program")]))
}

/// The whole program: its messages, which are the ones that `tanda check` shows, or its types.
pub fn check_all(program: &Program, source: &str) -> Result<Types, Vec<Diag>> {
    let mut errors = match check(program, source) {
        Ok(hir) => {
            let mut types = Types::default();
            let tests = hir.tests.iter().map(|t| &t.1);
            // A generic function is shown as it was written, and not as one of its uses.
            let used = |f: &&hir::Func| hir.generics.iter().any(|g| g.span == f.span);
            hir.generics.iter().chain(hir.funcs.iter().filter(|f| !used(f))).chain(tests).chain([&hir.main]).for_each(|f| types.func(f));
            return Ok(types);
        }
        Err(errors) if errors.len() < CHECKER_STOPS => return Err(errors),
        Err(errors) => errors,
    };
    // There may be more than it says at once. Looked at piece by piece, each one has the same limit for itself.
    let pieces = (0..program.funcs.len()).map(Piece::Func).chain((0..program.tests.len()).map(Piece::Test)).chain([Piece::Main]);
    for piece in pieces {
        let found = types(program, source, piece).errors;
        // What a program needs is only known from the whole.
        errors.extend(found.into_iter().filter(|e| e.code != "C060"));
        if errors.len() > 500 {
            break;
        }
    }
    errors.sort_by_key(|e| (e.code != "C060", e.span.start, e.code));
    errors.dedup_by(|a, b| a.code == b.code && a.span == b.span);
    Err(errors)
}

pub fn types(program: &Program, source: &str, piece: Piece) -> Types {
    let mut out = Types::default();
    let mut program = alone(program, piece);
    let mut tried: HashMap<Span, u8> = HashMap::new();
    let mut all = true;
    for _ in 0..MOST_ROUNDS {
        let errors = match check(&program, source) {
            Ok(hir) => {
                let place = if let Piece::Func(i) = piece { program.funcs.get(i).map(|f| f.span) } else { None };
                out.collect(&hir, piece, place);
                return out;
            }
            Err(errors) => errors,
        };
        if all {
            // After the first round only what has nothing to do with the pieces that were taken out.
            let first = out.errors.is_empty();
            let near = |e: &Diag| tried.keys().any(|s| s.start <= e.span.end && e.span.start <= s.end);
            let more = errors.iter().filter(|e| first || (e.code != "C024" && e.code != "C060" && !near(e)));
            let more: Vec<Diag> = more.cloned().collect();
            out.errors.extend(more);
        }
        all &= errors.len() >= CHECKER_STOPS;
        for e in &errors {
            let times = tried.entry(e.span).or_default();
            *times += 1;
            Doctor { e, tried: *times }.program(&mut program);
        }
    }
    out
}

fn nothing(at: Span) -> Expr {
    let span = Span { start: at.end, end: at.end };
    Expr { kind: ExprKind::Loop(Block { span, ..Block::default() }), span }
}

fn is_nothing(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Loop(b) => b.stmts.is_empty() && b.tail.is_none(),
        ExprKind::Block(b) => b.stmts.is_empty() && b.tail.as_ref().is_some_and(|e| is_nothing(e)),
        _ => false,
    }
}

fn empty(span: Span) -> Block {
    Block { stmts: vec![], tail: Some(Box::new(nothing(span))), span }
}

/// The program with only this piece of it. The other functions keep their names and types.
fn alone(program: &Program, piece: Piece) -> Program {
    let funcs = program.funcs.iter().enumerate().map(|(i, f)| {
        if piece == Piece::Func(i) || f.owner.as_ref().is_some_and(|o| o.bare) {
            return f.clone();
        }
        let (name, params, defaults, result) = (f.name.clone(), f.params.clone(), f.defaults.clone(), f.result.clone());
        FnDecl {
            attrs: f.attrs.clone(),
            owner: f.owner.clone(),
            name,
            generics: f.generics.clone(),
            params,
            defaults,
            result,
            requires: vec![],
            ensures: vec![],
            body: empty(f.body.span),
            span: f.span,
        }
    });
    let tests = program.tests.iter().enumerate().filter(|(i, _)| piece == Piece::Test(*i));
    Program {
        needs: program.needs.clone(),
        imports: program.imports.clone(),
        consts: program.consts.clone(),
        aliases: program.aliases.clone(),
        structs: program.structs.clone(),
        enums: program.enums.clone(),
        interfaces: program.interfaces.clone(),
        impls: program.impls.clone(),
        classes: program.classes.clone(),
        funcs: funcs.collect(),
        externs: program.externs.clone(),
        tests: tests.map(|(_, t)| t.clone()).collect(),
        main: if piece == Piece::Main { program.main.clone() } else { empty(Span::default()) },
    }
}

/// Takes the smallest thing with a mistake out of the tree. The same mistake again: something larger.
struct Doctor<'a> {
    e: &'a Diag,
    tried: u8,
}

impl Doctor<'_> {
    fn here(&self, span: Span) -> bool {
        // What stands for the cursor has no length.
        span.start <= self.e.span.start && self.e.span.end <= span.end && (span.start < span.end || span == self.e.span)
    }

    fn program(&self, p: &mut Program) {
        let at = self.e.span;
        if self.e.code == "C060" {
            let kinds = tanda_core::Effect::ALL.map(tanda_core::Effect::word);
            let need = |kind: &&str| NeedDecl { kind: Name { text: kind.to_string(), span: at }, args: vec![], span: at };
            p.needs = kinds.iter().map(need).collect();
            return;
        }
        if self.tried > 12 {
            // Whatever it is, it is not found by its place.
            p.main = empty(p.main.span);
            p.tests.clear();
            p.funcs.iter_mut().for_each(|f| {
                f.requires.clear();
                f.ensures.clear();
                f.body = empty(f.body.span);
            });
            return;
        }
        if self.tried > 3 && p.needs.iter().any(|n| self.here(n.span)) {
            p.needs.clear();
        }
        let twice = self.e.code == "C011";
        let new = |name: &mut Name| name.text.push_str(&format!("'{}", at.start));
        let params = p.funcs.iter_mut().map(|f| &mut f.generics).chain(p.structs.iter_mut().map(|s| &mut s.generics));
        for param in params.chain(p.enums.iter_mut().map(|e| &mut e.generics)).flatten() {
            if param.name.span == at {
                return new(&mut param.name);
            }
            if param.bounds.iter().any(|b| b.span == at) {
                return param.bounds.retain(|b| b.span != at);
            }
        }
        // A mistake in the head of a class: what it says there is taken out, and the pieces are looked at without it.
        for c in &mut p.classes {
            if c.name.span == at {
                return new(&mut c.name);
            }
            c.requires.retain(|e| !self.here(e.span));
        }
        for s in &mut p.structs {
            if s.name.span == at {
                return new(&mut s.name);
            }
            for (name, ty) in &mut s.fields {
                if name.span == at {
                    return new(name);
                }
                if self.ty(ty) {
                    return;
                }
            }
        }
        for e in &mut p.enums {
            if e.name.span == at {
                return new(&mut e.name);
            }
            for (name, types) in &mut e.variants {
                if name.span == at {
                    return new(name);
                }
                if types.iter_mut().any(|t| self.ty(t)) {
                    return;
                }
            }
        }
        for c in &mut p.consts {
            if c.name.span == at {
                if twice {
                    return new(&mut c.name);
                }
                c.value = Expr { kind: ExprKind::Unit, span: c.value.span };
                return;
            }
            if c.ty.iter_mut().any(|t| self.ty(t)) {
                return;
            }
            if self.here(c.value.span) {
                // A constant has to have a value.
                c.value = Expr { kind: ExprKind::Unit, span: c.value.span };
                c.ty = None;
                return;
            }
        }
        for f in &mut p.funcs {
            if f.name.span == at {
                if twice || self.e.code == "C022" {
                    return new(&mut f.name);
                }
                // It ends without a value.
                f.body.stmts.extend(f.body.tail.take().map(|e| Stmt::Expr(*e)));
                f.body.tail = Some(Box::new(nothing(f.body.span)));
                return;
            }
            for (name, ty) in &mut f.params {
                if name.span == at {
                    return new(name);
                }
                if self.ty(ty) {
                    return;
                }
            }
            if f.defaults.iter().any(|e| self.here(e.span)) {
                // It has to be a constant, so nothing else can stand there.
                f.defaults.clear();
                return;
            }
            if f.result.iter_mut().any(|t| self.ty(t)) {
                return;
            }
            for list in [&mut f.requires, &mut f.ensures] {
                if let Some(i) = list.iter().position(|e| self.here(e.span)) {
                    if !self.expr(&mut list[i]) || self.tried > 3 {
                        list.remove(i);
                    }
                    return;
                }
            }
            if self.here(f.body.span) || f.body.span == at {
                if !self.block(&mut f.body) {
                    f.body = empty(f.body.span);
                }
                return;
            }
        }
        for t in &mut p.tests {
            if self.here(t.body.span) {
                if !self.block(&mut t.body) {
                    t.body = empty(t.body.span);
                }
                return;
            }
        }
        if !self.block(&mut p.main) && self.tried > 6 {
            p.main = empty(p.main.span);
        }
    }

    fn ty(&self, t: &mut TypeExpr) -> bool {
        if !self.here(t.span) {
            return false;
        }
        for part in type_parts(&mut t.kind) {
            if let Node::Type(t) = part {
                if self.ty(t) {
                    return true;
                }
            }
        }
        t.kind = TypeKind::Name("Json".into(), vec![]);
        true
    }

    fn pat(&self, p: &mut Pat) -> bool {
        if !self.here(p.span) {
            return false;
        }
        let done = pat_parts(&mut p.kind).into_iter().any(|part| if let Node::Pat(p) = part { self.pat(p) } else { false });
        if !done {
            if p.kind == PatKind::Any {
                return false;
            }
            p.kind = PatKind::Any;
        }
        true
    }

    /// False when there is nothing left to take out, so that whoever stands around it is next.
    fn block(&self, b: &mut Block) -> bool {
        for i in 0..b.stmts.len() {
            let gone = match &mut b.stmts[i] {
                Stmt::Expr(e) if self.here(e.span) => !self.expr(e),
                Stmt::Let { pat, ty, value, span, .. } if self.here(*span) => {
                    if ty.iter_mut().any(|t| self.ty(t)) {
                        return true;
                    }
                    if self.here(pat.span) && !self.here(value.span) {
                        // The pattern does not fit the value. Its names stay, without a type.
                        if self.tried == 1 {
                            wrap(value);
                            return true;
                        }
                        !self.pat(pat)
                    } else {
                        !self.expr(value)
                    }
                }
                _ => continue,
            };
            if gone {
                b.stmts.remove(i);
            }
            return true;
        }
        match &mut b.tail {
            Some(e) if self.here(e.span) => {
                if !self.expr(e) {
                    b.tail = Some(Box::new(nothing(b.span)));
                }
                true
            }
            _ => false,
        }
    }

    fn expr(&self, e: &mut Expr) -> bool {
        if !self.here(e.span) {
            return false;
        }
        let lambda = matches!(e.kind, ExprKind::Lambda { .. });
        for part in parts(&mut e.kind) {
            let done = match part {
                Node::Expr(e) => self.expr(e),
                Node::Block(b) => self.here(b.span) && self.block(b),
                // The type of an argument of a lambda is not known. Without it nothing in the lambda means anything.
                Node::Pat(p) => !lambda && self.pat(p),
                Node::Type(t) => self.ty(t),
                Node::Name(_) => false,
            };
            if done {
                return true;
            }
        }
        let span = e.span;
        if self.e.code == "C040" && self.tried == 1 {
            if let ExprKind::Match { arms, .. } = &mut e.kind {
                arms.push(Arm { pat: Pat { kind: PatKind::Any, span: Span::default() }, guard: None, body: nothing(span) });
                return true;
            }
        }
        // The value has the wrong type for its place, and may be right by itself.
        if self.e.code == "C023" && self.tried == 1 && self.e.span == span {
            wrap(e);
            return true;
        }
        if is_nothing(e) {
            return false;
        }
        // Only its parts stay, each with its own type. In a second round not even they.
        let mut stmts = vec![];
        if self.tried < 3 && !lambda {
            let compound = matches!(
                e.kind,
                ExprKind::If { .. }
                    | ExprKind::IfLet { .. }
                    | ExprKind::Match { .. }
                    | ExprKind::While { .. }
                    | ExprKind::WhileLet { .. }
                    | ExprKind::For { .. }
                    | ExprKind::Label(..)
            );
            for part in parts(&mut e.kind) {
                if let Node::Expr(e) = part {
                    let value = std::mem::replace(e, nothing(span));
                    stmts.push(kept(value));
                    if compound {
                        // The others may use the names of a pattern.
                        break;
                    }
                }
            }
        }
        *e = Expr { kind: ExprKind::Block(Block { stmts, tail: Some(Box::new(nothing(span))), span }), span };
        true
    }
}

fn kept(value: Expr) -> Stmt {
    let pat = Pat { kind: PatKind::Any, span: Span { start: value.span.start, end: value.span.start } };
    Stmt::Let { pat, mutable: false, ty: None, span: value.span, value }
}

/// The value is still there, and does not have to fit its place any more.
fn wrap(e: &mut Expr) {
    let span = e.span;
    let value = std::mem::replace(e, nothing(span));
    *e = Expr { kind: ExprKind::Block(Block { stmts: vec![kept(value)], tail: Some(Box::new(nothing(span))), span }), span };
}

// ---- from the finished tree ----

impl Types {
    fn collect(&mut self, p: &hir::Program, piece: Piece, place: Option<Span>) {
        match piece {
            Piece::Main => self.func(&p.main),
            Piece::Func(_) => p.generics.iter().chain(&p.funcs).find(|f| Some(f.span) == place).into_iter().for_each(|f| self.func(f)),
            Piece::Test(_) => p.tests.iter().for_each(|t| self.func(&t.1)),
        }
    }

    fn func(&mut self, f: &hir::Func) {
        f.requires.iter().chain(&f.ensures).chain([&f.body]).for_each(|e| self.expr(e));
    }

    fn expr(&mut self, e: &hir::Expr) {
        use hir::ExprKind as K;
        if !matches!(e.kind, K::Let { .. }) {
            let known = self.wanted.get(&e.span).is_some_and(|t| *t != Type::Never);
            if !known {
                self.wanted.insert(e.span, e.ty.clone());
            }
            // The one inside of a conversion comes later, and is what was written.
            if e.ty != Type::Never || !self.own.contains_key(&e.span) {
                self.own.insert(e.span, e.ty.clone());
            }
        }
        let place = |cx: &mut Self, p: &hir::Place| {
            cx.own.extend(p.before.iter().cloned());
            for step in &p.path {
                if let hir::Step::Index(e) = step {
                    cx.expr(e);
                }
            }
        };
        match &e.kind {
            K::Const(_) | K::Local(_) | K::FuncRef(_) | K::Break(_) | K::Continue(_) | K::Return(None) => {}
            K::Block { items, .. } | K::List(items) | K::Tuple(items) | K::Record(items) | K::Variant(_, items) | K::Call(_, items) => {
                items.iter().for_each(|e| self.expr(e))
            }
            K::Let { value, .. } => self.expr(value),
            K::Take(p) => place(self, p),
            K::Assign { place: p, value, .. } => {
                place(self, p);
                self.expr(value);
            }
            K::Unary(_, e)
            | K::IntToFloat(e)
            | K::RangeToList(e)
            | K::ToJson(e)
            | K::Field(e, _)
            | K::JsonField(e, _)
            | K::Try(e)
            | K::Return(Some(e)) => self.expr(e),
            K::Propagate { value, .. } => self.expr(value),
            K::Binary(_, a, b) | K::Index(a, b) | K::Slice(a, b) | K::While(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            K::Range { from, to, .. } => {
                self.expr(from);
                self.expr(to);
            }
            K::CallValue(f, args) => {
                self.expr(f);
                args.iter().for_each(|e| self.expr(e));
            }
            K::Builtin { change, args, .. } => {
                change.iter().for_each(|p| place(self, p));
                args.iter().for_each(|e| self.expr(e));
            }
            K::Extern(_, args) => args.iter().for_each(|a| match a {
                hir::Arg::Value(e) => self.expr(e),
                hir::Arg::Place(p) => place(self, p),
            }),
            K::Lambda(l) => self.expr(&l.body),
            K::Map(pairs) => pairs.iter().for_each(|(k, v)| {
                self.expr(k);
                self.expr(v);
            }),
            K::Update { base, fields } => {
                self.expr(base);
                fields.iter().for_each(|(_, e)| self.expr(e));
            }
            K::If(cond, then, other) => {
                self.expr(cond);
                self.expr(then);
                other.iter().for_each(|e| self.expr(e));
            }
            K::Match { value, arms } => {
                self.expr(value);
                for arm in arms {
                    arm.guard.iter().for_each(|e| self.expr(e));
                    self.expr(&arm.body);
                }
            }
            K::For { iter, body, .. } => {
                self.expr(iter);
                self.expr(body);
            }
            K::Assert { cond, msg, .. } => {
                self.expr(cond);
                msg.iter().for_each(|e| self.expr(e));
            }
            K::Interp(parts) => parts.iter().for_each(|p| {
                if let hir::Part::Value(e, _) = p {
                    self.expr(e);
                }
            }),
        }
    }
}
