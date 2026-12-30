//! Patterns: names and types in them, and whether they cover every case.
use crate::typing::option;
use crate::Cx;
use std::sync::Arc;
use tanda_core::ast::{self, ExprKind as A, Name, PatKind};
use tanda_core::hir::Pat;
use tanda_core::types::Shape;
use tanda_core::{closest, Diag, Span, Type, Value};

impl Cx<'_> {
    /// `choice`: it stands in a match, where it may fit only some values.
    pub fn pattern(&mut self, p: &ast::Pat, ty: &Type, mutable: bool, choice: bool) -> Pat {
        let from = self.frame().locals.len();
        let pat = self.pat(p, ty, mutable, choice);
        let locals = &self.frame().locals[from..];
        let twice = locals.iter().enumerate().find(|(i, l)| locals[..*i].iter().any(|o| o.name == l.name));
        if let Some(name) = twice.map(|(_, l)| l.name.clone()) {
            self.error("C011", p.span, format!("{name} is there twice in this pattern"));
        }
        if !choice && !always(&pat) {
            self.f.matches.push((ty.clone(), vec![pat.clone()], p.span, false));
        }
        pat
    }

    fn pat(&mut self, p: &ast::Pat, ty: &Type, mutable: bool, choice: bool) -> Pat {
        let span = p.span;
        match &p.kind {
            PatKind::Any => Pat::Any,
            PatKind::Bind(name) => {
                let upper = name.starts_with(char::is_uppercase);
                if upper && choice {
                    // As in Rust, a constant in a pattern is its value. The case of an enum may stand without its name.
                    if self.is_constant(name) {
                        return self.constant_pat(name, ty, span);
                    }
                    if let Type::Enum(e) = self.known(ty) {
                        if e.variants.iter().any(|(n, _)| **n == **name) || e.interface && self.classes.get(name).is_some() {
                            return self.variant_pat(None, &Name { text: name.clone(), span }, &[], ty, span, mutable, choice);
                        }
                        let names: Vec<&str> = e.variants.iter().map(|(n, _)| &**n).collect();
                        if let Some(near) = closest(name, names) {
                            let msg = format!("{} has no case \"{name}\", did you mean \"{near}\"?", e.name);
                            self.errors.push(Diag::new("C010", span, msg).fix(span, near));
                            return Pat::Any;
                        }
                    }
                }
                Pat::Bind(self.bind(name, ty.clone(), mutable, span))
            }
            PatKind::Literal(kind) => {
                let (value, own) = match &**kind {
                    A::Unit => (Value::Unit, Type::Unit),
                    A::Bool(b) => (Value::Bool(*b), Type::Bool),
                    A::Int(i) => (Value::Int(*i), Type::Int),
                    A::Float(f) => (Value::Float(*f), Type::Float),
                    A::Str(s) => (Value::str(s), Type::Str),
                    _ => {
                        self.error("C041", span, "only numbers, text, true and false can stand in a pattern");
                        return Pat::Any;
                    }
                };
                self.literal(value, own, ty, span)
            }
            PatKind::Range(from, to, inclusive) => {
                let known = self.known(ty);
                if known != Type::Json && !self.fits(ty, &Type::Int, span) {
                    return Pat::Any;
                }
                let last = if *inclusive { Some(*to) } else { to.checked_sub(1) };
                match last.filter(|last| from <= last) {
                    Some(last) => Pat::Range(*from, last),
                    None => {
                        self.error("C041", span, "this range has no numbers");
                        Pat::Any
                    }
                }
            }
            PatKind::Tuple(items) => {
                let types = match self.known(ty) {
                    Type::Tuple(types) if types.len() == items.len() => types,
                    Type::Never => vec![Type::Never; items.len()],
                    Type::Var(_) => {
                        let types: Vec<Type> = items.iter().map(|_| self.fresh()).collect();
                        self.unify(ty, &Type::Tuple(types.clone()));
                        types
                    }
                    other => {
                        let other = self.full(&other);
                        let hint = if other == Type::Json { ": .keys() gives the names of its fields" } else { "" };
                        self.error("C041", span, format!("this pattern is a tuple of {}, and the value is {other}{hint}", items.len()));
                        vec![Type::Never; items.len()]
                    }
                };
                Pat::Tuple(items.iter().zip(&types).map(|(p, t)| self.pat(p, t, mutable, choice)).collect())
            }
            PatKind::Variant { of, name, args } => self.variant_pat(of.as_ref(), name, args, ty, span, mutable, choice),
            PatKind::Record { ty: of, fields, rest } => self.record_pat(of.as_ref(), fields, *rest, ty, span, mutable, choice),
            PatKind::Or(items) => {
                let from = self.frame().locals.len();
                let pats = items.iter().map(|p| self.pat(p, ty, mutable, choice)).collect();
                if self.frame().locals.len() > from {
                    self.error("C041", span, "names cannot stand in a pattern with |: write one arm for each");
                    let locals = &mut self.frame().locals;
                    let mut seen: Vec<String> = vec![];
                    let mut at = 0;
                    locals.retain(|l| {
                        at += 1;
                        let first = at <= from || !seen.contains(&l.name);
                        if at > from {
                            seen.push(l.name.clone());
                        }
                        first
                    });
                }
                Pat::Or(pats)
            }
        }
    }

    /// Is the value of the type that a pattern needs? Reports it when not.
    fn fits(&mut self, ty: &Type, needs: &Type, span: Span) -> bool {
        if self.try_unify(ty, needs) {
            return self.shallow(ty) != Type::Never;
        }
        let (ty, needs) = (self.full(ty), self.full(needs));
        let hint = match &ty {
            Type::Option(t) if **t == needs => ": write Some(...)",
            Type::Result(t, _) if **t == needs => ": write Ok(...)",
            Type::Json if matches!(needs, Type::Option(_)) => ": use .get(\"name\") or .is_null()",
            _ => "",
        };
        self.error("C041", span, format!("this pattern is for {needs}, and the value is {ty}{hint}"));
        false
    }

    fn literal(&mut self, value: Value, own: Type, ty: &Type, span: Span) -> Pat {
        let known = self.known(ty);
        match (&known, &value) {
            (Type::Json, Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)) => Pat::Literal(value),
            (Type::Float, Value::Int(i)) => Pat::Literal(Value::Float(*i as f64)),
            _ if self.fits(ty, &own, span) => Pat::Literal(value),
            _ => Pat::Any,
        }
    }

    fn constant_pat(&mut self, name: &str, ty: &Type, span: Span) -> Pat {
        match self.constant(name, span) {
            Some((value @ (Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)), own)) => self.literal(value, own, ty, span),
            Some((_, Type::Never)) | None => Pat::Any,
            Some((_, own)) => {
                self.error(
                    "C041",
                    span,
                    format!("the constant {name} is {own}: only numbers, text, true and false can stand in a pattern"),
                );
                Pat::Any
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn variant_pat(
        &mut self,
        of: Option<&Name>,
        name: &Name,
        args: &[ast::Pat],
        ty: &Type,
        span: Span,
        mutable: bool,
        choice: bool,
    ) -> Pat {
        let inside = |cx: &mut Self, index: u32, types: &[Type]| {
            Pat::Variant(index, args.iter().zip(types).map(|(p, t)| cx.pat(p, t, mutable, choice)).collect())
        };
        let nothing = vec![Type::Never; args.len()];
        let plain = of.is_none_or(|o| matches!(o.text.as_str(), "Option" | "Result"));
        if let ("Some" | "None" | "Ok" | "Err", true) = (name.text.as_str(), plain) {
            let (index, needs, types) = match name.text.as_str() {
                "None" => (0, option(self.fresh()), vec![]),
                "Some" => {
                    let t = self.fresh();
                    (1, option(t.clone()), vec![t])
                }
                word => {
                    let (t, e) = (self.fresh(), self.fresh());
                    let index = u32::from(word == "Err");
                    let types = vec![if index == 0 { t.clone() } else { e.clone() }];
                    (index, Type::Result(Box::new(t), Box::new(e)), types)
                }
            };
            self.known(ty);
            if !self.fits(ty, &needs, span) {
                return inside(self, index, &nothing);
            }
            // `Ok()` has the unit in it.
            if args.is_empty() && types.first().is_some_and(|t| self.shallow(t) == Type::Unit) {
                return Pat::Variant(index, vec![Pat::Any]);
            }
            if args.len() != types.len() {
                self.error("C041", span, format!("{} holds {} value, found {} in the pattern", name.text, types.len(), args.len()));
                return inside(self, index, &nothing);
            }
            return inside(self, index, &types);
        }
        let found = match of {
            Some(of) => match self.opened_named(&of.text, of.span) {
                Some(t) => t,
                None => {
                    self.unknown("C010", &format!("no enum \"{}\"", of.text), &of.text, of.span, &[], "");
                    Type::Never
                }
            },
            None => self.known(ty),
        };
        let Type::Enum(e) = &found else {
            if found != Type::Never {
                let found = self.full(&found);
                self.error("C041", span, format!("{} is not a case of {found}", name.text));
            }
            return inside(self, 0, &nothing);
        };
        if !self.fits(ty, &found, span) {
            return inside(self, 0, &nothing);
        }
        if e.interface && of.is_none() {
            if let Some(pat) = self.class_pattern(e, name, args, span) {
                return pat;
            }
        }
        let Some(index) = e.variants.iter().position(|(n, _)| **n == *name.text) else {
            let names: Vec<&str> = e.variants.iter().map(|(n, _)| &**n).collect();
            let hint = format!("it has {}", names.join(", "));
            self.unknown("C010", &format!("{} has no case \"{}\"", e.name, name.text), &name.text, name.span, &names, &hint);
            return inside(self, 0, &nothing);
        };
        let types = &e.variants[index].1;
        if types.len() != args.len() {
            let hint =
                if args.is_empty() { format!(": write {}({})", name.text, vec!["_"; types.len()].join(", ")) } else { String::new() };
            self.error(
                "C041",
                span,
                format!("{}::{} holds {} values, found {} in the pattern{hint}", e.name, name.text, types.len(), args.len()),
            );
            return inside(self, 0, &nothing);
        }
        inside(self, index as u32, types)
    }

    #[allow(clippy::too_many_arguments)]
    fn record_pat(
        &mut self,
        of: Option<&Name>,
        fields: &[(Name, ast::Pat)],
        rest: bool,
        ty: &Type,
        span: Span,
        mutable: bool,
        choice: bool,
    ) -> Pat {
        let mut own = None;
        if let Some(name) = of {
            match self.opened_named(&name.text, name.span) {
                Some(t @ (Type::Record(_) | Type::Never)) => own = Some(t),
                Some(t) => {
                    self.error("C041", name.span, format!("{t} is not a struct"));
                    own = Some(Type::Never);
                }
                None => {
                    let names = self.struct_names();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    self.unknown("C010", &format!("no struct \"{}\"", name.text), &name.text, name.span, &names, "");
                    own = Some(Type::Never);
                }
            }
        }
        let known = self.known(ty);
        // `Discounted { percent, .. }` for an object that may be a Discounted
        if let (Type::Enum(e), Some(name)) = (&known, of) {
            if let Some(index) = e.variants.iter().position(|(n, _)| e.interface && **n == *name.text) {
                if self.classes.get(&name.text).is_some_and(|c| !c.open) {
                    let inner = e.variants[index].1[0].clone();
                    let pat = self.record_pat(of, fields, rest, &inner, span, mutable, choice);
                    return Pat::Variant(index as u32, vec![pat]);
                }
            }
        }
        let shape: Option<Arc<Shape>> = match (&known, &own) {
            (_, Some(Type::Never)) | (Type::Never, _) => None,
            // The value may be a record without a name and with its fields in another order. Its own type says where they are.
            (Type::Record(have), Some(Type::Record(want)))
                if crate::typing::same_names(have, want) && (have.name.is_none() || have.name == want.name) =>
            {
                Some(have.clone())
            }
            (Type::Record(have), None) => Some(have.clone()),
            (Type::Var(_), None) => {
                self.error("C024", span, "the type of this record cannot be found out: write it, as in |{name}: Row|");
                None
            }
            (_, Some(t)) => {
                let t = t.clone();
                match (self.fits(ty, &t, span), t) {
                    (true, Type::Record(shape)) => Some(shape),
                    _ => None,
                }
            }
            _ => {
                let known = self.full(&known);
                self.error("C041", span, format!("this pattern is for a record, and the value is {known}"));
                None
            }
        };
        let mut out: Vec<(u32, Pat)> = vec![];
        let mut unknown = false;
        for (name, p) in fields {
            if let Some(shape) = &shape {
                self.private_use(&Type::Record(shape.clone()), &name.text, name.span);
            }
            let found = shape.as_ref().and_then(|s| s.index(&name.text).map(|i| (i, s.fields[i].1.clone())));
            if let (None, Some(shape)) = (&found, &shape) {
                unknown = true;
                let names: Vec<&str> = shape.fields.iter().map(|(n, _)| &**n).collect();
                let hint = format!("it has {}", names.join(", "));
                let shown = self.full(&Type::Record(shape.clone()));
                self.unknown("C020", &format!("{shown} has no field \"{}\"", name.text), &name.text, name.span, &names, &hint);
            }
            let (index, ty) = found.unwrap_or((0, Type::Never));
            if ty != Type::Never && out.iter().any(|(i, _)| *i as usize == index) {
                self.error("C011", name.span, format!("{} is there twice", name.text));
            }
            out.push((index as u32, self.pat(p, &ty, mutable, choice)));
        }
        if let (Some(shape), false) = (&shape, rest || unknown) {
            let missing: Vec<&str> =
                shape.fields.iter().filter(|(n, _)| !fields.iter().any(|(f, _)| *f.text == **n)).map(|(n, _)| &**n).collect();
            if !missing.is_empty() {
                self.error("C041", span, format!("the pattern does not name {}: add .. for the rest", missing.join(", ")));
            }
        }
        Pat::Record(out)
    }
}

/// Fits every value without knowing its type.
fn always(pat: &Pat) -> bool {
    match pat {
        Pat::Any | Pat::Bind(_) => true,
        Pat::Tuple(items) => items.iter().all(always),
        Pat::Record(fields) => fields.iter().all(|(_, p)| always(p)),
        _ => false,
    }
}

// ---- which cases are missing ----

/// Examples of values that no pattern fits, at most a few. Empty when every case is covered.
pub fn missing(pats: &[Pat], ty: &Type) -> Vec<String> {
    let rows: Vec<Vec<&Pat>> = pats.iter().map(|p| vec![p]).collect();
    let mut work = 200_000;
    let mut found = search(rows, &[ty], &mut work);
    if work == 0 && found.is_empty() {
        // Too many combinations to look at. The answer that is always safe is that something is missing.
        return vec!["every case (too many combinations to tell)".into()];
    }
    found.truncate(MOST);
    let mut out: Vec<String> = vec![];
    for name in found.into_iter().map(|mut row| row.remove(0)) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

const MOST: usize = 5;
static ANY: Pat = Pat::Any;

fn wild(p: &Pat) -> bool {
    matches!(p, Pat::Any | Pat::Bind(_))
}

/// Rows of patterns, one column for each type. Gives back rows of examples that no row fits.
fn search(mut rows: Vec<Vec<&Pat>>, types: &[&Type], work: &mut usize) -> Vec<Vec<String>> {
    let Some((ty, others)) = types.split_first() else {
        return if rows.is_empty() { vec![vec![]] } else { vec![] };
    };
    *work = work.saturating_sub(rows.len() + 1);
    if *work == 0 {
        return vec![];
    }
    while let Some(i) = rows.iter().position(|r| matches!(r[0], Pat::Or(_))) {
        let row = rows.remove(i);
        if let Pat::Or(items) = row[0] {
            for (j, item) in items.iter().enumerate() {
                let mut one = vec![item];
                one.extend(&row[1..]);
                rows.insert(i + j, one);
            }
        }
    }
    let front = |text: String, found: Vec<Vec<String>>| {
        found.into_iter().map(move |mut row| {
            row.insert(0, text.clone());
            row
        })
    };
    // Every pattern in this column fits everything.
    if rows.iter().all(|r| wild(r[0])) {
        let rest = rows.iter().map(|r| r[1..].to_vec()).collect();
        let found = search(rest, others, work);
        // Naming the cases helps when none of them is there: `match x { }`
        let names: Vec<String> = match cases(ty) {
            Some(cases) if rows.is_empty() && cases.len() > 1 => {
                cases.iter().map(|(name, types)| shown(name, types, &vec!["_".into(); types.len()], ty)).collect()
            }
            _ => vec!["_".into()],
        };
        return names.into_iter().flat_map(|n| front(n, found.clone()).collect::<Vec<_>>()).take(MOST).collect();
    }
    let Some(cases) = cases(ty) else { return numbers(rows, ty, others, work) };
    let mut out = vec![];
    for (index, (name, inner)) in cases.iter().enumerate() {
        let rows = rows.iter().filter_map(|row| {
            let mut one: Vec<&Pat> = match row[0] {
                p if wild(p) => vec![&ANY; inner.len()],
                Pat::Tuple(items) => items.iter().collect(),
                Pat::Variant(i, items) if *i as usize == index => items.iter().collect(),
                Pat::Record(fields) => {
                    let mut all = vec![&ANY; inner.len()];
                    for (i, p) in fields {
                        *all.get_mut(*i as usize)? = p;
                    }
                    all
                }
                Pat::Literal(Value::Bool(b)) if usize::from(*b) == index => vec![],
                Pat::Literal(Value::Unit) => vec![],
                _ => return None,
            };
            one.resize(inner.len(), &ANY);
            one.extend(&row[1..]);
            Some(one)
        });
        let rows = rows.collect();
        let types: Vec<&Type> = inner.iter().chain(others.iter().copied()).collect();
        for mut row in search(rows, &types, work) {
            let rest = row.split_off(inner.len());
            row = vec![shown(name, inner, &row, ty)];
            row.extend(rest);
            out.push(row);
        }
        if out.len() >= MOST {
            break;
        }
    }
    out
}

/// Numbers and text, which have no list of cases. Whole numbers may still be covered by ranges.
fn numbers(rows: Vec<Vec<&Pat>>, ty: &Type, others: &[&Type], work: &mut usize) -> Vec<Vec<String>> {
    let part = |keep: &dyn Fn(&Pat) -> bool| rows.iter().filter(|r| wild(r[0]) || keep(r[0])).map(|r| r[1..].to_vec()).collect::<Vec<_>>();
    let ends = |p: &Pat| match p {
        Pat::Literal(Value::Int(i)) => Some((*i, *i)),
        Pat::Range(a, b) => Some((*a, *b)),
        _ => None,
    };
    let mut spans: Vec<(i64, i64)> = rows.iter().filter_map(|r| ends(r[0])).collect();
    spans.sort_unstable();
    // The first number that no literal and no range has.
    let mut next = Some(i64::MIN);
    let mut free = None;
    for (from, to) in &spans {
        match next {
            Some(n) if *from > n => {
                free = Some(from - 1);
                break;
            }
            Some(n) if *to >= n => next = to.checked_add(1),
            _ => {}
        }
    }
    let free = free.or(next);
    if *ty != Type::Int || free.is_some() {
        let text = match free {
            Some(n) if *ty == Type::Int && spans.iter().any(|(a, b)| a != b) => n.to_string(),
            _ => "_".to_string(),
        };
        let found = search(part(&|_| false), others, work);
        return found.into_iter().map(|row| [vec![text.clone()], row].concat()).collect();
    }
    // Every number is somewhere: each part between two ends is a case of its own.
    let mut starts: Vec<i64> = spans.iter().flat_map(|(a, b)| [Some(*a), b.checked_add(1)]).flatten().collect();
    starts.sort_unstable();
    starts.dedup();
    let mut out = vec![];
    for n in starts {
        let rest = part(&|p| ends(p).is_some_and(|(a, b)| a <= n && n <= b));
        out.extend(search(rest, others, work).into_iter().map(|row| [vec![n.to_string()], row].concat()));
        if out.len() >= MOST {
            break;
        }
    }
    out
}

/// Every case of a type with its parts, or None when they cannot be listed.
fn cases(ty: &Type) -> Option<Vec<(String, Vec<Type>)>> {
    let name = |n: &str| n.to_string();
    Some(match ty {
        Type::Unit => vec![(name("()"), vec![])],
        Type::Bool => vec![(name("false"), vec![]), (name("true"), vec![])],
        Type::Tuple(items) => vec![(String::new(), items.clone())],
        Type::Record(shape) => vec![(String::new(), shape.fields.iter().map(|(_, t)| t.clone()).collect())],
        Type::Option(t) => vec![(name("None"), vec![]), (name("Some"), vec![(**t).clone()])],
        Type::Result(t, e) => vec![(name("Ok"), vec![(**t).clone()]), (name("Err"), vec![(**e).clone()])],
        // The cases of an interface are written without its name.
        Type::Enum(e) if e.interface => e.variants.iter().map(|(n, args)| (n.to_string(), args.clone())).collect(),
        Type::Enum(e) => e.variants.iter().map(|(n, args)| (format!("{}::{n}", e.name), args.clone())).collect(),
        _ => return None,
    })
}

fn shown(name: &str, inner: &[Type], parts: &[String], ty: &Type) -> String {
    match ty {
        Type::Tuple(_) if parts.iter().all(|p| p == "_") => "_".into(),
        Type::Tuple(_) => format!("({})", parts.join(", ")),
        Type::Record(shape) => {
            let fields: Vec<String> =
                shape.fields.iter().zip(parts).filter(|(_, p)| *p != "_").map(|((n, _), p)| format!("{n}: {p}")).collect();
            if fields.is_empty() {
                return "_".into();
            }
            let rest = if fields.len() < parts.len() { ", .." } else { "" };
            format!("{}{{{}{rest}}}", shape.name.as_deref().map_or(String::new(), |n| format!("{n} ")), fields.join(", "))
        }
        _ if inner.is_empty() => name.into(),
        _ => format!("{name}({})", parts.join(", ")),
    }
}
