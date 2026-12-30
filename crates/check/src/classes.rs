//! Classes. Before anything is looked at, each one becomes what the checker already knows: a struct with all of its fields, a function that
//! makes it, its own copy of every method that it has, and, when other classes extend it, an interface that stands for all of them. So
//! a call on a `Product` that may be a `Discounted` is a call of an interface, and nothing behind the checker learns about classes.
//!
//! Names that nobody can write: `Product!` is that interface, the type of a `Product` or of anything that extends it. `Product^` is the
//! record of exactly a `Product`, and the function that makes it for a class that extends it. `price^Product` is the method that `super`
//! reaches.
use crate::expr::Walk;
use crate::methods::widened;
use crate::typing::{ex, plain_type};
use crate::Cx;
use std::collections::{HashMap, HashSet};
use tanda_core::ast::{self, *};
use tanda_core::hir;
use tanda_core::types::{EnumType, Guard};
use tanda_core::{closest, Diag, Span, Type};

/// A class that extends one that extends one, and so on, more often than anybody writes
const DEEPEST: usize = 32;
/// Every class has its own copy of every method that it inherits
const MOST: usize = 10_000;

#[derive(Default)]
pub struct Classes {
    map: HashMap<String, Class>,
    /// For each function of the program that is made: the class whose text it is
    inside: Vec<Option<String>>,
    /// The function that makes each class, by both of its names
    pub makers: Vec<(String, u32)>,
    /// Which functions make a class, by their number
    pub made: HashMap<u32, String>,
}

pub struct Class {
    pub parent: Option<String>,
    pub is_abstract: bool,
    /// Others extend it, or it is abstract: its name is the type of all of them.
    pub open: bool,
    /// The name of its interface, when it is open
    pub sum: String,
    pub guard: Guard,
    /// It or one above it has `requires`
    pub checked: bool,
    /// The private fields and methods that it has, with the class that declares them
    private: HashMap<String, String>,
    /// The names of its fields and methods, also of the interfaces that it has
    members: HashSet<String>,
    /// The names of the parameters of the head
    pub params: Vec<String>,
}

impl Classes {
    pub fn get(&self, name: &str) -> Option<&Class> {
        self.map.get(name)
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn is_abstract(&self, name: Option<&str>) -> bool {
        name.and_then(|n| self.map.get(n)).is_some_and(|c| c.is_abstract)
    }

    /// The class whose text the function with this number is
    pub fn inside(&self, func: usize) -> Option<&str> {
        self.inside.get(func)?.as_deref()
    }

    /// Is `class` the class `of`, or one that extends it?
    pub fn is_a(&self, class: &str, of: &str) -> bool {
        let mut at = Some(class);
        while let Some(name) = at {
            if name == of {
                return true;
            }
            at = self.map.get(name).and_then(|c| c.parent.as_deref());
        }
        false
    }

    /// The class that declares the private member `name` of `class`, when the text of `inside` may not use it
    pub fn hidden(&self, class: &str, name: &str, inside: Option<&str>) -> Option<&str> {
        let by = self.map.get(class)?.private.get(name)?;
        (!inside.is_some_and(|inside| self.is_a(inside, by))).then_some(by.as_str())
    }

    /// Does an object of this class have a field or method of this name?
    pub fn has(&self, class: &str, name: &str) -> bool {
        self.map.get(class).is_some_and(|c| c.members.contains(name))
    }

    /// The classes that extend `name`, directly or not
    pub fn below(&self, name: &str) -> Vec<&str> {
        let mut all: Vec<&str> = self.map.keys().map(String::as_str).filter(|c| *c != name && self.is_a(c, name)).collect();
        all.sort_unstable();
        all
    }
}

/// A method of a class as one of its classes has it
#[derive(Clone)]
struct Has {
    name: String,
    /// The definitions, the one of the class at the top first. The last one is in force.
    defs: Vec<Def>,
}

#[derive(Clone)]
struct Def {
    class: String,
    func: usize,
    private: bool,
}

#[derive(Clone)]
struct Field {
    name: Name,
    ty: TypeExpr,
    private: bool,
}

#[derive(Clone, Default)]
struct Made {
    fields: Vec<Field>,
    methods: Vec<Has>,
    interfaces: Vec<TypeExpr>,
}

fn named(name: &str, args: Vec<TypeExpr>, span: Span) -> TypeExpr {
    TypeExpr { kind: TypeKind::Name(name.to_string(), args), span }
}

/// The same type, wherever it is written
fn same(a: &TypeExpr, b: &TypeExpr) -> bool {
    let all = |a: &[TypeExpr], b: &[TypeExpr]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b));
    match (&a.kind, &b.kind) {
        (TypeKind::Name(a, x), TypeKind::Name(b, y)) => a == b && all(x, y),
        (TypeKind::List(a), TypeKind::List(b)) => same(a, b),
        (TypeKind::Map(a, x), TypeKind::Map(b, y)) => same(a, b) && same(x, y),
        (TypeKind::Record(a), TypeKind::Record(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|((n, a), (m, b))| n.text == m.text && same(a, b))
        }
        (TypeKind::Tuple(a), TypeKind::Tuple(b)) => all(a, b),
        (TypeKind::Fn(a, x), TypeKind::Fn(b, y)) => all(a, b) && same(x, y),
        (TypeKind::Infer, TypeKind::Infer) => true,
        _ => false,
    }
}

fn same_params(a: &[TypeParam], b: &[TypeParam]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.name.text == b.name.text && a.bounds.len() == b.bounds.len() && a.bounds.iter().zip(&b.bounds).all(|(a, b)| same(a, b))
        })
}

fn word(t: &TypeExpr) -> &str {
    match &t.kind {
        TypeKind::Name(name, _) => name,
        _ => "",
    }
}

fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn own_name(text: &str, span: Span) -> Expr {
    expr(ExprKind::Name(text.to_string()), span)
}

struct Making<'a> {
    p: &'a Program,
    decls: HashMap<&'a str, &'a ClassDecl>,
    /// In the order of the text
    order: Vec<&'a ClassDecl>,
    parents: HashMap<&'a str, (&'a str, &'a [Expr], Span)>,
    open: HashSet<&'a str>,
    made: HashMap<&'a str, Made>,
    errors: Vec<Diag>,
}

impl<'a> Making<'a> {
    fn error(&mut self, code: &'static str, span: Span, msg: impl Into<String>) {
        self.errors.push(Diag::new(code, span, msg));
    }

    /// Who extends whom, without circles
    fn parents(&mut self) {
        for c in self.order.clone() {
            let mut found: Option<(&str, &[Expr], Span)> = None;
            for (ty, args) in &c.supers {
                let name = word(ty);
                let Some((&parent, _)) = self.decls.get_key_value(name) else {
                    if args.is_some() {
                        let what = if self.p.structs.iter().any(|s| s.name.text == name) { "a struct" } else { "no class" };
                        self.error("C023", ty.span, format!("{name} is {what}: only a class can be extended, and takes arguments"));
                    }
                    continue;
                };
                if let TypeKind::Name(_, types) = &ty.kind {
                    if !types.is_empty() {
                        self.error("C023", ty.span, format!("{name} takes no types here: a class with type parameters cannot be extended"));
                    }
                }
                if found.is_some() {
                    self.error("C023", ty.span, format!("a class extends one class: keep {name} in a field, or make it an interface"));
                    continue;
                }
                found = Some((parent, args.as_deref().unwrap_or(&[]), ty.span));
            }
            if let Some(found) = found {
                self.parents.insert(&c.name.text, found);
            }
        }
        let mut too_deep = false;
        for c in self.order.clone() {
            let mut seen = HashSet::from([c.name.text.as_str()]);
            let mut at = c.name.text.as_str();
            while let Some(&(parent, _, span)) = self.parents.get(at) {
                if !seen.insert(parent) || seen.len() > DEEPEST {
                    if seen.len() <= DEEPEST {
                        // `parent` is in the circle, which the class where this began need not be.
                        let next = self.parents.get(parent).map_or(parent, |p| p.0);
                        self.error("C023", span, format!("{parent} extends itself, through {next}"));
                        self.parents.remove(at);
                    } else {
                        // Those below it are too deep for the same reason: one message.
                        if !std::mem::replace(&mut too_deep, true) {
                            let msg = format!("{} extends more than {DEEPEST} classes, one on top of the other", c.name.text);
                            self.error("C023", span, msg);
                        }
                        self.parents.remove(c.name.text.as_str());
                    }
                    break;
                }
                at = parent;
            }
        }
        for c in self.order.clone() {
            if c.is_abstract {
                self.open.insert(&c.name.text);
            }
            if let Some(&(parent, _, _)) = self.parents.get(c.name.text.as_str()) {
                self.open.insert(parent);
            }
        }
        for c in self.order.clone() {
            let name = c.name.text.as_str();
            if !c.generics.is_empty() && (self.open.contains(name) || self.parents.contains_key(name)) {
                let msg = "a class with type parameters cannot extend, be extended or be abstract: give it an interface, or one class for each type";
                self.error("C023", c.name.span, msg);
                self.parents.remove(name);
                self.open.remove(name);
                self.parents.retain(|_, (parent, _, _)| *parent != name);
            }
        }
    }

    /// The classes above this one, the top first, and itself
    fn chain(&self, name: &'a str) -> Vec<&'a str> {
        let mut chain = vec![name];
        while let Some(&(parent, _, _)) = self.parents.get(chain[chain.len() - 1]) {
            chain.push(parent);
        }
        chain.reverse();
        chain
    }

    /// What the class has: what is above it, and what it says itself
    fn class(&mut self, c: &'a ClassDecl, of: &HashMap<(&str, u32), usize>) {
        let name = c.name.text.as_str();
        let parent = self.parents.get(name).copied();
        let above = parent.and_then(|(p, _, _)| self.made.get(p).cloned()).unwrap_or_default();
        let mut made = above.clone();
        let passed = parent.map_or_else(HashSet::new, |(p, args, _)| self.passed(c, p, args));
        let mut seen: HashSet<&str> = HashSet::new();
        for (field, in_head) in c.params.iter().map(|f| (f, true)).chain(c.fields.iter().map(|f| (f, false))) {
            let text = field.name.text.as_str();
            if !seen.insert(text) {
                self.error("C011", field.name.span, format!("{text} is there twice in {name}"));
                continue;
            }
            match above.fields.iter().find(|f| f.name.text == text) {
                None => made.fields.push(Field { name: field.name.clone(), ty: field.ty.clone(), private: field.private }),
                Some(known) if in_head && passed.contains(text) => {
                    if field.private {
                        self.error(
                            "C023",
                            field.name.span,
                            format!("{text} is a field of the class above, which says whether it is private"),
                        );
                    } else if !same(&known.ty, &field.ty) {
                        self.error("C023", field.ty.span, format!("{text} is a field of the class above: write its type as it is there"));
                    }
                }
                Some(_) => {
                    let msg = match (parent, in_head) {
                        (Some((p, _, _)), true) => {
                            format!("{text} is a field of {p} already: give it to {p}(...) as its {text}, or take another name")
                        }
                        _ => format!("{text} is a field of the class above already: take another name"),
                    };
                    self.error("C011", field.name.span, msg);
                }
            }
        }
        for ty in &c.supers {
            let face = &ty.0;
            if !self.decls.contains_key(word(face)) && !made.interfaces.iter().any(|t| same(t, face)) {
                made.interfaces.push(face.clone());
            }
        }
        for member in &c.methods {
            let Some(&func) = of.get(&(name, member.name.span.start)) else { continue };
            self.method(c, &mut made, &above, member, func);
        }
        for has in &made.methods {
            let text = has.name.as_str();
            let def = &has.defs[has.defs.len() - 1];
            if def.private && def.class != name {
                let faces = c.supers.iter().map(|s| &s.0).filter(|t| !self.decls.contains_key(word(t)));
                if let Some(face) = faces.into_iter().find(|t| self.asks(word(t), text)) {
                    let msg = format!(
                        "{} asks for {text}, which is private in {}: leave out private there, or {} here",
                        word(face),
                        def.class,
                        word(face)
                    );
                    self.error("C023", face.span, msg);
                }
            }
            if let Some(field) = made.fields.iter().find(|f| f.name.text == text) {
                let at = self.p.funcs[has.defs[has.defs.len() - 1].func].name.span;
                // A field and a method of the same class are reported for the struct that is made of it.
                let own = self
                    .decls
                    .get(has.defs[0].class.as_str())
                    .is_some_and(|d| d.params.iter().chain(&d.fields).any(|f| f.name.text == text));
                if !own {
                    self.error("C011", at.max_start(field.name.span), format!("{text} is a field and a method of {name}"));
                }
            }
        }
        if !c.is_abstract {
            let open: Vec<String> = made
                .methods
                .iter()
                .filter_map(|has| {
                    let def = &has.defs[has.defs.len() - 1];
                    let bare = self.p.funcs[def.func].owner.as_ref().is_some_and(|o| o.bare);
                    (bare && def.class != name).then(|| format!("fn {} of {}", has.name, def.class))
                })
                .collect();
            if !open.is_empty() {
                let msg = format!("{name} has to have {}, which have no body there: write them with override", open.join(" and "));
                self.error("C023", c.name.span, msg);
            }
        }
        self.made.insert(name, made);
    }

    /// The fields of the class above that the head of this one gives to it under their own names
    fn passed(&self, c: &'a ClassDecl, parent: &'a str, args: &'a [Expr]) -> HashSet<&'a str> {
        let Some(&above) = self.decls.get(parent) else { return HashSet::new() };
        let mut passed = HashSet::new();
        for (i, arg) in args.iter().enumerate() {
            let (to, value) = match &arg.kind {
                ExprKind::Named(to, value) => (Some(to.text.as_str()), &**value),
                _ => (above.params.get(i).map(|p| p.name.text.as_str()), arg),
            };
            if let (Some(to), ExprKind::Name(from)) = (to, &value.kind) {
                if to == from && c.params.iter().any(|p| p.name.text == *from) {
                    passed.insert(to);
                }
            }
        }
        passed
    }

    fn method(&mut self, c: &'a ClassDecl, made: &mut Made, above: &Made, member: &'a Member, func: usize) {
        let p = self.p;
        let f = &p.funcs[func];
        let Some(owner) = &f.owner else { return };
        let (name, text) = (c.name.text.as_str(), f.name.text.as_str());
        if owner.bare {
            if owner.receiver == Receiver::None {
                self.error("C023", f.name.span, format!("{text} has no body and no self: only a method may be left open"));
            } else if !c.is_abstract {
                let msg = format!("{text} has no body: write one, or say abstract class {name}");
                self.error("C023", f.name.span, msg);
            }
            if !(f.requires.is_empty() && f.ensures.is_empty()) {
                self.error("C050", f.name.span, "a contract needs a body: write it at the classes that have one");
            }
        }
        if owner.receiver == Receiver::None {
            if member.overrides {
                self.error("C023", f.name.span, format!("{text} has no self, so there is nothing that it could override"));
            }
            return;
        }
        let def = Def { class: name.to_string(), func, private: member.private };
        // A second one in the same class is reported for the struct that is made of it.
        if made.methods.iter().any(|h| h.name == text && h.defs.iter().any(|d| d.class == name)) {
            made.methods.push(Has { name: text.to_string(), defs: vec![def] });
            return;
        }
        let known = above.methods.iter().position(|h| h.name == text);
        let in_face = made.interfaces.iter().any(|t| self.asks(word(t), text));
        if member.private && in_face {
            self.error("C023", f.name.span, format!("{text} is asked for by an interface, which anybody may call: leave out private"));
        }
        let Some(at) = known else {
            if member.overrides && !in_face {
                let names: Vec<&str> = above.methods.iter().map(|h| h.name.as_str()).collect();
                let near = closest(text, names.iter().copied());
                let mut diag = Diag::new("C023", f.name.span, format!("{text} overrides nothing: no class above {name} has it"));
                if let Some(near) = near {
                    diag.msg.push_str(&format!(", did you mean \"{near}\"?"));
                    diag = diag.fix(f.name.span, near);
                }
                self.errors.push(diag);
            }
            made.methods.push(Has { name: text.to_string(), defs: vec![def] });
            return;
        };
        let base = made.methods[at].defs[made.methods[at].defs.len() - 1].clone();
        let g = &p.funcs[base.func];
        let Some(other) = &g.owner else { return };
        if !member.overrides {
            let msg = format!("{} has {text} already: write override fn {text} to replace it", base.class);
            let start = Span { start: f.span.start, end: f.span.start };
            self.errors.push(Diag::new("C023", f.name.span, msg).fix(start, "override "));
        }
        if member.private != base.private {
            let msg = match base.private {
                true => format!("{text} is private in {}: write private override fn {text}", base.class),
                false => format!("{text} can be seen in {}, so it cannot be private here", base.class),
            };
            self.error("C023", f.name.span, msg);
        }
        let skip = |f: &FnDecl| f.params.iter().skip(1).map(|(n, t)| (n.text.clone(), t.clone())).collect::<Vec<_>>();
        let (mine, theirs) = (skip(f), skip(g));
        let result = |f: &'a FnDecl| f.result.clone().unwrap_or_else(|| named("()", vec![], f.name.span));
        let alike = owner.receiver == other.receiver
            && mine.len() == theirs.len()
            && mine.iter().zip(&theirs).all(|((n, a), (m, b))| n == m && same(a, b))
            && same(&result(f), &result(g))
            && same_params(&f.generics, &g.generics);
        if !alike {
            let msg = format!(
                "{text} has to have the head that it has in {}: the same self or mut self, the same names and types, and the same result",
                base.class
            );
            self.error("C023", f.name.span, msg);
        }
        if !f.defaults.is_empty() {
            let msg = format!("{text} takes the values that {} gives its parameters: leave them out here", base.class);
            self.error("C023", f.name.span, msg);
        }
        if let Some(first) = f.requires.first() {
            let msg =
                format!("an override cannot ask for more than the method that it replaces: move requires to {text} of {}", base.class);
            self.error("C050", first.span, msg);
        }
        made.methods[at].defs.push(def);
    }

    /// Does the interface ask for a method of this name?
    fn asks(&self, face: &str, method: &str) -> bool {
        let asked = |g: &FnDecl| g.owner.as_ref().is_some_and(|o| o.interface && self.stands_for(face, &o.name.text));
        self.p.funcs.iter().any(|g| g.name.text == method && asked(g))
    }

    /// Does the interface `a` stand for `b` too?
    fn stands_for(&self, a: &str, b: &str) -> bool {
        let mut open = vec![a];
        let mut seen = HashSet::new();
        while let Some(at) = open.pop() {
            if at == b {
                return true;
            }
            if seen.insert(at) {
                open.extend(self.p.interfaces.iter().filter(|i| i.name.text == at).flat_map(|i| i.parents.iter().map(word)));
            }
        }
        false
    }

    /// The function that makes a class
    fn maker(&mut self, c: &'a ClassDecl) -> FnDecl {
        let name = c.name.text.as_str();
        let span = c.span;
        let params = c.params.iter().map(|f| (f.name.clone(), f.ty.clone())).collect();
        let mut defaults = vec![];
        for f in &c.params {
            match &f.value {
                Some(value) => defaults.push(value.clone()),
                None if !defaults.is_empty() => {
                    let msg = format!("{} has no value, and one before it has: give it one, or move it to the front", f.name.text);
                    self.error("C023", f.name.span, msg);
                }
                None => {}
            }
        }
        let made = self.made.get(name).cloned().unwrap_or_default();
        let above: Vec<String> = self
            .parents
            .get(name)
            .and_then(|(p, _, _)| self.made.get(p))
            .map_or(vec![], |m| m.fields.iter().map(|f| f.name.text.clone()).collect());
        let mut stmts = vec![];
        let binding = |text: &str, ty: Option<TypeExpr>, value: Expr| {
            let span = value.span;
            Stmt::Let { pat: Pat { kind: PatKind::Bind(text.to_string()), span }, mutable: false, ty, value, span }
        };
        if let Some(&(parent, args, at)) = self.parents.get(name) {
            let func = Box::new(own_name(&format!("{parent}^"), at));
            let call = expr(ExprKind::Call { func, types: vec![], args: args.to_vec() }, at);
            stmts.push(binding("super^", None, call));
        }
        for f in &c.fields {
            if let Some(value) = &f.value {
                stmts.push(binding(&f.name.text, Some(f.ty.clone()), value.clone()));
            }
        }
        let fields = made
            .fields
            .iter()
            .map(|f| {
                let at = Span { start: c.name.span.start, end: c.name.span.end };
                let value = match above.contains(&f.name.text) {
                    true => expr(ExprKind::Field(Box::new(own_name("super^", at)), f.name.clone()), at),
                    false => own_name(&f.name.text, f.name.span),
                };
                (f.name.clone(), value)
            })
            .collect();
        let record = expr(ExprKind::Record { ty: Some(c.name.clone()), fields, base: None }, c.name.span);
        let args = c.generics.iter().map(|g| named(&g.name.text, vec![], g.name.span)).collect();
        FnDecl {
            attrs: vec![],
            owner: None,
            name: c.name.clone(),
            generics: c.generics.clone(),
            params,
            defaults,
            result: Some(named(&format!("{name}^"), args, c.name.span)),
            requires: c.requires.clone(),
            ensures: vec![],
            body: Block { stmts, tail: Some(Box::new(record)), span },
            span,
        }
    }

    /// What looks at the conditions of a class again, after a method that changed an object of it: `C^kept(self)` reads the fields, and
    /// `C^held` has the conditions, so that a broken one is reported as at the constructor.
    fn kept(&mut self, c: &'a ClassDecl) -> [FnDecl; 2] {
        let name = c.name.text.as_str();
        let mut params: Vec<(Name, TypeExpr)> = vec![];
        let mut requires: Vec<Expr> = vec![];
        for decl in self.chain(name).iter().filter_map(|a| self.decls.get(a)) {
            requires.extend(decl.requires.iter().cloned());
            for p in &decl.params {
                if !params.iter().any(|(n, _)| n.text == p.name.text) {
                    params.push((p.name.clone(), p.ty.clone()));
                }
            }
        }
        let span = c.name.span;
        let args = c.generics.iter().map(|g| named(&g.name.text, vec![], g.name.span)).collect();
        let this = Name { text: "object".into(), span };
        let fields = params.iter().map(|(n, _)| expr(ExprKind::Field(Box::new(own_name("object", span)), n.clone()), span)).collect();
        let held = expr(ExprKind::Call { func: Box::new(own_name(&format!("{name}^held"), span)), types: vec![], args: fields }, span);
        let function = |word: &str, params, requires, tail| FnDecl {
            attrs: vec![],
            owner: None,
            name: Name { text: format!("{name}^{word}"), span },
            generics: c.generics.clone(),
            params,
            defaults: vec![],
            result: Some(named("Bool", vec![], span)),
            requires,
            ensures: vec![],
            body: Block { stmts: vec![], tail: Some(Box::new(tail)), span },
            span: c.span,
        };
        let yes = expr(ExprKind::Bool(true), span);
        [function("held", params, requires, yes), function("kept", vec![(this, named(&format!("{name}^"), args, span))], vec![], held)]
    }

    /// The method as `class` has it: the text of the definition `at`, for a `self` of this class
    fn copy(&self, class: &'a ClassDecl, has: &Has, at: usize, name: String) -> FnDecl {
        let def = &has.defs[at];
        let mut f = self.p.funcs[def.func].clone();
        let root = &self.p.funcs[has.defs[0].func];
        // What holds for the method that is replaced holds for this one.
        let mut ensures: Vec<Expr> = vec![];
        for above in &has.defs[..at] {
            ensures.extend(self.p.funcs[above.func].ensures.iter().cloned());
        }
        ensures.append(&mut f.ensures);
        f.ensures = ensures;
        if at > 0 {
            f.requires = root.requires.clone();
            f.defaults = root.defaults.clone();
        }
        f.name.text = name;
        let args: Vec<TypeExpr> = class.generics.iter().map(|g| named(&g.name.text, vec![], g.name.span)).collect();
        if let Some(owner) = &mut f.owner {
            owner.name.text = class.name.text.clone();
        }
        if let Some((_, ty)) = f.params.first_mut() {
            *ty = named(&format!("{}^", class.name.text), args, ty.span);
        }
        f
    }

    /// The method of the interface of an open class
    fn stub(&self, class: &str, has: &Has) -> FnDecl {
        let root = &self.p.funcs[has.defs[0].func];
        let mut f = root.clone();
        let span = f.name.span;
        let face = named(&format!("{class}!"), vec![], span);
        let this = TypeParam { name: Name { text: "Self".into(), span }, bounds: vec![face] };
        f.generics.insert(0, this);
        if let Some(owner) = &mut f.owner {
            *owner = Owner {
                name: Name { text: format!("{class}!"), span: owner.name.span },
                interface: true,
                generics: 1,
                receiver: owner.receiver,
                class: false,
                bare: true,
            };
        }
        if let Some((_, ty)) = f.params.first_mut() {
            *ty = named("Self", vec![], ty.span);
        }
        (f.requires, f.ensures) = (vec![], vec![]);
        f.body = Block { span, ..Block::default() };
        f
    }
}

trait Later {
    fn max_start(self, other: Span) -> Span;
}

impl Later for Span {
    /// The one that stands further down
    fn max_start(self, other: Span) -> Span {
        if other.start > self.start {
            other
        } else {
            self
        }
    }
}

/// The program that the checker looks at, and what it has to remember about the classes. None when there are no classes.
pub fn expand(p: &Program) -> Option<(Program, Classes, Vec<Diag>)> {
    let in_class = |f: &&FnDecl| f.owner.as_ref().is_some_and(|o| o.class);
    if p.classes.is_empty() {
        return None;
    }
    let mut order: Vec<&ClassDecl> = vec![];
    let mut decls: HashMap<&str, &ClassDecl> = HashMap::new();
    let mut errors = vec![];
    // A class with the name of another type is left out: one message, and nothing that follows from it.
    let types: HashSet<&str> = (p.structs.iter().map(|s| &s.name))
        .chain(p.enums.iter().map(|e| &e.name))
        .chain(p.interfaces.iter().map(|i| &i.name))
        .chain(p.aliases.iter().map(|a| &a.name))
        .map(|n| n.text.as_str())
        .collect();
    for c in &p.classes {
        let name = c.name.text.as_str();
        if plain_type(name).is_some() || matches!(name, "Option" | "Result" | "Shared") {
            errors.push(Diag::new("C011", c.name.span, format!("{name} is a type of the language: take another name")));
            continue;
        }
        if types.contains(c.name.text.as_str()) {
            errors.push(Diag::new("C011", c.name.span, format!("{} is defined twice", c.name.text)));
            continue;
        }
        match decls.get(c.name.text.as_str()) {
            Some(_) => errors.push(Diag::new("C011", c.name.span, format!("{} is defined twice", c.name.text))),
            None => {
                decls.insert(&c.name.text, c);
                order.push(c);
            }
        }
    }
    let mut m = Making { p, decls, order, parents: HashMap::new(), open: HashSet::new(), made: HashMap::new(), errors };
    m.parents();
    // Where each method of a class is, by the place of its name
    let of: HashMap<(&str, u32), usize> = p
        .funcs
        .iter()
        .enumerate()
        .filter(|(_, f)| in_class(f))
        .map(|(i, f)| ((f.owner.as_ref().map_or("", |o| o.name.text.as_str()), f.name.span.start), i))
        .collect();
    let mut by_depth = m.order.clone();
    by_depth.sort_by_key(|c| m.chain(&c.name.text).len());
    let mut methods = 0;
    for c in by_depth {
        // What it declares and what it inherits: an override counts twice, which is near enough for a limit.
        methods += m.chain(&c.name.text).iter().map(|x| m.decls.get(x).map_or(0, |d| d.methods.len())).sum::<usize>();
        if methods > MOST {
            m.error(
                "C023",
                c.name.span,
                format!("the classes of this program have more than {MOST} methods, with those that they inherit"),
            );
            // With only some of them made, all that uses the others would be a mistake too.
            return Some((Program::default(), Classes::default(), m.errors));
        }
        m.class(c, &of);
    }

    let mut out = p.clone();
    out.classes = vec![];
    out.funcs = vec![];
    let mut classes = Classes::default();
    for (name, _) in &p.impls {
        if m.decls.contains_key(name.text.as_str()) {
            let msg = format!("{} is a class: name the interface behind `:` in its head, and write the functions inside of it", name.text);
            m.errors.push(Diag::new("C023", name.span, msg));
        }
    }
    out.impls.retain(|(name, _)| !m.decls.contains_key(name.text.as_str()));
    for f in &p.funcs {
        if in_class(&f) {
            continue;
        }
        if let Some(owner) = f.owner.as_ref().filter(|o| !o.interface) {
            if m.decls.contains_key(owner.name.text.as_str()) {
                // For `impl Interface for Class` that is said already.
                if !p.impls.iter().any(|(name, _)| name.text == owner.name.text) {
                    let msg = format!("{} is a class: write its functions inside of it", owner.name.text);
                    m.errors.push(Diag::new("C023", f.name.span, msg));
                }
                continue;
            }
        }
        out.funcs.push(f.clone());
        classes.inside.push(None);
    }
    for c in m.order.clone() {
        let name = c.name.text.as_str();
        let chain = m.chain(name);
        let made = m.made.get(name).cloned().unwrap_or_default();
        let span = c.name.span;
        let above: Vec<TypeExpr> =
            chain.iter().filter(|a| **a != name && m.open.contains(*a)).map(|a| named(&format!("{a}!"), vec![], span)).collect();
        let open = m.open.contains(name);
        let mut interfaces = above.clone();
        if open {
            interfaces.push(named(&format!("{name}!"), vec![], span));
        }
        interfaces.extend(made.interfaces.iter().cloned());
        let fields: Vec<(Name, TypeExpr)> = made.fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect();
        let defaults = vec![None; fields.len()];
        out.structs.push(StructDecl {
            attrs: vec![],
            name: c.name.clone(),
            generics: c.generics.clone(),
            interfaces,
            fields,
            defaults,
            rules: vec![],
        });
        if open {
            let mut parents = above;
            parents.extend(made.interfaces.iter().cloned());
            let face = Name { text: format!("{name}!"), span };
            out.interfaces.push(InterfaceDecl { name: face, generics: vec![], parents });
        }
        let checked = chain.iter().any(|a| m.decls.get(a).is_some_and(|c| !c.requires.is_empty()));
        let mut private: HashMap<String, String> = HashMap::new();
        let mut members: HashSet<String> = made.fields.iter().map(|f| f.name.text.clone()).collect();
        for &a in &chain {
            let Some(decl) = m.decls.get(a) else { continue };
            let hidden = decl.params.iter().chain(&decl.fields).filter(|f| f.private).map(|f| &f.name.text);
            let hidden = hidden.chain(decl.methods.iter().filter(|m| m.private).map(|m| &m.name.text));
            private.extend(hidden.map(|n| (n.clone(), a.to_string())));
            members.extend(decl.methods.iter().map(|m| m.name.text.clone()));
        }
        for face in &made.interfaces {
            let asked = p.funcs.iter().filter(|g| g.owner.as_ref().is_some_and(|o| o.interface && m.stands_for(word(face), &o.name.text)));
            members.extend(asked.map(|g| g.name.text.clone()));
        }
        let guard = match made.fields.iter().any(|f| f.private) {
            true => Guard::Hidden,
            false => Guard::Class,
        };
        let parent = m.parents.get(name).map(|(p, _, _)| p.to_string());
        let params = c.params.iter().map(|f| f.name.text.clone()).collect();
        let class = Class { parent, is_abstract: c.is_abstract, open, sum: format!("{name}!"), guard, checked, private, members, params };
        classes.map.insert(name.to_string(), class);

        let number = out.funcs.len() as u32;
        out.funcs.push(m.maker(c));
        classes.inside.push(Some(name.to_string()));
        classes.made.insert(number, name.to_string());
        classes.makers.push((format!("{name}^"), number));
        if !c.is_abstract {
            classes.makers.push((name.to_string(), number));
        }
        let mut changes = false;
        for has in &made.methods {
            let top = has.defs.len() - 1;
            let mut copy = m.copy(c, has, top, has.name.clone());
            // Only here, and not for what `super` reaches: the method that calls it may not be done yet.
            if checked && copy.owner.as_ref().is_some_and(|o| o.receiver == Receiver::Change && !o.bare) {
                changes = true;
                let at = copy.name.span;
                let func = Box::new(own_name(&format!("{name}^kept"), at));
                copy.ensures.push(expr(ExprKind::Call { func, types: vec![], args: vec![own_name("self", at)] }, at));
            }
            out.funcs.push(copy);
            classes.inside.push(Some(has.defs[top].class.clone()));
            for (at, def) in has.defs.iter().enumerate().take(top) {
                if !p.funcs[def.func].owner.as_ref().is_some_and(|o| o.bare) {
                    out.funcs.push(m.copy(c, has, at, format!("{}^{}", has.name, def.class)));
                    classes.inside.push(Some(def.class.clone()));
                }
            }
            if open {
                out.funcs.push(m.stub(name, has));
                classes.inside.push(Some(name.to_string()));
            }
        }
        if changes {
            for f in m.kept(c) {
                out.funcs.push(f);
                classes.inside.push(Some(name.to_string()));
            }
        }
        // Functions without self belong to the class that says them.
        for member in &c.methods {
            let Some(f) = of.get(&(name, member.name.span.start)).map(|i| &p.funcs[*i]) else { continue };
            if f.owner.as_ref().is_some_and(|o| o.receiver == Receiver::None && !o.bare) {
                out.funcs.push(f.clone());
                classes.inside.push(Some(name.to_string()));
            }
        }
    }
    Some((out, classes, m.errors))
}

/// The arm of a `match` that gives a name to an object of a class and all that extend it
pub struct Narrowed {
    pub pat: hir::Pat,
    pub slot: u32,
    pub ty: Type,
}

impl<'a> Cx<'a> {
    /// The class of a value: of exactly one, or of one and all that extend it
    pub fn class_of(&self, ty: &Type) -> Option<&'a str> {
        let classes: &'a Classes = self.classes;
        let name = match ty {
            Type::Record(s) => s.name.as_deref()?,
            Type::Enum(e) if e.interface => e.name.strip_suffix('!')?,
            Type::Own(own) => own.faces.iter().find_map(|f| f.name.strip_suffix('!'))?,
            _ => return None,
        };
        classes.map.get_key_value(name).map(|(name, _)| name.as_str())
    }

    /// When values of classes come together, and one of these classes is above all the others: its type. So `[R(), Q()]` is what
    /// `[Q(), R()]` is, when R extends Q.
    pub fn common_class(&mut self, types: &[Type], span: Span) -> Option<Type> {
        let first = types.first()?;
        if types.iter().all(|t| t == first) {
            return None;
        }
        let classes: &'a Classes = self.classes;
        let found: Vec<&str> = types.iter().map(|t| if let Type::Own(_) = t { None } else { self.class_of(t) }).collect::<Option<_>>()?;
        let top = found.iter().find(|top| found.iter().all(|c| classes.is_a(c, top)))?;
        let class = classes.get(top)?;
        match class.open {
            true => self.named(&class.sum, span),
            // A class that nothing extends has one type.
            false => None,
        }
    }

    /// Is it a class that extends another one? Then its type says too little about the next value of a list.
    pub fn extends(&self, ty: &Type) -> bool {
        self.class_of(ty).and_then(|c| self.classes.get(c)).is_some_and(|c| c.parent.is_some())
    }

    /// Reports the use of a private field or method outside of its class. True when it was one.
    pub fn private_use(&mut self, ty: &Type, member: &str, span: Span) -> bool {
        let Some(class) = self.class_of(ty) else { return false };
        let classes: &'a Classes = self.classes;
        let Some(by) = classes.hidden(class, member, self.inside) else { return false };
        let msg = format!("{member} is private in {by}: only {by} and the classes that extend it may use it");
        self.error("C020", span, msg);
        true
    }

    /// The fields of a class with `requires` are only changed through `self`, in a method with `mut self`, after which the conditions are
    /// looked at again. Or they would mean nothing.
    pub fn kept_field(&self, ty: &Type, field: &str, this: bool, span: Span) -> Option<Diag> {
        let class = self.class_of(ty)?;
        let own = this && self.inside.is_some();
        (self.classes.get(class)?.checked && !own).then(|| {
            let msg = format!("{class} checks its fields, so {field} is changed only through self, in a method of {class} with mut self");
            Diag::new("C030", span, msg)
        })
    }

    /// The field `name` of an object that may be of several classes: where it is in each of them
    pub fn class_field(&mut self, of: &EnumType, name: &Name) -> Option<(Walk, Type)> {
        let class = of.name.strip_suffix('!').unwrap_or_default();
        let shape = match self.named(class, name.span) {
            Some(Type::Record(shape)) => shape,
            _ => return None,
        };
        let Some(index) = shape.index(&name.text) else {
            let names: Vec<&str> = shape.fields.iter().map(|(n, _)| &**n).collect();
            let hint = match self.classes.below(class).iter().find(|c| self.classes.has(c, &name.text)) {
                Some(below) => format!("only {below} has it: match finds out which class it is"),
                None => format!("it has {}", names.join(", ")),
            };
            self.unknown("C020", &format!("{class} has no field \"{}\"", name.text), &name.text, name.span, &names, &hint);
            return None;
        };
        let ty = shape.fields[index].1.clone();
        if self.private_use(&Type::Record(shape), &name.text, name.span) {
            return None;
        }
        let arms = of.variants.iter().map(|(_, types)| {
            let inner = types[0].clone();
            let at = match &inner {
                Type::Record(s) => s.index(&name.text).unwrap_or(0),
                _ => 0,
            };
            (at as u32, inner, self.slot())
        });
        Some((Walk::Case(arms.collect()), ty))
    }

    /// Does the pattern name a class of the family of `class`?
    fn names_class(&self, pat: &ast::Pat, class: &str) -> bool {
        let family = |name: &str| self.classes.get(name).is_some() && (self.classes.is_a(name, class) || self.classes.is_a(class, name));
        match &pat.kind {
            PatKind::Variant { of: None, name, .. } => family(&name.text),
            PatKind::Bind(name) => family(name),
            PatKind::Record { ty: Some(name), .. } => family(&name.text) && name.text != class,
            PatKind::Or(items) => items.iter().any(|p| self.names_class(p, class)),
            _ => false,
        }
    }

    /// What `match` looks at. Inside of a method, `self` is seen as the class that says the method, so that its arms can ask for those that
    /// extend it.
    pub fn looked_at<'p>(&mut self, written: &ast::Expr, value: hir::Expr, mut pats: impl Iterator<Item = &'p ast::Pat>) -> hir::Expr {
        let classes: &'a Classes = self.classes;
        let Some(inside) = self.inside.filter(|_| matches!(&written.kind, ast::ExprKind::Name(n) if n == "self")) else { return value };
        let Some(class) = classes.get(inside).filter(|c| c.open) else { return value };
        if !pats.any(|p| self.names_class(p, inside)) {
            return value;
        }
        match self.named(&class.sum, written.span) {
            Some(sum) => self.coerce(value, &sum),
            None => value,
        }
    }

    /// Which cases of an object are those of `class` and of what extends it
    fn cases_of(&self, of: &EnumType, class: &str) -> Vec<u32> {
        let all = of.variants.iter().enumerate();
        all.filter(|(_, (name, _))| self.classes.is_a(name, class)).map(|(i, _)| i as u32).collect()
    }

    /// `Discounted(d)`, where others extend Discounted: `d` is one of all of them. None when the pattern is not such a thing.
    pub fn narrowed(&mut self, pat: &ast::Pat, ty: &Type) -> Option<Narrowed> {
        let PatKind::Variant { of: None, name, args } = &pat.kind else { return None };
        let [inner] = &args[..] else { return None };
        let PatKind::Bind(binding) = &inner.kind else { return None };
        let Type::Enum(of) = self.known(ty) else { return None };
        let base = of.name.strip_suffix('!')?;
        let classes: &'a Classes = self.classes;
        let class = classes.get(&name.text).filter(|c| c.open && classes.is_a(&name.text, base))?;
        let cases = self.cases_of(&of, &name.text);
        if cases.is_empty() {
            return None;
        }
        let pat = hir::Pat::Or(cases.into_iter().map(|i| hir::Pat::Variant(i, vec![hir::Pat::Any])).collect());
        let ty = self.named(&class.sum, name.span)?;
        let slot = self.bind(binding, ty.clone(), false, inner.span);
        Some(Narrowed { pat, slot, ty })
    }

    /// A pattern that names a class, for an object that may be of several. None when it is an ordinary case.
    pub fn class_pattern(&mut self, of: &EnumType, name: &Name, args: &[ast::Pat], span: Span) -> Option<hir::Pat> {
        let base = of.name.strip_suffix('!')?;
        let classes: &'a Classes = self.classes;
        let class = classes.get(&name.text)?;
        let never = Some(hir::Pat::Any);
        if !classes.is_a(&name.text, base) {
            self.error("C041", span, format!("{} is not {base} or a class that extends it", name.text));
            return never;
        }
        let cases = self.cases_of(of, &name.text);
        if cases.is_empty() {
            self.error("C041", span, format!("no object is a {}: it is abstract, and no class extends it", name.text));
            return never;
        }
        if !class.open {
            return None;
        }
        match args {
            [a] if matches!(a.kind, PatKind::Any) => {}
            [a] if matches!(a.kind, PatKind::Bind(_)) => {
                let msg = format!(
                    "a name for {} and all that extend it can only stand for the whole value of a match: match it in an arm of its own",
                    name.text
                );
                self.error("C041", span, msg);
            }
            _ => self.error("C041", span, format!("write {}(x) or {}(_), and read its fields from x", name.text, name.text)),
        }
        Some(hir::Pat::Or(cases.into_iter().map(|i| hir::Pat::Variant(i, vec![hir::Pat::Any])).collect()))
    }

    /// An arm for a class after one that takes all of its objects is never reached.
    pub fn taken(&mut self, ty: &Type, pat: &hir::Pat, guarded: bool, seen: &mut HashSet<u32>, span: Span) {
        fn cases(pat: &hir::Pat, out: &mut Vec<u32>) -> bool {
            match pat {
                hir::Pat::Variant(i, inner) if inner.iter().all(|p| matches!(p, hir::Pat::Any | hir::Pat::Bind(_))) => {
                    out.push(*i);
                    true
                }
                hir::Pat::Or(items) => items.iter().all(|p| cases(p, out)),
                _ => false,
            }
        }
        if !matches!(self.shallow(ty), Type::Enum(e) if e.name.ends_with('!')) {
            return;
        }
        let mut own = vec![];
        if !cases(pat, &mut own) {
            return;
        }
        if !own.is_empty() && own.iter().all(|i| seen.contains(i)) {
            self.error("C041", span, "this arm is never reached: the arms above take every object that it could: put it before them");
        }
        if !guarded {
            seen.extend(own);
        }
    }
}

impl Cx<'_> {
    /// `e`, with the name of a narrowed arm standing for the whole value, which is in the slot `whole`
    pub fn after_narrowing(&mut self, name: &Narrowed, whole: u32, of: &Type, e: hir::Expr) -> hir::Expr {
        let span = e.span;
        let mut value = ex(hir::ExprKind::Local(whole), of.clone(), span);
        if let (Type::Enum(from), Type::Enum(want)) = (of, &name.ty) {
            if from.name != want.name {
                let slot = self.slot();
                for _ in 1..from.variants.len() {
                    self.slot();
                }
                value = widened(value, from, want, slot);
            }
        }
        let keep = ex(hir::ExprKind::Let { pat: hir::Pat::Bind(name.slot), value: Box::new(value) }, Type::Unit, span);
        let ty = e.ty.clone();
        ex(hir::ExprKind::Block { items: vec![keep, e], value: true }, ty, span)
    }
}
