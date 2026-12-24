//! Names, types and effects: from the tree of the parser to the one that the machine runs. What passes here cannot mix up types.
mod calls;
mod consts;
mod copies;
mod effects;
mod expr;
mod lends;
mod operators;
mod pattern;
mod settle;
mod typing;
mod uses;
mod wants;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tanda_core::ast::{self, Mark, TypeExpr, TypeKind};
use tanda_core::types::{EnumType, Shape};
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
    check_written(program, sources).map(|(program, _)| program)
}

/// A program, and its functions as they were written when some of them have type parameters. In the program itself these are there once
/// for each set of types in use.
pub type Checked = (hir::Program, Option<Vec<hir::Func>>);

pub fn check_written(program: &ast::Program, sources: &Sources) -> Result<Checked, Vec<Diag>> {
    // Expressions nest as deep as the parser allows, and this walks them with calls: more room than a thread has by default.
    std::thread::scope(|scope| {
        let run = || Cx::new(sources).program(program);
        match std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, run) {
            Ok(handle) => handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(_) => Cx::new(sources).program(program),
        }
    })
}

/// A function of the program as its callers see it.
pub(crate) struct Sig {
    pub name: String,
    /// Its type parameters, with the type of a function for those that stand for one
    pub letters: Vec<(Arc<str>, Option<Type>)>,
    pub params: Vec<(String, Type)>,
    /// The values of the last parameters, for calls that leave them out, and how they are written
    pub defaults: Vec<(Value, String)>,
    pub result: Type,
    /// `x.f()` calls it, and the first parameter is `self`.
    pub method: bool,
    /// One for each parameter: the caller names a place, which has its value afterwards.
    pub changes: Vec<bool>,
}

impl Sig {
    /// Can a call have this many arguments?
    pub fn takes(&self, given: usize) -> bool {
        (self.params.len() - self.defaults.len()..=self.params.len()).contains(&given)
    }
}

impl Sig {
    /// The first parameter that is given back
    pub fn changed(&self) -> Option<&str> {
        self.changes.iter().position(|c| *c).map(|i| &*self.params[i].0)
    }

    /// `x.f()` changes x.
    pub fn changes_first(&self) -> bool {
        self.changes.first() == Some(&true)
    }
}

/// A function of a library, with the names of its parameters for messages.
pub(crate) struct Foreign {
    pub what: Arc<Extern>,
    pub params: Vec<String>,
}

enum Named<'a> {
    Struct(&'a ast::StructDecl),
    Enum(&'a ast::EnumDecl),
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
    consts: HashMap<&'a str, Constant<'a>>,
    pub funcs: HashMap<&'a str, u32>,
    /// The functions of every `impl`, by the name of its type
    pub methods: HashMap<&'a str, HashMap<&'a str, u32>>,
    pub sigs: Vec<Sig>,
    pub externs: HashMap<&'a str, u32>,
    pub foreign: Vec<Foreign>,
    pub errors: Vec<Diag>,
    /// Unknown names that were already reported
    unknown: HashSet<String>,
    /// The function that is being checked
    pub f: Fun,
    /// Its number, when it has type parameters
    pub owner: Option<u32>,
    /// What its type parameters are called, and what they are
    pub letters: Vec<(Arc<str>, Type)>,
    /// The calls of functions with type parameters
    sites: Vec<copies::Site>,
    /// What these functions need of their type parameters
    conds: HashMap<u32, Vec<copies::Cond>>,
    /// The parts of the types of all expressions until now
    typed: usize,
    /// The value of the next expression is not used, so its branches may differ.
    pub discard: bool,
    /// Repairs that depend on how a name is used
    doubts: Vec<uses::Doubt>,
    /// The names in the text that are the place of a change
    changed: HashSet<Span>,
    /// The label of the loop that is checked next
    pub label: Option<String>,
}

impl<'a> Cx<'a> {
    fn new(files: &'a Sources<'a>) -> Self {
        Cx {
            source: files.text(),
            files,
            types: HashMap::new(),
            consts: HashMap::new(),
            funcs: HashMap::new(),
            methods: HashMap::new(),
            sigs: vec![],
            externs: HashMap::new(),
            foreign: vec![],
            errors: vec![],
            unknown: HashSet::new(),
            f: Fun::default(),
            owner: None,
            letters: vec![],
            sites: vec![],
            conds: HashMap::new(),
            typed: 0,
            discard: false,
            doubts: vec![],
            changed: HashSet::new(),
            label: None,
        }
    }

    fn program(mut self, p: &'a ast::Program) -> Result<Checked, Vec<Diag>> {
        self.declare(p);
        for s in &p.structs {
            self.named(&s.name.text, s.name.span);
        }
        for e in &p.enums {
            self.named(&e.name.text, e.name.span);
        }
        for i in &p.impls {
            self.implements(&i.of);
        }
        for f in &p.funcs {
            let letters = self.letters(&f.letters);
            self.owner = letters.iter().any(|l| l.1.is_none()).then_some(self.sigs.len() as u32);
            let mut params: Vec<(String, Type)> = vec![];
            for (name, ty) in &f.params {
                if params.iter().any(|(n, _)| *n == name.text) {
                    self.error("C011", name.span, format!("{} is there twice", name.text));
                }
                params.push((name.text.clone(), self.type_of(ty, false)));
            }
            let result = f.result.as_ref().map_or(Type::Unit, |t| self.type_of(t, false));
            // How many there are has to be known before the first call is looked at.
            let defaults = vec![(Value::Unit, "...".into()); f.defaults.len()];
            if let (Some(of), Some((_, ty)), true) = (&f.of, params.first(), f.takes_self()) {
                if matches!(self.types.get(of.text.as_str()), Some(Named::Done(own)) if own != ty && *ty != Type::Never) {
                    let msg = format!("self is always the type of its impl, here {}: give another parameter another name", of.text);
                    self.error("C023", f.params[0].1.span, msg);
                }
            }
            let name = f.of.as_ref().map_or(String::new(), |of| format!("{}::", of.text)) + &f.name.text;
            let changes = f.marks.iter().map(|m| *m == Mark::Lent).collect();
            self.sigs.push(Sig { name, letters, params, defaults, result, method: f.takes_self(), changes });
            self.check_wants();
        }
        (self.owner, self.letters) = (None, vec![]);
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
            let own = self.sigs[i].letters.clone();
            self.owner = own.iter().any(|l| l.1.is_none()).then_some(i as u32);
            self.letters = own.into_iter().map(|(name, is)| (name.clone(), is.unwrap_or(Type::Letter(name)))).collect();
            let func = self.func(f, i);
            uses.funcs.push(std::mem::take(&mut self.f.touch));
            funcs.push(func);
        }
        (self.owner, self.letters) = (None, vec![]);
        let mut main = self.main(p);
        uses.roots.push(std::mem::take(&mut self.f.touch));
        let mut tests = vec![];
        for t in &p.tests {
            let func = self.body(&t.name, &t.body, t.span, Some(Type::Unit));
            uses.roots.push(std::mem::take(&mut self.f.touch));
            tests.push((t.name.clone(), func));
        }
        let needs = self.effects(p, &uses);
        self.conditions();
        let mut made = vec![];
        if self.errors.is_empty() && !self.conds.is_empty() | p.funcs.iter().any(|f| !f.letters.is_empty()) {
            made = self.copies(&funcs, &mut main, &mut tests);
        }

        if self.errors.is_empty() {
            let externs = self.foreign.into_iter().map(|f| f.what).collect();
            let written = p.funcs.iter().any(|f| !f.letters.is_empty());
            let (funcs, written) = if written { (made, Some(funcs)) } else { (funcs, None) };
            return Ok((hir::Program { needs, funcs, externs, main, tests }, written));
        }
        if !self.doubts.is_empty() {
            uses::weigh(p, &self.doubts, &self.changed, &mut self.errors, &|span| self.files.place(span).0);
        }
        // The missing `needs` goes first: its place is the top of the file.
        self.errors.sort_by_key(|d| (d.code != "C060", d.span.start));
        self.errors.dedup_by(|a, b| a.code == b.code && a.span == b.span);
        self.errors.truncate(MOST);
        // Some quote the program, where a lambda can have several lines.
        for diag in self.errors.iter_mut().filter(|d| d.msg.contains(['\n', '\r'])) {
            diag.msg = diag.msg.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        Err(self.errors)
    }

    fn declare(&mut self, p: &'a ast::Program) {
        // A name of a type is `Shape::area`, and the cases of an enum are such names too.
        let mut seen: HashMap<(&str, &str), Span> = HashMap::new();
        for e in &p.enums {
            seen.extend(e.variants.iter().rev().map(|(name, _)| ((&*e.name.text, &*name.text), name.span)));
        }
        let names = (p.consts.iter().map(|c| &c.name)).chain(p.structs.iter().map(|s| &s.name));
        let names = names.chain(p.enums.iter().map(|e| &e.name)).chain(p.externs.iter().map(|f| &f.name)).map(|name| ("", name));
        let names = names.chain(p.funcs.iter().map(|f| (f.of.as_ref().map_or("", |of| &of.text), &f.name)));
        for (of, name) in names {
            if let Some(other) = seen.insert((of, &name.text), name.span) {
                let (first, later) = if other.start < name.span.start { (other, name.span) } else { (name.span, other) };
                let (line, _) = self.files.place(first);
                let (at, msg) = match (self.files.other(first), self.files.other(later)) {
                    // The program itself is what its author can change.
                    (None, Some(file)) => (first, format!("also in line {} of {file}", self.files.place(later).0)),
                    (Some(file), _) if !self.files.same_file(first, later) => (later, format!("first in line {line} of {file}")),
                    _ => (later, format!("first in line {line}")),
                };
                let of = if of.is_empty() { String::new() } else { format!("{of}::") };
                self.error("C011", at, format!("{of}{} is defined twice, {msg}", name.text));
            }
        }
        for c in &p.consts {
            self.consts.insert(&c.name.text, Constant::Todo(c));
        }
        for (i, f) in p.funcs.iter().enumerate() {
            match &f.of {
                Some(of) => self.methods.entry(&of.text).or_default().insert(&f.name.text, i as u32),
                None => self.funcs.insert(&f.name.text, i as u32),
            };
        }
        for (i, f) in p.externs.iter().enumerate() {
            self.externs.insert(&f.name.text, i as u32);
            let (params, types) = f.params.iter().map(|(name, ty)| (name.text.clone(), *ty)).unzip();
            let (lib, name) = (Arc::from(&*f.lib.0), Arc::from(&*f.name.text));
            self.foreign.push(Foreign { what: Arc::new(Extern { lib, name, params: types, result: f.result, span: f.span }), params });
        }
        let own = p.structs.iter().map(|s| (&s.name, Named::Struct(s))).chain(p.enums.iter().map(|e| (&e.name, Named::Enum(e))));
        for (name, decl) in own {
            if typing::plain_type(&name.text).is_some() || matches!(name.text.as_str(), "Option" | "Result") {
                self.error("C011", name.span, format!("{} is a type of the language: take another name", name.text));
            }
            self.types.insert(&name.text, decl);
        }
    }

    /// The type parameters of a function, which its types can use from here on
    fn letters(&mut self, written: &[ast::Letter]) -> Vec<(Arc<str>, Option<Type>)> {
        self.letters.clear();
        for letter in written {
            let name = letter.name.text.as_str();
            if self.letters.iter().any(|l| *l.0 == *name) {
                self.error("C011", letter.name.span, format!("{name} is there twice"));
            } else if self.types.contains_key(name) || typing::plain_type(name).is_some() || tanda_core::types::record(name).is_some() {
                let msg = format!("{name} is a type: take another name for the type parameter, such as T");
                self.error("C011", letter.name.span, msg);
            }
            let name: Arc<str> = Arc::from(name);
            self.letters.push((name.clone(), Type::Letter(name)));
        }
        let mut out: Vec<(Arc<str>, Option<Type>)> = self.letters.iter().map(|l| (l.0.clone(), None)).collect();
        for (i, letter) in written.iter().enumerate() {
            if let Some(is) = &letter.is {
                let ty = self.type_of(is, false);
                self.letters[i].1 = ty.clone();
                out[i].1 = Some(ty);
            }
        }
        out
    }

    /// The type of an `impl` has to be one of the program.
    fn implements(&mut self, of: &ast::Name) {
        let name = of.text.as_str();
        if self.types.contains_key(name) {
            return;
        }
        let ours = ["Option", "Result", "Vec", "HashMap", "BTreeMap"];
        if typing::plain_type(name).is_some() || tanda_core::types::record(name).is_some() || ours.contains(&name) {
            let msg = format!(
                "{name} is a type of the language, and only a struct or an enum has an impl: write fn f(x: {name}), called as x.f()"
            );
            self.error("C023", of.span, msg);
            return;
        }
        let own: Vec<&str> = self.types.keys().copied().collect();
        self.unknown("C010", &format!("no type \"{name}\""), name, of.span, &own, "");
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

    /// The type of a struct, an enum or a record of the builtins.
    pub fn named(&mut self, name: &str, span: Span) -> Option<Type> {
        let Some((&key, state)) = self.types.get_key_value(name) else { return tanda_core::types::record(name) };
        let ty = match state {
            Named::Done(ty) => return Some(ty.clone()),
            Named::Open => {
                self.error(
                    "C023",
                    span,
                    format!("{name} contains itself, and its size would have no end: keep positions in a list instead"),
                );
                Type::Never
            }
            Named::Struct(decl) => {
                let decl = *decl;
                self.types.insert(key, Named::Open);
                let mut fields: Vec<(Arc<str>, Type)> = vec![];
                for (field, ty) in &decl.fields {
                    if fields.iter().any(|(n, _)| **n == *field.text) {
                        self.error("C011", field.span, format!("{} is there twice in {name}", field.text));
                    }
                    fields.push((Arc::from(&*field.text), self.type_of(ty, false)));
                }
                Type::Record(Arc::new(Shape { name: Some(Arc::from(name)), fields }))
            }
            Named::Enum(decl) => {
                let decl = *decl;
                self.types.insert(key, Named::Open);
                let mut variants: Vec<(Arc<str>, Vec<Type>)> = vec![];
                for (variant, args) in &decl.variants {
                    if variants.iter().any(|(n, _)| **n == *variant.text) {
                        self.error("C011", variant.span, format!("{} is there twice in {name}", variant.text));
                    }
                    variants.push((Arc::from(&*variant.text), args.iter().map(|t| self.type_of(t, false)).collect()));
                }
                Type::Enum(Arc::new(EnumType { name: Arc::from(name), variants }))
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
                Type::Record(Arc::new(Shape { name: None, fields: out }))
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
            TypeKind::Name(name, args) if args.is_empty() && self.letters.iter().any(|l| *l.0 == **name) => {
                self.letters.iter().find(|l| *l.0 == **name).map_or(Type::Never, |l| l.1.clone())
            }
            TypeKind::Name(name, args) => {
                let mut args: Vec<Type> = args.iter().map(|t| self.type_of(t, open)).collect();
                let count = args.len();
                let mut next = || Box::new(args.remove(0));
                match (name.as_str(), count) {
                    ("Option", 1) => return Type::Option(next()),
                    ("Result", 1) => return Type::Result(next(), Box::new(Type::Str)),
                    ("Result", 2) => return Type::Result(next(), next()),
                    ("Vec" | "List" | "list", 1) => return Type::List(next()),
                    ("HashMap" | "BTreeMap" | "Map" | "dict", 2) => {
                        let (k, v) = (next(), next());
                        return self.map_type(k, v, t.span);
                    }
                    ("Option" | "Vec", _) => {
                        self.error("C022", t.span, format!("{name} takes 1 type, found {count}"));
                        return Type::Never;
                    }
                    ("Result" | "HashMap" | "BTreeMap", _) => {
                        self.error("C022", t.span, format!("{name} takes 2 types, found {count}"));
                        return Type::Never;
                    }
                    _ => {}
                }
                let found = if self.types.contains_key(name.as_str()) { self.named(name, t.span) } else { typing::plain_type(name) };
                match found.or_else(|| self.named(name, t.span)) {
                    Some(ty) if count == 0 => ty,
                    Some(_) => {
                        self.error("C022", t.span, format!("{name} takes no types, found {count}"));
                        Type::Never
                    }
                    None => {
                        let own: Vec<&str> = self.types.keys().copied().collect();
                        let known = [
                            "Int", "Float", "Str", "Bool", "Bytes", "Json", "Range", "Ptr", "Option", "Result", "File", "Hit", "Out",
                            "Resp",
                        ];
                        let names: Vec<&str> = own.into_iter().chain(known).collect();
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
        self.f.no_self = f.of.is_some() && !f.takes_self();
        let before = self.errors.len();
        let result = self.sigs[index].result.clone();
        let params = self.sigs[index].params.clone();
        self.enter(typing::Kind::Contract, result.clone());
        for (((name, ty), (at, _)), mark) in params.iter().zip(&f.params).zip(&f.marks) {
            self.bind(name, ty.clone(), *mark == Mark::Lent, at.span);
            self.param_place(f.body.span, *mark == Mark::Lent);
        }
        self.seal(params.len() as u32);
        let result_slot = self.slot();
        self.f.touch.contract = true;
        let requires = f.requires.iter().map(|e| self.condition(e)).collect::<Vec<_>>();
        self.bind_at("result", result.clone(), result_slot);
        let ensures = f.ensures.iter().map(|e| self.condition(e)).collect::<Vec<_>>();
        self.unbind();
        self.finish_jobs(before);
        self.f.touch.contract = false;
        self.kind(typing::Kind::Fn);
        // What `mut` stands before is a variable of the body that begins as a copy. The contract goes on seeing what came.
        let mut own = vec![];
        for (i, ((name, ty), (at, _))) in params.iter().zip(&f.params).enumerate() {
            if f.marks[i] == Mark::Mut {
                let pat = hir::Pat::Bind(self.bind(name, ty.clone(), true, at.span));
                let value = Box::new(typing::ex(hir::ExprKind::Local(i as u32), ty.clone(), at.span));
                own.push(typing::ex(hir::ExprKind::Let { pat, value }, Type::Unit, at.span));
            }
        }

        let mut body = self.block(&f.body, Some(&result), false);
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
        if !own.is_empty() {
            let (ty, span) = (body.ty.clone(), body.span);
            own.push(body);
            body = typing::ex(hir::ExprKind::Block { items: own, value: true }, ty, span);
        }
        self.leave();
        self.close(before);
        let mut func = hir::Func {
            name: self.sigs[index].name.clone(),
            params: params.len() as u32,
            types: params.into_iter().map(|(_, ty)| ty).collect(),
            changes: (0..).zip(&self.sigs[index].changes).filter(|(_, c)| **c).map(|(i, _)| i).collect(),
            slots: 0,
            result,
            requires,
            ensures,
            result_slot,
            body,
            span: f.span,
        };
        func.requires.iter_mut().chain(&mut func.ensures).for_each(|e| self.settle(e, 0));
        self.settle(&mut func.body, 0);
        func.slots = self.f.slots[0];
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
        if p.main.stmts.is_empty() && p.main.tail.is_none() {
            // A `main` of another file is a function like any other.
            let own = |index: &&u32| self.files.other(p.funcs[**index as usize].name.span).is_none();
            if let Some(&index) = self.funcs.get("main").filter(own) {
                let sig = &self.sigs[index as usize];
                if sig.params.is_empty() {
                    let span = p.funcs[index as usize].span;
                    func.result = sig.result.clone();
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
        hir::Func {
            name: name.to_string(),
            params: 0,
            types: vec![],
            changes: vec![],
            slots: self.f.slots[0],
            result: self.closed(&ret),
            requires: vec![],
            ensures: vec![],
            result_slot,
            body,
            span,
        }
    }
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
