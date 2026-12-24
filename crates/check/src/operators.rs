//! `a + b` for a struct or enum of the program calls `add` of the type on the left, and `- * /` and the minus sign call `sub mul div neg`.
//! In the finished tree it is a call like any other.
use crate::calls::Arg;
use crate::expr::{sign, Spot, Walk};
use crate::typing::{bad, ex, is_postfix};
use crate::Cx;
use tanda_core::ast::BinOp;
use tanda_core::hir::{Expr, ExprKind, Pat};
use tanda_core::{Diag, Span, Type};

/// The function behind a sign
fn word(op: BinOp) -> Option<&'static str> {
    Some(match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        _ => return None,
    })
}

/// A struct or an enum, which can have functions
pub fn is_own(ty: &Type) -> bool {
    match ty {
        Type::Record(shape) => shape.name.is_some(),
        Type::Enum(_) => true,
        _ => false,
    }
}

impl Cx<'_> {
    /// The function that an operator with this on the left calls, when it is there and gives a new value
    pub fn operator(&self, op: BinOp, left: &Type) -> Option<u32> {
        self.method_for(left, word(op)?).filter(|index| self.fits_sign(*index, 2))
    }

    /// Whether an operator of the program can give this type. Without `op` it is the minus sign in front of a value.
    pub fn gives(&self, op: Option<BinOp>, result: &Type) -> bool {
        let (name, params) = match op {
            Some(op) => (word(op), 2),
            None => (Some("neg"), 1),
        };
        // A type parameter can become this type. One inside of another type cannot make it a number or a text.
        let fits = |ty: &Type| ty == result || matches!(ty, Type::Letter(_));
        name.is_some_and(|name| {
            self.with_method(name).into_iter().any(|i| self.fits_sign(i, params) && fits(&self.sigs[i as usize].result))
        })
    }

    /// `fn add(&mut self, item: Item)` puts something into a bag, and is no operator.
    fn fits_sign(&self, index: u32, params: usize) -> bool {
        let sig = &self.sigs[index as usize];
        sig.params.len() == params && !sig.changes.contains(&true)
    }

    /// What stands on the right of an operator of `left`, when that is said and no type parameter
    pub fn right_of(&self, op: BinOp, left: &Type) -> Option<Type> {
        let sig = &self.sigs[self.operator(op, left)? as usize];
        sig.letters.is_empty().then(|| sig.params[1].1.clone())
    }

    /// `l + r`, with the function that `operator` found
    pub fn operate(&mut self, index: u32, op: BinOp, l: Expr, r: Expr, span: Span) -> Expr {
        let left = self.shallow(&l.ty);
        let sig = &self.sigs[index as usize];
        let what = format!("{} on {left} is its {}, which takes {}: {}", sign(op), sig.name, sig.params[1].0, sig.params[1].1);
        let (at, before) = (r.span, self.errors.len());
        let e = self.call_func(index, &[], vec![Arg::Done(l), Arg::Done(r)], true, None, span);
        self.reworded(before, at, &what);
        e
    }

    /// Says the reason in a new "expected X, found Y" at this place.
    fn reworded(&mut self, before: usize, at: Span, what: &str) {
        for diag in self.errors[before..].iter_mut().filter(|d| d.span == at && d.msg.starts_with("expected ")) {
            if let Some((_, found)) = diag.msg.split_once(", found ") {
                diag.msg = format!("{what}, found {found}");
            }
        }
    }

    /// The function that the minus sign in front of this calls
    pub fn minus(&self, ty: &Type) -> Option<u32> {
        self.method_for(ty, "neg").filter(|index| self.fits_sign(*index, 1))
    }

    /// What to do when a minus sign does not work on a type of the program
    pub fn no_minus(&self, ty: &Type) -> String {
        if self.method_for(ty, "neg").is_some() {
            return format!(": neg of {ty} is no operator, as that takes only self and gives back a new value");
        }
        format!(": for that write fn neg(self) -> {ty} in an impl {ty}")
    }

    /// An operator that does not work, with a type of the program on one side
    pub fn no_operator(&mut self, op: BinOp, l: &Expr, r: &Expr, span: Span) -> Option<Diag> {
        let (a, b) = (self.full(&l.ty), self.full(&r.ty));
        let name = word(op);
        let msg = if a == b { format!("{} does not work on {a}", sign(op)) } else { format!("{} does not work on {a} and {b}", sign(op)) };
        let diag = |hint: String| Some(Diag::new("C023", span, msg.clone() + ": " + &hint));
        if is_own(&a) {
            let Some(name) = name else {
                return match op {
                    BinOp::Rem => diag("a type of the program can only have + - * / and the minus sign, so write a function for it".into()),
                    _ => None,
                };
            };
            if let Some(index) = self.method_for(&a, name) {
                let sig = &self.sigs[index as usize];
                if sig.changes.contains(&true) {
                    return diag(format!("{} changes a place, and an operator gives back a new value: call .{name}(...)", sig.name));
                }
                return diag(format!("an operator has two sides, and {} takes {} parameters", sig.name, sig.params.len()));
            }
            return diag(format!("for that write fn {name}(self, other: {b}) -> {a} in an impl {a}"));
        }
        name?;
        // `x += v`: there are no two sides to turn around.
        if l.span == span {
            return None;
        }
        if let (Type::Record(x), true) = (&a, self.operator(op, &b).is_some()) {
            if matches!(&b, Type::Record(y) if crate::typing::same_names(x, y)) {
                return diag(format!("a record without a name has no functions, so write {b} in front of its {{"));
            }
        }
        let index = self.operator(op, &b)?;
        // `2.0 * v`: the type on the left decides, and a number has no `mul` for this.
        let want = self.right_of(op, &b);
        let fits = want.is_none_or(|want| want == a || (want == Type::Float && a == Type::Int));
        if !fits {
            return None;
        }
        let (left, right) = (self.text(l.span).to_string(), self.text(r.span).to_string());
        let sig = self.sigs[index as usize].name.clone();
        let number = matches!(a, Type::Int | Type::Float);
        let text = format!("{right} {} {left}", sign(op));
        if op == BinOp::Mul && number {
            let diag = diag(format!("the type on the left decides, so write {text}, which calls {sig}"))?;
            // A call may change what the other side reads, so with one the order has to stay.
            let calm = matches!(l.kind, ExprKind::Const(_)) || !left.contains('(') && !right.contains('(');
            // The place of the operator may have parentheses around it, which stay.
            let sides = Span { start: l.span.start, end: r.span.end };
            return Some(if calm && is_postfix(&left) && is_postfix(&right) { diag.fix(sides, text) } else { diag });
        }
        // `"root/" + path` is another text than `path + "root/"`: nobody but the author knows what is meant.
        let other = if op == BinOp::Add && number { format!(", as in {text}") } else { String::new() };
        diag(format!("the type on the left decides, and {sig} is for {b} on the left{other}"))
    }

    /// `a += b` for a type of the program is `a = a + b`. The indexes of `a` are found out once, then `b`, and then `a` is read.
    pub fn assign_own(&mut self, index: u32, op: BinOp, mut spot: Spot, value: Expr, span: Span) -> Expr {
        let ty = self.shallow(&spot.ty);
        let mut items = vec![];
        for (walk, _) in &mut spot.walks {
            if let Walk::Index(index) = walk {
                self.once(index, &mut items);
            }
        }
        let mut value = value;
        self.once(&mut value, &mut items);
        let what = |found: &Type| format!("a {0}= b is a = a {0} b, and that gives {found} here, which cannot go into {ty}", sign(op));
        let sum = self.operate(index, op, spot.clone().read(), value, span);
        if spot.problem.is_none() && self.shallow(&sum.ty) != Type::Never && !self.try_unify(&sum.ty, &ty) {
            let msg = what(&self.full(&sum.ty));
            self.error("C023", span, msg);
            return bad(span);
        }
        let place = self.taken(spot);
        items.push(ex(ExprKind::Assign { place, op: None, value: Box::new(sum) }, Type::Unit, span));
        if items.len() == 1 {
            return items.remove(0);
        }
        ex(ExprKind::Block { items, value: false }, Type::Unit, span)
    }

    /// Puts the value of `e` into a variable without a name, before what follows. A constant can stay.
    fn once(&mut self, e: &mut Expr, items: &mut Vec<Expr>) {
        if let ExprKind::Const(_) = e.kind {
            return;
        }
        let (slot, ty, span) = (self.slot(), e.ty.clone(), e.span);
        let value = std::mem::replace(e, ex(ExprKind::Local(slot), ty, span));
        items.push(ex(ExprKind::Let { pat: Pat::Bind(slot), value: Box::new(value) }, Type::Unit, span));
    }
}
