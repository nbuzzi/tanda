//! The parser itself: walking over the tokens, errors and how to go on after them, declarations, statements and blocks.
use crate::lexer::{Lexed, Tok, Token};
use crate::MAX_ERRORS;
use std::collections::HashSet;
use tanda_core::ast::*;
use tanda_core::{closest, CType, Diag, Span};

/// How deep a program may be nested, where a block and an expression count as one each. It also bounds the height of the tree, so that everything that walks over it later is safe.
pub(crate) const MAX_DEPTH: usize = 200;
/// In `Parser::close`: this token opens nothing, or what it opens is never closed.
const NONE: usize = usize::MAX;

/// The error was written down, and what is being read is given up.
pub(crate) struct Stop;
pub(crate) type P<T> = Result<T, Stop>;
/// Parameters with their types, and the values of the last ones
pub(crate) type Params = (Vec<(Name, TypeExpr)>, Vec<Expr>);

/// What is different at this place. Inside of brackets nothing is.
#[derive(Clone, Copy, Default)]
pub(crate) struct Place {
    /// In the head of `if`, `while`, `for` and `match`, where `Name {` begins the block
    pub head: bool,
    /// In `xs[...]`, where a range may be open at its end
    pub index: bool,
    /// After the `=>` of an arm, where a comma ends the expression
    pub arm: bool,
    /// In the condition of an arm, where `x =>` ends it and begins no function
    pub guard: bool,
}

pub(crate) struct Parser<'a> {
    /// The file that is read begins at `from` and ends where this ends. Other files may stand before it.
    pub src: &'a str,
    from: usize,
    pub tokens: Vec<Token<'a>>,
    pub texts: Vec<String>,
    /// For each opening bracket, the token that closes it
    pub close: Vec<usize>,
    pub at: usize,
    pub place: Place,
    pub errors: Vec<Diag>,
    depth: usize,
    /// How high the tree is that was read since `nest` began
    tall: usize,
    /// The end of the file was already reported.
    ended: bool,
    /// There were too many errors, or one after which nothing makes sense.
    pub stopped: bool,
    program: Program,
    /// Names of all functions and enums of the program, in all of its files. A habit such as `x.into()` gives way to them.
    pub declared: HashSet<&'a str>,
    misplaced: Option<Diag>,
    /// The names of types that mean something else: `{Id: Str}` is a map after `type Id = Int;`.
    aliases: HashSet<&'a str>,
    /// Classes: `new Product()` is a call of one.
    classes: HashSet<&'a str>,
    /// The type parameters of the declaration that is read: `{K: Int}` is a map when K is one of them.
    pub type_names: Vec<String>,
    /// What `Self` means where a method of a struct or enum is read
    pub this: Option<TypeExpr>,
}

impl<'a> Parser<'a> {
    /// `others`: names that other files of the program declare
    pub fn new(src: &'a str, from: usize, lexed: Lexed<'a>, others: &'a HashSet<String>) -> Self {
        Parser {
            src,
            from,
            declared: declared(&lexed.tokens).chain(others.iter().map(String::as_str)).collect(),
            aliases: aliases(&lexed.tokens).chain(others.iter().filter_map(|n| n.strip_prefix(ALIAS))).collect(),
            classes: classes(&lexed.tokens).chain(others.iter().filter_map(|n| n.strip_prefix(CLASS))).collect(),
            close: brackets(&lexed.tokens),
            tokens: lexed.tokens,
            texts: lexed.texts,
            at: 0,
            place: Place::default(),
            errors: vec![],
            depth: 0,
            tall: 0,
            ended: false,
            stopped: false,
            program: Program::default(),
            misplaced: None,
            type_names: vec![],
            this: None,
        }
    }

    /// Reads a piece of a file of views, which lies this deep inside of others.
    pub fn at_depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    pub fn program(mut self) -> Result<Program, Vec<Diag>> {
        let whole = Span::new(self.from, self.src.len());
        if let Ok(main) = self.body(None, None) {
            self.program.main = main;
        }
        if self.errors.is_empty() {
            self.errors.extend(self.misplaced.take());
        }
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        let main = &mut self.program.main;
        main.span = whole;
        if main.stmts.is_empty() && main.tail.is_none() {
            if let Some(f) = self.program.funcs.iter().find(|f| f.name.text == "main" && f.params.is_empty()) {
                let func = Box::new(Expr { kind: ExprKind::Name("main".into()), span: f.name.span });
                let kind = ExprKind::Call { func, types: vec![], args: vec![] };
                main.tail = Some(Box::new(Expr { kind, span: f.name.span }));
            }
        }
        Ok(self.program)
    }

    // Tokens

    pub fn token(&self) -> Token<'a> {
        self.ahead(0)
    }

    pub fn tok(&self) -> Tok<'a> {
        self.token().tok
    }

    pub fn span(&self) -> Span {
        self.token().span
    }

    /// Is this the name of a type that can stand for the keys of a map?
    pub fn stands_for_a_type(&self, name: &str) -> bool {
        self.type_names.iter().any(|n| n == name) || self.aliases.contains(name)
    }

    pub fn is_class(&self, name: &str) -> bool {
        self.classes.contains(name)
    }

    /// The token this many places further, or the end.
    pub fn ahead(&self, n: usize) -> Token<'a> {
        self.tokens[(self.at + n).min(self.tokens.len() - 1)]
    }

    pub fn peek(&self, n: usize) -> Tok<'a> {
        self.ahead(n).tok
    }

    pub fn before(&self) -> Option<Token<'a>> {
        self.at.checked_sub(1).map(|i| self.tokens[i])
    }

    /// Where the last token that was taken ends.
    pub fn end(&self) -> u32 {
        self.before().map_or(0, |t| t.span.end)
    }

    /// From this token to the last one that was taken.
    pub fn since(&self, start: Span) -> Span {
        Span { start: start.start, end: self.end().max(start.start) }
    }

    pub fn bump(&mut self) -> Token<'a> {
        let token = self.token();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }

    pub fn is(&self, word: &str) -> bool {
        self.is_ahead(0, word)
    }

    pub fn is_ahead(&self, n: usize, word: &str) -> bool {
        matches!(self.peek(n), Tok::Word(w) if w == word)
    }

    pub fn is_name(&self, name: &str) -> bool {
        matches!(self.tok(), Tok::Name(n) if n == name)
    }

    pub fn eat(&mut self, word: &str) -> bool {
        let found = self.is(word);
        if found {
            self.bump();
        }
        found
    }

    pub fn expect(&mut self, word: &str) -> P<()> {
        if self.eat(word) {
            return Ok(());
        }
        Err(self.unexpected(&format!("`{word}`")))
    }

    pub fn name(&mut self, what: &str) -> P<Name> {
        if let Tok::Name(text) = self.tok() {
            return Ok(Name { text: text.into(), span: self.bump().span });
        }
        Err(self.unexpected(what))
    }

    /// The name of a field, which may also be a word of the language: `j.match`, `{in: 1}`
    pub fn field_name(&mut self) -> P<Name> {
        match self.tok() {
            Tok::Word(w) if w.starts_with(|c: char| c.is_ascii_alphabetic()) => Ok(Name { text: w.into(), span: self.bump().span }),
            _ => self.name("the name of a field"),
        }
    }

    pub fn text(&mut self, at: u32) -> String {
        std::mem::take(&mut self.texts[at as usize])
    }

    // Errors

    pub fn error(&mut self, diag: Diag) -> Stop {
        let at_end = self.tok() == Tok::End;
        let known = self.stopped || (at_end && self.ended) || self.errors.iter().any(|e| e.span.start == diag.span.start);
        if !known {
            self.errors.push(diag);
        }
        self.ended |= at_end;
        if self.errors.len() >= MAX_ERRORS {
            self.stop();
        }
        Stop
    }

    /// Nothing after this place is looked at.
    fn stop(&mut self) {
        self.stopped = true;
        self.at = self.tokens.len() - 1;
    }

    /// `expected ..., found ...` at this token, or what explains it better.
    pub fn unexpected(&mut self, expected: &str) -> Stop {
        if expected == "a pattern" && matches!((self.tok(), self.peek(1)), (Tok::Word("else"), Tok::Word("=>"))) {
            let msg = "the arm for all the rest is written `_ => ...`";
            let at = self.span();
            return self.error(Diag::new("P001", at, msg).fix(at, "_"));
        }
        // `let match = 1;`: it looks like a name, so what is wrong with it has to be said. A word that begins the next line is what comes
        // after a name that is not written yet.
        let here = !self.ahead(0).nl || matches!(self.peek(1), Tok::Word("=" | "=>"));
        let naming = here && (expected == "a pattern" || expected.starts_with("the name of") && !expected.ends_with("in quotes"));
        if let Tok::Word(word) = self.tok() {
            if naming && word.starts_with(|c: char| c.is_ascii_lowercase()) {
                let msg = format!("`{word}` is a word of the language: take another name");
                return self.error(Diag::new("P001", self.span(), msg));
            }
        }
        let diag = self.hint(expected).unwrap_or_else(|| {
            let diag = Diag::new("P001", self.span(), format!("expected {expected}, found {}", self.found()));
            match expected {
                "`;`" if !matches!(self.tok(), Tok::Word(w) if !self.starts_expr() && !starts_stmt(w)) => diag.fix(self.gap(), ";"),
                _ => diag,
            }
        });
        self.error(diag)
    }

    /// The empty place right after the last token.
    pub fn gap(&self) -> Span {
        Span { start: self.end(), end: self.end() }
    }

    pub fn found(&self) -> String {
        match self.tok() {
            Tok::End => "the end of the program".into(),
            Tok::Str(_) | Tok::Open | Tok::Text(_) => "a text".into(),
            Tok::HoleEnd(Some(_)) => "`:`".into(),
            Tok::Close => "the end of the text".into(),
            _ => {
                let span = self.span();
                format!("`{}`", &self.src[span.start as usize..span.end as usize])
            }
        }
    }

    pub fn line(&self, at: u32) -> usize {
        self.src.as_bytes()[self.from..at as usize].iter().filter(|b| **b == b'\n').count() + 1
    }

    /// Takes the bracket that closes the one at `open`.
    pub fn close(&mut self, open: usize, word: &'static str, or: &str) -> P<()> {
        if self.eat(word) {
            return Ok(());
        }
        // After `opened` there may be no bracket at all.
        let lost = self.close.get(open).is_some_and(|i| *i == NONE);
        let from = self.tokens.get(open).map_or(String::new(), |t| {
            format!(". The `{}` is from line {}", &self.src[t.span.start as usize..t.span.end as usize], self.line(t.span.start))
        });
        let expected = if or.is_empty() { format!("`{word}`") } else { format!("{or} or `{word}`") };
        let diag = match self.hint(&expected) {
            Some(diag) if !lost => diag,
            _ => {
                let found = self.found();
                let msg = format!("expected {expected}, found {found}{from}");
                let diag = Diag::new(if lost { "P002" } else { "P001" }, self.span(), msg);
                match () {
                    _ if lost => diag.fix(self.gap(), word),
                    _ if or == "`,`" && self.starts_expr() => diag.fix(self.gap(), ","),
                    _ => diag,
                }
            }
        };
        Err(self.error(diag))
    }

    // Depth

    /// Everything that can contain itself is read inside of this.
    pub fn nest<T>(&mut self, read: impl FnOnce(&mut Self) -> P<T>) -> P<T> {
        self.fits(1)?;
        self.depth += 1;
        let before = std::mem::take(&mut self.tall);
        let out = read(self);
        self.depth -= 1;
        self.tall = before.max(self.tall + 1);
        out
    }

    /// Something was put around the tree that was read: `a + b`, `a.b`
    pub fn wrapped(&mut self) -> P<()> {
        self.tall += 1;
        self.fits(0)
    }

    fn fits(&mut self, more: usize) -> P<()> {
        if self.depth + self.tall.max(more) <= MAX_DEPTH {
            return Ok(());
        }
        let msg = format!("this is nested more than {MAX_DEPTH} deep, use a `let` or a function for a part of it");
        let stop = self.error(Diag::new("P006", self.span(), msg));
        self.stop();
        Err(stop)
    }

    /// Reads what stands inside of brackets, where the place around does not matter.
    pub fn at_place<T>(&mut self, place: Place, read: impl FnOnce(&mut Self) -> P<T>) -> P<T> {
        let before = std::mem::replace(&mut self.place, place);
        let out = read(self);
        self.place = before;
        out
    }

    /// Items with commas between them, from the opening bracket to the closing one. Says if the last one had a comma.
    pub fn list<T>(&mut self, word: &'static str, mut item: impl FnMut(&mut Self) -> P<T>) -> P<(Vec<T>, bool)> {
        let open = self.at;
        self.bump();
        self.at_place(Place::default(), |p| {
            let (mut items, mut comma) = (vec![], false);
            while !p.is(word) {
                items.push(item(p)?);
                comma = p.commas();
                if !comma {
                    break;
                }
            }
            p.close(open, word, "`,`")?;
            Ok((items, comma))
        })
    }

    pub fn commas(&mut self) -> bool {
        let found = self.eat(",");
        while self.eat(",") {}
        found
    }

    // Blocks and statements

    /// `{ ... }` where nothing else can stand
    pub fn block(&mut self) -> P<Block> {
        let open = self.opened()?;
        self.body(Some(open), None)
    }

    /// Takes a `{`. When it was forgotten, that is reported and reading goes on as if it were there.
    pub fn opened(&mut self) -> P<usize> {
        let open = self.at;
        if self.eat("{") {
            return Ok(open);
        }
        let begins = self.starts_expr() || matches!(self.tok(), Tok::Word(w) if starts_stmt(w));
        if !begins || self.hint("`{`").is_some() {
            return Err(self.unexpected("`{`"));
        }
        let msg = format!("expected `{{`, found {}", self.found());
        let diag = Diag::new("P001", self.span(), msg).fix(self.gap(), " {");
        self.error(diag);
        Ok(NONE)
    }

    /// The statements of a block whose `{` was taken by `opened`, and its `}`. Or the whole file. `first` was already read.
    pub fn body(&mut self, open: Option<usize>, first: Option<Expr>) -> P<Block> {
        self.nest(|p| p.at_place(Place::default(), |p| p.statements(open, first)))
    }

    fn statements(&mut self, open: Option<usize>, mut first: Option<Expr>) -> P<Block> {
        let opening = open.and_then(|i| self.tokens.get(i)).map_or(self.span(), |t| t.span);
        let end = open.and_then(|i| self.close.get(i)).map_or(NONE, |i| *i).min(self.tokens.len() - 1);
        let mut block = Block::default();
        // The last statement is an expression without `;`. It is the value also when declarations follow.
        let mut value = false;
        loop {
            let (start, count) = (self.at, block.stmts.len());
            let done = match first.take() {
                Some(expr) => self.finish(expr, &mut block),
                None if self.tok() == Tok::End => break,
                None if (self.is("}") || self.is("else")) && open.is_some() => break,
                None if self.is("}") => {
                    let diag = Diag::new("P002", self.span(), "this `}` closes nothing").fix(self.span(), "");
                    self.error(diag);
                    self.bump();
                    Ok(())
                }
                None if self.eat(";") => {
                    value = false;
                    Ok(())
                }
                None => self.statement(open.is_none(), &mut block),
            };
            if block.stmts.len() > count {
                let ended = matches!(self.before(), Some(Token { tok: Tok::Word(";"), .. }));
                value = !ended && matches!(block.stmts.last(), Some(Stmt::Expr(_)));
            }
            if done.is_err() {
                self.recover(start, end);
            }
        }
        if value && block.tail.is_none() {
            if let Some(Stmt::Expr(last)) = block.stmts.pop() {
                block.tail = Some(Box::new(last));
            }
        }
        if open.is_some() {
            self.closed(opening)?;
            block.span = self.since(opening);
        }
        Ok(block)
    }

    fn closed(&mut self, opening: Span) -> P<()> {
        if self.eat("}") {
            return Ok(());
        }
        // The one before an `else` was forgotten: the block ends here.
        if self.is("else") {
            let msg = format!("expected `}}` before `else`. The `{{` is from line {}", self.line(opening.start));
            let diag = Diag::new("P002", self.span(), msg).fix(self.gap(), " }");
            self.error(diag);
            return Ok(());
        }
        let span = self.lost_brace().map_or(opening, |i| self.tokens[i].span);
        Err(self.error(Diag::new("P002", span, "this `{` is not closed, expected `}`")))
    }

    /// Goes on after an error in the statement that began at `start`, at the next statement of the same block.
    fn recover(&mut self, start: usize, end: usize) {
        // After a forgotten bracket the end may already be behind. There is always a step forward.
        let end = if end > start { end } else { self.tokens.len() - 1 };
        let (failed, mut i) = (self.at, start);
        while i < end && !self.stopped {
            let token = self.tokens[i];
            if i >= failed && token.tok == Tok::Word(";") {
                self.at = i + 1;
                return;
            }
            if i >= failed
                && i > start
                && token.nl
                && (matches!(token.tok, Tok::Word(w) if starts_stmt(w)) || matches!(token.tok, Tok::Label(_)))
            {
                self.at = i;
                return;
            }
            match self.close[i] {
                close if close < end => {
                    i = close + 1;
                    let next = self.tokens[i];
                    let goes_on = matches!(next.tok, Tok::Word("else" | "." | "?" | ")" | "]" | "," | "}")) && i < end;
                    if token.tok == Tok::Word("{") && i > failed && next.nl && !goes_on {
                        break;
                    }
                }
                _ => i += 1,
            }
        }
        self.at = if self.stopped { self.tokens.len() - 1 } else { i.min(end).max(self.at) };
    }

    /// The `{` that most likely lacks its `}`: the first one that is closed by a `}` further to the left than its own line.
    fn lost_brace(&self) -> Option<usize> {
        let indent = |token: Token| {
            let line = &self.src[..token.span.start as usize];
            let line = &line[line.rfind('\n').map_or(0, |i| i + 1)..];
            line.len() - line.trim_start().len()
        };
        let mut opening = vec![];
        let mut column = 0;
        for (i, token) in self.tokens.iter().enumerate() {
            if token.nl {
                column = indent(*token);
            }
            match token.tok {
                Tok::Word("{") => opening.push((i, column)),
                Tok::Word("}") => match opening.pop() {
                    Some((open, its)) if token.nl && column < its => return Some(open),
                    _ => {}
                },
                _ => {}
            }
        }
        opening.last().map(|(open, _)| *open)
    }

    fn statement(&mut self, top: bool, block: &mut Block) -> P<()> {
        if self.declaration(top)? {
            return self.end_statement();
        }
        if self.is("let") {
            let stmt = self.let_()?;
            block.stmts.push(stmt);
            return self.end_statement();
        }
        let expr = self.stmt_expr()?;
        self.finish(expr, block)
    }

    /// Puts an expression in its place: it is the value of the block, or a statement.
    fn finish(&mut self, expr: Expr, block: &mut Block) -> P<()> {
        if self.is("}") || self.is("else") || self.tok() == Tok::End {
            block.tail = Some(Box::new(expr));
            return Ok(());
        }
        block.stmts.push(Stmt::Expr(expr));
        self.end_statement()
    }

    /// `;`, or a line break, or a `}` that ended the statement
    fn end_statement(&mut self) -> P<()> {
        let closed = matches!(self.before(), Some(Token { tok: Tok::Word("}"), .. }));
        if self.eat(";") || self.is("}") || self.tok() == Tok::End || self.token().nl || closed {
            return Ok(());
        }
        Err(self.unexpected("`;`"))
    }

    pub fn let_(&mut self) -> P<Stmt> {
        let start = self.bump().span;
        let mut mutable = self.eat("mut");
        let pat = self.at_place(Place::default(), |p| p.pattern_with(&mut mutable))?;
        let ty = if self.eat(":") { Some(self.type_()?) } else { None };
        if !self.is("=") {
            return Err(self.unexpected("`=` and a value"));
        }
        self.bump();
        let mut value = self.expr()?;
        if ty.is_none() && self.is("else") {
            value = self.nest(|p| p.let_else(&pat, value))?;
            let pat = crate::habits::names_of(&pat);
            return Ok(Stmt::Let { pat, mutable, ty, value, span: self.since(start) });
        }
        Ok(Stmt::Let { pat, mutable, ty, value, span: self.since(start) })
    }

    // Declarations. They may also stand in a block, as in Rust, and mean the same there.

    fn declaration(&mut self, top: bool) -> P<bool> {
        let mut attrs = vec![];
        while self.tok() == Tok::At {
            attrs.push(self.attr()?);
        }
        if self.is_name("pub") {
            let group = if self.is_ahead(1, "(") { 4 } else { 1 };
            let declares = |t| {
                matches!(
                    t,
                    Tok::Word("fn" | "struct" | "enum" | "const")
                        | Tok::Name("use" | "static" | "interface" | "trait" | "type" | "class" | "abstract")
                )
            };
            if declares(self.peek(group)) {
                self.at += group;
            }
        }
        let start = self.span();
        if !attrs.is_empty() {
            match (self.tok(), self.peek(1)) {
                (Tok::Word("fn"), Tok::Name(_)) => self.nest(|p| p.function(attrs, None))?,
                (Tok::Word("struct"), _) => self.structure(attrs)?,
                (Tok::Word("enum"), _) => self.enumeration(attrs)?,
                _ => {
                    return Err(self.error(Diag::new("P009", attrs[0].span, "annotations only go before `fn`, `struct` or `enum`")));
                }
            }
            return Ok(true);
        }
        match (self.tok(), self.peek(1)) {
            (Tok::Word("fn"), Tok::Name(_)) => self.nest(|p| p.function(vec![], None))?,
            (Tok::Word("fn"), Tok::Word(word)) if !self.ahead(1).nl && word.starts_with(|c: char| c.is_ascii_lowercase()) => {
                self.bump();
                return Err(self.unexpected("the name of the function"));
            }
            (Tok::Word("struct"), _) => self.structure(vec![])?,
            (Tok::Word("enum"), _) => self.enumeration(vec![])?,
            (Tok::Name("interface" | "trait"), Tok::Name(_)) => self.nest(|p| p.scoped(Self::interface))?,
            (Tok::Name("class"), Tok::Name(_)) => self.nest(|p| p.scoped(|p| p.class(false)))?,
            (Tok::Name("abstract"), Tok::Name("class")) if matches!(self.peek(2), Tok::Name(_)) => {
                self.bump();
                self.nest(|p| p.scoped(|p| p.class(true)))?
            }
            // `impl[0]` is a variable.
            (Tok::Name("impl"), Tok::Word("[")) if self.peek(3) == Tok::Word("]") && self.peek(4) == Tok::Word("{") => {
                self.nest(|p| p.scoped(Self::implementation))?
            }
            (Tok::Name("impl"), Tok::Name(_) | Tok::Word("<")) => self.nest(|p| p.scoped(Self::implementation))?,
            (Tok::Word("const"), _) => self.constant()?,
            (Tok::Name("static"), Tok::Name(_)) => self.constant()?,
            (Tok::Name("type"), Tok::Name(_)) if matches!(self.peek(2), Tok::Word("=" | "<")) => self.scoped(Self::alias)?,
            (Tok::Name("use"), Tok::Name(_) | Tok::Word("::")) => self.use_(),
            (Tok::Name("use"), Tok::Str(_)) if !self.ahead(1).nl => {
                // `load` has already looked for the file.
                self.at += 2;
                self.at_top(top, start, "`use` of a file stands outside of functions and blocks");
            }
            (Tok::Name("needs"), Tok::Name(_)) => {
                self.needs()?;
                self.at_top(top, start, "`needs` stands outside of functions and blocks");
            }
            (Tok::Name("import"), Tok::Name(_)) => {
                self.imports()?;
                self.at_top(top, start, "`import` stands outside of functions and blocks");
            }
            (Tok::Name("extern"), Tok::Str(_) | Tok::Word("{" | "fn")) => self.library()?,
            (Tok::Name("test"), Tok::Str(text)) => {
                self.at += 2;
                let name = self.text(text);
                let body = self.block()?;
                self.program.tests.push(TestDecl { name, body, span: self.since(start) });
                self.at_top(top, start, "`test` stands outside of functions and blocks");
            }
            (Tok::Name(word), Tok::Name(_)) => match crate::habits::foreign_word(word) {
                Some(msg) => {
                    let diag = Diag::new("P007", start, msg);
                    return Err(self.error(diag));
                }
                None => return Ok(false),
            },
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Only said when nothing else is wrong, because a missing `}` puts everything after it in a block.
    fn at_top(&mut self, top: bool, span: Span, msg: &str) {
        if !top && self.misplaced.is_none() {
            self.misplaced = Some(Diag::new("P009", self.since(span), msg));
        }
    }

    /// `use std::fs::{self, File};` is skipped.
    fn use_(&mut self) {
        self.bump();
        while !self.is(";") && self.tok() != Tok::End && !self.token().nl {
            match self.close[self.at] {
                close if close < self.tokens.len() => self.at = close + 1,
                _ => self.at += 1,
            }
        }
    }

    fn needs(&mut self) -> P<()> {
        self.bump();
        loop {
            let kind = self.name("read, write, exec, net, listen, env, lib, window or sound")?;
            let mut args = vec![];
            if self.is("(") {
                args = self
                    .list(")", |p| match p.tok() {
                        Tok::Str(text) => Ok((p.text(text), p.bump().span)),
                        _ => Err(p.unexpected("a text in quotes")),
                    })?
                    .0;
            }
            let span = self.since(kind.span);
            self.program.needs.push(NeedDecl { kind, args, span });
            if !self.commas() || !matches!(self.tok(), Tok::Name(_)) {
                return Ok(());
            }
        }
    }

    fn imports(&mut self) -> P<()> {
        self.bump();
        loop {
            let module = self.name("the name of a module")?;
            let span = module.span;
            self.program.imports.push(ImportDecl { module, span });
            if !self.commas() || !matches!(self.tok(), Tok::Name(_)) {
                return Ok(());
            }
        }
    }

    pub fn attr(&mut self) -> P<Attr> {
        let start = self.bump().span;
        let name = self.name("the name of an annotation")?;
        let mut args = vec![];
        if self.is("(") {
            args = self
                .list(")", |p| match p.tok() {
                    Tok::Str(text) => Ok((p.text(text), p.bump().span)),
                    // `@status(201)`, `@min(-1.5)`
                    Tok::Int(_) | Tok::Float(_) | Tok::Word("-") if matches!(name.text.as_str(), "status" | "min" | "max") => p.signed(),
                    _ => Err(p.unexpected("a text in quotes")),
                })?
                .0;
        }
        let span = self.since(start);
        Ok(Attr { name, args, span })
    }

    /// A number as an argument of an annotation, as text
    fn signed(&mut self) -> P<(String, Span)> {
        let start = self.span();
        let minus = if self.eat("-") { "-" } else { "" };
        let text = match self.tok() {
            Tok::Int(number) => format!("{minus}{number}"),
            Tok::Float(number) => format!("{minus}{number:?}"),
            _ => return Err(self.unexpected("a number")),
        };
        self.bump();
        Ok((text, self.since(start)))
    }

    /// `extern "user32" { fn GetSystemMetrics(index: i32) -> i32; }`
    fn library(&mut self) -> P<()> {
        self.bump();
        let Tok::Str(text) = self.tok() else { return Err(self.unexpected("the name of a library in quotes")) };
        let span = self.span();
        let lib = (self.text(text), span);
        if lib.0.is_empty() || lib.0.contains('\0') {
            let diag = Diag::new("P001", span, "this is not the name of a library: it is empty or has a zero character");
            return Err(self.error(diag));
        }
        if matches!(lib.0.as_str(), "C" | "C-unwind" | "cdecl" | "stdcall" | "system" | "sysv64" | "win64") {
            let msg =
                format!("{:?} is a way to call and no library: write its file, as in extern \"user32\" or extern \"libm.so.6\"", lib.0);
            return Err(self.error(Diag::new("P007", span, msg)));
        }
        self.bump();
        let open = self.at;
        let whole = self.eat("{");
        if !whole {
            let stop = self.unexpected("`{`");
            // The functions are read all the same, so that this is the only message.
            if !self.is("fn") {
                return Err(stop);
            }
        }
        while if whole { !self.is("}") } else { self.is("fn") } {
            if self.is_name("pub") {
                self.bump();
            }
            let start = self.span();
            if !self.eat("fn") {
                return Err(self.close(open, "}", "`fn`").err().unwrap_or(Stop));
            }
            let name = self.name("the name of the function")?;
            if !self.is("(") {
                return Err(self.unexpected("`(`"));
            }
            let (params, _) = self.list(")", |p| {
                let name = p.field_name()?;
                if !p.eat(":") {
                    return Err(p.unexpected(&format!("`:` and the type of `{}`", name.text)));
                }
                Ok((name, p.c_type(false)?))
            })?;
            let result = if self.eat("->") { Some(self.c_type(true)?) } else { None };
            self.program.externs.push(ExternDecl { lib: lib.clone(), name, params, result, span: self.since(start) });
            if !self.is("}") {
                self.expect(";")?;
            }
            while self.eat(";") {}
        }
        if !whole {
            self.eat("}");
            return Ok(());
        }
        self.close(open, "}", "`fn`")
    }

    /// A type of C. The types of the language are not accepted here, because each of them could be several.
    fn c_type(&mut self, result: bool) -> P<CType> {
        let start = self.span();
        let lent = match self.tok() {
            Tok::Word("in") => Some(CType::In),
            Tok::Name("out") => Some(CType::Out),
            _ => None,
        };
        if let Some(lent) = lent {
            self.bump();
            if !self.is_name("bytes") {
                return Err(self.unexpected("`bytes`"));
            }
            self.bump();
            if result {
                let msg = "memory of a library is no result: write ptr, or cstr or wstr for a text";
                let diag = Diag::new("P007", self.since(start), msg);
                return Err(self.error(diag));
            }
            return Ok(lent);
        }
        let word = match self.tok() {
            Tok::Name(word) => word,
            Tok::Word("*" | "&") => {
                let msg = "a pointer is ptr, a text cstr or wstr, and lent memory `in bytes` or `out bytes`";
                return Err(self.error(Diag::new("P007", start, msg)));
            }
            _ => return Err(self.unexpected("a type of C, such as i32")),
        };
        if let Some(found) = CType::from_word(word) {
            self.bump();
            return Ok(found);
        }
        let all: Vec<&str> = CType::ALL.iter().map(|t| t.word()).collect();
        let fix = match word {
            "Int" | "isize" | "long_long" => Some("i64"),
            "Float" | "double" => Some("f64"),
            "float" => Some("f32"),
            "int" | "c_int" | "BOOL" => Some("i32"),
            "usize" | "size_t" => Some("u64"),
            "Bool" => Some("bool"),
            "Str" | "String" | "str" => Some("cstr"),
            "Ptr" | "HANDLE" | "HWND" => Some("ptr"),
            "Bytes" | "bytes" => None,
            _ => closest(word, all.iter().copied()),
        };
        let msg = format!("{word} is not a type of C here, there are {}", all.join(", "));
        let mut diag = Diag::new("P001", start, msg);
        if let Some(fix) = fix {
            diag = diag.fix(start, fix);
        }
        Err(self.error(diag))
    }

    fn constant(&mut self) -> P<()> {
        self.bump();
        let name = self.name("the name of the constant")?;
        let ty = if self.eat(":") { Some(self.type_()?) } else { None };
        self.expect("=")?;
        let value = self.expr()?;
        self.program.consts.push(ConstDecl { name, ty, value });
        Ok(())
    }

    /// `type Rows<T> = [T];`
    fn alias(&mut self) -> P<()> {
        self.bump();
        let name = self.name("a name for the type")?;
        let generics = self.type_params()?;
        self.expect("=")?;
        let ty = self.type_()?;
        self.program.aliases.push(AliasDecl { name, generics, ty });
        Ok(())
    }

    /// `<T, U: Ordered + Data>` after the name of a declaration
    fn type_params(&mut self) -> P<Vec<TypeParam>> {
        let mut params: Vec<TypeParam> = vec![];
        if !self.is("<") {
            return Ok(params);
        }
        let open = self.bump().span;
        while !self.is(">") {
            if self.is("const") || matches!(self.tok(), Tok::Label(_)) {
                let diag =
                    Diag::new("P007", self.span(), "only types can stand here, as in `<T, U>`: there are no lifetimes and no numbers");
                return Err(self.error(diag));
            }
            let name = self.name("the name of a type parameter")?;
            let bounds = if self.eat(":") || self.is_name("extends") { self.bounds()? } else { vec![] };
            if self.is("=") {
                let diag = Diag::new("P007", self.span(), "a type parameter has no value of its own, whoever uses it says the type");
                return Err(self.error(diag));
            }
            params.push(TypeParam { name, bounds });
            if !self.commas() {
                break;
            }
        }
        if params.is_empty() {
            let diag = Diag::new("P001", self.span(), "expected the name of a type parameter, as in `<T>`").fix(self.since(open), "");
            return Err(self.error(diag));
        }
        if !self.eat(">") {
            return Err(self.unexpected("`,` or `>`"));
        }
        self.type_names.extend(params.iter().map(|p| p.name.text.clone()));
        Ok(params)
    }

    /// `Ordered + Data`, after the `:`
    fn bounds(&mut self) -> P<Vec<TypeExpr>> {
        if self.is_name("extends") {
            self.bump();
        }
        let mut bounds: Vec<TypeExpr> = vec![];
        loop {
            let mut name = self.name("what the type has to be able to do, such as `Ordered`")?;
            while self.eat("::") {
                name = self.name("the name of a bound")?;
            }
            let args = if self.is("<") { self.type_args()? } else { vec![] };
            let word = crate::habits::bound_word(&name.text).unwrap_or(&name.text);
            let bound = TypeExpr { kind: TypeKind::Name(word.into(), args), span: self.since(name.span) };
            if !word.is_empty() && bounds.iter().all(|b| b.kind != bound.kind) {
                bounds.push(bound);
            }
            if !self.eat("+") {
                return Ok(bounds);
            }
        }
    }

    /// `where T: Ordered, U: Data` says the same as the bounds after the names.
    fn where_(&mut self, params: &mut [TypeParam]) -> P<()> {
        if !self.is_name("where") {
            return Ok(());
        }
        self.bump();
        while let Tok::Name(_) = self.tok() {
            let name = self.name("the name of a type parameter")?;
            self.expect(":")?;
            let bounds = self.bounds()?;
            let Some(param) = params.iter_mut().find(|p| p.name.text == name.text) else {
                let diag = Diag::new("P001", name.span, format!("`{}` is not one of the type parameters", name.text));
                return Err(self.error(diag));
            };
            param.bounds.extend(bounds);
            if !self.commas() {
                break;
            }
        }
        Ok(())
    }

    /// `name: Type` with commas or `;` between them, from the `{` on
    pub fn typed_fields(&mut self) -> P<Vec<(Name, TypeExpr)>> {
        let open = self.at;
        self.expect("{")?;
        let mut fields = vec![];
        while !self.is("}") {
            if self.tok() == Tok::At {
                return Err(self.error(Diag::new("P009", self.span(), "rules stand before the fields of a `struct` with a name")));
            }
            fields.push(self.typed_field()?);
            if !self.commas() && !self.eat(";") {
                break;
            }
        }
        self.close(open, "}", "`,`")?;
        Ok(fields)
    }

    fn typed_field(&mut self) -> P<(Name, TypeExpr)> {
        if self.is_name("pub") && !self.is_ahead(1, ":") {
            self.at += if self.is_ahead(1, "(") { 4 } else { 1 };
        }
        let name = self.field_name()?;
        if !self.is(":") {
            return Err(self.unexpected(&format!("`:` and the type of `{}`", name.text)));
        }
        self.bump();
        Ok((name, self.type_()?))
    }

    /// Reads a declaration whose type parameters mean nothing after it.
    fn scoped(&mut self, read: impl FnOnce(&mut Self) -> P<()>) -> P<()> {
        let known = self.type_names.len();
        let this = self.this.take();
        let done = read(self);
        self.type_names.truncate(known);
        self.this = this;
        done
    }

    fn structure(&mut self, attrs: Vec<Attr>) -> P<()> {
        self.scoped(|p| p.structure_parts(attrs))
    }

    fn structure_parts(&mut self, attrs: Vec<Attr>) -> P<()> {
        self.bump();
        let name = self.name("the name of the struct")?;
        let mut generics = self.type_params()?;
        let interfaces = self.interfaces()?;
        self.where_(&mut generics)?;
        if self.is("(") {
            let diag = Diag::new("P007", self.span(), "the fields of a struct need names: `struct A { x: Int }`");
            return Err(self.error(diag));
        }
        let (mut fields, mut defaults, mut rules) = (vec![], vec![], vec![]);
        if !self.is(";") {
            let owner = self.owner(&name, &generics);
            let open = self.at;
            self.expect("{")?;
            while !self.is("}") {
                let first = self.span();
                while self.tok() == Tok::At {
                    rules.push((fields.len(), self.attr()?));
                }
                if first != self.span() && self.at_member() {
                    let diag = Diag::new("P009", first, "annotations go before functions that stand outside of a type");
                    return Err(self.error(diag));
                }
                if self.member(&owner, &generics)? {
                    continue;
                }
                if !fields.is_empty() && self.program.funcs.last().is_some_and(|f| f.span.start > name.span.start) {
                    let diag = Diag::new("P009", self.span(), "the fields of a struct stand before its functions");
                    return Err(self.error(diag));
                }
                fields.push(self.typed_field()?);
                defaults.push(if self.eat("=") { Some(self.at_place(Place::default(), |p| p.expr())?) } else { None });
                if !self.commas() && !self.eat(";") && !self.at_member() {
                    break;
                }
            }
            self.close(open, "}", "`,`")?;
        }
        self.program.structs.push(StructDecl { attrs, name, generics, interfaces, fields, defaults, rules });
        Ok(())
    }

    fn enumeration(&mut self, attrs: Vec<Attr>) -> P<()> {
        self.scoped(|p| p.enumeration_parts(attrs))
    }

    fn enumeration_parts(&mut self, attrs: Vec<Attr>) -> P<()> {
        self.bump();
        let name = self.name("the name of the enum")?;
        let mut generics = self.type_params()?;
        let interfaces = self.interfaces()?;
        self.where_(&mut generics)?;
        if !self.is("{") {
            return Err(self.unexpected("`{`"));
        }
        let owner = self.owner(&name, &generics);
        let open = self.at;
        self.bump();
        let mut variants = vec![];
        while !self.is("}") {
            if self.member(&owner, &generics)? {
                continue;
            }
            let name = self.name("the name of a variant")?;
            if self.is("{") {
                let msg = format!("variants carry values without names: `{}(Int, Str)`, or one struct", name.text);
                let diag = Diag::new("P007", self.span(), msg);
                return Err(self.error(diag));
            }
            let types = if self.is("(") { self.list(")", |p| p.type_())?.0 } else { vec![] };
            variants.push((name, types));
            if !self.commas() && !self.eat(";") && !self.at_member() {
                break;
            }
        }
        self.close(open, "}", "`,`")?;
        self.program.enums.push(EnumDecl { attrs, name, generics, interfaces, variants });
        Ok(())
    }

    /// `: Store, Closer` after the name of a type
    fn interfaces(&mut self) -> P<Vec<TypeExpr>> {
        let mut all = vec![];
        if !self.is_name("implements") && !self.is_name("extends") && !self.is(":") {
            return Ok(all);
        }
        self.bump();
        loop {
            all.push(self.type_()?);
            if !self.eat("+") && !self.commas() {
                return Ok(all);
            }
        }
    }

    /// The type that the methods here belong to. From now on `Self` means it.
    fn owner(&mut self, name: &Name, generics: &[TypeParam]) -> Owner {
        let args = generics.iter().map(|p| TypeExpr { kind: TypeKind::Name(p.name.text.clone(), vec![]), span: p.name.span });
        self.this = Some(TypeExpr { kind: TypeKind::Name(name.text.clone(), args.collect()), span: name.span });
        Owner { name: name.clone(), interface: false, generics: generics.len(), receiver: Receiver::None, class: false, bare: false }
    }

    /// `class Account(owner: Str, private balance: Int): Base(owner), Shows requires balance >= 0 { }`
    fn class(&mut self, is_abstract: bool) -> P<()> {
        let start = self.bump().span;
        let name = self.name("the name of the class")?;
        let mut generics = self.type_params()?;
        let params = if self.is("(") { self.list(")", |p| p.class_param())?.0 } else { vec![] };
        let mut supers = vec![];
        if self.is_name("implements") || self.is_name("extends") || self.is(":") {
            self.bump();
            loop {
                let ty = self.type_()?;
                let args = match self.is("(") && !self.token().nl {
                    true => Some(self.list(")", |p| p.at_place(Place::default(), |p| p.expr()))?.0),
                    false => None,
                };
                supers.push((ty, args));
                // `extends Base implements Shows` of Java and TypeScript
                if self.is_name("implements") {
                    self.bump();
                } else if !self.eat("+") && !self.commas() {
                    break;
                }
            }
        }
        self.where_(&mut generics)?;
        let mut requires = vec![];
        while self.is_name("requires") {
            self.bump();
            loop {
                requires.push(self.head()?);
                if !self.commas() {
                    break;
                }
            }
        }
        let mut owner = self.owner(&name, &generics);
        owner.class = true;
        let (mut fields, mut methods) = (vec![], vec![]);
        if self.is("{") {
            let open = self.at;
            self.bump();
            while !self.is("}") {
                self.class_member(&owner, &generics, &mut fields, &mut methods)?;
                if !self.commas() {
                    self.eat(";");
                }
            }
            self.close(open, "}", "")?;
        } else {
            self.eat(";");
        }
        let span = self.since(start);
        self.program.classes.push(ClassDecl { name, is_abstract, generics, params, fields, supers, requires, methods, span });
        Ok(())
    }

    /// `private balance: Int = 0` in the head of a class
    fn class_param(&mut self) -> P<ClassField> {
        let (mut private, mut again) = (false, true);
        if self.tok() == Tok::At {
            return Err(self.no_rules());
        }
        while again {
            again = false;
            if self.is_name("private") && !self.is_ahead(1, ":") {
                (private, again) = (true, true);
                self.bump();
            } else if self.is_name("protected") && !self.is_ahead(1, ":") {
                return Err(self.no_protected());
            } else if (self.is_name("pub") || self.is_name("public")) && !self.is_ahead(1, ":") {
                again = true;
                self.bump();
            }
        }
        let (name, ty) = self.typed_field()?;
        let value = if self.eat("=") { Some(self.at_place(Place::default(), |p| p.expr())?) } else { None };
        Ok(ClassField { name, ty, value, private })
    }

    /// `@min(1)` inside of a class: nothing reads a class from data, so nothing would ask for it.
    fn no_rules(&mut self) -> Stop {
        let msg = "rules stand before the fields of a `struct`, and annotations before functions outside of a type: a class checks with `requires`";
        self.error(Diag::new("P009", self.span(), msg))
    }

    fn no_protected(&mut self) -> Stop {
        let diag = Diag::new("P007", self.span(), "there is no `protected`: `private` is also for the classes that extend this one");
        self.error(diag.fix(self.span(), "private"))
    }

    /// A field with its value, or a method
    fn class_member(&mut self, owner: &Owner, generics: &[TypeParam], fields: &mut Vec<ClassField>, methods: &mut Vec<Member>) -> P<()> {
        if self.tok() == Tok::At {
            return Err(self.no_rules());
        }
        let (mut private, mut overrides) = (false, false);
        loop {
            let word = match self.tok() {
                Tok::Name(word @ ("private" | "override" | "abstract" | "pub" | "public")) if !self.is_ahead(1, ":") => word,
                Tok::Name("protected") if !self.is_ahead(1, ":") => return Err(self.no_protected()),
                _ => break,
            };
            private |= word == "private";
            overrides |= word == "override";
            self.bump();
        }
        if self.is("fn") && !self.is_ahead(1, ":") {
            let at = self.program.funcs.len();
            self.nest(|p| p.function(vec![], Some((owner, generics))))?;
            // A function inside of its body was read before it.
            if let Some(f) = self.program.funcs.get(at..).and_then(|new| new.iter().rev().find(|f| f.owner.is_some())) {
                methods.push(Member { name: f.name.clone(), private, overrides });
            }
            return Ok(());
        }
        if overrides {
            return Err(self.unexpected("`fn`"));
        }
        let (name, ty) = self.typed_field()?;
        if !self.eat("=") {
            let msg = format!(
                "a field in the body of a class has a value, as in `{}: Int = 0`: one that the caller gives stands in the head of the class",
                name.text
            );
            return Err(self.error(Diag::new("P001", self.gap(), msg)));
        }
        let value = Some(self.at_place(Place::default(), |p| p.expr())?);
        fields.push(ClassField { name, ty, value, private });
        Ok(())
    }

    /// Does a method begin here? `fn` can also be the name of a field.
    fn at_member(&self) -> bool {
        let at = usize::from(self.is_name("pub") || self.is_name("override"));
        self.is_ahead(at, "fn") && !self.is_ahead(at + 1, ":")
    }

    /// Reads a method when one begins here.
    fn member(&mut self, owner: &Owner, generics: &[TypeParam]) -> P<bool> {
        if self.tok() == Tok::At {
            let diag = Diag::new("P009", self.span(), "annotations go before functions that stand outside of a type");
            return Err(self.error(diag));
        }
        if !self.at_member() {
            return Ok(false);
        }
        if !self.is("fn") {
            self.bump();
        }
        self.nest(|p| p.function(vec![], Some((owner, generics))))?;
        Ok(true)
    }

    fn interface(&mut self) -> P<()> {
        self.bump();
        let name = self.name("the name of the interface")?;
        let mut generics = self.type_params()?;
        let parents = self.interfaces()?;
        self.where_(&mut generics)?;
        let mut owner = self.owner(&name, &generics);
        // `Self` is the type that has the interface: a type parameter of every method.
        let this = TypeParam { name: Name { text: "Self".into(), span: name.span }, bounds: self.this.take().into_iter().collect() };
        let all: Vec<TypeParam> = [this].into_iter().chain(generics.iter().cloned()).collect();
        (owner.interface, owner.generics) = (true, all.len());
        self.methods(&owner, &all, "interface")?;
        self.program.interfaces.push(InterfaceDecl { name, generics, parents });
        Ok(())
    }

    /// `impl Store for Memory { }`, or `impl Memory { }`
    fn implementation(&mut self) -> P<()> {
        self.bump();
        let mut generics = self.type_params()?;
        let mut ty = self.type_()?;
        let mut interface = None;
        if self.eat("for") {
            interface = Some(std::mem::replace(&mut ty, self.type_()?));
        }
        self.where_(&mut generics)?;
        let known = |t: &TypeExpr, i: usize| matches!(&t.kind, TypeKind::Name(n, args) if args.is_empty() && *n == generics[i].name.text);
        let name = match &ty.kind {
            TypeKind::Name(name, args) if args.len() == generics.len() && args.iter().enumerate().all(|(i, t)| known(t, i)) => {
                Name { text: name.clone(), span: Span { end: ty.span.start + name.len() as u32, ..ty.span } }
            }
            _ => {
                let msg = "methods belong to a struct or an enum of the program, with its type parameters as they are: `impl Cache`, or `impl<T> Page<T>`";
                return Err(self.error(Diag::new("P007", ty.span, msg)));
            }
        };
        let owner = self.owner(&name, &generics);
        self.methods(&owner, &generics, "impl")?;
        self.program.impls.extend(interface.map(|i| (name, i)));
        Ok(())
    }

    fn methods(&mut self, owner: &Owner, generics: &[TypeParam], what: &str) -> P<()> {
        if self.is(";") {
            return Ok(());
        }
        let open = self.at;
        self.expect("{")?;
        while !self.is("}") {
            if !self.member(owner, generics)? {
                let msg = format!("an `{what}` has functions only, as in `fn area(self) -> Float`");
                return Err(self.error(Diag::new("P009", self.span(), msg)));
            }
            self.eat(";");
        }
        self.close(open, "}", "")
    }

    /// `(a: Int, b: Int = 2)`, with the values of the last ones
    pub fn params(&mut self) -> P<Params> {
        self.params_of(None)
    }

    /// `receiver` is there when `self` may be the first one, and says how it was written.
    fn params_of(&mut self, mut receiver: Option<&mut Receiver>) -> P<Params> {
        let mut defaults = vec![];
        let mut first = true;
        let (params, _) = self.list(")", |p| {
            let first = std::mem::replace(&mut first, false);
            let mut changes = false;
            while p.is("&") || p.is("mut") {
                changes |= p.is("mut");
                p.bump();
            }
            if p.is_name("self") {
                let span = p.span();
                let Some(receiver) = receiver.as_deref_mut() else {
                    let msg = "`self` is for functions that stand inside of a type. Here, write a parameter with its type: `row: Row`";
                    return Err(p.error(Diag::new("P007", span, msg)));
                };
                if !first {
                    return Err(p.error(Diag::new("P001", span, "`self` is the first parameter")));
                }
                *receiver = if changes { Receiver::Change } else { Receiver::Read };
                p.bump();
                if p.eat(":") {
                    p.type_()?;
                }
                let ty = p.this.clone().map_or(TypeKind::Name("Self".into(), vec![]), |t| t.kind);
                return Ok((Name { text: "self".into(), span }, TypeExpr { kind: ty, span }));
            }
            let name = p.name("the name of a parameter")?;
            if !p.is(":") {
                return Err(p.unexpected(&format!("`:` and the type of `{}`", name.text)));
            }
            p.bump();
            let ty = p.type_()?;
            if p.eat("=") {
                defaults.push(p.expr()?);
            } else if !defaults.is_empty() {
                return Err(p.unexpected(&format!("`=` and a value for `{}`, like the parameter before it", name.text)));
            }
            Ok((name, ty))
        })?;
        Ok((params, defaults))
    }

    fn function(&mut self, attrs: Vec<Attr>, owner: Option<(&Owner, &[TypeParam])>) -> P<()> {
        let known = self.type_names.len();
        // A function inside of a method knows nothing of its type.
        let this = if owner.is_none() { self.this.take() } else { None };
        let done = self.function_parts(attrs, owner);
        self.type_names.truncate(known);
        self.this = this.or(self.this.take());
        done
    }

    fn function_parts(&mut self, attrs: Vec<Attr>, owner: Option<(&Owner, &[TypeParam])>) -> P<()> {
        let start = self.bump().span;
        let name = self.name("the name of the function")?;
        let mut generics = self.type_params()?;
        if !self.is("(") {
            return Err(self.unexpected("`(`"));
        }
        let mut receiver = Receiver::None;
        let (params, defaults) = self.params_of(owner.is_some().then_some(&mut receiver))?;
        if self.is(":") {
            let diag = Diag::new("P001", self.span(), "expected `->` before the type of the result").fix(self.span(), " ->");
            return Err(self.error(diag));
        }
        let result = if self.eat("->") { Some(self.type_()?) } else { None };
        self.where_(&mut generics)?;
        let (mut requires, mut ensures) = (vec![], vec![]);
        while self.is_name("requires") || self.is_name("ensures") {
            let into = if self.is_name("requires") { &mut requires } else { &mut ensures };
            self.bump();
            loop {
                into.push(self.head()?);
                if !self.commas() {
                    break;
                }
            }
        }
        let mut bare = false;
        let body = match owner {
            Some((of, _)) if (of.interface || of.class) && !self.is("{") && !self.is("=>") => {
                bare = true;
                let span = self.gap();
                let next = of.class && matches!(self.tok(), Tok::Name("private" | "override" | "abstract"));
                if !self.is("}") && !self.is("fn") && !next && !self.eat(";") {
                    return Err(self.unexpected("`;`, or `{` and what it does for types that say nothing else"));
                }
                Block { span, ..Block::default() }
            }
            // `fn area(self) -> Float => self.w * self.h;`
            of if self.is("=>") => {
                self.bump();
                let value = self.at_place(Place::default(), |p| p.expr())?;
                if of.is_some() {
                    self.eat(";");
                }
                Block { span: value.span, tail: Some(Box::new(value)), ..Block::default() }
            }
            _ => self.block()?,
        };
        let span = self.since(start);
        let owner = owner.map(|(of, outer)| {
            generics.splice(0..0, outer.iter().cloned());
            Owner { receiver, bare, ..of.clone() }
        });
        self.program.funcs.push(FnDecl { attrs, owner, name, generics, params, defaults, result, requires, ensures, body, span });
        Ok(())
    }
}

/// The names of functions, structs and enums, also of those inside of blocks
pub(crate) fn declared<'t, 'a: 't>(tokens: &'t [Token<'a>]) -> impl Iterator<Item = &'a str> + 't {
    tokens.windows(2).filter_map(|w| match (w[0].tok, w[1].tok) {
        (Tok::Word("fn" | "enum" | "struct"), Tok::Name(name)) | (Tok::Name("class"), Tok::Name(name)) => Some(name),
        _ => None,
    })
}

/// Before the name of a class among the names that other files declare
pub(crate) const CLASS: &str = "class ";

/// The names of `class Product(...)`
pub(crate) fn classes<'t, 'a: 't>(tokens: &'t [Token<'a>]) -> impl Iterator<Item = &'a str> + 't {
    tokens.windows(2).filter_map(|w| match (w[0].tok, w[1].tok) {
        (Tok::Name("class"), Tok::Name(name)) => Some(name),
        _ => None,
    })
}

/// Before the name of an alias among the names that other files declare
pub(crate) const ALIAS: &str = "type ";

/// The names of `type Id = Int;`
pub(crate) fn aliases<'t, 'a: 't>(tokens: &'t [Token<'a>]) -> impl Iterator<Item = &'a str> + 't {
    tokens.windows(3).filter_map(|w| match (w[0].tok, w[1].tok, w[2].tok) {
        (Tok::Name("type"), Tok::Name(name), Tok::Word("=" | "<")) => Some(name),
        _ => None,
    })
}

/// Words that begin a statement, so that reading can go on there after an error
fn starts_stmt(word: &str) -> bool {
    let words = ["let", "fn", "struct", "enum", "const", "for", "while", "loop", "if", "match", "return", "break", "continue", "assert"];
    words.contains(&word)
}

/// Finds the pairs of brackets. A `}` also ends what is open inside of its block, so a mistake stays in the block it is in.
pub(crate) fn brackets(tokens: &[Token]) -> Vec<usize> {
    let mut close = vec![NONE; tokens.len()];
    let mut open: Vec<(&str, usize)> = vec![];
    let mut braces = 0;
    for (i, token) in tokens.iter().enumerate() {
        let (opening, wide) = match token.tok {
            Tok::Word(w @ ("(" | "[")) => {
                open.push((w, i));
                continue;
            }
            Tok::Word("{") | Tok::Hole => {
                open.push(("{", i));
                braces += 1;
                continue;
            }
            Tok::Word(")") => ("(", false),
            Tok::Word("]") => ("[", false),
            Tok::Word("}") | Tok::HoleEnd(_) => ("{", true),
            _ => continue,
        };
        if wide && braces > 0 {
            while let Some((word, at)) = open.pop() {
                if word == "{" {
                    close[at] = i;
                    braces -= 1;
                    break;
                }
            }
        } else if !wide {
            // At most one other bracket was forgotten inside.
            let n = open.len();
            let inner = open.last().is_some_and(|(w, _)| *w != "{");
            let depth = match open.last() {
                Some((w, _)) if *w == opening => 1,
                _ if inner && n > 1 && open[n - 2].0 == opening => 2,
                _ => continue,
            };
            close[open[n - depth].1] = i;
            open.truncate(n - depth);
        }
    }
    close
}
