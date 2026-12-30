//! Methods and interfaces. A method is a function like any other, whose first parameter is `self`. An interface is a bound, and also a
//! type: an enum with one variant for each type of the program that has it. So nothing behind the checker knows about either.
//!
//! `mut self` is a copy like every parameter. The function gives it back beside its result, and the call puts it where it came from.
use crate::calls::{Arg, Recv};
use crate::generics::owns;
use crate::typing::{ex, two_names, unit};
use crate::Cx;
use std::collections::{HashMap, HashSet};
use std::mem::replace;
use std::sync::Arc;
use tanda_core::ast::{self, Name, Receiver, TypeExpr, TypeKind};
use tanda_core::hir::{self, Arm, Expr, ExprKind, Func, Pat};
use tanda_core::types::{EnumType, Face, Own};
use tanda_core::{Diag, Span, Type};

/// In `ExprKind::Variant`: the value of a type parameter becomes one of an interface, and only `mono` knows which case that is.
pub const WIDEN: u32 = u32::MAX;

/// An interface as it is written behind the name of a type
type Written = (Name, Vec<TypeExpr>);

/// What the program says about methods and interfaces, by the names of its types
#[derive(Default)]
pub struct Table {
    /// The function for a type or interface and the name of a method
    pub methods: HashMap<(String, String), u32>,
    /// The interfaces of a type, or those that an interface stands for besides itself, with the type parameters of that type in them
    faces: HashMap<String, Vec<Written>>,
    /// The types that can have interfaces, in the order of the text
    types: Vec<String>,
    pub interfaces: HashMap<String, Vec<Arc<Own>>>,
    /// Names of methods with `mut self`
    pub changing: HashSet<String>,
    /// Names of all methods
    pub words: HashSet<String>,
    /// `faces` with types
    known: HashMap<(String, String), Vec<Type>>,
}

/// The name of a struct, an enum or an interface of the program, and what stands for its type parameters
pub fn name_of(ty: &Type) -> Option<(&Arc<str>, &[Type])> {
    match ty {
        Type::Record(s) => s.name.as_ref().map(|n| (n, &s.args[..])),
        Type::Enum(e) => Some((&e.name, &e.args)),
        _ => None,
    }
}

fn is_interface(ty: &Type) -> bool {
    matches!(ty, Type::Enum(e) if e.interface)
}

/// The type with other types in the place of names
fn filled(t: &TypeExpr, names: &[(&str, &TypeExpr)]) -> TypeExpr {
    let go = |t: &TypeExpr| filled(t, names);
    let boxed = |t: &TypeExpr| Box::new(filled(t, names));
    let kind = match &t.kind {
        TypeKind::Name(name, args) if args.is_empty() => match names.iter().find(|(n, _)| n == name) {
            Some((_, with)) => with.kind.clone(),
            None => t.kind.clone(),
        },
        TypeKind::Name(name, args) => TypeKind::Name(name.clone(), args.iter().map(go).collect()),
        TypeKind::List(t) => TypeKind::List(boxed(t)),
        TypeKind::Map(k, v) => TypeKind::Map(boxed(k), boxed(v)),
        TypeKind::Record(fields) => TypeKind::Record(fields.iter().map(|(n, t)| (n.clone(), go(t))).collect()),
        TypeKind::Tuple(items) => TypeKind::Tuple(items.iter().map(go).collect()),
        TypeKind::Fn(params, result) => TypeKind::Fn(params.iter().map(go).collect(), boxed(result)),
        TypeKind::Infer => TypeKind::Infer,
    };
    TypeExpr { kind, span: t.span }
}

/// `v` as a value of an interface: its case, when the type has one
pub fn case(of: &EnumType, ty: &Type) -> Option<u32> {
    let index = of.variants.iter().position(|(_, types)| types.first() == Some(ty))?;
    Some(index as u32)
}

/// A value of one interface as a value of another one that all of its types have. From `slot` on as many are free as `from` has cases.
pub fn widened(e: Expr, from: &EnumType, want: &Arc<EnumType>, slot: u32) -> Expr {
    let span = e.span;
    let ty = Type::Enum(want.clone());
    let arms = from.variants.iter().enumerate().map(|(i, (_, types))| {
        let inner = types[0].clone();
        let slot = slot + i as u32;
        let body = match case(want, &inner) {
            Some(to) => ex(ExprKind::Variant(to, vec![ex(ExprKind::Local(slot), inner, span)]), ty.clone(), span),
            None => never(span),
        };
        Arm { pat: Pat::Variant(i as u32, vec![Pat::Bind(slot)]), guard: None, body }
    });
    let arms = arms.collect();
    ex(ExprKind::Match { value: Box::new(e), arms }, ty, span)
}

/// What stands where the program cannot get
pub fn never(span: Span) -> Expr {
    let yes = crate::typing::cst(tanda_core::Value::Bool(true), Type::Bool, span);
    ex(ExprKind::While(Box::new(yes), Box::new(unit(span))), Type::Never, span)
}

/// The body of a method with `mut self` gives back `(result, self)`, also where it leaves early. `this` is the slot of `self`.
pub fn gives_self(func: &mut Func, this: u32, own: &Type) {
    let result = func.result.clone();
    let whole = Type::Tuple(vec![result.clone(), own.clone()]);
    let both = |e: Expr| {
        let span = e.span;
        ex(ExprKind::Tuple(vec![e, ex(ExprKind::Local(this), own.clone(), span)]), whole.clone(), span)
    };
    fn walk(e: &mut Expr, both: &dyn Fn(Expr) -> Expr, result: &Type, slots: &mut u32) {
        e.inside(&mut |e| walk(e, both, result, slots));
        let span = e.span;
        match &mut e.kind {
            ExprKind::Return(value) => {
                let inner = value.take().map_or_else(|| unit(span), |v| *v);
                *value = Some(Box::new(if inner.ty == Type::Never { inner } else { both(inner) }));
            }
            // `x?` in full, because it leaves with more than the empty value.
            ExprKind::Propagate { value, leaves: true } => {
                let value = replace(&mut **value, unit(span));
                let (slot, wrong) = (*slots, *slots + 1);
                *slots += 2;
                let leave = |e: Expr| ex(ExprKind::Return(Some(Box::new(both(e)))), Type::Never, span);
                let good = ex(ExprKind::Local(slot), e.ty.clone(), span);
                let arms = match &value.ty {
                    Type::Result(_, bad) => {
                        let bad = ex(ExprKind::Local(wrong), (**bad).clone(), span);
                        let bad = leave(ex(ExprKind::Variant(1, vec![bad]), result.clone(), span));
                        vec![(0, vec![Pat::Bind(slot)], good), (1, vec![Pat::Bind(wrong)], bad)]
                    }
                    _ => {
                        let none = leave(ex(ExprKind::Variant(0, vec![]), result.clone(), span));
                        vec![(1, vec![Pat::Bind(slot)], good), (0, vec![], none)]
                    }
                };
                let arms = arms.into_iter().map(|(i, pats, body)| Arm { pat: Pat::Variant(i, pats), guard: None, body }).collect();
                e.kind = ExprKind::Match { value: Box::new(value), arms };
            }
            _ => {}
        }
    }
    walk(&mut func.body, &both, &result, &mut func.slots);
    if func.body.ty != Type::Never {
        let span = func.body.span;
        let body = replace(&mut func.body, unit(span));
        func.body = both(body);
    }
    // The parameter stays as it came, for the contracts.
    let span = Span { end: func.span.start, ..func.span };
    let param = ex(ExprKind::Local(0), own.clone(), span);
    let keep = ex(ExprKind::Let { pat: Pat::Bind(this), value: Box::new(param) }, Type::Unit, span);
    let body = replace(&mut func.body, unit(span));
    let (ty, span) = (body.ty.clone(), body.span);
    func.body = ex(ExprKind::Block { items: vec![keep, body], value: true }, ty, span);
    func.result = whole;
}

/// The conditions of `ensures` look at the pair that comes back: `result` and `own` are their slots for its halves.
pub fn both_sides(func: &mut Func, result: u32, own: u32) {
    fn half(e: &mut Expr, whole: &Type, slot: u32, sides: [u32; 2]) {
        if let ExprKind::Local(at) = e.kind {
            if let Some(side) = sides.iter().position(|s| *s == at) {
                let both = ex(ExprKind::Local(slot), whole.clone(), e.span);
                e.kind = ExprKind::Field(Box::new(both), side as u32);
                return;
            }
        }
        e.inside(&mut |e| half(e, whole, slot, sides));
    }
    fn captures(e: &mut Expr, sides: [u32; 2]) -> bool {
        let mut found = matches!(&e.kind, ExprKind::Lambda(l) if l.captures.iter().any(|c| sides.contains(c)));
        e.inside(&mut |e| found |= captures(e, sides));
        found
    }
    let (sides, whole) = ([result, own], func.result.clone());
    for e in &mut func.ensures {
        if !captures(e, sides) {
            half(e, &whole, func.result_slot, sides);
            continue;
        }
        let span = e.span;
        let pat = Pat::Tuple(vec![Pat::Bind(result), Pat::Bind(own)]);
        let value = Box::new(ex(ExprKind::Local(func.result_slot), whole.clone(), span));
        let cond = replace(e, unit(span));
        let items = vec![ex(ExprKind::Let { pat, value }, Type::Unit, span), cond];
        *e = ex(ExprKind::Block { items, value: true }, Type::Bool, span);
    }
}

fn with_first(first: Expr, args: Vec<Arg>) -> Vec<Arg> {
    [Arg::Done(first)].into_iter().chain(args).collect()
}

impl Cx<'_> {
    /// Reads what types and interfaces say about interfaces, without looking at types.
    pub fn declare_methods(&mut self, p: &ast::Program) {
        let mut table = Table::default();
        let mut generics: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut direct: HashMap<&str, Vec<&TypeExpr>> = HashMap::new();
        let structs = p.structs.iter().map(|s| (&s.name, &s.generics, &s.interfaces));
        let enums = p.enums.iter().map(|e| (&e.name, &e.generics, &e.interfaces));
        let interfaces = p.interfaces.iter().map(|i| (&i.name, &i.generics, &i.parents));
        for (name, params, faces) in structs.chain(enums).chain(interfaces) {
            generics.insert(&name.text, params.iter().map(|p| p.name.text.as_str()).collect());
            direct.entry(&name.text).or_default().extend(faces);
        }
        let mut types: Vec<(u32, &str)> = p.structs.iter().map(|s| (s.name.span.start, s.name.text.as_str())).collect();
        types.extend(p.enums.iter().map(|e| (e.name.span.start, e.name.text.as_str())));
        types.sort_unstable();
        table.types = types.iter().map(|(_, n)| n.to_string()).collect();
        for (name, face) in &p.impls {
            if table.types.contains(&name.text) {
                direct.entry(&name.text).or_default().push(face);
            }
        }
        let is_face = |name: &str| p.interfaces.iter().any(|i| i.name.text == name);
        let words: Vec<&str> = p.interfaces.iter().map(|i| i.name.text.as_str()).collect();
        let mut read: HashMap<&str, Vec<Written>> = HashMap::new();
        for (name, faces) in &direct {
            for face in faces {
                let TypeKind::Name(of, args) = &face.kind else {
                    self.error("C023", face.span, "only the name of an interface can stand here");
                    continue;
                };
                if !is_face(of) {
                    if self.names_type(of) {
                        self.error(
                            "C023",
                            face.span,
                            format!("{of} is a type and not an interface: a type cannot be built on another one, so keep it in a field"),
                        );
                    } else {
                        self.unknown(
                            "C010",
                            &format!("no interface \"{of}\""),
                            of,
                            face.span,
                            &words,
                            "write interface Name { fn f(self); }",
                        );
                    }
                    continue;
                }
                let takes = generics.get(of.as_str()).map_or(0, Vec::len);
                if takes != args.len() {
                    let msg = format!("{of} takes {}, found {}", crate::expr::count(takes, "type"), args.len());
                    self.error("C022", face.span, msg);
                    continue;
                }
                read.entry(name).or_default().push((Name { text: of.clone(), span: face.span }, args.clone()));
            }
        }
        // What an interface stands for counts for whoever has it.
        let mut circle = false;
        let mut names: Vec<&str> = direct.keys().copied().collect();
        names.sort_unstable();
        for name in &names {
            let mut all: Vec<Written> = vec![];
            let mut open: Vec<Written> = read.get(name).cloned().unwrap_or_default();
            open.reverse();
            while let Some((of, args)) = open.pop() {
                if of.text == **name {
                    if !replace(&mut circle, true) {
                        self.error("C023", of.span, format!("{name} stands for itself"));
                    }
                    break;
                }
                if all.iter().any(|(n, _)| n.text == of.text) {
                    continue;
                }
                let names: Vec<(&str, &TypeExpr)> = generics[of.text.as_str()].iter().copied().zip(&args).collect();
                for (parent, args) in read.get(of.text.as_str()).into_iter().flatten().rev() {
                    let args = args.iter().map(|t| filled(t, &names)).collect();
                    open.push((Name { text: parent.text.clone(), span: of.span }, args));
                }
                all.push((of, args));
            }
            table.faces.insert(name.to_string(), all);
        }
        let mut places: HashMap<(&str, &str), Span> = HashMap::new();
        for (i, f) in p.funcs.iter().enumerate() {
            let Some(owner) = &f.owner else { continue };
            let of = owner.name.text.as_str();
            if !generics.contains_key(of) {
                let names: Vec<&str> = generics.keys().copied().collect();
                let hint = "methods belong to a struct or an enum of the program";
                self.unknown("C010", &format!("no struct or enum \"{of}\""), of, owner.name.span, &names, hint);
                continue;
            }
            if let Some(first) = places.insert((of, &f.name.text), f.name.span) {
                let line = self.files.place(first).0;
                self.error("C011", f.name.span, format!("{} is defined twice in {of}, first in line {line}", f.name.text));
            }
            let field = p.structs.iter().filter(|s| s.name.text == of).flat_map(|s| &s.fields).any(|(n, _)| n.text == f.name.text);
            let variant = p.enums.iter().filter(|s| s.name.text == of).flat_map(|s| &s.variants).any(|(n, _)| n.text == f.name.text);
            if field || variant {
                let what = if field { "a field" } else { "a case" };
                self.error("C011", f.name.span, format!("{} is {what} of {of} already", f.name.text));
            }
            if owner.interface && owner.receiver == Receiver::None {
                let msg = "a function of an interface begins with self: without it nobody could say which type it belongs to";
                self.error("C023", f.name.span, msg);
            }
            if owner.interface && !(f.requires.is_empty() && f.ensures.is_empty()) && owner.bare {
                self.error("C050", f.name.span, "a contract needs a body: write it at the types that have the interface");
            }
            if owner.receiver == Receiver::Change {
                table.changing.insert(f.name.text.clone());
            }
            table.words.insert(f.name.text.clone());
            table.methods.insert((of.to_string(), f.name.text.clone()), i as u32);
        }
        self.table = table;
    }

    /// The type parameters of a struct, an enum or an interface
    fn owners(&mut self, name: &str) -> Vec<Arc<Own>> {
        match self.table.interfaces.get(name) {
            Some(own) => own.clone(),
            None => self.named(name, Span::default()).map_or(vec![], |ty| owns(&ty)),
        }
    }

    /// The type of an interface: one variant for each type that has it
    pub fn interface_type(&mut self, name: &str) -> Type {
        let own = self.owners(name);
        let mut variants = vec![];
        for ty in self.table.types.clone() {
            // No object is of an abstract class.
            if self.classes.get(&ty).is_some_and(|c| c.is_abstract) {
                continue;
            }
            let Some((face, args)) = self.table.faces.get(&ty).and_then(|f| f.iter().find(|(n, _)| n.text == name)).cloned() else {
                continue;
            };
            // A type that keeps its own interface inside is reported where it says that it has it.
            let Some(of) = self.named(&ty, face.span).filter(|t| *t != Type::Never) else { continue };
            // `struct Shelf<T>: Store<T>` is a `Shelf<Int>` in a `Store<Int>`.
            let mine = owns(&of);
            let place =
                |own: &Arc<Own>| args.iter().position(|t| matches!(&t.kind, TypeKind::Name(n, a) if a.is_empty() && **n == *own.name));
            let types: Option<Vec<Type>> = mine.iter().map(|o| place(o).map(|i| Type::Own(own[i].clone()))).collect();
            if let Some(types) = types {
                variants.push((Arc::from(&*ty), vec![of.with(&mine, &types)]));
            }
        }
        let args = own.into_iter().map(Type::Own).collect();
        Type::Enum(Arc::new(EnumType { name: Arc::from(name), args, variants, interface: true }))
    }

    /// The types of `face` for the type or interface `name`, with the type parameters of `name` in them
    fn declared_args(&mut self, name: &str, face: &str) -> Option<Vec<Type>> {
        let key = (name.to_string(), face.to_string());
        if let Some(known) = self.table.known.get(&key) {
            return Some(known.clone());
        }
        let args = self.table.faces.get(name)?.iter().find(|(n, _)| n.text == face)?.1.clone();
        let own = self.owners(name);
        let types: Vec<Type> = self.within(&own, |cx| args.iter().map(|t| cx.type_of(t, false)).collect());
        self.table.known.insert(key, types.clone());
        Some(types)
    }

    /// What stands for the type parameters of an interface, when the type has it: `Int` for `Store` when it is a `Store<Int>`
    pub fn face_args(&mut self, ty: &Type, face: &str) -> Option<Vec<Type>> {
        let through = |cx: &mut Self, name: &str, args: &[Type]| {
            let types = cx.declared_args(name, face)?;
            let own = cx.owners(name);
            Some(types.iter().map(|t| t.with(&own, args)).collect())
        };
        match ty {
            Type::Own(own) => {
                own.faces.clone().iter().find_map(|f| if *f.name == *face { Some(f.args.clone()) } else { through(self, &f.name, &f.args) })
            }
            _ => {
                let (name, args) = name_of(ty)?;
                if is_interface(ty) && **name == *face {
                    return Some(args.to_vec());
                }
                through(self, name, args)
            }
        }
    }

    /// The method of a type, and what stands for the type parameters that do not belong to the method
    pub fn method_of(&mut self, ty: &Type, word: &str) -> Option<(u32, Vec<Type>)> {
        let get = |cx: &Self, name: &str| cx.table.methods.get(&(name.to_string(), word.to_string())).copied();
        let mut names: Vec<String> = vec![];
        if let Type::Own(own) = ty {
            names.extend(own.faces.iter().map(|f| f.name.to_string()));
        } else {
            let (name, args) = name_of(ty)?;
            match get(self, name) {
                Some(index) if !is_interface(ty) => return Some((index, args.to_vec())),
                _ => names.push(name.to_string()),
            }
        }
        for i in 0..names.len() {
            names.extend(self.table.faces.get(&names[i]).into_iter().flatten().map(|(n, _)| n.text.clone()));
        }
        let (name, index) =
            names.iter().filter(|n| self.table.interfaces.contains_key(*n)).find_map(|n| Some((n.clone(), get(self, n)?)))?;
        let args = self.face_args(ty, &name)?;
        Some((index, [ty.clone()].into_iter().chain(args).collect()))
    }

    /// The names of all methods that a type has
    pub fn method_names(&self, ty: &Type) -> Vec<String> {
        let types = self.types_with_methods(ty);
        let mut names: Vec<String> =
            self.table.methods.keys().filter(|(of, _)| types.contains(&of.as_str())).map(|(_, n)| n.clone()).collect();
        names.retain(|n| !n.contains('^'));
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The function behind the method of this name that a value of this type has
    pub fn method_of_program(&self, ty: &Type, name: &str) -> Option<u32> {
        let types = self.types_with_methods(ty);
        types.iter().find_map(|of| self.table.methods.get(&(of.to_string(), name.to_string())).copied())
    }

    /// The type itself and the interfaces that it has
    fn types_with_methods<'t>(&'t self, ty: &'t Type) -> Vec<&'t str> {
        let mut types: Vec<&str> = match ty {
            Type::Own(own) => own.faces.iter().map(|f| &*f.name).collect(),
            _ => name_of(ty).map(|(n, _)| &**n).into_iter().collect(),
        };
        for i in 0..types.len() {
            types.extend(self.table.faces.get(types[i]).into_iter().flatten().map(|(n, _)| n.text.as_str()));
        }
        types
    }

    /// `x.f(...)` for a method of the program
    pub fn call_method(
        &mut self,
        method: (u32, Vec<Type>),
        recv: Recv,
        args: Vec<Arg>,
        types: Vec<Type>,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        let (index, mut written) = method;
        let sig = &self.sigs[index as usize];
        let (receiver, name, takes) = (sig.receiver, sig.name.clone(), sig.generics.len());
        if receiver == Receiver::None {
            self.error("C021", span, format!("{name} has no self: call it as {name}(...)"));
            return self.visit(args, span);
        }
        if written.len() > takes {
            // Two types have one name, which was said already.
            return self.visit(args, span);
        }
        let more = takes - written.len();
        if types.is_empty() {
            written.extend((0..more).map(|_| self.fresh()));
        } else if types.len() == more {
            written.extend(types);
        } else {
            self.error("C022", span, format!("{name} takes {}, found {}", crate::expr::count(more, "type"), types.len()));
            return self.visit(args, span);
        }
        if receiver == Receiver::Read {
            return self.call_func(index, with_first(recv.read(), args), written, hint, span);
        }
        let mut spot = match recv {
            Recv::Place(spot) => spot,
            Recv::Value(e) => {
                let word = name.rsplit("::").next().unwrap_or(&name);
                self.error("C030", e.span, format!(".{word}() changes a variable, and this is only a value: put it in a let mut first"));
                return self.visit(args, span);
            }
        };
        if let Some(problem) = &spot.problem {
            self.problem(problem.clone());
        }
        // Steps such as `xs[next()]` are taken once.
        let mut items = self.steady(&mut spot);
        let place = spot.again().place();
        let own = spot.ty.clone();
        let mut call = self.call_func(index, with_first(spot.read(), args), written, hint, span);
        let Type::Tuple(both) = call.ty.clone() else { return call };
        if let ExprKind::Block { items: first, .. } = &mut call.kind {
            // Arguments with names, in another order than the parameters
            let last = first.pop();
            items.append(first);
            call = last.unwrap_or(call);
        }
        // The arguments come first. Then the method gets the value itself and not a copy, because nobody reads the place meanwhile.
        if let ExprKind::Call(_, args) = &mut call.kind {
            for arg in args.iter_mut().skip(1).filter(|a| !matches!(a.kind, ExprKind::Const(_) | ExprKind::FuncRef(_))) {
                let slot = self.slot();
                let value = Box::new(replace(arg, ex(ExprKind::Local(slot), arg.ty.clone(), arg.span)));
                items.push(ex(ExprKind::Let { pat: Pat::Bind(slot), value }, Type::Unit, span));
            }
            args[0].kind = ExprKind::Take(place.clone());
        }
        let result = both[0].clone();
        let (first, second) = (self.slot(), self.slot());
        let pat = Pat::Tuple(vec![Pat::Bind(first), Pat::Bind(second)]);
        let new = ex(ExprKind::Local(second), own, span);
        items.push(ex(ExprKind::Let { pat, value: Box::new(call) }, Type::Unit, span));
        items.push(ex(ExprKind::Assign { place, op: None, value: Box::new(new) }, Type::Unit, span));
        items.push(ex(ExprKind::Local(first), result.clone(), span));
        ex(ExprKind::Block { items, value: true }, result, span)
    }

    /// A value where an interface is expected that its type has. None when this is not such a case.
    pub fn as_interface(&mut self, e: &Expr, have: &Type, want: &Type) -> Option<Expr> {
        let Type::Enum(of) = want else { return None };
        if !of.interface || matches!(have, Type::Enum(e) if e.name == of.name) {
            return None;
        }
        let args = self.face_args(have, &of.name)?;
        for (a, b) in args.iter().zip(&of.args) {
            if !self.unify(a, b) {
                return None;
            }
        }
        let span = e.span;
        let index = match have {
            Type::Own(_) => WIDEN,
            Type::Enum(from) if from.interface => {
                let slot = self.slot();
                for _ in 1..from.variants.len() {
                    self.slot();
                }
                return Some(widened(e.clone(), from, of, slot));
            }
            _ => {
                let (name, _) = name_of(have)?;
                match of.variants.iter().position(|(n, _)| n == name) {
                    Some(index) => {
                        self.unify(&of.variants[index].1[0].clone(), have);
                        index as u32
                    }
                    // The text of an abstract class is checked for an object that there never is.
                    None if self.classes.get(name).is_some_and(|c| c.is_abstract) => return Some(never(span)),
                    None => {
                        let msg = format!(
                            "a {} can be the type parameter of a function, and not a value of the type {}: {} does not say what stands for its own type parameters",
                            self.full(have),
                            of.name,
                            of.name
                        );
                        self.error("C023", span, msg);
                        return Some(crate::typing::bad(span));
                    }
                }
            }
        };
        Some(ex(ExprKind::Variant(index, vec![e.clone()]), want.clone(), span))
    }

    /// The bounds that are interfaces say what stands for other type parameters: `fn all<T, S: Store<T>>(store: S) -> [T]`
    pub fn solve_faces(&mut self) {
        for i in 0..self.f.faces.len() {
            let (face, ty) = (self.f.faces[i].face.clone(), self.f.faces[i].ty.clone());
            if face.args.is_empty() {
                continue;
            }
            let ty = self.shallow(&ty);
            if let Some(args) = self.face_args(&ty, &face.name) {
                for (a, b) in args.iter().zip(&face.args) {
                    self.try_unify(a, b);
                }
            }
        }
    }

    pub fn check_faces(&mut self) {
        for AskedFace { face, ty, what, span } in std::mem::take(&mut self.f.faces) {
            let ty = self.full(&ty);
            if matches!(ty, Type::Never | Type::Var(_)) {
                continue;
            }
            let fits = match self.face_args(&ty, &face.name) {
                Some(args) => args.iter().zip(&face.args).all(|(a, b)| self.unify(a, b)),
                None => false,
            };
            if !fits {
                let args = face.args.iter().map(|t| self.full(t)).collect();
                let face = Face { name: face.name, args };
                let msg = format!("{ty} is no {face}, which {what}{}", self.how_to_have(&ty, &face));
                if !self.errors.iter().any(|d| d.msg == msg) {
                    self.error("C023", span, msg);
                }
            }
        }
    }

    /// `: write struct Memory: Store`
    pub fn how_to_have(&self, ty: &Type, face: &Face) -> String {
        match ty {
            Type::Own(own) => format!(": write {}: {face}", own.name),
            Type::Record(s) if s.name.as_ref().is_some_and(|n| self.table.faces.contains_key(&**n)) => {
                format!(": write struct {}: {face} and its functions", s.name.as_deref().unwrap_or(""))
            }
            Type::Enum(e) if !e.interface => format!(": write enum {}: {face} and its functions", e.name),
            _ => String::new(),
        }
    }

    /// Does every type have what its interfaces ask for?
    pub fn check_methods(&mut self, p: &ast::Program) {
        for name in self.table.types.clone() {
            let faces = self.table.faces.get(&name).cloned().unwrap_or_default();
            let Some(ty) = self.named(&name, Span::default()).filter(|t| *t != Type::Never && !faces.is_empty()) else { continue };
            let mut missing: Vec<(Span, String, String)> = vec![];
            for (face, _) in &faces {
                let Some(args) = self.declared_args(&name, &face.text) else { continue };
                let wanted = p.funcs.iter().enumerate().filter(|(_, f)| f.owner.as_ref().is_some_and(|o| o.name.text == face.text));
                for (index, f) in wanted {
                    let types: Vec<Type> = [ty.clone()].into_iter().chain(args.iter().cloned()).collect();
                    let want = self.sigs[index].head(&types);
                    let bare = f.owner.as_ref().is_some_and(|o| o.bare);
                    match self.table.methods.get(&(name.clone(), f.name.text.clone())).copied() {
                        Some(own) => {
                            let types: Vec<Type> = owns(&ty).into_iter().map(Type::Own).collect();
                            let have = self.sigs[own as usize].head(&types);
                            if !have.fits(&want) {
                                let at = p.funcs[own as usize].name.span;
                                let mut msg =
                                    format!("{} asks for {}, and this is {}", face.text, want.text(&f.name.text), have.text(&f.name.text));
                                // In a family of classes `Self` is the class where the text stands, not the one that has it.
                                let family = self.classes.get(&name).is_some_and(|c| c.open || c.parent.is_some());
                                if family && format!("{:?}{:?}", f.params.get(1..), f.result).contains("\"Self\"") {
                                    msg = format!(
                                        "{} says Self in {}, which a class that extends another, or is extended, cannot have: use a struct",
                                        face.text, f.name.text
                                    );
                                }
                                self.error("C023", at, msg);
                            }
                        }
                        None if bare => missing.push((face.span, face.text.clone(), want.text(&f.name.text))),
                        None => {}
                    }
                }
            }
            if let Some((span, face, _)) = missing.first().cloned() {
                let heads: Vec<String> = missing.iter().filter(|m| m.1 == face).map(|m| m.2.clone()).collect();
                self.errors.push(Diag::new(
                    "C023",
                    span,
                    format!("{name} has to have {}, because {face} asks for it", heads.join(" and ")),
                ));
            }
        }
    }

    /// Calls of a method of an interface may reach the one of every type that has it.
    pub fn reached(&self, funcs: &mut [crate::typing::Touch]) {
        for ((face, word), index) in &self.table.methods {
            if !self.table.interfaces.contains_key(face) {
                continue;
            }
            for (name, faces) in &self.table.faces {
                if faces.iter().any(|(n, _)| n.text == *face) {
                    funcs[*index as usize].calls.extend(self.table.methods.get(&(name.clone(), word.clone())));
                }
            }
        }
    }

    /// For `mono`: what the interfaces of each type are, with the type parameters of the type in them
    pub fn resolver(&mut self) -> Resolver {
        let mut faces = HashMap::new();
        for name in self.table.types.clone() {
            for (face, _) in self.table.faces.get(&name).cloned().unwrap_or_default() {
                if let Some(args) = self.declared_args(&name, &face.text) {
                    let own = self.owners(&name);
                    faces.insert((name.clone(), face.text), (own, args));
                }
            }
        }
        Resolver { methods: self.table.methods.clone(), faces }
    }
}

/// An interface that a type has to have. `what` asks for it.
pub struct AskedFace {
    pub face: Face,
    pub ty: Type,
    pub what: String,
    pub span: Span,
}

/// The head of a method without what belongs to its type
pub struct Head {
    own: usize,
    receiver: Receiver,
    params: Vec<(String, Type)>,
    result: Type,
}

impl crate::Sig {
    /// What the function gives back when it runs
    pub fn gives(&self) -> Type {
        match (self.receiver, self.params.first()) {
            (Receiver::Change, Some((_, own))) => Type::Tuple(vec![self.result.clone(), own.clone()]),
            _ => self.result.clone(),
        }
    }

    /// `types` are for the type parameters that do not belong to the method. Its own become numbers, so that their names do not matter.
    fn head(&self, types: &[Type]) -> Head {
        let mine = self.generics.len().saturating_sub(types.len());
        let own = |i: usize| Type::Own(Arc::new(Own { name: format!("{}", i + 1).into(), bounds: vec![], faces: vec![] }));
        let all: Vec<Type> = types.iter().cloned().chain((0..mine).map(own)).collect();
        let go = |t: &Type| t.with(&self.generics, &all);
        let skip = usize::from(self.receiver != Receiver::None);
        let params = self.params.iter().skip(skip).map(|(n, t)| (n.clone(), go(t))).collect();
        Head { own: mine, receiver: self.receiver, params, result: go(&self.result) }
    }
}

impl Head {
    fn fits(&self, other: &Head) -> bool {
        let same = |a: &Type, b: &Type| a == b && !matches!((a, b), (Type::Record(a), Type::Record(b)) if two_names(a, b));
        self.own == other.own
            && self.receiver == other.receiver
            && self.params.len() == other.params.len()
            && self.params.iter().zip(&other.params).all(|((_, a), (_, b))| same(a, b))
            && same(&self.result, &other.result)
    }

    fn text(&self, name: &str) -> String {
        let receiver = match self.receiver {
            Receiver::None => vec![],
            Receiver::Read => vec!["self".to_string()],
            Receiver::Change => vec!["mut self".to_string()],
        };
        let params: Vec<String> = receiver.into_iter().chain(self.params.iter().map(|(n, t)| format!("{n}: {t}"))).collect();
        let result = if self.result == Type::Unit { String::new() } else { format!(" -> {}", self.result) };
        format!("fn {name}({}){result}", params.join(", "))
    }
}

/// Finds the function behind a method of an interface when the types are known
#[derive(Default)]
pub struct Resolver {
    methods: HashMap<(String, String), u32>,
    /// By the type and the interface: the type parameters of the type, and what the interface gets, with them in it
    faces: HashMap<(String, String), Known>,
}

type Known = (Vec<Arc<Own>>, Vec<Type>);

/// What a use of a function comes to
pub enum Found {
    /// This function, with these types
    Plain(u32, Vec<Type>),
    /// One of several, and the value says which: a function that looks
    Look,
}

impl Resolver {
    /// `types` are those of the function `index`, the method `word` of an interface
    pub fn find(&self, word: &str, outer: usize, index: u32, types: &[Type]) -> Found {
        if is_interface(&types[0]) {
            return Found::Look;
        }
        let own = name_of(&types[0]).and_then(|(name, args)| Some((*self.methods.get(&(name.to_string(), word.to_string()))?, args)));
        match own {
            Some((index, args)) => Found::Plain(index, args.iter().chain(&types[outer..]).cloned().collect()),
            None => Found::Plain(index, types.to_vec()),
        }
    }

    /// Is this type a `face` with these types?
    pub fn has(&self, ty: &Type, face: &str, args: &[Type]) -> bool {
        let Some((name, own)) = name_of(ty) else { return false };
        let Some((params, types)) = self.faces.get(&(name.to_string(), face.to_string())) else { return false };
        types.iter().map(|t| t.with(params, own)).eq(args.iter().cloned())
    }
}

/// The body of a method of an interface for a value of the type of that interface: it looks which type it is, and calls the method of that
/// one. `number` gives the function for a use.
pub fn looks(
    func: &mut Func,
    face: &str,
    types: &[Type],
    has: &dyn Fn(&Type, &str, &[Type]) -> bool,
    outer: usize,
    changes: bool,
    number: &mut dyn FnMut(Vec<Type>) -> u32,
) {
    let Type::Enum(of) = &types[0] else { return };
    let span = func.span;
    let (value, params) = (func.params, func.params as usize);
    let result = match &func.result {
        Type::Tuple(both) if changes => both[0].clone(),
        ty => ty.clone(),
    };
    let arms = of.variants.iter().enumerate().map(|(i, (_, inner))| {
        let inner = inner[0].clone();
        let value = value + 3 * i as u32;
        let body = if has(&inner, face, &types[1..outer]) {
            let index = number([inner.clone()].into_iter().chain(types[1..].iter().cloned()).collect());
            let first = ex(ExprKind::Local(value), inner.clone(), span);
            let rest = (1..params).map(|p| ex(ExprKind::Local(p as u32), func.types[p].clone(), span));
            let args = [first].into_iter().chain(rest).collect();
            if changes {
                let ty = Type::Tuple(vec![result.clone(), inner.clone()]);
                let call = ex(ExprKind::Call(index, args), ty, span);
                let pat = Pat::Tuple(vec![Pat::Bind(value + 1), Pat::Bind(value + 2)]);
                let new = ex(ExprKind::Variant(i as u32, vec![ex(ExprKind::Local(value + 2), inner, span)]), types[0].clone(), span);
                let both = ex(ExprKind::Tuple(vec![ex(ExprKind::Local(value + 1), result.clone(), span), new]), func.result.clone(), span);
                let keep = ex(ExprKind::Let { pat, value: Box::new(call) }, Type::Unit, span);
                ex(ExprKind::Block { items: vec![keep, both], value: true }, func.result.clone(), span)
            } else {
                ex(ExprKind::Call(index, args), func.result.clone(), span)
            }
        } else {
            never(span)
        };
        Arm { pat: Pat::Variant(i as u32, vec![Pat::Bind(value)]), guard: None, body }
    });
    let arms: Vec<Arm> = arms.collect();
    let own = if changes { ExprKind::Take(hir::Place { slot: 0, path: vec![], span, before: vec![] }) } else { ExprKind::Local(0) };
    let value = Box::new(ex(own, types[0].clone(), span));
    func.body = match arms.is_empty() {
        true => never(span),
        false => ex(ExprKind::Match { value, arms }, func.result.clone(), span),
    };
    func.result_slot = func.params + 3 * of.variants.len() as u32;
    func.slots = func.result_slot + 1;
    (func.requires, func.ensures, func.slot_names) = (vec![], vec![], vec![]);
}
