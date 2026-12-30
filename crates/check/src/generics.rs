//! Type parameters: `fn f<T: Ordered>`, `struct Page<T>`. A body is checked once, where `T` is a type that fits only itself. What a call
//! makes of `T` is written down here, and `mono` makes the functions.
use crate::methods::AskedFace;
use crate::typing::cst;
use crate::wants::{holds, Want};
use crate::Cx;
use std::sync::Arc;
use tanda_core::ast::{TypeKind, TypeParam};
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::types::{Bound, Face, Own};
use tanda_core::value::EnumValue;
use tanda_core::{Diag, Span, Type, Value};

/// In the number of a function that is called: the rest is a position in `Fun::uses`, and after `settle` in `Cx::uses`.
pub const GENERIC: u32 = 1 << 31;

/// A generic function with the types of one place
#[derive(Clone)]
pub struct Use {
    pub func: u32,
    pub types: Vec<Type>,
    pub span: Span,
}

/// A bound that a type has to have. `what` asks for it.
pub struct Asked {
    pub bound: Bound,
    pub ty: Type,
    pub what: String,
    pub span: Span,
}

pub fn wants_of(bound: Bound) -> &'static [Want] {
    match bound {
        Bound::Ordered => &[Want::Ordered],
        Bound::Number => &[Want::Number],
        Bound::Key => &[Want::Key],
        Bound::Data => &[Want::Data, Want::Read],
        Bound::Row => &[Want::Row, Want::ReadRow, Want::DbRow],
    }
}

/// Which bound would allow this
fn bound_for(want: Want) -> Option<Bound> {
    Some(match want {
        Want::Ordered => Bound::Ordered,
        Want::Number | Want::Adds => Bound::Number,
        Want::Key => Bound::Key,
        Want::Data | Want::Read | Want::Kept => Bound::Data,
        Want::Row | Want::ReadRow | Want::DbRow | Want::Fields | Want::Params | Want::ManyParams => Bound::Row,
        Want::Same | Want::Show | Want::Told | Want::Sent | Want::Content | Want::Inline | Want::Attribute | Want::DbRows => {
            return None
        }
    })
}

/// What a type parameter can do by its bounds. Whether it can be compared and shown is asked where it is used.
pub fn own_holds(want: Want, own: &Own) -> bool {
    let has = |bounds: &[Bound]| own.bounds.iter().any(|b| bounds.contains(b));
    match want {
        Want::Same | Want::Show | Want::Told => true,
        Want::Number | Want::Adds | Want::Content | Want::Inline | Want::Attribute => has(&[Bound::Number]),
        Want::Ordered => has(&[Bound::Ordered, Bound::Number, Bound::Key]),
        Want::Key => has(&[Bound::Key]),
        // Whatever has a bound is no function.
        Want::Data | Want::Read | Want::Kept => !own.bounds.is_empty(),
        Want::Sent | Want::DbRows => false,
        Want::Row | Want::ReadRow | Want::DbRow | Want::Fields | Want::Params | Want::ManyParams => has(&[Bound::Row]),
    }
}

pub fn is_number(ty: &Type) -> bool {
    match ty {
        Type::Own(own) => own.bounds.contains(&Bound::Number),
        _ => matches!(ty, Type::Int | Type::Float),
    }
}

impl Cx<'_> {
    /// The type parameters of a declaration
    pub fn type_params(&mut self, params: &[TypeParam]) -> Vec<Arc<Own>> {
        let mut out: Vec<Option<Arc<Own>>> = vec![None; params.len()];
        // `<S: Store<T>, T>`: those that say nothing about others come first.
        let depends = |p: &TypeParam| p.bounds.iter().any(|b| matches!(&b.kind, TypeKind::Name(_, args) if !args.is_empty()));
        let order = (0..params.len()).filter(|i| !depends(&params[*i])).chain((0..params.len()).filter(|i| depends(&params[*i])));
        for i in order {
            let p = &params[i];
            let name = p.name.text.as_str();
            if out.iter().flatten().any(|o| *o.name == *name) {
                self.error("C011", p.name.span, format!("{name} is there twice"));
            } else if self.names_type(name) || matches!(name, "Option" | "Result") {
                self.error("C011", p.name.span, format!("{name} is a type already: take another name, such as T"));
            }
            let (mut bounds, mut faces) = (vec![], vec![]);
            for b in &p.bounds {
                let TypeKind::Name(word, args) = &b.kind else { continue };
                // `T: Product`: what every class that extends Product has.
                let open = self.classes.get(word).filter(|c| c.open).map(|c| c.sum.clone());
                let word = open.as_deref().unwrap_or(word);
                if let Some(takes) = self.table.interfaces.get(word).map(Vec::len) {
                    if takes != args.len() {
                        self.error("C022", b.span, format!("{word} takes {}, found {}", crate::expr::count(takes, "type"), args.len()));
                        continue;
                    }
                    let known: Vec<Arc<Own>> = out.iter().flatten().cloned().collect();
                    let args = self.within(&known, |cx| args.iter().map(|t| cx.type_of(t, false)).collect());
                    faces.push(Face { name: Arc::from(word), args });
                    continue;
                }
                match Bound::ALL.into_iter().find(|known| known.word() == word) {
                    Some(known) => bounds.push(known),
                    None if self.classes.get(word).is_some() => {
                        let msg =
                            format!("no class extends {word}, so a bound has nothing to choose from: write the type {word} instead of it");
                        self.error("C023", b.span, msg);
                    }
                    None => {
                        let mut words: Vec<String> = Bound::ALL.iter().map(|b| b.word().to_string()).collect();
                        words.extend(self.table.interfaces.keys().cloned());
                        words[Bound::ALL.len()..].sort_unstable();
                        let words: Vec<&str> = words.iter().map(String::as_str).collect();
                        let hint = format!("there are {}", words.join(", "));
                        self.unknown("C010", &format!("no bound \"{word}\""), word, b.span, &words, &hint);
                    }
                }
            }
            let own = Arc::new(Own { name: Arc::from(name), bounds, faces });
            self.own_places.push((own.clone(), p.name.span));
            out[i] = Some(own);
        }
        out.into_iter().flatten().collect()
    }

    /// Looks at something where these type parameters have a meaning.
    pub fn within<T>(&mut self, own: &[Arc<Own>], look: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.own, own.to_vec());
        let out = look(self);
        self.own = outer;
        out
    }

    /// Types to find out in the place of type parameters. Each one has to have the bounds.
    pub fn opened(&mut self, own: &[Arc<Own>], what: &str, span: Span) -> Vec<Type> {
        let types: Vec<Type> = own.iter().map(|_| self.fresh()).collect();
        self.ask(own, &types, what, span);
        types
    }

    pub fn ask(&mut self, all: &[Arc<Own>], types: &[Type], what: &str, span: Span) {
        for (own, ty) in all.iter().zip(types) {
            for bound in &own.bounds {
                self.f.asked.push(Asked { bound: *bound, ty: ty.clone(), what: format!("{what} asks of {}", own.name), span });
            }
            for face in &own.faces {
                let args = face.args.iter().map(|t| t.with(all, types)).collect();
                let face = Face { name: face.name.clone(), args };
                self.f.faces.push(AskedFace { face, ty: ty.clone(), what: format!("{what} asks of {}", own.name), span });
            }
        }
    }

    /// The type parameters of the type with this name
    pub fn owns_of(&self, name: &str, ty: &Type) -> Vec<Arc<Own>> {
        self.aliases.get(name).cloned().unwrap_or_else(|| owns(ty))
    }

    /// A struct or enum of the program where a value of it begins: `Page { ... }`, `Found::One(1)`. What stands for `T` is open.
    pub fn opened_named(&mut self, name: &str, span: Span) -> Option<Type> {
        let ty = self.named(name, span)?;
        let own = self.owns_of(name, &ty);
        if own.is_empty() {
            return Some(ty);
        }
        let types = self.opened(&own, name, span);
        Some(ty.with(&own, &types))
    }

    /// A use of a generic function: its number for `ExprKind::Call`, its parameters and its result
    pub fn use_generic(&mut self, func: u32, written: Vec<Type>, span: Span) -> (u32, Vec<Type>, Type) {
        let sig = &self.sigs[func as usize];
        let (own, name) = (sig.generics.clone(), sig.name.clone());
        let params: Vec<Type> = sig.params.iter().map(|(_, t)| t.clone()).collect();
        let result = sig.gives();
        let types = self.opened(&own, &name, span);
        if !written.is_empty() {
            if written.len() == types.len() {
                for (open, ty) in types.iter().zip(&written) {
                    self.unify(open, ty);
                }
            } else {
                let names: Vec<&str> = own.iter().map(|o| &*o.name).collect();
                let takes = crate::expr::count(own.len(), "type");
                self.error("C022", span, format!("{name} takes {takes} ({}), found {}", names.join(", "), written.len()));
            }
        }
        let params = params.iter().map(|t| t.with(&own, &types)).collect();
        let result = result.with(&own, &types);
        self.f.uses.push(Use { func, types, span });
        (GENERIC | (self.f.uses.len() as u32 - 1), params, result)
    }

    /// At the end of a body: a type that no argument can tell has to be written, and one of an empty list does not matter.
    pub fn close_uses(&mut self) {
        for i in 0..self.f.uses.len() {
            let Use { func, types, span } = self.f.uses[i].clone();
            for (k, ty) in types.iter().enumerate() {
                let Type::Var(v) = self.shallow(ty) else { continue };
                if self.f.vars[v as usize].default.is_some() {
                    continue;
                }
                let sig = &self.sigs[func as usize];
                let own = sig.generics[k].clone();
                let told = sig.params.iter().any(|(_, t)| t.any(&|t| matches!(t, Type::Own(o) if o.name == own.name)));
                if told && !own.bounds.contains(&Bound::Row) {
                    if !own.bounds.is_empty() {
                        self.fill(v, Type::Int);
                    }
                } else if self.errors.is_empty() {
                    let types: Vec<&str> = sig.generics.iter().map(|_| "Int").collect();
                    let msg = format!(
                        "the type {} of {} cannot be found out: write it, as in {}::<{}>(...)",
                        own.name,
                        sig.name,
                        sig.name,
                        types.join(", ")
                    );
                    self.error("C024", span, msg);
                }
            }
        }
    }

    pub fn check_asked(&mut self) {
        for Asked { bound, ty, what, span } in std::mem::take(&mut self.f.asked) {
            let ty = self.full(&ty);
            if wants_of(bound).iter().all(|want| holds(*want, &ty)) {
                continue;
            }
            let msg = format!("{ty} is not {}, which {what}: that is {}", bound.word(), bound.help());
            let diag = self.with_bound(Diag::new("C023", span, msg), &ty, bound);
            if !self.errors.iter().any(|d| d.msg == diag.msg) {
                self.errors.push(diag);
            }
        }
    }

    /// `T may have no order`, when a bound would allow it
    pub fn lacks(&mut self, want: Want, ty: &Type, span: Span) -> Option<Diag> {
        let bound = bound_for(want)?;
        let mut own = vec![];
        lacking(want, ty, &mut own);
        let own = own.first()?;
        let what = match bound {
            Bound::Ordered => "may have no order",
            Bound::Number => "may be no number",
            Bound::Key => "may not be a key of a map",
            Bound::Data => "may not fit in JSON",
            Bound::Row => "may be no row",
        };
        let msg = format!("{} {what}: write {}: {}", own.name, own.name, bound.word());
        Some(self.with_bound(Diag::new("C023", span, msg), &Type::Own(own.clone()), bound))
    }

    /// With the fix that writes a bound after the name of the type parameter
    pub fn with_bound(&self, diag: Diag, ty: &Type, bound: Bound) -> Diag {
        let Type::Own(own) = ty else { return diag };
        let Some((_, place)) = self.own_places.iter().find(|(o, _)| Arc::ptr_eq(o, own)) else { return diag };
        let rest = &self.source[place.end as usize..];
        let colon = rest.trim_start().starts_with(':').then(|| rest.find(':')).flatten();
        let (at, text) = match colon {
            Some(i) => (place.end + i as u32 + 1, format!(" {} +", bound.word())),
            None => (place.end, format!(": {}", bound.word())),
        };
        diag.fix(Span { start: at, end: at }, text)
    }

    /// `x + 1` with a `T: Number`: the literal is a T.
    pub fn as_own(&self, e: &Expr, want: &Type) -> Option<Expr> {
        match (&e.kind, want) {
            (ExprKind::Const(v @ Value::Int(_)), Type::Own(_)) if e.ty == Type::Int && is_number(want) => {
                Some(cst(v.clone(), want.clone(), e.span))
            }
            _ => None,
        }
    }
}

/// The type parameters that keep this from holding
fn lacking(want: Want, ty: &Type, out: &mut Vec<Arc<Own>>) {
    match ty {
        Type::Own(own) if !own_holds(want, own) => out.push(own.clone()),
        _ => ty.parts().into_iter().for_each(|t| lacking(want, t, out)),
    }
}

/// The type parameters of a struct or enum as it was declared
pub fn owns(ty: &Type) -> Vec<Arc<Own>> {
    let args = match ty {
        Type::Record(s) => &s.args,
        Type::Enum(e) => &e.args,
        _ => return vec![],
    };
    args.iter().filter_map(|t| if let Type::Own(own) = t { Some(own.clone()) } else { None }).collect()
}

/// A constant that was made while its type was open, as one of this type
pub fn retyped(v: &Value, ty: &Type) -> Value {
    let all = |items: &[Value], t: &Type| -> Vec<Value> { items.iter().map(|v| retyped(v, t)).collect() };
    match (v, ty) {
        (Value::Int(i), Type::Float) => Value::Float(*i as f64),
        (Value::List(items), Type::List(t)) => Value::list(all(items, t)),
        (Value::Tuple(items), Type::Tuple(types)) => Value::Tuple(Arc::new(items.iter().zip(types).map(|(v, t)| retyped(v, t)).collect())),
        (Value::Some(v), Type::Option(t)) => Value::some(retyped(v, t)),
        (Value::Ok(v), Type::Result(t, _)) => Value::Ok(Arc::new(retyped(v, t))),
        (Value::Err(v), Type::Result(_, t)) => Value::Err(Arc::new(retyped(v, t))),
        (Value::Record(r), Type::Record(s)) => {
            let mut r = (**r).clone();
            r.fields = r.fields.iter().zip(&s.fields).map(|(v, (_, t))| retyped(v, t)).collect();
            Value::Record(Arc::new(r))
        }
        (Value::Map(m), Type::Map(k, t)) => {
            Value::Map(Arc::new(m.iter().map(|(key, v)| (tanda_core::value::Key(retyped(&key.0, k)), retyped(v, t))).collect()))
        }
        (Value::Enum(e), Type::Enum(of)) => {
            let types = &of.variants[e.variant as usize].1;
            let args = e.args.iter().zip(types).map(|(v, t)| retyped(v, t)).collect();
            Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: e.variant, args }))
        }
        _ => v.clone(),
    }
}
