//! Random programs, run by the machine and by the simplest interpreter that could be right. Both have to give the same value or the same
//! error at the same place, print the same, leave the same files and count the same steps, by the rules of section 7 of SPEC.md. This is
//! what keeps the shortcuts of the compiler honest.
//!
//! `PROGRAMS=1000000 SEED=1 cargo test --release -p tanda-vm --test compare` runs more of them.
mod common;
use common::*;
use std::cmp::Ordering;
use std::sync::Arc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Arg, Expr, ExprKind, Func, Lambda, Lent, Part, Pat, Place, Program, Step};
use tanda_core::types::EnumType;
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{builtins, CType, Error, Extern, Host, Span, Type, Value};
use tanda_std::Lib;
use tanda_vm::{run_counted, Limits};

// The interpreter

enum Stop {
    /// Out of this many loops, and out of the one around them
    Break(u32),
    Continue(u32),
    Return(Value),
    Error(Error),
    /// A limit was passed here, which `try` does not catch
    Limit(Span),
    /// The program does too much for a test
    Enough,
}
type Res = Result<Value, Stop>;

struct Simple<'a> {
    program: &'a Program,
    host: &'a Memory,
    work: usize,
    steps: u64,
    calls: usize,
    /// The most of both
    limits: (u64, usize),
}

enum Function {
    Lambda(Arc<Lambda>, Vec<Value>),
    Named(u32),
}

fn stop(code: &'static str, span: Span) -> Stop {
    Stop::Error(Error { code, msg: String::new(), span: Some(span) })
}

impl Simple<'_> {
    fn spend(&mut self, n: usize) -> Result<(), Stop> {
        self.work = self.work.checked_sub(n + 1).ok_or(Stop::Enough)?;
        Ok(())
    }

    fn count(&mut self, steps: usize, span: Span) -> Result<(), Stop> {
        self.steps += steps as u64;
        if self.steps > self.limits.0 {
            return Err(Stop::Limit(span));
        }
        Ok(())
    }

    /// Something that is a call, at this place.
    fn enter(&mut self, span: Span, call: impl FnOnce(&mut Self) -> Res) -> Res {
        self.count(1, span)?;
        if self.calls >= self.limits.1 {
            return Err(Stop::Limit(span));
        }
        self.calls += 1;
        let value = call(self);
        self.calls -= 1;
        value
    }

    fn call(&mut self, f: &Func, args: Vec<Value>) -> Res {
        self.lend(f, args).map(|(value, _)| value)
    }

    /// Also what the parameters are at the end
    fn lend(&mut self, f: &Func, args: Vec<Value>) -> Result<(Value, Vec<Value>), Stop> {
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
        Ok((value, env))
    }

    fn apply(&mut self, f: &Value, args: Vec<Value>) -> Res {
        let Value::Func(f) = f else { panic!("a function") };
        let (lambda, captures) = match f.downcast_ref::<Function>().unwrap() {
            Function::Lambda(lambda, captures) => (lambda, captures),
            Function::Named(f) => {
                let program = self.program;
                return self.call(&program.funcs[*f as usize], args);
            }
        };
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
            Step::Field(i) | Step::Case(i) => Ok(Ok(*i)),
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
                let value = if *op == Some(BinOp::Add) && joins(&value.ty) {
                    // `x += a + b` is the chain `x + a + b`
                    let parts = self.chain(value, env)?;
                    self.count(parts.iter().map(weigh).sum(), e.span)?;
                    joined(&parts)
                } else {
                    self.eval(value, env)?
                };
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
            ExprKind::Binary(BinOp::Add, ..) if joins(&e.ty) => {
                let parts = self.chain(e, env)?;
                self.spend(parts.iter().map(size).sum())?;
                self.count(parts[1..].iter().map(weigh).sum(), e.span)?;
                joined(&parts)
            }
            ExprKind::Binary(op, a, b) => {
                let (a, b) = (self.eval(a, env)?, self.eval(b, env)?);
                self.spend(size(&a) + size(&b))?;
                if !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem) {
                    self.count(weigh(&a).min(weigh(&b)), e.span)?;
                }
                binary(*op, &a, &b).ok_or_else(|| stop("R001", e.span))?
            }
            ExprKind::Call(f, args) => {
                let args = self.all(args, env)?;
                let program = self.program;
                self.enter(e.span, |me| me.call(&program.funcs[*f as usize], args))?
            }
            ExprKind::Lend(f, args) => {
                let func = &self.program.funcs[*f as usize];
                let (mut values, mut places) = (vec![], vec![]);
                for (i, arg) in args.iter().enumerate() {
                    values.push(match arg {
                        Arg::Value(a) => self.eval(a, env)?,
                        Arg::Place(place) => {
                            places.push((i, place.slot as usize, self.steps(place, env)?));
                            Value::Unit
                        }
                    });
                }
                assert!(places.iter().map(|p| p.0 as u32).eq(func.changes.iter().copied()));
                for (i, slot, steps) in &places {
                    values[*i] = find(&mut env[*slot].clone(), steps).map_err(|code| stop(code, e.span))?.clone();
                }
                self.enter(e.span, |me| {
                    let (value, left) = me.lend(func, values)?;
                    for (i, slot, steps) in &places {
                        *find(&mut env[*slot], steps).unwrap_or_else(|code| panic!("{code}")) = left[*i].clone();
                    }
                    Ok(value)
                })?
            }
            ExprKind::Within { parts, body } => {
                let mut places = vec![];
                for one in parts {
                    let steps = self.steps(&one.place, env)?;
                    env[one.slot as usize] = find(&mut env[one.place.slot as usize], &steps).unwrap().clone();
                    places.push((one.slot as usize, one.place.slot as usize, steps));
                }
                self.spend(places.iter().map(|p| size(&env[p.1])).sum())?;
                let value = self.eval(body, env);
                if !matches!(value, Err(Stop::Limit(_) | Stop::Enough)) {
                    for (slot, root, steps) in places {
                        *find(&mut env[root], &steps).unwrap() = env[slot].clone();
                    }
                }
                value?
            }
            ExprKind::FuncRef(f) => Value::Func(Arc::new(Function::Named(*f))),
            ExprKind::CallValue(f, args) => {
                let f = self.eval(f, env)?;
                let args = self.all(args, env)?;
                self.enter(e.span, |me| me.apply(&f, args))?
            }
            ExprKind::Lambda(lambda) => {
                let captures = lambda.captures.iter().map(|slot| env[*slot as usize].clone()).collect();
                Value::Func(Arc::new(Function::Lambda(lambda.clone(), captures)))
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
            ExprKind::Variant(n, args) if matches!(e.ty, Type::Enum(_)) => {
                let Type::Enum(of) = &e.ty else { panic!() };
                Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: *n, args: self.all(args, env)? }))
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
                let list = Value::list((a..b).map(Value::Int).collect());
                self.count(weigh(&list), e.span)?;
                list
            }
            ExprKind::ToJson(a) => {
                let value = self.eval(a, env)?;
                self.spend(size(&value))?;
                let value = tanda_std::to_data(value).map_err(|error| stop(error.code, e.span))?;
                if !matches!(a.kind, ExprKind::Const(_)) {
                    self.count(weigh(&value), e.span)?;
                }
                value
            }
            ExprKind::Slice(a, range) => {
                let (a, range) = (self.eval(a, env)?, self.eval(range, env)?);
                self.spend(size(&a))?;
                let Value::Range(from, to) = range else { panic!() };
                let part = |len: usize| {
                    let good = 0 <= from && from <= to && to <= len as i64;
                    good.then_some(from as usize..to as usize).ok_or_else(|| stop("R002", e.span))
                };
                let value = match &a {
                    Value::List(items) => Value::list(items[part(items.len())?].to_vec()),
                    Value::Str(text) => {
                        let chars: Vec<char> = text.chars().collect();
                        Value::str(chars[part(chars.len())?].iter().collect::<String>())
                    }
                    _ => panic!(),
                };
                self.count(weigh(&value), e.span)?;
                value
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
                        Err(Stop::Break(0)) => break,
                        Err(Stop::Break(n)) => return Err(Stop::Break(n - 1)),
                        Err(Stop::Continue(n)) if n > 0 => return Err(Stop::Continue(n - 1)),
                        Err(Stop::Continue(_)) => {}
                        other => drop(other?),
                    }
                    // This turn is over, and it goes back to the condition.
                    self.count(1, e.span)?;
                }
                Value::Unit
            }
            ExprKind::For { pat, iter, body } => {
                for item in items(self.over(iter, env)?) {
                    self.count(1, e.span)?;
                    assert!(fits(pat, &item, env));
                    match self.eval(body, env) {
                        Err(Stop::Break(0)) => break,
                        Err(Stop::Break(n)) => return Err(Stop::Break(n - 1)),
                        Err(Stop::Continue(n)) if n > 0 => return Err(Stop::Continue(n - 1)),
                        Err(Stop::Continue(_)) => {}
                        other => drop(other?),
                    }
                }
                Value::Unit
            }
            ExprKind::Break(n) => return Err(Stop::Break(*n)),
            ExprKind::Continue(n) => return Err(Stop::Continue(*n)),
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
            ExprKind::Assert { cond, .. } => match self.eval(cond, env)? {
                Value::Bool(true) => Value::Unit,
                _ => return Err(stop("R005", cond.span)),
            },
            ExprKind::Interp(parts) => {
                let mut out = String::new();
                for part in parts {
                    match part {
                        Part::Text(text) => out.push_str(text),
                        Part::Value(e, _) => out.push_str(&tanda_std::text(&self.eval(e, env)?)),
                    }
                }
                self.spend(out.len() / 8)?;
                self.count(out.len() / 1024, e.span)?;
                Value::str(out)
            }
            ExprKind::Extern(f, args) => {
                let mut values = vec![];
                let mut places = vec![];
                for (i, arg) in args.iter().enumerate() {
                    values.push(match arg {
                        Arg::Value(a) => self.eval(a, env)?,
                        Arg::Place(place) => {
                            places.push((i, place, self.steps(place, env)?));
                            Value::Unit
                        }
                    });
                }
                for (i, place, steps) in &places {
                    let mut root = env[place.slot as usize].clone();
                    let found = find(&mut root, steps).map_err(|code| stop(code, e.span))?;
                    let Value::Bytes(bytes) = found else { panic!("{found:?}") };
                    values[*i] = Value::Bytes(Arc::new(bytes.to_vec()));
                }
                self.spend(values.iter().map(size).sum())?;
                self.count(1 + values.iter().map(weigh).sum::<usize>(), e.span)?;
                let result = self.host.foreign(&self.program.externs[*f as usize], &mut values);
                for (i, place, steps) in &places {
                    *find(&mut env[place.slot as usize], steps).unwrap_or_else(|code| panic!("{code}")) = values[*i].clone();
                }
                result.map_err(|error| stop(error.code, e.span))?
            }
            ExprKind::Builtin { id, change, args, .. } => {
                let name = builtins::ALL[*id as usize].name;
                let steps = change.as_ref().map_or(Ok(vec![]), |place| self.steps(place, env))?;
                let mut values = vec![];
                for (i, a) in args.iter().enumerate() {
                    let loops = i == 0 && matches!(args.last(), Some(f) if matches!(f.ty, Type::Fn(..)));
                    values.push(if loops { self.over(a, env)? } else { self.eval(a, env)? });
                }
                self.spend(values.iter().map(size).sum())?;
                let mut moved = 0;
                let value = match (change, tanda_std::lookup(name)) {
                    (Some(place), Some(Lib::Change(f))) => {
                        let root = find(&mut env[place.slot as usize], &steps).map_err(|code| stop(code, e.span))?;
                        if ["list.insert", "list.remove", "map.remove", "json.remove"].contains(&name) {
                            moved = weigh(root);
                        }
                        f(root, &values).map_err(|error| stop(error.code, e.span))?
                    }
                    (_, Some(Lib::Pure(f))) => f(&values, &[]).map_err(|error| stop(error.code, e.span))?,
                    _ => {
                        let called = name == "list.par_map" || args.last().is_some_and(|f| !matches!(f.kind, ExprKind::Lambda(_)));
                        self.machine(name, &values, called, e.span)?
                    }
                };
                if !matches!(args.last(), Some(f) if matches!(f.ty, Type::Fn(..))) && !free(name) {
                    self.count(moved + values.iter().map(weigh).sum::<usize>() + weigh(&value), e.span)?;
                }
                value
            }
            other => panic!("{other:?}"),
        })
    }

    /// What a loop goes over. A range is not made into a list for that.
    fn over(&mut self, e: &Expr, env: &mut Vec<Value>) -> Res {
        let ExprKind::RangeToList(range) = &e.kind else { return self.eval(e, env) };
        let range = self.eval(range, env)?;
        self.spend(size(&range))?;
        Ok(range)
    }

    /// The parts of `a + b + c`, whatever its brackets are.
    fn chain(&mut self, e: &Expr, env: &mut Vec<Value>) -> Result<Vec<Value>, Stop> {
        match &e.kind {
            ExprKind::Binary(BinOp::Add, a, b) if joins(&e.ty) => {
                let mut parts = self.chain(a, env)?;
                parts.append(&mut self.chain(b, env)?);
                Ok(parts)
            }
            _ => Ok(vec![self.eval(e, env)?]),
        }
    }

    /// `called` says that the function is not a part of the loop.
    fn machine(&mut self, name: &str, args: &[Value], called: bool, span: Span) -> Res {
        let f = args.last().cloned().unwrap_or(Value::Unit);
        let run = |me: &mut Self, args: Vec<Value>| if called { me.enter(span, |me| me.apply(&f, args)) } else { me.apply(&f, args) };
        match (name, args) {
            ("print", [value]) => {
                self.host.print(&tanda_std::text(value));
                return Ok(Value::Unit);
            }
            ("write", _) => return Ok(self.host.call(name, args, &[]).unwrap()),
            ("fail", _) => return Err(stop("R008", span)),
            ("option.map", [Value::Some(v), _]) => return Ok(Value::some(run(self, vec![(**v).clone()])?)),
            ("option.and_then", [Value::Some(v), _]) => return run(self, vec![(**v).clone()]),
            ("option.map" | "option.and_then", [none, _]) => return Ok(none.clone()),
            _ => {}
        }
        let list = items(args[0].clone());
        let mut acc = args[1].clone();
        // What the function gave for each item, as far as it was asked
        let mut given = vec![];
        for (i, x) in list.iter().enumerate() {
            self.count(1, span)?;
            let mut with = vec![x.clone()];
            if name == "list.fold" {
                with.insert(0, acc.clone());
            }
            let value = run(self, with)?;
            self.spend(size(&value))?;
            match (name, &value) {
                ("list.any", Value::Bool(true)) => return Ok(Value::Bool(true)),
                ("list.all", Value::Bool(false)) => return Ok(Value::Bool(false)),
                ("list.find", Value::Bool(true)) => return Ok(Value::some(x.clone())),
                ("list.position", Value::Bool(true)) => return Ok(Value::some(Value::Int(i as i64))),
                ("list.fold", _) => acc = value.clone(),
                ("list.flat_map", _) => self.count(weigh(&value), span)?,
                _ => {}
            }
            given.push(value);
        }
        let yes = Value::Bool(true);
        let which = |wanted: bool| {
            let kept = list.iter().zip(&given).filter(|(_, g)| (**g == yes) == wanted).map(|(x, _)| x.clone());
            Value::list(kept.collect())
        };
        let best = |wanted: Ordering| {
            let best = (0..list.len()).reduce(|a, b| if given[b].order(&given[a]) == wanted { b } else { a });
            Value::option(best.map(|i| list[i].clone()))
        };
        if ["list.sort_by", "list.min_by", "list.max_by", "list.group_by", "list.partition"].contains(&name) {
            self.count(list.len() / 32, span)?;
        }
        Ok(match name {
            "list.map" | "list.par_map" => Value::list(given),
            "list.each" => Value::Unit,
            "list.fold" => acc,
            "list.any" => Value::Bool(false),
            "list.all" => Value::Bool(true),
            "list.find" | "list.position" => Value::None,
            "list.filter" => which(true),
            "list.partition" => Value::Tuple(Arc::new(vec![which(true), which(false)])),
            "list.count" => Value::Int(given.iter().filter(|g| **g == yes).count() as i64),
            "list.flat_map" => Value::list(given.into_iter().flat_map(items).collect()),
            "list.filter_map" => {
                let inside = |v| if let Value::Some(v) = v { Some((*v).clone()) } else { None };
                Value::list(given.into_iter().filter_map(inside).collect())
            }
            "list.min_by" => best(Ordering::Less),
            "list.max_by" => best(Ordering::Greater),
            "list.sort_by" => {
                let mut pairs: Vec<_> = given.iter().zip(&list).collect();
                pairs.sort_by(|a, b| a.0.order(b.0));
                Value::list(pairs.into_iter().map(|(_, x)| x.clone()).collect())
            }
            "list.group_by" => {
                let mut groups = Map::default();
                for (key, x) in given.into_iter().zip(list) {
                    let Value::List(group) = groups.entry(Key(key)).or_insert(Value::list(vec![])) else { panic!() };
                    Arc::make_mut(group).push(x);
                }
                Value::Map(Arc::new(groups))
            }
            _ => panic!("{name}"),
        })
    }
}

/// `+` on these joins them.
fn joins(ty: &Type) -> bool {
    matches!(ty, Type::Str | Type::Bytes | Type::List(_))
}

fn joined(parts: &[Value]) -> Value {
    match &parts[0] {
        Value::Str(_) => Value::str(parts.iter().map(|p| if let Value::Str(s) = p { &**s } else { panic!() }).collect::<String>()),
        Value::Bytes(_) => {
            Value::Bytes(Arc::new(parts.iter().flat_map(|p| if let Value::Bytes(b) = p { b.to_vec() } else { panic!() }).collect()))
        }
        _ => Value::list(parts.iter().cloned().flat_map(items).collect()),
    }
}

fn weigh(value: &Value) -> usize {
    match value {
        Value::Str(text) => text.len() / 1024,
        Value::Bytes(bytes) => bytes.len() / 1024,
        Value::List(items) => items.len() / 32,
        Value::Map(map) => map.len() / 16,
        _ => 0,
    }
}

/// The builtins that look at one place or change one, as the SPEC has them.
fn free(name: &str) -> bool {
    let (of, what) = name.split_once('.').unwrap_or(("", name));
    let names = match of {
        "option" | "result" => return true,
        "list" => "len is_empty first last get push pop",
        "map" => "len is_empty get has insert",
        "json" => "get has set list str int float bool is_null",
        "str" => "is_empty",
        "bytes" => "len get int_be int_le float_be float_le",
        _ => "",
    };
    names.split(' ').any(|n| n == what)
}

fn size(value: &Value) -> usize {
    match value {
        Value::List(items) => items.len(),
        Value::Str(text) => text.len() / 8,
        Value::Map(map) => map.len(),
        Value::Range(a, b) => (b - a).max(0) as usize,
        _ => 0,
    }
}

fn items(value: Value) -> Vec<Value> {
    match value {
        Value::List(items) => (*items).clone(),
        Value::Range(a, b) => (a..b).map(Value::Int).collect(),
        Value::Map(map) => map.iter().map(|(k, v)| Value::Tuple(Arc::new(vec![k.0.clone(), v.clone()]))).collect(),
        Value::Str(text) => text.chars().map(|c| Value::str(c.to_string())).collect(),
        other => panic!("{other:?}"),
    }
}

fn find<'v>(root: &'v mut Value, steps: &[Result<u32, Value>]) -> Result<&'v mut Value, &'static str> {
    let mut at = root;
    for step in steps {
        at = match (at, step) {
            (Value::Record(r), Ok(i)) => &mut Arc::make_mut(r).fields[*i as usize],
            (Value::Tuple(t), Ok(i)) => &mut Arc::make_mut(t)[*i as usize],
            (Value::Enum(v), Ok(i)) => &mut Arc::make_mut(v).args[*i as usize],
            (Value::Some(v), Ok(0)) => Arc::make_mut(v),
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
        (BinOp::Add, Value::Str(_) | Value::Bytes(_) | Value::List(_), _) => joined(&[a.clone(), b.clone()]),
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
        (Pat::Variant(n, pats), Value::Enum(v)) => *n == v.variant && pats.iter().zip(&v.args).all(|(p, v)| fits(p, v, env)),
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
    looping: usize,
    /// Conditions of a function cannot leave it
    contract: bool,
    /// Without effects, for what `par_map` runs: several at once would print in any order
    quiet: bool,
    /// Inside of a `try` that is followed by a look at the variables from before it
    trying: bool,
    /// What is lent next is the head of a `while let`: when the pattern does not fit, the loop ends.
    ends: bool,
    result: Type,
}

fn ints_() -> Type {
    list_of(Int)
}
fn many_bytes() -> Type {
    list_of(Bytes)
}
fn table() -> Type {
    map_of(Int, ints_())
}
fn names() -> Type {
    map_of(Str, ints_())
}
fn spot() -> Type {
    Type::Tuple(vec![Int, Int])
}
fn cells() -> Type {
    map_of(spot(), Int)
}
fn pair() -> Type {
    Type::Tuple(vec![Int, ints_()])
}
/// `enum G { None, One(Int), Two(Int, [Int]), In((Int, [Int])) }`
fn cases() -> Type {
    let variants = vec![("None", vec![]), ("One", vec![Int]), ("Two", vec![Int, ints_()]), ("In", vec![pair()])];
    Type::Enum(Arc::new(EnumType { name: "G".into(), variants: variants.into_iter().map(|(name, types)| (name.into(), types)).collect() }))
}
fn case(n: u32, args: Vec<Expr>) -> Expr {
    e(ExprKind::Variant(n, args), cases())
}
/// The type of a field of a record or tuple
fn field_type(of: &Type, i: u32) -> Type {
    if let Type::Tuple(items) = of {
        items[i as usize].clone()
    } else {
        Int
    }
}

impl Maker {
    fn ty(&mut self) -> Type {
        let all = [Int, Int, Bool, Str, ints_(), ints_(), table(), option_of(ints_()), option_of(Int), point(), Bytes, many_bytes()];
        let more = [pair(), pair(), cases(), cases(), names(), cells()];
        let n = self.random.below(18);
        all.get(n).unwrap_or(&more[n % 6]).clone()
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
        self.looping += 1;
        let body = self.block(&Unit, depth);
        self.looping -= 1;
        body
    }

    fn step(&mut self, ty: &Type, depth: usize) -> Option<(u32, Vec<Step>)> {
        // A place of this type inside of a variable, or the variable
        let small = self.random.below(3) as i64;
        let at = if self.random.one_in(3) { self.expr(&Int, depth) } else { int(small) };
        match (ty, self.random.below(3)) {
            (Int, _) if self.random.one_in(3) => match self.random.below(3) {
                0 => Some((self.var(&pair(), true)?, vec![Step::Field(0)])),
                1 => Some((self.var(&pair(), true)?, vec![Step::Field(1), Step::Index(at)])),
                _ => {
                    let slot = self.var(&cells(), true)?;
                    Some((slot, vec![Step::Index(self.expr(&spot(), depth))]))
                }
            },
            (t, _) if *t == ints_() && self.random.one_in(3) => {
                if self.random.one_in(2) {
                    return Some((self.var(&pair(), true)?, vec![Step::Field(1)]));
                }
                let slot = self.var(&names(), true)?;
                Some((slot, vec![Step::Index(self.expr(&Str, depth))]))
            }
            (Int, 0) => Some((self.var(&ints_(), true)?, vec![Step::Index(at)])),
            (Int, 1) => Some((self.var(&point(), true)?, vec![Step::Field(small as u32 % 2)])),
            (Int, _) if self.random.one_in(2) => Some((self.var(&table(), true)?, vec![Step::Index(int(small)), Step::Index(at)])),
            (t, 0 | 1) if *t == ints_() => Some((self.var(&table(), true)?, vec![Step::Index(at)])),
            (Bytes, 0) => Some((self.var(&many_bytes(), true)?, vec![Step::Index(at)])),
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
        match self.random.below(27) {
            26 => self.while_let(depth),
            23 => self.caught(depth),
            24 | 25 if self.trying => check(self.expr(&Bool, depth), None),
            20..=22 => {
                let ty = self.lendable();
                self.within(&ty, depth).unwrap_or_else(unit)
            }
            18 | 19 if !self.quiet => self.lend(depth).unwrap_or_else(unit),
            16 | 17 if !self.quiet => self.mix(depth).unwrap_or_else(unit),
            0 if self.random.one_in(3) => {
                let value = self.expr(&pair(), depth);
                bind(Pat::Tuple(vec![Pat::Bind(self.new_var(Int, true)), Pat::Bind(self.new_var(ints_(), true))]), value)
            }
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
                match self.random.below(5) {
                    3 => change("list.insert", slot, path, vec![int(0), self.expr(&Int, depth)], Unit),
                    4 => change("list.remove", slot, path, vec![self.expr(&Int, depth)], Int),
                    0 => change("list.extend", slot, path, vec![self.expr(&ints_(), depth)], Unit),
                    1 => change("list.pop", slot, path, vec![], option_of(Int)),
                    _ => change("list.push", slot, path, vec![self.expr(&Int, depth)], Unit),
                }
            }
            9 if self.random.one_in(2) => {
                let (ty, key, value) = if self.random.one_in(2) { (names(), Str, ints_()) } else { (cells(), spot(), Int) };
                let Some(slot) = self.var(&ty, true) else { return unit() };
                let key = self.expr(&key, depth);
                if self.random.one_in(4) {
                    return change("map.remove", slot, vec![], vec![key], option_of(value));
                }
                let args = vec![key, self.expr(&value, depth)];
                change("map.insert", slot, vec![], args, Unit)
            }
            9 => {
                let Some(slot) = self.var(&table(), true) else { return unit() };
                if self.random.one_in(4) {
                    return change("map.remove", slot, vec![], vec![self.expr(&Int, depth)], option_of(ints_()));
                }
                let args = vec![self.expr(&Int, depth), self.expr(&ints_(), depth)];
                change("map.insert", slot, vec![], args, Unit)
            }
            10 => {
                // The counter comes first, so that `continue` does not make it endless.
                let known = self.vars.len();
                let counter = self.new_var(Int, false);
                let (most, more) = (int(self.random.below(4) as i64), add_to(counter, int(1)));
                let endless = self.random.one_in(3);
                let cond = if endless { boolean(true) } else { bin(Lt, i(counter), most.clone()) };
                let cond = if self.random.one_in(4) { bin(And, cond, self.expr(&Bool, depth)) } else { cond };
                let leaves = when(bin(Gt, i(counter), most), leave(ExprKind::Break(0)));
                let body = self.body(depth);
                self.vars.truncate(known);
                let start = set(counter, int(0));
                block(vec![start, whilst(cond, if endless { vec![more, leaves, body] } else { vec![more, body] }), unit()])
            }
            11 => {
                let known = self.vars.len();
                let (pat, iter) = match self.random.below(7) {
                    5 => {
                        let iter = self.expr(&names(), depth);
                        (Pat::Tuple(vec![Pat::Bind(self.new_var(Str, false)), Pat::Any]), iter)
                    }
                    6 => {
                        let iter = self.expr(&cells(), depth);
                        let key = Pat::Tuple(vec![Pat::Bind(self.new_var(Int, false)), Pat::Any]);
                        (Pat::Tuple(vec![key, Pat::Bind(self.new_var(Int, false))]), iter)
                    }
                    0 => {
                        let to = int(self.random.below(4) as i64);
                        (Pat::Bind(self.new_var(Int, false)), range(int(0), to))
                    }
                    1 => {
                        let iter = self.expr(&ints_(), depth);
                        (Pat::Bind(self.new_var(Int, false)), iter)
                    }
                    2 => {
                        let iter = self.expr(&Str, depth);
                        (Pat::Bind(self.new_var(Str, false)), iter)
                    }
                    3 => (Pat::Any, self.expr(&table(), depth)),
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
            13 if self.looping > 0 => {
                let cond = self.expr(&Bool, depth);
                let out = self.random.below(self.looping) as u32;
                when(cond, self.jump(out, depth))
            }
            13 if self.contract => unit(),
            13 => {
                let ty = self.result.clone();
                when(self.expr(&Bool, depth), give(self.expr(&ty, depth)))
            }
            14 if self.quiet => unit(),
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
            _ => self.over("list.each", &Unit, Unit, depth),
        }
    }

    /// A function of a library. What it writes into can also be what it reads, before and after.
    fn mix(&mut self, depth: usize) -> Option<Expr> {
        let a = self.expr(&Int, depth);
        let b = self.expr(&Bytes, depth);
        let (slot, path) = self.step(&Bytes, depth)?;
        let args = vec![Arg::Value(a), Arg::Value(b), Arg::Place(place(slot, path))];
        let call = e(ExprKind::Extern(0, args), Int);
        Some(set(self.new_var(Int, true), call))
    }

    /// A call of a function that changes places. They are in different variables.
    fn lend(&mut self, depth: usize) -> Option<Expr> {
        let fit: Vec<usize> = (0..self.funcs.len()).filter(|i| !self.funcs[*i].changes.is_empty()).collect();
        let index = *fit.get(self.random.below(fit.len().max(1)))?;
        let (types, changes, result) =
            (self.funcs[index].types.clone(), self.funcs[index].changes.clone(), self.funcs[index].result.clone());
        let mut args = vec![];
        let mut used = vec![];
        for (i, ty) in (0..).zip(&types) {
            args.push(if changes.contains(&i) {
                let (slot, path) = self.step(ty, depth).filter(|(slot, _)| !used.contains(slot))?;
                used.push(slot);
                Arg::Place(place(slot, path))
            } else {
                Arg::Value(self.expr(ty, depth))
            });
        }
        let call = e(ExprKind::Lend(index as u32, args), result.clone());
        // Sometimes the result goes to a variable that the function changed.
        if let Some(slot) = used.iter().find(|s| self.vars.iter().any(|(v, t, _)| v == *s && *t == result)) {
            if self.random.one_in(2) {
                return Some(assign(*slot, vec![], None, call));
            }
        }
        Some(set(self.new_var(result, true), call))
    }

    /// `while let P = &mut place { }`
    fn while_let(&mut self, depth: usize) -> Expr {
        let known = self.vars.len();
        let counter = self.new_var(Int, false);
        let most = int(self.random.below(4) as i64);
        let ty = [option_of(ints_()), option_of(Int), cases()][self.random.below(3)].clone();
        self.looping += 1;
        self.ends = true;
        let turn = self.within(&ty, depth);
        self.ends = false;
        self.looping -= 1;
        self.vars.truncate(known);
        let Some(turn) = turn else { return unit() };
        let leaves = when(bin(Gt, i(counter), most), leave(ExprKind::Break(0)));
        block(vec![set(counter, int(0)), whilst(boolean(true), vec![add_to(counter, int(1)), leaves, turn]), unit()])
    }

    /// A `try` around something that changes variables from before it and may fail in the middle, and then what they have.
    fn caught(&mut self, depth: usize) -> Expr {
        let known = self.vars.len();
        // One that can be lent for certain
        let ty = self.lendable();
        let value = self.literal(&ty);
        let made = set(self.new_var(ty.clone(), true), value);
        let before = self.vars.len();
        let outer = std::mem::replace(&mut self.trying, true);
        let mut items = vec![self.within(&ty, depth).unwrap_or_else(unit)];
        if self.random.one_in(3) {
            items.push(self.stmt(depth));
        }
        items.push(unit());
        self.trying = outer;
        self.vars.truncate(before);
        let shown: Vec<_> = self.vars.iter().rev().filter(|v| v.2).take(6).cloned().collect();
        let mut parts = vec![];
        for (slot, ty, _) in shown {
            parts.extend([Part::Value(v(slot, ty), None), Part::Text(" ".into())]);
        }
        let seen = self.new_var(result_of(Unit), false);
        let good = lib("result.is_ok", vec![v(seen, result_of(Unit))], Bool);
        parts.push(Part::Value(good, None));
        let done = set(seen, attempt(block(items)));
        // `par_map` cannot print, but what it gives may have the text.
        let show = if self.quiet { set(self.new_var(Str, false), interp(parts)) } else { lib("print", vec![interp(parts)], Unit) };
        self.vars.truncate(known);
        block(vec![made, done, show, unit()])
    }

    fn lendable(&mut self) -> Type {
        let all = [
            ints_(),
            ints_(),
            table(),
            option_of(ints_()),
            option_of(Int),
            point(),
            Str,
            names(),
            cells(),
            pair(),
            pair(),
            cases(),
            cases(),
        ];
        all[self.random.below(13)].clone()
    }

    /// The body of something that is lent to `x`. When a `try` is around it, `x` often changes first, and then something may fail.
    fn shaken(&mut self, x: u32, ty: &Type, body: Expr) -> Expr {
        let out = self.way_out(x, ty);
        let of = body.ty.clone();
        if !self.trying || self.random.one_in(4) {
            return match out {
                Some(out) => e(ExprKind::Block { items: vec![out, body], value: true }, of),
                None => body,
            };
        }
        let first = assign(x, vec![], None, self.expr(ty, 1));
        let then = if self.random.one_in(2) { check(self.expr(&Bool, 1), None) } else { unit() };
        let items = [first, then].into_iter().chain(out).chain([body]).collect();
        e(ExprKind::Block { items, value: true }, of)
    }

    /// A loop inside of what is lent that changes it and leaves the loops around both
    fn way_out(&mut self, x: u32, ty: &Type) -> Option<Expr> {
        if self.looping == 0 || self.random.one_in(2) {
            return None;
        }
        let change = assign(x, vec![], None, self.expr(ty, 1));
        let cond = self.expr(&Bool, 1);
        let out = 1 + self.random.below(self.looping) as u32;
        let leaves = when(cond, self.jump(out, 1));
        Some(each(Pat::Any, range(int(0), int(2)), vec![change, leaves]))
    }

    /// Out of this many loops and the one around them. `break value` puts the value into a variable outside first, and it can be a name
    /// that is lent.
    fn jump(&mut self, out: u32, depth: usize) -> Expr {
        let leaves = leave(if self.random.one_in(2) { ExprKind::Break(out) } else { ExprKind::Continue(out) });
        let ty = [Int, Str, ints_(), option_of(ints_())][self.random.below(4)].clone();
        match self.var(&ty, true).filter(|_| self.random.one_in(2)) {
            Some(slot) => block(vec![assign(slot, vec![], None, self.expr(&ty, depth)), leaves]),
            None => leaves,
        }
    }

    /// A loop or a match whose names stand for parts of a variable, which nothing touches meanwhile.
    fn within(&mut self, ty: &Type, depth: usize) -> Option<Expr> {
        let ends = std::mem::take(&mut self.ends);
        let (root, path) = self.step(ty, depth)?;
        let outer = self.vars.clone();
        self.vars.retain(|(slot, ..)| *slot != root);
        // The steps are found before.
        let mut first = vec![];
        let mut path: Vec<Step> = path;
        for step in &mut path {
            if let Step::Index(at) = step {
                if !matches!(at.kind, ExprKind::Const(_)) {
                    let slot = self.new_var(at.ty.clone(), false);
                    let read = v(slot, at.ty.clone());
                    first.push(set(slot, std::mem::replace(at, read)));
                }
            }
        }
        let path_of = path.clone();
        let read = path.iter().fold(v(root, self.vars_type(&outer, root)), |of, step| match (step, of.ty.clone()) {
            (Step::Index(at), Type::List(t) | Type::Map(_, t)) => index(of, at.clone(), *t),
            (Step::Field(i), ty) => field(of, *i, field_type(&ty, *i)),
            _ => panic!(),
        });
        let part = |slot: u32, ty: Type, more: Option<Step>| {
            let path = path.iter().cloned().chain(more).collect();
            Lent { slot, ty, place: place(root, path) }
        };
        let within = |parts: Vec<Lent>, body: Expr| {
            let ty = body.ty.clone();
            e(ExprKind::Within { parts, body: Box::new(body) }, ty)
        };
        let done = match ty {
            Type::List(t) => {
                let i = self.new_var(Int, false);
                let x = self.new_var((**t).clone(), true);
                let body = self.body(depth);
                let body = within(vec![part(x, (**t).clone(), Some(Step::Index(v(i, Int))))], self.shaken(x, t, body));
                each(Pat::Bind(i), range(int(0), lib("list.len", vec![read], Int)), vec![body])
            }
            Type::Map(k, t) => {
                let (i, x) = (self.new_var((**k).clone(), false), self.new_var((**t).clone(), true));
                let body = self.body(depth);
                let body = within(vec![part(x, (**t).clone(), Some(Step::Index(v(i, (**k).clone()))))], self.shaken(x, t, body));
                each(Pat::Bind(i), lib("map.keys", vec![read], list_of((**k).clone())), vec![body])
            }
            Type::Option(t) => {
                let result = self.ty();
                let known = self.vars.len();
                let x = self.new_var((**t).clone(), true);
                let guard = self.random.one_in(3).then(|| self.expr(&Bool, depth));
                let body = self.block(&result, depth);
                let body = within(vec![part(x, (**t).clone(), Some(Step::Case(0)))], self.shaken(x, t, body));
                self.vars.truncate(known);
                let other = if ends { leave(ExprKind::Break(0)) } else { self.block(&result, depth) };
                let value = matching(read, vec![(Pat::Variant(1, vec![Pat::Bind(x)]), guard, body), (Pat::Any, None, other)]);
                self.keep(&outer, &path, root, result, value)
            }
            Type::Tuple(_) => {
                let (x, y) = (self.new_var(Int, true), self.new_var(ints_(), true));
                let result = self.ty();
                let mut parts = vec![part(x, Int, Some(Step::Field(0))), part(y, ints_(), Some(Step::Field(1)))];
                parts.truncate(1 + self.random.below(2));
                first.push(set(y, ints(int(0), int(2))));
                let body = self.block(&result, depth);
                let value = within(parts, self.shaken(x, &Int, body));
                self.keep(&outer, &path, root, result, value)
            }
            Type::Enum(_) => {
                let result = self.ty();
                let known = self.vars.len();
                let (x, y) = (self.new_var(Int, true), self.new_var(ints_(), true));
                let guard = self.random.one_in(3).then(|| self.expr(&Bool, depth));
                let body = self.block(&result, depth);
                let parts = vec![part(x, Int, Some(Step::Case(0))), part(y, ints_(), Some(Step::Case(1)))];
                let two = within(parts, self.shaken(y, &ints_(), body));
                self.vars.truncate(known);
                // A part of a part
                let z = self.new_var(ints_(), true);
                let body = self.block(&result, depth);
                let path = path.iter().cloned().chain([Step::Case(0), Step::Field(1)]).collect();
                let inside = within(vec![Lent { slot: z, ty: ints_(), place: place(root, path) }], self.shaken(z, &ints_(), body));
                self.vars.truncate(known);
                let other = if ends { leave(ExprKind::Break(0)) } else { self.block(&result, depth) };
                let arms = vec![
                    (Pat::Variant(2, vec![Pat::Bind(x), Pat::Bind(y)]), guard, two),
                    (Pat::Variant(3, vec![Pat::Tuple(vec![Pat::Any, Pat::Bind(z)])]), None, inside),
                    (Pat::Any, None, other),
                ];
                let value = matching(read, arms);
                self.keep(&outer, &path_of, root, result, value)
            }
            Type::Record(_) => {
                let (x, y) = (self.new_var(Int, true), self.new_var(Int, true));
                let result = self.ty();
                let mut parts = vec![part(x, Int, Some(Step::Field(1))), part(y, Int, Some(Step::Field(0)))];
                parts.truncate(1 + self.random.below(2));
                let start = set(y, int(3));
                let body = self.block(&result, depth);
                let value = within(parts, self.shaken(x, &Int, body));
                first.push(start);
                self.keep(&outer, &path, root, result, value)
            }
            _ => {
                let x = self.new_var(ty.clone(), true);
                let result = self.ty();
                let check = bind(Pat::Any, read);
                first.push(check);
                let body = self.block(&result, depth);
                let value = within(vec![part(x, ty.clone(), None)], self.shaken(x, ty, body));
                self.keep(&outer, &path, root, result, value)
            }
        };
        self.vars = outer;
        first.push(done);
        first.push(unit());
        Some(block(first))
    }

    fn vars_type(&self, vars: &[(u32, Type, bool)], slot: u32) -> Type {
        vars.iter().find(|(s, ..)| *s == slot).map(|(_, t, _)| t.clone()).unwrap()
    }

    /// The value goes to a new variable, or to the one that was lent.
    fn keep(&mut self, vars: &[(u32, Type, bool)], path: &[Step], root: u32, ty: Type, value: Expr) -> Expr {
        if path.is_empty() && self.vars_type(vars, root) == ty {
            return assign(root, vec![], None, value);
        }
        set(self.new_var(ty, false), value)
    }

    /// `list.NAME(f)` for a function that gets an Int. Mostly a lambda that is written there, and sometimes a name.
    fn over(&mut self, name: &str, gives: &Type, ty: Type, depth: usize) -> Expr {
        if name == "list.par_map" && self.random.one_in(4) {
            // Enough work for several threads, and mostly one item in the middle that fails
            let (bad, turns) = (int(self.random.below(90) as i64), bin(Mul, i(0), int(3)));
            let work = each(Pat::Any, range(int(0), turns), vec![]);
            let f = lambda(1, vec![], 1, block(vec![work, bin(Div, int(1), bin(Sub, i(0), bad))]));
            return lib(name, vec![ints(int(0), int(70)), f], ty);
        }
        let quiet = self.quiet;
        self.quiet |= name == "list.par_map";
        let list = if self.random.one_in(3) { self.some_ints() } else { self.expr(&ints_(), depth) };
        let named = (0..self.funcs.len()).find(|f| self.funcs[*f].types == [Int] && self.funcs[*f].result == *gives);
        let out = match (self.random.below(4), named) {
            (0, Some(f)) => {
                let kind = Type::Fn(vec![Int], Box::new(gives.clone()));
                lib(name, vec![list, e(ExprKind::FuncRef(f as u32), kind)], ty)
            }
            (1, _) => {
                let f = self.lambda(vec![Int], gives, depth);
                let kind = f.ty.clone();
                let slot = self.new_var(Unit, false);
                self.vars.pop();
                block(vec![set(slot, f), lib(name, vec![list, v(slot, kind)], ty)])
            }
            _ => {
                let f = self.lambda(vec![Int], gives, depth);
                lib(name, vec![list, f], ty)
            }
        };
        self.quiet = quiet;
        out
    }

    /// Lists that are long enough to weigh something
    fn some_ints(&mut self) -> Expr {
        let n = [0, 3, 31, 32, 70][self.random.below(5)];
        match self.random.below(4) {
            0 => e(ExprKind::Const(Value::list((0..n).map(Value::Int).collect())), ints_()),
            1 => list((0..n.max(1)).map(int).collect()),
            _ => ints(int(0), int(n)),
        }
    }

    fn some_text(&mut self) -> Expr {
        let n = [1023, 1024, 2047, 3000][self.random.below(4)];
        if self.random.one_in(2) {
            text(&"x".repeat(n))
        } else {
            lib("str.repeat", vec![text("xy"), int(n as i64 / 2)], Str)
        }
    }

    fn part(&mut self, ty: &Type, depth: usize) -> Expr {
        let from = int(self.random.below(3) as i64);
        let (whole, to) = if self.random.one_in(2) {
            (self.expr(ty, depth), self.expr(&Int, depth))
        } else if *ty == Str {
            (self.some_text(), int([1000, 1026, 2100][self.random.below(3)]))
        } else {
            (self.some_ints(), int([30, 34, 66][self.random.below(3)]))
        };
        e(ExprKind::Slice(Box::new(whole), Box::new(range(from, to))), ty.clone())
    }

    fn lambda(&mut self, params: Vec<Type>, result: &Type, depth: usize) -> Expr {
        // It captures some variables, which cannot change inside.
        let outer = std::mem::take(&mut self.vars);
        let captured: Vec<_> = outer.iter().filter(|_| self.random.one_in(2)).cloned().collect();
        let slots = std::mem::replace(&mut self.slots, 0);
        let looping = std::mem::replace(&mut self.looping, 0);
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
                // Those with one parameter are quiet.
                let good = |f: &Func| f.result == *ty && f.changes.is_empty() && (f.types.len() == 1 || !self.quiet);
                let fit: Vec<usize> = (0..self.funcs.len()).filter(|i| good(&self.funcs[*i])).collect();
                if !fit.is_empty() {
                    let f = fit[self.random.below(fit.len())];
                    let args = self.funcs[f].types.clone().iter().map(|t| self.expr(t, depth)).collect();
                    return call(f as u32, args, ty.clone());
                }
            }
            4 if self.random.one_in(2) => {
                let known = self.vars.len();
                let value = self.expr(&cases(), depth);
                let (n, list) = (self.new_var(Int, false), self.new_var(ints_(), false));
                let both = || vec![Pat::Bind(n), Pat::Bind(list)];
                let guard = self.random.one_in(2).then(|| self.expr(&Bool, depth));
                let one = if self.random.one_in(2) {
                    Pat::Or(vec![Pat::Variant(2, both()), Pat::Variant(3, vec![Pat::Tuple(both())])])
                } else {
                    Pat::Variant(2, both())
                };
                let first = (one, guard, self.expr(ty, depth));
                self.vars.truncate(known + 1);
                let second = (Pat::Variant(1, vec![Pat::Bind(n)]), None, self.expr(ty, depth));
                self.vars.truncate(known);
                let third = (
                    Pat::Or(vec![Pat::Variant(0, vec![]), Pat::Variant(1, vec![Pat::Literal(Value::Int(1))])]),
                    None,
                    self.expr(ty, depth),
                );
                let mut arms = vec![first, second, (Pat::Any, None, self.expr(ty, depth))];
                arms.insert(self.random.below(3), third);
                return matching(value, arms);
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
                let good = lib("result.is_ok", vec![v(seen, result_of(ty.clone()))], Bool);
                let shows = if self.quiet { check(good, None) } else { lib("print", vec![good], Unit) };
                return block(vec![made, set(seen, value), shows, matching(int(1), arms)]);
            }
            6 => {
                let named = self.funcs.iter().position(|f| f.types == [ty.clone(), Int] && f.result == *ty && f.changes.is_empty());
                let f = match named {
                    Some(f) if !self.quiet && self.random.one_in(2) => {
                        e(ExprKind::FuncRef(f as u32), Type::Fn(vec![ty.clone(), Int], Box::new(ty.clone())))
                    }
                    _ => self.lambda(vec![ty.clone(), Int], ty, depth),
                };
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
            Int => match self.random.below(11) {
                0..=3 => {
                    let op = [Add, Add, Sub, Mul, Div, Rem][self.random.below(6)];
                    bin(op, self.expr(&Int, depth), self.expr(&Int, depth))
                }
                4 => index(self.expr(&ints_(), depth), self.expr(&Int, depth), Int),
                5 => lib("list.len", vec![self.expr(&ints_(), depth)], Int),
                6 => match self.random.below(4) {
                    0 => field(self.expr(&pair(), depth), 0, Int),
                    1 => index(self.expr(&cells(), depth), self.expr(&spot(), depth), Int),
                    _ => field(self.expr(&point(), depth), self.random.below(2) as u32, Int),
                },
                7 => neg(self.expr(&Int, depth)),
                8 => self.over("list.count", &Bool, Int, depth),
                9 => lib("str.len", vec![self.expr(&Str, depth)], Int),
                _ => {
                    let leaves = !self.contract && matches!(self.result, Type::Option(_)) && self.random.one_in(2);
                    e(ExprKind::Propagate { value: Box::new(self.expr(&option_of(Int), depth)), leaves }, Int)
                }
            },
            Bool => match self.random.below(9) {
                0 => bin([And, Or][self.random.below(2)], self.expr(&Bool, depth), self.expr(&Bool, depth)),
                1 => not(self.expr(&Bool, depth)),
                2 => {
                    let name = ["list.any", "list.all"][self.random.below(2)];
                    self.over(name, &Bool, Bool, depth)
                }
                3 => lib("list.contains", vec![self.expr(&ints_(), depth), self.expr(&Int, depth)], Bool),
                4 => {
                    // Often two that are long and equal
                    let long = if self.random.one_in(2) { self.some_text() } else { self.some_ints() };
                    let other = if self.random.one_in(2) { long.clone() } else { self.expr(&long.ty.clone(), depth) };
                    let sides = if self.random.one_in(2) { (long, other) } else { (other, long) };
                    bin([Eq, Ne, Lt, Ge][self.random.below(4)], sides.0, sides.1)
                }
                5 => {
                    let ty = self.ty();
                    bin([Eq, Ne][self.random.below(2)], self.expr(&ty, depth), self.expr(&ty, depth))
                }
                _ => {
                    let ty = [Int, Int, Str, ints_()][self.random.below(4)].clone();
                    bin([Lt, Le, Gt, Ge, Eq, Ne][self.random.below(6)], self.expr(&ty, depth), self.expr(&ty, depth))
                }
            },
            Str => match self.random.below(9) {
                0 => {
                    let ty = self.ty();
                    interp(vec![
                        Part::Value(self.expr(&Str, depth), None),
                        Part::Text("-".into()),
                        Part::Value(self.expr(&ty, depth), None),
                    ])
                }
                1 => self.some_text(),
                2 => self.part(&Str, depth),
                3 => lib("str.upper", vec![self.expr(&Str, depth)], Str),
                4 => {
                    let ty = [Str, ints_(), option_of(ints_()), point(), pair(), cases(), names()][self.random.below(7)].clone();
                    let data = e(ExprKind::ToJson(Box::new(self.expr(&ty, depth))), Json);
                    lib("to_json", vec![data], Str)
                }
                _ => bin(Add, self.expr(&Str, depth), self.expr(&Str, depth)),
            },
            Bytes if self.random.one_in(2) => lib("str.bytes", vec![self.expr(&Str, depth)], Bytes),
            Bytes => {
                let list = self.expr(&many_bytes(), depth);
                let at = self.expr(&Int, depth);
                index(list, at, Bytes)
            }
            Type::List(of) if **of == Bytes => {
                e(ExprKind::List((0..self.random.below(4)).map(|_| self.expr(&Bytes, depth)).collect()), many_bytes())
            }
            Type::List(_) => match self.random.below(16) {
                0 | 1 => bin(Add, self.expr(&ints_(), depth), self.expr(&ints_(), depth)),
                2 => self.over("list.map", &Int, ints_(), depth),
                3 => self.over("list.filter", &Bool, ints_(), depth),
                5 => self.over("list.filter_map", &option_of(Int), ints_(), depth),
                6 => self.over("list.flat_map", &ints_(), ints_(), depth),
                7 => {
                    let key = [Int, Bool, Str][self.random.below(3)].clone();
                    self.over("list.sort_by", &key, ints_(), depth)
                }
                8 => {
                    let both = Type::Tuple(vec![ints_(), ints_()]);
                    field(self.over("list.partition", &Bool, both, depth), self.random.below(2) as u32, ints_())
                }
                9 => self.over("list.par_map", &Int, ints_(), depth),
                10 => self.some_ints(),
                11 => self.part(&ints_(), depth),
                12 => lib("list.sort", vec![self.expr(&ints_(), depth)], ints_()),
                14 => field(self.expr(&pair(), depth), 1, ints_()),
                15 => index(self.expr(&names(), depth), self.expr(&Str, depth), ints_()),
                13 => lib("map.keys", vec![self.expr(&table(), depth)], ints_()),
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
            Type::Map(k, v) if **v == ints_() && self.random.one_in(4) => self.over("list.group_by", k, ty.clone(), depth),
            Type::Map(k, v) => {
                let pairs = (0..self.random.below(3)).map(|_| (self.expr(k, depth), self.expr(v, depth))).collect();
                map((**k).clone(), (**v).clone(), pairs)
            }
            Type::Tuple(types) => tuple(types.iter().map(|t| self.expr(t, depth)).collect()),
            Type::Enum(of) => {
                let n = self.random.below(4);
                case(n as u32, of.variants[n].1.iter().map(|t| self.expr(t, depth)).collect())
            }
            Type::Option(inner) if **inner == Int && self.random.one_in(4) => {
                let (name, gives) = [("list.find", Bool), ("list.position", Bool), ("list.min_by", Int), ("list.max_by", Str)]
                    [self.random.below(4)]
                .clone();
                self.over(name, &gives, ty.clone(), depth)
            }
            Type::Option(inner) => match self.random.below(4) {
                0 => {
                    let f = self.lambda(vec![Int], ty, depth);
                    lib("option.and_then", vec![self.expr(&option_of(Int), depth), f], ty.clone())
                }
                1 => {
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
            Bytes => lib("str.bytes", vec![self.literal(&Str)], Bytes),
            Type::List(of) if **of == Bytes => e(ExprKind::List((0..n.max(0)).map(|_| self.literal(&Bytes)).collect()), ty.clone()),
            Type::List(_) => e(ExprKind::List((0..n.max(0)).map(int).collect()), ty.clone()),
            Type::Map(k, v) => map((**k).clone(), (**v).clone(), vec![(self.literal(k), self.literal(v))]),
            Type::Tuple(types) => tuple(types.iter().map(|t| self.literal(t)).collect()),
            Type::Enum(of) => {
                let n = self.random.below(4);
                case(n as u32, of.variants[n].1.iter().map(|t| self.literal(t)).collect())
            }
            Type::Option(_) if n < 1 => e(ExprKind::Variant(0, vec![]), ty.clone()),
            Type::Option(inner) => some(self.literal(inner)),
            Type::Unit => unit(),
            _ => e(ExprKind::Record(vec![int(n), int(1)]), point()),
        }
    }

    fn func(&mut self, types: Vec<Type>, ty: Type) -> Func {
        self.func_with(types, &[], ty)
    }

    fn func_with(&mut self, types: Vec<Type>, changes: &[u32], ty: Type) -> Func {
        self.vars.clear();
        self.slots = 0;
        self.result = ty.clone();
        for (i, ty) in (0..).zip(&types) {
            self.new_var(ty.clone(), changes.contains(&i));
        }
        self.contract = true;
        let requires = if self.random.one_in(4) { vec![self.expr(&Bool, 1)] } else { vec![] };
        self.contract = false;
        let body = self.block(&ty, if types.len() == 1 { 2 } else { 3 });
        self.contract = true;
        let mut f = func("f", types.len() as u32, 0, body);
        f.types = types;
        f.changes = changes.to_vec();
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
    let mut maker = Maker {
        random,
        funcs: vec![],
        vars: vec![],
        slots: 0,
        looping: 0,
        contract: false,
        quiet: true,
        trying: false,
        ends: false,
        result: Int,
    };
    for ty in [Int, Bool, ints_()] {
        let f = maker.func(vec![Int], ty);
        maker.funcs.push(f);
    }
    maker.quiet = false;
    for _ in 0..3 {
        let ty = maker.ty();
        let f = maker.func(vec![ints_(), Int], ty);
        maker.funcs.push(f);
    }
    for (types, changes) in [
        (vec![Int, ints_()], vec![1]),
        (vec![Str, Int], vec![0]),
        (vec![ints_(), Bytes, Int], vec![0, 2]),
        (vec![pair(), cases(), Str], vec![0, 1]),
    ] {
        let ty = maker.ty();
        let f = maker.func_with(types, &changes, ty);
        maker.funcs.push(f);
    }
    let ty = maker.ty();
    let main = maker.func(vec![ints_(), Int], ty);
    let mut main = Func { params: 0, types: vec![], requires: vec![], ensures: vec![], ..main };
    // The arguments of the others are variables here.
    let start = vec![set(0, e(ExprKind::List(vec![int(1), int(2), int(3)]), ints_())), set(1, int(2)), main.body];
    main.body = block(start);
    let mix = Extern {
        lib: "a".into(),
        name: "mix".into(),
        params: vec![CType::I32, CType::In, CType::Out],
        result: Some(CType::I64),
        span: Default::default(),
    };
    Program { needs: vec![], externs: vec![Arc::new(mix)], funcs: maker.funcs, main, tests: vec![] }
}

/// A program as text, for the message when something differs.
fn text_of(program: &Program) -> String {
    let func = |(i, f): (usize, &Func)| {
        let all = |word: &str, list: &[Expr]| list.iter().map(|e| format!(" {word} {}", src(e))).collect::<String>();
        format!(
            "fn f{i} changes {:?}{}{} [result v{}] {}\n",
            f.changes,
            all("requires", &f.requires),
            all("ensures", &f.ensures),
            f.result_slot,
            src(&f.body)
        )
    };
    program.funcs.iter().chain([&program.main]).enumerate().map(func).collect()
}

fn src(e: &Expr) -> String {
    let all = |items: &[Expr]| items.iter().map(src).collect::<Vec<_>>().join(", ");
    let place = |p: &Place| {
        let steps = p.path.iter().map(|s| match s {
            Step::Field(i) => format!(".{i}"),
            Step::Case(i) => format!(".case {i}"),
            Step::Index(e) => format!("[{}]", src(e)),
        });
        format!("v{}{}", p.slot, steps.collect::<String>())
    };
    match &e.kind {
        ExprKind::Const(v) => format!("{v:?}").chars().take(60).collect(),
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
        ExprKind::Within { parts, body } => {
            let parts = parts.iter().map(|one| format!("v{} = &{}", one.slot, place(&one.place))).collect::<Vec<_>>().join(", ");
            format!("within {parts} {}", src(body))
        }
        ExprKind::Extern(_, args) | ExprKind::Lend(_, args) => {
            let args = args.iter().map(|a| match a {
                Arg::Value(e) => src(e),
                Arg::Place(p) => format!("&{}", place(p)),
            });
            let name = if let ExprKind::Lend(f, _) = &e.kind { format!("f{f}") } else { "mix".into() };
            format!("{name}({})", args.collect::<Vec<_>>().join(", "))
        }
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
        ExprKind::While(cond, body) => format!("while {} {}", src(cond), src(body)),
        ExprKind::Slice(a, range) => format!("{}[{}]", src(a), src(range)),
        ExprKind::Range { from, to, .. } => format!("{}..{}", src(from), src(to)),
        ExprKind::RangeToList(a) => format!("list({})", src(a)),
        ExprKind::ToJson(a) => format!("json({})", src(a)),
        ExprKind::FuncRef(f) => format!("f{f}"),
        ExprKind::Return(Some(v)) => format!("return {}", src(v)),
        ExprKind::Try(body) => format!("try {}", src(body)),
        ExprKind::Variant(n, args) => format!("{} {n}({})", if let Type::Enum(_) = e.ty { "G" } else { "Option" }, all(args)),
        ExprKind::Tuple(items) => format!("({})", all(items)),
        ExprKind::Record(items) => format!("P({})", all(items)),
        ExprKind::Map(pairs) => pairs.iter().map(|(k, v)| format!("{{{}: {}}}", src(k), src(v))).collect(),
        ExprKind::Interp(parts) => {
            let parts = parts.iter().map(|p| if let Part::Value(e, _) = p { format!("{{{}}}", src(e)) } else { "-".into() });
            format!("f\"{}\"", parts.collect::<String>())
        }
        other => format!("{other:?}").chars().take(60).collect(),
    }
}

type End = Result<Value, (&'static str, Option<Span>)>;
type Did = (Vec<String>, Vec<String>);

fn simple(program: &Program, limits: &Limits) -> Option<(End, u64, Did)> {
    let host = Memory::default();
    let mut simple = Simple { program, host: &host, work: 100_000, steps: 0, calls: 0, limits: (limits.steps, limits.depth) };
    let end = match simple.call(&program.main, vec![]) {
        Ok(value) => Ok(value),
        Err(Stop::Error(error)) => Err((error.code, error.span)),
        Err(Stop::Limit(span)) => Err(("R009", Some(span))),
        Err(Stop::Enough) => return None,
        Err(_) => panic!("left the program\n{}", text_of(program)),
    };
    let steps = simple.steps;
    Some((end, steps, did(host)))
}

fn did(host: Memory) -> Did {
    (host.printed.into_inner().unwrap(), host.writes.into_inner().unwrap())
}

fn short(text: &str) -> String {
    text.chars().take(1000).collect()
}

/// The value or the error of both, what they did, and their steps. True when it has a value.
fn same(seed: u64) -> Option<bool> {
    let program = make(seed);
    let depth = match seed % 4 {
        0 => 1 + seed as usize / 4 % 5,
        _ => 1000,
    };
    let free = Limits { depth, ..Limits::default() };
    let both = |limits: &Limits| {
        let (want, steps, wrote) = simple(&program, limits)?;
        let host = Memory::default();
        let (result, counted) = run_counted(&program, &host, limits);
        let got = result.clone().map_err(|error| (error.code, error.span));
        let told = || format!("seed {seed} {limits:?} {}\n{}", short(&format!("{result:?}")), text_of(&program));
        let (got, want) = (format!("{got:?}"), format!("{want:?}"));
        assert!(got == want, "{}\n{}\ninstead of\n{}", told(), short(&got), short(&want));
        assert_eq!(did(host), wrote, "{}", told());
        assert_eq!(counted, steps.min(limits.steps), "steps, {}", told());
        Some((result, steps))
    };
    let (result, steps) = both(&free)?;
    // The same with just enough steps, and with fewer it ends at the same place.
    let (again, _) = both(&Limits { steps, ..free })?;
    assert_eq!(format!("{again:?}"), format!("{result:?}"), "seed {seed}");
    for fewer in [1, 1 + seed % steps.max(1)] {
        if let Some(most) = steps.checked_sub(fewer) {
            let (stopped, _) = both(&Limits { steps: most, ..free })?;
            assert_eq!(stopped.unwrap_err().msg, format!("more than {most} steps"), "seed {seed}\n{}", text_of(&program));
        }
    }
    Some(result.is_ok())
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
    assert!(good > count / 4 && failed > count / 50 && long < count / 4, "the programs are not varied enough");
}
