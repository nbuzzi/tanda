//! What can stand at the cursor. A name that nobody else has is put there, the program is read with it, and the tree says what kind of
//! place it is and which type stands before the dot.
use crate::doc::Doc;
use crate::names::{homes, prefix, Kind};
use crate::scan::{self, Kind as Bits};
use crate::show;
use crate::types::Piece;
use crate::walk::{parts, pat_parts, type_parts, Node};
use serde_json::{json, Value};
use tanda_core::ast::*;
use tanda_core::builtins::{self, Builtin};
use tanda_core::{Span, Type};

const MARK: &str = "tanda__cursor";

enum Place {
    /// After a dot: where what stands before it is
    Member(Span),
    /// After `::`
    Case(String),
    /// A value, or the beginning of a statement
    Value,
    Type,
    /// After `<T:`
    Bound,
    /// After `struct S:`
    Interface,
    /// In a pattern, for the value at this place
    Pattern(Option<Span>),
    /// `Row { na }`: the struct, the place of the record, and the fields that are there
    Field(Option<String>, Span, Vec<String>),
    /// After `needs`
    Effect,
    /// A new name, which nobody can propose
    New,
}

/// `snippets`: the editor can jump between places in the new text.
pub fn complete(doc: &Doc, at: usize, trigger: Option<&str>, snippets: bool) -> Value {
    let src = &doc.text;
    if let Some(text) = scan::inside(doc.bits(), at) {
        return quoted(doc, at, text.start);
    }
    let (start, end) = scan::word_at(src, at);
    if src[start..end].starts_with(|c: char| c.is_ascii_digit()) {
        return json!([]);
    }
    let before = scan::before(doc.bits(), start).map_or("", |i| doc.bits()[i].text(src));
    if trigger == Some(":") && before != "::" {
        return json!([]);
    }
    let marked = doc.marked(end, MARK);
    let mut program = marked.read().program.clone();
    let place = look(&mut program).unwrap_or(match before {
        "." => Place::Member(Span::default()),
        "::" | "fn" | "struct" | "enum" | "interface" | "const" | "let" => Place::New,
        _ => Place::Value,
    });
    let called = src[end..].starts_with('(');
    if before == "@" {
        let mut list = List { doc, range: doc.span(Span::new(start, end)), snippets: snippets && !called, items: vec![] };
        list.annotations(start);
        return Value::Array(list.items);
    }
    let mut list = List { doc: &marked, range: doc.span(Span::new(start, end)), snippets: snippets && !called, items: vec![] };
    let piece = marked.piece_at(start);
    match place {
        Place::New => {}
        Place::Member(of) => match marked.types(piece).of(of) {
            Some(ty) => list.members(ty),
            None if marked.names().is_type(marked.text.get(of.start as usize..of.end as usize).unwrap_or("")) => {
                list.cases(&marked.text[of.start as usize..of.end as usize]);
            }
            None => list.every_method(),
        },
        Place::Case(of) => list.cases(&of),
        Place::Type => list.types(at),
        Place::Bound => {
            for b in tanda_core::types::Bound::ALL {
                list.add(b.word(), 8, "", b.help(), "2", b.word().into());
            }
            list.interfaces();
        }
        Place::Interface => list.interfaces(),
        Place::Effect => {
            for effect in tanda_core::Effect::ALL {
                let word = effect.word();
                let text = if list.snippets && !effect.is_whole() { format!("{word}(\"$1\")$0") } else { word.into() };
                list.add(word, 14, "effect", show::effect_help(word).unwrap_or(""), "1", text);
            }
        }
        Place::Pattern(value) => list.patterns(value.and_then(|v| marked.types(piece).of(v).cloned())),
        Place::Field(of, record, there) => {
            let short = list.fields(of.as_deref(), marked.types(piece).wanted(record), &there);
            if short {
                list.variables(piece, start);
            }
        }
        Place::Value => {
            if let Some((f, skip)) = crate::help::called(&marked, start).filter(|_| matches!(before, "(" | ",")) {
                list.arguments(f, skip);
            }
            list.variables(piece, start);
            if marked.names().ensures.iter().any(|s| s.start as usize <= start && start <= s.end as usize) {
                list.add("result", 6, "the value that the function gives back", "", "1", "result".into());
            }
            list.names();
            list.words(statement(doc, start));
        }
    }
    Value::Array(list.items)
}

/// Inside of a text there is nothing to propose, except in the first one of an annotation that takes a name.
fn quoted(doc: &Doc, at: usize, from: usize) -> Value {
    let src = &doc.text;
    let bits = doc.bits();
    let i = bits.partition_point(|b| b.start < from);
    let word = |back: usize| i.checked_sub(back).map_or("", |i| bits[i].text(src));
    let annotation = if word(1) == "(" && word(3) == "@" { word(2) } else { "" };
    let (start, end) = scan::word_at(src, at);
    let mut list = List { doc, range: doc.span(Span::new(start, end)), snippets: false, items: vec![] };
    match annotation {
        "guard" | "middleware" | "interceptor" | "filter" | "check" => {
            let p = &doc.read().program;
            // A route or a service is not asked around another one.
            for f in p.funcs.iter().filter(|f| f.owner.is_none() && f.attrs.is_empty() && f.name.text != "main") {
                list.add(&f.name.text, 3, &show::func_text(f), "", "1", f.name.text.clone());
            }
        }
        "limit" => {
            list.add("body", 12, "", "The most bytes of a body, such as \"5 MB\".", "1", "body".into());
            list.add("time", 12, "", "How long the program may work on a request, such as \"2 s\".", "1", "time".into());
            list.add("file", 12, "", "The most bytes of one file of a form, such as \"1 MB\".", "1", "file".into());
            list.add("parts", 12, "", "The most parts of a form with files, such as \"20\".", "1", "parts".into());
            list.add("part header", 12, "", "The most bytes of the headers of one part, such as \"8 KB\".", "1", "part header".into());
        }
        _ => {}
    }
    Value::Array(list.items)
}

/// Does a statement begin here?
fn statement(doc: &Doc, at: usize) -> bool {
    let Some(i) = scan::before(doc.bits(), at) else { return true };
    let bit = doc.bits()[i];
    let text = bit.text(&doc.text);
    if i > 0 && doc.bits()[i - 1].kind == Bits::Text && doc.bits()[i - 1].open {
        return false; // The `{` begins a hole of a text.
    }
    let goes_on = bit.kind == Bits::Sign && !matches!(text, ")" | "]" | "}" | "?" | ";" | "{");
    matches!(text, ";" | "{" | "}") || (doc.text.get(bit.end..at).is_some_and(|t| t.contains('\n')) && !goes_on)
}

// ---- where the cursor is ----

fn marks(name: &str) -> bool {
    name.contains(MARK)
}

fn look(p: &mut Program) -> Option<Place> {
    let new = |name: &Name| marks(&name.text).then_some(Place::New);
    if p.needs.iter().any(|n| marks(&n.kind.text)) {
        return Some(Place::Effect);
    }
    let mut found = None;
    let params = p
        .funcs
        .iter()
        .map(|f| &f.generics)
        .chain(p.structs.iter().map(|s| &s.generics))
        .chain(p.enums.iter().map(|e| &e.generics))
        .chain(p.interfaces.iter().map(|i| &i.generics));
    for param in params.flatten() {
        found = found.or_else(|| new(&param.name));
        found = found.or_else(|| param.bounds.iter().any(|b| matches!(&b.kind, TypeKind::Name(n, _) if marks(n))).then_some(Place::Bound));
    }
    let faces = p.structs.iter().map(|s| &s.interfaces).chain(p.enums.iter().map(|e| &e.interfaces)).flatten();
    for face in faces.chain(p.interfaces.iter().flat_map(|i| &i.parents)).chain(p.impls.iter().map(|(_, face)| face)) {
        found = found.or_else(|| matches!(&face.kind, TypeKind::Name(n, _) if marks(n)).then_some(Place::Interface));
    }
    found = found.or_else(|| p.interfaces.iter().find_map(|i| new(&i.name)));
    for a in &mut p.aliases {
        found = found.or_else(|| new(&a.name)).or_else(|| node(Node::Type(&mut a.ty)));
    }
    for s in &mut p.structs {
        found = found.or_else(|| new(&s.name));
        for (name, ty) in &mut s.fields {
            found = found.or_else(|| new(name)).or_else(|| node(Node::Type(ty)));
        }
        found = found.or_else(|| s.defaults.iter_mut().flatten().find_map(|e| node(Node::Expr(e))));
    }
    for c in &mut p.classes {
        found = found.or_else(|| new(&c.name));
        for field in c.params.iter_mut().chain(&mut c.fields) {
            found = found.or_else(|| new(&field.name)).or_else(|| node(Node::Type(&mut field.ty)));
            found = found.or_else(|| field.value.iter_mut().find_map(|e| node(Node::Expr(e))));
        }
        for (face, args) in &mut c.supers {
            found = found.or_else(|| matches!(&face.kind, TypeKind::Name(n, _) if marks(n)).then_some(Place::Interface));
            found = found.or_else(|| args.iter_mut().flatten().find_map(|e| node(Node::Expr(e))));
        }
        found = found.or_else(|| c.requires.iter_mut().find_map(|e| node(Node::Expr(e))));
    }
    for e in &mut p.enums {
        found = found.or_else(|| new(&e.name));
        for (name, types) in &mut e.variants {
            found = found.or_else(|| new(name)).or_else(|| types.iter_mut().find_map(|t| node(Node::Type(t))));
        }
    }
    for c in &mut p.consts {
        found = found.or_else(|| new(&c.name)).or_else(|| c.ty.iter_mut().find_map(|t| node(Node::Type(t))));
        found = found.or_else(|| node(Node::Expr(&mut c.value)));
    }
    for f in &mut p.funcs {
        found = found.or_else(|| new(&f.name));
        for (name, ty) in &mut f.params {
            found = found.or_else(|| new(name)).or_else(|| node(Node::Type(ty)));
        }
        found = found.or_else(|| f.defaults.iter_mut().find_map(|e| node(Node::Expr(e))));
        found = found.or_else(|| f.result.iter_mut().find_map(|t| node(Node::Type(t))));
        found = found.or_else(|| f.requires.iter_mut().chain(&mut f.ensures).find_map(|e| node(Node::Expr(e))));
        found = found.or_else(|| node(Node::Block(&mut f.body)));
    }
    for t in &mut p.tests {
        found = found.or_else(|| node(Node::Block(&mut t.body)));
    }
    found.or_else(|| node(Node::Block(&mut p.main)))
}

fn node(n: Node) -> Option<Place> {
    match n {
        Node::Name(name) => marks(&name.text).then_some(Place::Value),
        Node::Type(t) => match &mut t.kind {
            TypeKind::Name(name, _) if marks(name) => Some(Place::Type),
            TypeKind::Record(fields) if fields.iter().any(|(n, _)| marks(&n.text)) => Some(Place::New),
            kind => type_parts(kind).into_iter().find_map(node),
        },
        Node::Pat(p) => pattern(p, None),
        Node::Block(b) => {
            for s in &mut b.stmts {
                let found = match s {
                    Stmt::Let { pat, ty, value, .. } => {
                        let new = pattern(pat, None).map(|p| {
                            if let (PatKind::Bind(_), Place::Pattern(_)) = (&pat.kind, &p) {
                                Place::New
                            } else {
                                p
                            }
                        });
                        new.or_else(|| ty.iter_mut().find_map(|t| node(Node::Type(t)))).or_else(|| node(Node::Expr(value)))
                    }
                    Stmt::Expr(e) => node(Node::Expr(e)),
                };
                if found.is_some() {
                    return found;
                }
            }
            b.tail.as_mut().and_then(|e| node(Node::Expr(e)))
        }
        Node::Expr(e) => expr(e),
    }
}

fn expr(e: &mut Expr) -> Option<Place> {
    let span = e.span;
    match &mut e.kind {
        ExprKind::Name(name) if marks(name) => return Some(Place::Value),
        ExprKind::Field(of, name) if marks(&name.text) => return Some(Place::Member(of.span)),
        ExprKind::Method { recv, name, .. } if marks(&name.text) => return Some(Place::Member(recv.span)),
        ExprKind::Path(of, name) if marks(&name.text) => return Some(Place::Case(of.text.clone())),
        ExprKind::Record { ty, fields, .. } => {
            if fields.iter().any(|(n, _)| marks(&n.text)) {
                let there = fields.iter().filter(|(n, _)| !marks(&n.text)).map(|(n, _)| n.text.clone());
                return Some(Place::Field(ty.as_ref().map(|t| t.text.clone()), span, there.collect()));
            }
        }
        ExprKind::Lambda { params, body } => {
            for (pat, ty) in params {
                if let Some(found) = pattern(pat, None) {
                    return Some(if let Place::Pattern(_) = found { Place::New } else { found });
                }
                if let Some(found) = ty.as_mut().and_then(|t| node(Node::Type(t))) {
                    return Some(found);
                }
            }
            return expr(body);
        }
        ExprKind::IfLet { pat, value, .. } | ExprKind::WhileLet { pat, value, .. } => {
            if let Some(found) = pattern(pat, Some(value.span)) {
                return Some(found);
            }
        }
        ExprKind::Match { value, arms } => {
            let at = value.span;
            if let Some(found) = arms.iter_mut().find_map(|arm| pattern(&mut arm.pat, Some(at))) {
                return Some(found);
            }
        }
        _ => {}
    }
    parts(&mut e.kind).into_iter().find_map(node)
}

fn pattern(p: &mut Pat, value: Option<Span>) -> Option<Place> {
    match &mut p.kind {
        PatKind::Bind(name) if marks(name) => Some(Place::Pattern(value)),
        PatKind::Variant { of, name, .. } if marks(&name.text) => {
            Some(of.as_ref().map_or(Place::Pattern(value), |of| Place::Case(of.text.clone())))
        }
        PatKind::Record { ty, fields, .. } if fields.iter().any(|(n, _)| marks(&n.text)) => {
            let there = fields.iter().filter(|(n, _)| !marks(&n.text)).map(|(n, _)| n.text.clone());
            // A name here is new, so the variables around it are of no use. The empty place says that.
            Some(Place::Field(ty.as_ref().map(|t| t.text.clone()), Span::default(), there.collect()))
        }
        // The value of the inner one is not known by its place.
        kind => pat_parts(kind).into_iter().find_map(|n| match n {
            Node::Pat(p) => pattern(p, None),
            _ => None,
        }),
    }
}

// ---- what can stand there ----

struct List<'a> {
    doc: &'a Doc,
    range: Value,
    snippets: bool,
    items: Vec<Value>,
}

fn boxed(ty: Type) -> Box<Type> {
    Box::new(ty)
}

impl List<'_> {
    /// `rank` puts what is closest first. `new` is a snippet when the editor knows them.
    fn add(&mut self, label: &str, kind: u8, detail: &str, help: &str, rank: &str, new: String) {
        let mut item = json!({
            "label": label,
            "kind": kind,
            "sortText": format!("{rank}{label}"),
            "textEdit": {"range": self.range, "newText": new},
        });
        if new != label {
            item["insertTextFormat"] = json!(2);
        }
        if !detail.is_empty() {
            item["detail"] = json!(detail);
        }
        if !help.is_empty() {
            item["documentation"] = json!({"kind": "markdown", "value": help});
        }
        self.items.push(item);
    }

    /// A call with a place for each argument
    fn call(&self, name: &str, params: &[Type]) -> String {
        if !self.snippets {
            return name.into();
        }
        let mut n = 0;
        let mut next = |what: &str| {
            n += 1;
            if what.is_empty() {
                format!("${n}")
            } else {
                format!("${{{n}:{what}}}")
            }
        };
        let args: Vec<String> = params
            .iter()
            .map(|p| {
                let Type::Fn(inside, _) = p else { return next("") };
                let names: Vec<String> = inside
                    .iter()
                    .enumerate()
                    .map(|(i, t)| match (t, i) {
                        (Type::Tuple(items), _) if items.len() == 2 => format!("({}, {})", next("a"), next("b")),
                        (_, 0) if inside.len() == 2 => next("all"),
                        _ => next("x"),
                    })
                    .collect();
                format!("|{}| {}", names.join(", "), next(""))
            })
            .collect();
        format!("{name}({}){}", args.join(", "), if args.is_empty() { "" } else { "$0" })
    }

    fn method(&mut self, b: &'static Builtin, ty: Option<&Type>, rank: &str) {
        let name = b.name.rsplit('.').next().unwrap_or(b.name);
        let (text, _) = show::builtin_text(b, ty, true);
        let sig = show::filled(b, ty);
        let new = self.call(name, &sig.params[1..]);
        self.add(name, 2, &text, &show::builtin_help(b), rank, new);
    }

    fn members(&mut self, ty: &Type) {
        match ty {
            Type::Record(shape) => {
                for (name, ty) in &shape.fields {
                    self.add(name, 5, &ty.to_string(), "", "1", name.to_string());
                }
            }
            Type::Tuple(items) => {
                for (i, ty) in items.iter().enumerate() {
                    self.add(&i.to_string(), 5, &ty.to_string(), "", "1", i.to_string());
                }
            }
            // A class that others extend: the fields that it has itself, and may be seen from anywhere
            Type::Enum(of) if of.name.ends_with('!') => {
                let doc = self.doc;
                let classes = &doc.read().program.classes;
                for name in doc.names().kin.line(of.name.trim_end_matches('!')) {
                    let Some(class) = classes.iter().find(|c| c.name.text == name) else { continue };
                    for f in class.params.iter().chain(&class.fields).filter(|f| !f.private) {
                        self.add(&f.name.text, 5, &show::type_text(&f.ty), "", "1", f.name.text.clone());
                    }
                }
            }
            _ => {}
        }
        let doc = self.doc;
        let mut seen: Vec<&str> = vec![];
        for of in homes(ty).iter().flat_map(|of| doc.names().kin.line(of)) {
            for f in doc.read().program.funcs.iter() {
                let own = f.owner.as_ref().is_some_and(|o| o.name.text == of && o.receiver != Receiver::None);
                if own && !seen.contains(&f.name.text.as_str()) && !marks(&f.name.text) {
                    seen.push(&f.name.text);
                    self.func(f, 1, "1");
                }
            }
        }
        let word = prefix(ty);
        let range = Type::List(boxed(Type::Int));
        let own = if *ty == Type::Range { &range } else { ty };
        let of = |b: &&'static Builtin, prefix: &str| b.name.split_once('.').is_some_and(|(p, _)| p == prefix);
        let methods: Vec<&'static Builtin> = builtins::ALL.iter().filter(|b| of(b, word)).collect();
        for b in &methods {
            // `join`, `flatten` and `to_map` are only for some lists.
            let first = show::filled(b, None).params.into_iter().next();
            if first.is_none_or(|want| fits(&want, own)) {
                self.method(b, Some(own), "2");
            }
        }
        if *ty == Type::Int {
            for b in builtins::ALL.iter().filter(|b| of(b, "float")) {
                if methods.iter().all(|m| m.name.rsplit('.').next() != b.name.rsplit('.').next()) {
                    self.method(b, Some(&Type::Float), "3");
                }
            }
        }
        if matches!(ty, Type::Open(kind) if !kind.is_data()) {
            for b in builtins::ALL.iter().filter(|b| of(b, tanda_core::open::SHARED)) {
                self.method(b, Some(ty), "2");
            }
        }
        // Functions of the program whose first parameter takes it
        for f in doc.read().program.funcs.iter().filter(|f| f.owner.is_none()) {
            if f.params.first().is_some_and(|(_, t)| show::may_take(t, ty, &f.generics)) && !marks(&f.name.text) {
                self.func(f, 1, "2");
            }
        }
        // Plain functions may be called like this too.
        for b in builtins::ALL.iter().filter(|b| !b.name.contains('.')) {
            let sig = tanda_core::types::signature(b.sig);
            let takes = match sig.params.first() {
                Some(Type::Param(_)) => matches!(b.name, "to_json" | "to_json_pretty" | "to_yaml" | "str"),
                Some(first) => first == ty,
                None => false,
            };
            if takes {
                self.method(b, Some(ty), "4");
            }
        }
    }

    /// A call of a function of the program, without the arguments that stand before the dot
    fn func(&mut self, f: &FnDecl, before: usize, rank: &str) {
        let (params, result) = show::func_parts(f);
        let (text, _) = show::call_text(&f.name.text, &params[before..], &result);
        let new = self.call(&f.name.text, &vec![Type::Unit; (params.len() - f.defaults.len()).max(before) - before]);
        self.add(&f.name.text, if f.owner.is_some() { 2 } else { 3 }, &text, "", rank, new);
    }

    /// `size: ` in a call
    fn arguments(&mut self, f: &FnDecl, before: usize) {
        for (name, ty) in f.params.iter().skip(before).filter(|(name, _)| !marks(&name.text)) {
            let new = if self.snippets { format!("{}: $0", name.text) } else { format!("{}: ", name.text) };
            self.add(&format!("{}:", name.text), 5, &show::type_text(ty), "", "2", new);
        }
    }

    fn interfaces(&mut self) {
        let doc = self.doc;
        for def in doc.names().defs.iter().filter(|d| matches!(d.kind, Kind::Interface(_)) && !marks(&d.name)) {
            self.add(&def.name, 8, &show::def_text(&doc.read().program, def, None), "", "1", def.name.clone());
        }
    }

    /// The type is not known: every method there is, each name once.
    fn every_method(&mut self) {
        let mut seen: Vec<&str> = vec![];
        for b in builtins::ALL {
            let Some((_, name)) = b.name.split_once('.') else { continue };
            if !seen.contains(&name) {
                seen.push(name);
                self.method(b, None, "2");
            }
        }
    }

    fn cases(&mut self, of: &str) {
        let doc = self.doc;
        let own = |f: &&FnDecl| f.owner.as_ref().is_some_and(|o| o.name.text == of && o.receiver == Receiver::None) && !marks(&f.name.text);
        doc.read().program.funcs.iter().filter(own).for_each(|f| self.func(f, 0, "1"));
        if let Some(e) = doc.read().program.enums.iter().find(|e| e.name.text == of) {
            for (name, types) in &e.variants {
                self.case(&name.text, &name.text, types, "1");
            }
        } else if let "Int" | "Float" = of {
            for name in ["MAX", "MIN"] {
                self.add(name, 21, of, "", "1", name.into());
            }
        } else if of == "Ptr" {
            self.add("NULL", 21, of, "", "1", "NULL".into());
        }
    }

    fn case(&mut self, label: &str, name: &str, types: &[TypeExpr], rank: &str) {
        let detail = types.iter().map(show::type_text).collect::<Vec<_>>().join(", ");
        let new = if types.is_empty() { name.to_string() } else { self.call(name, &vec![Type::Unit; types.len()]) };
        self.add(label, 20, &detail, "", rank, new);
    }

    /// Fields that are not written yet. Says whether a variable can stand here as well, as in `{name}`.
    fn fields(&mut self, of: Option<&str>, expected: Option<&Type>, there: &[String]) -> bool {
        let doc = self.doc;
        let written = of.and_then(|of| doc.read().program.structs.iter().find(|s| s.name.text == of));
        let fields: Vec<(String, String)> = match (written, expected) {
            (Some(s), _) => s.fields.iter().map(|(n, t)| (n.text.clone(), show::type_text(t))).collect(),
            (None, Some(Type::Record(shape))) => shape.fields.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect(),
            _ => vec![],
        };
        for (name, ty) in fields.iter().filter(|(n, _)| !there.contains(n) && !marks(n)) {
            let new = if self.snippets { format!("{name}: $0") } else { name.clone() };
            self.add(name, 5, ty, "", "1", new);
        }
        of.is_none()
    }

    fn variables(&mut self, piece: Piece, at: usize) {
        let doc = self.doc;
        let types = doc.types(piece);
        for def in doc.names().visible(piece, at) {
            if marks(&def.name) {
                continue;
            }
            let ty = match def.kind {
                Kind::Param => show::def_text(&doc.read().program, def, None).split_once(": ").map(|(_, t)| t.to_string()),
                _ => doc.names().type_of(def, &types).map(|t| t.to_string()),
            };
            self.add(&def.name, 6, &ty.unwrap_or_default(), "", "1", def.name.clone());
        }
    }

    /// Everything of the top level, and the builtin functions
    fn names(&mut self) {
        let doc = self.doc;
        let p = &doc.read().program;
        for f in p.funcs.iter().filter(|f| f.owner.is_none() && !marks(&f.name.text)) {
            let new = self.call(&f.name.text, &vec![Type::Unit; f.params.len() - f.defaults.len()]);
            self.add(&f.name.text, 3, &show::func_text(f), "", "2", new);
        }
        for def in doc.names().defs.iter().filter(|d| matches!(d.kind, Kind::Const(_)) && !marks(&d.name)) {
            self.add(&def.name, 21, &show::def_text(p, def, None), "", "2", def.name.clone());
        }
        for f in p.externs.iter().filter(|f| !marks(&f.name.text)) {
            let (params, result) = show::extern_parts(f);
            let (text, _) = show::call_text(&f.name.text, &params, &result);
            let new = self.call(&f.name.text, &vec![Type::Unit; params.len()]);
            self.add(&f.name.text, 3, &text, "", "2", new);
        }
        for s in p.structs.iter().filter(|s| !marks(&s.name.text)) {
            let fields: Vec<String> = s.fields.iter().enumerate().map(|(i, (n, _))| format!("{}: ${}", n.text, i + 1)).collect();
            let new = if self.snippets { format!("{} {{ {} }}$0", s.name.text, fields.join(", ")) } else { s.name.text.clone() };
            self.add(&s.name.text, 22, "struct", "", "3", new);
        }
        // Its constructor, with the parameters that have no value
        for c in p.classes.iter().filter(|c| !c.is_abstract && !marks(&c.name.text)) {
            let new = self.call(&c.name.text, &vec![Type::Unit; c.params.iter().filter(|f| f.value.is_none()).count()]);
            self.add(&c.name.text, 4, &show::class_head(c), "", "2", new);
        }
        for e in &p.enums {
            for (name, types) in &e.variants {
                let full = format!("{}::{}", e.name.text, name.text);
                self.case(&full, &full, types, "3");
            }
        }
        for (name, count) in [("Some", 1), ("None", 0), ("Ok", 1), ("Err", 1)] {
            let new = if count > 0 { self.call(name, &[Type::Unit]) } else { name.into() };
            self.add(name, 20, "", &show::type_help(name).unwrap_or_default(), "4", new);
        }
        for b in builtins::ALL.iter().filter(|b| !b.name.contains('.')) {
            let (text, _) = show::builtin_text(b, None, false);
            let new = self.call(b.name, &tanda_core::types::signature(b.sig).params);
            self.add(b.name, 3, &text, &show::builtin_help(b), "4", new);
        }
    }

    fn annotations(&mut self, at: usize) {
        let all = if scan::in_struct(&self.doc.text, self.doc.bits(), at) { show::RULES } else { show::ANNOTATIONS };
        for (name, written, help) in all {
            let text = if self.snippets { written.to_string() } else { name.to_string() };
            self.add(name, 14, &show::annotation_text(written), help, "1", text);
        }
    }

    fn words(&mut self, statement: bool) {
        let values = ["if", "match", "try", "true", "false", "return", "break", "continue", "loop"];
        let more = [
            "let",
            "for",
            "while",
            "assert",
            "fn",
            "struct",
            "enum",
            "interface",
            "impl",
            "type",
            "const",
            "test",
            "needs",
            "extern",
            "use",
        ];
        for word in values.iter().chain(if statement { &more[..] } else { &[] }) {
            self.add(word, 14, "", show::word_help(word).unwrap_or(""), "5", word.to_string());
        }
    }

    fn types(&mut self, at: usize) {
        let doc = self.doc;
        let p = &doc.read().program;
        for f in p.funcs.iter().filter(|f| (f.span.start as usize) < at && at <= f.span.end as usize) {
            for param in &f.generics {
                self.add(&param.name.text, 25, &show::with_params("", std::slice::from_ref(param)), "", "1", param.name.text.clone());
            }
        }
        for def in doc.names().defs.iter().filter(|d| {
            let kind = matches!(d.kind, Kind::Struct(_) | Kind::Class(_) | Kind::Enum(_) | Kind::Interface(_) | Kind::Alias(_));
            kind && !marks(&d.name)
        }) {
            let kind = match def.kind {
                Kind::Struct(_) => 22,
                Kind::Class(_) => 7,
                Kind::Interface(_) => 8,
                _ => 13,
            };
            self.add(&def.name, kind, &show::def_text(p, def, None), "", "1", def.name.clone());
        }
        let names = [
            "Int", "Float", "Str", "Bool", "Bytes", "Json", "Range", "Ptr", "Option", "Result", "File", "Hit", "Out", "Resp", "Gamepad",
            "Obj", "Upload",
        ];
        for name in names.into_iter().chain(tanda_core::open::KINDS.iter().map(|k| k.name)) {
            let new = match name {
                "Option" if self.snippets => "Option<$1>$0".into(),
                "Result" if self.snippets => "Result<$1, ${2:Str}>$0".into(),
                _ => name.to_string(),
            };
            self.add(name, 25, "", &show::type_help(name).unwrap_or_default(), "2", new);
        }
    }

    fn patterns(&mut self, value: Option<Type>) {
        let doc = self.doc;
        let p = &doc.read().program;
        let names: &[(&str, usize)] = match &value {
            Some(Type::Option(_)) => &[("Some", 1), ("None", 0)],
            Some(Type::Result(..)) => &[("Ok", 1), ("Err", 1)],
            Some(Type::Bool) => &[("true", 0), ("false", 0)],
            None => &[("Some", 1), ("None", 0), ("Ok", 1), ("Err", 1)],
            _ => &[],
        };
        for (name, count) in names {
            let new = self.call(name, &vec![Type::Unit; *count]);
            self.add(name, 20, "", "", "1", if *count == 0 { name.to_string() } else { new });
        }
        for e in &p.enums {
            let fits = value.as_ref().is_none_or(|t| matches!(t, Type::Enum(of) if *of.name == *e.name.text));
            for (name, types) in e.variants.iter().filter(|_| fits) {
                let full = format!("{}::{}", e.name.text, name.text);
                self.case(&full, &full, types, "1");
            }
        }
        if let Some(Type::Record(shape)) = &value {
            let fields: Vec<String> = shape.fields.iter().map(|(n, _)| n.to_string()).collect();
            let name = shape.name.as_ref().map(|n| format!("{n} ")).unwrap_or_default();
            let text = format!("{name}{{ {} }}", fields.join(", "));
            self.add(&text, 22, "", "", "1", text.clone());
        }
        self.add("_", 14, "", "Everything else", "2", "_".into());
    }
}

/// Can a value of this type stand where a signature has `want`?
fn fits(want: &Type, have: &Type) -> bool {
    match (want, have) {
        (Type::Param(_), _) | (_, Type::Var(_)) => true,
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) | (Type::Shared(a), Type::Shared(b)) => fits(a, b),
        (Type::Map(a, b), Type::Map(c, d)) | (Type::Result(a, b), Type::Result(c, d)) => fits(a, c) && fits(b, d),
        (Type::Tuple(a), Type::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| fits(a, b)),
        _ => want == have,
    }
}
