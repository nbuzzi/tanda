//! One open file, and what is known about it. Everything is worked out when it is first asked for, and kept until the text changes.
use crate::lines::Lines;
use crate::mend::{self, Read};
use crate::names::{self, Def, Kind, Names, Short, Use};
use crate::scan::{self, Bit};
use crate::show;
use crate::types::{self, Piece, Types};
use serde_json::{json, Value};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use tanda_core::ast::{Name, Stmt};
use tanda_core::{Diag, Fix, Span, Type};

pub struct Doc {
    pub text: String,
    pub lines: Lines,
    pub version: Value,
    /// A name that stands at the cursor, which the text does not have
    mark: Option<(usize, &'static str)>,
    read: OnceCell<Read>,
    bits: OnceCell<Vec<Bit>>,
    names: OnceCell<Names>,
    whole: OnceCell<Result<Rc<Types>, Vec<Diag>>>,
    pieces: RefCell<HashMap<Piece, Rc<Types>>>,
    typed_uses: RefCell<HashMap<Option<Piece>, Rc<Vec<Use>>>>,
}

fn range(span: Span) -> std::ops::Range<usize> {
    span.start as usize..span.end.max(span.start) as usize
}

fn holds(span: Span, at: usize) -> bool {
    span.start as usize <= at && at <= span.end as usize
}

impl Doc {
    pub fn new(text: String, version: Value) -> Doc {
        let lines = Lines::new(&text);
        Doc {
            text,
            lines,
            version,
            mark: None,
            read: OnceCell::new(),
            bits: OnceCell::new(),
            names: OnceCell::new(),
            whole: OnceCell::new(),
            pieces: RefCell::default(),
            typed_uses: RefCell::default(),
        }
    }

    /// The same text with a name at a place
    pub fn marked(&self, at: usize, word: &'static str) -> Doc {
        Doc { mark: Some((at, word)), ..Doc::new(self.text.clone(), Value::Null) }
    }

    pub fn read(&self) -> &Read {
        self.read.get_or_init(|| mend::read(&self.text, self.mark))
    }

    pub fn bits(&self) -> &[Bit] {
        self.bits.get_or_init(|| scan::scan(&self.text))
    }

    pub fn names(&self) -> &Names {
        self.names.get_or_init(|| names::names(&self.read().program, &self.text))
    }

    fn whole(&self) -> &Result<Rc<Types>, Vec<Diag>> {
        self.whole.get_or_init(|| types::check_all(&self.read().program, &self.text).map(Rc::new))
    }

    pub fn types(&self, piece: Piece) -> Rc<Types> {
        if let Some(Ok(types)) = self.whole.get() {
            return types.clone();
        }
        if let Some(types) = self.pieces.borrow().get(&piece) {
            return types.clone();
        }
        let types = Rc::new(types::types(&self.read().program, &self.text, piece));
        self.pieces.borrow_mut().insert(piece, types.clone());
        types
    }

    pub fn piece_at(&self, at: usize) -> Piece {
        let p = &self.read().program;
        if let Some(i) = p.funcs.iter().position(|f| holds(f.span, at)) {
            return Piece::Func(i);
        }
        p.tests.iter().position(|t| holds(t.span, at)).map_or(Piece::Main, Piece::Test)
    }

    // ---- messages ----

    pub fn errors(&self) -> Vec<Diag> {
        let read = self.read();
        if read.errors.is_empty() {
            return self.whole().as_ref().err().cloned().unwrap_or_default();
        }
        // The checker says nothing about a program that the parser refuses. But one unfinished line should not hide the mistakes of
        // other functions: those are shown when it is sure that nothing is missing for them.
        let mut errors = read.errors.clone();
        let broken: Option<Vec<Piece>> = read.spots.iter().map(|at| self.body_at(*at as usize)).collect();
        if let (false, Some(broken)) = (read.guessed, broken) {
            let others = self.whole().as_ref().err().cloned().unwrap_or_default();
            let sure = |e: &Diag| e.code != "C060" && !broken.contains(&self.piece_at(e.span.start as usize));
            errors.extend(others.into_iter().filter(sure));
            errors.sort_by_key(|e| e.span.start);
        }
        errors
    }

    /// The function, test or main program whose statements stand at a place. Nothing for a declaration.
    fn body_at(&self, at: usize) -> Option<Piece> {
        let p = &self.read().program;
        match self.piece_at(at) {
            Piece::Func(i) => holds(p.funcs[i].body.span, at).then_some(Piece::Func(i)),
            Piece::Test(i) => Some(Piece::Test(i)),
            Piece::Main => {
                let inside = |s: &Stmt| match s {
                    Stmt::Let { span, .. } => holds(*span, at),
                    Stmt::Expr(e) => holds(e.span, at),
                };
                (p.main.stmts.iter().any(inside) || p.main.tail.iter().any(|e| holds(e.span, at))).then_some(Piece::Main)
            }
        }
    }

    pub fn span(&self, span: Span) -> Value {
        self.lines.span(&self.text, span)
    }

    pub fn diagnostics(&self) -> Value {
        let one = |e: &Diag| {
            let mut span = e.span;
            // Something to see also at the end of a line
            if span.start >= span.end {
                span.start =
                    span.start.saturating_sub(1).max(self.lines.range(&self.text, self.lines.line_of(span.start as usize)).0 as u32);
            }
            json!({
                "range": self.span(span),
                "severity": 1,
                "code": e.code,
                "codeDescription": {"href": format!("https://tandalang.dev/error-codes/#{}", e.code.to_lowercase())},
                "source": "tanda",
                "message": e.msg,
            })
        };
        self.errors().iter().map(one).collect()
    }

    /// The repairs of the messages in a range
    pub fn actions(&self, uri: &str, from: usize, to: usize) -> Value {
        let mut out = vec![];
        for (e, shown) in self.errors().iter().zip(self.diagnostics().as_array().into_iter().flatten()) {
            let Some(fix) = &e.fix else { continue };
            if (e.span.end as usize) < from || to < e.span.start.saturating_sub(1) as usize {
                continue;
            }
            let edit = json!({"range": self.span(fix.span), "newText": fix.text});
            out.push(json!({
                "title": self.title(fix),
                "kind": "quickfix",
                "diagnostics": [shown],
                "isPreferred": true,
                "edit": {"changes": {uri: [edit]}},
            }));
        }
        out.into()
    }

    fn title(&self, fix: &Fix) -> String {
        let cut = |text: &str| {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if line.chars().count() > 60 {
                line.chars().take(57).chain("...".chars()).collect()
            } else {
                line
            }
        };
        let old = cut(self.text.get(range(fix.span)).unwrap_or(""));
        let new = cut(&fix.text);
        match (old.is_empty(), new.is_empty()) {
            (true, _) => format!("Insert {new}"),
            (_, true) => format!("Remove {old}"),
            _ => format!("Replace {old} with {new}"),
        }
    }

    // ---- names ----

    /// The uses that need types, of one piece or of the whole file
    fn typed_uses(&self, piece: Option<Piece>) -> Rc<Vec<Use>> {
        if let Some(uses) = self.typed_uses.borrow().get(&piece) {
            return uses.clone();
        }
        if piece.is_none() {
            // Once for everything is much less than once for each function.
            let _ = self.whole();
        }
        let uses = Rc::new(self.names().with_types(piece, &mut |p| self.types(p)));
        self.typed_uses.borrow_mut().insert(piece, uses.clone());
        uses
    }

    /// What the name at a place stands for. Two for the short form `{name}`: the variable, and then the field.
    pub fn uses_at(&self, at: usize) -> Vec<Use> {
        let near = |u: &&Use| holds(u.span, at);
        let mut out: Vec<Use> = self.names().uses.iter().filter(near).cloned().collect();
        out.extend(self.typed_uses(Some(self.piece_at(at))).iter().filter(near).cloned());
        // Between two words, as in `a+b`, the later one
        let last = out.iter().map(|u| u.span.start).max();
        out.retain(|u| Some(u.span.start) == last);
        out.sort_by_key(|u| u.short == Short::Field);
        out.dedup_by_key(|u| u.def);
        out
    }

    pub fn def(&self, u: &Use) -> &Def {
        &self.names().defs[u.def]
    }

    pub fn uses_of(&self, def: usize) -> Vec<Use> {
        let typed = match self.names().defs[def].kind {
            // A parameter can also stand before an argument, `f(size: 2)`.
            Kind::Local { .. } => Some(self.names().defs[def].piece),
            _ => None,
        };
        // The method of an interface and those of the types that have it are one.
        let all = self.names().family(def);
        let mut out: Vec<Use> = self.names().uses.iter().filter(|u| all.contains(&u.def)).cloned().collect();
        out.extend(self.typed_uses(typed).iter().filter(|u| all.contains(&u.def)).cloned());
        out.sort_by_key(|u| u.span.start);
        out.dedup_by_key(|u| u.span);
        out
    }

    pub fn type_of(&self, def: &Def) -> Option<Type> {
        self.names().type_of(def, &self.types(def.piece))
    }

    pub fn definition(&self, uri: &str, at: usize) -> Value {
        let place = |u: &Use| json!({"uri": uri, "range": self.span(self.def(u).span)});
        self.uses_at(at).iter().map(place).collect()
    }

    pub fn references(&self, uri: &str, at: usize, with_def: bool) -> Value {
        let Some(u) = self.uses_at(at).into_iter().next() else { return json!([]) };
        let own = self.def(&u).span;
        let uses = self.uses_of(u.def);
        uses.iter().filter(|u| with_def || u.span != own).map(|u| json!({"uri": uri, "range": self.span(u.span)})).collect()
    }

    pub fn highlights(&self, at: usize) -> Value {
        let Some(u) = self.uses_at(at).into_iter().next() else { return json!([]) };
        self.uses_of(u.def).iter().map(|u| json!({"range": self.span(u.span)})).collect()
    }

    pub fn prepare_rename(&self, at: usize) -> Option<Value> {
        let u = self.uses_at(at).into_iter().next().filter(|u| self.def(u).name != "self")?;
        Some(json!({"range": self.span(u.span), "placeholder": self.def(&u).name}))
    }

    /// The places and their new text, or why not. The program is read again with the new name: every use has to mean the same as before.
    pub fn rename(&self, at: usize, new: &str) -> Result<Vec<(Span, String)>, String> {
        let u = self.uses_at(at).into_iter().next().ok_or("there is no name of this program here")?;
        let good = new.bytes().all(scan::word_byte) && !new.starts_with(|c: char| c.is_ascii_digit()) && !new.is_empty();
        if !good {
            return Err(format!("\"{new}\" cannot be a name: a name has the letters a to z, digits and _"));
        }
        let old = &self.def(&u).name;
        if old == "self" {
            return Err("self has no other name".into());
        }
        if new == old {
            return Ok(vec![]);
        }
        if !self.read().errors.is_empty() {
            return Err("the program has a mistake that keeps its names from being read: repair it first".into());
        }
        // Its call is not written in the program, so nothing in the text would show the difference.
        let alone =
            matches!(self.def(&u).kind, Kind::Func(i) if self.read().program.funcs[i].params.is_empty()) && self.def(&u).owner.is_none();
        if alone && (old == "main" || new == "main") {
            return Err("a function with the name main can run by itself: the program would do something else".into());
        }
        let uses = self.uses_of(u.def);
        let edit = |u: &Use| {
            let text = match u.short {
                Short::No => new.to_string(),
                Short::Variable => format!("{old}: {new}"),
                Short::Field => format!("{new}: {old}"),
            };
            (u.span, text)
        };
        let edits: Vec<(Span, String)> = uses.iter().map(edit).collect();
        let mut text = self.text.clone();
        for (span, new) in edits.iter().rev() {
            text.replace_range(range(*span), new);
        }
        let after = Doc::new(text, Value::Null);
        let codes = |d: &Doc| d.errors().iter().map(|e| e.code).collect::<Vec<_>>();
        if let Some(e) = after.errors().first().filter(|_| codes(&after) != codes(self)) {
            let (line, _) = e.span.place(&after.text);
            return Err(format!("with the name {new} the program is refused, line {line}: {}", e.msg));
        }
        let count = |d: &Doc| {
            let mut all: Vec<usize> = d.names().defs.iter().map(|_| 0).collect();
            d.names().uses.iter().chain(d.typed_uses(None).iter()).for_each(|u| all[u.def] += 1);
            all
        };
        if count(self) != count(&after) {
            return Err(format!("there is another {new}, and one of them would hide the other"));
        }
        Ok(edits)
    }

    // ---- outline ----

    pub fn symbols(&self) -> Value {
        let p = &self.read().program;
        // From the word that begins the declaration to the bracket that closes it
        let whole = |name: Span, inner: Span| {
            let bits = self.bits();
            let i = bits.partition_point(|b| b.end <= name.start as usize);
            let start = if i > 0 { bits[i - 1].start.min(name.start as usize) } else { name.start as usize };
            let next = i + 1;
            let end = match bits.get(next).filter(|b| b.text(&self.text) == "{") {
                Some(_) => bits[scan::closing(&self.text, bits, next)].end,
                None => name.end.max(inner.end) as usize,
            };
            Span::new(start, end.max(inner.end as usize))
        };
        let symbol = |name: &str, kind: u8, detail: String, all: Span, own: Span, inside: Vec<Value>| {
            let name = if name.trim().is_empty() { "\"\"" } else { name };
            (
                all.start,
                json!({"name": name, "kind": kind, "detail": detail, "range": self.span(all.to(own)), "selectionRange": self.span(own), "children": inside}),
            )
        };
        let mut out = vec![];
        // Methods stand in their type, also those of an `impl`.
        let methods = |of: &Name| -> Vec<Value> {
            let own = p.funcs.iter().filter(|f| f.owner.as_ref().is_some_and(|o| o.name.text == of.text));
            own.map(|f| symbol(&f.name.text, 6, show::func_text(f).split_off(f.name.text.len()), f.span, f.name.span, vec![]).1).collect()
        };
        for a in &p.aliases {
            out.push(symbol(&a.name.text, 26, show::type_text(&a.ty), a.name.span.to(a.ty.span), a.name.span, vec![]));
        }
        for i in &p.interfaces {
            out.push(symbol(&i.name.text, 11, String::new(), whole(i.name.span, i.name.span), i.name.span, methods(&i.name)));
        }
        for s in &p.structs {
            let last = s.fields.last().map_or(s.name.span, |f| f.1.span);
            let fields = s.fields.iter().map(|(n, t)| symbol(&n.text, 8, show::type_text(t), n.span.to(t.span), n.span, vec![]).1);
            out.push(symbol(
                &s.name.text,
                23,
                String::new(),
                whole(s.name.span, last),
                s.name.span,
                fields.chain(methods(&s.name)).collect(),
            ));
        }
        for c in &p.classes {
            let fields = c
                .params
                .iter()
                .chain(&c.fields)
                .map(|f| symbol(&f.name.text, 8, show::type_text(&f.ty), f.name.span.to(f.ty.span), f.name.span, vec![]).1);
            let inside = fields.chain(methods(&c.name)).collect();
            out.push(symbol(&c.name.text, 5, String::new(), c.span.to(c.name.span), c.name.span, inside));
        }
        for e in &p.enums {
            let last = e.variants.last().map_or(e.name.span, |v| v.0.span);
            let cases = e.variants.iter().map(|(n, types)| {
                let detail = types.iter().map(show::type_text).collect::<Vec<_>>().join(", ");
                symbol(&n.text, 22, detail, n.span, n.span, vec![]).1
            });
            out.push(symbol(
                &e.name.text,
                10,
                String::new(),
                whole(e.name.span, last),
                e.name.span,
                cases.chain(methods(&e.name)).collect(),
            ));
        }
        for c in &p.consts {
            out.push(symbol(&c.name.text, 14, String::new(), whole(c.name.span, c.value.span), c.name.span, vec![]));
        }
        for f in p.funcs.iter().filter(|f| f.owner.is_none()) {
            let detail = show::func_text(f).split_off(f.name.text.len());
            out.push(symbol(&f.name.text, 12, detail, f.span, f.name.span, vec![]));
        }
        for f in &p.externs {
            let detail = show::extern_parts(f);
            out.push(symbol(&f.name.text, 12, format!("({}) -> {}", detail.0.join(", "), detail.1), f.span, f.name.span, vec![]));
        }
        for t in &p.tests {
            let word = Span { start: t.span.start, end: (t.span.start + 4).min(t.span.end) };
            out.push(symbol(&t.name, 6, "test".into(), t.span, word, vec![]));
        }
        // The variables of the top level, and not those of blocks inside of it
        for def in self.names().defs.iter().filter(|d| d.piece == Piece::Main && matches!(d.kind, Kind::Local { .. })) {
            let of = |s: &&Stmt| matches!(s, Stmt::Let { pat, .. } if holds(pat.span, def.span.start as usize) && holds(pat.span, def.span.end as usize));
            if let Some(Stmt::Let { span, .. }) = p.main.stmts.iter().find(of) {
                out.push(symbol(&def.name, 13, String::new(), *span, def.span, vec![]));
            }
        }
        out.sort_by_key(|s| s.0);
        out.into_iter().map(|s| s.1).collect()
    }

    /// The places where a program or a test can be started
    pub fn lenses(&self, uri: &str) -> Value {
        let p = &self.read().program;
        let lens = |at: u32, title: &str, command: &str| json!({"range": self.span(Span { start: at, end: at }), "command": {"title": title, "command": command, "arguments": [uri]}});
        let first = p.main.stmts.first().map(|s| match s {
            Stmt::Let { span, .. } => span.start,
            Stmt::Expr(e) => e.span.start,
        });
        let first = first.or(p.main.tail.as_ref().map(|e| e.span.start));
        let main = p.funcs.iter().find(|f| f.name.text == "main" && f.owner.is_none() && f.params.is_empty()).map(|f| f.span.start);
        let called = p.main.stmts.is_empty();
        let mut out = vec![];
        // `fn main()` runs when there are no statements; its call then has the place of its name.
        if let Some(at) = if called && main.is_some() { main } else { first } {
            out.push(lens(at, "Run", "tanda.run"));
            out.push(lens(at, "Show plan", "tanda.plan"));
        }
        for t in &p.tests {
            out.push(lens(t.span.start, if p.tests.len() == 1 { "Run test" } else { "Run all tests" }, "tanda.test"));
        }
        out.into()
    }
}
