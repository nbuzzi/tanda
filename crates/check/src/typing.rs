//! Open types, how two types become one, what is converted, and the names that can be seen at a place.
use crate::copies;
use crate::expr::Join;
use crate::lends::{Lending, Turn};
use crate::settle::{Job, Pending};
use crate::wants::Want;
use crate::Cx;
use std::sync::Arc;
use tanda_core::hir::{Expr, ExprKind, Pat};
use tanda_core::types::Shape;
use tanda_core::{Diag, Span, Type, Value};

/// A slot with this bit is the position of a captured value. `settle` puts captured values after the arguments.
pub const CAPTURED: u32 = 1 << 30;
/// A slot with this bit is a place in the tree that is filled in when a type is known.
pub const HOLE: u32 = 1 << 31;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Fn,
    Lambda,
    Main,
    Test,
    Const,
    Contract,
}

#[derive(Default, Clone)]
pub struct Var {
    pub to: Option<Type>,
    /// What it is when nothing says otherwise, such as Json for `text.json()`
    pub default: Option<Type>,
}

/// The most parts of one type, with every name of a field, item and result in it. A struct or enum counts as one.
const MOST_PARTS: usize = 2_000;
/// The most parts of the types of all expressions as they are written
const MOST_TYPED: usize = 5_000_000;

/// Where a name is from. It says how it can be changed.
#[derive(Clone, Copy, PartialEq)]
pub enum Origin {
    Let,
    /// The item of a `for`
    Item,
    /// A parameter of a lambda. `let mut x = x;` can be put at this place.
    Lambda(Option<u32>),
    /// A pattern of `match` or `if let`, with the same
    Case(Option<u32>),
}

#[derive(Clone)]
pub struct Local {
    pub name: String,
    pub slot: u32,
    pub ty: Type,
    pub mutable: bool,
    /// Where its name was written
    pub span: Span,
    /// The body of the function, when this is one of its parameters
    pub param_of: Option<Span>,
    pub origin: Origin,
    /// A parameter with `&mut`: it can be lent on by its name alone.
    pub lent: bool,
    /// The arm or turn in which it stands for a part of a place, by its position in `Fun::turns`
    pub part: Option<usize>,
    /// Why it cannot change, after its name, with a repair. Better than what `origin` says
    pub why: Option<(String, Option<(Span, &'static str)>)>,
    /// The place that was written after `&mut` in `let e = &mut xs[0]`
    pub copy_of: Option<Span>,
}

pub struct Frame {
    pub id: usize,
    pub kind: Kind,
    pub locals: Vec<Local>,
    /// Slots of the frame outside
    pub captures: Vec<u32>,
    /// The loops around, from the outermost one
    pub loops: Vec<Loop>,
    pub tries: u32,
}

#[derive(Default)]
pub struct Loop {
    /// Without its quote
    pub label: Option<String>,
    /// It stands around the value of a `while let`, which a program sees as outside of the loop.
    pub hidden: bool,
    /// `for`, `while` or `loop`
    pub word: &'static str,
    /// It has a `break`.
    pub stops: bool,
    /// Of a `loop`: how the values of each `break` become one
    pub join: Option<Join>,
    /// Those values, when somebody uses them: the hole where the `break` goes, the value, and how many loops it leaves before
    pub values: Vec<(u32, Expr, u32)>,
}

/// A name that was found.
pub struct Found {
    pub local: Local,
    pub captured: bool,
}

/// What a function touches, and whom it calls.
#[derive(Default)]
pub struct Touch {
    pub uses: Vec<crate::effects::Use>,
    pub calls: Vec<u32>,
    /// What a function given to `par_map` calls, and where that `par_map` is
    pub several: Vec<(u32, Span)>,
    pub contract_uses: Vec<crate::effects::Use>,
    pub contract_calls: Vec<(u32, Span)>,
    pub contract: bool,
}

/// What is known about the function that is being checked. Types stay open until its end.
#[derive(Default)]
pub struct Fun {
    pub vars: Vec<Var>,
    /// Every change of `vars` with what was there before, so that a try can be taken back
    trail: Vec<(u32, Var)>,
    pub frames: Vec<Frame>,
    /// Of the frame where new slots go. For what is filled in later, this is not the innermost one.
    pub at: usize,
    /// By frame
    pub slots: Vec<u32>,
    pub rets: Vec<Type>,
    pub params: Vec<u32>,
    pub captured: Vec<u32>,
    pub kinds: Vec<Kind>,
    pub pending: Vec<Pending>,
    pub holes: Vec<Option<Expr>>,
    pub wants: Vec<(Want, Type, Span)>,
    /// What stands after `:` in the holes of f-strings, with the type of its value
    pub formats: Vec<(String, Type, Span)>,
    pub matches: Vec<(Type, Vec<Pat>, Span, bool)>,
    /// `x?` on a Result that may leave this frame
    pub leaving: Vec<(usize, Type, Span)>,
    /// Types that somebody has to know: parameters of lambdas
    pub must: Vec<(String, Type, Span)>,
    pub touch: Touch,
    /// Functions with type parameters that are used, with the types and the place
    pub uses: Vec<(u32, Vec<Type>, Span)>,
    /// The body had no mistakes until its end.
    pub clean: bool,
    /// Loops and matches over a place, by the number that `lent_later` gives them
    pub lendings: Vec<Option<Lending>>,
    pub turns: Vec<Turn>,
    /// The turns around what is being checked
    pub open: Vec<usize>,
    /// What comes next is the beginning of a place that was noted as a whole.
    pub inside: bool,
    /// A function of an `impl` that has no `self`
    pub no_self: bool,
}

pub fn ex(kind: ExprKind, ty: Type, span: Span) -> Expr {
    Expr { kind, ty, span }
}
pub fn cst(value: Value, ty: Type, span: Span) -> Expr {
    ex(ExprKind::Const(value), ty, span)
}
pub fn unit(span: Span) -> Expr {
    cst(Value::Unit, Type::Unit, span)
}
/// Takes the place of an expression with an error. Its type fits everywhere, so that one mistake gives one message.
pub fn bad(span: Span) -> Expr {
    cst(Value::Unit, Type::Never, span)
}
pub fn list(t: Type) -> Type {
    Type::List(Box::new(t))
}
pub fn option(t: Type) -> Type {
    Type::Option(Box::new(t))
}

/// Types without arguments, also by the names of other languages.
pub fn plain_type(name: &str) -> Option<Type> {
    Some(match name {
        "Int" | "int" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "usize" | "isize" => Type::Int,
        "Float" | "float" | "f32" | "f64" => Type::Float,
        "Str" | "String" | "str" | "string" => Type::Str,
        "Bool" | "bool" => Type::Bool,
        "Bytes" => Type::Bytes,
        "Json" => Type::Json,
        "Ptr" => Type::Ptr,
        "Range" => Type::Range,
        _ => return None,
    })
}

/// Where the value of an expression was written: the last one of a block.
pub fn value_span(e: &Expr) -> Span {
    match &e.kind {
        ExprKind::Block { items, value: true } => items.last().map_or(e.span, value_span),
        _ => e.span,
    }
}

impl Cx<'_> {
    // ---- open types ----

    pub fn fresh(&mut self) -> Type {
        self.f.vars.push(Var::default());
        Type::Var(self.f.vars.len() as u32 - 1)
    }

    /// The type, followed as far as it is known on the outside.
    pub fn shallow(&self, ty: &Type) -> Type {
        let mut ty = ty;
        while let Type::Var(v) = ty {
            match &self.f.vars[*v as usize].to {
                Some(next) => ty = next,
                None => break,
            }
        }
        ty.clone()
    }

    /// The parts of a type with everything that is known. In `let b = (a, a); let c = (b, b);` they double with each line.
    fn size(&self, ty: &Type) -> usize {
        copies::count(ty, &|t| if let Type::Var(v) = t { self.f.vars[*v as usize].to.as_ref() } else { None }, MOST_PARTS)
    }

    pub fn is_huge(&self, ty: &Type) -> bool {
        self.size(ty) > MOST_PARTS
    }

    /// Refuses an expression whose type is too large, and one after which all of them together are.
    pub fn bounded(&mut self, e: Expr) -> Expr {
        let size = self.size(&e.ty);
        let before = self.typed;
        self.typed = before.saturating_add(size);
        if size > MOST_PARTS {
            let msg = "this type has more than 2,000 parts: declare a struct for what is there several times, which counts as one";
            self.error("C023", e.span, msg);
            return bad(e.span);
        }
        if self.typed > MOST_TYPED {
            if before <= MOST_TYPED {
                let msg = "the types in this program have more than 5,000,000 parts together: declare structs, which count as one";
                self.error("C023", e.span, msg);
            }
            return bad(e.span);
        }
        e
    }

    /// The type with everything that is known filled in.
    pub fn full(&self, ty: &Type) -> Type {
        if self.is_huge(ty) {
            return Type::Never;
        }
        self.map(ty, &mut |v| v)
    }

    /// The final type. What nobody asked for, such as the items of a list that is always empty, is `()`.
    pub fn closed(&self, ty: &Type) -> Type {
        if self.is_huge(ty) {
            return Type::Never;
        }
        self.map(ty, &mut |v| match v {
            Type::Var(n) => self.f.vars[n as usize].default.clone().unwrap_or(Type::Unit),
            v => v,
        })
    }

    fn map(&self, ty: &Type, open: &mut dyn FnMut(Type) -> Type) -> Type {
        if !has_open(ty) {
            return ty.clone();
        }
        let mut go = |t: &Type| self.map(t, open);
        match ty {
            Type::Var(_) => match self.shallow(ty) {
                v @ Type::Var(_) => open(v),
                known => self.map(&known, open),
            },
            Type::List(t) => list(go(t)),
            Type::Option(t) => option(go(t)),
            Type::Map(k, v) => Type::Map(Box::new(go(k)), Box::new(go(v))),
            Type::Result(t, e) => Type::Result(Box::new(go(t)), Box::new(go(e))),
            Type::Tuple(items) => Type::Tuple(items.iter().map(go).collect()),
            Type::Fn(params, result) => {
                let params = params.iter().map(&mut go).collect();
                Type::Fn(params, Box::new(go(result)))
            }
            Type::Record(shape) => {
                let fields = shape.fields.iter().map(|(n, t)| (n.clone(), go(t))).collect();
                Type::Record(Arc::new(Shape { name: shape.name.clone(), fields }))
            }
            other => other.clone(),
        }
    }

    /// The type at a place that has to know it: runs what was waiting, and takes the default when there is one.
    pub fn known(&mut self, ty: &Type) -> Type {
        let mut now = self.shallow(ty);
        if matches!(now, Type::Var(_)) {
            self.solve();
            now = self.shallow(&now);
        }
        if let Type::Var(v) = now {
            if let Some(default) = self.f.vars[v as usize].default.clone() {
                self.fill(v, default.clone());
                return default;
            }
        }
        now
    }

    /// Makes two types the same one, without converting anything. False when they cannot be.
    pub fn unify(&mut self, a: &Type, b: &Type) -> bool {
        let (a, b) = (self.shallow(a), self.shallow(b));
        match (&a, &b) {
            (Type::Var(x), Type::Var(y)) if x == y => true,
            (Type::Var(x), Type::Var(y)) => {
                let default = self.f.vars[*x as usize].default.clone();
                if default.is_some() && self.f.vars[*y as usize].default.is_none() {
                    self.set(*y, Var { to: None, default });
                }
                self.fill(*x, b.clone());
                true
            }
            (Type::Never, _) | (_, Type::Never) => true,
            (Type::Var(v), t) | (t, Type::Var(v)) => {
                if self.contains(t, *v) {
                    return false;
                }
                self.fill(*v, t.clone());
                true
            }
            (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => self.unify(a, b),
            (Type::Map(a, b), Type::Map(c, d)) | (Type::Result(a, b), Type::Result(c, d)) => self.unify(a, c) && self.unify(b, d),
            (Type::Tuple(a), Type::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.unify(a, b)),
            (Type::Fn(a, r), Type::Fn(b, s)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.unify(a, b)) && self.unify(r, s),
            (Type::Record(a), Type::Record(b)) => {
                Arc::ptr_eq(a, b)
                    || !two_names(a, b)
                        && a.fields.len() == b.fields.len()
                        && a.fields.iter().zip(&b.fields).all(|((n, a), (m, b))| n == m && self.unify(a, b))
            }
            _ => a == b,
        }
    }

    /// The same, and nothing is changed when they do not fit.
    pub fn try_unify(&mut self, a: &Type, b: &Type) -> bool {
        let mark = self.mark();
        let fits = self.unify(a, b);
        if !fits {
            self.back(mark);
        }
        fits
    }

    fn set(&mut self, var: u32, to: Var) {
        let old = std::mem::replace(&mut self.f.vars[var as usize], to);
        self.f.trail.push((var, old));
    }

    pub fn fill(&mut self, var: u32, ty: Type) {
        let default = self.f.vars[var as usize].default.clone();
        self.set(var, Var { to: Some(ty), default });
    }

    pub fn set_default(&mut self, var: u32, ty: Type) {
        self.set(var, Var { to: None, default: Some(ty) });
    }

    /// A state of the open types to which `back` returns.
    pub fn mark(&self) -> usize {
        self.f.trail.len()
    }

    pub fn back(&mut self, mark: usize) {
        while self.f.trail.len() > mark {
            if let Some((var, old)) = self.f.trail.pop() {
                self.f.vars[var as usize] = old;
            }
        }
    }

    fn contains(&self, ty: &Type, var: u32) -> bool {
        match ty {
            Type::Var(v) => match &self.f.vars[*v as usize].to {
                Some(next) => self.contains(next, var),
                None => *v == var,
            },
            Type::List(t) | Type::Option(t) => self.contains(t, var),
            Type::Map(a, b) | Type::Result(a, b) => self.contains(a, var) || self.contains(b, var),
            Type::Tuple(items) => items.iter().any(|t| self.contains(t, var)),
            Type::Fn(params, r) => params.iter().any(|t| self.contains(t, var)) || self.contains(r, var),
            Type::Record(s) => s.fields.iter().any(|(_, t)| self.contains(t, var)),
            _ => false,
        }
    }

    // ---- conversions ----

    /// Makes an expression fit where `want` is expected, or reports that it does not.
    pub fn coerce(&mut self, e: Expr, want: &Type) -> Expr {
        let (mut have, want) = (self.shallow(&e.ty), self.shallow(want));
        let span = e.span;
        // What waits may know the type, and then the value can be converted.
        if matches!((&have, &want), (Type::Var(_), Type::Float | Type::Json)) {
            self.solve();
            have = self.shallow(&have);
        }
        match (&have, &want) {
            (Type::Never, _) | (_, Type::Never) => return e,
            (Type::Var(_), _) | (_, Type::Var(_)) => {}
            (Type::Json, Type::Json) => return e,
            (_, Type::Json) => {
                self.want(Want::Data, &have, value_span(&e));
                return match e.kind {
                    // These look the same inside of Json.
                    ExprKind::Const(v @ (Value::Bool(_) | Value::Int(_) | Value::Str(_))) => cst(v, want, span),
                    ExprKind::Const(Value::Float(x)) if x.is_finite() => cst(Value::Float(x), want, span),
                    _ => ex(ExprKind::ToJson(Box::new(e)), want, span),
                };
            }
            (Type::Int, Type::Float) => {
                return match e.kind {
                    ExprKind::Const(Value::Int(i)) => cst(Value::Float(i as f64), want, span),
                    _ => ex(ExprKind::IntToFloat(Box::new(e)), want, span),
                };
            }
            (Type::Range, Type::List(item)) if self.unify(item, &Type::Int) => {
                return ex(ExprKind::RangeToList(Box::new(e)), list(Type::Int), span);
            }
            (Type::Record(a), Type::Record(b)) if !two_names(a, b) && !same_order(a, b) && same_names(a, b) => {
                return self.reorder(e, a, b, &want);
            }
            _ => {}
        }
        if !self.unify(&have, &want) {
            self.mismatch(&e, &want);
            return bad(span);
        }
        e
    }

    /// A record with the same fields in another order: a new one, with each field taken from the value.
    fn reorder(&mut self, e: Expr, have: &Shape, want: &Shape, ty: &Type) -> Expr {
        let span = e.span;
        let slot = self.slot();
        let whole = e.ty.clone();
        let fields = want.fields.iter().map(|(name, field)| {
            let index = have.index(name).unwrap_or(0);
            let value = ex(ExprKind::Local(slot), whole.clone(), span);
            let value = ex(ExprKind::Field(Box::new(value), index as u32), have.fields[index].1.clone(), span);
            self.coerce(value, field)
        });
        let record = ex(ExprKind::Record(fields.collect()), ty.clone(), span);
        let keep = ex(ExprKind::Let { pat: Pat::Bind(slot), value: Box::new(e) }, Type::Unit, span);
        ex(ExprKind::Block { items: vec![keep, record], value: true }, ty.clone(), span)
    }

    pub fn mismatch(&mut self, e: &Expr, want: &Type) {
        let span = value_span(e);
        let (have, want) = (self.full(&e.ty), self.full(want));
        let mut diag = Diag::new("C023", span, format!("expected {want}, found {have}"));
        let (hint, fix) = match (&e.kind, &want) {
            // A literal is written in another way, and not converted.
            (ExprKind::Const(Value::Str(s)), Type::Int) => {
                (String::new(), s.parse::<i64>().is_ok().then(|| Repair::Instead(s.to_string())))
            }
            (ExprKind::Const(Value::Str(s)), Type::Float) => {
                (String::new(), s.parse::<f64>().is_ok().then(|| Repair::Instead(s.to_string())))
            }
            (ExprKind::Const(Value::Int(_)), Type::Str) => (String::new(), Some(Repair::Around("\"", "\""))),
            (ExprKind::Builtin { .. } | ExprKind::Call(..), Type::Result(t, e)) if **e == Type::Str && self.would_fit(&have, t) => {
                ("write try { ... } to go on after an error".into(), Some(Repair::Around("try { ", " }")))
            }
            _ => self.advice(&have, &want),
        };
        if !hint.is_empty() {
            diag.msg.push_str(": ");
            diag.msg.push_str(&hint);
        }
        let text = self.text(span);
        diag.fix = match fix {
            Some(Repair::After(suffix)) if is_postfix(text) => {
                Some(tanda_core::Fix { span: Span { start: span.end, end: span.end }, text: suffix })
            }
            Some(Repair::Instead(text)) => Some(tanda_core::Fix { span, text }),
            Some(Repair::Around(before, after)) if !text.is_empty() => {
                Some(tanda_core::Fix { span, text: format!("{before}{text}{after}") })
            }
            _ => None,
        };
        self.errors.push(diag);
    }

    /// What to write instead, in a few words.
    fn advice(&mut self, have: &Type, want: &Type) -> (String, Option<Repair>) {
        let after = |s: &str| (format!("write {s} after it"), Some(Repair::After(s.to_string())));
        let say = |s: &str| (s.to_string(), None);
        match (have, want) {
            (Type::Option(t), _) if !matches!(want, Type::Option(_)) && self.would_fit(t, want) => {
                (format!("take the {t} out with ? or .or(...)"), Some(Repair::After("?".into())))
            }
            (Type::Result(t, _), _) if !matches!(want, Type::Result(..)) && self.would_fit(t, want) => {
                (format!("take the {t} out with ? or .or(...)"), Some(Repair::After("?".into())))
            }
            (_, Type::Option(t)) if self.would_fit(have, t) => ("write Some(...)".into(), Some(Repair::Around("Some(", ")"))),
            (_, Type::Result(t, _)) if self.would_fit(have, t) => ("write Ok(...)".into(), Some(Repair::Around("Ok(", ")"))),
            (Type::Option(t), Type::Option(w)) if **t == Type::Json && matches!(**w, Type::Str | Type::Int | Type::Float | Type::Bool) => {
                (format!("write .map(|x| x.{}()) after it", w.to_string().to_lowercase()), None)
            }
            (Type::Json, Type::Str) => after(".str()"),
            (Type::Json, Type::Int) => after(".int()"),
            (Type::Json, Type::Float) => after(".float()"),
            (Type::Json, Type::Bool) => after(".bool()"),
            (Type::Json, Type::List(t)) if **t == Type::Json => after(".list()"),
            (Type::Json, _) if !has_open(want) && !matches!(want, Type::Fn(..) | Type::Unit) => after(&format!(".to::<{want}>()")),
            (Type::Float, Type::Int) => say("use .round(), .floor() or .ceil(), or begin with 0.0 instead of 0"),
            (Type::Str, Type::Int) => after(".int()"),
            (Type::Str, Type::Float) => after(".float()"),
            (Type::List(_) | Type::Str | Type::Map(..), Type::Bool) => say("write !x.is_empty()"),
            (Type::Int, Type::Bool) => say("compare it, as in x != 0"),
            (Type::Option(_), Type::Bool) => after(".is_some()"),
            (Type::Result(..), Type::Bool) => after(".is_ok()"),
            (_, Type::List(t)) if self.would_fit(have, t) => ("write [...]".into(), Some(Repair::Around("[", "]"))),
            (Type::Int | Type::Float | Type::Bool, Type::Str) => ("use str(...)".into(), Some(Repair::Around("str(", ")"))),
            (Type::List(t), Type::Str) if **t == Type::Str => say("use .join(\"\\n\")"),
            (Type::Record(s), Type::Str) if s.index("path").is_some() => after(".path"),
            (Type::List(_) | Type::Map(..) | Type::Record(_) | Type::Tuple(_), Type::Str) => say("use str(...) or .to_json()"),
            (Type::Int | Type::Option(_), Type::Ptr) => ("null is Ptr::NULL, and other addresses only come from a library".into(), None),
            (Type::Bytes, Type::Str) => after(".text()"),
            (Type::Str, Type::Bytes) => after(".bytes()"),
            (Type::List(t), Type::Bytes) if **t == Type::Int => after(".bytes()"),
            (Type::Unit, _) => say("this has no value"),
            (Type::Record(a), Type::Record(b)) => (difference(a, b), None),
            (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => match (&**a, &**b) {
                (Type::Record(a), Type::Record(b)) if !two_names(a, b) && !same_order(a, b) && same_names(a, b) => {
                    say("the fields are in another order: write them in the same order")
                }
                (Type::Record(a), Type::Record(b)) => (difference(a, b), None),
                (Type::Int, Type::Float) => say("use .map(|x| x.float())"),
                _ => say(""),
            },
            (Type::Map(k, _), Type::Record(_)) if **k == Type::Str => say("write the names without quotes: {name: value}"),
            (Type::Record(_), Type::Map(k, _)) if **k == Type::Str => say("write the names in quotes: {\"name\": value}"),
            _ => say(""),
        }
    }

    /// Would `have` be accepted where `want` is expected? Changes nothing.
    fn would_fit(&mut self, have: &Type, want: &Type) -> bool {
        if matches!(have, Type::Var(_) | Type::Unit) || matches!(want, Type::Var(_)) {
            return false;
        }
        let mark = self.mark();
        let fits = self.unify(have, want) || matches!((have, want), (Type::Int, Type::Float) | (Type::Range, Type::List(_)));
        self.back(mark);
        fits
    }

    pub fn text(&self, span: Span) -> &str {
        self.source.get(span.start as usize..span.end as usize).unwrap_or("")
    }

    pub fn want(&mut self, want: Want, ty: &Type, span: Span) {
        self.f.wants.push((want, ty.clone(), span));
    }

    // ---- frames and names ----

    pub fn enter(&mut self, kind: Kind, ret: Type) {
        let id = self.f.slots.len();
        self.f.slots.push(0);
        self.f.rets.push(ret);
        self.f.params.push(0);
        self.f.captured.push(0);
        self.f.kinds.push(kind);
        self.f.frames.push(Frame { id, kind, locals: vec![], captures: vec![], loops: vec![], tries: 0 });
        self.f.at = id;
    }

    /// The slots so far are the parameters of the frame.
    pub fn seal(&mut self, params: u32) {
        let at = self.f.at;
        self.f.params[at] = params;
    }

    pub fn leave(&mut self) -> Vec<u32> {
        let Some(frame) = self.f.frames.pop() else { return vec![] };
        self.f.captured[frame.id] = frame.captures.len() as u32;
        self.f.at = self.f.frames.last().map_or(0, |f| f.id);
        frame.captures
    }

    pub fn frame(&mut self) -> &mut Frame {
        self.f.frames.last_mut().expect("a frame is open while a body is checked")
    }

    pub fn kind(&mut self, kind: Kind) {
        let frame = self.frame();
        frame.kind = kind;
        let id = frame.id;
        self.f.kinds[id] = kind;
    }

    pub fn slot(&mut self) -> u32 {
        let slots = &mut self.f.slots[self.f.at];
        *slots += 1;
        *slots - 1
    }

    pub fn bind(&mut self, name: &str, ty: Type, mutable: bool, span: Span) -> u32 {
        let slot = self.slot();
        self.frame().locals.push(Local {
            name: name.to_string(),
            slot,
            ty,
            mutable,
            span,
            param_of: None,
            origin: Origin::Let,
            lent: false,
            part: None,
            why: None,
            copy_of: None,
        });
        slot
    }

    pub fn bind_at(&mut self, name: &str, ty: Type, slot: u32) {
        self.frame().locals.push(Local {
            name: name.to_string(),
            slot,
            ty,
            mutable: false,
            span: Span::default(),
            param_of: None,
            origin: Origin::Let,
            lent: false,
            part: None,
            why: None,
            copy_of: None,
        });
    }

    /// The last name is a parameter of the function with this body.
    pub fn param_place(&mut self, body: Span, lent: bool) {
        if let Some(local) = self.frame().locals.last_mut() {
            local.param_of = Some(body);
            local.lent = lent;
        }
    }

    pub fn unbind(&mut self) {
        self.frame().locals.pop();
    }

    /// Finds a name without capturing it.
    pub fn peek(&self, name: &str) -> Option<&Local> {
        self.f.frames.iter().rev().find_map(|f| f.locals.iter().rev().find(|l| l.name == name))
    }

    /// Finds a name. When it is outside of a lambda, every lambda in between captures it.
    pub fn find(&mut self, name: &str) -> Option<Found> {
        let frames = &mut self.f.frames;
        let (depth, mut local) = frames.iter().enumerate().rev().find_map(|(i, f)| {
            let local = f.locals.iter().rev().find(|l| l.name == name)?;
            Some((i, local.clone()))
        })?;
        for frame in &mut frames[depth + 1..] {
            let index = frame.captures.iter().position(|s| *s == local.slot).unwrap_or_else(|| {
                frame.captures.push(local.slot);
                frame.captures.len() - 1
            });
            local.slot = CAPTURED | index as u32;
        }
        Some(Found { captured: depth + 1 < frames.len(), local })
    }

    /// Leaves a hole in the tree. `job` fills it in when its types are known, and `ty` is its type.
    pub fn later(&mut self, job: Job, ty: Type, span: Span) -> Expr {
        let hole = self.f.holes.len();
        self.f.holes.push(None);
        self.f.pending.push(Pending { hole, ty: ty.clone(), job, span, at: self.f.at });
        ex(ExprKind::Local(HOLE | hole as u32), ty, span)
    }
}

/// How the text of an expression becomes right.
enum Repair {
    After(String),
    Around(&'static str, &'static str),
    Instead(String),
}

/// Can a method be written right after this text?
pub fn is_postfix(text: &str) -> bool {
    let mut depth = 0i32;
    let mut quoted = false;
    !text.is_empty()
        && text.chars().all(|c| {
            match c {
                '"' => quoted = !quoted,
                _ if quoted => {}
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => return depth > 0 || c.is_alphanumeric() || "_.:?".contains(c),
            }
            depth >= 0
        })
        && depth == 0
        && !quoted
}

fn has_open(ty: &Type) -> bool {
    match ty {
        Type::Var(_) => true,
        Type::List(t) | Type::Option(t) => has_open(t),
        Type::Map(a, b) | Type::Result(a, b) => has_open(a) || has_open(b),
        Type::Tuple(items) => items.iter().any(has_open),
        Type::Fn(params, r) => params.iter().any(has_open) || has_open(r),
        Type::Record(s) => s.name.is_none() && s.fields.iter().any(|(_, t)| has_open(t)),
        _ => false,
    }
}

/// Structs with different names never fit, whatever is in them.
pub fn two_names(a: &Shape, b: &Shape) -> bool {
    matches!((&a.name, &b.name), (Some(a), Some(b)) if a != b)
}
fn same_order(a: &Shape, b: &Shape) -> bool {
    a.fields.len() == b.fields.len() && a.fields.iter().zip(&b.fields).all(|(a, b)| a.0 == b.0)
}
pub fn same_names(a: &Shape, b: &Shape) -> bool {
    a.fields.len() == b.fields.len() && a.fields.iter().all(|(n, _)| b.index(n).is_some())
}

/// Why two records do not fit.
fn difference(have: &Shape, want: &Shape) -> String {
    if two_names(have, want) {
        return "two structs with different names never fit, copy the fields".into();
    }
    let missing: Vec<&str> = want.fields.iter().filter(|(n, _)| have.index(n).is_none()).map(|(n, _)| &**n).collect();
    if !missing.is_empty() {
        return format!("{} is missing", missing.join(", "));
    }
    let extra: Vec<&str> = have.fields.iter().filter(|(n, _)| want.index(n).is_none()).map(|(n, _)| &**n).collect();
    if !extra.is_empty() {
        return format!("{} is too much", extra.join(", "));
    }
    let other = have.fields.iter().find_map(|(n, t)| {
        let w = &want.fields[want.index(n)?].1;
        (w != t).then(|| format!("{n} is {t} and not {w}"))
    });
    other.unwrap_or_default()
}
