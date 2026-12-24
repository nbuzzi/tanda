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

/// What is different at this place. Inside of brackets nothing is.
#[derive(Clone, Copy, Default)]
pub(crate) struct Place {
    /// In the head of `if`, `while`, `for` and `match`, where `Name {` begins the block
    pub head: bool,
    /// In `xs[...]`, where a range may be open at its end
    pub index: bool,
    /// After the `=>` of an arm, where a comma ends the expression
    pub arm: bool,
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
    /// Names of all functions, structs and enums of the program, in all of its files. A habit such as `x.into()` gives way to them.
    pub declared: HashSet<&'a str>,
    misplaced: Option<Diag>,
    /// The type of the `impl` that is read, which `Self` stands for
    own: Option<String>,
    /// What `Self::Output` stands for in it
    pub output: Option<TypeExpr>,
    /// The type parameters of the function that is read
    pub letters: Vec<Letter>,
}

impl<'a> Parser<'a> {
    /// `others`: names that other files of the program declare
    pub fn new(src: &'a str, from: usize, lexed: Lexed<'a>, others: &'a HashSet<String>) -> Self {
        Parser {
            src,
            from,
            declared: declared(&lexed.tokens).chain(others.iter().map(String::as_str)).collect(),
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
            own: None,
            output: None,
            letters: vec![],
        }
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
            if let Some(f) = self.program.funcs.iter().find(|f| f.of.is_none() && f.name.text == "main" && f.params.is_empty()) {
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
            let text = self.own.as_deref().filter(|_| text == "Self").unwrap_or(text).to_string();
            return Ok(Name { text, span: self.bump().span });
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

    fn let_(&mut self) -> P<Stmt> {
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
        if self.is_name("pub") {
            let group = if self.is_ahead(1, "(") { 4 } else { 1 };
            let declares = |t| matches!(t, Tok::Word("fn" | "struct" | "enum" | "const") | Tok::Name("use" | "static"));
            if declares(self.peek(group)) {
                self.at += group;
            }
        }
        let start = self.span();
        match (self.tok(), self.peek(1)) {
            (Tok::Word("fn"), Tok::Name(_)) => self.nest(|p| p.function(None))?,
            (Tok::Name("impl"), Tok::Name(_) | Tok::Word("<")) => self.nest(Self::implementation)?,
            (Tok::Word("struct"), _) => self.structure()?,
            (Tok::Word("enum"), _) => self.enumeration()?,
            (Tok::Word("const"), _) => self.constant()?,
            (Tok::Name("static"), Tok::Name(_)) => self.constant()?,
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
            let kind = self.name("read, write, exec, net, env or lib")?;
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

    fn no_type_params(&mut self) -> P<()> {
        if !self.is("<") {
            return Ok(());
        }
        let from = self.at;
        self.bump();
        while self.eat(",") {}
        // `impl<'a> Row<'a>`
        if self.eat(">") {
            return Ok(());
        }
        let diag = Diag::new("P007", self.tokens[from].span, "only functions have type parameters: write the types here");
        Err(self.error(diag))
    }

    /// `name: Type` with commas or `;` between them, from the `{` on
    pub fn typed_fields(&mut self) -> P<Vec<(Name, TypeExpr)>> {
        let open = self.at;
        self.expect("{")?;
        let mut fields = vec![];
        while !self.is("}") {
            if self.is_name("pub") && !self.is_ahead(1, ":") {
                self.at += if self.is_ahead(1, "(") { 4 } else { 1 };
            }
            let name = self.field_name()?;
            if !self.is(":") {
                return Err(self.unexpected(&format!("`:` and the type of `{}`", name.text)));
            }
            self.bump();
            fields.push((name, self.type_()?));
            if !self.commas() && !self.eat(";") {
                break;
            }
        }
        self.close(open, "}", "`,`")?;
        Ok(fields)
    }

    fn structure(&mut self) -> P<()> {
        self.bump();
        let name = self.name("the name of the struct")?;
        self.no_type_params()?;
        if self.is("(") {
            let diag = Diag::new("P007", self.span(), "the fields of a struct need names: `struct A { x: Int }`");
            return Err(self.error(diag));
        }
        let fields = if self.is(";") { vec![] } else { self.typed_fields()? };
        self.program.structs.push(StructDecl { name, fields });
        Ok(())
    }

    fn enumeration(&mut self) -> P<()> {
        self.bump();
        let name = self.name("the name of the enum")?;
        self.no_type_params()?;
        if !self.is("{") {
            return Err(self.unexpected("`{`"));
        }
        let (variants, _) = self.list("}", |p| {
            let name = p.name("the name of a variant")?;
            if p.is("{") {
                let msg = format!("variants carry values without names: `{}(Int, Str)`, or one struct", name.text);
                let diag = Diag::new("P007", p.span(), msg);
                return Err(p.error(diag));
            }
            let types = if p.is("(") { p.list(")", |p| p.type_())?.0 } else { vec![] };
            Ok((name, types))
        })?;
        self.program.enums.push(EnumDecl { name, variants });
        Ok(())
    }

    /// `impl Row { fn big(self) -> Bool { ... } }`
    fn implementation(&mut self) -> P<()> {
        let start = self.bump().span;
        self.no_type_params()?;
        let from = self.span();
        let named = |p: &mut Self| {
            // `impl Add for &Vec2`
            while p.eat("&") {}
            let mut name = p.name("the name of a type")?;
            while p.eat("::") {
                name = p.name("the name of a type")?;
            }
            Ok(name)
        };
        let mut of = named(self)?;
        let operator = crate::habits::is_operator(&of.text);
        // `impl Mul<Float> for Vec2`, and not `impl Row<Int> {`
        let ends = |tok: &Tok| matches!(tok, Tok::Word("{") | Tok::End);
        let of_trait = self.is("<") && (0..).map(|n| self.peek(n)).take_while(|tok| !ends(tok)).any(|tok| tok == Tok::Word("for"));
        let right = if of_trait && self.eat("<") {
            let right = self.type_()?;
            self.expect(">")?;
            Some(right)
        } else {
            None
        };
        if self.is("for") {
            self.bump();
            let word = std::mem::replace(&mut of, named(self)?).text;
            if operator {
                return self.functions(of, start, right.as_ref());
            }
            let diag = crate::habits::no_trait(&word, &of, self.since(from));
            return Err(self.error(diag));
        }
        self.functions(of, start, None)
    }

    /// What stands in an `impl`. `impl Add for Vec2` is one like any other, as it can only mean that: `right` is the type in `Add<Float>`.
    fn functions(&mut self, of: Name, start: Span, right: Option<&TypeExpr>) -> P<()> {
        if let (Some(right), "Int" | "Float") = (right, crate::types::type_word(&of.text)) {
            if let TypeKind::Name(right, _) = &right.kind {
                let msg = format!("the type on the left decides, and a number has no functions of the program: write the number on the right, with a mul in an impl {right}");
                return Err(self.error(Diag::new("P007", of.span, msg)));
            }
        }
        self.no_type_params()?;
        let open = self.at;
        if !self.eat("{") {
            return Err(self.unexpected("`{`"));
        }
        let end = self.close.get(open).map_or(NONE, |i| *i).min(self.tokens.len() - 1);
        let outer = self.own.replace(of.text.clone());
        let output = self.output_of(end);
        let output = std::mem::replace(&mut self.output, output);
        self.at_place(Place::default(), |p| {
            while !p.is("}") && p.tok() != Tok::End {
                let at = p.at;
                if !p.eat(";") && p.member(&of).is_err() {
                    p.recover(at, end);
                }
            }
            Ok(())
        })?;
        self.own = outer;
        self.output = output;
        self.closed(self.tokens[open].span)?;
        let span = self.since(start);
        self.program.impls.push(ImplDecl { of, span });
        Ok(())
    }

    /// The type in `type Output = Vec2;` of the `impl` that begins here, which `Self::Output` stands for. Reads nothing.
    fn output_of(&mut self, end: usize) -> Option<TypeExpr> {
        let at = self.at;
        let found = (at..end).find(|i| {
            let tok = |n: usize| self.tokens.get(i + n).map(|t| t.tok);
            matches!((tok(0), tok(1), tok(2)), (Some(Tok::Name("type")), Some(Tok::Name("Output")), Some(Tok::Word("="))))
        })?;
        let errors = self.errors.len();
        self.at = found + 3;
        let ty = self.type_().ok();
        self.errors.truncate(errors);
        self.at = at;
        ty
    }

    /// One function of an `impl`
    fn member(&mut self, of: &Name) -> P<()> {
        if self.is_name("pub") {
            self.at += if self.is_ahead(1, "(") { 4 } else { 1 };
        }
        let span = self.span();
        let diag = match (self.tok(), self.peek(1)) {
            (Tok::Word("fn"), _) => return self.nest(|p| p.function(Some(of.clone()))),
            // `type Output = Vec2;` says what the result of the function says.
            (Tok::Name("type"), Tok::Name("Output")) if self.is_ahead(2, "=") => {
                self.at += 3;
                self.type_()?;
                self.expect(";")?;
                return Ok(());
            }
            (Tok::Word("const"), _) => Diag::new("P007", span, "a `const` stands outside of the `impl`, and is used by its name alone"),
            (Tok::Name("test"), Tok::Str(_)) => Diag::new("P009", span, "`test` stands outside of functions, blocks and `impl`"),
            (Tok::Name(word), Tok::Name(_)) if crate::habits::foreign_word(word).is_some() => {
                Diag::new("P007", span, crate::habits::foreign_word(word).unwrap_or_default())
            }
            _ => return Err(self.unexpected("`fn`")),
        };
        Err(self.error(diag))
    }

    /// `self`, `&self`, `&mut self`, `mut self` or `self: &Self`, when it stands here
    fn receiver(&mut self, of: Option<&Name>, first: bool) -> P<Option<(Name, TypeExpr, Mark)>> {
        let marks = (0..).take_while(|n| self.is_ahead(*n, "&") || self.is_ahead(*n, "mut")).count();
        if !matches!(self.peek(marks), Tok::Name("self")) {
            return Ok(None);
        }
        let mark = self.mark();
        self.at += marks;
        let span = self.span();
        let Some(of) = of else {
            let diag = Diag::new("P007", span, "`self` is a parameter in an `impl`: here write one with its type, as in `row: Row`");
            return Err(self.error(diag));
        };
        if !first {
            return Err(self.error(Diag::new("P001", span, "`self` is the first parameter")));
        }
        self.bump();
        let (ty, mark) =
            if self.eat(":") { self.param_type(mark)? } else { (TypeExpr { kind: TypeKind::Name(of.text.clone(), vec![]), span }, mark) };
        Ok(Some((Name { text: "self".into(), span }, ty, mark)))
    }

    /// The marks that stand here say this. Reads nothing.
    fn mark(&self) -> Mark {
        match (self.is("&"), self.is("mut")) {
            (true, _) if self.is_ahead(1, "mut") => Mark::Lent,
            (_, true) => Mark::Mut,
            _ => Mark::Plain,
        }
    }

    /// The type of a parameter. `before` was written in front of its name.
    fn param_type(&mut self, before: Mark) -> P<(TypeExpr, Mark)> {
        let mark = if self.mark() == Mark::Lent { Mark::Lent } else { before };
        Ok((self.type_()?, mark))
    }

    fn function(&mut self, of: Option<Name>) -> P<()> {
        let start = self.bump().span;
        let name = self.name("the name of the function")?;
        let outer = std::mem::take(&mut self.letters);
        self.letters = self.letters()?;
        if !self.is("(") {
            return Err(self.unexpected("`(`"));
        }
        let mut first = true;
        let mut defaults = vec![];
        let (params, _) = self.list(")", |p| {
            if let Some(receiver) = p.receiver(of.as_ref(), std::mem::take(&mut first))? {
                return Ok(receiver);
            }
            let mark = p.mark();
            while p.is("&") || p.is("mut") {
                p.bump();
            }
            let name = p.name("the name of a parameter")?;
            if !p.is(":") {
                return Err(p.unexpected(&format!("`:` and the type of `{}`", name.text)));
            }
            p.bump();
            let (ty, mark) = p.param_type(mark)?;
            if mark == Mark::Lent && (p.is("=") || !defaults.is_empty()) {
                let msg = "`{}` is changed, so each call gives it a place: it has no value, and stands before the parameters that have one";
                let diag = Diag::new("P007", name.span, msg.replace("{}", &name.text));
                return Err(p.error(diag));
            }
            if p.eat("=") {
                defaults.push(p.expr()?);
            } else if !defaults.is_empty() {
                return Err(p.unexpected(&format!("`=` and a value for `{}`, like the parameter before it", name.text)));
            }
            Ok((name, ty, mark))
        })?;
        let (params, marks) = params.into_iter().map(|(name, ty, mark)| ((name, ty), mark)).unzip();
        if self.is(":") {
            let diag = Diag::new("P001", self.span(), "expected `->` before the type of the result").fix(self.span(), " ->");
            return Err(self.error(diag));
        }
        let result = if self.eat("->") { Some(self.type_()?) } else { None };
        self.wheres()?;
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
        self.wheres()?;
        let body = self.block()?;
        let span = self.since(start);
        let letters = std::mem::replace(&mut self.letters, outer);
        self.program.funcs.push(FnDecl { of, name, letters, params, marks, defaults, result, requires, ensures, body, span });
        Ok(())
    }
}

/// The names of functions and enums, also of those inside of blocks
pub(crate) fn declared<'t, 'a: 't>(tokens: &'t [Token<'a>]) -> impl Iterator<Item = &'a str> + 't {
    tokens.windows(2).filter_map(|w| match (w[0].tok, w[1].tok) {
        (Tok::Word("fn" | "enum" | "struct"), Tok::Name(name)) => Some(name),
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
