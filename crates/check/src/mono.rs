//! One function for each use of a generic function with other types. After this no type parameter is left, so nothing behind the checker
//! knows that there were any.
use crate::classes::Classes;
use crate::generics::{retyped, Use, GENERIC};
use crate::methods::{case, looks, widened, Found, Resolver, WIDEN};
use crate::wants::{holds, Want};
use crate::Sig;
use std::collections::HashMap;
use std::sync::Arc;
use tanda_core::ast::Receiver;
use tanda_core::hir::{Expr, ExprKind, Func, Lambda, SlotInfo};
use tanda_core::types::Own;
use tanda_core::{Diag, Span, Type};

/// A program with more is one that never ends making functions, or one that nobody wants to wait for.
const MOST: usize = 10_000;
/// Types with more parts are those of a function that calls itself with a larger type each time.
const LARGEST: usize = 500;
/// A type with more parts in all, counted as often as they stand in it, is too much work to look up and to fill in.
const WHOLE: usize = 100_000;

/// What a function compares or shows, by its number: a function cannot be either.
pub type Plain = HashMap<u32, Vec<(Arc<str>, Want)>>;

pub struct Made {
    pub funcs: Vec<Func>,
    pub generics: Vec<Func>,
    /// The new number of each function of the program. Generic ones have none.
    pub numbers: Vec<Option<u32>>,
}

struct Mono<'a> {
    sigs: &'a [Sig],
    uses: &'a [Use],
    plain: &'a Plain,
    resolver: &'a Resolver,
    classes: &'a Classes,
    all: Vec<Func>,
    numbers: Vec<Option<u32>>,
    out: Vec<Option<Func>>,
    done: HashMap<(u32, Vec<Type>), u32>,
    /// The function to make, its types, its new number, and the call in a function without type parameters that needs it
    queue: Vec<(u32, Vec<Type>, u32, Span)>,
    errors: Vec<Diag>,
    /// How many slots the function has that is being filled in
    slots: u32,
}

/// Where a tree is: what stands for its type parameters, and the call that is to blame for it
struct At<'t> {
    own: &'t [Arc<Own>],
    types: &'t [Type],
    from: Option<Span>,
}

impl At<'_> {
    fn ty(&self, ty: &mut Type) {
        if ty.is_generic() {
            *ty = ty.with(self.own, self.types);
        }
    }
}

/// `rest` are the program itself and its tests.
pub fn make(
    sigs: &[Sig],
    uses: &[Use],
    plain: &Plain,
    (resolver, classes): (&Resolver, &Classes),
    all: Vec<Func>,
    rest: Vec<&mut Func>,
) -> Result<Made, Vec<Diag>> {
    let mut count = 0;
    let numbers = sigs.iter().map(|sig| {
        sig.generics.is_empty().then(|| {
            count += 1;
            count - 1
        })
    });
    let numbers: Vec<Option<u32>> = numbers.collect();
    if count as usize == sigs.len() {
        return Ok(Made { funcs: all, generics: vec![], numbers });
    }
    let out = (0..count).map(|_| None).collect();
    let mut m =
        Mono { sigs, uses, plain, resolver, classes, slots: 0, all, numbers, out, done: HashMap::new(), queue: vec![], errors: vec![] };
    let nothing = At { own: &[], types: &[], from: None };
    for func in rest {
        m.func(func, &nothing);
    }
    for i in 0..m.all.len() {
        if let Some(number) = m.numbers[i] {
            let mut func = m.all[i].clone();
            m.func(&mut func, &nothing);
            m.out[number as usize] = Some(func);
        }
    }
    while let Some((index, types, number, from)) = m.queue.pop() {
        let sig = &m.sigs[index as usize];
        let at = At { own: &sig.generics, types: &types, from: Some(from) };
        let mut func = m.all[index as usize].clone();
        let names: Vec<String> = types.iter().map(Type::to_string).collect();
        func.name = format!("{}<{}>", func.name, names.join(", "));
        if let (Some((face, _, outer)), Some(Type::Enum(of))) = (&sig.face, types.first()) {
            if of.interface {
                func.types.iter_mut().chain([&mut func.result]).for_each(|t| at.ty(t));
                let changes = sig.receiver == Receiver::Change;
                let has = |ty: &Type, face: &str, args: &[Type]| resolver.has(ty, face, args);
                looks(&mut func, face, &types, &has, *outer, changes, &mut |types| m.instance(index, types, from));
                m.out[number as usize] = Some(func);
                continue;
            }
        }
        m.func(&mut func, &at);
        m.out[number as usize] = Some(func);
    }
    if !m.errors.is_empty() {
        return Err(m.errors);
    }
    let bare = |f: &Func| matches!(&f.body.kind, ExprKind::While(..)) && f.body.ty == Type::Never;
    let generics = m.all.into_iter().zip(&m.numbers).filter(|(f, n)| n.is_none() && !bare(f)).map(|(f, _)| f).collect();
    Ok(Made { funcs: m.out.into_iter().flatten().collect(), generics, numbers: m.numbers })
}

impl Mono<'_> {
    /// The new number of a function that is called
    fn number(&mut self, index: u32, at: &At) -> u32 {
        if index & GENERIC == 0 {
            return self.numbers[index as usize].unwrap_or(0);
        }
        let Use { func, types, span } = &self.uses[(index & !GENERIC) as usize];
        let types: Vec<Type> = types.iter().map(|t| t.with(at.own, at.types)).collect();
        self.instance(*func, types, at.from.unwrap_or(*span))
    }

    fn instance(&mut self, func: u32, types: Vec<Type>, from: Span) -> u32 {
        let sig = &self.sigs[func as usize];
        let (func, types) = match &sig.face {
            Some((_, word, outer)) => match self.resolver.find(word, *outer, func, &types) {
                Found::Plain(func, types) => (func, types),
                Found::Look => (func, types),
            },
            None => (func, types),
        };
        let sig = &self.sigs[func as usize];
        if sig.generics.is_empty() {
            return self.numbers[func as usize].unwrap_or(0);
        }
        // Before the type is looked up: that walks through all of it too.
        let grown = types.iter().map(|t| size(t, false, LARGEST)).max().unwrap_or(0);
        let huge = types.iter().any(|t| size(t, true, WHOLE) > WHOLE);
        let key = (func, types);
        if let Some(number) = self.done.get(&key) {
            return *number;
        }
        let number = self.out.len() as u32;
        if self.out.len() >= MOST || grown > LARGEST || huge {
            if self.errors.is_empty() {
                let msg = match huge && grown <= 1 {
                    true => {
                        format!("{} takes a type with too many parts: a struct that holds another one twice, many levels deep", sig.name)
                    }
                    false => {
                        format!("{} would need a new function for each call without end, because the type gets larger each time", sig.name)
                    }
                };
                self.errors.push(Diag::new("C023", from, msg));
            }
            self.queue.clear();
            return 0;
        }
        for (name, want) in self.plain.get(&func).into_iter().flatten() {
            let ty = sig.generics.iter().position(|o| o.name == *name).map(|i| &key.1[i]);
            if let Some(ty) = ty.filter(|ty| !holds(*want, ty)) {
                let why = match want {
                    Want::Same => "compares it, and functions are never equal",
                    Want::Told => "writes it as data",
                    _ => "shows it as text",
                };
                let msg = format!("{} cannot take {ty} for {name}: it {why}", sig.name);
                if self.errors.iter().all(|d| d.msg != msg) {
                    self.errors.push(Diag::new("C023", from, msg));
                }
            }
        }
        self.out.push(None);
        self.done.insert(key.clone(), number);
        self.queue.push((key.0, key.1, number, from));
        number
    }

    fn func(&mut self, f: &mut Func, at: &At) {
        f.types.iter_mut().chain([&mut f.result]).for_each(|t| at.ty(t));
        names(&mut f.slot_names, at);
        self.slots = f.slots;
        f.requires.iter_mut().chain(&mut f.ensures).chain([&mut f.body]).for_each(|e| self.expr(e, at));
        f.slots = self.slots;
    }

    fn expr(&mut self, e: &mut Expr, at: &At) {
        if e.ty.is_generic() {
            at.ty(&mut e.ty);
            if let ExprKind::Const(v) = &mut e.kind {
                *v = retyped(v, &e.ty);
            }
        }
        match &mut e.kind {
            ExprKind::FuncRef(index) | ExprKind::Call(index, _) => *index = self.number(*index, at),
            ExprKind::Builtin { types, .. } => types.iter_mut().for_each(|t| at.ty(t)),
            ExprKind::Lambda(lambda) => {
                let lambda: &mut Lambda = Arc::make_mut(lambda);
                names(&mut lambda.slot_names, at);
                let outer = std::mem::replace(&mut self.slots, lambda.slots);
                self.expr(&mut lambda.body, at);
                lambda.slots = std::mem::replace(&mut self.slots, outer);
            }
            _ => {}
        }
        let was = matches!(&e.kind, ExprKind::IntToFloat(a) | ExprKind::ToJson(a) if a.ty.is_generic());
        e.inside(&mut |e| self.expr(e, at));
        if let (ExprKind::Variant(WIDEN, items), Type::Enum(of)) = (&mut e.kind, &e.ty) {
            let inner = items.remove(0);
            *e = match (&inner.ty, case(of, &inner.ty)) {
                (Type::Never, _) => inner,
                (_, Some(index)) => Expr { kind: ExprKind::Variant(index, vec![inner]), ty: e.ty.clone(), span: e.span },
                (Type::Enum(from), None) if from.name == of.name => inner,
                (Type::Enum(from), None) if from.interface => {
                    let (from, slot) = (from.clone(), self.slots);
                    self.slots += from.variants.len() as u32;
                    widened(inner, &from, of, slot)
                }
                // An object of an abstract class: there is none, so this is never reached.
                (Type::Record(s), None) if at.from.is_some() && self.classes.is_abstract(s.name.as_deref()) => {
                    crate::methods::never(e.span)
                }
                (ty, None) => {
                    let msg = format!("a {ty} can be the type parameter of a function, and not a value of the type {}", e.ty);
                    self.errors.push(Diag::new("C023", at.from.unwrap_or(e.span), msg));
                    inner
                }
            };
        }
        // A `T` that is Json or Float already needs no conversion.
        if let (true, ExprKind::IntToFloat(a) | ExprKind::ToJson(a)) = (was, &mut e.kind) {
            if a.ty == e.ty {
                let inner = std::mem::replace(&mut a.kind, ExprKind::Break(0));
                e.kind = inner;
            }
        }
    }
}

fn names(slots: &mut [SlotInfo], at: &At) {
    slots.iter_mut().for_each(|s| at.ty(&mut s.ty));
}

/// How many parts a type has, up to a little more than `most`. Not `whole`: only those that can be one more the next time.
fn size(ty: &Type, whole: bool, most: usize) -> usize {
    fn walk(ty: &Type, whole: bool, left: &mut usize) {
        if *left > 0 {
            *left -= 1;
            // A name without type arguments stands for one type and cannot grow, such as a class that many others extend. With
            // arguments, the fields repeat them, and every walk through the type pays for each.
            let parts = match ty {
                Type::Record(s) if !whole && s.name.is_some() && s.args.is_empty() => vec![],
                Type::Enum(e) if !whole && e.args.is_empty() => vec![],
                _ => ty.parts(),
            };
            parts.into_iter().for_each(|t| walk(t, whole, left));
        }
    }
    let mut left = most + 1;
    walk(ty, whole, &mut left);
    most + 1 - left
}
