//! The text of a view: markup, `{values}` and `@if`, `@for`, `@match` and `@let`.
use super::names::{camel, Inside};
use super::Signatures;
use crate::expr::{with_more, Choice};
use crate::lexer::{lex_piece, Lexed, Until};
use crate::parser::{Parser, MAX_DEPTH, P};
use crate::MAX_ERRORS;
use std::collections::HashSet;
use tanda_core::ast::*;
use tanda_core::{closest, Diag, Span};

/// The text that a view appends to. No program can write this name.
const OUT: &str = "html.out";
/// An element or a block takes as much room as this many levels of an expression.
const LEVEL: usize = 2;
const LOGIC: &[&str] = &["if", "for", "match", "let", "else", "section", "layout", "view", "use", "later", "cache"];
/// Annotations of functions, which stand before `@view`
const ATTRS: &[&str] = &["page", "action", "guard", "status", "component", "controller", "get", "post", "put", "patch", "delete", "api"];

pub(super) struct Stop;
pub(super) type Read<T> = Result<T, Stop>;

/// What ends the text that is being read
#[derive(Clone, Copy)]
pub(super) enum End<'e> {
    /// The next view, or the end of the file
    View,
    /// The `}` of the block whose `{` is here
    Brace(usize),
    /// The closing tag of the element whose name is here
    Tag(&'e str, usize),
}

/// How the text is read, from the elements around it
#[derive(Clone, Copy)]
pub(super) struct Around {
    pub inside: Inside,
    /// In `pre` and `textarea` every space counts.
    pub spaces: bool,
}

/// `@section name { }`
pub(super) struct Section {
    pub name: Name,
    pub value: Expr,
}

/// What a view does so far, and the text that comes next and is always the same
#[derive(Default)]
pub(super) struct Sink {
    stmts: Vec<Stmt>,
    text: String,
    at: usize,
    /// Where `@section` may stand: directly in a component, and in a view with a layout
    pub sections: Option<Vec<Section>>,
}

pub(super) fn made(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

pub(super) fn call(name: &str, args: Vec<Expr>, span: Span) -> Expr {
    let func = Box::new(made(ExprKind::Name(name.into()), span));
    made(ExprKind::Call { func, types: vec![], args }, span)
}

pub(super) fn text(text: impl Into<String>, span: Span) -> Expr {
    made(ExprKind::Str(text.into()), span)
}

impl Sink {
    /// The text between the tags of a component
    pub fn with_sections() -> Self {
        Sink { sections: Some(vec![]), ..Sink::default() }
    }

    pub fn text(&mut self, text: &str, at: usize) {
        if self.text.is_empty() {
            self.at = at;
        }
        self.text.push_str(text);
    }

    /// Appends the text that an expression gives.
    pub fn value(&mut self, value: Expr) {
        self.flush();
        self.append(value);
    }

    fn append(&mut self, value: Expr) {
        let span = value.span;
        let place = Box::new(made(ExprKind::Name(OUT.into()), span));
        let kind = ExprKind::Assign { op: Some(BinOp::Add), place, value: Box::new(value) };
        self.stmts.push(Stmt::Expr(made(kind, span)));
    }

    fn stmt(&mut self, stmt: Stmt) {
        self.flush();
        self.stmts.push(stmt);
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            let span = Span::new(self.at, self.at);
            let text = text(std::mem::take(&mut self.text), span);
            self.append(text);
        }
    }

    /// Only spaces, and nothing that does something?
    pub fn is_blank(&self) -> bool {
        self.stmts.is_empty() && self.text.trim().is_empty()
    }

    fn trim_end(&mut self) {
        self.text.truncate(self.text.trim_end().len());
    }

    /// The block of an `@if` or `@for`, which appends to the text of the view
    fn block(mut self, span: Span) -> Block {
        self.flush();
        Block { stmts: self.stmts, tail: None, span }
    }

    /// `{ let mut out = "..."; ...; html.node(out) }`
    pub fn node(mut self, span: Span) -> Block {
        let begin = Span { start: span.start, end: span.start };
        if self.stmts.is_empty() {
            let value = text(std::mem::take(&mut self.text), begin);
            return Block { stmts: vec![], tail: Some(Box::new(call("html.node", vec![value], begin))), span };
        }
        self.flush();
        let pat = Pat { kind: PatKind::Bind(OUT.into()), span: begin };
        let value = text("", begin);
        let mut stmts = vec![Stmt::Let { pat, mutable: true, ty: None, value, span: begin }];
        stmts.append(&mut self.stmts);
        let out = made(ExprKind::Name(OUT.into()), begin);
        Block { stmts, tail: Some(Box::new(call("html.node", vec![out], begin))), span }
    }
}

pub(super) struct Reader<'a> {
    /// The texts of all files
    pub all: &'a str,
    /// Up to the end of this one
    pub src: &'a str,
    pub from: usize,
    pub at: usize,
    names: &'a HashSet<String>,
    pub known: &'a Signatures,
    pub errors: Vec<Diag>,
    pub program: Program,
    depth: usize,
}

impl<'a> Reader<'a> {
    pub fn new(all: &'a str, src: &'a str, from: usize, names: &'a HashSet<String>, known: &'a Signatures) -> Self {
        Reader { all, src, from, at: from, names, known, errors: vec![], program: Program::default(), depth: 0 }
    }

    // ---- small steps ----

    pub fn byte(&self, ahead: usize) -> u8 {
        self.src.as_bytes().get(self.at + ahead).copied().unwrap_or(0)
    }

    pub fn rest(&self) -> &'a str {
        &self.src[self.at..]
    }

    pub fn space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
    }

    pub fn line(&self, at: usize) -> usize {
        self.src[self.from..at].matches('\n').count() + 1
    }

    /// The name that begins `ahead` bytes further
    pub fn word(&self, ahead: usize) -> &'a str {
        let rest = &self.src.as_bytes()[(self.at + ahead).min(self.src.len())..];
        let len = rest.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
        &self.src[self.at + ahead..self.at + ahead + len]
    }

    pub fn say(&mut self, mut diag: Diag) {
        // One byte was marked, which may be the first one of a letter, or behind the end.
        let mut end = (diag.span.end as usize).min(self.src.len());
        while !self.src.is_char_boundary(end) {
            end += 1;
        }
        diag.span.end = end as u32;
        if !self.errors.iter().any(|e| e.span.start == diag.span.start) {
            self.errors.push(diag);
        }
    }

    pub fn wrong(&mut self, span: Span, msg: impl Into<String>) {
        self.say(Diag::new("P011", span, msg));
    }

    /// Nothing after this place would make sense.
    pub fn stop<T>(&mut self, span: Span, msg: impl Into<String>) -> Read<T> {
        self.wrong(span, msg);
        Err(Stop)
    }

    pub fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        if self.depth + LEVEL >= MAX_DEPTH || self.errors.len() >= MAX_ERRORS {
            let msg = format!("this is nested more than {} deep: make a view of its own for a part of it", MAX_DEPTH / LEVEL);
            self.say(Diag::new("P006", Span::new(self.at, self.at + 1), msg));
            return Err(Stop);
        }
        self.depth += LEVEL;
        let out = read(self);
        self.depth -= LEVEL;
        out
    }

    /// Reads an expression, a pattern or a list that was cut out of the file. None after an error.
    pub fn parse<T>(&mut self, lexed: Lexed<'a>, read: impl FnOnce(&mut Parser<'a>) -> P<T>) -> Option<T> {
        if !lexed.errors.is_empty() {
            self.errors.extend(lexed.errors);
            return None;
        }
        let mut parser = Parser::new(self.src, self.from, lexed, self.names).at_depth(self.depth);
        let out = read(&mut parser);
        self.errors.extend(parser.errors);
        out.ok()
    }

    /// The value of a `{` that was taken. None after an error.
    pub fn hole(&mut self) -> Read<Option<Expr>> {
        let open = self.at - 1;
        let Some(piece) = lex_piece(self.src, self.at, Until::Hole) else {
            return self.stop(
                Span::new(open, open + 1),
                "this `{` begins a value and is not closed, expected `}` or `:` and a plain format. A brace in the text is `{\"{\"}`",
            );
        };
        self.at = piece.end;
        let span = Span::new(open, piece.end);
        if self.src[open + 1..piece.end - 1].trim().is_empty() {
            self.wrong(span, "expected a value between `{` and `}`. A brace in the text is `{\"{\"}`");
            return Ok(None);
        }
        let format = piece.format.map(|f| f.trim_end_matches('?').to_string()).filter(|f| !f.is_empty());
        let Some(value) = self.parse(piece.lexed, |p| {
            let value = p.expr()?;
            p.expect("}")?;
            Ok(value)
        }) else {
            return Ok(None);
        };
        if format.is_some() && matches!(value.kind, ExprKind::Str(_)) {
            self.wrong(span, "a `{` begins a value here, also in an attribute: write data as `{value.to_json()}`");
            return Ok(None);
        }
        Ok(Some(match format {
            Some(_) => made(ExprKind::Interp(vec![Part::Value(value, format)]), span),
            None => Expr { span: if value.span.start == value.span.end { span } else { value.span }, ..value },
        }))
    }

    // ---- the file ----

    pub fn file(&mut self) {
        if self.rest().starts_with('\u{feff}') {
            self.at += 3;
        }
        while self.errors.len() < MAX_ERRORS {
            match self.view() {
                Ok(true) => {}
                Ok(false) => break,
                Err(Stop) => return,
            }
        }
    }

    /// Spaces and `@* comments *@`
    fn quiet(&mut self) -> Read<()> {
        loop {
            self.space();
            if !self.rest().starts_with("@*") {
                return Ok(());
            }
            self.comment()?;
        }
    }

    fn comment(&mut self) -> Read<()> {
        match self.rest().find("*@") {
            Some(end) => self.at += end + 2,
            None => return self.stop(Span::new(self.at, self.at + 2), "this comment is not closed, expected `*@`"),
        }
        Ok(())
    }

    fn view(&mut self) -> Read<bool> {
        let mut attrs = vec![];
        let start = loop {
            self.quiet()?;
            let start = self.at;
            if self.at >= self.src.len() {
                if let Some(Attr { span, .. }) = attrs.first() {
                    return self.stop(*span, "this annotation stands before nothing, expected `@view`");
                }
                return Ok(false);
            }
            match if self.byte(0) == b'@' { self.word(1) } else { "" } {
                "view" => break start,
                "use" => {
                    self.at += 4;
                    self.space();
                    let text = self.rest();
                    let end = text.strip_prefix('"').and_then(|t| t.find(['"', '\n'])).filter(|end| text.as_bytes()[end + 1] == b'"');
                    let Some(end) = end else {
                        return self.stop(Span::new(start, self.at), "expected a path in quotes: @use \"layout.tanda.html\"");
                    };
                    self.at += end + 2;
                    if self.byte(0) == b';' {
                        self.at += 1;
                    }
                }
                word if ATTRS.contains(&word) => {
                    // To the end of the line: `@page("/", "Title")`
                    let end = self.rest().find('\n').map_or(self.src.len(), |n| self.at + n);
                    let lexed = crate::lexer::lex(&self.src[..end], start);
                    self.at = end;
                    let attr = self.parse(lexed, |p| p.attr());
                    attrs.extend(attr);
                }
                _ => {
                    let msg = "a file of views begins with `@view name(model: Type)`, and what it uses with `@use \"file\"`";
                    return self.stop(Span::new(start, start + self.rest().chars().next().map_or(1, char::len_utf8)), msg);
                }
            }
        };
        self.at += 5;
        self.space();
        let (at, name) = (self.at, self.word(0));
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
            return self.stop(Span::new(at, at + 1), "expected the name of the view: @view invoice_page(invoice: Invoice)");
        }
        self.at += name.len();
        let name = Name { text: name.into(), span: Span::new(at, self.at) };
        let (mut params, mut defaults) = (vec![], vec![]);
        if self.byte(0) == b'(' {
            let Some(piece) = lex_piece(self.src, self.at, Until::Brackets) else {
                return self.stop(Span::new(self.at, self.at + 1), "this `(` is not closed, expected `)`");
            };
            self.at = piece.end;
            if let Some(found) = self.parse(piece.lexed, |p| p.params()) {
                (params, defaults) = found;
            }
        }
        let head = Span::new(start, self.at);
        self.quiet()?;
        let layout = if self.byte(0) == b'@' && self.word(1) == "layout" { Some(self.layout()?) } else { None };
        let mut sink = if layout.is_some() { Sink::with_sections() } else { Sink::default() };
        self.space();
        self.content(End::View, Around { inside: Inside::Markup, spaces: false }, &mut sink)?;
        sink.trim_end();
        let sections = sink.sections.take().unwrap_or_default();
        let mut body = sink.node(head);
        if let Some((tag, args)) = layout {
            let children = made(ExprKind::Block(body), head);
            let value = self.component(&tag, args, Some(children), sections);
            body = Block { stmts: vec![], tail: value.map(Box::new), span: head };
        }
        let result = Some(TypeExpr { kind: TypeKind::Name("HtmlNode".into(), vec![]), span: name.span });
        let (requires, ensures) = (vec![], vec![]);
        self.program.funcs.push(FnDecl {
            attrs,
            owner: None,
            name,
            generics: vec![],
            params,
            defaults,
            result,
            requires,
            ensures,
            body,
            span: head,
        });
        Ok(true)
    }

    /// `@layout page(title: "Invoices")`
    fn layout(&mut self) -> Read<(Name, Vec<(Name, Expr)>)> {
        self.at += 7;
        self.space();
        let (at, name) = (self.at, self.word(0));
        if name.is_empty() {
            return self.stop(Span::new(at, at + 1), "expected the view that goes around this one: @layout page(title: \"Invoices\")");
        }
        self.at += name.len();
        let tag = Name { text: name.into(), span: Span::new(at, self.at) };
        let mut args = vec![];
        if self.byte(0) == b'(' {
            let Some(piece) = lex_piece(self.src, self.at, Until::Brackets) else {
                return self.stop(Span::new(self.at, self.at + 1), "this `(` is not closed, expected `)`");
            };
            self.at = piece.end;
            let found = self.parse(piece.lexed, |p| {
                p.list(")", |p| {
                    let name = p.name("the name of a parameter of the layout")?;
                    p.expect(":")?;
                    Ok((name, p.expr()?))
                })
            });
            args = found.map(|(args, _)| args).unwrap_or_default();
        }
        Ok((tag, args))
    }

    // ---- text ----

    pub fn content(&mut self, end: End, around: Around, sink: &mut Sink) -> Read<()> {
        self.deeper(|r| r.nodes(end, around, sink))
    }

    fn nodes(&mut self, end: End, around: Around, sink: &mut Sink) -> Read<()> {
        loop {
            let rest = self.rest();
            let len = rest.find(['<', '{', '}', '@']).unwrap_or(rest.len());
            self.plain(&rest[..len], around, sink);
            self.at += len;
            let at = self.at;
            let sign = Span::new(at, at + 1);
            match self.byte(0) {
                0 if at >= self.src.len() => {
                    return match end {
                        End::View => Ok(()),
                        End::Brace(open) => self.stop(Span::new(open, open + 1), "this `{` is not closed, expected `}`"),
                        End::Tag(tag, open) => {
                            self.stop(Span::new(open, open + 1 + tag.len()), format!("<{tag}> is not closed, expected </{tag}>"))
                        }
                    }
                }
                b'{' => {
                    self.at += 1;
                    if let Some(value) = self.hole()? {
                        let span = value.span;
                        let name = if around.inside == Inside::Text { "html.part" } else { "html.value" };
                        sink.value(call(name, vec![value], span));
                    }
                }
                b'}' => {
                    match end {
                        End::Brace(_) => {
                            self.at += 1;
                            return Ok(());
                        }
                        End::Tag(tag, open) => {
                            let line = self.line(open);
                            return self.stop(sign, format!("expected </{tag}> before this `}}`: the <{tag}> is from line {line}. A brace in the text is `{{\"}}\"}}`"));
                        }
                        End::View => {
                            self.say(
                                Diag::new("P011", sign, "this `}` closes nothing. A brace in the text is `{\"}\"}`").fix(sign, "{\"}\"}"),
                            );
                            self.at += 1;
                        }
                    }
                }
                b'@' => {
                    if self.logic(end, around, sink)? {
                        return Ok(());
                    }
                }
                _ => {
                    if self.tag(end, around, sink)? {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// A line break with the spaces around it is one line break. In HTML they mean the same, except where `around.spaces`.
    fn plain(&mut self, text: &str, around: Around, sink: &mut Sink) {
        if around.spaces || !text.contains('\n') {
            return sink.text(text, self.at);
        }
        let mut rest = text;
        while let Some(start) = rest.find(|c: char| c.is_ascii_whitespace()) {
            let len = rest[start..].find(|c: char| !c.is_ascii_whitespace()).unwrap_or(rest.len() - start);
            let blank = &rest[start..start + len];
            sink.text(&rest[..start], self.at);
            sink.text(if blank.contains('\n') { "\n" } else { blank }, self.at);
            rest = &rest[start + len..];
        }
        sink.text(rest, self.at);
    }

    // ---- logic ----

    /// From an `@` on. True at the end of the view.
    fn logic(&mut self, end: End, around: Around, sink: &mut Sink) -> Read<bool> {
        let (at, word) = (self.at, self.word(1));
        let after_word = at > self.from && self.src[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'));
        let span = Span::new(at, at + 1 + word.len());
        match word {
            _ if self.byte(1) == b'*' => self.comment()?,
            _ if self.byte(1) == b'@' => {
                sink.text("@", at);
                self.at += 2;
            }
            // `ana@example.com`
            _ if after_word || word.is_empty() || word.as_bytes()[0].is_ascii_digit() => {
                sink.text("@", at);
                self.at += 1;
            }
            "if" => {
                let value = self.if_(around)?;
                if let Some(value) = value {
                    sink.stmt(Stmt::Expr(value));
                }
            }
            "for" => {
                let (head, open) = self.head("@for x in xs", |p| p.for_head())?;
                let body = self.block(open, around)?;
                if let Some((pat, iter)) = head {
                    sink.stmt(Stmt::Expr(made(ExprKind::For { pat, iter: Box::new(iter), body }, span)));
                }
            }
            "match" => self.match_(span, around, sink)?,
            "let" => {
                let Some(piece) = lex_piece(self.src, at + 1, Until::Sign(";")) else {
                    return self.stop(span, "expected `;` at the end: @let total = invoice.total();");
                };
                self.at = piece.end;
                let found = self.parse(piece.lexed, |p| {
                    let stmt = p.let_()?;
                    p.expect(";")?;
                    Ok(stmt)
                });
                if let Some(stmt) = found {
                    sink.stmt(stmt);
                }
                self.end_of_line();
            }
            "later" => {
                let made = self.later(span, around)?;
                sink.value(call("html.value", vec![made], span));
            }
            "cache" => {
                let (head, open) = self.head("@cache \"key\", 60", |p| {
                    let key = p.head()?;
                    p.expect(",")?;
                    Ok((key, p.head()?))
                })?;
                let make = self.maker(open, around, span)?;
                if let Some((key, seconds)) = head {
                    let part = call("html_cached", vec![key, seconds, make], span);
                    sink.value(call("html.value", vec![part], span));
                }
            }
            "section" => self.section(span, around, sink)?,
            "else" => return self.stop(span, "this `@else` has no `@if` right before it"),
            "view" | "use" => match end {
                End::View => return Ok(true),
                _ => return self.stop(span, format!("`@{word}` stands outside of all tags and blocks")),
            },
            "layout" => return self.stop(span, "`@layout` stands right after `@view`"),
            _ if ATTRS.contains(&word) && matches!(end, End::View) && self.byte(1 + word.len()) == b'(' => return Ok(true),
            _ => {
                let near = closest(word, LOGIC.iter().copied());
                let msg = format!("there is no `@{word}`");
                let diag = match near {
                    Some(near) => Diag::new("P011", span, format!("{msg}, did you mean `@{near}`?")).fix(span, format!("@{near}")),
                    None => {
                        Diag::new("P011", span, format!("{msg}. An `@` in the text before a word is `@@`")).fix(Span::new(at, at + 1), "@@")
                    }
                };
                self.say(diag);
                self.at += 1 + word.len();
            }
        }
        Ok(false)
    }

    /// The rest of a line on which nothing stands any more
    fn end_of_line(&mut self) {
        let rest = self.rest();
        let blank = rest.len() - rest.trim_start_matches([' ', '\t', '\r']).len();
        if rest[blank..].starts_with('\n') {
            self.at += blank;
            self.space();
        }
    }

    /// What stands between `@if` and the `{` of its block. Gives the place of that `{` too.
    fn head<T>(&mut self, form: &str, read: impl FnOnce(&mut Parser<'a>) -> P<T>) -> Read<(Option<T>, usize)> {
        let at = self.at;
        let word = self.word(1).len();
        let Some(piece) = lex_piece(self.src, at + 1 + word, Until::Sign("{")) else {
            return self.stop(Span::new(at, at + 1 + word), format!("expected a block after this: {form} {{ ... }}"));
        };
        self.at = piece.end;
        let found = self.parse(piece.lexed, |p| {
            let found = read(p)?;
            p.expect("{")?;
            Ok(found)
        });
        Ok((found, self.at - 1))
    }

    /// The text of a block whose `{` was taken. Spaces before its `}` are left out.
    fn sunk(&mut self, open: usize, around: Around) -> Read<Sink> {
        let mut sink = Sink::default();
        self.content(End::Brace(open), around, &mut sink)?;
        if !around.spaces {
            sink.trim_end();
        }
        Ok(sink)
    }

    fn block(&mut self, open: usize, around: Around) -> Read<Block> {
        let sink = self.sunk(open, around)?;
        Ok(sink.block(Span::new(open, self.at)))
    }

    /// The text of a block as a function that gives a node: `|| { ... }`
    fn maker(&mut self, open: usize, around: Around, span: Span) -> Read<Expr> {
        let sink = self.sunk(open, around)?;
        let body = made(ExprKind::Block(sink.node(Span::new(open, self.at))), span);
        Ok(made(ExprKind::Lambda { params: vec![], body: Box::new(body) }, span))
    }

    /// `@later { ... } @else { ... }`
    fn later(&mut self, span: Span, around: Around) -> Read<Expr> {
        let (_, open) = self.head("@later", |_| Ok(()))?;
        let make = self.maker(open, around, span)?;
        let after = self.at;
        self.space();
        let meanwhile = if self.byte(0) == b'@' && self.word(1) == "else" {
            self.at += 5;
            self.space();
            if self.byte(0) != b'{' {
                return self.stop(span, "expected a block after `@else`: what stands there until the part comes");
            }
            self.at += 1;
            let open = self.at - 1;
            self.sunk(open, around)?.node(Span::new(open, self.at))
        } else {
            self.at = after;
            Sink::default().node(span)
        };
        let meanwhile = made(ExprKind::Block(meanwhile), span);
        Ok(call("later", vec![make, meanwhile], span))
    }

    fn if_(&mut self, around: Around) -> Read<Option<Expr>> {
        let span = Span::new(self.at, self.at + 1 + self.word(1).len());
        let (head, open) = self.head("@if condition", |p| p.choice("@if let"))?;
        let then = self.block(open, around)?;
        let after = self.at;
        self.space();
        let mut other = None;
        if self.byte(0) == b'@' && self.word(1) == "else" {
            let at = self.at;
            self.at += 5;
            self.space();
            if self.word(0) == "if" {
                // `head` begins at the sign before the word.
                self.at -= 1;
                other = self.deeper(|r| r.if_(around))?.map(Box::new);
            } else if self.byte(0) == b'{' {
                self.at += 1;
                let block = self.block(self.at - 1, around)?;
                let span = block.span;
                other = Some(Box::new(made(ExprKind::Block(block), span)));
            } else {
                return self.stop(Span::new(at, at + 5), "expected a block after this: @else { ... }");
            }
        } else if self.word(0) == "else" && matches!(self.rest()[4..].trim_start().as_bytes(), [b'{', ..] | [b'i', b'f', b' ' | b'(', ..]) {
            let here = Span::new(self.at, self.at + 4);
            self.say(
                Diag::new("P011", here, "after the `}` of an `@if` this is `@else`. To write the word, use `{\"else\"}`")
                    .fix(here, "@else"),
            );
            return Err(Stop);
        } else {
            self.at = after;
        }
        Ok(head.map(|Choice { pat, value, more }| {
            let kind = match pat {
                Some(pat) if more.is_some() => {
                    let other = other.map_or_else(|| made(ExprKind::Unit, span), |e| *e);
                    with_more(pat, value, more, then, other)
                }
                Some(pat) => ExprKind::IfLet { pat, value, then, other },
                None => ExprKind::If { cond: value, then, other },
            };
            made(kind, span)
        }))
    }

    fn match_(&mut self, span: Span, around: Around, sink: &mut Sink) -> Read<()> {
        let (value, open) = self.head("@match value", |p| p.head())?;
        let mut arms = vec![];
        loop {
            self.quiet()?;
            if self.byte(0) == b',' {
                self.at += 1;
                continue;
            }
            if self.byte(0) == b'}' {
                self.at += 1;
                break;
            }
            let at = self.at;
            let Some(piece) = lex_piece(self.src, at, Until::Sign("=>")).filter(|_| at < self.src.len()) else {
                return self
                    .stop(Span::new(open, open + 1), "expected cases and a `}`: @match x { Some(name) => { ... } None => { ... } }");
            };
            self.at = piece.end;
            let head = self.parse(piece.lexed, |p| {
                let pat = p.pattern()?;
                let guard = if p.eat("if") { Some(p.guard()?) } else { None };
                p.expect("=>")?;
                Ok((pat, guard))
            });
            self.space();
            if self.byte(0) != b'{' {
                return self.stop(Span::new(self.at, self.at + 1), "expected `{` and what this case shows");
            }
            self.at += 1;
            let block = self.block(self.at - 1, around)?;
            let span = block.span;
            if let Some((pat, guard)) = head {
                arms.push(Arm { pat, guard, body: made(ExprKind::Block(block), span) });
            }
        }
        if let Some(value) = value {
            sink.stmt(Stmt::Expr(made(ExprKind::Match { value: Box::new(value), arms }, span)));
        }
        Ok(())
    }

    fn section(&mut self, span: Span, around: Around, sink: &mut Sink) -> Read<()> {
        self.at += 8;
        self.space();
        let (at, name) = (self.at, self.word(0));
        let name = Name { text: name.into(), span: Span::new(at, at + name.len()) };
        self.at += name.text.len();
        self.space();
        if name.text.is_empty() || self.byte(0) != b'{' {
            return self.stop(span, "expected a name and a block: @section scripts { ... }");
        }
        self.at += 1;
        let open = self.at - 1;
        let inner = self.sunk(open, around)?;
        let span = Span::new(open, self.at);
        let value = made(ExprKind::Block(inner.node(span)), span);
        let Some(sections) = &mut sink.sections else {
            return self.stop(name.span, "`@section` stands directly inside of a component, or in a view with `@layout`");
        };
        if name.text == "children" || sections.iter().any(|s| s.name.text == name.text) {
            let msg =
                if name.text == "children" { "children is all that stands outside of sections" } else { "this section is there twice" };
            self.wrong(name.span, msg);
            return Ok(());
        }
        sections.push(Section { name, value });
        self.end_of_line();
        Ok(())
    }

    /// The call of the function behind a tag or a layout, with its arguments in the order of the parameters.
    pub fn component(&mut self, tag: &Name, mut args: Vec<(Name, Expr)>, children: Option<Expr>, sections: Vec<Section>) -> Option<Expr> {
        let shown =
            |name: &str| if tag.text.starts_with(|c: char| c.is_ascii_uppercase()) { format!("<{}>", camel(name)) } else { name.into() };
        let snake = super::names::snake(&tag.text);
        let Some((name, params)) = self.known.get_key_value(&tag.text).or_else(|| self.known.get_key_value(&snake)) else {
            let near = closest(&snake, self.known.keys().map(String::as_str)).map(str::to_string);
            let mut diag = Diag::new("P011", tag.span, format!("there is no view and no function {snake} for {}", shown(&snake)));
            if let Some(near) = near {
                diag.msg.push_str(&format!(", did you mean {}?", shown(&near)));
                // The closing tag would have to change too.
                if tag.text == snake {
                    diag = diag.fix(tag.span, near);
                }
            }
            self.say(diag);
            return None;
        };
        // What is written as text or markup is never an Option, so it can only be the value of one.
        let some = |param: &super::Param, value: Expr, plain: bool| match param.option && plain {
            true => {
                let span = value.span;
                call("Some", vec![value], span)
            }
            false => value,
        };
        let mut given: Vec<Option<Expr>> = vec![None; params.len()];
        let mut fine = true;
        args.extend(sections.into_iter().map(|s| (s.name, s.value)));
        if let Some(children) = children {
            match params.iter().position(|p| p.name == "children") {
                Some(at) => given[at] = Some(some(&params[at], children, true)),
                None => {
                    self.wrong(tag.span, format!("{} takes nothing between its tags: give it a parameter children: HtmlNode", shown(name)));
                    fine = false;
                }
            }
        }
        let all = params.iter().map(|p| p.name.as_str());
        for (name_, value) in args {
            let Some(at) = params.iter().position(|p| p.name == name_.text) else {
                let near = closest(&name_.text, all.clone()).map(str::to_string);
                let has = all.clone().collect::<Vec<_>>().join(", ");
                let mut diag = Diag::new("P011", name_.span, format!("{} has no parameter {}", shown(name), name_.text));
                match near {
                    Some(near) => {
                        diag.msg.push_str(&format!(", did you mean {near}?"));
                        diag = diag.fix(name_.span, near);
                    }
                    None if has.is_empty() => diag.msg.push_str(": it has none"),
                    None => diag.msg.push_str(&format!(": it has {has}")),
                }
                self.say(diag);
                fine = false;
                continue;
            };
            if given[at].is_some() {
                self.wrong(name_.span, format!("{} is given twice", name_.text));
                fine = false;
            }
            let plain = matches!(value.kind, ExprKind::Str(_) | ExprKind::Interp(_) | ExprKind::Block(_));
            given[at] = Some(some(&params[at], value, plain));
        }
        let lost: Vec<&str> =
            params.iter().zip(&given).filter(|(p, v)| v.is_none() && p.default.is_none()).map(|(p, _)| p.name.as_str()).collect();
        if !lost.is_empty() && fine {
            self.wrong(tag.span, format!("{} needs {}", shown(name), lost.join(" and ")));
            fine = false;
        }
        if !fine {
            return None;
        }
        // What is left out at the end, the checker fills in.
        let last = given.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
        let mut values = vec![];
        for (param, value) in params.iter().zip(given).take(last) {
            values.push(match (value, param.default) {
                (Some(value), _) => value,
                (None, Some((start, end))) => {
                    // It was read in its own file too, so whatever is wrong there is said there.
                    let all: &'a str = &self.all[..end];
                    Parser::new(all, 0, crate::lexer::lex(all, start), self.names).expr().ok()?
                }
                (None, None) => return None,
            });
        }
        Some(call(name, values, tag.span))
    }
}
