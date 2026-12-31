//! Names, types and effects: from the tree of the parser to the one that the machine runs. What passes here cannot mix up types.
mod calls;
mod classes;
mod consts;
mod effects;
mod expr;
mod generics;
mod habits;
mod methods;
mod mono;
mod pattern;
mod routes;
mod rules;
use routes::On;
mod settle;
mod sql;
mod typing;
mod unread;
mod waiting;
mod wants;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tanda_core::ast::{self, Receiver, TypeExpr, TypeKind};
use tanda_core::types::{Defaults, EnumType, Guard, Own, Shape};
use tanda_core::{builtins, closest, hir, Diag, Extern, Sources, Span, Type, Value};
use typing::Fun;

/// At most this many messages: what follows is often a result of the first ones.
const MOST: usize = 10;

/// A program of one file
pub fn check(program: &ast::Program, source: &str) -> Result<hir::Program, Vec<Diag>> {
    check_all(program, &Sources::new(source))
}

/// A program with the files that it uses, as `tanda_syntax::load` read them
pub fn check_all(program: &ast::Program, sources: &Sources) -> Result<hir::Program, Vec<Diag>> {
    // Expressions nest as deep as the parser allows, and this walks them with calls: more room than a thread has by default.
    std::thread::scope(|scope| {
        let run = || check_here(program, sources);
        match std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, run) {
            Ok(handle) => handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(_) => check_here(program, sources),
        }
    })
}

/// Checks on the caller stack. Call only from a thread that already has a large stack (e.g. 256 MB).
pub fn check_here(program: &ast::Program, sources: &Sources) -> Result<hir::Program, Vec<Diag>> {
    let none = classes::Classes::default();
    let Some((program, classes, errors)) = classes::expand(program) else { return Cx::new(sources, &none).program(program) };
    let mut cx = Cx::new(sources, &classes);
    cx.errors = errors;
    cx.program(&program)
}

/// A function of the program as its callers see it.
pub(crate) struct Sig {
    pub name: String,
    /// Its type parameters
    pub generics: Vec<Arc<Own>>,
    pub params: Vec<(String, Type)>,
    /// The values of the last parameters, for calls that leave them out, and how they are written
    pub defaults: Vec<(Value, String)>,
    pub result: Type,
    pub receiver: Receiver,
    /// For a method of an interface: the interface, the name, and how many type parameters are not its own
    pub face: Option<(String, String, usize)>,
}

/// A function of a library, with the names of its parameters for messages.
pub(crate) struct Foreign {
    pub what: Arc<Extern>,
    pub params: Vec<String>,
}

enum Named<'a> {
    Alias(&'a ast::AliasDecl),
    Struct(&'a ast::StructDecl),
    Enum(&'a ast::EnumDecl),
    Interface,
    /// Being resolved: seeing it again means that it contains itself.
    Open,
    Done(Type),
}

enum Constant<'a> {
    Todo(&'a ast::ConstDecl),
    Open,
    Done(Value, Type),
}

pub(crate) struct Cx<'a> {
    /// The texts of all files. A `Span` is a place in it.
    pub source: &'a str,
    pub files: &'a Sources<'a>,
    types: HashMap<&'a str, Named<'a>>,
    /// The type parameters of `type Rows<T> = [T];`
    aliases: HashMap<&'a str, Vec<Arc<Own>>>,
    consts: HashMap<&'a str, Constant<'a>>,
    pub funcs: HashMap<&'a str, u32>,
    pub sigs: Vec<Sig>,
    pub externs: HashMap<&'a str, u32>,
    pub foreign: Vec<Foreign>,
    /// Methods and interfaces
    pub table: methods::Table,
    /// What is known about the classes of the program
    pub classes: &'a classes::Classes,
    /// The functions that have a head and no body
    pub bare: HashSet<u32>,
    /// The class whose text is checked now, and whether it is the function that makes it
    pub inside: Option<&'a str>,
    pub making: bool,
    pub errors: Vec<Diag>,
    /// The type parameters that have a meaning here
    pub own: Vec<Arc<Own>>,
    /// Where each type parameter was written
    pub own_places: Vec<(Arc<Own>, Span)>,
    /// Every use of a generic function, with final types
    pub uses: Vec<generics::Use>,
    /// Which type parameters a function compares or shows
    pub plain: mono::Plain,
    /// See `Fun::replaced`, with the number of the function in which it stands
    pub replaced: Vec<(Option<Type>, Span, bool, Option<u32>)>,
    /// The functions that the program itself may call. The others are for tests.
    pub alive: HashSet<u32>,
    /// The number of the function that is being checked
    pub index: Option<u32>,
    /// Unknown names that were already reported
    unknown: HashSet<String>,
    /// The function that is being checked
    pub f: Fun,
    /// The value of the next expression is not used, so its branches may differ.
    pub discard: bool,
    /// The label of the loop that is checked next
    pub label: Option<String>,
    /// The name that a `let` gives the lambda that is checked now
    pub binding: Option<String>,
}

impl<'a> Cx<'a> {
    fn new(files: &'a Sources<'a>, classes: &'a classes::Classes) -> Self {
        Cx {
            source: files.text(),
            files,
            types: HashMap::new(),
            aliases: HashMap::new(),
            consts: HashMap::new(),
            funcs: HashMap::new(),
            sigs: vec![],
            externs: HashMap::new(),
            foreign: vec![],
            table: methods::Table::default(),
            classes,
            bare: HashSet::new(),
            inside: None,
            making: false,
            errors: vec![],
            own: vec![],
            own_places: vec![],
            uses: vec![],
            plain: HashMap::new(),
            replaced: vec![],
            alive: HashSet::new(),
            index: None,
            unknown: HashSet::new(),
            f: Fun::default(),
            discard: false,
            label: None,
            binding: None,
        }
    }

    fn program(mut self, p: &'a ast::Program) -> Result<hir::Program, Vec<Diag>> {
        let bare = |(_, f): &(usize, &ast::FnDecl)| f.owner.as_ref().is_some_and(|o| o.bare);
        self.bare = p.funcs.iter().enumerate().filter(bare).map(|(i, _)| i as u32).collect();
        self.declare(p);
        self.declare_methods(p);
        for i in &p.interfaces {
            self.table.interfaces.insert(i.name.text.clone(), vec![]);
        }
        for i in &p.interfaces {
            let own = self.type_params(&i.generics);
            self.table.interfaces.insert(i.name.text.clone(), own);
        }
        for a in &p.aliases {
            self.named(&a.name.text, a.name.span);
        }
        for s in &p.structs {
            self.named(&s.name.text, s.name.span);
        }
        for e in &p.enums {
            self.named(&e.name.text, e.name.span);
        }
        for f in &p.funcs {
            let generics = self.type_params(&f.generics);
            let (params, result) = self.within(&generics, |cx| {
                let mut params: Vec<(String, Type)> = vec![];
                for (name, ty) in &f.params {
                    if params.iter().any(|(n, _)| *n == name.text) {
                        cx.error("C011", name.span, format!("{} is there twice", name.text));
                    }
                    params.push((name.text.clone(), cx.type_of(ty, false)));
                }
                (params, f.result.as_ref().map_or(Type::Unit, |t| cx.type_of(t, false)))
            });
            // How many there are has to be known before the first call is looked at.
            let defaults = vec![(Value::Unit, "...".into()); f.defaults.len()];
            let word = f.name.text.split('^').next().unwrap_or_default();
            let name = f.owner.as_ref().map_or(word.to_string(), |o| format!("{}::{word}", o.name.text.trim_end_matches('!')));
            let receiver = f.owner.as_ref().map_or(Receiver::None, |o| o.receiver);
            let face = f.owner.as_ref().filter(|o| o.interface).map(|o| (o.name.text.clone(), f.name.text.clone(), o.generics));
            self.sigs.push(Sig { name, generics, params, defaults, result, receiver, face });
        }
        self.check_methods(p);
        self.check_wants();
        for c in &p.consts {
            self.constant(&c.name.text, c.name.span);
        }
        for (i, f) in p.funcs.iter().enumerate() {
            let needed = f.params.len() - f.defaults.len();
            for (k, e) in f.defaults.iter().enumerate() {
                let ty = self.sigs[i].params[needed + k].1.clone();
                let what = "the value of a parameter";
                let (value, _) = self.fixed(e, what, |_| Some(ty)).unwrap_or((Value::Unit, Type::Never));
                let text = self.text(e.span);
                let text = if text.contains('\n') || text.chars().count() > 40 { "..." } else { text }.to_string();
                self.sigs[i].defaults[k] = (value, text);
            }
        }

        let mut uses = effects::Uses::default();
        let mut funcs = vec![];
        for (i, f) in p.funcs.iter().enumerate() {
            self.index = Some(i as u32);
            let generics = self.sigs[i].generics.clone();
            let classes = self.classes;
            (self.inside, self.making) = (classes.inside(i), classes.made.contains_key(&(i as u32)));
            let func = self.within(&generics, |cx| cx.func(f, i));
            (self.index, self.inside, self.making) = (None, None, false);
            uses.funcs.push(std::mem::take(&mut self.f.touch));
            funcs.push(func);
        }
        let main = self.main(p);
        uses.roots.push(std::mem::take(&mut self.f.touch));
        let mut tests = vec![];
        for t in &p.tests {
            let func = self.body(&t.name, &t.body, t.span, Some(Type::Unit));
            uses.roots.push(std::mem::take(&mut self.f.touch));
            tests.push((t.name.clone(), func));
        }
        self.check_imports(p);
        let (mut routes, mut places, mut services, mut jobs) = self.check_attrs(p);
        let mut rules = self.rules(p);
        self.reached(&mut uses.funcs);
        let needs = self.effects(p, &uses, &routes, &places, &services, &jobs, &rules);
        self.uses_of_services(&services);

        let mut main = main;
        let made = if self.errors.is_empty() {
            let rest = [&mut main].into_iter().chain(tests.iter_mut().map(|(_, f)| f)).collect();
            let resolver = self.resolver();
            mono::make(&self.sigs, &self.uses, &self.plain, (&resolver, self.classes), funcs, rest)
        } else {
            Err(vec![])
        };
        let made = made.map_err(|errors| self.errors.extend(errors));
        if let Ok(mono::Made { funcs, generics, numbers }) = made {
            for route in &mut routes {
                let number = |index: u32| numbers[index as usize].unwrap_or(0);
                route.func = number(route.func);
                route.around.hooks_mut().for_each(|hook| hook.func = number(hook.func));
            }
            for hook in places.iter_mut().flat_map(|place| place.around.hooks_mut()) {
                hook.func = numbers[hook.func as usize].unwrap_or(0);
            }
            for check in rules.iter_mut().flat_map(|rules| &mut rules.checks) {
                *check = numbers[*check as usize].unwrap_or(0);
            }
            for service in &mut services {
                service.func = numbers[service.func as usize].unwrap_or(0);
            }
            for job in &mut jobs {
                job.func = numbers[job.func as usize].unwrap_or(0);
            }
            // Each function once, however many routes it stands around.
            let mut told = std::collections::HashSet::new();
            for route in &routes {
                let above: Vec<_> =
                    places.iter().filter(|place| routes::may_cover(&place.path, &route.path)).map(|place| &place.around).collect();
                for (span, why) in unread::readers(route, &above, &services, &funcs) {
                    if told.insert(span.start) {
                        self.errors.push(Diag::new("C023", span, why));
                    }
                }
            }
            if !self.errors.is_empty() {
                self.errors.sort_by_key(|d| d.span.start);
                return Err(self.errors);
            }
            let externs = self.foreign.into_iter().map(|f| f.what).collect();
            return Ok(hir::Program { needs, funcs, generics, externs, routes, places, services, jobs, rules, main, tests });
        }
        // The missing `needs` goes first: its place is the top of the file.
        self.errors.sort_by_key(|d| (d.code != "C060", d.span.start));
        self.errors.dedup_by(|a, b| a.code == b.code && a.span == b.span);
        self.errors.truncate(MOST);
        Err(self.errors)
    }

    fn declare(&mut self, p: &'a ast::Program) {
        let mut seen: HashMap<&str, Span> = HashMap::new();
        let names = (p.consts.iter().map(|c| &c.name)).chain(p.structs.iter().map(|s| &s.name));
        let names = names
            .chain(p.enums.iter().map(|e| &e.name))
            .chain(p.interfaces.iter().map(|i| &i.name))
            .chain(p.aliases.iter().map(|a| &a.name));
        let made = &self.classes.made;
        let own = |(i, f): &(usize, &ast::FnDecl)| f.owner.is_none() && !made.contains_key(&(*i as u32));
        let names = names.chain(p.funcs.iter().enumerate().filter(own).map(|(_, f)| &f.name));
        let names = names.chain(p.externs.iter().map(|f| &f.name));
        for name in names {
            if let Some(other) = seen.insert(&name.text, name.span) {
                let (first, later) = if other.start < name.span.start { (other, name.span) } else { (name.span, other) };
                let (line, _) = self.files.place(first);
                let (at, msg) = match (self.files.other(first), self.files.other(later)) {
                    // The program itself is what its author can change.
                    (None, Some(file)) => (first, format!("also in line {} of {file}", self.files.place(later).0)),
                    (Some(file), _) if !self.files.same_file(first, later) => (later, format!("first in line {line} of {file}")),
                    _ => (later, format!("first in line {line}")),
                };
                self.error("C011", at, format!("{} is defined twice, {msg}", name.text));
            }
        }
        for c in &p.consts {
            self.consts.insert(&c.name.text, Constant::Todo(c));
        }
        let classes = self.classes;
        for (i, f) in p.funcs.iter().enumerate().filter(|(i, f)| f.owner.is_none() && !classes.made.contains_key(&(*i as u32))) {
            self.funcs.insert(&f.name.text, i as u32);
        }
        for (name, number) in &classes.makers {
            self.funcs.insert(name, *number);
        }
        for (i, f) in p.externs.iter().enumerate() {
            self.externs.insert(&f.name.text, i as u32);
            let (params, types) = f.params.iter().map(|(name, ty)| (name.text.clone(), *ty)).unzip();
            let (lib, name) = (Arc::from(&*f.lib.0), Arc::from(&*f.name.text));
            self.foreign.push(Foreign { what: Arc::new(Extern { lib, name, params: types, result: f.result, span: f.span }), params });
        }
        let own = p.structs.iter().map(|s| (&s.name, Named::Struct(s))).chain(p.enums.iter().map(|e| (&e.name, Named::Enum(e))));
        let own = own.chain(p.aliases.iter().map(|a| (&a.name, Named::Alias(a))));
        let own = own.chain(p.interfaces.iter().map(|i| (&i.name, Named::Interface)));
        for (name, decl) in own {
            if typing::plain_type(&name.text).is_some() || matches!(name.text.as_str(), "Option" | "Result" | "Shared") {
                self.error("C011", name.span, format!("{} is a type of the language: take another name", name.text));
            }
            self.types.insert(&name.text, decl);
        }
    }

    pub fn error(&mut self, code: &'static str, span: Span, msg: impl Into<String>) {
        self.errors.push(Diag::new(code, span, msg));
    }

    /// `no name "siez", did you mean "size"?` with the fix that replaces only the name. Each unknown name is reported once.
    pub fn unknown(&mut self, code: &'static str, what: &str, name: &str, span: Span, others: &[&str], hint: &str) {
        if code == "C010" && !self.unknown.insert(name.to_string()) {
            return;
        }
        let near = closest(name, others.iter().copied());
        let mut diag = Diag::new(code, span, what);
        if let Some(near) = near {
            diag.msg.push_str(&format!(", did you mean \"{near}\"?"));
            diag = diag.fix(span, near);
        } else if !hint.is_empty() {
            diag.msg.push_str(": ");
            diag.msg.push_str(hint);
        }
        self.errors.push(diag);
    }

    /// The type of a struct, an enum or a record of the builtins. A generic one has its type parameters in it, see `opened_named`.
    pub fn named(&mut self, name: &str, span: Span) -> Option<Type> {
        let Some((&key, state)) = self.types.get_key_value(name) else { return tanda_core::types::record(name) };
        let ty = match state {
            Named::Done(ty) => return Some(ty.clone()),
            Named::Open => {
                let open = |face: &&String| matches!(self.types.get(face.as_str()), Some(Named::Open));
                let msg = match self.table.interfaces.keys().filter(open).min() {
                    Some(face) if face.ends_with('!') => {
                        let face = face.trim_end_matches('!');
                        format!("a {face}, or what extends it, cannot keep a {face} inside, not even through other types: keep positions in a list instead")
                    }
                    Some(face) => {
                        format!("a type that has the interface {face} cannot keep a {face} inside: write a type parameter, as in struct Logged<S: {face}>")
                    }
                    None => format!("{name} contains itself, and its size would have no end: keep positions in a list instead"),
                };
                if !self.errors.iter().any(|d| d.msg == msg) {
                    self.error("C023", span, msg);
                }
                Type::Never
            }
            Named::Alias(decl) => {
                let decl = *decl;
                self.types.insert(key, Named::Open);
                let own = self.type_params(&decl.generics);
                let ty = self.within(&own, |cx| cx.type_of(&decl.ty, false));
                self.aliases.insert(key, own);
                ty
            }
            Named::Struct(decl) => {
                let decl = *decl;
                self.types.insert(key, Named::Open);
                let own = self.type_params(&decl.generics);
                let fields = self.within(&own, |cx| {
                    let mut fields: Vec<(Arc<str>, Type)> = vec![];
                    for (field, ty) in &decl.fields {
                        if fields.iter().any(|(n, _)| **n == *field.text) {
                            cx.error("C011", field.span, format!("{} is there twice in {name}", field.text));
                        }
                        fields.push((Arc::from(&*field.text), cx.type_of(ty, false)));
                    }
                    fields
                });
                let defaults = match decl.defaults.iter().any(Option::is_some) {
                    true => self.within(&own, |cx| {
                        let value = |(e, (_, ty)): (&Option<ast::Expr>, &(Arc<str>, Type))| {
                            let ty = ty.clone();
                            e.as_ref().map(|e| cx.fixed(e, "the value of a field", |_| Some(ty)).map_or(Value::Unit, |(value, _)| value))
                        };
                        decl.defaults.iter().zip(&fields).map(value).collect()
                    }),
                    false => vec![],
                };
                let args = own.into_iter().map(Type::Own).collect();
                let guard = self.classes.get(name).map_or(Guard::Open, |c| c.guard);
                Type::Record(Arc::new(Shape { name: Some(Arc::from(name)), args, fields, defaults: Defaults(defaults), guard }))
            }
            Named::Enum(decl) => {
                let decl = *decl;
                self.types.insert(key, Named::Open);
                let own = self.type_params(&decl.generics);
                let variants = self.within(&own, |cx| {
                    let mut variants: Vec<(Arc<str>, Vec<Type>)> = vec![];
                    for (variant, args) in &decl.variants {
                        if variants.iter().any(|(n, _)| **n == *variant.text) {
                            cx.error("C011", variant.span, format!("{} is there twice in {name}", variant.text));
                        }
                        variants.push((Arc::from(&*variant.text), args.iter().map(|t| cx.type_of(t, false)).collect()));
                    }
                    variants
                });
                let args = own.into_iter().map(Type::Own).collect();
                Type::Enum(Arc::new(EnumType { name: Arc::from(name), args, interface: false, variants }))
            }
            Named::Interface => {
                self.types.insert(key, Named::Open);
                self.interface_type(name)
            }
        };
        self.types.insert(key, Named::Done(ty.clone()));
        Some(ty)
    }

    /// `open`: `_` is allowed, and stands for a type to find out.
    pub fn type_of(&mut self, t: &TypeExpr, open: bool) -> Type {
        let boxed = |cx: &mut Self, t: &TypeExpr| Box::new(cx.type_of(t, open));
        match &t.kind {
            TypeKind::List(item) => Type::List(boxed(self, item)),
            TypeKind::Map(k, v) => {
                let (k, v) = (boxed(self, k), boxed(self, v));
                self.map_type(k, v, t.span)
            }
            TypeKind::Record(fields) => {
                let mut out: Vec<(Arc<str>, Type)> = vec![];
                for (name, ty) in fields {
                    if out.iter().any(|(n, _)| **n == *name.text) {
                        self.error("C011", name.span, format!("{} is there twice", name.text));
                    }
                    out.push((Arc::from(&*name.text), self.type_of(ty, open)));
                }
                Type::Record(Arc::new(Shape { name: None, args: vec![], fields: out, defaults: Defaults::default(), guard: Guard::Open }))
            }
            TypeKind::Tuple(items) if items.is_empty() => Type::Unit,
            TypeKind::Tuple(items) => Type::Tuple(items.iter().map(|t| self.type_of(t, open)).collect()),
            TypeKind::Fn(params, result) => {
                let params = params.iter().map(|t| self.type_of(t, open)).collect();
                Type::Fn(params, boxed(self, result))
            }
            TypeKind::Infer if open => self.fresh(),
            TypeKind::Infer => {
                self.error("C024", t.span, "_ cannot stand here: write the type");
                Type::Never
            }
            TypeKind::Name(name, args) => {
                // `Product^` is exactly a Product, and `Product` also what extends it.
                let classes = self.classes;
                let name = match name.strip_suffix('^') {
                    Some(exact) => exact,
                    None => classes.get(name).filter(|c| c.open).map_or(name.as_str(), |c| c.sum.as_str()),
                };
                let mut args: Vec<Type> = args.iter().map(|t| self.type_of(t, open)).collect();
                let count = args.len();
                let mut next = || Box::new(args.remove(0));
                match (name, count) {
                    ("Option", 1) => return Type::Option(next()),
                    ("Shared", 1) => {
                        let inside = next();
                        self.want(wants::Want::Kept, &inside, t.span);
                        return Type::Shared(inside);
                    }
                    ("Result", 1) => return Type::Result(next(), Box::new(Type::Str)),
                    ("Result", 2) => return Type::Result(next(), next()),
                    ("Vec" | "List" | "list", 1) => return Type::List(next()),
                    ("HashMap" | "BTreeMap" | "Map" | "dict", 2) => {
                        let (k, v) = (next(), next());
                        return self.map_type(k, v, t.span);
                    }
                    ("Option" | "Vec" | "Shared", _) => {
                        self.error("C022", t.span, format!("{name} takes 1 type, found {count}"));
                        return Type::Never;
                    }
                    ("Result" | "HashMap" | "BTreeMap", _) => {
                        self.error("C022", t.span, format!("{name} takes 2 types, found {count}"));
                        return Type::Never;
                    }
                    _ => {}
                }
                if let Some(own) = self.own.iter().find(|o| *o.name == *name).cloned() {
                    if count > 0 {
                        self.error("C022", t.span, format!("{name} takes no types, found {count}"));
                    }
                    return Type::Own(own);
                }
                let found = if self.types.contains_key(name) { self.named(name, t.span) } else { typing::plain_type(name) };
                let found = found.or_else(|| self.named(name, t.span));
                let own = found.as_ref().map_or(vec![], |ty| self.owns_of(name, ty));
                match found {
                    Some(ty) if !own.is_empty() => {
                        if count == 0 && open {
                            let types = self.opened(&own, name, t.span);
                            return ty.with(&own, &types);
                        }
                        if count != own.len() {
                            let names: Vec<&str> = own.iter().map(|o| &*o.name).collect();
                            let msg = format!(
                                "{name} takes {}, found {count}: write {name}<{}> with types in their place",
                                expr::count(own.len(), "type"),
                                names.join(", ")
                            );
                            self.error("C022", t.span, msg);
                            return Type::Never;
                        }
                        self.ask(&own, &args, name, t.span);
                        ty.with(&own, &args)
                    }
                    Some(ty) if count == 0 || ty == Type::Never => ty,
                    Some(_) => {
                        let name = name.trim_end_matches('!');
                        self.error("C022", t.span, format!("{name} takes no types, found {count}"));
                        Type::Never
                    }
                    None => {
                        let own: Vec<&str> = self.types.keys().copied().filter(|n| !n.ends_with('!')).collect();
                        let known = [
                            "Int",
                            "Float",
                            "Str",
                            "Bool",
                            "Bytes",
                            "Json",
                            "Range",
                            "Ptr",
                            "Option",
                            "Result",
                            "File",
                            "Hit",
                            "Out",
                            "Resp",
                            "Gamepad",
                            "HttpRequest",
                            "HttpResponse",
                            "HtmlNode",
                            "Form",
                            "Upload",
                            "Obj",
                        ];
                        let open = tanda_core::open::KINDS.iter().map(|k| k.name);
                        let scope: Vec<Arc<str>> = self.own.iter().map(|o| o.name.clone()).collect();
                        let names: Vec<&str> = own.into_iter().chain(known).chain(open).chain(scope.iter().map(|s| &**s)).collect();
                        let hint = if name.contains("Set") { "there are no sets, a list with .unique() does that" } else { "" };
                        self.unknown("C010", &format!("no type \"{name}\""), name, t.span, &names, hint);
                        Type::Never
                    }
                }
            }
        }
    }

    fn map_type(&mut self, k: Box<Type>, v: Box<Type>, span: Span) -> Type {
        self.want(wants::Want::Key, &k, span);
        Type::Map(k, v)
    }

    /// The value of a constant. Constants may use each other in any order.
    pub fn constant(&mut self, name: &str, span: Span) -> Option<(Value, Type)> {
        let (&key, state) = self.consts.get_key_value(name)?;
        let decl = match state {
            Constant::Done(value, ty) => return Some((value.clone(), ty.clone())),
            Constant::Open => {
                self.error("C010", span, format!("the constant {name} needs its own value"));
                return Some((Value::Unit, Type::Never));
            }
            Constant::Todo(decl) => *decl,
        };
        self.consts.insert(key, Constant::Open);
        let ty = |cx: &mut Self| decl.ty.as_ref().map(|ty| cx.type_of(ty, true));
        let done = self.fixed(&decl.value, "a const", ty).unwrap_or((Value::Unit, Type::Never));
        self.consts.insert(key, Constant::Done(done.0.clone(), done.1.clone()));
        Some(done)
    }

    /// The value of a constant expression, which nobody has to run. `what` it is for the message.
    fn fixed(&mut self, e: &ast::Expr, what: &str, ty: impl FnOnce(&mut Self) -> Option<Type>) -> Option<(Value, Type)> {
        let outer = std::mem::take(&mut self.f);
        let before = self.errors.len();
        let ret = self.fresh();
        self.enter(typing::Kind::Const, ret);
        let mut value = match ty(self) {
            Some(ty) => {
                let value = self.check(e, &ty);
                hir::Expr { ty, ..value }
            }
            None => self.expr(e, None),
        };
        self.leave();
        self.close(before);
        self.settle(&mut value, 0);
        let mut done = None;
        if self.errors.len() == before {
            match consts::eval(&value, what).and_then(|v| consts::fits(&v, value.span).map(|()| v)) {
                Ok(v) => done = Some((v, value.ty)),
                Err(diag) => self.errors.extend(diag),
            }
        }
        self.f = outer;
        done
    }

    pub fn is_constant(&self, name: &str) -> bool {
        self.consts.contains_key(name)
    }

    fn func(&mut self, f: &'a ast::FnDecl, index: usize) -> hir::Func {
        self.f = Fun::default();
        let before = self.errors.len();
        let result = self.sigs[index].result.clone();
        let params = self.sigs[index].params.clone();
        let change = (self.sigs[index].receiver == Receiver::Change).then(|| params[0].1.clone());
        let bare = f.owner.as_ref().is_some_and(|o| o.bare);
        self.enter(typing::Kind::Contract, result.clone());
        for ((name, ty), (at, _)) in params.iter().zip(&f.params) {
            self.bind(name, ty.clone(), false, at.span);
            self.param_place(f.body.span);
        }
        self.seal(params.len() as u32);
        let result_slot = self.slot();
        self.f.touch.contract = true;
        let requires = f.requires.iter().map(|e| self.condition(e)).collect::<Vec<_>>();
        // With `mut self` the function gives back both, and `self` is the one that comes out.
        let after = change.clone().filter(|_| !f.ensures.is_empty()).map(|ty| (self.slot(), self.slot(), ty));
        self.bind_at("result", result.clone(), after.as_ref().map_or(result_slot, |a| a.0));
        if let Some((_, slot, ty)) = &after {
            self.bind_at("self", ty.clone(), *slot);
        }
        let ensures = f.ensures.iter().map(|e| self.condition(e)).collect::<Vec<_>>();
        if after.is_some() {
            self.unbind();
        }
        self.unbind();
        self.finish_jobs(before);
        self.f.touch.contract = false;
        self.kind(typing::Kind::Fn);

        let this = change.as_ref().map(|ty| self.bind("self", ty.clone(), true, f.params[0].0.span));
        let mut body = if bare { methods::never(f.name.span) } else { self.block(&f.body, Some(&result), false) };
        let end = f.body.tail.as_ref().map_or(f.body.span, |t| t.span);
        if body.ty == Type::Unit && !matches!(result, Type::Unit | Type::Never) {
            let last = f.body.stmts.last();
            let hint = match last {
                Some(ast::Stmt::Expr(_)) if f.body.tail.is_none() => ": leave out the last ;",
                _ => "",
            };
            let at = if f.body.tail.is_some() { end } else { f.name.span };
            self.error("C023", at, format!("{} has to give back {result}, and ends without a value{hint}", f.name.text));
        } else if f.result.is_none() && !matches!(self.known(&body.ty), Type::Unit | Type::Never) {
            let ty = self.full(&body.ty);
            let mut diag =
                Diag::new("C023", end, format!("{} gives back {ty} and does not say so: write -> {ty} after its parameters", f.name.text));
            if f.requires.is_empty() && f.ensures.is_empty() && !matches!(ty, Type::Var(_)) {
                diag = diag.fix(Span::new(f.body.span.start as usize, f.body.span.start as usize), format!("-> {ty} "));
            }
            self.errors.push(diag);
        } else {
            body = self.coerce(body, &result);
        }
        self.leave();
        self.close(before);
        let mut func = hir::Func {
            attrs: f
                .attrs
                .iter()
                .map(|a| hir::Attr { name: a.name.text.clone(), args: a.args.iter().map(|(s, _)| s.clone()).collect(), span: a.span })
                .collect(),
            name: self.sigs[index].name.clone(),
            params: params.len() as u32,
            types: params.into_iter().map(|(_, ty)| ty).collect(),
            slots: 0,
            result,
            requires,
            ensures,
            result_slot,
            body,
            span: f.span,
            slot_names: vec![],
        };
        func.requires.iter_mut().chain(&mut func.ensures).for_each(|e| self.settle(e, 0));
        self.settle(&mut func.body, 0);
        func.slots = self.f.slots[0];
        func.slot_names = self.slot_infos(0, f.body.span);
        if let (Some(slot), Some(ty)) = (this, &change) {
            methods::gives_self(&mut func, slot, ty);
            if let Some((result, own, _)) = after {
                methods::both_sides(&mut func, result, own);
            }
        }
        func
    }

    /// One condition of a contract
    fn condition(&mut self, e: &'a ast::Expr) -> hir::Expr {
        if matches!(e.kind, ast::ExprKind::Str(_) | ast::ExprKind::Interp(_)) {
            self.error("C023", e.span, "a contract has no message: leave this text out, the error shows the condition and its values");
            return self.check(e, &Type::Str);
        }
        self.check(e, &Type::Bool)
    }

    /// The statements outside of functions, or `fn main()` when there are none.
    fn main(&mut self, p: &ast::Program) -> hir::Func {
        let mut func = self.body("main", &p.main, p.main.span, None);
        let mut ends = p.main.tail.as_ref().map_or(p.main.span, |e| e.span);
        if p.main.stmts.is_empty() && p.main.tail.is_none() {
            // A `main` of another file is a function like any other.
            let own = |index: &&u32| self.files.other(p.funcs[**index as usize].name.span).is_none();
            if let Some(&index) = self.funcs.get("main").filter(own) {
                let sig = &self.sigs[index as usize];
                if sig.params.is_empty() && sig.generics.is_empty() {
                    let span = p.funcs[index as usize].span;
                    func.result = sig.result.clone();
                    ends = p.funcs[index as usize].name.span;
                    func.body = hir::Expr { kind: hir::ExprKind::Call(index, vec![]), ty: func.result.clone(), span };
                    self.f.touch.calls.push(index);
                } else {
                    self.error(
                        "C022",
                        p.funcs[index as usize].name.span,
                        "main takes no arguments: read them with env() or write them as constants",
                    );
                }
            }
        }
        // What the program ends in is shown, as data.
        if let Some(why) = wants::told(&func.result) {
            self.error("C023", ends, why);
        }
        func
    }

    /// A body without parameters. Without `result`, its type is whatever comes out.
    fn body(&mut self, name: &str, block: &ast::Block, span: Span, result: Option<Type>) -> hir::Func {
        self.f = Fun::default();
        let before = self.errors.len();
        let free = result.is_none();
        let ret = result.unwrap_or_else(|| self.fresh());
        self.enter(if free { typing::Kind::Main } else { typing::Kind::Test }, ret.clone());
        self.seal(0);
        let result_slot = self.slot();
        let mut body = self.block(block, None, !free);
        if free {
            body = self.coerce(body, &ret);
        } else {
            body = self.dropped(body);
        }
        self.leave();
        self.close(before);
        self.settle(&mut body, 0);
        let slot_names = self.slot_infos(0, span);
        hir::Func {
            attrs: vec![],
            name: name.to_string(),
            params: 0,
            types: vec![],
            slots: self.f.slots[0],
            result: self.closed(&ret),
            requires: vec![],
            ensures: vec![],
            result_slot,
            body,
            span,
            slot_names,
        }
    }

    fn check_imports(&mut self, p: &ast::Program) {
        for decl in &p.imports {
            let name = decl.module.text.as_str();
            if !builtins::MODULES.contains(&name) {
                let hint = format!("available modules: {}", builtins::MODULES.join(", "));
                self.unknown("C010", &format!("no module \"{name}\""), name, decl.module.span, builtins::MODULES, &hint);
            }
        }
    }

    fn check_attrs(&mut self, p: &ast::Program) -> (Vec<hir::Route>, Vec<hir::Area>, Vec<hir::Service>, Vec<hir::Job>) {
        const KNOWN_ATTRS: &[&str] = &[
            "controller",
            "api",
            "get",
            "post",
            "put",
            "patch",
            "delete",
            "head",
            "options",
            "ws",
            "service",
            "component",
            "page",
            "action",
            "guard",
            "status",
            "middleware",
            "interceptor",
            "filter",
            "limit",
            "singleton",
            "scoped",
            "check",
            "every",
        ];
        const HTTP_METHODS: &[&str] = &["get", "post", "put", "patch", "delete", "head", "options"];

        let validate_one = |cx: &mut Self, attr: &ast::Attr, target: &str| {
            let name = attr.name.text.as_str();
            if tanda_core::rules::NAMES.contains(&name) {
                let msg = format!("@{name} is a rule for a value, so it stands before a field of a struct: struct Order {{ @{name}");
                let rest = if matches!(name, "min" | "max") { "(1) units: Int }" } else { " text: Str }" };
                cx.error("C023", attr.span, msg + rest);
                return;
            }
            if !KNOWN_ATTRS.contains(&name) {
                let hint = format!("known annotations: {}", KNOWN_ATTRS.join(", "));
                cx.unknown("C010", &format!("unknown annotation @{name}"), name, attr.name.span, KNOWN_ATTRS, &hint);
                return;
            }
            match name {
                "api" => {
                    if !attr.args.is_empty() {
                        cx.error("C022", attr.span, format!("@{name} takes no arguments"));
                    }
                }
                "component" => {
                    if target != "fn" {
                        cx.error("C023", attr.span, "@component only goes on `fn`");
                    } else if !attr.args.is_empty() {
                        cx.error("C022", attr.span, "@component takes no arguments");
                    }
                }
                "service" => {
                    if target == "enum" {
                        cx.error("C023", attr.span, "@service only goes on `fn` or `struct`");
                    } else if attr.args.len() != 1 || attr.args[0].0.is_empty() {
                        cx.error("C022", attr.span, "@service takes 1 non-empty name string");
                    }
                }
                "controller" => {
                    if target == "enum" {
                        cx.error("C023", attr.span, "@controller only goes on `fn` or `struct`");
                    } else if attr.args.len() != 1 {
                        cx.error("C022", attr.span, "@controller takes 1 path string");
                    } else if !attr.args[0].0.starts_with('/') {
                        cx.error("C023", attr.args[0].1, "@controller path must start with `/`");
                    }
                }
                "singleton" | "scoped" => {
                    if target != "fn" {
                        cx.error("C023", attr.span, format!("@{name} goes on a `fn` that makes the value, and not on its type"));
                    } else if !attr.args.is_empty() {
                        cx.error("C022", attr.span, format!("@{name} takes no arguments: its type is what others ask for"));
                    }
                }
                "every" if target != "fn" => cx.error("C023", attr.span, "@every goes on the `fn` that runs from time to time"),
                "check" if target != "struct" => cx.error("C023", attr.span, "@check goes on the `struct` whose values it looks at"),
                "status" if target != "fn" => cx.error("C023", attr.span, "@status only goes on `fn`"),
                "guard" | "middleware" | "interceptor" | "filter" | "limit" if target == "enum" => {
                    cx.error("C023", attr.span, format!("@{name} only goes on `fn` or on a `struct` with @controller"))
                }
                "guard" if attr.args.is_empty() => {
                    cx.error("C022", attr.span, "@guard takes the name of a function, and then what to tell it")
                }
                "middleware" | "interceptor" | "filter" if attr.args.len() != 1 => {
                    cx.error("C022", attr.span, format!("@{name} takes the name of 1 function"))
                }
                "limit" if attr.args.len() != 2 => {
                    cx.error("C022", attr.span, "@limit takes what and how much: @limit(\"body\", \"5 MB\") or @limit(\"time\", \"2 s\")")
                }
                "status" => {
                    if attr.args.len() != 1 || !matches!(attr.args[0].0.parse(), Ok(200..=599u16)) {
                        cx.error("C022", attr.span, "@status takes 1 number from 200 to 599");
                    }
                }
                m if HTTP_METHODS.contains(&m) || matches!(m, "ws" | "page" | "action") => {
                    if target != "fn" {
                        cx.error("C023", attr.span, format!("@{m} only goes on `fn`"));
                    } else if m == "page" && attr.args.len() == 2 && attr.args[0].0.starts_with('/') {
                        // The second one is the title.
                    } else if attr.args.len() != 1 {
                        let title = if m == "page" { ", and may take a title" } else { "" };
                        cx.error("C022", attr.span, format!("@{m} takes 1 path string{title}"));
                    } else if !attr.args[0].0.starts_with('/') {
                        cx.error("C023", attr.args[0].1, format!("@{m} path must start with `/`"));
                    }
                }
                _ => {}
            }
        };

        for s in &p.structs {
            for attr in &s.attrs {
                validate_one(self, attr, "struct");
            }
        }
        for e in &p.enums {
            for attr in &e.attrs {
                validate_one(self, attr, "enum");
            }
        }

        let services = self.services(p);
        let places = self.places(p, &services);
        let html_ty = tanda_core::types::record("HtmlNode").expect("HtmlNode record");
        let ws_ty = Type::Open(tanda_core::open::Kind::of("WebSocket").expect("WebSocket kind"));
        let mut routes: Vec<hir::Route> = vec![];
        let mut seen_routes: HashMap<(String, String), Span> = HashMap::new();

        for (i, f) in p.funcs.iter().enumerate() {
            let mut prefix = String::new();
            self.useless(f);
            for attr in &f.attrs {
                validate_one(self, attr, "fn");
                if attr.name.text == "controller" && attr.args.len() == 1 && attr.args[0].0.starts_with('/') {
                    prefix = attr.args[0].0.clone();
                }
            }
            for attr in &f.attrs {
                let name = attr.name.text.as_str();
                if !f.generics.is_empty() && (HTTP_METHODS.contains(&name) || matches!(name, "ws" | "page" | "action")) {
                    self.error("C023", f.name.span, format!("@{name} {} has no caller that says its types: write them", f.name.text));
                    continue;
                }
                let is_ws = name == "ws";
                if name == "component" && attr.args.is_empty() {
                    let sig = &self.sigs[i];
                    if !self.types_match(&sig.result, &html_ty) {
                        self.error("C023", f.name.span, format!("@component {} must return HtmlNode, found {}", f.name.text, sig.result));
                    }
                    continue;
                }
                let (method, wrap) = if name == "page" {
                    ("GET".to_string(), hir::RouteWrap::Page)
                } else if name == "action" {
                    ("POST".to_string(), hir::RouteWrap::Action)
                } else if HTTP_METHODS.contains(&name) || is_ws {
                    (name.to_ascii_uppercase(), hir::RouteWrap::None)
                } else {
                    continue;
                };
                let title = if name == "page" { attr.args.get(1).map(|(text, _)| text.clone()) } else { None };
                if attr.args.len() != 1 + usize::from(title.is_some()) || !attr.args[0].0.starts_with('/') {
                    continue;
                }
                let path = join_route_path(&prefix, &attr.args[0].0);
                let sig = &self.sigs[i];
                let (params, gives, fails) = if is_ws {
                    let more: Option<Vec<hir::RouteParam>> = match sig.params.as_slice() {
                        [(_, ty), more @ ..] if self.types_match(ty, &ws_ty) && sig.defaults.is_empty() => {
                            let service = |(name, ty): &(String, Type)| {
                                let from = hir::RouteFrom::Service(self.service(&services, ty)?);
                                Some(hir::RouteParam { name: name.clone(), ty: ty.clone(), from, default: None })
                            };
                            more.iter().map(service).collect()
                        }
                        _ => None,
                    };
                    let Some(more) = more else {
                        self.error(
                            "C023",
                            f.name.span,
                            format!("@ws handler {} must take (WebSocket), and services after it", f.name.text),
                        );
                        continue;
                    };
                    if sig.result != Type::Unit {
                        self.error("C023", f.name.span, format!("@ws handler {} must return (), found {}", f.name.text, sig.result));
                        continue;
                    }
                    (more, hir::RouteGives::Nothing, hir::RouteFails::Never)
                } else {
                    let Some(params) = self.route_params(i, f, name, (&method, &path), &services) else { continue };
                    let Some((gives, fails)) = self.route_gives(i, f, name, wrap) else { continue };
                    (params, gives, fails)
                };
                let Some(around) = self.around(p, &f.attrs, if is_ws { On::Socket } else { On::Route(gives) }, &services) else { continue };
                let Some(status) = self.route_status(f, is_ws, gives) else { continue };
                if fails == hir::RouteFails::Typed && !self.is_taken(i, &path, &around, &places, f.name.span) {
                    continue;
                }
                let error = match &self.sigs[i].result {
                    Type::Result(_, error) if fails == hir::RouteFails::Typed => Some((**error).clone()),
                    _ => None,
                };
                let limited = [(around.file, "file"), (around.parts, "parts"), (around.part_header, "part header")];
                if let Some((_, what)) = limited.iter().find(|(set, _)| set.is_some() && !params.iter().any(|p| p.takes_uploads())) {
                    let msg = format!("@limit({what:?}) does nothing on {}, which takes no Upload", f.name.text);
                    self.error("C023", f.name.span, msg);
                    continue;
                }
                let norm = normalize_route_key(&path);
                if let Some(prev) = seen_routes.insert((method.clone(), norm), attr.span) {
                    let (line, _) = self.files.place(prev);
                    self.error("C011", attr.span, format!("route {method} {path} is defined twice, first in line {line}"));
                    continue;
                }
                routes.push(hir::Route {
                    method,
                    path,
                    func: i as u32,
                    params,
                    gives,
                    wrap,
                    status,
                    title,
                    fails,
                    error,
                    around,
                    about: about(self.source, f.attrs[0].span.start as usize),
                    span: attr.span,
                });
            }
        }
        let jobs = self.jobs(p, &services);
        (routes, places, services, jobs)
    }

    fn types_match(&self, a: &Type, b: &Type) -> bool {
        tanda_core::types::alike(a, b)
    }
}

/// The lines with `///` that stand before this place
fn about(source: &str, at: usize) -> String {
    let mut lines: Vec<&str> = vec![];
    for line in source[..at].lines().rev().skip(usize::from(!source[..at].ends_with('\n'))) {
        match line.trim().strip_prefix("///") {
            Some(text) => lines.push(text.strip_prefix(' ').unwrap_or(text)),
            None => break,
        }
    }
    lines.reverse();
    lines.join("\n")
}

fn join_route_path(prefix: &str, path: &str) -> String {
    let raw = if prefix.is_empty() {
        path.to_string()
    } else if path == "/" {
        prefix.to_string()
    } else {
        format!("{}{}", prefix.trim_end_matches('/'), path)
    };
    if raw.len() > 1 {
        raw.trim_end_matches('/').to_string()
    } else {
        raw
    }
}

fn normalize_route_key(path: &str) -> String {
    path.split('/')
        .map(|seg| if seg.starts_with(':') || (seg.starts_with('{') && seg.ends_with('}')) { "{_}" } else { seg })
        .collect::<Vec<_>>()
        .join("/")
}

/// Position in `builtins::ALL` of `list.map`, or of a plain function such as `read`.
pub(crate) fn builtin(name: &str) -> Option<u16> {
    static IDS: std::sync::OnceLock<HashMap<&'static str, u16>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| builtins::ALL.iter().enumerate().map(|(i, b)| (b.name, i as u16)).collect()).get(name).copied()
}

/// The signature of a builtin, read once.
pub(crate) fn signature(id: u16) -> &'static tanda_core::types::Signature {
    static ALL: std::sync::OnceLock<Vec<tanda_core::types::Signature>> = std::sync::OnceLock::new();
    &ALL.get_or_init(|| builtins::ALL.iter().map(|b| tanda_core::types::signature(b.sig)).collect())[id as usize]
}
