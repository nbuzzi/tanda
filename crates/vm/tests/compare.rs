//! Random programs, run by the machine and by the simplest interpreter that could be right. Both have to give the same value or the same
//! error at the same place, print the same and leave the same files. This is what keeps the shortcuts of the compiler honest.
mod common;
use common::*;
use std::sync::Arc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Expr, ExprKind, Func, Lambda, Part, Pat, Place, Program, Step};
use tanda_core::value::{Key, Map, Record};
use tanda_core::{builtins, Error, Host, Span, Type, Value};
use tanda_std::Lib;
use tanda_vm::{run, Limits};

// The interpreter

enum Stop {
    Break,
    Continue,
    Return(Value),
    Error(Error),
    /// The program does too much for a test
    Enough,
}
type Res = Result<Value, Stop>;

struct Simple<'a> {
    program: &'a Program,
    host: &'a Memory,
    work: usize,
}

struct Function(Arc<Lambda>, Vec<Value>);

fn stop(code: &'static str, span: Span) -> Stop {
    Stop::Error(Error { code, msg: String::new(), span: Some(span) })
}

impl Simple<'_> {
    fn spend(&mut self, n: usize) -> Result<(), Stop> {
        self.work = self.work.checked_sub(n + 1).ok_or(Stop::Enough)?;
        Ok(())
    }

    fn call(&mut self, f: &Func, args: Vec<Value>) -> Res {
        let mut env = args;
        env.resize(f.slots as usize, Value::Unit);
        for e in &f.requires {
            if self.eval(e, &mut env)? != Value::Bool(true) {
                return Err(stop("R006", e.span));
            }
        }
        let value = match self.eval(&f.body, &mut env) {
            Err(Stop::Return(value)) => value,
            other => other?,
        };
        if !f.ensures.is_empty() {
            env[f.result_slot as usize] = value.clone();
        }
        for e in &f.ensures {
            if self.eval(e, &mut env)? != Value::Bool(true) {
                return Err(stop("R007", e.span));
            }
        }
        Ok(value)
    }

    fn apply(&mut self, f: &Value, args: Vec<Value>) -> Res {
        let Value::Func(f) = f else { panic!("a function") };
        let Function(lambda, captures) = f.downcast_ref::<Function>().unwrap();
        let mut env = args;
        env.extend(captures.iter().cloned());
        env.resize(lambda.slots as usize, Value::Unit);
        match self.eval(&lambda.body, &mut env) {
            Err(Stop::Return(value)) => Ok(value),
            other => other,
        }
    }

    fn all(&mut self, items: &[Expr], env: &mut Vec<Value>) -> Result<Vec<Value>, Stop> {
        items.iter().map(|x| self.eval(x, env)).collect()
    }

    fn steps(&mut self, place: &Place, env: &mut Vec<Value>) -> Result<Vec<Result<u32, Value>>, Stop> {
        let step = |step: &Step| match step {
            Step::Field(i) => Ok(Ok(*i)),
            Step::Index(e) => self.eval(e, env).map(Err),
        };
        place.path.iter().map(step).collect()
    }

    fn eval(&mut self, e: &Expr, env: &mut Vec<Value>) -> Res {
        self.spend(0)?;
        Ok(match &e.kind {
            ExprKind::Const(v) => v.clone(),
            ExprKind::Local(slot) => env[*slot as usize].clone(),
            ExprKind::Block { items, value } => {
                let mut last = Value::Unit;
                for item in items {
                    last = self.eval(item, env)?;
                }
                if *value {
                    last
                } else {
                    Value::Unit
                }
            }
            ExprKind::Let { pat, value } => {
                let value = self.eval(value, env)?;
                assert!(fits(pat, &value, env));
                Value::Unit
            }
            ExprKind::Assign { place, op, value } => {
                let steps = self.steps(place, env)?;
                let value = self.eval(value, env)?;
                self.spend(size(&value) + size(&env[place.slot as usize]))?;
                let value = match op {
                    None => value,
                    Some(op) => {
                        let mut old = env[place.slot as usize].clone();
                        let old = find(&mut old, &steps).map_err(|code| stop(code, place.span))?.clone();
                        let span = if steps.is_empty() { e.span } else { place.span };
                        binary(*op, &old, &value).ok_or_else(|| stop("R001", span))?
                    }
                };
                let root = &mut env[place.slot as usize];
                match steps.split_last() {
                    Some((Err(key), first)) => match find(root, first).map_err(|code| stop(code, place.span))? {
                        Value::Map(map) => drop(Arc::make_mut(map).insert(Key(key.clone()), value)),
                        list => *find(list, &[Err(key.clone())]).map_err(|code| stop(code, place.span))? = value,
                    },
                    _ => *find(root, &steps).map_err(|code| stop(code, place.span))? = value,
                }
                Value::Unit
            }
            ExprKind::Unary(UnOp::Not, a) => Value::Bool(self.eval(a, env)? == Value::Bool(false)),
            ExprKind::Unary(UnOp::Neg, a) => binary(BinOp::Sub, &Value::Int(0), &self.eval(a, env)?).ok_or_else(|| stop("R001", e.span))?,
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let a = self.eval(a, env)?;
                if a == Value::Bool(*op == BinOp::Or) {
                    a
                } else {
                    self.eval(b, env)?
                }
            }
            ExprKind::Binary(op, a, b) => {
                let (a, b) = (self.eval(a, env)?, self.eval(b, env)?);
                self.spend(size(&a) + size(&b))?;
                binary(*op, &a, &b).ok_or_else(|| stop("R001", e.span))?
            }
            ExprKind::Call(f, args) => {
                let args = self.all(args, env)?;
                let program = self.program;
                self.call(&program.funcs[*f as usize], args)?
            }
            ExprKind::CallValue(f, args) => {
                let f = self.eval(f, env)?;
                let args = self.all(args, env)?;
                self.apply(&f, args)?
            }
            ExprKind::Lambda(lambda) => {
                let captures = lambda.captures.iter().map(|slot| env[*slot as usize].clone()).collect();
                Value::Func(Arc::new(Function(lambda.clone(), captures)))
            }
            ExprKind::List(items) => Value::list(self.all(items, env)?),
            ExprKind::Tuple(items) => Value::Tuple(Arc::new(self.all(items, env)?)),
            ExprKind::Map(pairs) => {
                let mut map = Map::default();
                for (k, v) in pairs {
                    let k = self.eval(k, env)?;
                    map.insert(Key(k), self.eval(v, env)?);
                }
                Value::Map(Arc::new(map))
            }
            ExprKind::Record(items) => {
                let Type::Record(shape) = &e.ty else { panic!() };
                let names = shape.fields.iter().map(|f| f.0.clone()).collect();
                Value::Record(Arc::new(Record { name: shape.name.clone(), names, fields: self.all(items, env)? }))
            }
            ExprKind::Update { base, fields } => {
                let Value::Record(base) = self.eval(base, env)? else { panic!() };
                let mut new = (*base).clone();
                for (i, value) in fields {
                    new.fields[*i as usize] = self.eval(value, env)?;
                }
                Value::Record(Arc::new(new))
            }
            ExprKind::Variant(0, _) => Value::None,
            ExprKind::Variant(_, args) => Value::some(self.eval(&args[0], env)?),
            ExprKind::Range { from, to, .. } => {
                let (Value::Int(a), Value::Int(b)) = (self.eval(from, env)?, self.eval(to, env)?) else { panic!() };
                Value::Range(a, b)
            }
            ExprKind::RangeToList(a) => {
                let Value::Range(a, b) = self.eval(a, env)? else { panic!() };
                self.spend((b - a).max(0) as usize)?;
                Value::list((a..b).map(Value::Int).collect())
            }
            ExprKind::Field(a, i) => match self.eval(a, env)? {
                Value::Record(r) => r.fields[*i as usize].clone(),
                Value::Tuple(t) => t[*i as usize].clone(),
                _ => panic!(),
            },
            ExprKind::Index(a, i) => {
                let (mut a, i) = (self.eval(a, env)?, self.eval(i, env)?);
                find(&mut a, &[Err(i)]).map_err(|code| stop(code, e.span))?.clone()
            }
            ExprKind::Propagate { value, leaves } => match (self.eval(value, env)?, leaves) {
                (Value::Some(v), _) => (*v).clone(),
                (none, true) => return Err(Stop::Return(none)),
                _ => return Err(stop("R008", e.span)),
            },
            ExprKind::If(cond, yes, no) => match (self.eval(cond, env)? == Value::Bool(true), no) {
                (true, None) => {
                    self.eval(yes, env)?;
                    Value::Unit
                }
                (true, _) => self.eval(yes, env)?,
                (false, Some(no)) => self.eval(no, env)?,
                (false, None) => Value::Unit,
            },
            ExprKind::Match { value, arms } => {
                let value = self.eval(value, env)?;
                for arm in arms {
                    if fits(&arm.pat, &value, env) {
                        let good = match &arm.guard {
                            Some(guard) => self.eval(guard, env)? == Value::Bool(true),
                            None => true,
                        };
                        if good {
                            return self.eval(&arm.body, env);
                        }
                    }
                }
                panic!("no arm fits")
            }
            ExprKind::While(cond, body) => {
                while self.eval(cond, env)? == Value::Bool(true) {
                    match self.eval(body, env) {
                        Err(Stop::Break) => break,
                        Err(Stop::Continue) => {}
                        other => drop(other?),
                    }
                }
                Value::Unit
            }
            ExprKind::For { pat, iter, body } => {
                for item in items(self.eval(iter, env)?) {
                    assert!(fits(pat, &item, env));
                    match self.eval(body, env) {
                        Err(Stop::Break) => break,
                        Err(Stop::Continue) => {}
                        other => drop(other?),
                    }
                }
                Value::Unit
            }
            ExprKind::Break => return Err(Stop::Break),
            ExprKind::Continue => return Err(Stop::Continue),
            ExprKind::Return(value) => {
                let value = value.as_ref().map_or(Ok(Value::Unit), |v| self.eval(v, env))?;
                return Err(Stop::Return(value));
            }
            ExprKind::Try(body) => {
                let save = self.host.savepoint();
                match self.eval(body, env) {
                    Err(Stop::Error(error)) => {
                        self.host.rollback(save).unwrap();
                        Value::Err(Arc::new(Value::str(error.code)))
                    }
                    other => Value::Ok(Arc::new(other?)),
                }
            }
            ExprKind::Interp(parts) => {
                let mut out = String::new();
                for part in parts {
                    match part {
                        Part::Text(text) => out.push_str(text),
                        Part::Value(e, _) => out.push_str(&tanda_std::text(&self.eval(e, env)?)),
                    }
                }
                self.spend(out.len())?;
                Value::str(out)
            }
            ExprKind::Builtin { id, change, args, .. } => {
                let name = builtins::ALL[*id as usize].name;
                let steps = change.as_ref().map_or(Ok(vec![]), |place| self.steps(place, env))?;
                let args = self.all(args, env)?;
                self.spend(args.iter().map(size).sum())?;
                match (change, tanda_std::lookup(name)) {
                    (Some(place), Some(Lib::Change(f))) => {
                        let root = find(&mut env[place.slot as usize], &steps).map_err(|code| stop(code, e.span))?;
                        f(root, &args).map_err(|error| stop(error.code, e.span))?
                    }
                    (_, Some(Lib::Pure(f))) => f(&args, &[]).map_err(|error| stop(error.code, e.span))?,
                    _ => self.machine(name, args, e.span)?,
                }
            }
            other => panic!("{other:?}"),
        })
    }

    fn machine(&mut self, name: &str, args: Vec<Value>, span: Span) -> Res {
        let yes = Value::Bool(true);
        let xs = || items(args[0].clone());
        let f = args.last().cloned().unwrap_or(Value::Unit);
        Ok(match name {
            "print" => {
                self.host.print(&tanda_std::text(&args[0]));
                Value::Unit
            }
            "write" => self.host.call(name, &args, &[]).unwrap(),
            "fail" => return Err(stop("R008", span)),
            "list.map" => Value::list(xs().into_iter().map(|x| self.apply(&f, vec![x])).collect::<Result<_, _>>()?),
            "list.each" => {
                xs().into_iter().try_for_each(|x| self.apply(&f, vec![x]).map(drop))?;
                Value::Unit
            }
            "list.fold" => xs().into_iter().try_fold(args[1].clone(), |acc, x| self.apply(&f, vec![acc, x]))?,
            "list.filter" | "list.any" | "list.all" => {
                let mut kept = vec![];
                for x in xs() {
                    let answer = self.apply(&f, vec![x.clone()])? == yes;
                    if name == "list.filter" && answer {
                        kept.push(x);
                    } else if name == "list.any" && answer || name == "list.all" && !answer {
                        return Ok(Value::Bool(answer));
                    }
                }
                if name == "list.filter" {
                    Value::list(kept)
                } else {
                    Value::Bool(name == "list.all")
                }
            }
            "option.map" => match &args[0] {
                Value::Some(v) => Value::some(self.apply(&f, vec![(**v).clone()])?),
                none => none.clone(),
            },
            _ => panic!("{name}"),
        })
    }
}

fn size(value: &Value) -> usize {
    match value {
        Value::List(items) => items.len(),
        Value::Str(text) => text.len() / 8,
        Value::Map(map) => map.len(),
        _ => 0,
    }
}

fn items(value: Value) -> Vec<Value> {
    match value {
        Value::List(items) => (*items).clone(),
        Value::Range(a, b) => (a..b).map(Value::Int).collect(),
        Value::Map(map) => map.iter().map(|(k, v)| Value::Tuple(Arc::new(vec![k.0.clone(), v.clone()]))).collect(),
        other => panic!("{other:?}"),
    }
}

fn find<'v>(root: &'v mut Value, steps: &[Result<u32, Value>]) -> Result<&'v mut Value, &'static str> {
    let mut at = root;
    for step in steps {
        at = match (at, step) {
            (Value::Record(r), Ok(i)) => &mut Arc::make_mut(r).fields[*i as usize],
            (Value::List(list), Err(Value::Int(i))) => {
                let i = if *i < 0 { i + list.len() as i64 } else { *i };
                Arc::make_mut(list).get_mut(usize::try_from(i).map_err(|_| "R002")?).ok_or("R002")?
            }
            (Value::Map(map), Err(key)) => Arc::make_mut(map).get_mut(&Key(key.clone())).ok_or("R002")?,
            other => panic!("{other:?}"),
        };
    }
    Ok(at)
}

fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Value> {
    Some(match (op, a, b) {
        (BinOp::Eq, a, b) => Value::Bool(a == b),
        (BinOp::Ne, a, b) => Value::Bool(a != b),
        (BinOp::Lt, a, b) => Value::Bool(a.order(b).is_lt()),
        (BinOp::Le, a, b) => Value::Bool(a.order(b).is_le()),
        (BinOp::Gt, a, b) => Value::Bool(a.order(b).is_gt()),
        (BinOp::Ge, a, b) => Value::Bool(a.order(b).is_ge()),
        (BinOp::Add, Value::Str(a), Value::Str(b)) => Value::str(format!("{a}{b}")),
        (BinOp::Add, Value::List(a), Value::List(b)) => Value::list(a.iter().chain(b.iter()).cloned().collect()),
        (op, Value::Int(a), Value::Int(b)) => Value::Int(match op {
            BinOp::Add => a.checked_add(*b),
            BinOp::Sub => a.checked_sub(*b),
            BinOp::Mul => a.checked_mul(*b),
            BinOp::Div => a.checked_div(*b),
            _ if *b == -1 => Some(0),
            _ => a.checked_rem(*b),
        }?),
        other => panic!("{other:?}"),
    })
}

fn fits(pat: &Pat, value: &Value, env: &mut Vec<Value>) -> bool {
    match (pat, value) {
        (Pat::Any, _) => true,
        (Pat::Bind(slot), value) => {
            env[*slot as usize] = value.clone();
            true
        }
        (Pat::Literal(a), b) => a == b,
        (Pat::Range(a, b), Value::Int(x)) => a <= x && x <= b,
        (Pat::Tuple(pats), Value::Tuple(items)) => pats.iter().zip(items.iter()).all(|(p, v)| fits(p, v, env)),
        (Pat::Variant(0, _), value) => *value == Value::None,
        (Pat::Variant(1, pats), Value::Some(v)) => fits(&pats[0], v, env),
        (Pat::Record(fields), Value::Record(r)) => fields.iter().all(|(i, p)| fits(p, &r.fields[*i as usize], env)),
        (Pat::Or(pats), value) => pats.iter().any(|p| fits(p, value, env)),
        _ => false,
    }
}

// The programs

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

struct Maker {
    random: Random,
    funcs: Vec<Func>,
    /// Slot, type and whether it can change
    vars: Vec<(u32, Type, bool)>,
    slots: u32,
    looping: bool,
    /// Conditions of a function cannot leave it
    contract: bool,
    result: Type,
}

fn ints_() -> Type {
    list_of(Int)
}
fn table() -> Type {
    map_of(Int, ints_())
}

impl Maker {
    fn ty(&mut self) -> Type {
        [Int, Int, Bool, Str, ints_(), ints_(), table(), option_of(ints_()), option_of(Int), point()][self.random.below(10)].clone()
    }

    fn var(&mut self, ty: &Type, change: bool) -> Option<u32> {
        let fit: Vec<u32> = self.vars.iter().filter(|(_, t, m)| t == ty && (*m || !change)).map(|(slot, ..)| *slot).collect();
        // Mostly one of the last ones, so that what was just made is used
        (!fit.is_empty()).then(|| fit[fit.len() - 1 - self.random.below(fit.len()).min(self.random.below(fit.len()))])
    }

    fn new_var(&mut self, ty: Type, change: bool) -> u32 {
        self.slots += 1;
        self.vars.push((self.slots - 1, ty, change));
        self.slots - 1
    }

    fn block(&mut self, ty: &Type, depth: usize) -> Expr {
        let known = self.vars.len();
        let mut items: Vec<Expr> = (0..self.random.below(4)).map(|_| self.stmt(depth)).collect();
        let last = if *ty == Unit { None } else { Some(self.expr(ty, depth)) };
        self.vars.truncate(known);
        let value = last.is_some();
        items.extend(last);
        e(ExprKind::Block { items, value }, ty.clone())
    }

    fn body(&mut self, depth: usize) -> Expr {
        let outer = std::mem::replace(&mut self.looping, true);
        let body = self.block(&Unit, depth);
        self.looping = outer;
        body
    }

    fn step(&mut self, ty: &Type, depth: usize) -> Option<(u32, Vec<Step>)> {
        // A place of this type inside of a variable, or the variable
        let small = self.random.below(3) as i64;
        let at = if self.random.one_in(3) { self.expr(&Int, depth) } else { int(small) };
        match (ty, self.random.below(3)) {
            (Int, 0) => Some((self.var(&ints_(), true)?, vec![Step::Index(at)])),
            (Int, 1) => Some((self.var(&point(), true)?, vec![Step::Field(small as u32 % 2)])),
            (Int, _) if self.random.one_in(2) => Some((self.var(&table(), true)?, vec![Step::Index(int(small)), Step::Index(at)])),
            (t, 0 | 1) if *t == ints_() => Some((self.var(&table(), true)?, vec![Step::Index(at)])),
            _ => Some((self.var(ty, true)?, vec![])),
        }
    }

    fn stmt(&mut self, depth: usize) -> Expr {
        if depth == 0 {
            let ty = self.ty();
            let value = self.expr(&ty, 0);
            return set(self.new_var(ty, true), value);
        }
        let depth = depth - 1;
        match self.random.below(16) {
            0..=3 => {
                let ty = self.ty();
                let value = self.expr(&ty, depth);
                let change = !self.random.one_in(4);
                set(self.new_var(ty, change), value)
            }
            4 | 5 => {
                let ty = self.ty();
                let Some((slot, path)) = self.step(&ty, depth) else { return unit() };
                assign(slot, path, None, self.expr(&ty, depth))
            }
            6 | 7 => {
                let ty = [Int, Str, ints_()][self.random.below(3)].clone();
                let Some((slot, path)) = self.step(&ty, depth) else { return unit() };
                let op = if ty == Int { [Add, Sub, Mul, Div, Rem][self.random.below(5)] } else { Add };
                assign(slot, path, Some(op), self.expr(&ty, depth))
            }
            8 => {
                let Some((slot, path)) = self.step(&ints_(), depth) else { return unit() };
                match self.random.below(3) {
                    0 => change("list.extend", slot, path, vec![self.expr(&ints_(), depth)], Unit),
                    1 => change("list.pop", slot, path, vec![], option_of(Int)),
                    _ => change("list.push", slot, path, vec![self.expr(&Int, depth)], Unit),
                }
            }
            9 => {
                let Some(slot) = self.var(&table(), true) else { return unit() };
                let args = vec![self.expr(&Int, depth), self.expr(&ints_(), depth)];
                change("map.insert", slot, vec![], args, Unit)
            }
            10 | 11 => {
                let known = self.vars.len();
                let (pat, iter) = match self.random.below(3) {
                    0 => {
                        let to = int(self.random.below(4) as i64);
                        (Pat::Bind(self.new_var(Int, false)), range(int(0), to))
                    }
                    1 => {
                        let iter = self.expr(&ints_(), depth);
                        (Pat::Bind(self.new_var(Int, false)), iter)
                    }
                    _ => {
                        let iter = self.expr(&table(), depth);
                        (Pat::Tuple(vec![Pat::Bind(self.new_var(Int, false)), Pat::Bind(self.new_var(ints_(), false))]), iter)
                    }
                };
                let body = self.body(depth);
                self.vars.truncate(known);
                e(ExprKind::For { pat, iter: Box::new(iter), body: Box::new(body) }, Unit)
            }
            12 => when(self.expr(&Bool, depth), self.block(&Unit, depth)),
            13 if self.looping => {
                let kind = if self.random.one_in(2) { ExprKind::Break } else { ExprKind::Continue };
                when(self.expr(&Bool, depth), leave(kind))
            }
            13 if self.contract => unit(),
            13 => {
                let ty = self.result.clone();
                when(self.expr(&Bool, depth), give(self.expr(&ty, depth)))
            }
            14 => {
                let ty = self.ty();
                let what = self.expr(&ty, depth);
                let what = interp(vec![Part::Value(what, None)]);
                if self.random.one_in(2) {
                    lib("print", vec![what], Unit)
                } else {
                    lib("write", vec![what, text("")], Unit)
                }
            }
            _ => {
                let f = self.lambda(vec![Int], &Unit, depth);
                lib("list.each", vec![self.expr(&ints_(), depth), f], Unit)
            }
        }
    }

    fn lambda(&mut self, params: Vec<Type>, result: &Type, depth: usize) -> Expr {
        // It captures some variables, which cannot change inside.
        let outer = std::mem::take(&mut self.vars);
        let captured: Vec<_> = outer.iter().filter(|_| self.random.one_in(2)).cloned().collect();
        let slots = std::mem::replace(&mut self.slots, 0);
        let looping = std::mem::replace(&mut self.looping, false);
        let contract = std::mem::replace(&mut self.contract, false);
        let returns = std::mem::replace(&mut self.result, result.clone());
        let n = params.len() as u32;
        for ty in params.into_iter().chain(captured.iter().map(|c| c.1.clone())) {
            self.new_var(ty, false);
        }
        let body = self.block(result, depth);
        let all = std::mem::replace(&mut self.slots, slots);
        (self.vars, self.looping, self.contract, self.result) = (outer, looping, contract, returns);
        lambda(n, captured.iter().map(|(slot, ..)| *slot).collect(), all, body)
    }

    fn expr(&mut self, ty: &Type, depth: usize) -> Expr {
        if depth == 0 || self.random.one_in(5) {
            return match self.var(ty, false) {
                Some(slot) if !self.random.one_in(4) => v(slot, ty.clone()),
                _ => self.literal(ty),
            };
        }
        let depth = depth - 1;
        match self.random.below(12) {
            0 => return iff(self.expr(&Bool, depth), self.block(ty, depth), self.block(ty, depth)),
            1 => return self.block(ty, depth),
            2 | 3 => {
                let fit: Vec<usize> = (0..self.funcs.len()).filter(|i| self.funcs[*i].result == *ty).collect();
                if !fit.is_empty() {
                    let f = fit[self.random.below(fit.len())];
                    return call(f as u32, vec![self.expr(&ints_(), depth), self.expr(&Int, depth)], ty.clone());
                }
            }
            4 => {
                let known = self.vars.len();
                let value = self.expr(&option_of(ints_()), depth);
                let inside = Pat::Bind(self.new_var(ints_(), false));
                let guard = self.random.one_in(2).then(|| self.expr(&Bool, depth));
                let first = (Pat::Variant(1, vec![inside]), guard, self.expr(ty, depth));
                self.vars.truncate(known);
                let whole = Pat::Bind(self.new_var(option_of(ints_()), false));
                let second = (whole, None, self.expr(ty, depth));
                self.vars.truncate(known);
                return matching(value, vec![first, second]);
            }
            5 => {
                // A failed block gives another value.
                let known = self.vars.len();
                let value = attempt(self.block(ty, depth));
                let good = self.new_var(ty.clone(), false);
                let arms = vec![(Pat::Any, None, self.expr(ty, depth))];
                self.vars.truncate(known);
                let made = set(good, self.literal(ty));
                let seen = self.new_var(result_of(ty.clone()), false);
                self.vars.truncate(known);
                let shows = lib("print", vec![lib("result.is_ok", vec![v(seen, result_of(ty.clone()))], Bool)], Unit);
                return block(vec![made, set(seen, value), shows, matching(int(1), arms)]);
            }
            6 => {
                let f = self.lambda(vec![ty.clone(), Int], ty, depth);
                return lib("list.fold", vec![self.expr(&ints_(), depth), self.expr(ty, depth), f], ty.clone());
            }
            7 => {
                let f = self.lambda(vec![Int], ty, depth);
                let kind = f.ty.clone();
                let slot = self.new_var(Unit, false);
                self.vars.pop();
                return block(vec![
                    set(slot, f),
                    e(ExprKind::CallValue(Box::new(v(slot, kind)), vec![self.expr(&Int, depth)]), ty.clone()),
                ]);
            }
            _ => {}
        }
        match ty {
            Int => match self.random.below(9) {
                0..=3 => {
                    let op = [Add, Add, Sub, Mul, Div, Rem][self.random.below(6)];
                    bin(op, self.expr(&Int, depth), self.expr(&Int, depth))
                }
                4 => index(self.expr(&ints_(), depth), self.expr(&Int, depth), Int),
                5 => lib("list.len", vec![self.expr(&ints_(), depth)], Int),
                6 => field(self.expr(&point(), depth), self.random.below(2) as u32, Int),
                7 => neg(self.expr(&Int, depth)),
                _ => {
                    let leaves = !self.contract && matches!(self.result, Type::Option(_)) && self.random.one_in(2);
                    e(ExprKind::Propagate { value: Box::new(self.expr(&option_of(Int), depth)), leaves }, Int)
                }
            },
            Bool => match self.random.below(6) {
                0 => bin([And, Or][self.random.below(2)], self.expr(&Bool, depth), self.expr(&Bool, depth)),
                1 => not(self.expr(&Bool, depth)),
                2 => {
                    let f = self.lambda(vec![Int], &Bool, depth);
                    lib(["list.any", "list.all"][self.random.below(2)], vec![self.expr(&ints_(), depth), f], Bool)
                }
                3 => {
                    let ty = self.ty();
                    bin([Eq, Ne][self.random.below(2)], self.expr(&ty, depth), self.expr(&ty, depth))
                }
                _ => {
                    let ty = [Int, Int, Str, ints_()][self.random.below(4)].clone();
                    bin([Lt, Le, Gt, Ge, Eq, Ne][self.random.below(6)], self.expr(&ty, depth), self.expr(&ty, depth))
                }
            },
            Str => match self.random.below(3) {
                0 => {
                    let ty = self.ty();
                    interp(vec![
                        Part::Value(self.expr(&Str, depth), None),
                        Part::Text("-".into()),
                        Part::Value(self.expr(&ty, depth), None),
                    ])
                }
                _ => bin(Add, self.expr(&Str, depth), self.expr(&Str, depth)),
            },
            Type::List(_) => match self.random.below(6) {
                0 | 1 => bin(Add, self.expr(&ints_(), depth), self.expr(&ints_(), depth)),
                2 => {
                    let f = self.lambda(vec![Int], &Int, depth);
                    lib("list.map", vec![self.expr(&ints_(), depth), f], ints_())
                }
                3 => {
                    let f = self.lambda(vec![Int], &Bool, depth);
                    lib("list.filter", vec![self.expr(&ints_(), depth), f], ints_())
                }
                4 => lib(
                    "option.or",
                    vec![
                        lib("map.get", vec![self.expr(&table(), depth), self.expr(&Int, depth)], option_of(ints_())),
                        self.expr(&ints_(), depth),
                    ],
                    ints_(),
                ),
                _ => e(ExprKind::List((0..self.random.below(4)).map(|_| self.expr(&Int, depth)).collect()), ints_()),
            },
            Type::Map(..) => {
                let pairs = (0..self.random.below(3)).map(|_| (self.expr(&Int, depth), self.expr(&ints_(), depth))).collect();
                map(Int, ints_(), pairs)
            }
            Type::Option(inner) => match self.random.below(3) {
                0 => {
                    let f = self.lambda(vec![Int], inner, depth);
                    lib("option.map", vec![self.expr(&option_of(Int), depth), f], ty.clone())
                }
                _ => some(self.expr(inner, depth)),
            },
            _ if self.random.one_in(2) => {
                let fields = vec![(self.random.below(2) as u32, self.expr(&Int, depth))];
                e(ExprKind::Update { base: Box::new(self.expr(&point(), depth)), fields }, point())
            }
            _ => e(ExprKind::Record(vec![self.expr(&Int, depth), self.expr(&Int, depth)]), point()),
        }
    }

    fn literal(&mut self, ty: &Type) -> Expr {
        let n = self.random.below(5) as i64 - 1;
        match ty {
            Int => int(if self.random.one_in(30) { i64::MAX - n.max(0) } else { n }),
            Bool => boolean(n > 1),
            Str => text(["", "a", "bc", "ñ", "a text that is longer than the others"][self.random.below(5)]),
            Type::List(_) => e(ExprKind::List((0..n.max(0)).map(int).collect()), ty.clone()),
            Type::Map(..) => map(Int, ints_(), vec![(int(n), e(ExprKind::List(vec![int(n)]), ints_()))]),
            Type::Option(_) if n < 1 => e(ExprKind::Variant(0, vec![]), ty.clone()),
            Type::Option(inner) => some(self.literal(inner)),
            Type::Unit => unit(),
            _ => e(ExprKind::Record(vec![int(n), int(1)]), point()),
        }
    }

    fn func(&mut self) -> Func {
        self.vars.clear();
        self.slots = 0;
        let ty = self.ty();
        self.result = ty.clone();
        self.new_var(ints_(), false);
        self.new_var(Int, false);
        self.contract = true;
        let requires = if self.random.one_in(4) { vec![self.expr(&Bool, 1)] } else { vec![] };
        self.contract = false;
        let body = self.block(&ty, 3);
        self.contract = true;
        let mut f = func("f", 2, 0, body);
        f.requires = requires;
        if self.random.one_in(3) {
            f.result_slot = self.new_var(ty, false);
            f.ensures = vec![bin(Or, self.expr(&Bool, 1), self.expr(&Bool, 2)), self.expr(&Bool, 1)];
        }
        f.slots = self.slots;
        f
    }
}

fn make(seed: u64) -> Program {
    let random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut maker = Maker { random, funcs: vec![], vars: vec![], slots: 0, looping: false, contract: false, result: Int };
    for _ in 0..3 {
        let f = maker.func();
        maker.funcs.push(f);
    }
    let main = maker.func();
    let mut main = Func { params: 0, requires: vec![], ensures: vec![], ..main };
    // The arguments of the others are variables here.
    let start = vec![set(0, e(ExprKind::List(vec![int(1), int(2), int(3)]), ints_())), set(1, int(2)), main.body];
    main.body = block(start);
    Program { needs: vec![], funcs: maker.funcs, main, tests: vec![] }
}

/// A program as text, for the message when something differs.
fn text_of(program: &Program) -> String {
    let func = |(i, f): (usize, &Func)| {
        let all = |word: &str, list: &[Expr]| list.iter().map(|e| format!(" {word} {}", src(e))).collect::<String>();
        format!("fn f{i}{}{} [result v{}] {}\n", all("requires", &f.requires), all("ensures", &f.ensures), f.result_slot, src(&f.body))
    };
    program.funcs.iter().chain([&program.main]).enumerate().map(func).collect()
}

fn src(e: &Expr) -> String {
    let all = |items: &[Expr]| items.iter().map(src).collect::<Vec<_>>().join(", ");
    let place = |p: &Place| {
        let steps = p.path.iter().map(|s| match s {
            Step::Field(i) => format!(".{i}"),
            Step::Index(e) => format!("[{}]", src(e)),
        });
        format!("v{}{}", p.slot, steps.collect::<String>())
    };
    match &e.kind {
        ExprKind::Const(v) => format!("{v:?}"),
        ExprKind::Local(s) => format!("v{s}"),
        ExprKind::Block { items, value } => {
            format!("{{ {}{} }}", items.iter().map(src).collect::<Vec<_>>().join("; "), if *value { "" } else { ";" })
        }
        ExprKind::Let { pat, value } => format!("let {pat:?} = {}", src(value)),
        ExprKind::Assign { place: p, op, value } => format!("{} {op:?}= {}", place(p), src(value)),
        ExprKind::Unary(op, a) => format!("{op:?}({})", src(a)),
        ExprKind::Binary(op, a, b) => format!("({} {op:?} {})", src(a), src(b)),
        ExprKind::Call(f, args) => format!("f{f}({})", all(args)),
        ExprKind::CallValue(f, args) => format!("{}({})", src(f), all(args)),
        ExprKind::Builtin { id, change, args, .. } => {
            let place = change.as_ref().map_or(String::new(), place);
            format!("{}({place}; {})", builtins::ALL[*id as usize].name, all(args))
        }
        ExprKind::Lambda(l) => format!("|{} params, captures {:?}| {}", l.params, l.captures, src(&l.body)),
        ExprKind::List(items) => format!("[{}]", all(items)),
        ExprKind::Update { base, fields } => format!("{{..{}, {}: {}}}", src(base), fields[0].0, src(&fields[0].1)),
        ExprKind::Index(a, i) => format!("{}[{}]", src(a), src(i)),
        ExprKind::Field(a, i) => format!("{}.{i}", src(a)),
        ExprKind::Propagate { value, leaves } => format!("{}?{}", src(value), if *leaves { "" } else { "!" }),
        ExprKind::If(c, a, b) => format!("if {} {} else {}", src(c), src(a), b.as_ref().map_or(String::new(), |b| src(b))),
        ExprKind::Match { value, arms } => {
            let arms = arms.iter().map(|a| format!("{:?} if {} => {}", a.pat, a.guard.as_ref().map_or("true".into(), src), src(&a.body)));
            format!("match {} {{ {} }}", src(value), arms.collect::<Vec<_>>().join(", "))
        }
        ExprKind::For { pat, iter, body } => format!("for {pat:?} in {} {}", src(iter), src(body)),
        ExprKind::Return(Some(v)) => format!("return {}", src(v)),
        ExprKind::Try(body) => format!("try {}", src(body)),
        ExprKind::Variant(_, args) => format!("Option({})", all(args)),
        ExprKind::Record(items) => format!("P({})", all(items)),
        ExprKind::Map(pairs) => pairs.iter().map(|(k, v)| format!("{{{}: {}}}", src(k), src(v))).collect(),
        ExprKind::Interp(parts) => {
            let parts = parts.iter().map(|p| if let Part::Value(e, _) = p { format!("{{{}}}", src(e)) } else { "-".into() });
            format!("f\"{}\"", parts.collect::<String>())
        }
        other => format!("{other:?}").chars().take(60).collect(),
    }
}

/// The value or the error of both, and what they did.
fn same(seed: u64) -> Option<bool> {
    let program = make(seed);
    let hosts = [Memory::default(), Memory::default()];
    let mut simple = Simple { program: &program, host: &hosts[0], work: 100_000 };
    let want = match simple.call(&program.main, vec![]) {
        Ok(value) => Ok(value),
        Err(Stop::Error(error)) => Err((error.code, error.span)),
        Err(Stop::Enough) => return None,
        Err(_) => panic!("seed {seed}: left the program"),
    };
    let result = run(&program, &hosts[1], &Limits::default());
    let got = result.clone().map_err(|error| (error.code, error.span));
    assert_eq!(format!("{got:?}"), format!("{want:?}"), "seed {seed} {result:?}\n{}", text_of(&program));
    let [a, b] = hosts.map(|h| (h.printed.into_inner().unwrap(), h.writes.into_inner().unwrap()));
    assert_eq!(a, b, "seed {seed}\n{}", text_of(&program));
    Some(want.is_ok())
}

#[test]
fn random_programs_do_the_same() {
    let count = std::env::var("PROGRAMS").ok().and_then(|n| n.parse().ok()).unwrap_or(4000u64);
    let first = std::env::var("SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(1u64);
    // The simple interpreter calls itself for every part of an expression.
    let work = move || {
        (first..first + count).map(same).fold([0; 3], |mut n, end| {
            n[end.map_or(2, usize::from)] += 1;
            n
        })
    };
    let [failed, good, long] = std::thread::Builder::new().stack_size(256 << 20).spawn(work).unwrap().join().unwrap();
    println!("{good} with a value, {failed} with an error, {long} too long");
    assert!(good > count / 4 && failed > count / 50, "the programs are not varied enough");
}
