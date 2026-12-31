//! Whole numbers, whose errors say what they were made of, and comparisons.
use crate::place::constant;
use crate::{Lower, Whole};
use tanda_core::ast::BinOp;
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::{Type, Value};
use tanda_ir::{Cmp, End, FloatCmp, FloatOp, IntOp, Kind, Mem, One, Op, OverOp, To, Val};

/// The most bytes of a text whose comparison costs nothing
const LIGHT: usize = 1023;

impl<'e> Lower<'e> {
    pub fn binary(&mut self, e: &'e Expr, op: BinOp, a: &'e Expr, b: &'e Expr) -> Option<Vec<Val>> {
        if compares(op) {
            let mark = self.held.len();
            let x = self.look(a, &[b], None)?;
            let y = self.look(b, &[], None)?;
            let short = |e: &Expr| matches!(&e.kind, ExprKind::Const(Value::Str(text)) if text.len() <= LIGHT);
            let light = a.ty == Type::Str && (short(a) || short(b));
            let id = self.id(&a.ty);
            let yes = self.compare(op, id, &x, &y, light);
            self.give_back(mark);
            return Some(vec![yes]);
        }
        if op == BinOp::Add && matches!(e.ty, Type::Str | Type::Bytes | Type::List(_)) {
            return self.joined(e);
        }
        // The interpreter turns `2 * n` around, and its errors show it.
        if let (Some(k), BinOp::Add | BinOp::Mul) = (constant(a).filter(|k| i32::try_from(*k).is_ok()), op) {
            let x = self.scalar(b, &[])?;
            let y = self.b.int(k);
            return Some(vec![self.arithmetic(op, x, y, Some(k))?]);
        }
        let x = self.scalar(a, &[b])?;
        let y = self.scalar(b, &[])?;
        Some(vec![self.arithmetic(op, x, y, constant(b))?])
    }

    /// `a op b` of two numbers, where `k` is the second one when it is written in the program. None when it always fails.
    pub fn arithmetic(&mut self, op: BinOp, a: Val, b: Val, k: Option<i64>) -> Option<Val> {
        if self.b.kind(a) == Kind::Float {
            let float = match op {
                BinOp::Add => FloatOp::Add,
                BinOp::Sub => FloatOp::Sub,
                BinOp::Mul => FloatOp::Mul,
                BinOp::Div => FloatOp::Div,
                _ => {
                    let args = self.words(&[a, b]);
                    let bits = self.rt("float_rem", args, &[])[0];
                    return Some(self.b.one(Op::One(One::Unbits, bits), Kind::Float));
                }
            };
            return Some(self.b.one(Op::Float2(float, a, b), Kind::Float));
        }
        let over = match op {
            BinOp::Add => OverOp::Add,
            BinOp::Sub => OverOp::Sub,
            BinOp::Mul => OverOp::Mul,
            _ => return self.divide(op, a, b, k),
        };
        if self.whole == Whole::Wrapping {
            // An operation that wraps, and no flag: the passes after this know of no check that they could lean on.
            let op = match over {
                OverOp::Add => IntOp::Add,
                OverOp::Sub => IntOp::Sub,
                OverOp::Mul => IntOp::Mul,
            };
            return Some(self.b.one(Op::Bin(op, a, b), Kind::Int));
        }
        let out = self.b.many(Op::Over(over, a, b), &[Kind::Int, Kind::Bool]);
        self.fail_when(out[1], |me| {
            // The interpreter adds a small constant with its sign and shows it without: `x - -5` is `x + 5`.
            let small = |k: Option<i64>| k.filter(|k| i32::try_from(*k).is_ok());
            let added = match op {
                BinOp::Add => small(k),
                BinOp::Sub => small(k.and_then(i64::checked_neg)),
                _ => None,
            };
            match added {
                Some(k) if k < 0 => me.no_int(BinOp::Sub, a, Err(-k)),
                Some(k) => me.no_int(BinOp::Add, a, Err(k)),
                None => me.no_int(op, a, Ok(b)),
            }
        });
        Some(out[0])
    }

    /// The error that says that `a op b` cannot be done.
    fn no_int(&mut self, op: BinOp, a: Val, b: Result<Val, i64>) {
        let code = match op {
            BinOp::Add => 0,
            BinOp::Sub => 1,
            BinOp::Mul => 2,
            BinOp::Div => 3,
            _ => 4,
        };
        let code = self.b.int(code);
        let b = b.unwrap_or_else(|k| self.b.int(k));
        let site = self.site();
        self.fail("fail_int", vec![code, a, b, site]);
    }

    fn divide(&mut self, op: BinOp, a: Val, b: Val, k: Option<i64>) -> Option<Val> {
        let whole = if op == BinOp::Div { IntOp::Div } else { IntOp::Rem };
        match k {
            Some(0) => {
                self.no_int(op, a, Ok(b));
                return None;
            }
            Some(-1) => return Some(self.by_minus_one(op, a, b)),
            Some(_) => return Some(self.b.one(Op::Bin(whole, a, b), Kind::Int)),
            None => {}
        }
        // 0 and -1 are the only two that need care, and one comparison finds both.
        let one = self.b.int(1);
        let next = self.b.one(Op::Bin(IntOp::Add, b, one), Kind::Int);
        let two = self.b.int(2);
        let odd = self.b.cmp(Cmp::Ult, next, two);
        let (other, usual, end) = (self.b.cold(), self.b.next(), self.b.next());
        self.b.param(end, Kind::Int);
        self.b.branch(odd, other, usual);
        self.b.go_to(usual);
        let out = self.b.one(Op::Bin(whole, a, b), Kind::Int);
        self.b.jump(end, vec![out]);
        self.b.go_to(other);
        let zero = self.b.int(0);
        let bad = self.b.cmp(Cmp::Eq, b, zero);
        self.fail_when(bad, |me| me.no_int(op, a, Ok(b)));
        let out = self.by_minus_one(op, a, b);
        self.b.jump(end, vec![out]);
        self.b.go_to(end);
        Some(self.b.params(end)[0])
    }

    /// `b` is -1. The rest is always 0, and only the smallest number cannot be divided.
    fn by_minus_one(&mut self, op: BinOp, a: Val, b: Val) -> Val {
        let zero = self.b.int(0);
        if op == BinOp::Rem {
            return zero;
        }
        let out = self.b.many(Op::Over(OverOp::Sub, zero, a), &[Kind::Int, Kind::Bool]);
        self.fail_when(out[1], |me| me.no_int(op, a, Ok(b)));
        out[0]
    }

    pub fn negative(&mut self, v: Val) -> Val {
        if self.b.kind(v) == Kind::Float {
            return self.b.one(Op::One(One::FloatNeg, v), Kind::Float);
        }
        let zero = self.b.int(0);
        if self.whole == Whole::Wrapping {
            return self.b.one(Op::Bin(IntOp::Sub, zero, v), Kind::Int);
        }
        let out = self.b.many(Op::Over(OverOp::Sub, zero, v), &[Kind::Int, Kind::Bool]);
        self.fail_when(out[1], |me| {
            let zero = me.b.int(0);
            me.no_int(BinOp::Sub, zero, Ok(v));
        });
        out[0]
    }

    /// The end of `a..=b`, which is one more than `b`
    pub fn plus_one(&mut self, v: Val) -> Val {
        let one = self.b.int(1);
        let out = self.b.many(Op::Over(OverOp::Add, v, one), &[Kind::Int, Kind::Bool]);
        self.fail_when(out[1], |me| me.no_int(BinOp::Add, v, Err(1)));
        out[0]
    }

    // Comparisons

    /// `a op b` of two values of this type, which it only reads. `light` says that one of them is a text that costs nothing.
    pub fn compare(&mut self, op: BinOp, id: u32, a: &[Val], b: &[Val], light: bool) -> Val {
        let same = matches!(op, BinOp::Eq | BinOp::Ne);
        let mems: Vec<Mem> = self.tables.types.parts(id).iter().map(|p| p.mem).collect();
        match mems[..] {
            [Mem::Float] => {
                let test = match op {
                    BinOp::Eq => FloatCmp::Eq,
                    BinOp::Ne => FloatCmp::Ne,
                    BinOp::Lt => FloatCmp::Lt,
                    BinOp::Le => FloatCmp::Le,
                    BinOp::Gt => FloatCmp::Gt,
                    _ => FloatCmp::Ge,
                };
                return self.b.one(Op::FloatCmp(test, a[0], b[0]), Kind::Bool);
            }
            [Mem::Int] => return self.b.cmp(int_test(op), a[0], b[0]),
            [Mem::Bool] => {
                let a = self.b.one(Op::One(One::Word, a[0]), Kind::Int);
                let b = self.b.one(Op::One(One::Word, b[0]), Kind::Int);
                return self.b.cmp(int_test(op), a, b);
            }
            _ => {}
        }
        if same {
            let yes = if self.flat(id) {
                self.equal_parts(a, b)
            } else if light {
                self.rt("text_equal", vec![a[0], b[0]], &[])[0]
            } else {
                let args = self.sides(id, a, b);
                let out = self.rt("equal", args, &[]);
                self.ok(out[0]);
                out[1]
            };
            return if op == BinOp::Eq { yes } else { self.b.one(Op::One(One::Not, yes), Kind::Bool) };
        }
        let args = self.sides(id, a, b);
        let out = self.rt("order", args, &[]);
        self.ok(out[0]);
        // 0 is less, 1 equal, 2 greater, and 3 none of them.
        let (from, n) = match op {
            BinOp::Lt => (0, 1),
            BinOp::Le => (0, 2),
            BinOp::Gt => (2, 1),
            _ => (1, 2),
        };
        let from = self.b.int(from);
        let at = self.b.one(Op::Bin(IntOp::Sub, out[1], from), Kind::Int);
        let n = self.b.int(n);
        self.b.cmp(Cmp::Ult, at, n)
    }

    fn sides(&mut self, id: u32, a: &[Val], b: &[Val]) -> Vec<Val> {
        let mut args = vec![self.b.int(id as i64), self.site()];
        args.extend(self.words(a));
        args.extend(self.words(b));
        args
    }

    /// Without references, equal values have equal components: what is not used is 0.
    pub fn equal_parts(&mut self, a: &[Val], b: &[Val]) -> Val {
        let mut all = self.b.bool(true);
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            let yes = match self.b.kind(*a) {
                Kind::Float => self.b.one(Op::FloatCmp(FloatCmp::Eq, *a, *b), Kind::Bool),
                _ => self.b.cmp(Cmp::Eq, *a, *b),
            };
            if i == 0 {
                all = yes;
            } else {
                let no = self.b.bool(false);
                all = self.b.one(Op::Select(yes, all, no), Kind::Bool);
            }
        }
        all
    }

    /// `if` and `else` of two values that are ready, or whichever of two ways to get one: `other` runs only when `good` does not hold.
    pub fn or_else(&mut self, good: Val, v: Val, other: impl FnOnce(&mut Self) -> Val) -> Val {
        let (side, next) = (self.b.cold(), self.b.next());
        self.b.param(next, self.b.kind(v));
        self.b.end(End::Branch(good, To { block: next, args: vec![v] }, To { block: side, args: vec![] }));
        self.b.go_to(side);
        let v = other(self);
        self.b.jump(next, vec![v]);
        self.b.go_to(next);
        self.b.params(next)[0]
    }
}

pub fn compares(op: BinOp) -> bool {
    matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
}

fn int_test(op: BinOp) -> Cmp {
    match op {
        BinOp::Eq => Cmp::Eq,
        BinOp::Ne => Cmp::Ne,
        BinOp::Lt => Cmp::Lt,
        BinOp::Le => Cmp::Le,
        BinOp::Gt => Cmp::Gt,
        _ => Cmp::Ge,
    }
}
