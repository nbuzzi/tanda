//! Programs made by hand, so that the machine can be tested without the parser and the checker.
#![allow(dead_code, unused_imports)]
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Arg, Arm, Expr, ExprKind, Func, Lambda, Part, Pat, Place, Program, Step};
use tanda_core::types::{EnumType, Shape};
use tanda_core::{builtins, Change, Error, Extern, Host, Need, Span, Type, Value};

pub use tanda_core::ast::BinOp::*;
pub use tanda_core::Type::{Bool, Bytes, Float, Int, Json, Never, Str, Unit};

/// Every expression gets a span of its own, so that a test can ask where an error comes from.
pub fn e(kind: ExprKind, ty: Type) -> Expr {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let at = NEXT.fetch_add(1, Ordering::Relaxed);
    Expr { kind, ty, span: Span { start: at, end: at + 1 } }
}
pub fn list_of(ty: Type) -> Type {
    Type::List(Box::new(ty))
}
pub fn map_of(k: Type, v: Type) -> Type {
    Type::Map(Box::new(k), Box::new(v))
}
pub fn option_of(ty: Type) -> Type {
    Type::Option(Box::new(ty))
}
pub fn result_of(ty: Type) -> Type {
    Type::Result(Box::new(ty), Box::new(Str))
}
pub fn int(x: i64) -> Expr {
    e(ExprKind::Const(Value::Int(x)), Int)
}
pub fn float(x: f64) -> Expr {
    e(ExprKind::Const(Value::Float(x)), Float)
}
pub fn boolean(x: bool) -> Expr {
    e(ExprKind::Const(Value::Bool(x)), Bool)
}
pub fn text(x: &str) -> Expr {
    e(ExprKind::Const(Value::str(x)), Str)
}
pub fn unit() -> Expr {
    e(ExprKind::Const(Value::Unit), Unit)
}
pub fn v(slot: u32, ty: Type) -> Expr {
    e(ExprKind::Local(slot), ty)
}
pub fn i(slot: u32) -> Expr {
    v(slot, Int)
}
pub fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    let ty = match op {
        Add | Sub | Mul | Div | Rem => a.ty.clone(),
        _ => Bool,
    };
    e(ExprKind::Binary(op, Box::new(a), Box::new(b)), ty)
}
pub fn not(a: Expr) -> Expr {
    e(ExprKind::Unary(UnOp::Not, Box::new(a)), Bool)
}
pub fn neg(a: Expr) -> Expr {
    let ty = a.ty.clone();
    e(ExprKind::Unary(UnOp::Neg, Box::new(a)), ty)
}
/// A block with a value
pub fn block(items: Vec<Expr>) -> Expr {
    let ty = items.last().map_or(Unit, |x| x.ty.clone());
    e(ExprKind::Block { items, value: true }, ty)
}
/// A block without one
pub fn run(items: Vec<Expr>) -> Expr {
    e(ExprKind::Block { items, value: false }, Unit)
}
pub fn bind(pat: Pat, value: Expr) -> Expr {
    e(ExprKind::Let { pat, value: Box::new(value) }, Unit)
}
pub fn set(slot: u32, value: Expr) -> Expr {
    bind(Pat::Bind(slot), value)
}
pub fn place(slot: u32, path: Vec<Step>) -> Place {
    Place { slot, path, span: Span::new(900_000, 900_001) }
}
pub fn assign(slot: u32, path: Vec<Step>, op: Option<BinOp>, value: Expr) -> Expr {
    e(ExprKind::Assign { place: place(slot, path), op, value: Box::new(value) }, Unit)
}
pub fn add_to(slot: u32, value: Expr) -> Expr {
    assign(slot, vec![], Some(Add), value)
}
pub fn iff(cond: Expr, yes: Expr, no: Expr) -> Expr {
    let ty = if yes.ty == Never { no.ty.clone() } else { yes.ty.clone() };
    e(ExprKind::If(Box::new(cond), Box::new(yes), Some(Box::new(no))), ty)
}
pub fn when(cond: Expr, yes: Expr) -> Expr {
    e(ExprKind::If(Box::new(cond), Box::new(yes), None), Unit)
}
pub fn whilst(cond: Expr, body: Vec<Expr>) -> Expr {
    e(ExprKind::While(Box::new(cond), Box::new(run(body))), Unit)
}
pub fn each(pat: Pat, iter: Expr, body: Vec<Expr>) -> Expr {
    e(ExprKind::For { pat, iter: Box::new(iter), body: Box::new(run(body)) }, Unit)
}
pub fn range(from: Expr, to: Expr) -> Expr {
    e(ExprKind::Range { from: Box::new(from), to: Box::new(to), inclusive: false }, Type::Range)
}
pub fn ints(from: Expr, to: Expr) -> Expr {
    e(ExprKind::RangeToList(Box::new(range(from, to))), list_of(Int))
}
pub fn list(items: Vec<Expr>) -> Expr {
    let ty = list_of(items[0].ty.clone());
    e(ExprKind::List(items), ty)
}
pub fn empty(ty: Type) -> Expr {
    e(ExprKind::List(vec![]), list_of(ty))
}
pub fn map(k: Type, v: Type, pairs: Vec<(Expr, Expr)>) -> Expr {
    e(ExprKind::Map(pairs), map_of(k, v))
}
pub fn tuple(items: Vec<Expr>) -> Expr {
    let ty = Type::Tuple(items.iter().map(|x| x.ty.clone()).collect());
    e(ExprKind::Tuple(items), ty)
}
pub fn point() -> Type {
    Type::Record(Arc::new(Shape { name: Some("P".into()), fields: vec![("x".into(), Int), ("y".into(), Int)] }))
}
pub fn shape() -> Type {
    let variants = vec![("Dot".into(), vec![]), ("Circle".into(), vec![Int]), ("Box".into(), vec![Int, Int])];
    Type::Enum(Arc::new(EnumType { name: "Shape".into(), variants }))
}
pub fn field(a: Expr, at: u32, ty: Type) -> Expr {
    e(ExprKind::Field(Box::new(a), at), ty)
}
pub fn index(a: Expr, at: Expr, ty: Type) -> Expr {
    e(ExprKind::Index(Box::new(a), Box::new(at)), ty)
}
pub fn some(a: Expr) -> Expr {
    let ty = option_of(a.ty.clone());
    e(ExprKind::Variant(1, vec![a]), ty)
}
pub fn none(ty: Type) -> Expr {
    e(ExprKind::Variant(0, vec![]), option_of(ty))
}
pub fn call(func: u32, args: Vec<Expr>, ty: Type) -> Expr {
    e(ExprKind::Call(func, args), ty)
}
pub fn lambda(params: u32, captures: Vec<u32>, slots: u32, body: Expr) -> Expr {
    let ty = Type::Fn(vec![Unit; params as usize], Box::new(body.ty.clone()));
    e(ExprKind::Lambda(Arc::new(Lambda { params, captures, slots, body })), ty)
}
pub fn lib(name: &str, args: Vec<Expr>, ty: Type) -> Expr {
    let id = builtins::find(name).expect("a builtin").0;
    e(ExprKind::Builtin { id, types: vec![], change: None, args }, ty)
}
pub fn change(name: &str, slot: u32, path: Vec<Step>, args: Vec<Expr>, ty: Type) -> Expr {
    let id = builtins::find(name).expect("a builtin").0;
    e(ExprKind::Builtin { id, types: vec![], change: Some(place(slot, path)), args }, ty)
}
pub fn attempt(body: Expr) -> Expr {
    let ty = result_of(body.ty.clone());
    e(ExprKind::Try(Box::new(body)), ty)
}
pub fn fail(why: &str) -> Expr {
    lib("fail", vec![text(why)], Never)
}
pub fn give(value: Expr) -> Expr {
    e(ExprKind::Return(Some(Box::new(value))), Never)
}
pub fn leave(kind: ExprKind) -> Expr {
    e(kind, Never)
}
pub fn matching(value: Expr, arms: Vec<(Pat, Option<Expr>, Expr)>) -> Expr {
    let ty = arms.iter().map(|a| a.2.ty.clone()).find(|t| *t != Never).unwrap_or(Never);
    let arms = arms.into_iter().map(|(pat, guard, body)| Arm { pat, guard, body }).collect();
    e(ExprKind::Match { value: Box::new(value), arms }, ty)
}
pub fn check(cond: Expr, msg: Option<Expr>) -> Expr {
    e(ExprKind::Assert { cond: Box::new(cond), msg: msg.map(Box::new), text: "the condition".into() }, Unit)
}
pub fn interp(parts: Vec<Part>) -> Expr {
    e(ExprKind::Interp(parts), Str)
}
pub fn func(name: &str, params: u32, slots: u32, body: Expr) -> Func {
    Func {
        name: name.into(),
        params,
        types: vec![Never; params as usize],
        slots,
        result: body.ty.clone(),
        requires: vec![],
        ensures: vec![],
        result_slot: 0,
        body,
        span: Span::default(),
    }
}
/// A program with these functions, whose statements give the value of the last one.
pub fn program(funcs: Vec<Func>, slots: u32, main: Vec<Expr>) -> Program {
    Program {
        types: Default::default(),
        needs: vec![],
        externs: vec![],
        funcs,
        main: func("the program", 0, slots, block(main)),
        tests: vec![],
    }
}

fn answer(body: Value) -> Value {
    let names = ["status", "body", "headers"].map(Arc::from).into();
    let fields = vec![Value::Int(200), body, Value::Map(Arc::default())];
    Value::Record(Arc::new(tanda_core::value::Record { name: Some("Resp".into()), names, fields }))
}

/// A host that keeps files in memory and what was printed.
#[derive(Default)]
pub struct Memory {
    pub printed: Mutex<Vec<String>>,
    pub writes: Mutex<Vec<String>>,
    pub now: AtomicUsize,
    pub most: AtomicUsize,
    pub rollbacks: AtomicUsize,
}

impl Host for Memory {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        match (name, args) {
            ("write", [Value::Str(path), _]) => self.writes.lock().unwrap().push(path.to_string()),
            ("clock", []) => return Ok(Value::Float(0.0)),
            // Gives back the body.
            ("request", [Value::Str(method), _, body, _]) if &**method != "NO" => return Ok(answer(body.clone())),
            ("post", [_, body, _]) => return Ok(answer(body.clone())),
            ("get", [_]) => return Ok(answer(Value::str("x".repeat(5000)))),
            // Slow, to see how many run at once.
            ("exists", _) => {
                let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
                self.most.fetch_max(now, Ordering::SeqCst);
                // It waits for a second call at the same time, which only comes from another thread.
                let start = std::time::Instant::now();
                while self.most.load(Ordering::SeqCst) < 2 && start.elapsed().as_secs() < 5 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                self.now.fetch_sub(1, Ordering::SeqCst);
                return Ok(Value::Bool(true));
            }
            _ => return Err(Error::new("R010", format!("{name} is not there"))),
        }
        Ok(Value::Unit)
    }
    /// `mix(n, a, b)` writes into `b`, and then fails when `n` is over 3. `seen` gives back a text that it gets.
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        let sum = |bytes: &[u8]| bytes.iter().map(|b| i64::from(*b)).sum::<i64>();
        match (&*function.name, args) {
            ("mix", [Value::Int(n), Value::Bytes(a), Value::Bytes(b)]) => {
                let more = (*n + sum(a)) as u8;
                Arc::make_mut(b).iter_mut().for_each(|x| *x = x.wrapping_add(more));
                if *n > 3 {
                    return Err(Error::new("R001", "the number is too large"));
                }
                Ok(Value::Int(sum(b)))
            }
            ("seen", [Value::Str(text)]) => {
                self.printed.lock().unwrap().push(format!("seen {}", text.len()));
                Ok(Value::some(Value::Str(text.clone())))
            }
            _ => Err(Error::new("R012", format!("{} is not there", function.name))),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        self.writes.lock().unwrap().len()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.rollbacks.fetch_add(1, Ordering::SeqCst);
        self.writes.lock().unwrap().truncate(savepoint);
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        self.printed.lock().unwrap().push(line.into());
    }
}

/// The same, and nobody may call it after something was cut short. `Vm::host` asserts that itself; this finds who goes past it.
#[derive(Default)]
pub struct Strict(pub Memory);

impl Strict {
    fn open(&self) -> &Memory {
        assert!(!tanda_core::work::over(), "the host is called after something was cut short");
        &self.0
    }
}

impl Host for Strict {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        self.open().call(name, args, types)
    }
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.open().foreign(function, args)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.0.declare(needs)
    }
    fn savepoint(&self) -> usize {
        self.open().savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.open().rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.open().commit()
    }
    fn print(&self, line: &str) {
        self.open().print(line)
    }
}
