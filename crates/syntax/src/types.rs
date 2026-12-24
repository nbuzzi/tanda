//! Types and patterns.
use crate::lexer::Tok;
use crate::parser::{Parser, P};
use tanda_core::ast::*;
use tanda_core::Diag;

/// The name of a type here, for the names that other languages have for it.
pub(crate) fn type_word(name: &str) -> &str {
    match name {
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" | "int" => "Int",
        "f32" | "f64" | "float" => "Float",
        "String" | "str" | "string" | "char" => "Str",
        "bool" => "Bool",
        name => name,
    }
}

impl<'a> Parser<'a> {
    pub fn type_(&mut self) -> P<TypeExpr> {
        self.nest(|p| {
            let span = p.span();
            let kind = p.type_kind()?;
            Ok(TypeExpr { kind, span: p.since(span) })
        })
    }

    fn type_kind(&mut self) -> P<TypeKind> {
        match self.tok() {
            Tok::Word("&" | "&&" | "*") => {
                self.bump();
                self.eat("mut");
                Ok(self.type_()?.kind)
            }
            Tok::Word("(") => {
                let (mut items, comma) = self.list(")", |p| p.type_())?;
                Ok(if items.len() == 1 && !comma { items.remove(0).kind } else { TypeKind::Tuple(items) })
            }
            Tok::Word("[") => {
                let open = self.at;
                self.bump();
                let item = self.type_()?;
                // The length of `[Int; 3]` is not part of the type here.
                if self.eat(";") {
                    self.expr()?;
                }
                self.close(open, "]", "")?;
                Ok(TypeKind::List(Box::new(item)))
            }
            Tok::Word("{") => self.map_or_record(),
            Tok::Word("fn") => {
                self.bump();
                self.function_type()
            }
            Tok::Name("_") => {
                self.bump();
                Ok(TypeKind::Infer)
            }
            Tok::Name("impl" | "dyn") if matches!(self.peek(1), Tok::Name(_)) => {
                let dynamic = self.is_name("dyn");
                let start = self.bump().span;
                let kind = match self.type_()?.kind {
                    TypeKind::Name(name, _) if dynamic && name == "Error" => TypeKind::Name("Str".into(), vec![]),
                    TypeKind::Name(name, args) if !matches!(type_word(&name), "Str" | "Int" | "Float" | "Bool") => {
                        if !self.declared.contains(&name[..]) {
                            let diag = Diag::new("P007", self.since(start), crate::habits::no_interface(&name));
                            return Err(self.error(diag));
                        }
                        TypeKind::Name(name, args)
                    }
                    kind => kind,
                };
                // `Box<dyn Fn(Int) -> Int + Send + 'static>`
                while self.eat("+") {
                    if matches!(self.tok(), Tok::Name(_)) {
                        self.name("a bound")?;
                    }
                }
                Ok(kind)
            }
            Tok::Name(_) => self.named_type(),
            _ => Err(self.unexpected("a type")),
        }
    }

    fn function_type(&mut self) -> P<TypeKind> {
        if !self.is("(") {
            return Err(self.unexpected("`(`"));
        }
        let (params, _) = self.list(")", |p| {
            if p.is("&") && p.is_ahead(1, "mut") {
                let msg = "a function that is a value gets copies, so `&mut` cannot stand here: take the value, and give back the new one";
                let diag = Diag::new("P007", p.span(), msg);
                return Err(p.error(diag));
            }
            p.type_()
        })?;
        let result = if self.eat("->") { self.type_()? } else { TypeExpr { kind: TypeKind::Tuple(vec![]), span: self.gap() } };
        Ok(TypeKind::Fn(params, Box::new(result)))
    }

    fn named_type(&mut self) -> P<TypeKind> {
        let own = self.is_name("Self");
        let mut name = self.name("a type")?;
        if let (true, Some(output)) = (own && self.is("::") && matches!(self.peek(1), Tok::Name("Output")), &self.output) {
            let kind = output.kind.clone();
            self.at += 2;
            return Ok(kind);
        }
        while self.is("::") && matches!(self.peek(1), Tok::Name(_)) {
            self.bump();
            name = self.name("a type")?;
        }
        if matches!(&name.text[..], "Fn" | "FnMut" | "FnOnce") && self.is("(") {
            return self.function_type();
        }
        let shared = matches!(&name.text[..], "Rc" | "Arc" | "RefCell" | "Cell" | "Mutex" | "RwLock" | "Weak");
        if shared && self.is("<") && !self.declared.contains(&name.text[..]) {
            let msg =
                format!("there is no {}, as values are copied: keep the things in one list, and their positions elsewhere", name.text);
            return Err(self.error(Diag::new("P007", name.span, msg)));
        }
        let mut args = if self.is("<") || (self.is("::") && self.is_ahead(1, "<")) { self.type_args()? } else { vec![] };
        let wanted = match &name.text[..] {
            "Vec" | "Box" => 1,
            "HashMap" | "BTreeMap" => 2,
            word => return Ok(TypeKind::Name(type_word(word).into(), args)),
        };
        if args.is_empty() {
            args = (0..wanted).map(|_| TypeExpr { kind: TypeKind::Infer, span: name.span }).collect();
        }
        if args.len() != wanted {
            let msg = format!("`{}` takes {wanted} type{}, found {}", name.text, if wanted == 1 { "" } else { "s" }, args.len());
            let diag = Diag::new("P001", self.since(name.span), msg);
            return Err(self.error(diag));
        }
        let first = Box::new(args.remove(0));
        Ok(match (&name.text[..], args.pop()) {
            ("Vec", _) => TypeKind::List(first),
            (_, Some(second)) => TypeKind::Map(first, Box::new(second)),
            _ => first.kind,
        })
    }

    /// `{Str: Int}` is a map and `{name: Str}` a record. One pair whose name is a type that can be a key is a map.
    fn map_or_record(&mut self) -> P<TypeKind> {
        let open = self.at;
        if matches!(self.peek(1), Tok::Name(n) if n != "_") && self.is_ahead(2, ":") || self.is_ahead(1, "}") || self.is_word_field() {
            let mut fields = self.typed_fields()?;
            let key = |name: &str| matches!(type_word(name), "Str" | "Int" | "Bool" | "Float");
            if fields.len() == 1 && (key(&fields[0].0.text) || self.letters.iter().any(|l| l.name.text == fields[0].0.text)) {
                let (name, value) = fields.remove(0);
                let key = TypeExpr { kind: TypeKind::Name(type_word(&name.text).into(), vec![]), span: name.span };
                return Ok(TypeKind::Map(Box::new(key), Box::new(value)));
            }
            return Ok(TypeKind::Record(fields));
        }
        self.bump();
        let key = self.type_()?;
        if !self.is(":") {
            return Err(self.unexpected("`:` and the type of the values"));
        }
        self.bump();
        let value = self.type_()?;
        self.commas();
        self.close(open, "}", "")?;
        Ok(TypeKind::Map(Box::new(key), Box::new(value)))
    }

    /// `{in: Str}`
    fn is_word_field(&self) -> bool {
        matches!(self.peek(1), Tok::Word(w) if w.starts_with(char::is_alphabetic)) && self.is_ahead(2, ":")
    }

    /// `<A, B>` or `::<A, B>`
    pub fn type_args(&mut self) -> P<Vec<TypeExpr>> {
        self.eat("::");
        let open = self.at;
        self.bump();
        let mut types = vec![];
        // What a lifetime leaves
        while self.eat(",") {}
        while !self.is(">") && !self.is(">=") {
            types.push(self.type_()?);
            if !self.commas() {
                break;
            }
        }
        // In `let x: Vec<Int>= y` the end of the type and the `=` were read as one.
        if self.is(">=") {
            let token = &mut self.tokens[self.at];
            token.tok = Tok::Word("=");
            token.span.start += 1;
            return Ok(types);
        }
        if !self.eat(">") {
            let line = self.line(self.tokens[open].span.start);
            let msg = format!("expected `,` or `>`, found {}. The `<` is from line {line}", self.found());
            let diag = Diag::new("P002", self.span(), msg).fix(self.gap(), ">");
            return Err(self.error(diag));
        }
        Ok(types)
    }

    /// `<T: Clone, F: Fn(T) -> U>` after the name of a function, when it is there
    pub fn letters(&mut self) -> P<Vec<Letter>> {
        let open = self.at;
        let mut letters: Vec<Letter> = vec![];
        if !self.eat("<") {
            return Ok(letters);
        }
        while !self.is(">") {
            // What a lifetime leaves
            if self.eat(",") || self.eat(":") {
                continue;
            }
            if self.is("const") {
                let msg = "a type parameter is a type: a number is a parameter like the others, as in `n: Int`";
                return Err(self.error(Diag::new("P007", self.span(), msg)));
            }
            let name = self.name("the name of a type parameter")?;
            let is = if self.eat(":") { self.bounds()? } else { None };
            letters.push(Letter { name, is });
            if !self.commas() {
                break;
            }
        }
        if !self.eat(">") {
            let line = self.line(self.tokens[open].span.start);
            let msg = format!("expected `,` or `>`, found {}. The `<` is from line {line}", self.found());
            let diag = Diag::new("P002", self.span(), msg).fix(self.gap(), ">");
            return Err(self.error(diag));
        }
        Ok(letters)
    }

    /// `where T: Clone, F: Fn(T) -> U`
    pub fn wheres(&mut self) -> P<()> {
        if !self.is_name("where") {
            return Ok(());
        }
        self.bump();
        while !self.is("{") && !self.is_name("requires") && !self.is_name("ensures") {
            if self.eat(",") {
                continue;
            }
            let ty = self.type_()?;
            self.expect(":")?;
            let is = self.bounds()?;
            let of = |l: &&mut Letter| matches!(&ty.kind, TypeKind::Name(name, _) if *name == l.name.text);
            if let (Some(is), Some(letter)) = (is, self.letters.iter_mut().find(of)) {
                letter.is = Some(is);
            }
            if !self.is(",") {
                break;
            }
        }
        Ok(())
    }

    /// What stands after `T:`. Only a function says something: what a body needs of a T is found out.
    fn bounds(&mut self) -> P<Option<TypeExpr>> {
        let mut is = None;
        loop {
            self.eat("?");
            // `for<'a> Fn(&'a T)`
            if self.eat("for") {
                self.letters()?;
            }
            if !matches!(self.tok(), Tok::Name(_)) {
                return Ok(is);
            }
            let mut name = self.name("a bound")?;
            while self.eat("::") {
                name = self.name("a bound")?;
            }
            if matches!(&name.text[..], "Fn" | "FnMut" | "FnOnce") && self.is("(") {
                let kind = self.function_type()?;
                is = Some(TypeExpr { kind, span: self.since(name.span) });
            } else {
                if self.eat("<") {
                    // `Add<Output = T>`
                    while !self.is(">") {
                        if matches!(self.tok(), Tok::Name(_)) && self.is_ahead(1, "=") {
                            self.at += 2;
                        }
                        self.type_()?;
                        if !self.commas() {
                            break;
                        }
                    }
                    self.expect(">")?;
                }
                if !crate::habits::is_bound(&name.text) {
                    let msg = crate::habits::no_interface(&name.text);
                    return Err(self.error(Diag::new("P007", name.span, msg)));
                }
            }
            if !self.eat("+") {
                return Ok(is);
            }
        }
    }

    // Patterns

    pub fn pattern(&mut self) -> P<Pat> {
        self.pattern_with(&mut false)
    }

    /// `mutable` is set when a name in it has `mut`.
    pub fn pattern_with(&mut self, mutable: &mut bool) -> P<Pat> {
        self.nest(|p| {
            p.eat("|");
            let mut any = vec![p.one_pattern(mutable)?];
            while p.eat("|") {
                any.push(p.one_pattern(mutable)?);
            }
            if any.len() == 1 {
                return Ok(any.remove(0));
            }
            let span = any[0].span.to(any[any.len() - 1].span);
            Ok(Pat { kind: PatKind::Or(any), span })
        })
    }

    /// Of a lambda, where a bar ends the parameters
    pub fn param(&mut self) -> P<Pat> {
        self.nest(|p| p.one_pattern(&mut false))
    }

    fn one_pattern(&mut self, mutable: &mut bool) -> P<Pat> {
        while matches!(self.tok(), Tok::Word("&" | "&&" | "mut"))
            || (self.is_name("ref") && matches!(self.peek(1), Tok::Name(_) | Tok::Word("mut")))
        {
            *mutable |= self.is("mut");
            self.bump();
        }
        let span = self.span();
        let kind = self.pattern_kind(mutable)?;
        Ok(Pat { kind, span: self.since(span) })
    }

    fn pattern_kind(&mut self, mutable: &mut bool) -> P<PatKind> {
        let literal = |kind| Ok(PatKind::Literal(Box::new(kind)));
        match self.tok() {
            Tok::Int(_) | Tok::Word("-" | ".." | "..=") => self.number_pattern(),
            Tok::Float(x) => {
                self.bump();
                literal(ExprKind::Float(x))
            }
            Tok::Str(at) => {
                let text = self.text(at);
                self.bump();
                if self.is("..") || self.is("..=") {
                    let diag = Diag::new("P007", self.span(), "ranges in patterns are of Int, use a guard: `c if c >= \"a\"`");
                    return Err(self.error(diag));
                }
                literal(ExprKind::Str(text))
            }
            Tok::Word("true" | "false") | Tok::Name("True" | "False") => {
                let yes = self.is("true") || self.is_name("True");
                self.bump();
                literal(ExprKind::Bool(yes))
            }
            Tok::Word("(") => {
                let (mut items, comma) = self.list(")", |p| p.pattern_with(mutable))?;
                Ok(match items.len() {
                    0 => PatKind::Literal(Box::new(ExprKind::Unit)),
                    1 if !comma => items.remove(0).kind,
                    _ => PatKind::Tuple(items),
                })
            }
            Tok::Word("[") => {
                let diag = Diag::new("P007", self.span(), "there are no patterns for lists, use `xs.len()` or `xs.get(0)`");
                Err(self.error(diag))
            }
            Tok::Word("{") => self.record_pattern(None, mutable),
            Tok::Name("_") => {
                self.bump();
                Ok(PatKind::Any)
            }
            Tok::Name(_) => {
                let mut of = None;
                let mut name = self.name("a pattern")?;
                while self.eat("::") {
                    of = Some(name);
                    name = self.name("the name of a variant")?;
                }
                if self.is("(") {
                    let args = self.list(")", |p| p.pattern_with(mutable))?.0;
                    return Ok(PatKind::Variant { of, name, args });
                }
                if of.is_some() || name.text == "None" {
                    return Ok(PatKind::Variant { of, name, args: vec![] });
                }
                if self.is("{") {
                    return self.record_pattern(Some(name), mutable);
                }
                Ok(PatKind::Bind(name.text))
            }
            _ => Err(self.unexpected("a pattern")),
        }
    }

    /// `5`, `-1.5`, `1..=9`, `10..`, `..0`
    fn number_pattern(&mut self) -> P<PatKind> {
        let from = if self.is("..") || self.is("..=") { None } else { Some(self.number(true)?) };
        let inclusive = self.is("..=");
        if !inclusive && !self.is("..") {
            return Ok(PatKind::Literal(Box::new(from.unwrap_or(ExprKind::Int(0)))));
        }
        self.bump();
        let ends = matches!(self.tok(), Tok::Int(_) | Tok::Word("-"));
        let to = if ends || inclusive || from.is_none() { Some(self.number(false)?) } else { None };
        let int = |kind: Option<ExprKind>, open: i64| match kind {
            Some(ExprKind::Int(n)) => n,
            _ => open,
        };
        let open = to.is_none();
        Ok(PatKind::Range(int(from, i64::MIN), int(to, i64::MAX), inclusive || open))
    }

    /// A number with its sign. Only a literal alone may be a Float.
    fn number(&mut self, float: bool) -> P<ExprKind> {
        let minus = self.eat("-");
        let kind = match self.tok() {
            Tok::Int(n) if minus && n <= 1 << 63 => ExprKind::Int((n as i64).wrapping_neg()),
            Tok::Int(n) if n < 1 << 63 => ExprKind::Int(n as i64),
            Tok::Float(x) if float && !matches!(self.peek(1), Tok::Word(".." | "..=")) => ExprKind::Float(if minus { -x } else { x }),
            Tok::Int(_) => {
                let diag = Diag::new("P005", self.span(), "this number does not fit in 64 bits with sign");
                return Err(self.error(diag));
            }
            _ => return Err(self.unexpected("a whole number")),
        };
        self.bump();
        Ok(kind)
    }

    fn record_pattern(&mut self, ty: Option<Name>, mutable: &mut bool) -> P<PatKind> {
        let (mut rest, mut fields) = (false, vec![]);
        let (parts, _) = self.list("}", |p| {
            if p.eat("..") {
                return Ok(None);
            }
            while matches!(p.tok(), Tok::Word("mut" | "&")) || (p.is_name("ref") && matches!(p.peek(1), Tok::Name(_))) {
                *mutable |= p.is("mut");
                p.bump();
            }
            let short = matches!(p.tok(), Tok::Name(_));
            let name = p.field_name()?;
            if p.eat(":") {
                return Ok(Some((name, p.pattern_with(mutable)?)));
            }
            if !short {
                return Err(p.unexpected("`:`"));
            }
            let pat = Pat { kind: PatKind::Bind(name.text.clone()), span: name.span };
            Ok(Some((name, pat)))
        })?;
        for part in parts {
            match part {
                Some(field) => fields.push(field),
                None => rest = true,
            }
        }
        Ok(PatKind::Record { ty, fields, rest })
    }
}
