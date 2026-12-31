//! Calls: functions of the program, builtins, methods and variants.
use crate::effects;
use crate::expr::{count, is_place, Spot};
use crate::generics::is_number;
use crate::habits;
use crate::settle::Job;
use crate::typing::{bad, cst, ex, is_postfix, list, option, Kind};
use crate::wants::Want;
use crate::{builtin, signature, Cx};
use std::sync::Arc;
use tanda_core::ast::{self, ExprKind as A, Name, Receiver, TypeExpr};
use tanda_core::hir::{self, Expr, ExprKind, Part, Pat};
use tanda_core::window::Word;
use tanda_core::{builtins, closest, open, CType, Diag, Effect, Fix, Span, Type, Value};

/// An argument: not looked at yet, or already done because the method was not known in time.
pub enum Arg<'e> {
    Ast(&'e ast::Expr),
    Done(Expr),
    /// It was left out, and this is the value of its parameter, at a place without text.
    Left(Value, Span),
}

/// What a method is called on. A method that changes it needs the place.
pub enum Recv {
    Value(Expr),
    Place(Spot),
}

impl Recv {
    pub fn ty(&self) -> &Type {
        match self {
            Recv::Value(e) => &e.ty,
            Recv::Place(spot) => &spot.ty,
        }
    }
    pub fn read(self) -> Expr {
        match self {
            Recv::Value(e) => e,
            Recv::Place(spot) => spot.read(),
        }
    }
    fn span(&self) -> Span {
        match self {
            Recv::Value(e) => e.span,
            Recv::Place(spot) => spot.span,
        }
    }
}

/// The word before the dot in the names of `builtins`.
fn prefix(ty: &Type) -> &'static str {
    match ty {
        Type::Int => "int",
        Type::Float => "float",
        Type::Str => "str",
        Type::Bytes => "bytes",
        Type::Json => "json",
        Type::List(_) | Type::Range => "list",
        Type::Map(..) => "map",
        Type::Option(_) => "option",
        Type::Result(..) => "result",
        Type::Open(kind) => kind.word(),
        Type::Shared(_) => "shared",
        _ => "",
    }
}

/// A builtin that is called by its name alone. In a view there are some with a dot.
fn is_plain(name: &str) -> bool {
    !name.contains('.') || builtins::is_inner(name)
}

/// The builtin `prefix.name`, or the one that everything that stays open has.
fn dotted(prefix: &str, name: &str) -> Option<u16> {
    let shared = || open::is_word(prefix).then(|| builtin(&format!("{}.{name}", open::SHARED))).flatten();
    builtin(&format!("{prefix}.{name}")).or_else(shared)
}

/// The builtin `prefix.name` that takes this many arguments after the receiver, also under a name of another language.
fn method_of(prefix: &str, name: &str, args: usize) -> Option<u16> {
    let fits = |name: &str| {
        dotted(prefix, name).filter(|id| {
            let takes = signature(*id).params.len();
            takes == args + 1 || takes == args + 2 && builtins::may_lack_last(builtins::ALL[*id as usize].name)
        })
    };
    fits(name).or_else(|| builtins::SAME.iter().filter(|(other, _)| *other == name).find_map(|(_, same)| fits(same)))
}

/// Can a value of this type be the first argument? Only what can be told apart without looking further.
fn may_take(param: &Type, ty: &Type) -> bool {
    use std::mem::discriminant;
    // The type of the value may not be known yet.
    matches!(ty, Type::Var(_))
        || matches!(param, Type::Param(_) | Type::Json)
        || matches!((param, ty), (Type::Float, Type::Int))
        || discriminant(param) == discriminant(ty)
}

/// Functions stand where functions are taken, and other arguments where they are not.
fn shapes_fit(id: u16, args: &[Arg]) -> bool {
    signature(id).params.iter().skip(1).zip(args).all(|(param, arg)| match arg {
        Arg::Ast(ast::Expr { kind: A::Lambda { .. }, .. }) => matches!(param, Type::Fn(..)),
        Arg::Ast(ast::Expr { kind: A::Name(_), .. }) => true,
        _ => !matches!(param, Type::Fn(..)),
    })
}

/// After `.list()` or `.pairs()`: is the method there for the items, whatever they are?
fn works_after(prefix: &str, word: &str, args: &[Arg]) -> bool {
    let any_items = ["len", "first", "last", "rev", "is_empty", "take", "skip", "get", "enumerate", "unique"];
    let one_lambda = |a: &Arg| matches!(a, Arg::Ast(ast::Expr { kind: A::Lambda { params, .. }, .. }) if params.len() == 1);
    method_of(prefix, word, args.len()).is_some_and(|id| shapes_fit(id, args) && (args.iter().any(one_lambda) || any_items.contains(&word)))
}

fn is_changing(name: &str) -> bool {
    let changes = |name: &str| {
        (0..builtins::ALL.len() as u16)
            .any(|id| signature(id).changes && builtins::ALL[id as usize].name.split_once('.').is_some_and(|(_, n)| n == name))
    };
    changes(name) || builtins::SAME.iter().any(|(other, same)| *other == name && changes(same))
}

/// Names that look like a builtin with another meaning: `sign` like `sin`, `atanh` like `atan2`, `rint` like `print`, `tan` like `atan`.
/// Whoever writes one knows what it means, so the closest builtin is no repair. Some of them are builtins themselves. Those that mean the
/// same, such as `powf` and `fabs`, are not in this list.
const MATHEMATICS: &str = " sign sgn signum tan cot sec csc asin acos atan acot sinh cosh tanh coth sech csch asinh acosh atanh acoth sind cosd tand \
    cotd asind acosd atand atan2d sinpi cospi tanpi sinc cis sincos csin ccos exp exp2 exp10 expm1 ln log log2 log10 log1p lg sqr square cube \
    cbrt isqrt rsqrt hypot rint trunc fract mod fmod rem inv recip rad deg std var mean ";

pub fn is_mathematics(name: &str) -> bool {
    MATHEMATICS.split_whitespace().any(|known| known == name)
}

/// Can `name` be a typing mistake for this one? Not when both belong to mathematics: `asin` is not a `sin` that the program has itself or
/// takes from a library.
pub fn mistaken(name: &str, for_this: &str) -> bool {
    let others = ["sin", "cos", "sqrt", "atan2", "pow", "abs", "floor", "ceil", "round"];
    !is_mathematics(name) || !(is_mathematics(for_this) || others.contains(&for_this))
}

impl Cx<'_> {
    pub fn arg(&mut self, arg: Arg, want: &Type) -> Expr {
        match arg {
            Arg::Ast(e) => self.check(e, want),
            Arg::Done(e) => self.coerce(e, want),
            Arg::Left(value, span) => cst(value, want.clone(), span),
        }
    }

    pub fn value(&mut self, arg: Arg) -> Expr {
        match arg {
            Arg::Ast(e) => self.expr(e, None),
            Arg::Done(e) => e,
            Arg::Left(_, span) => bad(span),
        }
    }

    /// Looks at the arguments of a call that is wrong, so that mistakes in them are reported too.
    pub fn visit(&mut self, args: Vec<Arg>, span: Span) -> Expr {
        args.into_iter().for_each(|a| drop(self.value(a)));
        bad(span)
    }

    // ---- calls ----

    pub fn call(&mut self, func: &ast::Expr, types: &[TypeExpr], args: &[ast::Expr], hint: Option<&Type>, span: Span) -> Expr {
        let given: Vec<Arg> = args.iter().map(Arg::Ast).collect();
        match &func.kind {
            // `print(a, b)` is `print(f"{a} {b}")`.
            A::Name(name) if name == "print" && args.len() != 1 && self.peek(name).is_none() && !self.funcs.contains_key("print") => {
                let mut parts = vec![];
                for (i, arg) in given.into_iter().enumerate() {
                    if i > 0 {
                        parts.push(Part::Text(Arc::from(" ")));
                    }
                    let value = self.value(arg);
                    self.want(Want::Show, &value.ty, value.span);
                    parts.push(Part::Value(value, None));
                }
                let line = ex(ExprKind::Interp(parts), Type::Str, span);
                let Some(id) = builtin("print") else { return bad(span) };
                self.call_builtin(id, None, vec![Arg::Done(line)], vec![], hint, span)
            }
            A::Name(name) if self.peek(name).is_none() && self.classes.get(name).is_some_and(|c| c.is_abstract) => {
                let below = self.classes.below(name);
                let hint = match below.is_empty() {
                    true => "write a class that extends it".to_string(),
                    false => format!("make a {}", below.join(" or a ")),
                };
                self.error("C023", span, format!("{name} is abstract, so there is no object of only it: {hint}"));
                self.visit(args.iter().map(|arg| Arg::Ast(without_name(arg))).collect(), span)
            }
            A::Name(name) => {
                let local = self.peek(name).map(|l| l.ty.clone()).map(|t| self.known(&t));
                let known = self.funcs.contains_key(name.as_str())
                    || self.externs.contains_key(name.as_str())
                    || builtin(name).is_some_and(|_| is_plain(name));
                // `let files = files("*")` hides the function only for what is not a call.
                if local.as_ref().is_some_and(|t| matches!(t, Type::Fn(..) | Type::Var(_) | Type::Never) || !known) {
                    return self.call_value(func, given, span);
                }
                if let Some(&index) = self.funcs.get(name.as_str()) {
                    if !types.is_empty() && self.sigs[index as usize].generics.is_empty() {
                        self.error("C022", span, format!("{name} takes no types"));
                    }
                    let types = types.iter().map(|t| self.type_of(t, true)).collect();
                    // The value of a class that others extend may be any of them, so that is its type.
                    let classes = self.classes;
                    if let Some(class) = classes.get(name).filter(|c| c.open) {
                        let made = self.call_func(index, given, types, None, span);
                        return match self.named(&class.sum, span) {
                            Some(sum) => self.coerce(made, &sum),
                            None => made,
                        };
                    }
                    return self.call_func(index, given, types, hint, span);
                }
                if let Some(&index) = self.externs.get(name.as_str()) {
                    if !types.is_empty() {
                        self.error("C022", span, format!("{name} takes no types"));
                    }
                    return self.call_extern(index, given, span);
                }
                if let "Some" | "Ok" | "Err" = name.as_str() {
                    return self.wrap(name, given, hint, span);
                }
                if let Some(id) = builtin(name).filter(|_| is_plain(name)) {
                    let types = types.iter().map(|t| self.type_of(t, true)).collect();
                    return self.call_builtin(id, None, given, types, hint, span);
                }
                if let Some(of) = self.enum_of_case(name, hint) {
                    let at = |text: &str| Name { text: text.into(), span: func.span };
                    return self.call_path(&at(&of), &at(name), given, hint, span);
                }
                self.no_function(name, func.span, args, span);
                // One mistake, one message
                self.visit(args.iter().map(|arg| Arg::Ast(without_name(arg))).collect(), span)
            }
            A::Path(of, name) => self.call_path(of, name, given, hint, span),
            _ => self.call_value(func, given, span),
        }
    }

    fn call_value(&mut self, func: &ast::Expr, args: Vec<Arg>, span: Span) -> Expr {
        let f = self.expr(func, None);
        match self.known(&f.ty) {
            Type::Fn(params, ret) => {
                if params.len() != args.len() {
                    let ty = self.full(&f.ty);
                    self.error("C022", span, format!("{ty} takes {}, found {}", count(params.len(), "argument"), args.len()));
                    return self.visit(args, span);
                }
                let args = args.into_iter().zip(&params).map(|(a, p)| self.arg(a, p)).collect();
                ex(ExprKind::CallValue(Box::new(f), args), *ret, span)
            }
            Type::Var(_) => {
                let args: Vec<Expr> = args.into_iter().map(|a| self.value(a)).collect();
                let ret = self.fresh();
                let want = Type::Fn(args.iter().map(|a| a.ty.clone()).collect(), Box::new(ret.clone()));
                let f = self.coerce(f, &want);
                ex(ExprKind::CallValue(Box::new(f), args), ret, span)
            }
            Type::Never => {
                self.visit(args, span);
                f
            }
            ty => {
                let ty = self.full(&ty);
                self.error("C023", func.span, format!("{ty} is not a function"));
                self.visit(args, span)
            }
        }
    }

    /// The arguments in the order of the parameters, for a call that has names: `f(1, size: 2)`. What is left out gets its value. Also
    /// which parameters were written, in that order.
    fn placed<'e>(&mut self, index: u32, args: Vec<Arg<'e>>, span: Span) -> Option<(Vec<Arg<'e>>, Vec<usize>)> {
        let sig = &self.sigs[index as usize];
        let (called, names) = (sig.name.clone(), sig.params.iter().map(|(n, _)| n.clone()).collect::<Vec<String>>());
        let own = usize::from(sig.receiver != Receiver::None);
        let needed = names.len() - sig.defaults.len();
        let types: Vec<Type> = sig.params.iter().map(|(_, t)| t.clone()).collect();
        let values: Vec<Value> = sig.defaults.iter().map(|(v, _)| v.clone()).collect();
        let mut places: Vec<Option<Arg>> = names.iter().map(|_| None).collect();
        let (mut last, mut wrong, mut order) = (None, false, vec![]);
        for (i, arg) in args.into_iter().enumerate() {
            let (at, arg, place) = match arg {
                Arg::Ast(ast::Expr { kind: A::Named(name, value), .. }) => {
                    let Some(at) = names.iter().skip(own).position(|n| *n == name.text).map(|at| at + own) else {
                        let others: Vec<&str> = names.iter().skip(own).map(String::as_str).collect();
                        let hint = format!("it has {}", others.join(", "));
                        self.unknown(
                            "C022",
                            &format!("{called} has no parameter \"{}\"", name.text),
                            &name.text,
                            name.span,
                            &others,
                            &hint,
                        );
                        self.expr(value, None);
                        wrong = true;
                        continue;
                    };
                    last = Some(name.text.clone());
                    (at, Arg::Ast(value), name.span)
                }
                arg => {
                    let at = match &arg {
                        Arg::Ast(e) => e.span,
                        Arg::Done(e) => e.span,
                        Arg::Left(_, span) => *span,
                    };
                    if let Some(name) = &last {
                        self.error("C022", at, format!("the arguments after {name}: need names too"));
                        self.value(arg);
                        wrong = true;
                        continue;
                    }
                    (i, arg, at)
                }
            };
            match places.get_mut(at) {
                Some(free @ None) => {
                    *free = Some(arg);
                    order.push(at);
                }
                Some(_) => {
                    self.error("C022", place, format!("{called} gets {} twice", names[at]));
                    wrong = true;
                }
                None => {
                    self.error("C022", place, format!("{called} takes {}", count(names.len() - own, "argument")));
                    wrong = true;
                }
            }
        }
        let missing: Vec<String> = (own..needed).filter(|i| places[*i].is_none()).map(|i| format!("{}: {}", names[i], types[i])).collect();
        if !missing.is_empty() && !wrong {
            self.error("C022", span, format!("{called} needs {}", missing.join(", ")));
            wrong = true;
        }
        if wrong {
            places.into_iter().flatten().for_each(|arg| drop(self.value(arg)));
            return None;
        }
        let nowhere = Span { start: span.end, end: span.end };
        let whole = places.into_iter().enumerate().map(|(i, arg)| match arg {
            Some(arg) => arg,
            None => Arg::Left(values[i - needed].clone(), nowhere),
        });
        Some((whole.collect(), order))
    }

    pub fn call_func(&mut self, index: u32, args: Vec<Arg>, written: Vec<Type>, hint: Option<&Type>, span: Span) -> Expr {
        let sig = &self.sigs[index as usize];
        let (params, result) = (sig.params.clone(), sig.gives());
        let needed = params.len() - sig.defaults.len();
        if args.iter().any(|arg| matches!(arg, Arg::Ast(ast::Expr { kind: A::Named(..), .. }))) {
            let Some((args, order)) = self.placed(index, args, span) else { return bad(span) };
            let mut call = self.call_func(index, args, written, hint, span);
            // They run as they were written, whatever their order is in the function.
            let changes = self.sigs[index as usize].receiver == Receiver::Change;
            if let (ExprKind::Call(_, args), false) = (&mut call.kind, order.is_sorted()) {
                let mut items = vec![];
                // Who changes its variable takes the value itself, last of all.
                for at in order.into_iter().filter(|at| !changes || *at > 0) {
                    let arg = &mut args[at];
                    let slot = self.slot();
                    let value = Box::new(std::mem::replace(arg, ex(ExprKind::Local(slot), arg.ty.clone(), arg.span)));
                    items.push(ex(ExprKind::Let { pat: Pat::Bind(slot), value }, Type::Unit, span));
                }
                let ty = call.ty.clone();
                items.push(call);
                return ex(ExprKind::Block { items, value: true }, ty, span);
            }
            return call;
        }
        if args.len() < needed || args.len() > params.len() {
            let value = |i: usize| i.checked_sub(needed).map_or(String::new(), |i| format!(" = {}", sig.defaults[i].1));
            // `self` stands before the dot.
            let own = usize::from(sig.receiver != Receiver::None);
            let list: Vec<String> = params.iter().enumerate().skip(own).map(|(i, (n, t))| format!("{n}: {t}{}", value(i))).collect();
            let takes = if needed < params.len() { format!("{} to ", needed - own) } else { String::new() };
            let takes = takes + &count(params.len() - own, "argument");
            let list = if list.is_empty() { String::new() } else { format!(" ({})", list.join(", ")) };
            let msg = format!("{} takes {takes}{list}, found {}", sig.name, args.len().saturating_sub(own));
            self.error("C022", span, msg);
            return self.visit(args, span);
        }
        let generic = !sig.generics.is_empty();
        let (mut number, mut params, mut result) = (index, params, result);
        if generic {
            let types;
            (number, types, result) = self.use_generic(index, written, span);
            params.iter_mut().zip(types).for_each(|(p, t)| p.1 = t);
            // What the place expects helps, but not Json, which holds any value.
            if let Some(hint) = hint.filter(|t| **t != Type::Json) {
                match &result {
                    Type::Tuple(both) if self.sigs[index as usize].receiver == Receiver::Change => self.suggest(&both[0].clone(), hint),
                    _ => self.suggest(&result, hint),
                }
            }
            self.f.retype |= args.len() < params.len();
        }
        // What is left out is a constant, at a place without text.
        let nowhere = Span { start: span.end, end: span.end };
        let sig = &self.sigs[index as usize];
        let left = params.iter().skip(args.len()).zip(sig.defaults.iter().skip(args.len() - needed));
        let left: Vec<Expr> = left.map(|((_, ty), (value, _))| cst(value.clone(), ty.clone(), nowhere)).collect();
        self.f.touch.call(index, span);
        if !generic {
            let args = args.into_iter().zip(&params).map(|(a, (_, t))| self.arg(a, t)).chain(left).collect();
            return ex(ExprKind::Call(index, args), result, span);
        }
        let args = self.classes_together(args, &params);
        // Values say the types, and then lambdas know what they get.
        let mut done: Vec<Option<Expr>> = args.iter().map(|_| None).collect();
        let (values, functions): (Vec<_>, Vec<_>) = args.into_iter().enumerate().partition(|(i, _)| !matches!(params[*i].1, Type::Fn(..)));
        for (i, arg) in values.into_iter().chain(functions) {
            if matches!(params[i].1, Type::Fn(..)) {
                self.solve_faces();
            }
            done[i] = Some(self.arg(arg, &params[i].1));
        }
        self.solve_faces();
        let args = done.into_iter().flatten().chain(left).collect();
        ex(ExprKind::Call(number, args), result, span)
    }

    /// `two<T>(a: T, b: T)` with objects of two classes, one above the other: T is the one above, whichever comes first.
    fn classes_together<'e>(&mut self, mut args: Vec<Arg<'e>>, params: &[(String, Type)]) -> Vec<Arg<'e>> {
        if self.classes.is_empty() {
            return args;
        }
        let mut shared: Vec<(Type, Vec<usize>)> = vec![];
        for (i, arg) in args.iter().enumerate() {
            let lambda = matches!(arg, Arg::Ast(e) if matches!(e.kind, A::Lambda { .. }));
            let ty = self.shallow(&params[i].1);
            if lambda || !matches!(ty, Type::Var(_)) {
                continue;
            }
            match shared.iter_mut().find(|(t, _)| *t == ty) {
                Some((_, at)) => at.push(i),
                None => shared.push((ty, vec![i])),
            }
        }
        for (var, places) in shared.into_iter().filter(|(_, at)| at.len() > 1) {
            let (mut types, mut seen) = (vec![], None);
            for i in places {
                let done = match std::mem::replace(&mut args[i], Arg::Left(Value::Unit, Span::new(0, 0))) {
                    Arg::Ast(e) => self.expr(e, seen.as_ref()),
                    Arg::Done(e) => e,
                    left => {
                        args[i] = left;
                        continue;
                    }
                };
                let ty = self.shallow(&done.ty);
                if seen.is_none() && !matches!(ty, Type::Never | Type::Int | Type::Range | Type::Var(_)) && !self.extends(&ty) {
                    seen = Some(ty.clone());
                }
                types.push(ty);
                let span = done.span;
                args[i] = Arg::Done(done);
                if let Some(common) = self.common_class(&types, span) {
                    types = vec![common];
                }
            }
            if let Some(ty) = types.first().filter(|t| self.class_of(t).is_some()) {
                self.unify(&var, &ty.clone());
            }
        }
        args
    }

    /// A function of a library. What it writes into has to be a variable, and one only it writes into.
    fn call_extern(&mut self, index: u32, args: Vec<Arg>, span: Span) -> Expr {
        let f = &self.foreign[index as usize];
        let (what, names) = (f.what.clone(), f.params.clone());
        if names.len() != args.len() {
            let list: Vec<String> = names.iter().zip(&what.params).map(|(n, t)| format!("{n}: {}", t.word())).collect();
            let msg = format!("{} takes {} ({}), found {}", what.name, count(names.len(), "argument"), list.join(", "), args.len());
            self.error("C022", span, msg);
            return self.visit(args, span);
        }
        self.use_effect(effects::Use { effect: Effect::Lib, scope: Some(what.lib.to_string()), span, lent: false });
        let mut lent = vec![];
        let args = args.into_iter().zip(&what.params).map(|(arg, ty)| match (ty, arg) {
            (CType::Out, Arg::Ast(e)) => match self.lent(e, &what.name, &mut lent) {
                Some(place) => hir::Arg::Place(place),
                None => hir::Arg::Value(bad(e.span)),
            },
            (CType::Out, Arg::Done(e)) => {
                self.error("C030", e.span, format!("{} writes into this: call it as {}(...) with a variable", what.name, what.name));
                hir::Arg::Value(e)
            }
            (ty, arg) => hir::Arg::Value(self.arg(arg, &ty.argument())),
        });
        let args = args.collect();
        ex(ExprKind::Extern(index, args), what.result.map_or(Type::Unit, CType::result), span)
    }

    /// `Some(x)`, `Ok(x)` and `Err(x)`
    fn wrap(&mut self, name: &str, args: Vec<Arg>, hint: Option<&Type>, span: Span) -> Expr {
        // `Ok()` is `Ok(())`.
        let mut args = args;
        if args.is_empty() && name != "Some" {
            args.push(Arg::Done(crate::typing::unit(span)));
        }
        if args.len() != 1 {
            self.error("C022", span, format!("{name} takes 1 argument, found {}", args.len()));
            return self.visit(args, span);
        }
        let inside = match (hint, name) {
            (Some(Type::Option(t)), "Some") | (Some(Type::Result(t, _)), "Ok") | (Some(Type::Result(_, t)), "Err") => Some((**t).clone()),
            _ => None,
        };
        let value = match (args.remove(0), &inside) {
            (Arg::Ast(e), Some(t)) => self.check(e, t),
            (arg, _) => self.value(arg),
        };
        let ty = match (&inside, self.shallow(&value.ty)) {
            (Some(t), _) => t.clone(),
            (None, Type::Never) => self.fresh(),
            (None, ty) => ty,
        };
        let (index, ty) = match name {
            "Some" => (1, option(ty)),
            "Ok" => (0, Type::Result(Box::new(ty), Box::new(self.fresh()))),
            _ => (1, Type::Result(Box::new(self.fresh()), Box::new(ty))),
        };
        ex(ExprKind::Variant(index, vec![value]), ty, span)
    }

    /// How many arguments `Shape::Circle` or `Str::trim` takes, when it is there.
    pub fn path_arity(&mut self, of: &Name, name: &Name) -> Option<usize> {
        let of = &self.meant(of);
        match (of.text.as_str(), name.text.as_str()) {
            ("Option", "Some") | ("Result", "Ok" | "Err") => return Some(1),
            _ => {}
        }
        if let Some(index) = self.table.methods.get(&(of.text.clone(), name.text.clone())) {
            return Some(self.sigs[*index as usize].params.len());
        }
        if let Some(Type::Enum(e)) = self.named(&of.text, of.span) {
            return e.variants.iter().find(|(n, _)| **n == *name.text).map(|(_, args)| args.len());
        }
        let prefix = path_prefix(&of.text)?;
        let id = dotted(prefix, &name.text).or_else(|| {
            let (_, same) = builtins::SAME.iter().find(|(other, _)| *other == name.text)?;
            dotted(prefix, same)
        })?;
        Some(signature(id).params.len())
    }

    /// The struct or enum behind another name: `Point` after `type P = Point;`
    fn meant(&mut self, of: &Name) -> Name {
        let real = match self.types.get(of.text.as_str()) {
            Some(crate::Named::Alias(_) | crate::Named::Done(_)) => match self.named(&of.text, of.span) {
                Some(Type::Record(shape)) => shape.name.as_ref().map(|n| n.to_string()),
                Some(Type::Enum(e)) => Some(e.name.to_string()),
                _ => None,
            },
            _ => None,
        };
        Name { text: real.unwrap_or_else(|| of.text.clone()), span: of.span }
    }

    /// `Shape::Circle(1.0)`, and `Str::trim(s)` as `s.trim()`
    pub fn call_path(&mut self, of: &Name, name: &Name, args: Vec<Arg>, hint: Option<&Type>, span: Span) -> Expr {
        let of = &self.meant(of);
        match (of.text.as_str(), name.text.as_str()) {
            ("Option", "None") if args.is_empty() => return ex(ExprKind::Variant(0, vec![]), option(self.fresh()), span),
            ("Option", "Some") | ("Result", "Ok" | "Err") => return self.wrap(&name.text, args, hint, span),
            _ => {}
        }
        if let Some(&(mut index)) = self.table.methods.get(&(of.text.clone(), name.text.clone())) {
            // `Product::price(p)` takes what `p.price()` takes: any object of the class.
            let classes = self.classes;
            if let Some(class) = classes.get(&of.text) {
                if classes.hidden(&of.text, &name.text, self.inside).is_some() {
                    let msg = format!("{} is private in {}", name.text, of.text);
                    self.error("C020", name.span, msg);
                    return self.visit(args, span);
                }
                if class.open && self.sigs[index as usize].receiver != Receiver::None {
                    index = self.table.methods.get(&(class.sum.clone(), name.text.clone())).copied().unwrap_or(index);
                }
            }
            let sig = &self.sigs[index as usize];
            if sig.receiver == Receiver::Change {
                let msg = format!("{} changes its variable: call it as x.{}(...)", sig.name, name.text);
                self.error("C030", span, msg);
                return self.visit(args, span);
            }
            return self.call_func(index, args, vec![], hint, span);
        }
        let ty = self.opened_named(&of.text, of.span);
        if let Some(Type::Enum(e)) = &ty {
            let Some(index) = e.variants.iter().position(|(n, _)| **n == *name.text) else {
                let names: Vec<&str> = e.variants.iter().map(|(n, _)| &**n).collect();
                let hint = format!("it has {}", names.join(", "));
                self.unknown("C010", &format!("{} has no case \"{}\"", e.name, name.text), &name.text, name.span, &names, &hint);
                return self.visit(args, span);
            };
            let params = e.variants[index].1.clone();
            if params.len() != args.len() {
                let list: Vec<String> = params.iter().map(Type::to_string).collect();
                let takes = count(params.len(), "argument");
                self.error("C022", span, format!("{}::{} takes {takes} ({}), found {}", e.name, name.text, list.join(", "), args.len()));
                return self.visit(args, span);
            }
            let args = args.into_iter().zip(&params).map(|(a, t)| self.arg(a, t)).collect();
            return ex(ExprKind::Variant(index as u32, args), Type::Enum(e.clone()), span);
        }
        if let (Some(_), true) = (path_prefix(&of.text), !args.is_empty()) {
            let mut args = args;
            let recv = self.value(args.remove(0));
            return self.method_on(Recv::Value(recv), name, vec![], args, hint, span);
        }
        if ty == Some(Type::Never) {
            return self.visit(args, span);
        }
        if self.names_type(&of.text) {
            self.error("C010", span, format!("{} has no \"{}\"", of.text, name.text));
        } else {
            let names = self.enum_names();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let hint = match self.funcs.contains_key(name.text.as_str()) || builtin(&name.text).is_some() {
                true => format!("write {}(...)", name.text),
                false => String::new(),
            };
            self.unknown("C010", &format!("no enum \"{}\"", of.text), &of.text, of.span, &names, &hint);
        }
        self.visit(args, span)
    }

    fn enum_names(&self) -> Vec<String> {
        self.types
            .iter()
            .filter(|(n, t)| !n.ends_with('!') && matches!(t, crate::Named::Done(Type::Enum(_))))
            .map(|(n, _)| n.to_string())
            .collect()
    }

    /// `len(xs)` is a method here, and other names may be typing mistakes.
    fn no_function(&mut self, name: &str, at: Span, args: &[ast::Expr], span: Span) {
        if self.binding.as_deref() == Some(name) {
            let msg = format!("no function \"{name}\": a lambda cannot call itself, write fn {name}(...) instead");
            self.errors.push(Diag::new("C010", at, msg));
            return;
        }
        if self.other_language(name, at, args, span) {
            return;
        }
        let is_method = builtins::ALL.iter().any(|b| {
            b.name.split_once('.').is_some_and(|(_, n)| n == name || builtins::SAME.iter().any(|(o, same)| *o == name && *same == n))
        });
        if let (true, Some(first)) = (is_method, args.first()) {
            let recv = self.as_receiver(without_name(first).span);
            let rest: Vec<&str> = args[1..].iter().map(|a| self.text(without_name(a).span)).collect();
            let text = format!("{recv}.{name}({})", rest.join(", "));
            self.errors.push(Diag::new("C010", at, format!("{name} is a method: write {text}")).fix(span, text));
            return;
        }
        let mut names: Vec<&str> = self.funcs.keys().chain(self.externs.keys()).copied().collect();
        names.extend(builtins::ALL.iter().map(|b| b.name).filter(|n| !n.contains('.') && !is_mathematics(name)));
        names.retain(|other| !other.ends_with('^') && mistaken(name, other));
        names.sort_unstable();
        let names: Vec<String> = names.into_iter().map(String::from).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let hint = if self.struct_names().iter().any(|n| n == name) { "a struct is written Name { field: value }" } else { "" };
        let near = closest(name, names.iter().copied()).is_none() && hint.is_empty();
        if near && self.any_enum_has(name) {
            // The message about names knows the full name of a variant.
            self.expr(&ast::Expr { kind: A::Name(name.to_string()), span: at }, None);
            return;
        }
        self.unknown("C010", &format!("no function \"{name}\""), name, at, &names, hint);
    }

    /// `range(3)`, `String(x)`, `exit(1)`: a name of another language. A name that is only close to it means something else.
    fn other_language(&mut self, name: &str, at: Span, args: &[ast::Expr], span: Span) -> bool {
        let texts: Vec<&str> = args.iter().map(|a| self.text(a.span)).collect();
        let fix = match (name, texts.as_slice()) {
            ("range", [end]) => Some(format!("0..{end}")),
            ("range", [from, to]) => Some(format!("{from}..{to}")),
            ("String", [value]) => Some(format!("str({value})")),
            ("sleep", [seconds]) => Some(format!("wait({seconds})")),
            _ => None,
        };
        if let Some(mut text) = fix {
            // `0..3.len()` would be `0..(3.len())`.
            let mut after = self.source[span.end as usize..].trim_start();
            while let Some(comment) = after.strip_prefix("//") {
                after = comment.split_once('\n').map_or("", |(_, rest)| rest).trim_start();
            }
            if name == "range" && after.starts_with(['.', '[', '?']) {
                text = format!("({text})");
            }
            self.errors.push(Diag::new("C010", at, format!("no function \"{name}\": write {text}")).fix(span, text));
            return true;
        }
        let Some(hint) = habits::function(name) else { return false };
        self.errors.push(Diag::new("C010", at, format!("no function \"{name}\": {hint}")));
        true
    }

    fn any_enum_has(&self, name: &str) -> bool {
        self.types.values().any(|t| matches!(t, crate::Named::Done(Type::Enum(e)) if e.variants.iter().any(|(n, _)| &**n == name)))
    }

    // ---- methods ----

    pub fn method(
        &mut self,
        recv: &ast::Expr,
        name: &Name,
        types: &[TypeExpr],
        args: &[ast::Expr],
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        if matches!(&recv.kind, A::Name(n) if n == "super") && self.peek("super").is_none() {
            return match self.above(name, span) {
                Some(word) => {
                    let this = ast::Expr { kind: A::Name("self".into()), span: recv.span };
                    self.method(&this, &word, types, args, hint, span)
                }
                None => {
                    args.iter().for_each(|a| drop(self.expr(a, None)));
                    bad(span)
                }
            };
        }
        // `Memory.open()`, as in C# and TypeScript
        if let Some(of) = self.type_before(recv) {
            return self.call_path(&of, name, args.iter().map(Arg::Ast).collect(), hint, span);
        }
        let root = |mut e: &ast::Expr| loop {
            match &e.kind {
                A::Field(inner, _) | A::TupleField(inner, _) | A::Index(inner, _) => e = inner,
                A::Name(n) => return n.clone(),
                _ => return String::new(),
            }
        };
        if let A::Name(module) = &recv.kind {
            let free = self.peek(module).is_none() && !self.consts.contains_key(module.as_str());
            if let Some(hint) = habits::of(module, &name.text).filter(|_| free) {
                let msg = format!("no name \"{module}\": {hint}");
                let mut diag = Diag::new("C010", recv.span, msg);
                if (module.as_str(), name.text.as_str(), args.len()) == ("console", "log", 1) {
                    diag = diag.fix(Span { start: recv.span.start, end: name.span.end }, "print");
                }
                self.errors.push(diag);
                args.iter().for_each(|a| drop(self.expr(a, None)));
                return bad(span);
            }
        }
        let written = recv;
        let root_name = root(recv);
        let changes = is_changing(&name.text) || self.table.changing.contains(name.text.split('^').next().unwrap_or(""));
        let place = changes && is_place(recv) && self.peek(&root_name).is_some();
        let spot = if place { self.spot(recv) } else { None };
        let recv = match spot {
            Some(spot) => Recv::Place(spot),
            None => Recv::Value(self.expr(recv, wants_json(&name.text).then_some(&Type::Json))),
        };
        let types = types.iter().map(|t| self.type_of(t, true)).collect();
        if let (Some(inside), A::Name(this)) = (self.inside, &written.kind) {
            // A method does the same for every class that has it, so `self.f()` cannot mean a method that only some of them have.
            let ty = self.shallow(recv.ty());
            if let Some(class) = self.class_of(&ty).filter(|c| this == "self" && *c != inside) {
                if !self.classes.has(inside, &name.text) && self.classes.has(class, &name.text) {
                    let msg = format!(
                        "{} is a method or field of {class} only, and {inside} says this text for all that extend it: give {inside} one, or write the function without self.",
                        name.text
                    );
                    self.error("C021", name.span, msg);
                }
            }
        }
        self.method_on(recv, name, types, args.iter().map(Arg::Ast).collect(), hint, span)
    }

    /// `super.price` of a method: the name under which this object has the one above the class of the text
    fn above(&mut self, name: &Name, span: Span) -> Option<Name> {
        let classes = self.classes;
        let this = self.peek("self").map(|l| l.ty.clone());
        let (Some(inside), Some(this)) = (self.inside, this) else {
            self.error("C010", span, "super is for the methods of a class that extends another one");
            return None;
        };
        let Some(parent) = classes.get(inside).and_then(|c| c.parent.as_deref()) else {
            self.error("C021", span, format!("{inside} extends no class, so there is nothing above its {}", name.text));
            return None;
        };
        let get = |cx: &Self, of: &str, word: &str| cx.table.methods.get(&(of.to_string(), word.to_string())).copied();
        let found = get(self, parent, &name.text).filter(|i| self.sigs[*i as usize].receiver != Receiver::None);
        let Some((found, by)) = found.and_then(|i| Some((i, classes.inside(i as usize)?))) else {
            self.error("C021", name.span, format!("no class above {inside} has a method \"{}\"", name.text));
            return None;
        };
        if self.bare.contains(&found) {
            self.error("C021", name.span, format!("{} has no body in {by}, so there is nothing for super to run", name.text));
            return None;
        }
        let this = self.shallow(&this);
        let class = self.class_of(&this)?;
        let mine = get(self, class, &name.text).and_then(|i| classes.inside(i as usize));
        let text = if mine == Some(by) { name.text.clone() } else { format!("{}^{by}", name.text) };
        Some(Name { text, span: name.span })
    }

    pub fn has_method(&self, ty: &Type, name: &str) -> bool {
        method_of(prefix(ty), name, 0).is_some()
    }

    pub fn method_on(&mut self, recv: Recv, name: &Name, types: Vec<Type>, args: Vec<Arg>, hint: Option<&Type>, span: Span) -> Expr {
        let ty = self.known(recv.ty());
        let word = name.text.as_str();
        if ty == Type::Never {
            // Either its error was reported, or it never gives a value and stays in its place.
            self.visit(args, span);
            return recv.read();
        }
        let own = self.funcs.get(word).copied();
        if let Type::Var(_) = ty {
            let dotted = builtins::ALL.iter().any(|b| b.name.split_once('.').is_some_and(|(_, n)| n == word));
            let known = dotted
                || builtins::SAME.iter().any(|(o, _)| *o == word)
                || matches!(word, "unwrap" | "expect")
                || builtins::NOTHING.contains(&word);
            if known || self.table.words.contains(word) || own.is_none() && builtin(word).is_none() {
                let args = args.into_iter().map(|a| self.value(a)).collect();
                let ty = self.fresh();
                return self.later(Job::Method { recv, name: name.clone(), types, args }, ty, span);
            }
        }
        if let Some(method) = self.method_of(&ty, word) {
            if self.private_use(&ty, word, name.span) {
                return self.visit(args, span);
            }
            return self.call_method(method, recv, args, types, hint, span);
        }
        if let Some(id) = method_of(prefix(&ty), word, args.len()) {
            let mut args = args;
            if signature(id).params.len() == args.len() + 2 {
                let nowhere = Span { start: span.end, end: span.end };
                // The parameters of SQL, or the angle of a sprite
                let left = match builtins::ALL[id as usize].name {
                    "window.sprite" => cst(Value::Float(0.0), Type::Float, nowhere),
                    _ => crate::typing::unit(nowhere),
                };
                args.push(Arg::Done(left));
            }
            return self.call_builtin(id, Some(recv), args, types, hint, span);
        }
        if own.is_none() && args.is_empty() && builtins::NOTHING.contains(&word) {
            return self.nothing(recv.read(), &ty, word, types, hint, span);
        }
        match (word, args.len()) {
            // Without a value there is nothing to unwrap: what fails in a builtin has already stopped the program.
            ("unwrap", 0) | ("expect", 1) if own.is_none() => {
                self.visit(args, span);
                return self.propagate(recv.read(), false, span);
            }
            // The parser leaves these to the checker when some type of the program has a method with that name.
            ("into", 0) if own.is_none() => return recv.read(),
            ("to_string", 0) if own.is_none() => {
                self.want(Want::Show, &ty, span);
                return ex(ExprKind::Interp(vec![Part::Value(recv.read(), None)]), Type::Str, span);
            }
            _ => {}
        }
        if let (Type::Own(_), "float", 0, true) = (&ty, word, args.len(), is_number(&ty)) {
            return self.coerce(recv.read(), &Type::Float);
        }
        if let (Type::Int, Some(id)) = (&ty, method_of("float", word, args.len())) {
            let e = self.coerce(recv.read(), &Type::Float);
            return self.call_builtin(id, Some(Recv::Value(e)), args, types, hint, span);
        }
        let as_data = match &ty {
            Type::Record(_) => matches!(word, "to" | "keys" | "has" | "get"),
            _ => word == "to",
        };
        if let (true, Some(id)) = (as_data && own.is_none(), method_of("json", word, args.len())) {
            let e = self.coerce(recv.read(), &Type::Json);
            return self.call_builtin(id, Some(Recv::Value(e)), args, types, hint, span);
        }
        let mut all = Vec::with_capacity(args.len() + 1);
        if let Some(index) = own {
            all.push(Arg::Done(recv.read()));
            all.extend(args);
            return self.call_func(index, all, types, hint, span);
        }
        if let Some(&index) = self.externs.get(word) {
            all.push(Arg::Done(recv.read()));
            all.extend(args);
            return self.call_extern(index, all, span);
        }
        let plain = builtin(word).filter(|_| !word.contains('.'));
        // Also a name of another language, such as reduce for fold
        let same = builtins::SAME.iter().find(|(other, _)| *other == word).map_or(word, |(_, same)| same);
        let method = [word, same].iter().find_map(|name| dotted(prefix(&ty), name));
        // `s.read()` of a connection has forgotten its number, and `listener.read(1)` does not exist: neither reads a file.
        let takes = |id: u16| method.is_none() && signature(id).params.first() != Some(&Type::Str);
        let plain = plain.filter(|&id| !matches!(ty, Type::Open(_)) || takes(id));
        // `xs.window(2)` does not open a window, and `value.get()` of an Option asks nobody.
        let plain = plain.filter(|&id| signature(id).params.first().is_none_or(|first| may_take(first, &ty)));
        let fits = |id: u16| signature(id).params.len() == args.len() + 1;
        // Where another language has a name of its own, what it means is said, and not how many arguments something else takes.
        let meant = habits::method(&ty, word, args.len()).is_some();
        let plain = plain.filter(|&id| !meant || fits(id));
        // `xs.max(0)` is not the larger one of a list and a number.
        let number = |a: &Arg| matches!(a, Arg::Ast(ast::Expr { kind: A::Int(_) | A::Float(_), .. }));
        let plain = plain.filter(|_| !(matches!(ty, Type::List(_)) && matches!(word, "min" | "max") && args.iter().any(number)));
        if let (Some(id), true) = (plain, method.is_none() || plain.is_some_and(fits)) {
            all.push(Arg::Done(recv.read()));
            all.extend(args);
            return self.call_builtin(id, None, all, types, hint, span);
        }
        if let Some(id) = method.filter(|_| !meant) {
            self.wrong_count(id, true, &args, name.span);
        } else {
            self.no_method(&recv, &ty, name, &args, span);
        }
        self.visit(args, span)
    }

    /// `.iter()`, `.collect()`, `.clone()`: only a few of them do something here.
    fn nothing(&mut self, e: Expr, ty: &Type, word: &str, types: Vec<Type>, hint: Option<&Type>, span: Span) -> Expr {
        let call = |cx: &mut Self, name: &str, e: Expr, more: Vec<Arg>| match builtin(name) {
            Some(id) => cx.call_builtin(id, Some(Recv::Value(e)), more, vec![], None, span),
            None => bad(span),
        };
        if let (Type::Map(..), "iter" | "into_iter" | "iter_mut") = (ty, word) {
            return call(self, "map.pairs", e, vec![]);
        }
        if word == "collect" {
            let want = types.into_iter().next().or(hint.cloned()).map(|t| self.shallow(&t));
            match (&want, ty) {
                (Some(Type::Map(..)), Type::List(_)) => call(self, "list.to_map", e, vec![]),
                (Some(Type::Str), Type::List(_)) => {
                    let empty = crate::typing::cst(Value::str(""), Type::Str, span);
                    call(self, "list.join", e, vec![Arg::Done(empty)])
                }
                (Some(want @ Type::List(_)), Type::List(_) | Type::Range) => self.coerce(e, want),
                (_, Type::Range) => self.coerce(e, &list(Type::Int)),
                _ => e,
            }
        } else if let (Type::Range, "to_vec" | "to_owned") = (ty, word) {
            self.coerce(e, &list(Type::Int))
        } else {
            e
        }
    }

    fn wrong_count(&mut self, id: u16, method: bool, args: &[Arg], span: Span) {
        let b = &builtins::ALL[id as usize];
        let sig = signature(id);
        let skip = usize::from(method);
        let params: Vec<String> = sig.params.iter().skip(skip).map(Type::to_string).collect();
        let name = if method { format!(".{}", b.name.rsplit('.').next().unwrap_or(b.name)) } else { b.name.to_string() };
        let hint = match b.name {
            "list.sort" => ": use .sort_by(|x| key) to sort by something, and .rev() for the other direction",
            "list.fold" => ": .fold(0, |sum, x| sum + x)",
            "min" | "max" => ": the smallest of a list is xs.min()",
            "exec" | "try_exec" => ": exec(\"git\", [\"status\"])",
            "request" => ": request(\"PUT\", url, body, {\"content-type\": \"application/json\"})",
            "print" => ": print(f\"{a} {b}\")",
            "str.trim" => ": .strip_prefix(...) and .strip_suffix(...) take a text",
            "float.round" => ": x.fixed(2) gives a text with 2 decimals",
            _ => "",
        };
        self.error(
            "C022",
            span,
            format!("{name} takes {} ({}), found {}{hint}", count(params.len(), "argument"), params.join(", "), args.len()),
        );
    }

    fn no_method(&mut self, recv: &Recv, ty: &Type, name: &Name, args: &[Arg], span: Span) {
        let word = name.text.as_str();
        let shown = self.full(ty);
        let mut diag = Diag::new("C021", name.span, format!("{shown} has no method \"{word}\""));
        let at = recv.span().end;
        let insert = |text: &str| Fix { span: Span { start: at, end: at }, text: text.to_string() };
        let on = |prefix: &str| method_of(prefix, word, args.len()).is_some();
        let after = is_postfix(self.text(recv.span()));
        let inner = match ty {
            Type::Option(t) | Type::Result(t, _) => Some(self.shallow(t)),
            _ => None,
        };
        let field = match ty {
            Type::Record(shape) => shape.index(word).map(|i| self.shallow(&shape.fields[i].1)),
            _ => None,
        };
        if let Some(field) = field {
            if let Type::Fn(..) = field {
                diag.msg = format!("{word} is a field with a function: write (x.{word})(...)");
            } else {
                diag.msg = format!("{word} is a field of {shown}: write it without ()");
                diag.fix = Some(Fix { span: Span { start: name.span.start, end: span.end }, text: word.to_string() });
            }
        } else if let Some(inner) = inner.filter(|t| method_of(prefix(t), word, args.len()).is_some() || matches!(t, Type::Json)) {
            let inner = self.full(&inner);
            diag.msg.push_str(&format!(": take the {inner} out first with ?"));
            diag.fix = Some(insert("?"));
        } else if let Some((hint, same)) = habits::method(ty, word, args.len()).filter(|_| {
            // A function of the program with almost this name is meant before anything of another language.
            let own = self.funcs.iter().filter(|(_, i)| self.sigs[**i as usize].params.first().is_some_and(|(_, t)| t == &shown));
            closest(word, own.map(|(n, _)| *n)).is_none()
        }) {
            match same {
                Some(same) => {
                    diag.msg.push_str(&format!(", write .{same}()"));
                    if method_of(prefix(ty), same, args.len()).is_some_and(|id| shapes_fit(id, args)) {
                        diag.fix = Some(Fix { span: name.span, text: same.to_string() });
                    }
                }
                None => diag.msg.push_str(&format!(": {hint}")),
            }
        } else if *ty == Type::Json && word.starts_with("is_") {
            diag.msg.push_str(": match try { j.keys() } is Ok for an object, and .list(), .str() and .int() tell the others");
        } else if *ty == Type::Json && on("list") {
            diag.msg.push_str(": write .list() before it");
            diag.fix = works_after("list", word, args).then(|| insert(".list()"));
        } else if *ty == Type::Json && on("str") {
            diag.msg.push_str(": write .str() before it");
            diag.fix = Some(insert(".str()"));
        } else if matches!(ty, Type::Map(..)) && on("list") {
            diag.msg.push_str(": write .pairs() before it, and |(k, v)| for its items");
            diag.fix = works_after("list", word, args).then(|| insert(".pairs()"));
        } else if matches!(ty, Type::Map(..)) && word == "entry" {
            diag.msg.push_str(": write m[k] = m.get(k).or(first) + more, or make the lists with xs.group_by(|x| key)");
        } else if (ty, word) == (&Type::Str, "parse") {
            diag.msg.push_str(": use .int() or .float(), which stop the program when it is not a number");
        } else if matches!(ty, Type::Int | Type::Float) && word == "atan" && args.is_empty() {
            diag.msg.push_str(": write x.atan2(1.0)");
            diag.fix = Some(Fix { span: Span { start: name.span.start, end: span.end }, text: "atan2(1.0)".into() });
        } else if matches!(ty, Type::Int | Type::Float) && word == "log" {
            diag.msg.push_str(": write x.ln(), x.log2() or x.log10(), and x.ln() / b.ln() for another base");
        } else if *ty == Type::Int && word == "wrapping_sub" {
            diag.msg.push_str(": write x.wrapping_add(-y)");
        } else if matches!(ty, Type::Int | Type::Float) && matches!(word, "to_be_bytes" | "to_le_bytes") {
            diag.msg.push_str(&format!(": write x.bytes_{}(size)", &word[3..5]));
        } else if on("result") || on("option") || matches!(word, "map_err" | "unwrap_or_else" | "unwrap_or_default" | "is_ok" | "is_err") {
            diag.msg.push_str(match ty {
                Type::Option(_) | Type::Result(..) => ": use .or(value) or match",
                _ => ": it is not an Option or a Result. What fails stops the program; try { ... } gives a Result",
            });
        } else {
            let is_own = |p: &str| p == prefix(ty) || (p == open::SHARED && matches!(ty, Type::Open(kind) if !kind.is_data()));
            let own = builtins::ALL.iter().filter_map(|b| b.name.split_once('.')).filter(|(p, _)| is_own(p)).map(|(_, n)| n);
            // Not there either, and the names that look like them mean something else.
            let bits = word == "bit_count" || word.starts_with("wrapping_");
            let known = matches!(ty, Type::Int | Type::Float) && (bits || is_mathematics(word));
            let mut names: Vec<&str> = own.filter(|_| !known).collect();
            let methods = self.method_names(ty);
            names.extend(methods.iter().map(String::as_str));
            names.extend(
                self.funcs
                    .iter()
                    .filter(|(n, i)| {
                        let params = &self.sigs[**i as usize].params;
                        params.first().is_some_and(|(_, t)| t == &shown) && mistaken(word, n)
                    })
                    .map(|(n, _)| *n),
            );
            if let Some(near) = closest(word, names.iter().copied()) {
                diag.msg.push_str(&format!(", did you mean \"{near}\"?"));
                // Only what takes these arguments is a repair: `s.charAt(0)` is not `s.chars(0)`.
                let program = self.funcs.get(near).copied().or_else(|| self.method_of_program(ty, near));
                let own = program.map(|i| self.sigs[i as usize].params.len() == args.len() + 1);
                if own.unwrap_or_else(|| method_of(prefix(ty), near, args.len()).is_some_and(|id| shapes_fit(id, args))) {
                    diag.fix = Some(Fix { span: name.span, text: near.to_string() });
                }
            } else if matches!(ty, Type::Shared(_)) {
                diag.msg.push_str(&format!(": it has {}, and .get() gives what is inside", names.join(", ")));
            } else if word == "set" {
                diag.msg.push_str(": write x[i] = value");
            } else if let Type::Own(own) = ty {
                diag.msg.push_str(&format!(": {} can be any type, so write the type, or take what is needed as a function", own.name));
            } else if prefix(ty).is_empty() && !names.is_empty() {
                diag.msg.push_str(&format!(": functions for it are {}", names.join(", ")));
            } else if let Some(other) = ["str", "list", "map", "int", "float", "bytes"].into_iter().find(|p| on(p)) {
                let other = match other {
                    "str" => "Str",
                    "list" => "lists",
                    "map" => "maps",
                    "int" => "Int",
                    "float" => "Float",
                    _ => "Bytes",
                };
                diag.msg.push_str(&format!(": it is one of {other}"));
            }
        }
        if diag.fix.as_ref().is_some_and(|f| f.span.start == at && f.span.end == at) && !after {
            diag.fix = None;
        }
        self.errors.push(diag);
    }

    // ---- builtins ----

    /// The signature with new open types for its letters: parameters, result, and what each letter became.
    pub fn instance(&mut self, id: u16) -> (Vec<Type>, Type, Vec<(char, Type)>) {
        let sig = signature(id);
        let mut letters: Vec<(char, Type)> = vec![];
        let params = sig.params.iter().map(|t| self.replaced(t, &mut letters)).collect();
        let result = self.replaced(&sig.result, &mut letters);
        (params, result, letters)
    }

    fn replaced(&mut self, ty: &Type, letters: &mut Vec<(char, Type)>) -> Type {
        let mut go = |t: &Type| Box::new(self.replaced(t, letters));
        match ty {
            Type::Param(c) => match letters.iter().find(|(l, _)| l == c) {
                Some((_, t)) => t.clone(),
                None => {
                    let t = self.fresh();
                    letters.push((*c, t.clone()));
                    t
                }
            },
            Type::List(t) => Type::List(go(t)),
            Type::Option(t) => Type::Option(go(t)),
            Type::Shared(t) => Type::Shared(go(t)),
            Type::Map(k, v) => Type::Map(go(k), go(v)),
            Type::Result(t, e) => Type::Result(go(t), go(e)),
            Type::Tuple(items) => Type::Tuple(items.iter().map(|t| *go(t)).collect()),
            Type::Fn(params, r) => Type::Fn(params.iter().map(|t| *go(t)).collect(), go(r)),
            other => other.clone(),
        }
    }

    pub fn call_builtin(&mut self, id: u16, recv: Option<Recv>, args: Vec<Arg>, types: Vec<Type>, hint: Option<&Type>, span: Span) -> Expr {
        let b = &builtins::ALL[id as usize];
        let sig = signature(id);
        let skip = usize::from(recv.is_some());
        if sig.params.len() != args.len() + skip {
            self.wrong_count(id, false, &args, span);
            return self.visit(args, span);
        }
        let (params, result, letters) = self.instance(id);
        let letter = |c: char| letters.iter().find(|(l, _)| *l == c).map_or(Type::Never, |(_, t)| t.clone());

        if let ("list.sort_by" | "list.min_by" | "list.max_by", Some(Arg::Ast(f))) = (b.name, args.first()) {
            if matches!(&f.kind, A::Lambda { params, .. } if params.len() == 2) {
                let word = &b.name[5..];
                self.error("C022", f.span, format!(".{word} takes a function that gives the key of one item, as in .{word}(|r| -r.size)"));
                return bad(span);
            }
        }

        // What the receiver says comes first, then what was written, then what the place expects.
        let mut change = None;
        let mut done: Vec<Option<Expr>> = params.iter().map(|_| None).collect();
        if let Some(recv) = recv {
            if sig.changes {
                match recv {
                    Recv::Place(spot) => {
                        let at = spot.span;
                        let shown = self.full(&spot.ty);
                        if shown == Type::Range {
                            self.error("C023", at, "a Range cannot change: make it a list with .collect() where it begins");
                            return self.visit(args, span);
                        }
                        self.unify(&spot.ty, &params[0]);
                        if let Some(problem) = &spot.problem {
                            self.problem(problem.clone());
                        }
                        change = Some(spot);
                    }
                    Recv::Value(e) => {
                        let word = b.name.rsplit('.').next().unwrap_or(b.name);
                        self.error(
                            "C030",
                            e.span,
                            format!(".{word}() changes a variable, and this is only a value: put it in a let mut first"),
                        );
                        return self.visit(args, span);
                    }
                }
            } else {
                let e = recv.read();
                done[0] = Some(self.coerce(e, &params[0]));
            }
        }
        let asked = result_letters(&sig.result);
        self.written(b.name, &types, &asked, &letters, &result, span);
        let reads = of_rows(b.name) || matches!(b.name, "str.json" | "str.yaml" | "str.toml" | "str.jsonl" | "json.to" | "str.csv");
        // Json holds any value, so it says something only about what is read as Json, or about the items of a list.
        let vague = !reads && hint == Some(&Type::Json);
        if let Some(hint) = hint.filter(|_| !vague) {
            self.suggest(&result, hint);
        }
        if reads {
            let t = letter('T');
            if let Type::Var(v) = self.shallow(&t) {
                let row = Type::Map(Box::new(Type::Str), Box::new(Type::Str));
                self.set_default(v, if b.name == "str.csv" { row } else { Type::Json });
            }
        }

        let (mut now, mut functions): (Vec<_>, Vec<_>) =
            args.into_iter().enumerate().map(|(i, a)| (i + skip, a)).partition(|(i, _)| !matches!(params[*i], Type::Fn(..)));
        if let "min" | "max" = b.name {
            let (at, values): (Vec<usize>, Vec<Expr>) = now.drain(..).map(|(i, a)| (i, self.value(a))).unzip();
            let (values, _) = self.pair(values);
            now = at.into_iter().zip(values.into_iter().map(Arg::Done)).collect();
        }
        now.append(&mut functions);
        let (uses, calls) = (self.f.touch.uses.len(), self.f.touch.calls.len());
        for (i, arg) in now {
            let json = wants_json(b.name) && i == 0;
            done[i] = Some(match arg {
                // Literals with values of several types are fine for JSON.
                Arg::Ast(e) if json => {
                    let e = self.expr(e, Some(&Type::Json));
                    self.coerce(e, &params[i])
                }
                arg => self.arg(arg, &params[i]),
            });
        }
        let mut args: Vec<Expr> = done.into_iter().flatten().collect();
        if b.name == "list.par_map" {
            if let Some(at) = self.f.touch.uses[uses..].iter().find(|u| u.effect == Effect::Lib).map(|u| u.span) {
                self.no_library(at, "this calls a library inside of par_map");
            }
            let calls: Vec<(u32, Span)> = self.f.touch.calls[calls..].iter().map(|i| (*i, span)).collect();
            self.f.touch.several.extend(calls);
        }
        self.constraints(b.name, &letter, span);
        if builtins::may_lack_last(b.name) && b.name.starts_with("db.") {
            // The second argument of `db.call` is a name.
            if b.name != "db.call" {
                // `COLUMNS + " where id = @id"` is as sure as one text, and costs nothing when the program runs.
                if let Some(text) = args.get(1).filter(|a| matches!(a.kind, ExprKind::Binary(..))).and_then(crate::sql::constant) {
                    args[1].kind = ExprKind::Const(Value::str(text));
                }
                self.sql(b.name, &args);
            }
            let want = if b.name == "db.run" { Want::ManyParams } else { Want::Params };
            self.want(want, &letter('P'), span);
        }
        if let Some((at, word)) = Word::of(b.name) {
            // Any other text is looked at when the program runs.
            if let Some(Expr { kind: ExprKind::Const(Value::Str(text)), span, .. }) = args.get(at) {
                if !word.is(text) {
                    let (msg, near) = word.wrong(text);
                    let diag = Diag::new("C010", *span, msg);
                    self.errors.push(match near {
                        Some(near) if self.text(*span).starts_with('"') => diag.fix(*span, format!("{near:?}")),
                        _ => diag,
                    });
                }
            }
        }
        if matches!(b.name, "web_use" | "web_tick") {
            let in_test = self.f.frames.first().is_some_and(|frame| frame.kind == Kind::Test);
            let used = args.first().filter(|_| b.name == "web_use").map(|value| value.ty.clone());
            if used.is_some() || b.name == "web_tick" {
                self.f.replaced.push((used, span, in_test));
            }
        }
        if b.effect != Effect::None || matches!(b.name, "web_serve" | "web_ask" | "web_tick" | "mistakes") || b.name.starts_with("shared") {
            for scope in effects::scopes(b.name, &args) {
                self.use_effect(effects::Use { effect: scope.0, scope: scope.1, span, lent: false });
            }
        }
        let types = asked.iter().map(|c| letter(*c)).collect();
        ex(ExprKind::Builtin { id, types, change: change.map(Spot::place), args }, result, span)
    }

    /// The types in `text.json::<Row>()`.
    fn written(&mut self, name: &str, types: &[Type], asked: &[char], letters: &[(char, Type)], result: &Type, span: Span) {
        if types.is_empty() {
            return;
        }
        // In Rust, `sum::<i64>()` and `collect::<Vec<_>>()` name the whole result.
        if let ([ty], false) =
            (types, matches!(name, "str.json" | "str.jsonl" | "str.yaml" | "str.toml" | "str.csv" | "json.to") || of_rows(name))
        {
            if !self.try_unify(ty, result) {
                let (ty, result) = (self.full(ty), self.full(result));
                self.error("C023", span, format!("this gives {result}, not {ty}"));
            }
            return;
        }
        if types.len() != asked.len() {
            self.error("C022", span, format!("this takes {}, found {}", count(asked.len(), "type"), types.len()));
            return;
        }
        for (c, ty) in asked.iter().zip(types) {
            // A row of CSV is never a list, so `csv::<[Row]>()` can only mean `csv::<Row>()`.
            let ty = match (name, self.shallow(ty)) {
                ("str.csv" | "db.query" | "db.call", Type::List(row)) => *row,
                ("db.one" | "cursor.next", Type::Option(row)) => *row,
                (_, ty) => ty,
            };
            if let Some((_, open)) = letters.iter().find(|(l, _)| l == c) {
                self.unify(open, &ty);
            }
        }
    }

    /// Fills in what is still open in a result with what the place expects. Nothing else is touched: the value may still be converted.
    fn suggest(&mut self, result: &Type, hint: &Type) {
        let (result, hint) = (self.shallow(result), self.shallow(hint));
        match (&result, &hint) {
            (_, Type::Var(_) | Type::Never) => {}
            (Type::Var(_), _) => {
                self.unify(&result, &hint);
            }
            (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => self.suggest(a, b),
            (Type::Map(a, b), Type::Map(c, d)) | (Type::Result(a, b), Type::Result(c, d)) => {
                self.suggest(a, c);
                self.suggest(b, d);
            }
            (Type::Tuple(a), Type::Tuple(b)) if a.len() == b.len() => a.iter().zip(b).for_each(|(a, b)| self.suggest(a, b)),
            (Type::Record(a), Type::Record(b)) if a.name.is_some() && a.name == b.name => {
                a.args.iter().zip(&b.args).for_each(|(a, b)| self.suggest(a, b));
            }
            (Type::Enum(a), Type::Enum(b)) if a.name == b.name => {
                a.args.iter().zip(&b.args).for_each(|(a, b)| self.suggest(a, b));
            }
            _ => {}
        }
    }

    fn constraints(&mut self, name: &str, letter: &dyn Fn(char) -> Type, span: Span) {
        let want = match name {
            "list.sum" => (Want::Number, 'T'),
            "min" | "max" | "list.min" | "list.max" | "list.sort" => (Want::Ordered, 'T'),
            "list.sort_by" | "list.min_by" | "list.max_by" => (Want::Ordered, 'U'),
            "list.group_by" | "list.to_map" => (Want::Key, 'K'),
            "list.contains" | "list.index_of" | "list.unique" => (Want::Same, 'T'),
            "print" | "str" => (Want::Show, 'T'),
            "to_json" | "to_json_pretty" | "to_yaml" | "jwt_sign" => (Want::Data, 'T'),
            "http_json" => (Want::Told, 'T'),
            "shared" => (Want::Kept, 'T'),
            "tcp.write" | "udp.send_to" | "udp.reply" | "web_ask" => (Want::Sent, 'T'),
            "form" => (Want::Fields, 'T'),
            "html.value" => (Want::Content, 'T'),
            "html.part" | "html.url" | "html.url_part" | "html.css" => (Want::Inline, 'T'),
            "html.attr" | "html.attr_url" | "html.attr_css" => (Want::Attribute, 'T'),
            "html.data" => (Want::Data, 'T'),
            "list.csv" => (Want::Row, 'T'),
            "str.csv" => (Want::ReadRow, 'T'),
            "str.json" | "str.jsonl" | "str.yaml" | "str.toml" | "json.to" => (Want::Read, 'T'),
            "db.query" | "db.one" | "db.call" | "cursor.next" => (Want::DbRow, 'T'),
            "db.many" => (Want::DbRows, 'T'),
            "db.insert" | "db.update" => (Want::ManyParams, 'P'),
            _ => return,
        };
        self.want(want.0, &letter(want.1), span);
    }
}

/// The builtins whose type is that of rows of a database.
fn of_rows(name: &str) -> bool {
    matches!(name, "db.query" | "db.one" | "db.many" | "db.call" | "cursor.next")
}

/// The builtins that write any value as data.
fn wants_json(name: &str) -> bool {
    matches!(name, "to_json" | "to_json_pretty" | "to_yaml" | "jwt_sign")
}

fn path_prefix(name: &str) -> Option<&'static str> {
    Some(match crate::typing::plain_type(name) {
        Some(ty) if ty != Type::Bool => prefix(&ty),
        _ => match name {
            "Vec" | "List" => "list",
            "HashMap" | "BTreeMap" | "Map" => "map",
            "Option" => "option",
            "Result" => "result",
            _ => return None,
        },
    })
}

/// The letters of a result, in the order in which they are first there.
fn result_letters(ty: &Type) -> Vec<char> {
    fn walk(ty: &Type, out: &mut Vec<char>) {
        match ty {
            Type::Param(c) if !out.contains(c) => out.push(*c),
            Type::List(t) | Type::Option(t) | Type::Shared(t) => walk(t, out),
            Type::Map(a, b) | Type::Result(a, b) => {
                walk(a, out);
                walk(b, out);
            }
            Type::Tuple(items) => items.iter().for_each(|t| walk(t, out)),
            Type::Fn(params, r) => {
                params.iter().for_each(|t| walk(t, out));
                walk(r, out);
            }
            _ => {}
        }
    }
    let mut out = vec![];
    walk(ty, &mut out);
    out
}

/// `2` of the argument `size: 2`
fn without_name(arg: &ast::Expr) -> &ast::Expr {
    if let A::Named(_, value) = &arg.kind {
        value
    } else {
        arg
    }
}
