//! The value of a constant, found while checking.
use crate::settle::{record, variant};
use std::cmp::Ordering;
use std::sync::Arc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::value::{Key, Map, Measure, MAX_LEVELS};
use tanda_core::{Diag, Span, Type, Value};

/// The most values in one constant, or bytes in a text that is joined. A constant that is made from two times another one, which is made in the
/// same way, would have no end, and nothing limits the time of the checker.
const MAX_SIZE: usize = 1_000_000;
const INSTEAD: &str = "use let, or a fn";

/// Refuses a constant that is too deep or too large for whoever goes through it.
pub fn fits(value: &Value, span: Span) -> Result<(), Option<Diag>> {
    let what = match Measure::default().of(value, MAX_LEVELS) {
        None => format!("{MAX_LEVELS} values inside of each other"),
        Some(size) if size.values > MAX_SIZE => format!("{MAX_SIZE} values"),
        _ => return Ok(()),
    };
    Err(Some(Diag::new("C023", span, format!("a constant with more than {what}: {INSTEAD}"))))
}

/// Literals, and operators, lists, maps, records and cases of enums built from them.
/// The error is None when a constant in it is wrong, which was reported already.
pub fn eval(e: &Expr) -> Result<Value, Option<Diag>> {
    let all = |items: &[Expr]| items.iter().map(eval).collect::<Result<Vec<_>, _>>();
    let no = || {
        Some(Diag::new("C023", e.span, "a const is a literal, or built from literals and other constants with operators: use let, or a fn"))
    };
    let big = || Some(Diag::new("C023", e.span, "this number does not fit in Int"));
    Ok(match &e.kind {
        ExprKind::Const(_) if e.ty == Type::Never => return Err(None),
        ExprKind::Const(v) => v.clone(),
        ExprKind::Unary(UnOp::Neg, a) => match eval(a)? {
            Value::Int(i) => Value::Int(i.checked_neg().ok_or_else(big)?),
            Value::Float(f) => Value::Float(-f),
            _ => return Err(no()),
        },
        ExprKind::Unary(UnOp::Not, a) => match eval(a)? {
            Value::Bool(b) => Value::Bool(!b),
            _ => return Err(no()),
        },
        ExprKind::Binary(op, a, b) => {
            let (a, b) = (eval(a)?, eval(b)?);
            if let (BinOp::Div | BinOp::Rem, Value::Int(0)) = (op, &b) {
                return Err(Some(Diag::new("C023", e.span, "division by zero")));
            }
            let (texts, items) = match (op, &a, &b) {
                (BinOp::Add, Value::Str(a), Value::Str(b)) => (a.len() + b.len(), 0),
                (BinOp::Add, Value::List(a), Value::List(b)) => (0, a.len() + b.len()),
                _ => (0, 0),
            };
            if texts > MAX_SIZE || items > MAX_SIZE {
                let what = if texts > 0 { "bytes" } else { "values" };
                return Err(Some(Diag::new("C023", e.span, format!("a constant with more than {MAX_SIZE} {what}: {INSTEAD}"))));
            }
            binary(*op, &a, &b).ok_or_else(big)?
        }
        ExprKind::IntToFloat(a) => match eval(a)? {
            Value::Int(i) => Value::Float(i as f64),
            _ => return Err(no()),
        },
        ExprKind::ToJson(a) => tanda_std::to_data(eval(a)?).map_err(|error| match error.code {
            "R009" => Some(Diag::new("C023", e.span, format!("{}: {INSTEAD}", error.msg))),
            _ => no(),
        })?,
        ExprKind::List(items) => Value::list(all(items)?),
        ExprKind::Tuple(items) => Value::Tuple(Arc::new(all(items)?)),
        ExprKind::Record(items) => record(all(items)?, &e.ty).ok_or_else(no)?,
        ExprKind::Variant(index, items) => variant(*index, all(items)?, &e.ty).ok_or_else(no)?,
        ExprKind::Map(items) => {
            let pairs = items.iter().map(|(k, v)| Ok((Key(eval(k)?), eval(v)?)));
            Value::Map(Arc::new(pairs.collect::<Result<Map, Option<Diag>>>()?))
        }
        ExprKind::Block { items, value: true } if items.len() == 1 => eval(&items[0])?,
        _ => return Err(no()),
    })
}

/// None when a whole number does not fit. The checker made sure of the types.
fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Value> {
    use BinOp::*;
    let order = || match (a, b) {
        // Comparing floats follows IEEE, and the order for sorting does not.
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(y),
        _ => Some(a.order(b)),
    };
    let is = |test: fn(Ordering) -> bool| Some(Value::Bool(order().is_some_and(test)));
    match (op, a, b) {
        (Eq, ..) => Some(Value::Bool(a == b)),
        (Ne, ..) => Some(Value::Bool(a != b)),
        (Lt, ..) => is(Ordering::is_lt),
        (Le, ..) => is(Ordering::is_le),
        (Gt, ..) => is(Ordering::is_gt),
        (Ge, ..) => is(Ordering::is_ge),
        (And, Value::Bool(a), Value::Bool(b)) => Some(Value::Bool(*a && *b)),
        (Or, Value::Bool(a), Value::Bool(b)) => Some(Value::Bool(*a || *b)),
        (_, Value::Int(a), Value::Int(b)) => {
            let n = match op {
                Add => a.checked_add(*b),
                Sub => a.checked_sub(*b),
                Mul => a.checked_mul(*b),
                Div => a.checked_div(*b),
                _ => a.checked_rem(*b),
            };
            n.map(Value::Int)
        }
        (_, Value::Float(a), Value::Float(b)) => Some(Value::Float(match op {
            Add => a + b,
            Sub => a - b,
            Mul => a * b,
            Div => a / b,
            _ => a % b,
        })),
        (Add, Value::Str(a), Value::Str(b)) => Some(Value::str(format!("{a}{b}"))),
        (Add, Value::List(a), Value::List(b)) => Some(Value::list(a.iter().chain(b.iter()).cloned().collect())),
        _ => None,
    }
}
