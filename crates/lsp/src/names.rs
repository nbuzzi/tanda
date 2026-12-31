//! Which name means what: every declaration, every use of it, and from where to where a variable can be seen. The checker has these
//! rules too and gives back only numbers, so they are here a second time; types come from the checker.
use crate::types::{Piece, Types};
use std::collections::HashMap;
use tanda_core::ast::*;
use tanda_core::{builtins, Span, Type};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Local {
        mutable: bool,
    },
    Param,
    Func(usize),
    /// Of a library
    Extern(usize),
    Const(usize),
    Struct(usize),
    Enum(usize),
    Interface(usize),
    Alias(usize),
    Class(usize),
    /// Of the enum, and its position there
    Variant(usize, usize),
    /// Of a struct, or of a class: those are counted after all structs.
    Field(usize, usize),
}

#[derive(Debug, Clone)]
pub struct Def {
    pub kind: Kind,
    pub name: String,
    pub span: Span,
    /// Where a variable can be seen. Everything else can be seen everywhere.
    pub seen: Span,
    pub piece: Piece,
    /// Of a method: the type or interface that it stands in
    pub owner: Option<String>,
    /// Position in `Names::bound`
    from: usize,
}

/// Which methods a type has: those that stand in it, and those that its interfaces write out for it
#[derive(Default)]
pub struct Kin {
    /// The interfaces of a type, or those that an interface asks for
    parents: HashMap<String, Vec<String>>,
    methods: HashMap<(String, String), usize>,
}

impl Kin {
    /// A type and all of its interfaces, the closest first
    pub fn line(&self, of: &str) -> Vec<String> {
        let mut out = vec![of.to_string()];
        let mut i = 0;
        while let Some(name) = out.get(i) {
            let more = self.parents.get(name).cloned().unwrap_or_default();
            more.into_iter().for_each(|m| {
                if !out.contains(&m) {
                    out.push(m);
                }
            });
            i += 1;
        }
        out
    }

    pub fn method(&self, of: &str, name: &str) -> Option<usize> {
        self.line(of).into_iter().find_map(|of| self.methods.get(&(of, name.to_string())).copied())
    }

    /// The definitions that are one method: that of an interface, and those of the types that have it.
    fn same(&self, of: &str, name: &str) -> Vec<usize> {
        let has = |t: &String| self.methods.contains_key(&(t.clone(), name.to_string()));
        let mut all = vec![of.to_string()];
        loop {
            let mut more: Vec<String> = all.iter().flat_map(|t| self.line(t)).filter(has).collect();
            more.extend(self.parents.keys().filter(|t| has(t) && self.line(t).iter().any(|up| all.contains(up))).cloned());
            more.retain(|t| !all.contains(t));
            more.sort();
            more.dedup();
            if more.is_empty() {
                break;
            }
            all.extend(more);
        }
        all.into_iter().filter_map(|t| self.methods.get(&(t, name.to_string())).copied()).collect()
    }
}

/// The names under which methods of a type are found: its own, or those of the interfaces that a type parameter has
pub fn homes(ty: &Type) -> Vec<String> {
    match ty {
        Type::Record(s) => s.name.iter().map(|n| n.to_string()).collect(),
        // The type of a class and of all that extend it
        Type::Enum(e) if e.name.ends_with('!') => vec![e.name.trim_end_matches('!').to_string()],
        Type::Enum(e) => vec![e.name.to_string()],
        Type::Own(own) => own.faces.iter().map(|f| f.name.to_string()).collect(),
        _ => vec![],
    }
}

/// `{name}` stands for `{name: name}`: one word is the field and the variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Short {
    No,
    Variable,
    Field,
}

#[derive(Debug, Clone)]
pub struct Use {
    pub span: Span,
    pub def: usize,
    pub short: Short,
}

/// Where the value of a pattern comes from
#[derive(Clone, Copy)]
enum From {
    Value(Span),
    /// One item of what stands here
    Item(Span),
    /// An argument of the lambda that stands here
    Argument(Span, usize),
    /// A parameter of a function: its type is written.
    Written,
}

struct Bound {
    pat: Pat,
    from: From,
}

/// A field whose struct is only known with the type of what stands before it
struct Ask {
    name: Name,
    of: Of,
    short: Short,
    piece: Piece,
}

enum Of {
    /// `x.name`, the place of x
    Value(Span),
    /// `{name: 1}`, the place of the record
    Record(Span),
    /// `x.f(y)`, the place of x and the number of arguments: a function of the program, or a builtin
    Method(Span, usize),
    /// `f(x)`, where f is a variable and a function
    Call(Span, usize),
    /// `f(size: 2)`: a parameter
    Param(Called),
}

/// What an argument with a name is for
#[derive(Clone)]
enum Called {
    Func(String),
    /// `Memory::open(size: 2)`
    Of(String, String),
    /// `x.f(size: 2)`, the place of x
    Method(Span, String),
}

#[derive(Default)]
pub struct Names {
    /// How many structs there are: the fields of classes are counted after theirs.
    structs: usize,
    pub defs: Vec<Def>,
    pub uses: Vec<Use>,
    bound: Vec<Bound>,
    asks: Vec<Ask>,
    /// The conditions after `ensures`, where `result` is a name
    pub ensures: Vec<Span>,
    /// Every `x.name` and `x.name(...)`
    pub members: Vec<Member>,
    pub kin: Kin,
}

pub struct Member {
    pub name: Name,
    /// What stands before the dot
    pub of: Span,
    pub whole: Span,
    pub call: bool,
    pub piece: Piece,
}

pub fn names(p: &Program, source: &str) -> Names {
    let mut r =
        Resolver { source, out: Names::default(), top: HashMap::new(), types: HashMap::new(), scopes: vec![], piece: Piece::Main, p };
    r.declare();
    r.go();
    r.out
}

struct Resolver<'a> {
    source: &'a str,
    p: &'a Program,
    out: Names,
    /// Functions and constants
    top: HashMap<&'a str, usize>,
    /// Structs and enums
    types: HashMap<&'a str, usize>,
    scopes: Vec<Vec<(String, usize)>>,
    piece: Piece,
}

impl<'a> Resolver<'a> {
    fn written(&self, span: Span, text: &str) -> bool {
        self.source.get(span.start as usize..span.end as usize) == Some(text)
    }

    fn def(&mut self, kind: Kind, name: &Name) -> usize {
        self.out.defs.push(Def {
            kind,
            name: name.text.clone(),
            span: name.span,
            seen: Span::default(),
            piece: self.piece,
            owner: None,
            from: usize::MAX,
        });
        let def = self.out.defs.len() - 1;
        self.used(name, def, Short::No);
        def
    }

    /// Names that the parser made up stand nowhere in the text.
    fn used(&mut self, name: &Name, def: usize, short: Short) {
        if self.written(name.span, &name.text) {
            self.out.uses.push(Use { span: name.span, def, short });
        }
    }

    /// `@guard("signed_in")` names a function in a text, and `@check` too: what renames the function has to change the text too.
    fn hooks(&mut self) {
        let p = self.p;
        let attrs = p.structs.iter().flat_map(|s| &s.attrs).chain(p.funcs.iter().flat_map(|f| &f.attrs));
        for a in attrs.filter(|a| matches!(a.name.text.as_str(), "guard" | "middleware" | "interceptor" | "filter" | "check")) {
            let Some((name, text)) = a.args.first() else { continue };
            let Some(&def) = self.top.get(name.as_str()).filter(|d| matches!(self.out.defs[**d].kind, Kind::Func(_))) else { continue };
            // Without the quotes
            let span = Span { start: text.start + 1, end: text.end.saturating_sub(1) };
            self.used(&Name { text: name.clone(), span }, def, Short::No);
        }
    }

    fn declare(&mut self) {
        let p = self.p;
        self.out.structs = p.structs.len();
        for (i, s) in p.structs.iter().enumerate() {
            let def = self.def(Kind::Struct(i), &s.name);
            self.types.entry(&s.name.text).or_insert(def);
            for (j, (name, _)) in s.fields.iter().enumerate() {
                self.def(Kind::Field(i, j), name);
            }
        }
        for (i, e) in p.enums.iter().enumerate() {
            let def = self.def(Kind::Enum(i), &e.name);
            self.types.entry(&e.name.text).or_insert(def);
            for (j, (name, _)) in e.variants.iter().enumerate() {
                self.def(Kind::Variant(i, j), name);
            }
        }
        for (i, face) in p.interfaces.iter().enumerate() {
            let def = self.def(Kind::Interface(i), &face.name);
            self.types.entry(&face.name.text).or_insert(def);
        }
        for (i, c) in p.classes.iter().enumerate() {
            let def = self.def(Kind::Class(i), &c.name);
            self.types.entry(&c.name.text).or_insert(def);
            for (j, field) in c.params.iter().chain(&c.fields).enumerate() {
                self.def(Kind::Field(p.structs.len() + i, j), &field.name);
            }
            // Its class and its interfaces: what it inherits from one and has to have for the others
            for (face, _) in &c.supers {
                if let TypeKind::Name(face, _) = &face.kind {
                    self.out.kin.parents.entry(c.name.text.clone()).or_default().push(face.clone());
                }
            }
        }
        let structs = p.structs.iter().map(|s| (&s.name, &s.interfaces));
        let enums = p.enums.iter().map(|e| (&e.name, &e.interfaces));
        let faces = p.interfaces.iter().map(|i| (&i.name, &i.parents));
        let named = structs.chain(enums).chain(faces).flat_map(|(name, faces)| faces.iter().map(move |f| (name, f)));
        for (name, face) in named.chain(p.impls.iter().map(|(name, face)| (name, face))) {
            if let TypeKind::Name(face, _) = &face.kind {
                self.out.kin.parents.entry(name.text.clone()).or_default().push(face.clone());
            }
        }
        for (i, a) in p.aliases.iter().enumerate() {
            let def = self.def(Kind::Alias(i), &a.name);
            self.types.entry(&a.name.text).or_insert(def);
        }
        for (i, f) in p.funcs.iter().enumerate() {
            let def = self.def(Kind::Func(i), &f.name);
            if let Some(owner) = &f.owner {
                self.out.defs[def].owner = Some(owner.name.text.clone());
                self.out.kin.methods.entry((owner.name.text.clone(), f.name.text.clone())).or_insert(def);
                continue;
            }
            self.top.entry(&f.name.text).or_insert(def);
        }
        for (i, f) in p.externs.iter().enumerate() {
            let def = self.def(Kind::Extern(i), &f.name);
            self.top.entry(&f.name.text).or_insert(def);
        }
        for (i, c) in p.consts.iter().enumerate() {
            let def = self.def(Kind::Const(i), &c.name);
            self.top.entry(&c.name.text).or_insert(def);
        }
    }

    fn go(&mut self) {
        let p = self.p;
        let params = p.structs.iter().map(|s| &s.generics).chain(p.enums.iter().map(|e| &e.generics));
        let params = params.chain(p.interfaces.iter().map(|i| &i.generics));
        params.flatten().flat_map(|g| &g.bounds).for_each(|t| self.ty(t));
        let faces = p.structs.iter().map(|s| &s.interfaces).chain(p.enums.iter().map(|e| &e.interfaces));
        faces.chain(p.interfaces.iter().map(|i| &i.parents)).flatten().for_each(|t| self.ty(t));
        for (name, face) in &p.impls {
            self.type_name(name);
            self.ty(face);
        }
        for a in &p.aliases {
            a.generics.iter().flat_map(|g| &g.bounds).for_each(|t| self.ty(t));
            self.ty(&a.ty);
        }
        for s in &p.structs {
            s.fields.iter().for_each(|(_, t)| self.ty(t));
            s.defaults.iter().flatten().for_each(|e| self.expr(e));
        }
        for e in &p.enums {
            e.variants.iter().flat_map(|v| &v.1).for_each(|t| self.ty(t));
        }
        for c in &p.classes {
            self.class_head(c);
        }
        for c in &p.consts {
            c.ty.iter().for_each(|t| self.ty(t));
            self.expr(&c.value);
        }
        self.hooks();
        for (i, f) in p.funcs.iter().enumerate() {
            self.piece = Piece::Func(i);
            self.scopes = vec![vec![]];
            f.generics.iter().flat_map(|g| &g.bounds).for_each(|t| self.ty(t));
            f.defaults.iter().for_each(|e| self.expr(e));
            for (name, ty) in &f.params {
                self.ty(ty);
                let pat = Pat { kind: PatKind::Bind(name.text.clone()), span: name.span };
                self.bind(&pat, Kind::Param, Span { start: name.span.end, end: f.body.span.end }, From::Written);
            }
            f.result.iter().for_each(|t| self.ty(t));
            f.requires.iter().chain(&f.ensures).for_each(|e| self.expr(e));
            self.out.ensures.extend(f.ensures.iter().map(|e| e.span));
            self.block(&f.body);
        }
        for (i, t) in p.tests.iter().enumerate() {
            self.piece = Piece::Test(i);
            self.scopes = vec![];
            self.block(&t.body);
        }
        self.piece = Piece::Main;
        self.scopes = vec![];
        self.block(&p.main);
    }

    /// The types of a head of a class, and its expressions, which see the fields.
    fn class_head(&mut self, c: &ClassDecl) {
        c.generics.iter().flat_map(|g| &g.bounds).for_each(|t| self.ty(t));
        c.supers.iter().for_each(|(t, _)| self.ty(t));
        c.params.iter().chain(&c.fields).for_each(|f| self.ty(&f.ty));
        self.piece = Piece::Main;
        let of = self.types.get(c.name.text.as_str()).copied();
        let mut seen = vec![];
        for field in c.params.iter().chain(&c.fields) {
            let found = |d: &Def| d.span == field.name.span && d.name == field.name.text;
            seen.extend(self.out.defs.iter().position(found).map(|def| (field.name.text.clone(), def)));
        }
        if of.is_some() {
            self.scopes = vec![seen];
        }
        let values = c.params.iter().chain(&c.fields).filter_map(|f| f.value.as_ref());
        values.chain(c.supers.iter().flat_map(|s| s.1.iter().flatten())).chain(&c.requires).for_each(|e| self.expr(e));
        self.scopes = vec![];
    }

    /// What `super.name()` reaches in the method that is being read
    fn above(&self, name: &str) -> Option<usize> {
        let Piece::Func(i) = self.piece else { return None };
        let own = &self.p.funcs.get(i)?.owner.as_ref()?.name.text;
        let class = self.p.classes.iter().find(|c| c.name.text == *own)?;
        let parent = class.supers.iter().find(|s| s.1.is_some())?;
        let TypeKind::Name(parent, _) = &parent.0.kind else { return None };
        self.out.kin.method(parent, name)
    }

    /// The class of this name, where its name is called or matched: `Product("a")`, `Product(p)`
    fn class(&self, name: &str) -> Option<usize> {
        self.types.get(name).copied().filter(|d| matches!(self.out.defs[*d].kind, Kind::Class(_)))
    }

    fn block(&mut self, b: &Block) {
        self.scopes.push(vec![]);
        for s in &b.stmts {
            match s {
                Stmt::Let { pat, mutable, ty, value, span } => {
                    ty.iter().for_each(|t| self.ty(t));
                    self.expr(value);
                    let seen = Span { start: span.end, end: b.span.end };
                    self.bind(pat, Kind::Local { mutable: *mutable }, seen, From::Value(value.span));
                }
                Stmt::Expr(e) => self.expr(e),
            }
        }
        b.tail.iter().for_each(|e| self.expr(e));
        self.scopes.pop();
    }

    fn bind(&mut self, pat: &Pat, kind: Kind, seen: Span, from: From) {
        self.out.bound.push(Bound { pat: pat.clone(), from });
        self.pat(pat, kind, seen, false);
    }

    /// The pattern of a `match`, an `if let` or a `while let`, which may fit only some values
    fn choose(&mut self, pat: &Pat, seen: Span, value: Span) {
        self.out.bound.push(Bound { pat: pat.clone(), from: From::Value(value) });
        self.pat(pat, Kind::Local { mutable: false }, seen, true);
    }

    fn pat(&mut self, pat: &Pat, kind: Kind, seen: Span, choice: bool) {
        match &pat.kind {
            PatKind::Any | PatKind::Literal(_) | PatKind::Range(..) => {}
            PatKind::Bind(text) => {
                let name = Name { text: text.clone(), span: pat.span };
                if choice && text.starts_with(char::is_uppercase) {
                    // A constant, or the case of an enum without its name
                    let top = self.top.get(text.as_str()).copied().filter(|d| matches!(self.out.defs[*d].kind, Kind::Const(_)));
                    if let Some(def) = top.or_else(|| self.variant(None, text)) {
                        return self.used(&name, def, Short::No);
                    }
                }
                let real = self.written(pat.span, text);
                // The parser turns `let Some(x) = e else { .. }` into two patterns, and only the first one stands in the text.
                let twin =
                    || self.out.defs.iter().rposition(|d| d.name == *text && pat.span.start <= d.span.start && d.span.end <= pat.span.end);
                let def = match if real { None } else { twin() } {
                    Some(def) => {
                        self.out.defs[def].seen = seen;
                        def
                    }
                    None => {
                        let from = self.out.bound.len() - 1;
                        self.out.defs.push(Def { kind, name: text.clone(), span: pat.span, seen, piece: self.piece, owner: None, from });
                        let def = self.out.defs.len() - 1;
                        self.used(&name, def, Short::No);
                        def
                    }
                };
                if let Some(scope) = self.scopes.last_mut() {
                    scope.push((text.clone(), def));
                }
            }
            PatKind::Tuple(items) | PatKind::Or(items) => items.iter().for_each(|p| self.pat(p, kind, seen, choice)),
            PatKind::Variant { of, name, args } => {
                self.path(of.as_ref(), name);
                args.iter().for_each(|p| self.pat(p, kind, seen, choice));
            }
            PatKind::Record { ty, fields, .. } => {
                let of = ty.as_ref().and_then(|ty| self.type_name(ty));
                for (name, p) in fields {
                    let short = p.span == name.span && matches!(&p.kind, PatKind::Bind(n) if *n == name.text);
                    if let Some(i) = of.and_then(|d| self.holds(self.out.defs[d].kind)) {
                        self.field(i, name, if short { Short::Field } else { Short::No });
                    }
                    self.pat(p, kind, seen, false);
                    if short {
                        if let Some(u) = self.out.uses.last_mut().filter(|u| u.span == name.span) {
                            u.short = Short::Variable;
                        }
                    }
                }
            }
        }
    }

    /// Where the fields of a struct or a class are counted
    fn holds(&self, kind: Kind) -> Option<usize> {
        match kind {
            Kind::Struct(i) => Some(i),
            Kind::Class(i) => Some(self.p.structs.len() + i),
            _ => None,
        }
    }

    fn field(&mut self, of: usize, name: &Name, short: Short) {
        let found = self.out.defs.iter().position(|d| matches!(d.kind, Kind::Field(i, _) if i == of) && d.name == name.text);
        if let Some(def) = found {
            self.used(name, def, short);
        }
    }

    fn type_name(&mut self, name: &Name) -> Option<usize> {
        let def = self.types.get(name.text.as_str()).copied()?;
        self.used(name, def, Short::No);
        Some(def)
    }

    fn variant(&self, of: Option<usize>, name: &str) -> Option<usize> {
        self.out.defs.iter().position(|d| matches!(d.kind, Kind::Variant(i, _) if of.is_none_or(|of| of == i)) && d.name == name)
    }

    /// `Shape::Circle`, and in a pattern also just `Circle`
    fn path(&mut self, of: Option<&Name>, name: &Name) {
        let found = match of {
            Some(of) => match self.type_name(of).map(|d| self.out.defs[d].kind) {
                Some(Kind::Enum(i)) => self.variant(Some(i), &name.text).or_else(|| self.out.kin.method(&of.text, &name.text)),
                _ => self.out.kin.method(&of.text, &name.text),
            },
            None if matches!(name.text.as_str(), "Some" | "None" | "Ok" | "Err") => None,
            None => self.variant(None, &name.text).or_else(|| self.class(&name.text)),
        };
        if let Some(def) = found {
            self.used(name, def, Short::No);
        }
    }

    fn ty(&mut self, t: &TypeExpr) {
        match &t.kind {
            TypeKind::Infer => {}
            TypeKind::Name(name, args) => {
                // The place is that of the whole type, and its name stands first.
                let end = (t.span.start + name.len() as u32).min(t.span.end);
                self.type_name(&Name { text: name.clone(), span: Span { start: t.span.start, end } });
                args.iter().for_each(|t| self.ty(t));
            }
            TypeKind::List(t) => self.ty(t),
            TypeKind::Map(k, v) => {
                self.ty(k);
                self.ty(v);
            }
            TypeKind::Record(fields) => fields.iter().for_each(|(_, t)| self.ty(t)),
            TypeKind::Tuple(items) => items.iter().for_each(|t| self.ty(t)),
            TypeKind::Fn(params, result) => {
                params.iter().for_each(|t| self.ty(t));
                self.ty(result);
            }
        }
    }

    fn local(&self, name: &str) -> Option<usize> {
        self.scopes.iter().rev().flat_map(|s| s.iter().rev()).find(|(n, _)| n == name).map(|(_, def)| *def)
    }

    /// `State` in `State.Open`
    fn type_before(&self, e: &Expr) -> Option<Name> {
        let ExprKind::Name(name) = &e.kind else { return None };
        let hidden = self.local(name).is_some() || self.top.contains_key(name.as_str());
        (!hidden && self.types.contains_key(name.as_str())).then(|| Name { text: name.clone(), span: e.span })
    }

    /// The names before arguments: `f(size: 2)`
    fn named(&mut self, called: Option<Called>, args: &[Expr]) {
        for arg in args {
            if let (Some(called), ExprKind::Named(name, _)) = (&called, &arg.kind) {
                self.ask(name, Of::Param(called.clone()), Short::No);
            }
        }
    }

    fn ask(&mut self, name: &Name, of: Of, short: Short) {
        self.out.asks.push(Ask { name: name.clone(), of, short, piece: self.piece });
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Unit
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::Break(_, None)
            | ExprKind::Continue(_)
            | ExprKind::Return(None) => {}
            ExprKind::Name(text) => {
                let case = || self.variant(None, text).filter(|_| text.starts_with(char::is_uppercase));
                let found = self.local(text).or_else(|| self.top.get(text.as_str()).copied()).or_else(case);
                if let Some(def) = found.or_else(|| self.class(text)) {
                    self.used(&Name { text: text.clone(), span: e.span }, def, Short::No);
                }
            }
            ExprKind::Interp(parts) => parts.iter().for_each(|p| {
                if let Part::Value(e, _) = p {
                    self.expr(e);
                }
            }),
            ExprKind::List(items) | ExprKind::Tuple(items) => items.iter().for_each(|e| self.expr(e)),
            ExprKind::Map(pairs) => pairs.iter().for_each(|(k, v)| {
                self.expr(k);
                self.expr(v);
            }),
            ExprKind::Record { ty, fields, base } => {
                let of = ty.as_ref().map(|ty| self.type_name(ty));
                for (name, value) in fields {
                    let short = value.span == name.span;
                    let field = if short { Short::Field } else { Short::No };
                    match of {
                        Some(Some(def)) => {
                            if let Some(i) = self.holds(self.out.defs[def].kind) {
                                self.field(i, name, field);
                            }
                        }
                        Some(None) => {}
                        None => self.ask(name, Of::Record(e.span), field),
                    }
                    let before = self.out.uses.len();
                    self.expr(value);
                    if short && self.out.uses.len() > before {
                        self.out.uses[before].short = Short::Variable;
                    }
                }
                base.iter().for_each(|e| self.expr(e));
            }
            ExprKind::Range { from, to, .. } => {
                self.expr(from);
                self.expr(to);
            }
            ExprKind::Unary(_, e) | ExprKind::Propagate(e) | ExprKind::TupleField(e, _) | ExprKind::Return(Some(e)) => self.expr(e),
            ExprKind::Named(_, e) => self.expr(e),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Else(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Assign { place, value, .. } => {
                self.expr(place);
                self.expr(value);
            }
            ExprKind::Call { func, types, args } => {
                let called = match &func.kind {
                    ExprKind::Name(name) => Some(Called::Func(name.clone())),
                    ExprKind::Path(of, name) => Some(Called::Of(of.text.clone(), name.text.clone())),
                    _ => None,
                };
                self.named(called, args);
                match &func.kind {
                    ExprKind::Name(n) if self.local(n).is_some() && self.top.contains_key(n.as_str()) => {
                        self.ask(&Name { text: n.clone(), span: func.span }, Of::Call(func.span, self.local(n).unwrap_or(0)), Short::No)
                    }
                    _ => self.expr(func),
                }
                types.iter().for_each(|t| self.ty(t));
                args.iter().for_each(|e| self.expr(e));
            }
            ExprKind::Method { recv, name, types, args } => {
                self.named(Some(Called::Method(recv.span, name.text.clone())), args);
                if let Some(of) = self.type_before(recv) {
                    self.path(Some(&of), name);
                    types.iter().for_each(|t| self.ty(t));
                    args.iter().for_each(|e| self.expr(e));
                    return;
                }
                if matches!(&recv.kind, ExprKind::Name(n) if n == "super") {
                    if let Some(def) = self.above(&name.text) {
                        self.used(name, def, Short::No);
                        args.iter().for_each(|e| self.expr(e));
                        return;
                    }
                }
                self.expr(recv);
                self.out.members.push(Member { name: name.clone(), of: recv.span, whole: e.span, call: true, piece: self.piece });
                if self.top.contains_key(name.text.as_str()) || self.out.kin.methods.keys().any(|(_, n)| *n == name.text) {
                    self.ask(name, Of::Method(recv.span, args.len()), Short::No);
                }
                types.iter().for_each(|t| self.ty(t));
                args.iter().for_each(|e| self.expr(e));
            }
            ExprKind::Path(of, name) => self.path(Some(of), name),
            ExprKind::Field(of, name) if self.type_before(of).is_some() => self.path(self.type_before(of).as_ref(), name),
            ExprKind::Field(of, name) => {
                self.expr(of);
                self.out.members.push(Member { name: name.clone(), of: of.span, whole: e.span, call: false, piece: self.piece });
                self.ask(name, Of::Value(of.span), Short::No);
            }
            ExprKind::Block(b) | ExprKind::Loop(b) | ExprKind::Try(b) => self.block(b),
            ExprKind::Label(_, e) | ExprKind::Break(_, Some(e)) => self.expr(e),
            ExprKind::If { cond, then, other } => {
                self.expr(cond);
                self.block(then);
                other.iter().for_each(|e| self.expr(e));
            }
            ExprKind::IfLet { pat, value, then, other } => {
                self.expr(value);
                self.scopes.push(vec![]);
                self.choose(pat, then.span, value.span);
                self.block(then);
                self.scopes.pop();
                other.iter().for_each(|e| self.expr(e));
            }
            ExprKind::Match { value, arms } => {
                self.expr(value);
                for arm in arms {
                    self.scopes.push(vec![]);
                    let seen = Span { start: arm.pat.span.end, end: arm.body.span.end };
                    self.choose(&arm.pat, seen, value.span);
                    arm.guard.iter().for_each(|e| self.expr(e));
                    self.expr(&arm.body);
                    self.scopes.pop();
                }
            }
            ExprKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            ExprKind::WhileLet { pat, value, body } => {
                self.expr(value);
                self.scopes.push(vec![]);
                self.choose(pat, body.span, value.span);
                self.block(body);
                self.scopes.pop();
            }
            ExprKind::For { pat, iter, body } => {
                self.expr(iter);
                self.scopes.push(vec![]);
                self.bind(pat, Kind::Local { mutable: false }, body.span, From::Item(iter.span));
                self.block(body);
                self.scopes.pop();
            }
            ExprKind::Lambda { params, body } => {
                self.scopes.push(vec![]);
                for (i, (pat, ty)) in params.iter().enumerate() {
                    ty.iter().for_each(|t| self.ty(t));
                    let seen = Span { start: pat.span.end, end: body.span.end };
                    self.bind(pat, Kind::Local { mutable: false }, seen, From::Argument(e.span, i));
                }
                self.expr(body);
                self.scopes.pop();
            }
            ExprKind::Assert { cond, msg } => {
                self.expr(cond);
                msg.iter().for_each(|e| self.expr(e));
            }
        }
    }
}

/// The word before the dot in the names of the builtins
pub fn prefix(ty: &Type) -> &'static str {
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

/// The builtin that `.name(..)` with this many arguments is on a type, also by the name that it has in another language
pub fn method_of(ty: &Type, name: &str, args: Option<usize>) -> Option<&'static builtins::Builtin> {
    let find = |prefix: &str, name: &str| {
        let full = format!("{prefix}.{name}");
        let (_, b) = builtins::find(&full)?;
        let fits = args.is_none_or(|n| tanda_core::types::signature(b.sig).params.len() == n + 1);
        fits.then_some(b)
    };
    let same = |prefix: &str| {
        let mut others = builtins::SAME.iter().filter(|(other, _)| *other == name);
        find(prefix, name).or_else(|| others.find_map(|(_, same)| find(prefix, same)))
    };
    let own = same(prefix(ty)).filter(|_| !prefix(ty).is_empty());
    own.or_else(|| match ty {
        Type::Int => same("float"),
        Type::Open(kind) if !kind.is_data() => same(tanda_core::open::SHARED),
        _ => None,
    })
}

impl Names {
    /// The uses of fields and functions that need a type to be sure. `types` gives the types of one piece.
    pub fn with_types(&self, only: Option<Piece>, types: &mut dyn FnMut(Piece) -> std::rc::Rc<Types>) -> Vec<Use> {
        let mut out = vec![];
        for ask in self.asks.iter().filter(|a| only.is_none_or(|p| p == a.piece)) {
            let types = types(ask.piece);
            let function = || {
                let top = |d: &Def| matches!(d.kind, Kind::Func(_) | Kind::Extern(_) | Kind::Const(_)) && d.owner.is_none();
                self.defs.iter().position(|d| top(d) && d.name == ask.name.text)
            };
            let def = match ask.of {
                Of::Param(ref called) => {
                    let of = match called {
                        Called::Func(name) => {
                            self.defs.iter().find(|d| matches!(d.kind, Kind::Func(_)) && d.owner.is_none() && d.name == *name)
                        }
                        Called::Of(of, name) => self.kin.method(of, name).map(|d| &self.defs[d]),
                        Called::Method(span, name) => {
                            types.of(*span).and_then(|t| self.method(t, name)).map(|d| &self.defs[d]).or_else(|| {
                                self.defs.iter().find(|d| matches!(d.kind, Kind::Func(_)) && d.owner.is_none() && d.name == *name)
                            })
                        }
                    };
                    let piece = of.and_then(|d| if let Kind::Func(i) = d.kind { Some(Piece::Func(i)) } else { None });
                    self.defs.iter().position(|d| d.kind == Kind::Param && Some(d.piece) == piece && d.name == ask.name.text)
                }
                Of::Value(span) => types.of(span).and_then(|t| self.field_of(t, &ask.name.text)),
                Of::Record(span) => types.of(span).and_then(|t| self.field_of(t, &ask.name.text)),
                Of::Method(span, args) => match types.of(span) {
                    Some(t) if self.method(t, &ask.name.text).is_some() => self.method(t, &ask.name.text),
                    Some(t) if method_of(t, &ask.name.text, Some(args)).is_some() => None,
                    _ => function(),
                },
                Of::Call(span, local) => match types.of(span) {
                    Some(Type::Fn(..)) => Some(local),
                    _ => function(),
                },
            };
            out.extend(def.map(|def| Use { span: ask.name.span, def, short: ask.short }));
        }
        // Records in patterns without a name: `|{name, size}|`
        for def in self.defs.iter().filter(|d| only.is_none_or(|p| p == d.piece)) {
            let Some(bound) = self.bound.get(def.from) else { continue };
            let types = types(def.piece);
            let Some(ty) = bound.ty(&types) else { continue };
            walk(&bound.pat, &ty, &mut |place| {
                if let Place::Field(name, shape, pat) = place {
                    let short = if pat.span == name.span { Short::Field } else { Short::No };
                    let def = self.field_of(shape, &name.text);
                    out.extend(def.map(|def| Use { span: name.span, def, short }));
                }
            });
        }
        out.sort_by_key(|u| (u.span.start, u.def));
        out.dedup_by_key(|u| (u.span, u.def));
        out
    }

    /// Is this the name of a type of the program?
    pub fn is_type(&self, name: &str) -> bool {
        let kind = |k| matches!(k, Kind::Struct(_) | Kind::Class(_) | Kind::Enum(_) | Kind::Interface(_) | Kind::Alias(_));
        self.defs.iter().any(|d| d.name == name && kind(d.kind))
    }

    /// The method of the program that `.name()` is on a type
    pub fn method(&self, ty: &Type, name: &str) -> Option<usize> {
        homes(ty).iter().find_map(|of| self.kin.method(of, name))
    }

    /// This definition, and for a method those that have to have the same name.
    pub fn family(&self, def: usize) -> Vec<usize> {
        match &self.defs[def] {
            Def { owner: Some(owner), name, .. } => self.kin.same(owner, name),
            _ => vec![def],
        }
    }

    fn field_of(&self, ty: &Type, name: &str) -> Option<usize> {
        let written = match ty {
            Type::Record(shape) => shape.name.as_deref()?,
            Type::Enum(e) if e.name.ends_with('!') => e.name.trim_end_matches('!'),
            _ => return None,
        };
        // Its own field, or that of a class above it
        self.kin.line(written).iter().find_map(|of| {
            let at = self.defs.iter().find_map(|d| match d.kind {
                Kind::Struct(i) if d.name == *of => Some(i),
                Kind::Class(i) if d.name == *of => Some(self.structs + i),
                _ => None,
            })?;
            self.defs.iter().position(|d| matches!(d.kind, Kind::Field(i, _) if i == at) && d.name == name)
        })
    }

    /// The type of a variable. Nothing for a parameter, whose type is written.
    pub fn type_of(&self, def: &Def, types: &Types) -> Option<Type> {
        let bound = self.bound.get(def.from)?;
        let ty = bound.ty(types)?;
        let mut found = None;
        walk(&bound.pat, &ty, &mut |place| {
            if let Place::Name(span, ty) = place {
                if span == def.span {
                    found = Some(ty.clone());
                }
            }
        });
        found
    }

    /// The variables that can be seen at a place, the closest first. One that hides another one hides it here too.
    pub fn visible(&self, piece: Piece, at: usize) -> Vec<&Def> {
        let mut out: Vec<&Def> = vec![];
        let seen = |d: &&Def| (d.seen.start as usize) < at && at <= d.seen.end as usize;
        for d in self.defs.iter().rev().filter(|d| matches!(d.kind, Kind::Local { .. } | Kind::Param) && d.piece == piece).filter(seen) {
            if out.iter().all(|o| o.name != d.name) && !d.name.contains('\'') {
                out.push(d);
            }
        }
        out
    }
}

impl Bound {
    fn ty(&self, types: &Types) -> Option<Type> {
        match self.from {
            From::Written => None,
            From::Value(span) => types.wanted(span).cloned(),
            From::Item(span) => Some(match types.wanted(span)? {
                Type::List(t) => (**t).clone(),
                Type::Range => Type::Int,
                Type::Str => Type::Str,
                Type::Json => Type::Json,
                Type::Map(k, v) => Type::Tuple(vec![(**k).clone(), (**v).clone()]),
                _ => return None,
            }),
            From::Argument(span, i) => match types.wanted(span)? {
                Type::Fn(params, _) => params.get(i).cloned(),
                _ => None,
            },
        }
    }
}

enum Place<'a> {
    Name(Span, &'a Type),
    /// A field, the type of its record, and the pattern for its value
    Field(&'a Name, &'a Type, &'a Pat),
}

/// Goes through a pattern and the type of its value together.
fn walk(pat: &Pat, ty: &Type, f: &mut dyn FnMut(Place)) {
    match (&pat.kind, ty) {
        (PatKind::Bind(_), ty) => f(Place::Name(pat.span, ty)),
        (PatKind::Tuple(items), Type::Tuple(types)) => items.iter().zip(types).for_each(|(p, t)| walk(p, t, f)),
        (PatKind::Or(items), ty) => items.iter().for_each(|p| walk(p, ty, f)),
        (PatKind::Variant { name, args, .. }, ty) => {
            let types: Vec<Type> = match (ty, name.text.as_str()) {
                (Type::Option(t), "Some") | (Type::Result(t, _), "Ok") | (Type::Result(_, t), "Err") => vec![(**t).clone()],
                (Type::Enum(e), name) => e.variants.iter().find(|(n, _)| **n == *name).map_or(vec![], |v| v.1.clone()),
                _ => vec![],
            };
            args.iter().zip(&types).for_each(|(p, t)| walk(p, t, f));
        }
        (PatKind::Record { ty: named, fields, .. }, Type::Record(shape)) => {
            for (name, p) in fields {
                if named.is_none() {
                    f(Place::Field(name, ty, p));
                }
                if let Some(i) = shape.index(&name.text) {
                    walk(p, &shape.fields[i].1, f);
                }
            }
        }
        (PatKind::Record { fields, .. }, Type::Json) => fields.iter().for_each(|(_, p)| walk(p, ty, f)),
        _ => {}
    }
}
