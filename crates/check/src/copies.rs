//! Functions with type parameters. A body is checked once, with its `T` as a type that is only equal to itself. What it needs of a `T`
//! is found out and has to be fulfilled by each call, and every set of types in use gets a copy of the body with the types put in.
use crate::typing::HOLE;
use crate::wants::Want;
use crate::{typing, Cx};
use std::collections::HashMap;
use std::sync::Arc;
use tanda_core::hir::{Arg, Expr, ExprKind, Func, Lambda, Part, Place, Step};
use tanda_core::types::Shape;
use tanda_core::{Diag, Span, Type};

/// The most parts that one type of a copy can have. A function that calls itself with `[T]` would never come to an end.
const MOST_PARTS: usize = 256;
/// The most expressions in all copies together.
const MOST_COPIED: usize = 200_000;
/// The most parts that the types of these expressions have together. A short program can have few expressions with huge types.
const MOST_TYPED: usize = 1_000_000;

/// A call of a function with type parameters, or such a function as a value.
#[derive(Clone)]
pub struct Site {
    /// The function around it, when that has type parameters itself
    owner: Option<u32>,
    func: u32,
    types: Vec<Type>,
    span: Span,
}

/// What a body needs of one of its type parameters, and the place where it does.
#[derive(Clone)]
pub struct Cond {
    want: Want,
    letter: Arc<str>,
    span: Span,
}

impl Cx<'_> {
    /// New open types for the type parameters of a function: its parameters, its result, and the number that stands for the function
    /// in the tree. `written` are the types in `first::<Int>`. A function without type parameters stays what it is.
    pub fn used(&mut self, index: u32, written: &[Type], span: Span) -> (Vec<(String, Type)>, Type, u32) {
        let sig = &self.sigs[index as usize];
        let (params, result) = (sig.params.clone(), sig.result.clone());
        if sig.letters.is_empty() {
            if !written.is_empty() {
                let msg = format!("{} takes no types", sig.name);
                self.error("C022", span, msg);
            }
            return (params, result, index);
        }
        let (name, letters) = (sig.name.clone(), sig.letters.clone());
        let types: Vec<(Arc<str>, Type)> = letters.iter().filter(|l| l.1.is_none()).map(|l| (l.0.clone(), self.fresh())).collect();
        // In Rust the types of functions, F: Fn(T), are counted too, and are always `_`.
        let given: Vec<&Type> = match written.len() == letters.len() {
            true => written.iter().zip(&letters).filter(|(_, l)| l.1.is_none()).map(|(t, _)| t).collect(),
            false => written.iter().collect(),
        };
        if !given.is_empty() && given.len() != types.len() {
            let takes = crate::expr::count(types.len(), "type");
            self.error("C022", span, format!("{name} takes {takes}, found {}", given.len()));
        } else {
            for (ty, (_, open)) in given.into_iter().zip(&types) {
                self.unify(open, ty);
            }
        }
        let params = params.into_iter().map(|(name, ty)| (name, put(&ty, &types))).collect();
        let result = put(&result, &types);
        // `F: Fn(Int) -> Int` alone needs no copies.
        if types.is_empty() {
            return (params, result, index);
        }
        self.f.uses.push((index, types.into_iter().map(|t| t.1).collect(), span));
        (params, result, HOLE | (self.f.uses.len() - 1) as u32)
    }

    /// At the end of a body the types of a call are known, or nobody knows them.
    pub fn site(&mut self, id: u32) -> u32 {
        if id & HOLE == 0 {
            return id;
        }
        let (func, types, span) = self.f.uses[(id & !HOLE) as usize].clone();
        let sig = &self.sigs[func as usize];
        let (name, letters) = (sig.name.clone(), sig.letters.clone());
        let letters: Vec<&Arc<str>> = letters.iter().filter(|l| l.1.is_none()).map(|l| &l.0).collect();
        let unknown = types.iter().position(|t| self.is_unknown(t));
        if let (Some(i), true) = (unknown, self.f.clean) {
            let types: Vec<String> =
                types.iter().map(|t| if self.is_unknown(t) { "Int".into() } else { self.closed(t).to_string() }).collect();
            let write = if self.text(span).ends_with(')') {
                format!("write {name}::<{}>(...)", types.join(", "))
            } else {
                "call it in a lambda with types, as in |x: Int|".to_string()
            };
            self.error("C024", span, format!("the type {} of {name} cannot be found out: {write}", letters[i]));
        }
        if unknown.is_some() {
            // One message is enough: what the function needs of it is not asked.
            return func;
        }
        let types = types.iter().map(|t| self.closed(t)).collect();
        self.sites.push(Site { owner: self.owner, func, types, span });
        HOLE | (self.sites.len() - 1) as u32
    }

    /// The function that is being checked needs this of its type parameter.
    pub fn needs(&mut self, want: Want, letter: Arc<str>, span: Span) {
        if let Some(owner) = self.owner {
            self.add(owner, Cond { want, letter, span });
        }
    }

    fn add(&mut self, func: u32, cond: Cond) -> bool {
        let all = self.conds.entry(func).or_default();
        let new = !all.iter().any(|c| c.want == cond.want && c.letter == cond.letter);
        if new {
            all.push(cond);
        }
        new
    }

    /// Hands on what functions need to the ones that call them, until nothing is added, and then looks at every call.
    pub fn conditions(&mut self) {
        let sites = std::mem::take(&mut self.sites);
        loop {
            let mut more = false;
            for site in sites.iter().filter(|s| s.owner.is_some()) {
                for (cond, ty) in self.asked(site) {
                    let mut open = vec![];
                    cond.want.holds(&ty, &mut open);
                    for (want, letter) in open {
                        more |= self.add(site.owner.unwrap_or_default(), Cond { want, letter, span: site.span });
                    }
                }
            }
            if !more {
                break;
            }
        }
        for site in &sites {
            for (cond, ty) in self.asked(site) {
                if !cond.want.holds(&ty, &mut vec![]) {
                    let name = &self.sigs[site.func as usize].name;
                    let (needs, lacks) = cond.want.words(&cond.letter, &ty);
                    let msg = format!("{name} needs {needs}, because of {}, and {lacks}", self.reason(cond.span));
                    // `print(top([|x| x]))`: that its result cannot be shown is the same mistake.
                    let shown = format!("{ty} cannot be shown as text");
                    self.errors.retain(|d| d.msg != shown || d.span.start > site.span.start || d.span.end < site.span.end);
                    self.error("C023", site.span, msg);
                    // One reason for each call is enough.
                    break;
                }
            }
        }
        self.sites = sites;
    }

    /// What the function of a call needs, with the types that it gets there
    fn asked(&self, site: &Site) -> Vec<(Cond, Type)> {
        let letters = self.sigs[site.func as usize].letters.iter().filter(|l| l.1.is_none());
        let types: Vec<(&Arc<str>, &Type)> = letters.map(|l| &l.0).zip(&site.types).collect();
        let conds = self.conds.get(&site.func).into_iter().flatten();
        conds.filter_map(|c| Some((c.clone(), types.iter().find(|(l, _)| **l == c.letter)?.1.clone()))).collect()
    }

    /// `` `a > b` in line 3 ``
    fn reason(&self, span: Span) -> String {
        let text = self.text(span).split_whitespace().collect::<Vec<_>>().join(" ");
        let text = match text.char_indices().nth(40) {
            Some((end, _)) => format!("{}...", &text[..end]),
            None => text,
        };
        let line = self.files.place(span).0;
        match self.files.other(span) {
            Some(file) => format!("`{text}` in line {line} of {file}"),
            None => format!("`{text}` in line {line}"),
        }
    }

    /// The functions of the finished program: those without type parameters, and then the copies of the others.
    pub fn copies(&mut self, written: &[Func], main: &mut Func, tests: &mut [(String, Func)]) -> Vec<Func> {
        let letters: Vec<Vec<Arc<str>>> =
            self.sigs.iter().map(|s| s.letters.iter().filter(|l| l.1.is_none()).map(|l| l.0.clone()).collect()).collect();
        let mut plain = 0;
        let mut numbers = vec![];
        for letters in &letters {
            numbers.push(plain);
            plain += u32::from(letters.is_empty());
        }
        let mut copies = Copies {
            sites: &self.sites,
            numbers,
            plain,
            made: HashMap::new(),
            todo: vec![],
            size: 0,
            typed: 0,
            now: (0, Span::default()),
            error: None,
        };
        let mut funcs = vec![];
        for (func, _) in written.iter().zip(&letters).filter(|(_, l)| l.is_empty()) {
            let mut func = func.clone();
            copies.func(&mut func, &[]);
            funcs.push(func);
        }
        copies.func(main, &[]);
        tests.iter_mut().for_each(|t| copies.func(&mut t.1, &[]));
        copies.size = 0;
        let mut next = 0;
        while let (Some((index, types, span)), None) = (copies.todo.get(next).cloned(), &copies.error) {
            copies.now = (index, span);
            let mut func = written[index as usize].clone();
            let env: Vec<_> = letters[index as usize].iter().cloned().zip(types).collect();
            copies.func(&mut func, &env);
            funcs.push(func);
            next += 1;
        }
        if let Some((why, func, span)) = copies.error {
            let name = &self.sigs[func as usize].name;
            let same: Vec<&Vec<Type>> = copies.todo.iter().filter(|t| t.0 == func).map(|t| &t.1).collect();
            let show = |types: &&Vec<Type>| types.iter().map(Type::to_string).collect::<Vec<_>>().join(", ");
            let msg = match why {
                Why::Large if same.is_empty() => {
                    format!("a T of {name} has more than {MOST_PARTS} parts here: declare a struct, which counts as one")
                }
                Why::Large => {
                    let some: Vec<String> = same.iter().take(3).map(show).collect();
                    format!("{name} calls itself with a larger type each time, and never ends: {} ...", some.join(", then "))
                }
                Why::Many => {
                    let times = crate::expr::count(same.len(), "time");
                    format!("the copies of functions with type parameters are too many, or their types too large: {name} is there {times}")
                }
            };
            self.errors.push(Diag::new("C025", span, msg));
        }
        funcs
    }

    /// Is there a part that nobody said anything about?
    fn is_unknown(&self, ty: &Type) -> bool {
        let known = self.full(ty);
        let mut found = false;
        parts(&known, &mut |t| {
            if let Type::Var(v) = t {
                found |= self.f.vars[*v as usize].default.is_none();
            }
        });
        found
    }
}

enum Why {
    Large,
    Many,
}

/// What each letter is in a copy
type Env = [(Arc<str>, Type)];

struct Copies<'c> {
    sites: &'c [Site],
    /// The new number of each function without type parameters
    numbers: Vec<u32>,
    /// How many of them there are. The copies come after them.
    plain: u32,
    made: HashMap<(u32, Vec<Type>), u32>,
    /// What has to be made, with the call that was the first to need it
    todo: Vec<(u32, Vec<Type>, Span)>,
    /// Expressions in the copies
    size: usize,
    /// Parts of the types in the copies
    typed: usize,
    /// The copy that is being made
    now: (u32, Span),
    error: Option<(Why, u32, Span)>,
}

impl Copies<'_> {
    fn number(&mut self, id: u32, env: &Env) -> u32 {
        if id & HOLE == 0 {
            return self.numbers[id as usize];
        }
        let site = &self.sites[(id & !HOLE) as usize];
        // They are counted before they are made.
        if weight(&site.types, env, MOST_PARTS) > MOST_PARTS {
            self.error.get_or_insert((Why::Large, site.func, site.span));
            return 0;
        }
        let types: Vec<Type> = site.types.iter().map(|t| put(t, env)).collect();
        if self.size > MOST_COPIED {
            self.error.get_or_insert((Why::Many, site.func, site.span));
            return 0;
        }
        *self.made.entry((site.func, types)).or_insert_with_key(|key| {
            self.todo.push((key.0, key.1.clone(), site.span));
            self.plain + self.todo.len() as u32 - 1
        })
    }

    /// Puts the types of the copy into this one, or notes that they are too many.
    fn put(&mut self, ty: &mut Type, env: &Env) {
        if env.is_empty() || self.error.is_some() {
            return;
        }
        self.typed += weight([&*ty], env, MOST_TYPED);
        if self.typed > MOST_TYPED {
            self.error = Some((Why::Many, self.now.0, self.now.1));
            return;
        }
        *ty = put(ty, env);
    }

    fn func(&mut self, f: &mut Func, env: &Env) {
        f.types.iter_mut().chain([&mut f.result]).for_each(|t| self.put(t, env));
        f.requires.iter_mut().chain(&mut f.ensures).for_each(|e| self.expr(e, env));
        self.expr(&mut f.body, env);
    }

    fn place(&mut self, place: &mut Place, env: &Env) {
        for step in &mut place.path {
            if let Step::Index(e) = step {
                self.expr(e, env);
            }
        }
    }

    fn all<'e>(&mut self, list: impl IntoIterator<Item = &'e mut Expr>, env: &Env) {
        list.into_iter().for_each(|e| self.expr(e, env));
    }

    fn expr(&mut self, e: &mut Expr, env: &Env) {
        self.size += 1;
        if self.error.is_some() {
            return;
        }
        self.put(&mut e.ty, env);
        match &mut e.kind {
            ExprKind::Const(_) | ExprKind::Local(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {}
            ExprKind::FuncRef(id) => *id = self.number(*id, env),
            ExprKind::Call(id, args) => {
                *id = self.number(*id, env);
                self.all(args, env);
            }
            ExprKind::Lend(id, args) => {
                *id = self.number(*id, env);
                self.args(args, env);
            }
            ExprKind::Extern(_, args) => self.args(args, env),
            ExprKind::Block { items, .. }
            | ExprKind::List(items)
            | ExprKind::Tuple(items)
            | ExprKind::Record(items)
            | ExprKind::Variant(_, items) => self.all(items, env),
            ExprKind::Let { value: a, .. }
            | ExprKind::Unary(_, a)
            | ExprKind::IntToFloat(a)
            | ExprKind::RangeToList(a)
            | ExprKind::Field(a, _)
            | ExprKind::JsonField(a, _)
            | ExprKind::Propagate { value: a, .. }
            | ExprKind::Try(a) => self.expr(a, env),
            ExprKind::ToJson(a) => {
                self.expr(a, env);
                // A T that is Json already
                if a.ty == Type::Json {
                    let inner = std::mem::replace(&mut **a, typing::bad(e.span));
                    *e = inner;
                }
            }
            ExprKind::Assign { place, value, .. } => {
                self.place(place, env);
                self.expr(value, env);
            }
            ExprKind::Binary(_, a, b)
            | ExprKind::Index(a, b)
            | ExprKind::Slice(a, b)
            | ExprKind::While(a, b)
            | ExprKind::Range { from: a, to: b, .. }
            | ExprKind::For { iter: a, body: b, .. } => {
                self.expr(a, env);
                self.expr(b, env);
            }
            ExprKind::CallValue(f, args) => {
                self.expr(f, env);
                self.all(args, env);
            }
            ExprKind::Within { parts, body } => {
                for one in parts {
                    self.put(&mut one.ty, env);
                    self.place(&mut one.place, env);
                }
                self.expr(body, env);
            }
            ExprKind::Builtin { types, change, args, .. } => {
                types.iter_mut().for_each(|t| self.put(t, env));
                change.iter_mut().for_each(|p| self.place(p, env));
                self.all(args, env);
            }
            ExprKind::Lambda(lambda) => {
                let lambda: &mut Lambda = Arc::make_mut(lambda);
                self.expr(&mut lambda.body, env);
            }
            ExprKind::Map(items) => items.iter_mut().for_each(|(k, v)| {
                self.expr(k, env);
                self.expr(v, env);
            }),
            ExprKind::Update { base, fields } => {
                self.expr(base, env);
                self.all(fields.iter_mut().map(|f| &mut f.1), env);
            }
            ExprKind::If(cond, then, other) => {
                self.expr(cond, env);
                self.expr(then, env);
                self.all(other.as_deref_mut(), env);
            }
            ExprKind::Match { value, arms } => {
                self.expr(value, env);
                for arm in arms {
                    self.all(&mut arm.guard, env);
                    self.expr(&mut arm.body, env);
                }
            }
            ExprKind::Return(value) => self.all(value.as_deref_mut(), env),
            ExprKind::Assert { cond, msg, .. } => {
                self.expr(cond, env);
                self.all(msg.as_deref_mut(), env);
            }
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let Part::Value(e, _) = part {
                        self.expr(e, env);
                    }
                }
            }
        }
    }

    fn args(&mut self, args: &mut [Arg], env: &Env) {
        args.iter_mut().for_each(|arg| match arg {
            Arg::Value(e) => self.expr(e, env),
            Arg::Place(place) => self.place(place, env),
        });
    }
}

/// The type with other types for its letters
pub fn put(ty: &Type, env: &Env) -> Type {
    let go = |t: &Type| Box::new(put(t, env));
    match ty {
        _ if env.is_empty() => ty.clone(),
        Type::Letter(name) => env.iter().find(|(l, _)| l == name).map_or_else(|| ty.clone(), |(_, t)| t.clone()),
        Type::List(t) => Type::List(go(t)),
        Type::Option(t) => Type::Option(go(t)),
        Type::Map(k, v) => Type::Map(go(k), go(v)),
        Type::Result(t, e) => Type::Result(go(t), go(e)),
        Type::Tuple(items) => Type::Tuple(items.iter().map(|t| put(t, env)).collect()),
        Type::Fn(params, r) => Type::Fn(params.iter().map(|t| put(t, env)).collect(), go(r)),
        Type::Record(s) if s.name.is_none() => {
            let fields = s.fields.iter().map(|(n, t)| (n.clone(), put(t, env))).collect();
            Type::Record(Arc::new(Shape { name: None, fields }))
        }
        other => other.clone(),
    }
}

/// How many parts these types have with the types of the copy in them. It stops counting after `most`.
fn weight<'t>(types: impl IntoIterator<Item = &'t Type>, env: &'t Env, most: usize) -> usize {
    let put = |t: &Type| if let Type::Letter(name) = t { env.iter().find(|(l, _)| l == name).map(|(_, t)| t) } else { None };
    types.into_iter().fold(0, |sum, ty| if sum > most { sum } else { sum + count(ty, &put, most - sum) })
}

/// The parts of a type, where what stands for another type is counted as that one. It stops counting after `most`.
pub fn count<'t>(ty: &'t Type, stands: &dyn Fn(&Type) -> Option<&'t Type>, most: usize) -> usize {
    let ty = match stands(ty) {
        // What is put in for a letter has letters of the caller, which are not looked at again.
        Some(ty) if matches!(ty, Type::Var(_)) => return count(ty, stands, most),
        Some(ty) => ty,
        None => ty,
    };
    let mut sum = 1;
    let mut add = |ty: &'t Type| {
        if sum <= most {
            sum += count(ty, stands, most - sum);
        }
    };
    match ty {
        Type::List(t) | Type::Option(t) => add(t),
        Type::Map(a, b) | Type::Result(a, b) => [a, b].into_iter().for_each(|t| add(t)),
        Type::Tuple(items) => items.iter().for_each(add),
        Type::Fn(params, r) => params.iter().chain([&**r]).for_each(add),
        Type::Record(s) if s.name.is_none() => s.fields.iter().for_each(|(_, t)| add(t)),
        _ => {}
    }
    sum
}

/// Every part of a type that was written there. What is inside of a struct or enum with a name does not count.
fn parts(ty: &Type, each: &mut dyn FnMut(&Type)) {
    each(ty);
    match ty {
        Type::List(t) | Type::Option(t) => parts(t, each),
        Type::Map(a, b) | Type::Result(a, b) => {
            parts(a, each);
            parts(b, each);
        }
        Type::Tuple(items) => items.iter().for_each(|t| parts(t, each)),
        Type::Fn(params, r) => {
            params.iter().for_each(|t| parts(t, each));
            parts(r, each);
        }
        Type::Record(s) if s.name.is_none() => s.fields.iter().for_each(|(_, t)| parts(t, each)),
        _ => {}
    }
}
