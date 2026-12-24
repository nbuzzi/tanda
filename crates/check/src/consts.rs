//! The value of a constant, found while checking.
use crate::settle::{record, variant};
use std::cmp::Ordering;
use std::sync::Arc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::value::{Key, Map};
use tanda_core::{Diag, Value};

/// Literals, and operators, lists, maps, records and cases of enums built from them.
/// `what` begins the message when it is anything else.
pub fn eval(e: &Expr, what: &str) -> Result<Value, Diag> {
    let eval = |e: &Expr| eval(e, what);
    let all = |items: &[Expr]| items.iter().map(eval).collect::<Result<Vec<_>, _>>();
    let no = || {
        Diag::new(
            "C023",
            e.span,
            format!("{what} is a literal, or built from literals and other constants with operators: use let, or a fn"),
        )
    };
    let big = || Diag::new("C023", e.span, "this number does not fit in Int");
    Ok(match &e.kind {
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
                return Err(Diag::new("C023", e.span, "division by zero"));
            }
            binary(*op, &a, &b).ok_or_else(big)?
        }
        ExprKind::IntToFloat(a) => match eval(a)? {
            Value::Int(i) => Value::Float(i as f64),
            _ => return Err(no()),
        },
        ExprKind::ToJson(a) => data(eval(a)?).ok_or_else(no)?,
        ExprKind::List(items) => Value::list(all(items)?),
        ExprKind::Tuple(items) => Value::Tuple(Arc::new(all(items)?)),
        ExprKind::Record(items) => record(all(items)?, &e.ty).ok_or_else(no)?,
        ExprKind::Variant(index, items) => variant(*index, all(items)?, &e.ty).ok_or_else(no)?,
        ExprKind::Map(items) => {
            let pairs = items.iter().map(|(k, v)| Ok((Key(eval(k)?), eval(v)?)));
            Value::Map(Arc::new(pairs.collect::<Result<Map, Diag>>()?))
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

/// A value as data of JSON. None for what a constant of type Json cannot hold.
fn data(v: Value) -> Option<Value> {
    Some(match v {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_) => v,
        Value::Float(f) if f.is_finite() => v,
        Value::Unit | Value::None => Value::Null,
        Value::Some(v) => data((*v).clone())?,
        Value::List(items) | Value::Tuple(items) => Value::list(items.iter().cloned().map(data).collect::<Option<_>>()?),
        Value::Record(r) => {
            let pairs = r.names.iter().zip(&r.fields).map(|(n, v)| Some((Key(Value::Str(n.clone())), data(v.clone())?)));
            Value::Map(Arc::new(pairs.collect::<Option<_>>()?))
        }
        Value::Map(map) => {
            let pairs = map.iter().map(|(k, v)| matches!(k.0, Value::Str(_)).then(|| Some((k.clone(), data(v.clone())?)))?);
            Value::Map(Arc::new(pairs.collect::<Option<_>>()?))
        }
        _ => return None,
    })
}
