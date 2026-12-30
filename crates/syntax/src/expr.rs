//! Expressions, by precedence climbing.
use crate::lexer::{Tok, Token};
use crate::parser::{Parser, Place, P};
use crate::types::type_word;
use tanda_core::ast::*;
use tanda_core::{Diag, Span};

const COMPARE: u8 = 3;

pub(crate) fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

pub(crate) fn name_expr(text: &str, span: Span) -> Expr {
    expr(ExprKind::Name(text.into()), span)
}

impl<'a> Parser<'a> {
    pub fn expr(&mut self) -> P<Expr> {
        self.nest(|p| {
            let left = p.unary()?;
            p.goes_on(left)
        })
    }

    /// The condition of an arm
    pub fn guard(&mut self) -> P<Expr> {
        self.at_place(Place { guard: true, ..Place::default() }, |p| p.expr())
    }

    /// `x => x + 1` and `(a, b) => a + b`, as in TypeScript and C#
    fn is_arrow(&self) -> bool {
        let after = if self.is("(") { self.close[self.at].saturating_add(1) } else { self.at + 1 };
        !self.place.guard && self.tokens.get(after).is_some_and(|t| t.tok == Tok::Word("=>"))
    }

    fn arrow(&mut self) -> P<Expr> {
        let span = self.span();
        let param = |p: &mut Self| Ok((p.at_place(Place::default(), |p| p.param())?, if p.eat(":") { Some(p.type_()?) } else { None }));
        let params = if self.is("(") { self.list(")", param)?.0 } else { vec![param(self)?] };
        self.expect("=>")?;
        let body = Box::new(self.expr()?);
        Ok(expr(ExprKind::Lambda { params, body }, self.since(span)))
    }

    /// The condition or value before a block
    pub fn head(&mut self) -> P<Expr> {
        self.at_place(Place { head: true, ..Place::default() }, |p| p.expr())
    }

    /// As a statement or the body of an arm: `if`, `match` and blocks end at their `}`, and what follows begins something new.
    pub fn stmt_expr(&mut self) -> P<Expr> {
        if !matches!(self.tok(), Tok::Word("if" | "match" | "while" | "for" | "loop" | "try" | "{") | Tok::Label(_)) {
            return self.expr();
        }
        self.nest(|p| {
            let e = p.primary()?;
            let data = matches!(e.kind, ExprKind::Map(_) | ExprKind::Record { .. });
            let more =
                matches!(p.tok(), Tok::Word("." | "?" | "+" | "/" | "%" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | ".." | "..="))
                    || matches!(p.tok(), Tok::Name("and" | "or"));
            if !data && !more {
                return Ok(e);
            }
            let e = p.postfix(e)?;
            p.goes_on(e)
        })
    }

    /// Everything that may follow an operand, down to the assignment
    fn goes_on(&mut self, left: Expr) -> P<Expr> {
        let left = self.binary(left, 1)?;
        let left = self.otherwise(left)?;
        match self.tok() {
            Tok::Word(".." | "..=" | "=" | "+=" | "-=" | "*=" | "/=" | "%=") => self.assign(left),
            _ => Ok(left),
        }
    }

    /// `a ?? b ?? c`: the first one that has a value. Each side reaches as far as `||`.
    fn otherwise(&mut self, left: Expr) -> P<Expr> {
        if !self.is_else() {
            return Ok(left);
        }
        self.at += 2;
        let right = self.nest(|p| {
            let right = p.unary()?;
            let right = p.binary(right, 1)?;
            p.otherwise(right)
        })?;
        self.wrapped()?;
        let span = left.span.to(right.span);
        Ok(expr(ExprKind::Else(Box::new(left), Box::new(right)), span))
    }

    /// Two `?` that belong together, and a value after them. In `x??.len()` each of them takes out a value.
    fn is_else(&self) -> bool {
        let (first, second, next) = (self.token(), self.ahead(1), self.peek(2));
        let pair = first.tok == Tok::Word("?") && second.tok == Tok::Word("?") && first.span.end == second.span.start;
        let apart = self.before().is_some_and(|t| t.span.end < first.span.start);
        let unclear = matches!(next, Tok::Word("-" | "(" | "[" | "*" | "&" | "&&" | "|" | "||"));
        pair && starts_expr(next) && (apart || !unclear)
    }

    fn assign(&mut self, mut left: Expr) -> P<Expr> {
        if self.is("..") || self.is("..=") {
            left = self.range(left)?;
        }
        let op = match self.tok() {
            Tok::Word("=") => None,
            Tok::Word("+=") => Some(BinOp::Add),
            Tok::Word("-=") => Some(BinOp::Sub),
            Tok::Word("*=") => Some(BinOp::Mul),
            Tok::Word("/=") => Some(BinOp::Div),
            Tok::Word("%=") => Some(BinOp::Rem),
            _ => return Ok(left),
        };
        if self.place.head && op.is_none() {
            // `if Some(x) = y`: the `let` was forgotten.
            let i = self.tokens.partition_point(|t| t.span.start < left.span.start);
            let first = i > 0 && matches!(self.tokens[i - 1].tok, Tok::Word("if" | "while"));
            if first && takes_apart(&left) {
                let span = self.span();
                self.bump();
                let value = self.expr()?;
                let diag = Diag::new("P001", span, "expected `let` before a pattern, or `==` to compare");
                let one = !matches!(value.kind, ExprKind::Binary(BinOp::And | BinOp::Or, ..));
                let start = Span { start: left.span.start, end: left.span.start };
                return Err(self.error(if one { diag.fix(start, "let ") } else { diag }));
            }
            let diag = Diag::new("P001", self.span(), "expected `==` to compare, found `=`").fix(self.span(), "==");
            return Err(self.error(diag));
        }
        let unpacks = matches!(left.kind, ExprKind::Tuple(_)) || matches!(&left.kind, ExprKind::Name(n) if n == "_");
        if op.is_none() && unpacks {
            self.bump();
            let value = self.expr()?;
            return self.unpack(left, value);
        }
        self.assignable(&left)?;
        self.bump();
        let value = self.expr()?;
        let span = left.span.to(value.span);
        Ok(expr(ExprKind::Assign { op, place: Box::new(left), value: Box::new(value) }, span))
    }

    pub fn assignable(&mut self, place: &Expr) -> P<()> {
        let mut at = place;
        loop {
            at = match &at.kind {
                ExprKind::Name(_) => return Ok(()),
                ExprKind::Field(inner, _) | ExprKind::TupleField(inner, _) | ExprKind::Index(inner, _) => inner,
                _ => {
                    let text = &self.src[place.span.start as usize..place.span.end as usize];
                    let msg = match text.contains(".entry(") {
                        true => "there is no `entry` here, use `m[k] = m.get(k).or(0) + 1`",
                        false => "this cannot be assigned, expected a variable, a field or `xs[i]`",
                    };
                    return Err(self.error(Diag::new("P008", place.span, msg)));
                }
            };
        }
    }

    /// The end of a range whose start was read: `..5`, `..=5`, and in an index also just `..`
    fn range(&mut self, from: Expr) -> P<Expr> {
        let inclusive = self.is("..=");
        self.bump();
        let to = if self.place.index && self.is("]") { expr(ExprKind::Int(i64::MAX), self.gap()) } else { self.operand(1)? };
        let span = Span { start: from.span.start, end: self.end() };
        Ok(expr(ExprKind::Range { from: Box::new(from), to: Box::new(to), inclusive }, span))
    }

    fn operator(&self) -> Option<(BinOp, u8)> {
        Some(match self.tok() {
            Tok::Word("||") | Tok::Name("or") => (BinOp::Or, 1),
            Tok::Word("&&") | Tok::Name("and") => (BinOp::And, 2),
            Tok::Word("==") => (BinOp::Eq, COMPARE),
            Tok::Word("!=") => (BinOp::Ne, COMPARE),
            Tok::Word("<") => (BinOp::Lt, COMPARE),
            Tok::Word("<=") => (BinOp::Le, COMPARE),
            Tok::Word(">") => (BinOp::Gt, COMPARE),
            Tok::Word(">=") => (BinOp::Ge, COMPARE),
            Tok::Word("+") => (BinOp::Add, 4),
            Tok::Word("-") => (BinOp::Sub, 4),
            Tok::Word("*") => (BinOp::Mul, 5),
            Tok::Word("/") => (BinOp::Div, 5),
            Tok::Word("%") => (BinOp::Rem, 5),
            _ => return None,
        })
    }

    /// `left` and the operators after it that bind at least as strong as `min`
    fn binary(&mut self, mut left: Expr, min: u8) -> P<Expr> {
        while let Some((op, strength)) = self.operator().filter(|(_, s)| *s >= min) {
            left = self.joined(left, op, strength)?;
        }
        Ok(left)
    }

    fn joined(&mut self, left: Expr, op: BinOp, strength: u8) -> P<Expr> {
        let sign = self.bump().span;
        let right = self.operand(strength + 1)?;
        self.wrapped()?;
        if strength == COMPARE && self.operator().is_some_and(|(_, s)| s == COMPARE) {
            return Err(self.chained(op, sign, &left));
        }
        let span = left.span.to(right.span);
        Ok(expr(ExprKind::Binary(op, Box::new(left), Box::new(right)), span))
    }

    /// What stands after an operator, with everything in it that binds at least as strong as `min`
    fn operand(&mut self, min: u8) -> P<Expr> {
        self.nest(|p| {
            let left = p.unary()?;
            p.binary(left, min)
        })
    }

    // In a debug build every function keeps room for all of its branches, so the functions that call themselves again and again
    // only choose, and leave the work to others.

    pub fn unary(&mut self) -> P<Expr> {
        match self.tok() {
            Tok::Word("-") => self.minus(),
            Tok::Word("!") => self.not(false),
            // As in Python, `not a == b` is `not (a == b)`.
            Tok::Name("not") if starts_expr(self.peek(1)) => self.not(true),
            // Marks of Rust that mean nothing here
            Tok::Word("&" | "&&" | "*" | "**") => {
                self.bump();
                self.eat("mut");
                self.nest(Self::unary)
            }
            _ => {
                let e = self.primary()?;
                self.postfix(e)
            }
        }
    }

    fn minus(&mut self) -> P<Expr> {
        let start = self.bump().span;
        // The smallest Int has no positive twin.
        if self.tok() == Tok::Int(1 << 63) && !matches!(self.peek(1), Tok::Word("." | "?")) {
            self.bump();
            return Ok(expr(ExprKind::Int(i64::MIN), self.since(start)));
        }
        let e = Box::new(self.nest(Self::unary)?);
        Ok(expr(ExprKind::Unary(UnOp::Neg, e), self.since(start)))
    }

    fn not(&mut self, whole: bool) -> P<Expr> {
        let start = self.bump().span;
        let e = Box::new(if whole { self.operand(COMPARE)? } else { self.nest(Self::unary)? });
        Ok(expr(ExprKind::Unary(UnOp::Not, e), self.since(start)))
    }

    pub fn starts_expr(&self) -> bool {
        starts_expr(self.tok())
    }

    /// A `(` or `[` on a line of its own begins something new, so that a forgotten `;` before it does no harm.
    fn postfix(&mut self, mut e: Expr) -> P<Expr> {
        while let Tok::Word(word @ ("?" | "(" | "[" | ".")) = self.tok() {
            if matches!(word, "(" | "[") && self.token().nl || self.is_else() {
                break;
            }
            e = match word {
                "." => self.dot(e)?,
                "[" => self.indexed(e)?,
                "(" => self.called(e)?,
                _ => {
                    self.bump();
                    self.around(e, ExprKind::Propagate)
                }
            };
            self.wrapped()?;
        }
        Ok(e)
    }

    fn around(&self, e: Expr, kind: impl FnOnce(Box<Expr>) -> ExprKind) -> Expr {
        let span = e.span;
        expr(kind(Box::new(e)), self.since(span))
    }

    fn called(&mut self, func: Expr) -> P<Expr> {
        let args = self.args()?;
        Ok(self.around(func, |func| ExprKind::Call { func, types: vec![], args }))
    }

    fn indexed(&mut self, e: Expr) -> P<Expr> {
        let key = Box::new(self.index()?);
        Ok(self.around(e, |e| ExprKind::Index(e, key)))
    }

    /// A field or a method
    fn dot(&mut self, e: Expr) -> P<Expr> {
        self.bump();
        let name = match self.tok() {
            Tok::Int(n) if u32::try_from(n).is_ok() => {
                self.bump();
                return Ok(self.around(e, |e| ExprKind::TupleField(e, n as u32)));
            }
            // A word of the language in the next line begins something else: `a.` was not finished.
            Tok::Word(_) if self.token().nl => return Err(self.unexpected("a field or a method")),
            Tok::Name(_) | Tok::Word(_) => self.field_name()?,
            _ => return Err(self.unexpected("a field or a method")),
        };
        let types = if self.is("::") && self.is_ahead(1, "<") { self.type_args()? } else { vec![] };
        if self.is("(") {
            let args = self.args()?;
            let start = e.span;
            let kind = self.method(e, name, types, args);
            return Ok(expr(kind, self.since(start)));
        }
        if !types.is_empty() {
            return Err(self.unexpected("`(`"));
        }
        Ok(self.around(e, |e| ExprKind::Field(e, name)))
    }

    pub fn args(&mut self) -> P<Vec<Expr>> {
        Ok(self.list(")", |p| p.arg())?.0)
    }

    /// `size: 2`, or `size = 2` as in Python
    fn arg(&mut self) -> P<Expr> {
        if !matches!((self.tok(), self.peek(1)), (Tok::Name(_), Tok::Word(":" | "="))) {
            return self.expr();
        }
        let name = self.name("a name")?;
        self.bump();
        let value = self.expr()?;
        let span = name.span.to(value.span);
        Ok(expr(ExprKind::Named(name, Box::new(value)), span))
    }

    /// `[i]`, `[1..3]`, `[2..]`, `[..2]`, and `[1:3]` as in Python
    fn index(&mut self) -> P<Expr> {
        let open = self.at;
        self.bump();
        self.at_place(Place { index: true, ..Place::default() }, |p| {
            let opens = |p: &Self| p.is("..") || p.is("..=") || p.is(":");
            let mut key = if opens(p) { expr(ExprKind::Int(0), p.gap()) } else { p.expr()? };
            if opens(p) {
                key = p.range(key)?;
            }
            p.close(open, "]", "")?;
            Ok(key)
        })
    }

    pub fn primary(&mut self) -> P<Expr> {
        match self.tok() {
            Tok::Open => self.interp(None),
            Tok::Name(_) | Tok::Word("(") if self.is_arrow() => self.arrow(),
            Tok::Name(name) => self.named(name),
            Tok::Label(_) => self.labelled(),
            Tok::Word("break" | "continue") => self.leave(),
            Tok::Word("(") => self.paren(),
            Tok::Word("[") => self.array(),
            Tok::Word("{") => self.brace(),
            Tok::Word("|" | "||") => self.lambda(),
            Tok::Word("if") => self.if_(),
            Tok::Word("match") => self.match_(),
            Tok::Word("while") => self.while_(),
            Tok::Word("for") => self.for_(),
            Tok::Word("loop" | "try") => self.loop_or_try(),
            Tok::Word("return") => self.return_(),
            Tok::Word("assert") => self.assert(),
            _ => self.literal(),
        }
    }

    fn literal(&mut self) -> P<Expr> {
        let span = self.span();
        let kind = match self.tok() {
            Tok::Int(n) => match i64::try_from(n) {
                Ok(n) => ExprKind::Int(n),
                Err(_) => {
                    let diag = Diag::new("P005", span, "this number does not fit in 64 bits with sign");
                    return Err(self.error(diag));
                }
            },
            Tok::Float(x) => ExprKind::Float(x),
            Tok::Str(at) => ExprKind::Str(self.text(at)),
            Tok::Word("true") => ExprKind::Bool(true),
            Tok::Word("false") => ExprKind::Bool(false),

            _ => return Err(self.unexpected("a value")),
        };
        self.bump();
        Ok(expr(kind, span))
    }

    fn array(&mut self) -> P<Expr> {
        let span = self.span();
        let items = self.items("]")?;
        Ok(expr(items, self.since(span)))
    }

    fn while_(&mut self) -> P<Expr> {
        let span = self.bump().span;
        let Choice { pat, value, more } = self.choice("while let")?;
        let body = self.block()?;
        let kind = match (pat, more) {
            (Some(pat), None) => ExprKind::WhileLet { pat, value, body },
            // `loop { match value { pat if more => body, _ => break } }`
            (Some(pat), more) => {
                let at = self.gap();
                let whole = self.since(span);
                let leaves = expr(ExprKind::Break(None, None), at);
                let turn = with_more(pat, value, more, body, leaves);
                ExprKind::Loop(Block { stmts: vec![], tail: Some(Box::new(expr(turn, whole))), span: whole })
            }
            (None, _) => ExprKind::While { cond: value, body },
        };
        Ok(expr(kind, self.since(span)))
    }

    /// What stands after `if` or `while`: a condition, or `let`, a pattern and a value, and more conditions after `&&`
    pub fn choice(&mut self, words: &str) -> P<Choice> {
        if self.has_chain() {
            return self.nest(|p| p.chain(words));
        }
        if !self.eat("let") {
            return Ok(Choice { pat: None, value: Box::new(self.head()?), more: None });
        }
        self.chosen(words)
    }

    /// The rest of `choice`, after `let`
    #[inline(never)]
    fn chosen(&mut self, words: &str) -> P<Choice> {
        let pat = self.at_place(Place::default(), |p| p.pattern())?;
        if !self.is("=") {
            return Err(self.unexpected("`=` and a value"));
        }
        self.bump();
        let head = Place { head: true, ..Place::default() };
        let value = Box::new(self.looked_at()?);
        let more = if self.also() { Some(self.at_place(head, |p| p.operand(2))?) } else { None };
        self.only_and(words)?;
        Ok(Choice { pat: Some(pat), value, more })
    }

    /// Takes the `&&` between two conditions.
    fn also(&mut self) -> bool {
        let found = self.is("&&") || self.is_name("and");
        if found {
            self.bump();
        }
        found
    }

    fn only_and(&mut self, words: &str) -> P<()> {
        if let Some((BinOp::Or, _)) = self.operator() {
            let msg = format!("`{words}` goes on with `&&` only: put the others in parentheses, or in an `if` inside of it");
            return Err(self.error(Diag::new("P007", self.span(), msg)));
        }
        Ok(())
    }

    /// Is there a `let` after an `&&`, before the block begins?
    fn has_chain(&self) -> bool {
        let mut at = self.at;
        while let Some(token) = self.tokens.get(at) {
            let joined = at > self.at && matches!(self.tokens[at - 1].tok, Tok::Word("&&") | Tok::Name("and"));
            match token.tok {
                Tok::Word("let") if joined => return true,
                Tok::Word("{" | ";") | Tok::End => return false,
                _ if self.close[at] < self.tokens.len() => at = self.close[at] + 1,
                _ => at += 1,
            }
        }
        false
    }

    /// The value after `let x =` in a head
    fn looked_at(&mut self) -> P<Expr> {
        self.at_place(Place { head: true, ..Place::default() }, |p| {
            let value = p.operand(COMPARE)?;
            if p.is("..") || p.is("..=") {
                return p.range(value);
            }
            p.otherwise(value)
        })
    }

    /// `a && let Some(x) = f() && let Some(y) = g(x)` is one value that is there when all of them hold. It has the names:
    /// `Some((x, y))` out of `if a { match f() { Some(x) => match g(x) { Some(y) => Some((x, y)), _ => None }, _ => None } } else { None }`.
    fn chain(&mut self, words: &str) -> P<Choice> {
        let head = Place { head: true, ..Place::default() };
        let mut all: Vec<(Option<Pat>, Expr)> = vec![];
        let start = self.span();
        loop {
            if self.eat("let") {
                let pat = self.at_place(Place::default(), |p| p.pattern())?;
                self.expect("=")?;
                all.push((Some(pat), self.looked_at()?));
            } else {
                all.push((None, self.at_place(head, |p| p.operand(COMPARE))?));
            }
            if !self.also() {
                break;
            }
        }
        self.only_and(words)?;
        let span = self.since(start);
        let names = crate::habits::names_of_all(all.iter().filter_map(|(pat, _)| pat.as_ref()), span);
        let none = || expr(ExprKind::Name("None".into()), Span { start: span.end, end: span.end });
        let args = vec![crate::habits::as_value(&names)];
        let mut whole = expr(ExprKind::Call { func: Box::new(name_expr("Some", span)), types: vec![], args }, span);
        for (pat, value) in all.into_iter().rev() {
            let at = value.span;
            let kind = match pat {
                Some(pat) => {
                    let found = Arm { pat, guard: None, body: whole };
                    let other = Arm { pat: Pat { kind: PatKind::Any, span: at }, guard: None, body: none() };
                    ExprKind::Match { value: Box::new(value), arms: vec![found, other] }
                }
                None => {
                    let then = Block { stmts: vec![], tail: Some(Box::new(whole)), span: at };
                    ExprKind::If { cond: Box::new(value), then, other: Some(Box::new(none())) }
                }
            };
            whole = expr(kind, span);
        }
        let pat = PatKind::Variant { of: None, name: Name { text: "Some".into(), span }, args: vec![names] };
        Ok(Choice { pat: Some(Pat { kind: pat, span }), value: Box::new(whole), more: None })
    }

    /// `'out: for x in xs { }`
    fn labelled(&mut self) -> P<Expr> {
        let span = self.span();
        let Some(name) = self.label() else { return Err(self.unexpected("a value")) };
        self.expect(":")?;
        if !matches!(self.tok(), Tok::Word("for" | "while" | "loop")) {
            let msg = "only `for`, `while` and `loop` have a label";
            return Err(self.error(Diag::new("P007", self.since(span), msg)));
        }
        let inner = Box::new(self.nest(Self::primary)?);
        Ok(expr(ExprKind::Label(name, inner), self.since(span)))
    }

    fn label(&mut self) -> Option<Name> {
        let Tok::Label(text) = self.tok() else { return None };
        Some(Name { text: text.into(), span: self.bump().span })
    }

    /// `break` and `continue`, with the label of the loop that they mean and the value for a `loop`
    fn leave(&mut self) -> P<Expr> {
        let word = self.bump();
        // A label with `:` begins a loop.
        let label = if self.token().nl || self.is_ahead(1, ":") { None } else { self.label() };
        if word.tok == Tok::Word("continue") {
            return Ok(expr(ExprKind::Continue(label), self.since(word.span)));
        }
        // In the head of a loop a `{` begins its block.
        let gives = self.starts_expr() && !self.token().nl && !(self.place.head && self.is("{"));
        let value = if gives { Some(Box::new(self.expr()?)) } else { None };
        Ok(expr(ExprKind::Break(label, value), self.since(word.span)))
    }

    fn loop_or_try(&mut self) -> P<Expr> {
        let looped = self.is("loop");
        let span = self.bump().span;
        let body = self.block()?;
        Ok(expr(if looped { ExprKind::Loop(body) } else { ExprKind::Try(body) }, self.since(span)))
    }

    fn return_(&mut self) -> P<Expr> {
        let span = self.bump().span;
        let value = if self.starts_expr() { Some(Box::new(self.expr()?)) } else { None };
        Ok(expr(ExprKind::Return(value), self.since(span)))
    }

    fn named(&mut self, name: &'a str) -> P<Expr> {
        let span = self.span();
        match (name, self.peek(1)) {
            // `new Account("Ana")` of other languages, for a class of the program only
            ("new", Tok::Name(of)) if self.is_class(of) && !self.ahead(1).nl => {
                self.bump();
                return self.named(of);
            }
            ("True" | "False", _) => {
                self.bump();
                return Ok(expr(ExprKind::Bool(name == "True"), span));
            }
            ("move", Tok::Word("|" | "||")) => {
                self.bump();
                return self.lambda();
            }
            (_, Tok::Word("!")) if self.is_macro() && matches!(self.peek(2), Tok::Word("(" | "[" | "{")) => return self.macro_(name),
            (_, Tok::Word("::")) => return self.path(),
            (_, Tok::Word("{")) if !self.place.head => {
                let ty = self.name("a name")?;
                let ty = self.this_name(ty);
                let kind = self.record(Some(ty))?;
                return Ok(expr(kind, self.since(span)));
            }
            _ => {}
        }
        self.bump();
        Ok(name_expr(name, span))
    }

    /// The name of the type for `Self`
    pub fn this_name(&self, name: Name) -> Name {
        match &self.this {
            Some(TypeExpr { kind: TypeKind::Name(this, _), .. }) if name.text == "Self" => Name { text: this.clone(), ..name },
            _ => name,
        }
    }

    /// `Shape::Circle`, `Vec::new()`, `first::<Int>(xs)`
    fn path(&mut self) -> P<Expr> {
        let span = self.span();
        let mut names = vec![self.name("a name")?];
        let mut types = vec![];
        while self.is("::") {
            if self.is_ahead(1, "<") {
                types = self.type_args()?;
            } else {
                self.bump();
                names.push(self.name("a name after `::`")?);
            }
        }
        // `std::cmp::max` is `max`, `fs::write` is `write`, and `std::collections::HashMap::new` is `HashMap::new`.
        let last = names.remove(names.len() - 1);
        let of = names.pop().filter(|n| {
            let module = n.text.starts_with(|c: char| c.is_lowercase()) && type_word(&n.text) == n.text;
            !module || self.declared.contains(&n.text[..])
        });
        let func = match of.map(|of| self.this_name(of)) {
            None => expr(ExprKind::Name(last.text), last.span),
            Some(of) => {
                if let Some(e) = self.nest(|p| p.known_path(span, &of.text, &last.text))? {
                    return Ok(e);
                }
                let span = of.span.to(last.span);
                expr(ExprKind::Path(of, last), span)
            }
        };
        if types.is_empty() {
            return Ok(func);
        }
        if !self.is("(") {
            return Err(self.unexpected("`(`"));
        }
        let args = self.args()?;
        Ok(expr(ExprKind::Call { func: Box::new(func), types, args }, self.since(span)))
    }

    fn paren(&mut self) -> P<Expr> {
        let span = self.span();
        let (mut items, comma) = self.list(")", |p| p.expr())?;
        let span = self.since(span);
        Ok(match items.len() {
            0 => expr(ExprKind::Unit, span),
            1 if !comma => expr(items.remove(0).kind, span),
            _ => expr(ExprKind::Tuple(items), span),
        })
    }

    /// `[a, b]`, and `[0; n]` as in Rust
    pub fn items(&mut self, word: &'static str) -> P<ExprKind> {
        let open = self.at;
        self.bump();
        self.at_place(Place::default(), |p| {
            // Lists that are finished: `[..xs, 1, ..ys]` is `xs + [1] + ys`.
            let mut parts: Vec<Expr> = vec![];
            let mut items = vec![];
            let mut from = p.span();
            while !p.is(word) {
                if p.eat("..") || p.eat("...") {
                    if !items.is_empty() {
                        parts.push(expr(ExprKind::List(std::mem::take(&mut items)), p.since(from)));
                    }
                    parts.push(p.expr()?);
                    let more = p.commas();
                    from = p.span();
                    if !more {
                        break;
                    }
                    continue;
                }
                items.push(p.expr()?);
                if items.len() == 1 && p.eat(";") {
                    let count = p.expr()?;
                    p.close(open, word, "")?;
                    return Ok(crate::habits::repeated(items.remove(0), count));
                }
                if !p.commas() {
                    break;
                }
            }
            p.close(open, word, "`,`")?;
            if parts.is_empty() {
                return Ok(ExprKind::List(items));
            }
            if !items.is_empty() || parts.len() == 1 {
                parts.push(expr(ExprKind::List(items), p.since(from)));
            }
            let mut parts = parts.into_iter();
            let first = parts.next().map_or(ExprKind::List(vec![]), |e| e.kind);
            Ok(parts.fold(first, |all, part| {
                let span = p.since(from);
                ExprKind::Binary(BinOp::Add, Box::new(expr(all, span)), Box::new(part))
            }))
        })
    }

    /// A block, a record or a map
    fn brace(&mut self) -> P<Expr> {
        let (open, span) = (self.at, self.span());
        let next = self.peek(1);
        let named = matches!(next, Tok::Name(_)) || matches!(next, Tok::Word(w) if w.starts_with(char::is_alphabetic));
        let literal = matches!(next, Tok::Word("true" | "false") | Tok::Name("True" | "False"));
        let kind = if next == Tok::Word(":") && self.is_ahead(2, "}") {
            self.at += 3;
            ExprKind::Map(vec![])
        } else if next == Tok::Word("}") && self.after_value_sign() {
            self.at += 2;
            ExprKind::Map(vec![])
        } else if next == Tok::Word("..") || (named && !literal && (self.is_ahead(2, ":") || self.is_ahead(2, ","))) {
            self.record(None)?
        } else if literal || matches!(next, Tok::Str(_) | Tok::Open | Tok::Int(_) | Tok::Float(_) | Tok::Word("(" | "-")) {
            self.bump();
            let first = self.at_place(Place::default(), |p| p.expr())?;
            if self.is(":") {
                self.map(open, first)?
            } else if self.is(",") {
                let diag = Diag::new("P001", self.span(), "expected `:` and a value for this key. A list is written `[a, b]`");
                return Err(self.error(diag));
            } else {
                ExprKind::Block(self.body(Some(open), Some(first))?)
            }
        } else {
            ExprKind::Block(self.block()?)
        };
        Ok(expr(kind, self.since(span)))
    }

    /// Here a value is needed, so that `{}` can only be an empty map: `let m = {}`, `f({})`, `{"a": {}}`
    fn after_value_sign(&self) -> bool {
        matches!(self.before().map(|t| t.tok), Some(Tok::Word("=" | "+=" | "==" | "!=" | "(" | "[" | "," | ":")))
    }

    /// The rest of a map whose first key was read
    fn map(&mut self, open: usize, first: Expr) -> P<ExprKind> {
        self.at_place(Place::default(), |p| {
            let (mut pairs, mut key) = (vec![], first);
            loop {
                if !p.is(":") {
                    return Err(p.unexpected("`:` and a value"));
                }
                p.bump();
                pairs.push((key, p.expr()?));
                if !p.commas() || p.is("}") {
                    break;
                }
                key = p.expr()?;
            }
            p.close(open, "}", "`,`")?;
            Ok(ExprKind::Map(pairs))
        })
    }

    /// `{name: "a", size, ..base}`, from its `{` on
    fn record(&mut self, ty: Option<Name>) -> P<ExprKind> {
        let open = self.at;
        self.bump();
        self.at_place(Place::default(), |p| {
            let (mut fields, mut base) = (vec![], None);
            while !p.is("}") {
                if p.is("..") && base.is_none() {
                    p.bump();
                    base = Some(Box::new(p.expr()?));
                } else {
                    let short = matches!(p.tok(), Tok::Name(_));
                    let name = p.field_name()?;
                    let value = if p.eat(":") {
                        p.expr()?
                    } else if p.is("=") {
                        let diag = Diag::new("P001", p.span(), "expected `:` after the name of a field").fix(p.span(), ":");
                        return Err(p.error(diag));
                    } else if short {
                        name_expr(&name.text, name.span)
                    } else {
                        return Err(p.unexpected("`:`"));
                    };
                    fields.push((name, value));
                }
                if !p.commas() {
                    break;
                }
            }
            p.close(open, "}", "`,`")?;
            Ok(ExprKind::Record { ty, fields, base })
        })
    }

    /// `|x, y: Int| x + y`. It reaches as far right as it can.
    fn lambda(&mut self) -> P<Expr> {
        let span = self.span();
        let mut params = vec![];
        if !self.eat("||") {
            self.bump();
            while !self.is("|") {
                let pat = self.at_place(Place::default(), |p| p.param())?;
                let ty = if self.eat(":") { Some(self.type_()?) } else { None };
                params.push((pat, ty));
                if !self.commas() {
                    break;
                }
            }
            if !self.eat("|") {
                return Err(self.unexpected("`,` or `|`"));
            }
        }
        let body = if self.eat("->") {
            let ty = self.type_()?;
            let body = self.block()?;
            let span = body.span;
            crate::habits::with_type(expr(ExprKind::Block(body), span), ty)
        } else {
            self.expr()?
        };
        Ok(expr(ExprKind::Lambda { params, body: Box::new(body) }, self.since(span)))
    }

    fn if_(&mut self) -> P<Expr> {
        let span = self.bump().span;
        // The condition can be an `if` again, so what comes after it has a function of its own: the stack is for the levels.
        let choice = self.choice("if let")?;
        self.if_after(span, choice)
    }

    #[inline(never)]
    fn if_after(&mut self, span: Span, choice: Choice) -> P<Expr> {
        let Choice { pat, value, more } = choice;
        let then = self.block()?;
        if self.is(";") && self.is_ahead(1, "else") {
            self.bump();
        }
        let other = if self.eat("else") {
            Some(Box::new(if self.is("if") {
                self.nest(|p| p.if_())?
            } else {
                let block = self.block()?;
                let span = block.span;
                expr(ExprKind::Block(block), span)
            }))
        } else if let Tok::Name("elif" | "elseif" | "elsif") = self.tok() {
            let diag = Diag::new("P007", self.span(), "expected `else if`").fix(self.span(), "else if");
            return Err(self.error(diag));
        } else {
            None
        };
        let kind = match pat {
            Some(pat) if more.is_some() => {
                let other = other.map_or_else(|| expr(ExprKind::Unit, self.gap()), |e| *e);
                with_more(pat, value, more, then, other)
            }
            Some(pat) => ExprKind::IfLet { pat, value, then, other },
            None => ExprKind::If { cond: value, then, other },
        };
        Ok(expr(kind, self.since(span)))
    }

    fn for_(&mut self) -> P<Expr> {
        let span = self.bump().span;
        let (pat, iter) = self.for_head()?;
        let body = self.block()?;
        Ok(expr(ExprKind::For { pat, iter: Box::new(iter), body }, self.since(span)))
    }

    /// `x in xs`
    pub fn for_head(&mut self) -> P<(Pat, Expr)> {
        let mut pat = self.at_place(Place::default(), |p| p.pattern())?;
        // `for k, v in m` as in Python
        if self.is(",") {
            let mut pats = vec![pat];
            while self.commas() && !self.is("in") {
                pats.push(self.at_place(Place::default(), |p| p.pattern())?);
            }
            let span = pats[0].span.to(self.before().map_or(self.span(), |t| t.span));
            pat = Pat { kind: PatKind::Tuple(pats), span };
        }
        self.expect("in")?;
        Ok((pat, self.head()?))
    }

    fn match_(&mut self) -> P<Expr> {
        let span = self.bump().span;
        let value = Box::new(self.head()?);
        let open = self.opened()?;
        let mut arms = vec![];
        while !self.is("}") {
            let pat = self.at_place(Place::default(), |p| p.pattern())?;
            let guard = if self.eat("if") { Some(self.guard()?) } else { None };
            if !self.is("=>") {
                return Err(self.unexpected("`=>`"));
            }
            self.bump();
            let body = self.at_place(Place { arm: true, ..Place::default() }, |p| p.stmt_expr())?;
            arms.push(Arm { pat, guard, body });
            let closed = matches!(self.before(), Some(Token { tok: Tok::Word("}"), .. }));
            if !self.commas() && !self.eat(";") && !closed && !self.token().nl {
                break;
            }
        }
        self.close(open, "}", "`,`")?;
        Ok(expr(ExprKind::Match { value, arms }, self.since(span)))
    }

    /// Is this name written together with the `!` behind it? `assert !(x)` asserts that `x` is false, `print !(x)` is no `print!(x)`, and in
    /// the next line a `!` begins another statement.
    fn is_macro(&self) -> bool {
        self.is_ahead(1, "!") && self.ahead(1).span.start == self.span().end
    }

    /// `assert x > 0, "message"`, with or without parentheses
    fn assert(&mut self) -> P<Expr> {
        if self.is_macro() {
            return self.macro_("assert");
        }
        let span = self.bump().span;
        let mut cond = self.expr()?;
        let mut msg = None;
        match cond.kind {
            ExprKind::Tuple(mut items) if items.len() == 2 => {
                msg = items.pop().map(Box::new);
                cond = items.remove(0);
            }
            kind => cond.kind = kind,
        }
        // In an arm the comma may also begin the next arm.
        let next = matches!(self.peek(2), Tok::Word("=>" | "|" | "if"));
        let text = matches!(self.peek(1), Tok::Str(_) | Tok::Open);
        let more = if self.place.arm { text && !next } else { starts_expr(self.peek(1)) };
        if msg.is_none() && self.is(",") && more {
            self.bump();
            msg = Some(Box::new(self.expr()?));
        }
        Ok(expr(ExprKind::Assert { cond: Box::new(cond), msg }, self.since(span)))
    }
}

/// What `if let` and `while let` have before their block
pub struct Choice {
    pub pat: Option<Pat>,
    pub value: Box<Expr>,
    /// After the `&&`
    pub more: Option<Expr>,
}

/// `if let pat = value && more { then } else { other }`
pub fn with_more(pat: Pat, value: Box<Expr>, more: Option<Expr>, then: Block, other: Expr) -> ExprKind {
    let span = then.span;
    let any = Pat { kind: PatKind::Any, span: other.span };
    let found = Arm { pat, guard: more, body: expr(ExprKind::Block(then), span) };
    ExprKind::Match { value, arms: vec![found, Arm { pat: any, guard: None, body: other }] }
}

/// `Some(x)` or `Shape::Circle(r)` where every part can be a pattern too
fn takes_apart(e: &Expr) -> bool {
    fn part(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Name(_) | ExprKind::Int(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Path(..) => true,
            ExprKind::Tuple(items) => items.iter().all(part),
            _ => takes_apart(e),
        }
    }
    let ExprKind::Call { func, types, args } = &e.kind else { return false };
    let case = match &func.kind {
        ExprKind::Name(name) => matches!(&name[..], "Some" | "Ok" | "Err"),
        ExprKind::Path(_, case) => case.text.starts_with(|c: char| c.is_ascii_uppercase()),
        _ => false,
    };
    case && types.is_empty() && args.iter().all(part)
}

fn starts_expr(tok: Tok) -> bool {
    match tok {
        Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Open | Tok::Label(_) => true,
        Tok::Name(name) => !matches!(name, "and" | "or"),
        Tok::Word(word) => matches!(
            word,
            "(" | "["
                | "{"
                | "|"
                | "||"
                | "-"
                | "!"
                | "&"
                | "&&"
                | "*"
                | "if"
                | "match"
                | "while"
                | "for"
                | "loop"
                | "break"
                | "continue"
                | "return"
                | "try"
                | "assert"
                | "true"
                | "false"
        ),
        _ => false,
    }
}
