//! Checks a program, and then the tree that comes out: a second, much simpler checker that knows nothing of the first one.
#![allow(dead_code)]
use std::collections::HashMap;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::*;
use tanda_core::types::signature;
use tanda_core::{builtins, CType, Change, Diag, Error, Extern, Host, Need, Type, Value};

pub fn parse(source: &str) -> tanda_core::ast::Program {
    tanda_syntax::parse(source).unwrap_or_else(|d| panic!("parser: {}\n{source}", render(&d, source)))
}

fn render(diags: &[Diag], source: &str) -> String {
    diags.iter().map(|d| d.render(source)).collect::<Vec<_>>().join("\n")
}

/// Accepts the program, or fails with its messages. The tree has to be sound.
pub fn ok(source: &str) -> Program {
    match tanda_check::check(&parse(source), source) {
        Ok(p) => {
            sound(&p, source);
            if let Ok(value) = run(&p) {
                assert!(holds(&value, &p.main.result), "{value:?} is not {}\n{source}", p.main.result);
            }
            p
        }
        Err(d) => panic!("refused:\n{}\n---\n{source}", render(&d, source)),
    }
}

/// Files say the same whatever their name is, and nothing else works.
struct Outside;

impl Host for Outside {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        match name {
            "read" => Ok(Value::str("a,b\n1,2\n")),
            "exists" => Ok(Value::Bool(true)),
            "files" => Ok(Value::list(vec![])),
            _ => Err(Error::new("R011", format!("{name} is not there"))),
        }
    }
    /// Gives something of the right type, and writes into what it may write.
    fn foreign(&self, f: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        for (arg, ty) in args.iter_mut().zip(&f.params) {
            assert!(holds(arg, &ty.argument()), "{arg:?} for {ty:?}");
            if let (Value::Bytes(bytes), CType::Out) = (arg, ty) {
                std::sync::Arc::make_mut(bytes).iter_mut().for_each(|b| *b = b.wrapping_add(1));
            }
        }
        Ok(match f.result.map_or(Type::Unit, CType::result) {
            Type::Int => Value::Int(args.len() as i64),
            Type::Float => Value::Float(0.5),
            Type::Bool => Value::Bool(true),
            Type::Ptr => Value::Ptr(8),
            Type::Option(_) => Value::some(Value::str("é")),
            _ => Value::Unit,
        })
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

pub fn run(p: &Program) -> Result<Value, Error> {
    tanda_vm::run(p, &Outside, &tanda_vm::Limits { seconds: 10, steps: 1_000_000, ..Default::default() })
}

/// Runs a program that is accepted: its value, or its error.
pub fn value(source: &str) -> String {
    match run(&ok(source)) {
        Ok(v) => format!("{v:?}"),
        Err(e) => e.to_string(),
    }
}

/// The type of the result of a program that is accepted.
pub fn gives(source: &str) -> String {
    ok(source).main.result.to_string()
}

pub fn errors(source: &str) -> Vec<Diag> {
    match tanda_check::check(&parse(source), source) {
        Ok(_) => panic!("accepted:\n{source}"),
        Err(d) => {
            mends(source);
            d
        }
    }
}

/// What is wrong with a text, whether the parser or the checker says it
fn wrong(source: &str) -> Vec<Diag> {
    match tanda_syntax::parse(source) {
        Ok(p) => tanda_check::check(&p, source).err().unwrap_or_default(),
        Err(d) => d,
    }
}

/// Each repair leads somewhere: the text after it, and after those that it asks for, is accepted or has fewer mistakes.
pub fn mends(source: &str) {
    let all = wrong(source);
    for d in &all {
        let Some(mut fix) = d.fix.clone() else { continue };
        assert!(!fix.text.is_empty(), "{}: a repair that only takes away\n{source}", d.msg);
        // Behind a mistyped name there may be another mistake.
        if d.msg.contains("did you mean") {
            continue;
        }
        let (mut text, mut left) = (source.to_string(), vec![]);
        for _ in 0..12 {
            text.replace_range(fix.span.start as usize..fix.span.end as usize, &fix.text);
            left = wrong(&text);
            let Some(next) = left.iter().find_map(|d| d.fix.clone()) else { break };
            fix = next;
        }
        let (before, after) = (render(&all, source), render(&left, &text));
        assert!(left.len() < all.len(), "the repair of \"{}\" leads nowhere\n{before}\n---\n{after}\n{text}", d.msg);
    }
}

/// Exactly one message, as `CODE message fix: text`, without its place.
pub fn error(source: &str) -> String {
    let d = errors(source);
    assert_eq!(d.len(), 1, "one message expected:\n{}\n---\n{source}", render(&d, source));
    assert!(!d[0].msg.contains('\n'));
    let fix = d[0].fix.as_ref().map_or(String::new(), |f| format!(" fix: {}", f.text));
    format!("{} {}{fix}", d[0].code, d[0].msg)
}

/// The text after its fixes were applied, until it is accepted.
pub fn fixed(source: &str) -> String {
    let mut text = source.to_string();
    for _ in 0..5 {
        let found = match tanda_check::check(&parse(&text), &text) {
            Ok(p) => {
                sound(&p, &text);
                return text;
            }
            Err(d) => d,
        };
        let fix = found[0].fix.clone().unwrap_or_else(|| panic!("no fix: {}\n{text}", render(&found, &text)));
        text.replace_range(fix.span.start as usize..fix.span.end as usize, &fix.text);
    }
    panic!("still wrong:\n{text}")
}

pub fn sound(p: &Program, source: &str) {
    for f in p.funcs.iter().chain([&p.main]).chain(p.tests.iter().map(|t| &t.1)) {
        assert_eq!(f.types.len(), f.params as usize, "the types of the parameters of {}", f.name);
        f.types.iter().chain([&f.result]).for_each(closed);
        let slots = (0..).zip(f.types.iter().cloned()).collect();
        let mut b = Body { p, slots, count: f.slots, ret: f.result.clone(), loops: 0, source };
        assert!(f.params <= f.result_slot && f.result_slot < f.slots, "result slot of {}", f.name);
        b.slots.insert(f.result_slot, f.result.clone());
        f.requires.iter().chain(&f.ensures).for_each(|e| {
            b.expr(e);
            b.same(&e.ty, &Type::Bool, e);
        });
        b.expr(&f.body);
        b.same(&f.body.ty, &f.result, &f.body);
    }
}

fn closed(ty: &Type) {
    match ty {
        Type::Var(_) | Type::Param(_) | Type::Letter(_) => panic!("open type {ty:?}"),
        Type::List(t) | Type::Option(t) => closed(t),
        Type::Map(a, b) | Type::Result(a, b) => {
            closed(a);
            closed(b)
        }
        Type::Tuple(items) => items.iter().for_each(closed),
        Type::Fn(p, r) => {
            p.iter().for_each(closed);
            closed(r)
        }
        Type::Record(s) => s.fields.iter().for_each(|(_, t)| closed(t)),
        Type::Enum(e) => e.variants.iter().for_each(|(_, a)| a.iter().for_each(closed)),
        _ => {}
    }
}

/// The same data in the same places: names of records may be missing, and nothing else may differ.
pub fn fits(a: &Type, b: &Type) -> bool {
    match (a, b) {
        (Type::Never, _) | (_, Type::Never) => true,
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => fits(a, b),
        (Type::Map(a, b), Type::Map(c, d)) | (Type::Result(a, b), Type::Result(c, d)) => fits(a, c) && fits(b, d),
        (Type::Tuple(a), Type::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| fits(a, b)),
        (Type::Fn(a, r), Type::Fn(b, s)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| fits(a, b)) && fits(r, s),
        (Type::Record(a), Type::Record(b)) => {
            (a.name.is_none() || b.name.is_none() || a.name == b.name)
                && a.fields.len() == b.fields.len()
                && a.fields.iter().zip(&b.fields).all(|(x, y)| x.0 == y.0 && fits(&x.1, &y.1))
        }
        _ => a == b,
    }
}

/// Is this value one of the type?
pub fn holds(v: &Value, ty: &Type) -> bool {
    match (v, ty) {
        (Value::Unit, Type::Unit) | (Value::Bool(_), Type::Bool) | (Value::Int(_), Type::Int) | (Value::Float(_), Type::Float) => true,
        (Value::Ptr(_), Type::Ptr) | (Value::Bytes(_), Type::Bytes) | (Value::Func(_), Type::Fn(..)) => true,
        (_, Type::Never) | (Value::Str(_), Type::Str) | (Value::Range(..), Type::Range) | (Value::None, Type::Option(_)) => true,
        (Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_), Type::Json) => true,
        (Value::List(items), Type::Json) => items.iter().all(|i| holds(i, ty)),
        (Value::Map(m), Type::Json) => m.iter().all(|(k, v)| holds(&k.0, &Type::Str) && holds(v, ty)),
        (Value::List(items), Type::List(t)) => items.iter().all(|i| holds(i, t)),
        (Value::Map(m), Type::Map(k, v)) => m.iter().all(|(a, b)| holds(&a.0, k) && holds(b, v)),
        (Value::Tuple(items), Type::Tuple(types)) => items.len() == types.len() && items.iter().zip(types).all(|(i, t)| holds(i, t)),
        (Value::Record(r), Type::Record(s)) => {
            r.names.len() == s.fields.len()
                && r.names.iter().zip(&s.fields).all(|(n, (m, _))| n == m)
                && r.fields.iter().zip(&s.fields).all(|(v, (_, t))| holds(v, t))
        }
        (Value::Some(v), Type::Option(t)) | (Value::Ok(v), Type::Result(t, _)) | (Value::Err(v), Type::Result(_, t)) => holds(v, t),
        (Value::Enum(e), Type::Enum(t)) => {
            let types = &t.variants[e.variant as usize].1;
            e.of.name == t.name && e.args.len() == types.len() && e.args.iter().zip(types).all(|(v, t)| holds(v, t))
        }
        _ => false,
    }
}

struct Body<'a> {
    p: &'a Program,
    slots: HashMap<u32, Type>,
    count: u32,
    ret: Type,
    /// How many loops are around
    loops: u32,
    source: &'a str,
}

impl Body<'_> {
    fn fail(&self, e: &Expr, msg: String) -> ! {
        panic!("unsound: {msg}\nin {e:?}\n---\n{}", self.source)
    }

    fn same(&self, a: &Type, b: &Type, e: &Expr) {
        if !fits(a, b) {
            self.fail(e, format!("{a} is not {b}"));
        }
    }

    fn put(&mut self, slot: u32, ty: &Type, e: &Expr) {
        if slot >= self.count {
            self.fail(e, format!("slot {slot} of {}", self.count));
        }
        if let Some(old) = self.slots.insert(slot, ty.clone()) {
            // A slot is only written twice by patterns of the same place.
            self.same(&old, ty, e);
        }
    }

    fn pat(&mut self, p: &Pat, ty: &Type, e: &Expr) {
        match (p, ty) {
            // Never reached, and its names may still be used after it.
            (Pat::Bind(slot), Type::Never) => drop(self.slots.insert(*slot, Type::Never)),
            (Pat::Tuple(items) | Pat::Variant(_, items) | Pat::Or(items), Type::Never) => items.iter().for_each(|p| self.pat(p, ty, e)),
            (Pat::Record(fields), Type::Never) => fields.iter().for_each(|(_, p)| self.pat(p, ty, e)),
            (_, Type::Never) => {}
            (Pat::Any, _) => {}
            (Pat::Bind(slot), _) => self.put(*slot, ty, e),
            (Pat::Literal(v), _) if holds(v, ty) => {}
            (Pat::Range(..), Type::Int | Type::Json) => {}
            (Pat::Tuple(items), Type::Tuple(types)) if items.len() == types.len() => {
                items.iter().zip(types).for_each(|(p, t)| self.pat(p, t, e));
            }
            (Pat::Variant(0, items), Type::Option(_)) if items.is_empty() => {}
            (Pat::Variant(1, items), Type::Option(t)) if items.len() == 1 => self.pat(&items[0], t, e),
            (Pat::Variant(i @ 0..=1, items), Type::Result(t, u)) if items.len() == 1 => self.pat(&items[0], if *i == 0 { t } else { u }, e),
            (Pat::Variant(i, items), Type::Enum(of)) if items.len() == of.variants[*i as usize].1.len() => {
                items.iter().zip(&of.variants[*i as usize].1).for_each(|(p, t)| self.pat(p, t, e));
            }
            (Pat::Record(fields), Type::Record(s)) => fields.iter().for_each(|(i, p)| self.pat(p, &s.fields[*i as usize].1, e)),
            (Pat::Or(items), _) => items.iter().for_each(|p| self.pat(p, ty, e)),
            _ => self.fail(e, format!("pattern {p:?} on {ty}")),
        }
    }

    fn place(&mut self, place: &Place, e: &Expr) -> Type {
        let Some(mut ty) = self.slots.get(&place.slot).cloned() else { self.fail(e, format!("slot {} is empty", place.slot)) };
        for step in &place.path {
            ty = match (step, ty) {
                (Step::Field(i), Type::Record(s)) => s.fields[*i as usize].1.clone(),
                (Step::Field(i), Type::Tuple(t)) => t[*i as usize].clone(),
                (Step::Case(0), Type::Option(t)) => *t,
                // Which case it is does not stand here, so one of them has to have such a value.
                (Step::Case(0), Type::Result(..)) => Type::Never,
                (Step::Case(i), Type::Enum(of)) => {
                    assert!(of.variants.iter().any(|(_, types)| types.len() > *i as usize));
                    Type::Never
                }
                (Step::Index(i), Type::List(t)) => {
                    self.is(i, &Type::Int);
                    *t
                }
                (Step::Index(i), Type::Map(k, v)) => {
                    self.is(i, &k);
                    *v
                }
                (Step::Index(i), Type::Json) => {
                    self.expr(i);
                    assert!(matches!(i.ty, Type::Int | Type::Str));
                    Type::Json
                }
                (_, Type::Never) => Type::Never,
                (_, ty) => self.fail(e, format!("a step into {ty}")),
            };
        }
        ty
    }

    fn is(&mut self, e: &Expr, ty: &Type) {
        self.expr(e);
        self.same(&e.ty, ty, e);
    }

    fn field(&self, of: &Type, i: u32, e: &Expr) -> Type {
        match of {
            Type::Record(s) => s.fields[i as usize].1.clone(),
            Type::Tuple(t) => t[i as usize].clone(),
            _ => self.fail(e, format!("field {i} of {of}")),
        }
    }

    fn expr(&mut self, e: &Expr) {
        closed(&e.ty);
        let ty = &e.ty;
        match &e.kind {
            ExprKind::Const(v) => {
                if !holds(v, ty) || *ty == Type::Never {
                    self.fail(e, format!("{v:?} is not {ty}"));
                }
            }
            ExprKind::Local(slot) => match self.slots.get(slot).cloned() {
                Some(t) => self.same(&t, ty, e),
                None => self.fail(e, format!("slot {slot} is empty")),
            },
            ExprKind::FuncRef(i) => {
                let f = &self.p.funcs[*i as usize];
                let Type::Fn(params, r) = ty else { self.fail(e, "not a function".into()) };
                assert_eq!(params.len(), f.types.len());
                params.iter().zip(&f.types).for_each(|(a, b)| self.same(a, b, e));
                self.same(r, &f.result, e);
            }
            ExprKind::Block { items, value } => {
                items.iter().for_each(|i| self.expr(i));
                match (items.last(), value) {
                    (Some(last), true) => self.same(&last.ty, ty, e),
                    (None, true) => self.fail(e, "an empty block with a value".into()),
                    _ => self.same(ty, &Type::Unit, e),
                }
            }
            ExprKind::Let { pat, value } => {
                self.expr(value);
                // The type of the place is the one that later uses see.
                self.pat(pat, &value.ty, e);
            }
            ExprKind::Assign { place, op, value } => {
                self.expr(value);
                let to = self.place(place, e);
                self.same(&value.ty, &to, e);
                if op.is_some() && !matches!(to, Type::Int | Type::Float | Type::Str | Type::Bytes | Type::List(_)) {
                    self.fail(e, format!("{op:?} on {to}"));
                }
                if matches!(to, Type::Str | Type::Bytes | Type::List(_)) && !matches!(op, None | Some(BinOp::Add)) {
                    self.fail(e, format!("{op:?} on {to}"));
                }
            }
            ExprKind::Unary(op, a) => {
                self.is(a, ty);
                let fine = match op {
                    UnOp::Neg => matches!(ty, Type::Int | Type::Float | Type::Never),
                    UnOp::Not => *ty == Type::Bool,
                };
                assert!(fine, "{op:?} on {ty}");
            }
            ExprKind::Binary(op, a, b) => {
                self.expr(a);
                self.expr(b);
                self.same(&a.ty, &b.ty, e);
                use BinOp::*;
                if a.ty == Type::Never || b.ty == Type::Never {
                    return;
                }
                let fine = match op {
                    Add => matches!(a.ty, Type::Int | Type::Float | Type::Str | Type::Bytes | Type::List(_)) && fits(&a.ty, ty),
                    Sub | Mul | Div | Rem => matches!(a.ty, Type::Int | Type::Float) && a.ty == *ty,
                    And | Or => a.ty == Type::Bool && *ty == Type::Bool,
                    Eq | Ne => *ty == Type::Bool,
                    _ => *ty == Type::Bool && ordered(&a.ty),
                };
                if !fine {
                    self.fail(e, format!("{op:?} on {}", a.ty));
                }
            }
            ExprKind::IntToFloat(a) => {
                self.is(a, &Type::Int);
                assert_eq!(*ty, Type::Float);
            }
            ExprKind::RangeToList(a) => {
                self.is(a, &Type::Range);
                self.same(ty, &Type::List(Box::new(Type::Int)), e);
            }
            ExprKind::ToJson(a) => {
                self.expr(a);
                assert_eq!(*ty, Type::Json);
            }
            ExprKind::Call(i, args) => {
                let f = &self.p.funcs[*i as usize];
                assert_eq!(args.len(), f.types.len());
                assert!(f.changes.is_empty(), "a call without places");
                for (a, t) in args.iter().zip(&f.types) {
                    self.expr(a);
                    self.same(&a.ty, t, e);
                }
                self.same(&f.result, ty, e);
            }
            ExprKind::Lend(i, args) => {
                let f = &self.p.funcs[*i as usize];
                assert_eq!(args.len(), f.types.len());
                let places = (0..).zip(args).filter(|(_, a)| matches!(a, Arg::Place(_))).map(|(i, _): (u32, _)| i);
                assert!(!f.changes.is_empty() && places.eq(f.changes.iter().copied()), "places for {:?}", f.changes);
                for (arg, t) in args.iter().zip(&f.types) {
                    match arg {
                        Arg::Value(v) => self.is(v, t),
                        Arg::Place(place) => {
                            let to = self.place(place, e);
                            self.same(&to, t, e);
                        }
                    }
                }
                self.same(&f.result, ty, e);
            }
            ExprKind::Within { parts, body } => {
                assert!(!parts.is_empty());
                for (i, one) in parts.iter().enumerate() {
                    let to = self.place(&one.place, e);
                    self.same(&to, &one.ty, e);
                    let quiet = |s: &Step| !matches!(s, Step::Index(i) if !matches!(i.kind, ExprKind::Const(_) | ExprKind::Local(_)));
                    assert!(one.place.path.iter().all(quiet), "a step that does something");
                    if parts[..i].iter().any(|other| overlap(&other.place, &one.place)) || uses(body, &one.place) {
                        self.fail(e, format!("{:?} is lent and used", one.place));
                    }
                }
                parts.iter().for_each(|one| self.put(one.slot, &one.ty, e));
                self.is(body, ty);
            }
            ExprKind::CallValue(f, args) => {
                self.expr(f);
                let Type::Fn(params, r) = &f.ty else { self.fail(e, format!("a call of {}", f.ty)) };
                assert_eq!(params.len(), args.len());
                args.iter().zip(params).for_each(|(a, p)| self.is(a, p));
                self.same(r, ty, e);
            }
            ExprKind::Builtin { id, types, change, args } => {
                let b = &builtins::ALL[*id as usize];
                let sig = signature(b.sig);
                assert_eq!(sig.changes, change.is_some(), "{}", b.name);
                let mut found: Vec<Type> = change.iter().map(|p| self.place(p, e)).collect();
                args.iter().for_each(|a| self.expr(a));
                found.extend(args.iter().map(|a| a.ty.clone()));
                if found.len() != sig.params.len() {
                    self.fail(e, format!("{} gets {} arguments", b.name, found.len()));
                }
                let mut letters = HashMap::new();
                for (have, want) in found.iter().zip(&sig.params) {
                    if !matches(have, want, &mut letters) {
                        self.fail(e, format!("{}: {have} for {want} with {letters:?}", b.name));
                    }
                }
                if !matches(ty, &sig.result, &mut letters) {
                    self.fail(e, format!("{} gives {ty} for {}", b.name, sig.result));
                }
                let mut order = vec![];
                first_letters(&sig.result, &mut order);
                assert_eq!(order.len(), types.len(), "types of {}", b.name);
                for (c, t) in order.iter().zip(types) {
                    closed(t);
                    if !letters.get(c).is_none_or(|l| fits(l, t)) {
                        self.fail(e, format!("{} got {t} for {c}", b.name));
                    }
                }
            }
            ExprKind::Extern(i, args) => {
                let f = &self.p.externs[*i as usize];
                assert_eq!(args.len(), f.params.len());
                let mut written = vec![];
                for (arg, param) in args.iter().zip(&f.params) {
                    match arg {
                        Arg::Value(v) if *param != CType::Out => self.is(v, &param.argument()),
                        Arg::Place(place) if *param == CType::Out => {
                            assert!(!written.contains(&place.slot), "two places in one variable");
                            written.push(place.slot);
                            let to = self.place(place, e);
                            self.same(&to, &Type::Bytes, e);
                        }
                        _ => self.fail(e, format!("{arg:?} for {param:?}")),
                    }
                }
                self.same(&f.result.map_or(Type::Unit, CType::result), ty, e);
            }
            ExprKind::Lambda(l) => {
                let Type::Fn(params, r) = ty else { self.fail(e, "a lambda without a function type".into()) };
                assert_eq!(params.len(), l.params as usize);
                let mut slots: HashMap<u32, Type> = params.iter().cloned().enumerate().map(|(i, t)| (i as u32, t)).collect();
                for (i, from) in l.captures.iter().enumerate() {
                    match self.slots.get(from) {
                        Some(t) => drop(slots.insert(l.params + i as u32, t.clone())),
                        None => self.fail(e, format!("captures {from}, which is empty")),
                    }
                }
                let mut inner = Body { p: self.p, slots, count: l.slots, ret: (**r).clone(), loops: 0, source: self.source };
                assert!(l.slots >= l.params + l.captures.len() as u32);
                inner.is(&l.body, r);
            }
            ExprKind::List(items) => {
                let Type::List(t) = ty else { self.fail(e, format!("a list of type {ty}")) };
                items.iter().for_each(|i| self.is(i, t));
            }
            ExprKind::Map(items) => {
                let Type::Map(k, v) = ty else { self.fail(e, format!("a map of type {ty}")) };
                for (a, b) in items {
                    self.is(a, k);
                    self.is(b, v);
                }
            }
            ExprKind::Tuple(items) => {
                let Type::Tuple(types) = ty else { self.fail(e, format!("a tuple of type {ty}")) };
                assert_eq!(items.len(), types.len());
                items.iter().zip(types).for_each(|(i, t)| self.is(i, t));
            }
            ExprKind::Record(items) => {
                let Type::Record(s) = ty else { self.fail(e, format!("a record of type {ty}")) };
                assert_eq!(items.len(), s.fields.len());
                items.iter().zip(&s.fields).for_each(|(i, (_, t))| self.is(i, t));
            }
            ExprKind::Update { base, fields } => {
                self.is(base, ty);
                for (i, v) in fields {
                    let t = self.field(ty, *i, e);
                    self.is(v, &t);
                }
            }
            ExprKind::Variant(i, args) => {
                let types = match ty {
                    Type::Option(_) if *i == 0 => vec![],
                    Type::Option(t) => vec![(**t).clone()],
                    Type::Result(t, u) => vec![(**if *i == 0 { t } else { u }).clone()],
                    Type::Enum(of) => of.variants[*i as usize].1.clone(),
                    _ => self.fail(e, format!("a variant of type {ty}")),
                };
                assert_eq!(args.len(), types.len());
                args.iter().zip(&types).for_each(|(a, t)| self.is(a, t));
            }
            ExprKind::Range { from, to, .. } => {
                self.is(from, &Type::Int);
                self.is(to, &Type::Int);
                assert_eq!(*ty, Type::Range);
            }
            ExprKind::Field(a, i) => {
                self.expr(a);
                let t = self.field(&a.ty, *i, e);
                self.same(&t, ty, e);
            }
            ExprKind::JsonField(a, _) => {
                self.expr(a);
                assert_eq!((&a.ty, ty), (&Type::Json, &Type::Json));
            }
            ExprKind::Index(a, i) => {
                self.expr(a);
                self.expr(i);
                match &a.ty {
                    Type::List(t) => {
                        self.same(&i.ty, &Type::Int, e);
                        self.same(t, ty, e);
                    }
                    Type::Map(k, v) => {
                        self.same(&i.ty, k, e);
                        self.same(v, ty, e);
                    }
                    Type::Json => assert!(matches!(i.ty, Type::Int | Type::Str) && *ty == Type::Json),
                    t => self.fail(e, format!("an index of {t}")),
                }
            }
            ExprKind::Slice(a, i) => {
                self.is(a, ty);
                self.is(i, &Type::Range);
                assert!(matches!(ty, Type::List(_) | Type::Str | Type::Bytes));
            }
            ExprKind::Propagate { value, leaves } => {
                self.expr(value);
                match (&value.ty, &self.ret) {
                    (Type::Option(t), r) => {
                        self.same(t, ty, e);
                        assert!(!leaves || matches!(r, Type::Option(_)));
                    }
                    (Type::Result(t, a), r) => {
                        self.same(t, ty, e);
                        let left = match r {
                            Type::Result(_, b) => fits(a, b),
                            _ => false,
                        };
                        assert!(!leaves || left, "{a} leaves into {r}");
                    }
                    (t, _) => self.fail(e, format!("? on {t}")),
                }
            }
            ExprKind::If(c, a, b) => {
                self.is(c, &Type::Bool);
                self.is(a, ty);
                match b {
                    Some(b) => self.is(b, ty),
                    None => self.same(ty, &Type::Unit, e),
                }
            }
            ExprKind::Match { value, arms } => {
                self.expr(value);
                for arm in arms {
                    self.pat(&arm.pat, &value.ty, e);
                    if let Some(g) = &arm.guard {
                        self.is(g, &Type::Bool);
                    }
                    self.is(&arm.body, ty);
                }
            }
            ExprKind::While(c, b) => {
                self.is(c, &Type::Bool);
                self.loops += 1;
                self.expr(b);
                self.loops -= 1;
            }
            ExprKind::For { pat, iter, body } => {
                self.expr(iter);
                let item = match &iter.ty {
                    Type::List(t) => (**t).clone(),
                    Type::Range => Type::Int,
                    Type::Str => Type::Str,
                    Type::Map(k, v) => Type::Tuple(vec![(**k).clone(), (**v).clone()]),
                    Type::Never => Type::Never,
                    t => self.fail(e, format!("for over {t}")),
                };
                self.pat(pat, &item, e);
                self.loops += 1;
                self.expr(body);
                self.loops -= 1;
            }
            ExprKind::Break(n) | ExprKind::Continue(n) => {
                assert_eq!(*ty, Type::Never);
                assert!(*n < self.loops, "leaves {n} of {} loops\n{}", self.loops, self.source);
            }
            ExprKind::Return(v) => {
                let ret = self.ret.clone();
                match v {
                    Some(v) => self.is(v, &ret),
                    None => self.same(&ret, &Type::Unit, e),
                }
            }
            ExprKind::Try(a) => {
                self.expr(a);
                let Type::Result(t, s) = ty else { self.fail(e, format!("try gives {ty}")) };
                self.same(&a.ty, t, e);
                assert_eq!(**s, Type::Str);
            }
            ExprKind::Assert { cond, msg, .. } => {
                self.is(cond, &Type::Bool);
                if let Some(m) = msg {
                    self.is(m, &Type::Str);
                }
            }
            ExprKind::Interp(parts) => parts.iter().for_each(|p| {
                if let Part::Value(v, _) = p {
                    self.expr(v)
                }
            }),
        }
    }
}

/// Does one lie inside of the other? Items are not told apart.
fn overlap(a: &Place, b: &Place) -> bool {
    let apart = |(a, b): (&Step, &Step)| matches!((a, b), (Step::Field(x), Step::Field(y)) | (Step::Case(x), Step::Case(y)) if x != y);
    a.slot == b.slot && !a.path.iter().zip(&b.path).any(apart)
}

/// Does this read or change the place, a part of it or something around it?
fn uses(e: &Expr, place: &Place) -> bool {
    // The fields that are read from a variable
    fn read(e: &Expr) -> Option<Place> {
        match &e.kind {
            ExprKind::Local(slot) => Some(Place { slot: *slot, path: vec![], span: e.span }),
            ExprKind::Field(of, i) => read(of).map(|mut p| {
                p.path.push(Step::Field(*i));
                p
            }),
            ExprKind::Index(of, i) => read(of).map(|mut p| {
                p.path.push(Step::Index((**i).clone()));
                p
            }),
            _ => None,
        }
    }
    if let Some(found) = read(e) {
        let indexes = found.path.iter().any(|s| matches!(s, Step::Index(i) if uses(i, place)));
        return indexes || overlap(&found, place);
    }
    let on = |p: &Place| overlap(p, place) || p.path.iter().any(|s| matches!(s, Step::Index(i) if uses(i, place)));
    let mut found = match &e.kind {
        ExprKind::Assign { place, .. } | ExprKind::Builtin { change: Some(place), .. } => on(place),
        ExprKind::Lend(_, args) | ExprKind::Extern(_, args) => args.iter().any(|a| matches!(a, Arg::Place(p) if on(p))),
        ExprKind::Within { parts, .. } => parts.iter().any(|one| on(&one.place)),
        _ => false,
    };
    children(e, &mut |child| found |= uses(child, place));
    found
}

/// The expressions directly inside of this one, without lambdas
fn children(e: &Expr, each: &mut dyn FnMut(&Expr)) {
    use ExprKind::*;
    match &e.kind {
        Const(_) | Local(_) | FuncRef(_) | Lambda(_) | Break(_) | Continue(_) | Return(None) => {}
        Let { value: a, .. }
        | Unary(_, a)
        | IntToFloat(a)
        | RangeToList(a)
        | ToJson(a)
        | Field(a, _)
        | JsonField(a, _)
        | Propagate { value: a, .. }
        | Return(Some(a))
        | Assign { value: a, .. }
        | Within { body: a, .. }
        | Try(a) => each(a),
        Binary(_, a, b) | Range { from: a, to: b, .. } | Index(a, b) | Slice(a, b) | While(a, b) | For { iter: a, body: b, .. } => {
            each(a);
            each(b);
        }
        Block { items, .. } | Call(_, items) | List(items) | Tuple(items) | Record(items) | Variant(_, items) => {
            items.iter().for_each(each)
        }
        CallValue(f, args) => {
            each(f);
            args.iter().for_each(each);
        }
        Builtin { args, .. } => args.iter().for_each(each),
        Extern(_, args) | Lend(_, args) => args.iter().for_each(|a| {
            if let Arg::Value(a) = a {
                each(a);
            }
        }),
        Map(pairs) => pairs.iter().for_each(|(k, v)| {
            each(k);
            each(v);
        }),
        Update { base, fields } => {
            each(base);
            fields.iter().for_each(|(_, v)| each(v));
        }
        If(a, b, c) => {
            each(a);
            each(b);
            c.iter().for_each(|c| each(c));
        }
        Match { value, arms } => {
            each(value);
            arms.iter().for_each(|arm| {
                arm.guard.iter().for_each(&mut *each);
                each(&arm.body);
            });
        }
        Assert { cond, msg, .. } => {
            each(cond);
            msg.iter().for_each(|m| each(m));
        }
        Interp(parts) => parts.iter().for_each(|p| {
            if let Part::Value(e, _) = p {
                each(e);
            }
        }),
    }
}

fn ordered(ty: &Type) -> bool {
    match ty {
        Type::Int | Type::Float | Type::Str | Type::Bool => true,
        Type::List(t) => ordered(t) || **t == Type::Unit,
        Type::Tuple(t) => t.iter().all(ordered),
        _ => false,
    }
}

fn first_letters(ty: &Type, out: &mut Vec<char>) {
    match ty {
        Type::Param(c) if !out.contains(c) => out.push(*c),
        Type::List(t) | Type::Option(t) => first_letters(t, out),
        Type::Map(a, b) | Type::Result(a, b) => {
            first_letters(a, out);
            first_letters(b, out)
        }
        Type::Tuple(t) => t.iter().for_each(|t| first_letters(t, out)),
        _ => {}
    }
}

fn matches(have: &Type, want: &Type, letters: &mut HashMap<char, Type>) -> bool {
    match (have, want) {
        (Type::Never, _) => true,
        (_, Type::Param(c)) => match letters.get(c).cloned() {
            Some(t) => fits(have, &t),
            None => {
                letters.insert(*c, have.clone());
                true
            }
        },
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => matches(a, b, letters),
        (Type::Map(a, b), Type::Map(c, d)) | (Type::Result(a, b), Type::Result(c, d)) => matches(a, c, letters) && matches(b, d, letters),
        (Type::Tuple(a), Type::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| matches(a, b, letters)),
        (Type::Fn(a, r), Type::Fn(b, s)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| matches(a, b, letters)) && matches(r, s, letters)
        }
        _ => fits(have, want),
    }
}
