//! One function for each use of a generic function with other types. After this no type parameter is left, so nothing behind the checker
//! knows that there were any.
use crate::generics::{retyped, Use, GENERIC};
use crate::wants::{holds, Want};
use crate::Sig;
use std::collections::HashMap;
use std::sync::Arc;
use tanda_core::hir::{self, Expr, ExprKind, Func, Lambda, Part, Place, SlotInfo, Step};
use tanda_core::types::Own;
use tanda_core::{Diag, Span, Type};

/// A program with more is one that never ends making functions, or one that nobody wants to wait for.
const MOST: usize = 10_000;
/// Types with more parts are those of a function that calls itself with a larger type each time.
const LARGEST: usize = 500;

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
    all: Vec<Func>,
    numbers: Vec<Option<u32>>,
    out: Vec<Option<Func>>,
    done: HashMap<(u32, Vec<Type>), u32>,
    /// The function to make, its types, its new number, and the call in a function without type parameters that needs it
    queue: Vec<(u32, Vec<Type>, u32, Span)>,
    errors: Vec<Diag>,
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
pub fn make(sigs: &[Sig], uses: &[Use], plain: &Plain, all: Vec<Func>, rest: Vec<&mut Func>) -> Result<Made, Vec<Diag>> {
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
    let mut m = Mono { sigs, uses, plain, all, numbers, out, done: HashMap::new(), queue: vec![], errors: vec![] };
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
        m.func(&mut func, &at);
        m.out[number as usize] = Some(func);
    }
    if !m.errors.is_empty() {
        return Err(m.errors);
    }
    let generics = m.all.into_iter().zip(&m.numbers).filter(|(_, n)| n.is_none()).map(|(f, _)| f).collect();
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
        let key = (*func, types);
        if let Some(number) = self.done.get(&key) {
            return *number;
        }
        let from = at.from.unwrap_or(*span);
        let sig = &self.sigs[*func as usize];
        let number = self.out.len() as u32;
        if self.out.len() >= MOST || key.1.iter().any(|t| size(t) > LARGEST) {
            if self.errors.is_empty() {
                let msg =
                    format!("{} would need a new function for each call without end, because the type gets larger each time", sig.name);
                self.errors.push(Diag::new("C023", from, msg));
            }
            self.queue.clear();
            return 0;
        }
        for (name, want) in self.plain.get(func).into_iter().flatten() {
            let ty = sig.generics.iter().position(|o| o.name == *name).map(|i| &key.1[i]);
            if let Some(ty) = ty.filter(|ty| !holds(*want, ty)) {
                let why = if *want == Want::Same { "compares it, and functions are never equal" } else { "shows it as text" };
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
        f.requires.iter_mut().chain(&mut f.ensures).chain([&mut f.body]).for_each(|e| self.expr(e, at));
    }

    fn place(&mut self, place: &mut Place, at: &At) {
        for step in &mut place.path {
            if let Step::Index(e) = step {
                self.expr(e, at);
            }
        }
    }

    fn expr(&mut self, e: &mut Expr, at: &At) {
        if e.ty.is_generic() {
            at.ty(&mut e.ty);
            if let ExprKind::Const(v) = &mut e.kind {
                *v = retyped(v, &e.ty);
            }
        }
        match &mut e.kind {
            ExprKind::Const(_) | ExprKind::Local(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {}
            ExprKind::FuncRef(index) => *index = self.number(*index, at),
            ExprKind::Call(index, args) => {
                *index = self.number(*index, at);
                args.iter_mut().for_each(|a| self.expr(a, at));
            }
            ExprKind::Block { items, .. }
            | ExprKind::List(items)
            | ExprKind::Tuple(items)
            | ExprKind::Record(items)
            | ExprKind::Variant(_, items) => items.iter_mut().for_each(|i| self.expr(i, at)),
            ExprKind::Let { value, .. } => self.expr(value, at),
            ExprKind::Assign { place, value, .. } => {
                self.place(place, at);
                self.expr(value, at);
            }
            ExprKind::Unary(_, a) | ExprKind::RangeToList(a) | ExprKind::Field(a, _) | ExprKind::JsonField(a, _) | ExprKind::Try(a) => {
                self.expr(a, at)
            }
            // A `T` that is Json or Float already needs no conversion.
            ExprKind::IntToFloat(a) | ExprKind::ToJson(a) => {
                let was = a.ty.is_generic();
                self.expr(a, at);
                if was && a.ty == e.ty {
                    let inner = std::mem::replace(&mut a.kind, ExprKind::Break(0));
                    e.kind = inner;
                }
            }
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Slice(a, b) | ExprKind::While(a, b) => {
                self.expr(a, at);
                self.expr(b, at);
            }
            ExprKind::Range { from, to, .. } => {
                self.expr(from, at);
                self.expr(to, at);
            }
            ExprKind::CallValue(f, args) => {
                self.expr(f, at);
                args.iter_mut().for_each(|a| self.expr(a, at));
            }
            ExprKind::Builtin { types, change, args, .. } => {
                types.iter_mut().for_each(|t| at.ty(t));
                if let Some(place) = change {
                    self.place(place, at);
                }
                args.iter_mut().for_each(|a| self.expr(a, at));
            }
            ExprKind::Extern(_, args) => args.iter_mut().for_each(|a| match a {
                hir::Arg::Value(e) => self.expr(e, at),
                hir::Arg::Place(p) => self.place(p, at),
            }),
            ExprKind::Lambda(lambda) => {
                let lambda: &mut Lambda = Arc::make_mut(lambda);
                names(&mut lambda.slot_names, at);
                self.expr(&mut lambda.body, at);
            }
            ExprKind::Map(items) => items.iter_mut().for_each(|(k, v)| {
                self.expr(k, at);
                self.expr(v, at);
            }),
            ExprKind::Update { base, fields } => {
                self.expr(base, at);
                fields.iter_mut().for_each(|(_, v)| self.expr(v, at));
            }
            ExprKind::Propagate { value, .. } => self.expr(value, at),
            ExprKind::If(cond, then, other) => {
                self.expr(cond, at);
                self.expr(then, at);
                if let Some(other) = other {
                    self.expr(other, at);
                }
            }
            ExprKind::Match { value, arms } => {
                self.expr(value, at);
                for arm in arms {
                    if let Some(guard) = &mut arm.guard {
                        self.expr(guard, at);
                    }
                    self.expr(&mut arm.body, at);
                }
            }
            ExprKind::For { iter, body, .. } => {
                self.expr(iter, at);
                self.expr(body, at);
            }
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value, at);
                }
            }
            ExprKind::Assert { cond, msg, .. } => {
                self.expr(cond, at);
                if let Some(msg) = msg {
                    self.expr(msg, at);
                }
            }
            ExprKind::Interp(parts) => parts.iter_mut().for_each(|p| {
                if let Part::Value(e, _) = p {
                    self.expr(e, at);
                }
            }),
        }
    }
}

fn names(slots: &mut [SlotInfo], at: &At) {
    slots.iter_mut().for_each(|s| at.ty(&mut s.ty));
}

/// How many parts a type has, up to a little more than `LARGEST`
fn size(ty: &Type) -> usize {
    fn walk(ty: &Type, left: &mut usize) {
        if *left > 0 {
            *left -= 1;
            ty.parts().into_iter().for_each(|t| walk(t, left));
        }
    }
    let mut left = LARGEST + 1;
    walk(ty, &mut left);
    LARGEST + 1 - left
}
