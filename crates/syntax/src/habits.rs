//! What agents write by habit from Rust and Python: turned into the plain form, or explained when it does not exist here.
use crate::expr::{expr, name_expr};
use crate::lexer::{lex_holes, Tok, Token};
use crate::parser::{brackets, Parser, Place, Stop, P};
use crate::types::type_word;
use std::mem::swap;
use tanda_core::ast::*;
use tanda_core::{Diag, Span};

/// Names that the parser makes up have a `'`, so they never meet one of the program.
fn made_up(n: usize) -> String {
    format!("{n}'")
}

fn block(stmts: Vec<Stmt>, tail: Option<Expr>, span: Span) -> ExprKind {
    ExprKind::Block(Block { stmts, tail: tail.map(Box::new), span })
}

fn let_name(name: String, ty: Option<TypeExpr>, value: Expr) -> Stmt {
    let span = value.span;
    Stmt::Let { pat: Pat { kind: PatKind::Bind(name), span }, mutable: false, ty, value, span }
}

/// `[0; n]`: the value is found out once.
pub(crate) fn repeated(item: Expr, count: Expr) -> ExprKind {
    let (from, span) = (item.span, item.span.to(count.span));
    let simple = matches!(item.kind, ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_));
    let map = |body: Expr| {
        let range = ExprKind::Range { from: Box::new(expr(ExprKind::Int(0), from)), to: Box::new(count), inclusive: false };
        let params = vec![(Pat { kind: PatKind::Any, span: from }, None)];
        let each = expr(ExprKind::Lambda { params, body: Box::new(body) }, from);
        let name = Name { text: "map".into(), span };
        ExprKind::Method { recv: Box::new(expr(range, span)), name, types: vec![], args: vec![each] }
    };
    if simple {
        return map(item);
    }
    let kind = map(name_expr(&made_up(0), from));
    block(vec![let_name(made_up(0), None, item)], Some(expr(kind, span)), span)
}

/// `|x| -> Int { ... }`
pub(crate) fn with_type(body: Expr, ty: TypeExpr) -> Expr {
    let span = body.span;
    let value = name_expr(&made_up(0), span);
    expr(block(vec![let_name(made_up(0), Some(ty), body)], Some(value), span), span)
}

fn bound<'p>(pat: &'p Pat, into: &mut Vec<&'p str>) {
    match &pat.kind {
        PatKind::Bind(name) => into.push(name),
        PatKind::Tuple(pats) | PatKind::Variant { args: pats, .. } => pats.iter().for_each(|p| bound(p, into)),
        PatKind::Record { fields, .. } => fields.iter().for_each(|(_, p)| bound(p, into)),
        // All of them have the same names.
        PatKind::Or(pats) => pats.iter().take(1).for_each(|p| bound(p, into)),
        PatKind::Any | PatKind::Literal(_) | PatKind::Range(..) => {}
    }
}

/// The names of a pattern as one: nothing, a name, or a tuple of names
pub(crate) fn names_of(pat: &Pat) -> Pat {
    let mut names = vec![];
    bound(pat, &mut names);
    let mut pats: Vec<Pat> = names.iter().map(|n| Pat { kind: PatKind::Bind(n.to_string()), span: pat.span }).collect();
    let kind = match pats.len() {
        0 => PatKind::Any,
        1 => pats.remove(0).kind,
        _ => PatKind::Tuple(pats),
    };
    Pat { kind, span: pat.span }
}

/// Words that begin something in other languages, when a name follows them
pub(crate) fn foreign_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "def" | "function" | "func" | "fun" | "async" => "a function begins with `fn`: `fn f(x: Int) -> Int { ... }`",
        "var" => "a variable that can change is written `let mut`",
        "class" => "there are no classes: write `struct Row { size: Int }`, and its methods in `impl Row { fn big(self) -> Bool { ... } }`",
        "trait" => {
            "there are no traits: put the types that have it in common in an `enum`, and write the method in its `impl` with a `match self`"
        }
        "mod" => "there are no modules: put the declarations in a file of their own, and write `use \"name.tanda\";`",
        "type" => "types have no second name, use a `struct`",
        "import" | "from" => "there is nothing to import, everything is built in",
        _ => return None,
    })
}

/// The traits behind the operators that a type of the program can have
pub(crate) fn is_operator(name: &str) -> bool {
    matches!(name, "Add" | "Sub" | "Mul" | "Div" | "Neg")
}

/// Bounds of a type parameter that can be left out, as the checker finds out what a function needs
pub(crate) fn is_bound(name: &str) -> bool {
    let of_types = [
        "Clone",
        "Copy",
        "Debug",
        "Default",
        "Deserialize",
        "DeserializeOwned",
        "Display",
        "Eq",
        "Hash",
        "Ord",
        "PartialEq",
        "PartialOrd",
        "Send",
        "Serialize",
        "Sized",
        "Sync",
        "ToString",
        "Unpin",
    ];
    let of_numbers = ["Add", "AddAssign", "Div", "DivAssign", "Mul", "MulAssign", "Neg", "Product", "Rem", "Sub", "SubAssign", "Sum"];
    of_types.contains(&name) || of_numbers.contains(&name)
}

/// For `T: Draw`, `dyn Draw` and `impl Draw`
pub(crate) fn no_interface(name: &str) -> String {
    format!("there are no traits, so {name} says nothing about a type: take the function as a parameter, as in `f: fn(T) -> Str`, or put the types in an `enum`")
}

/// A value after the text of `println!`, and the parts of the text where it goes
pub(crate) struct Given<'a> {
    name: Option<&'a str>,
    value: Expr,
    parts: Vec<usize>,
}

/// What to do instead of `impl TRAIT for TYPE`. The repair leaves out the trait, where the rest may stay as it is.
pub(crate) fn no_trait(name: &str, of: &Name, span: Span) -> Diag {
    let ty = &of.text;
    match name {
        "Display" | "Debug" | "ToString" => {
            let msg = format!(
                "there are no traits, and f\"{{x}}\" shows every value: for a text of your own write `impl {ty} {{ fn text(self) -> Str {{ ... }} }}`"
            );
            Diag::new("P007", span, msg)
        }
        "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash" => {
            Diag::new("P007", span, "`==` compares contents, and other orders are `xs.sort_by(|x| key)`: leave this `impl` out")
        }
        "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" => {
            let (word, sign) = match name {
                "AddAssign" => ("add", "+"),
                "SubAssign" => ("sub", "-"),
                "MulAssign" => ("mul", "*"),
                _ => ("div", "/"),
            };
            let msg = format!("`a {sign}= b` is `a = a {sign} b`, which calls `{word}` of {ty}: leave this `impl` out");
            Diag::new("P007", span, msg)
        }
        "Rem" | "RemAssign" | "Not" | "Index" | "IndexMut" => {
            Diag::new("P007", span, "a type of the program can only have `+ - * /` and the minus sign: write a function with another name")
        }
        _ => Diag::new("P007", span, format!("there are no traits: write `impl {ty} {{ ... }}`")).fix(span, ty.clone()),
    }
}

impl<'a> Parser<'a> {
    /// `let Some(x) = e else { return };` is a `match` that gives the names of the pattern.
    pub fn let_else(&mut self, pat: &Pat, value: Expr) -> P<Expr> {
        self.bump();
        let block = self.block()?;
        let mut names = vec![];
        bound(pat, &mut names);
        let mut names: Vec<Expr> = names.iter().map(|n| name_expr(n, pat.span)).collect();
        let kind = match names.len() {
            0 => ExprKind::Unit,
            1 => names.remove(0).kind,
            _ => ExprKind::Tuple(names),
        };
        let (at, span) = (block.span, value.span.to(block.span));
        let found = Arm { pat: pat.clone(), guard: None, body: expr(kind, pat.span) };
        let other = Arm { pat: Pat { kind: PatKind::Any, span: at }, guard: None, body: expr(ExprKind::Block(block), at) };
        Ok(expr(ExprKind::Match { value: Box::new(value), arms: vec![found, other] }, span))
    }

    /// `(a, b) = (b, a)`, and `_ = f()`
    pub fn unpack(&mut self, left: Expr, value: Expr) -> P<Expr> {
        let span = left.span.to(value.span);
        let ExprKind::Tuple(places) = left.kind else {
            return Ok(expr(block(vec![Stmt::Expr(value)], None, span), span));
        };
        let (mut pats, mut stmts) = (vec![], vec![]);
        for (i, place) in places.into_iter().enumerate() {
            let at = place.span;
            if matches!(&place.kind, ExprKind::Name(n) if n == "_") {
                pats.push(Pat { kind: PatKind::Any, span: at });
                continue;
            }
            self.assignable(&place)?;
            pats.push(Pat { kind: PatKind::Bind(made_up(i)), span: at });
            let kind = ExprKind::Assign { op: None, place: Box::new(place), value: Box::new(name_expr(&made_up(i), at)) };
            stmts.push(Stmt::Expr(expr(kind, at)));
        }
        let pat = Pat { kind: PatKind::Tuple(pats), span: left.span };
        stmts.insert(0, Stmt::Let { pat, mutable: false, ty: None, value, span });
        Ok(expr(block(stmts, None, span), span))
    }

    /// `x.to_string()` is `f"{x}"`, and `x.into()` is `x`, unless the program has a function with that name.
    pub fn method(&mut self, recv: Expr, name: Name, types: Vec<TypeExpr>, args: Vec<Expr>) -> ExprKind {
        let own = self.declared.contains(&name.text[..]);
        match &name.text[..] {
            "to_string" if args.is_empty() && !own => match recv.kind {
                kind @ (ExprKind::Str(_) | ExprKind::Interp(_)) => kind,
                _ => ExprKind::Interp(vec![Part::Value(recv, None)]),
            },
            "into" if args.is_empty() && !own => recv.kind,
            _ => ExprKind::Method { recv: Box::new(recv), name, types, args },
        }
    }

    /// `String::from("x")`, `Vec::new()`, `i64::MAX`. The path was read, and `span` is where it begins.
    pub fn known_path(&mut self, span: Span, of: &str, name: &str) -> P<Option<Expr>> {
        let calls = self.is("(");
        let kind = match (of, name) {
            ("String" | "Vec" | "HashMap" | "BTreeMap", "new" | "with_capacity") if calls => {
                self.args()?;
                match of {
                    "String" => ExprKind::Str(String::new()),
                    "Vec" => ExprKind::List(vec![]),
                    _ => ExprKind::Map(vec![]),
                }
            }
            ("String" | "Vec", "from") if !calls => {
                let params = vec![(Pat { kind: PatKind::Bind(made_up(0)), span }, None)];
                ExprKind::Lambda { params, body: Box::new(name_expr(&made_up(0), span)) }
            }
            ("String" | "Vec" | "HashMap" | "BTreeMap", "from") if calls => {
                let open = self.at;
                self.bump();
                let value = self.at_place(Place::default(), |p| {
                    let value = p.expr()?;
                    p.commas();
                    p.close(open, ")", "")?;
                    Ok(value)
                })?;
                if matches!(of, "String" | "Vec") {
                    return Ok(Some(value));
                }
                let name = Name { text: "to_map".into(), span };
                ExprKind::Method { recv: Box::new(value), name, types: vec![], args: vec![] }
            }
            (_, "MAX") if type_word(of) == "Int" => ExprKind::Int(i64::MAX),
            (_, "MIN") if type_word(of) == "Int" => ExprKind::Int(if of.starts_with('u') { 0 } else { i64::MIN }),
            _ => return Ok(None),
        };
        Ok(Some(expr(kind, self.since(span))))
    }

    /// `name!(...)`
    pub fn macro_(&mut self, name: &str) -> P<Expr> {
        let (span, bang) = (self.span(), self.ahead(1).span);
        let known = ["vec", "println", "print", "eprintln", "eprint", "format", "panic", "unreachable", "todo", "unimplemented"];
        if !known.contains(&name) && !["assert", "debug_assert", "assert_eq", "assert_ne", "matches"].contains(&name) {
            let diag = Diag::new("P007", span.to(bang), format!("there are no macros and no `{name}!`, functions are called without `!`"));
            return Err(self.error(diag.fix(bang, "")));
        }
        self.at += 2;
        let open = self.at;
        let word = match self.tok() {
            Tok::Word("(") => ")",
            Tok::Word("[") => "]",
            _ => "}",
        };
        if name == "vec" {
            let items = self.nest(|p| p.items(word))?;
            return Ok(expr(items, self.since(span)));
        }
        self.bump();
        let kind = self.nest(|p| p.at_place(Place::default(), |p| p.macro_body(name, span, word)))?;
        self.commas();
        self.close(open, word, "`,`")?;
        Ok(expr(kind, self.since(span)))
    }

    fn macro_body(&mut self, name: &str, span: Span, word: &str) -> P<ExprKind> {
        let call = |f: &str, arg: Expr| ExprKind::Call { func: Box::new(name_expr(f, span)), types: vec![], args: vec![arg] };
        let or = |e: Option<Expr>, text: &str| e.unwrap_or_else(|| expr(ExprKind::Str(text.into()), span));
        Ok(match name {
            "format" => or(self.formatted(word)?, "").kind,
            "println" | "print" | "eprintln" | "eprint" => call("print", or(self.formatted(word)?, "")),
            "panic" | "unreachable" | "todo" | "unimplemented" => call("fail", or(self.formatted(word)?, name)),
            "matches" => {
                let value = Box::new(self.expr()?);
                self.expect(",")?;
                let pat = self.pattern()?;
                let guard = if self.eat("if") { Some(self.expr()?) } else { None };
                let says = |yes| expr(ExprKind::Bool(yes), span);
                let other = Arm { pat: Pat { kind: PatKind::Any, span: pat.span }, guard: None, body: says(false) };
                ExprKind::Match { value, arms: vec![Arm { pat, guard, body: says(true) }, other] }
            }
            _ => {
                let mut cond = self.expr()?;
                if let "assert_eq" | "assert_ne" = name {
                    self.expect(",")?;
                    let right = self.expr()?;
                    let op = if name == "assert_eq" { BinOp::Eq } else { BinOp::Ne };
                    let span = cond.span.to(right.span);
                    cond = expr(ExprKind::Binary(op, Box::new(cond), Box::new(right)), span);
                }
                let msg = if self.commas() { self.formatted(word)? } else { None };
                ExprKind::Assert { cond: Box::new(cond), msg: msg.map(Box::new) }
            }
        })
    }

    /// What `println!` and `format!` take: a text with holes, and the values for them. None when nothing is there.
    fn formatted(&mut self, word: &str) -> P<Option<Expr>> {
        if self.is(word) {
            return Ok(None);
        }
        let Token { tok, span, .. } = self.token();
        if !matches!(tok, Tok::Str(_)) || !(self.is_ahead(1, ",") || self.is_ahead(1, word)) {
            return Ok(Some(self.expr()?));
        }
        self.bump();
        let mut given = vec![];
        while self.commas() && !self.is(word) {
            let name = match self.tok() {
                Tok::Name(name) if self.is_ahead(1, "=") => {
                    self.at += 2;
                    Some(name)
                }
                _ => None,
            };
            given.push(Given { name, value: self.nest(Self::expr)?, parts: vec![] });
        }
        self.filled(span, given).map(Some)
    }

    /// The text at `span` with the values in its holes
    fn filled(&mut self, span: Span, mut given: Vec<Given<'a>>) -> P<Expr> {
        let mut lexed = lex_holes(self.src, span.start as usize);
        if !lexed.errors.is_empty() {
            return Err(lexed.errors.into_iter().map(|e| self.error(e)).last().unwrap_or(Stop));
        }
        let mut close = brackets(&lexed.tokens);
        let mut at = 0;
        swap(&mut self.tokens, &mut lexed.tokens);
        swap(&mut self.texts, &mut lexed.texts);
        swap(&mut self.close, &mut close);
        swap(&mut self.at, &mut at);
        let text = self.interp(Some(&mut given));
        swap(&mut self.tokens, &mut lexed.tokens);
        swap(&mut self.texts, &mut lexed.texts);
        swap(&mut self.close, &mut close);
        self.at = if self.stopped { self.tokens.len() - 1 } else { at };
        let mut text = text?;
        // A value that is shown once goes right into its hole. One that is shown more often gets a name.
        let mut stmts = vec![];
        for (i, Given { value, parts, .. }) in given.into_iter().enumerate() {
            match (&parts[..], &mut text.kind) {
                ([], _) => {
                    let diag = Diag::new("P001", value.span, "the text has no `{}` for this value");
                    return Err(self.error(diag));
                }
                ([part], ExprKind::Interp(all)) => {
                    if let Some(Part::Value(e, _)) = all.get_mut(*part) {
                        *e = value;
                    }
                }
                _ => stmts.push(let_name(made_up(i), None, value)),
            }
        }
        if stmts.is_empty() {
            return Ok(text);
        }
        Ok(expr(block(stmts, Some(text), span), span))
    }

    /// `f"..."`. With `given` it is the text of a macro, where `{}`, `{0}` and `{name}` may stand for the values after it.
    pub fn interp(&mut self, mut given: Option<&mut Vec<Given<'a>>>) -> P<Expr> {
        let start = self.bump().span;
        let (mut parts, mut next) = (vec![], 0);
        loop {
            match self.tok() {
                Tok::Text(at) => {
                    let text = self.text(at);
                    self.bump();
                    if !text.is_empty() {
                        parts.push(Part::Text(text));
                    }
                }
                Tok::Hole => {
                    let hole = self.bump().span;
                    let value = match given.as_deref_mut().map(|g| self.given(g, &mut next, parts.len(), hole)) {
                        Some(found) => found?,
                        None => None,
                    };
                    let value = match value {
                        Some(value) => value,
                        None if matches!(self.tok(), Tok::HoleEnd(_)) => {
                            let span = hole.to(self.span());
                            let msg = "expected a value between `{` and `}`. Braces in a text are written `{{` and `}}`";
                            return Err(self.error(Diag::new("P001", span, msg).fix(span, "{{}}")));
                        }
                        None => self.nest(|p| p.at_place(Place::default(), |p| p.expr()))?,
                    };
                    let Tok::HoleEnd(format) = self.tok() else {
                        return Err(self.unexpected("`}` or `:` and a format"));
                    };
                    if let (Some(_), true) = (&given, format.is_some_and(|f| f.contains('$'))) {
                        let msg = "the width in a format is a plain number";
                        return Err(self.error(Diag::new("P007", self.span(), msg)));
                    }
                    self.bump();
                    // `{:?}` shows the value like any other.
                    let format = format.map(|f| f.strip_suffix("#?").or(f.strip_suffix('?')).unwrap_or(f)).filter(|f| !f.is_empty());
                    parts.push(Part::Value(value, format.map(String::from)));
                }
                _ => break,
            }
        }
        if self.tok() != Tok::Close {
            return Err(self.unexpected("the end of the text"));
        }
        self.bump();
        let span = self.since(start);
        Ok(match parts.pop() {
            None => expr(ExprKind::Str(String::new()), span),
            Some(Part::Text(text)) if parts.is_empty() => expr(ExprKind::Str(text), span),
            Some(last) => {
                parts.push(last);
                expr(ExprKind::Interp(parts), span)
            }
        })
    }

    /// The value for this hole when it is one of those after the text. It gets a name first, see `filled`.
    fn given(&mut self, given: &mut [Given<'a>], next: &mut usize, part: usize, hole: Span) -> P<Option<Expr>> {
        let ends = |p: &Self| matches!(p.peek(1), Tok::HoleEnd(_));
        let index = match self.tok() {
            Tok::HoleEnd(_) => {
                *next += 1;
                *next - 1
            }
            Tok::Int(n) if ends(self) => {
                self.bump();
                usize::try_from(n).unwrap_or(usize::MAX)
            }
            Tok::Name(name) if ends(self) => match given.iter().position(|g| g.name == Some(name)) {
                Some(i) => {
                    self.bump();
                    i
                }
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        let count = given.len();
        let Some(value) = given.get_mut(index) else {
            let msg = format!("there is no value for this hole, {count} follow the text");
            return Err(self.error(Diag::new("P001", hole, msg)));
        };
        value.parts.push(part);
        Ok(Some(name_expr(&made_up(index), hole.to(self.span()))))
    }

    /// `a < b < c`, or the types of a call without `::`
    pub fn chained(&mut self, op: BinOp, sign: Span, left: &Expr) -> Stop {
        let names = matches!(left.kind, ExprKind::Name(_) | ExprKind::Field(..) | ExprKind::Path(..));
        if op == BinOp::Lt && names && self.is(">") {
            let at = Span { start: sign.start, end: sign.start };
            return self.error(Diag::new("P001", sign, "expected `::<` before the types of a call").fix(at, "::"));
        }
        self.error(Diag::new("P001", self.span(), "comparisons cannot be chained, join two of them with `&&`"))
    }

    /// Explains something of another language at the place where the parser cannot go on.
    pub fn hint(&self, expected: &str) -> Option<Diag> {
        let (now, before) = (self.token(), self.before()?);
        if now.nl {
            return None;
        }
        let first = self.at.checked_sub(2).map(|i| self.tokens[i]);
        let touches = before.span.end == now.span.start;
        let value = expected == "a value";
        let own = |msg: &str| Some(Diag::new("P007", now.span, msg));
        match (before.tok, now.tok) {
            (Tok::Str(_) | Tok::Close, Tok::Name(_)) if touches => own("a quote inside of a text is written `\\\"`"),
            (Tok::Word("?"), _) if self.starts_expr() && !value => match first {
                Some(Token { tok: Tok::Word("?"), .. }) => own("there is no `??`, use `x.or(other)`"),
                _ => own("there is no `c ? a : b`, use `if c { a } else { b }`"),
            },
            (Tok::Word("+"), Tok::Word("+")) if value && touches => {
                let span = before.span.to(now.span);
                Some(Diag::new("P007", span, "there is no `++`, use `+= 1`").fix(span, " += 1"))
            }
            (Tok::Word("-"), Tok::Word(";" | ")" | "}"))
                if first.is_some_and(|t| t.tok == Tok::Word("-") && t.span.end == before.span.start) =>
            {
                let span = first.map_or(before.span, |t| t.span.to(before.span));
                Some(Diag::new("P007", span, "there is no `--`, use `-= 1`").fix(span, " -= 1"))
            }
            (Tok::Word(a @ ("<" | ">")), Tok::Word(b @ ("<" | ">" | "<=" | ">="))) if value && touches && b.starts_with(a) => {
                let name = if a == "<" { "shl" } else { "shr" };
                let set = if b.len() > 1 { "x = " } else { "" };
                Some(Diag::new("P007", before.span.to(now.span), format!("there is no `{a}{b}`, use `{set}x.{name}(n)`")))
            }
            (Tok::Name("lambda"), _) => own("a function without name is written `|x| x + 1`"),
            (Tok::Name("new" | "await"), Tok::Name(_)) => {
                let msg = "there is no `new` and no `await`, call the function directly";
                Some(Diag::new("P007", before.span, msg).fix(Span { start: before.span.start, end: now.span.start }, ""))
            }
            (_, Tok::Word(":")) if expected == "`{`" => own("blocks stand in braces: `if x { ... }`, without `:`"),
            (_, Tok::Word(":")) if expected == "`;`" => {
                own("this block begins with a field: a record as the value of a block is written `Row { ... }` or `({ ... })`")
            }
            (_, Tok::Word("fn")) if value && self.is_ahead(1, "(") => own("a function without name is written `|x| x + 1`"),
            _ if value => None,
            (_, Tok::Word("in")) => own("there is no operator `in`, use `xs.contains(x)`, or `m.has(key)` for a map"),
            (_, Tok::Word("if")) => own("there is no `a if c else b`, use `if c { a } else { b }`"),
            (_, Tok::Word("for")) => own("there is no `[f(x) for x in xs]`, use `xs.map(|x| f(x))` and `xs.filter(|x| ...)`"),
            (_, Tok::Word("=>")) => own("a function without name is written `|x| x + 1`"),
            (_, Tok::Word("**")) => own("there is no `**`, use `x.pow(n)`"),
            (_, Tok::Word("|")) if self.is_ahead(1, ">") => own("there is no `|>`, use methods: `xs.map(f)`"),
            (_, Tok::Word("&")) => own("there is no `&`: conditions are joined with `&&`, and bits with `x.bit_and(y)`"),
            (_, Tok::Word("|")) => own("there is no `|`: conditions are joined with `||`, and bits with `x.bit_or(y)`"),
            (_, Tok::Name("is")) => own("there is no operator `is`, use `==`, or `x.is_none()`"),
            (_, Tok::Name("as")) => {
                let diag =
                    Diag::new("P007", now.span, "there is no `as`: use `n.float()` for Int, `x.round()` for Float, `t.int()` for Str");
                Some(match self.peek(1) {
                    Tok::Name("f32" | "f64" | "float" | "Float") => {
                        diag.fix(Span { start: before.span.end, end: self.ahead(1).span.end }, ".float()")
                    }
                    _ => diag,
                })
            }
            _ => None,
        }
    }
}
