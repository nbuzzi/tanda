//! Names of `for`, `match` and `if let` that stand for a part of a place, and what may be done with the place meanwhile.
use crate::expr::{is_place, root, Spot, Walk};
use crate::typing::{cst, ex, Local, Origin, HOLE};
use crate::Cx;
use tanda_core::ast::{self, ExprKind as A};
use tanda_core::hir::{Expr, ExprKind, Lent, Pat, Place, Step};
use tanda_core::{Diag, Span, Type, Value};

/// What stands after `match` or after the `in` of a `for`, when it is about a place.
pub struct Head<'e> {
    pub place: &'e ast::Expr,
    /// It says `&mut`, or needs not to.
    pub marked: bool,
    /// Only the values of a map
    pub values: bool,
    /// With `.enumerate()`
    pub counts: bool,
    /// What makes it a marked one
    pub repair: (Span, &'static str),
}

/// How a `for` gets the parts of its pattern.
pub struct Over {
    /// For the position, with `.enumerate()`
    count: Pat,
    /// For the key of a map
    key: Pat,
    item: Pat,
    map: bool,
}

/// A place whose parts are lent. What the bodies change is known only at the end, when every type is.
pub struct Lending {
    spot: Spot,
    over: Option<Over>,
    /// One for each arm
    turns: Vec<usize>,
}

/// One arm, or the body of a loop
pub struct Turn {
    /// The variable: its frame and slot
    owner: (usize, u32),
    way: Vec<Option<String>>,
    text: String,
    looped: bool,
    /// A name that is itself lent, when the place is a part of that
    parent: Option<(usize, u32)>,
    /// Why nothing in the place can change
    problem: Option<Diag>,
    names: Vec<Part>,
    changed: Vec<u32>,
    /// Where the place is used meanwhile, and whether it gets a new value there
    uses: Vec<(Span, bool)>,
    /// Its guard is being looked at.
    guard: bool,
}

/// A name of a pattern, and the way to its value.
#[derive(Clone)]
struct Part {
    slot: u32,
    name: String,
    ty: Type,
    way: Vec<Step>,
}

/// The names of the fields on the way to a place. None for an item.
fn way(e: &ast::Expr) -> Vec<Option<String>> {
    match &e.kind {
        A::Lent(e) => way(e),
        A::Field(e, name) => [way(e), vec![Some(name.text.clone())]].concat(),
        A::TupleField(e, i) => [way(e), vec![Some(i.to_string())]].concat(),
        A::Index(e, _) => [way(e), vec![None]].concat(),
        _ => vec![],
    }
}

/// `xs.iter_mut()`: the span of the method, and what it is called on
fn plain_call<'e>(e: &'e ast::Expr, names: &[&str]) -> Option<(Span, &'e ast::Expr)> {
    match &e.kind {
        A::Method { recv, name, types, args } if types.is_empty() && args.is_empty() && names.contains(&name.text.as_str()) => {
            Some((name.span, recv))
        }
        _ => None,
    }
}

impl Cx<'_> {
    /// `looped`: it stands in a `for`, where methods are allowed that say how to go over the place.
    pub fn head<'e>(&self, e: &'e ast::Expr, looped: bool) -> Option<Head<'e>> {
        let start = |e: &ast::Expr| {
            let at = Span { start: e.span.start, end: e.span.start };
            let behind = self.source[..at.start as usize].ends_with('&');
            (at, if behind { "mut " } else { "&mut " })
        };
        let end = |e: &ast::Expr| Span { start: e.span.end, end: e.span.end };
        let own = |name: &str| self.funcs.contains_key(name);
        let none = (e.span, "");
        let (counts, inner) = match plain_call(e, &["enumerate"]).filter(|_| looped && !own("enumerate")) {
            Some((_, inner)) => (true, inner),
            None => (false, e),
        };
        let head = |place, marked, values, repair| Head { place, marked, values, counts, repair };
        let found = if let Some((_, of)) = plain_call(inner, &["iter_mut"]).filter(|_| looped && !own("iter_mut")) {
            head(of, true, false, none)
        } else if let Some((_, of)) = plain_call(inner, &["values_mut"]).filter(|_| looped) {
            head(of, true, true, none)
        } else if let Some((at, of)) = plain_call(inner, &["iter"]).filter(|_| looped && !own("iter")) {
            head(of, false, false, (at, "iter_mut"))
        } else if let Some((at, of)) = plain_call(inner, &["values"]).filter(|_| looped && !own("values")) {
            head(of, false, true, (at, "values_mut"))
        } else if let A::Lent(of) = &inner.kind {
            head(of, true, false, none)
        } else {
            head(inner, false, false, if counts { (end(inner), ".iter_mut()") } else { start(inner) })
        };
        let place = found.place.plain();
        let local = self.peek(root(place)).filter(|_| is_place(place))?;
        // `self` says in its own mark whether it can change.
        let whole = matches!(place.kind, A::Name(_)) && (local.lent || local.name == "self" && local.param_of.is_some());
        Some(Head { place, marked: found.marked || whole && !counts, ..found })
    }

    /// The names of a pattern whose value is a part of the place. `from` is the first one of its locals.
    fn parts(&self, pat: &Pat, ty: &Type, from: usize) -> Vec<Part> {
        let mut out = vec![];
        self.part(pat, ty, &mut vec![], &mut out);
        let locals = self.f.frames.last().map_or(&[][..], |f| &f.locals[from..]);
        for part in &mut out {
            if let Some(local) = locals.iter().find(|l| l.slot == part.slot) {
                part.name = local.name.clone();
            }
        }
        out
    }

    fn part(&self, pat: &Pat, ty: &Type, way: &mut Vec<Step>, out: &mut Vec<Part>) {
        let ty = self.shallow(ty);
        let mut inside = |step: Step, pat: &Pat, ty: &Type| {
            way.push(step);
            self.part(pat, ty, way, out);
            way.pop();
        };
        match (pat, &ty) {
            (Pat::Bind(slot), _) => out.push(Part { slot: *slot, name: String::new(), ty, way: way.clone() }),
            (Pat::Tuple(pats), Type::Tuple(types)) => {
                (0..).zip(pats).zip(types).for_each(|((i, p), t)| inside(Step::Field(i), p, t));
            }
            (Pat::Record(fields), Type::Record(shape)) => {
                fields.iter().for_each(|(i, p)| inside(Step::Field(*i), p, &shape.fields[*i as usize].1));
            }
            (Pat::Variant(case, pats), _) => {
                (0..).zip(pats).zip(variant_types(&ty, *case)).for_each(|((i, p), t)| inside(Step::Case(i), p, &t));
            }
            _ => {}
        }
    }

    pub fn lending(&mut self, spot: Spot) -> usize {
        self.f.lendings.push(Some(Lending { spot, over: None, turns: vec![] }));
        self.f.lendings.len() - 1
    }

    /// The pattern of an arm was read. Its names are the locals from this one on.
    pub fn arm(&mut self, lending: usize, head: &Head, pat: &Pat, from: usize) -> usize {
        let Some(Some(one)) = self.f.lendings.get(lending) else { return 0 };
        let ty = one.spot.ty.clone();
        let parts = self.parts(pat, &ty, from);
        self.turn(lending, head, parts, false, from)
    }

    /// The same for a `for` over a list or a map.
    pub fn turns(&mut self, lending: usize, head: &Head, pat: &Pat, from: usize) -> usize {
        let Some(Some(one)) = self.f.lendings.get(lending) else { return 0 };
        let ty = self.shallow(&one.spot.ty);
        let (count, rest) = match pat {
            Pat::Tuple(pats) if head.counts && pats.len() == 2 => (pats[0].clone(), pats[1].clone()),
            _ if head.counts => (Pat::Any, Pat::Any),
            _ => (Pat::Any, pat.clone()),
        };
        let (key, item, of) = match (&ty, rest) {
            (Type::List(t), rest) => (Pat::Any, rest, (**t).clone()),
            (Type::Map(_, v), rest) if head.values => (Pat::Any, rest, (**v).clone()),
            (Type::Map(_, v), Pat::Tuple(pats)) if pats.len() == 2 => (pats[0].clone(), pats[1].clone(), (**v).clone()),
            _ => (Pat::Any, Pat::Any, Type::Never),
        };
        let parts = self.parts(&item, &of, from);
        if let Some(Some(one)) = self.f.lendings.get_mut(lending) {
            one.over = Some(Over { count, key, item, map: matches!(ty, Type::Map(..)) });
        }
        self.turn(lending, head, parts, true, from)
    }

    fn turn(&mut self, lending: usize, head: &Head, names: Vec<Part>, looped: bool, from: usize) -> usize {
        let id = self.f.turns.len();
        let Some(Some(one)) = self.f.lendings.get_mut(lending) else { return id };
        one.turns.push(id);
        let (parent, problem) = (one.spot.part, one.spot.problem.clone());
        for local in &mut self.frame().locals[from..] {
            if names.iter().any(|p| p.slot == local.slot) {
                (local.part, local.lent) = (Some(id), true);
            } else {
                let why = "is a copy: for lends the items of a list and the values of a map, and no position, key or character";
                local.why = Some((why.to_string(), None));
            }
        }
        let owner = self.whose(root(head.place), from).unwrap_or_default();
        let (way, text) = (way(head.place), self.text(head.place.span).to_string());
        self.f.turns.push(Turn { owner, way, text, looped, parent, problem, names, changed: vec![], uses: vec![], guard: false });
        id
    }

    pub fn guarded(&mut self, turn: usize, guard: bool) {
        self.f.turns[turn].guard = guard;
    }

    /// The variable of this name, without those of the innermost frame from `from` on: in `if let Some(t) = &mut t` the place is the
    /// `t` outside, when the one of the pattern is there already.
    fn whose(&self, name: &str, from: usize) -> Option<(usize, u32)> {
        let mut limit = from;
        self.f.frames.iter().rev().find_map(|f| {
            let seen = &f.locals[..std::mem::replace(&mut limit, usize::MAX).min(f.locals.len())];
            seen.iter().rev().find(|l| l.name == name).map(|l| (f.id, l.slot))
        })
    }

    /// Why a name that stands for a part cannot change
    pub fn part_problem(&self, local: &Local, turn: usize, span: Span) -> Option<Diag> {
        let turn = &self.f.turns[turn];
        if turn.guard {
            let msg = format!("the condition of an arm cannot change anything: change {} after the =>", local.name);
            return Some(Diag::new("C030", span, msg));
        }
        turn.problem.clone()
    }

    /// The place of something that changes. It is not only looked at.
    pub fn taken(&mut self, spot: Spot) -> Place {
        let mut part = spot.part;
        while let Some((turn, slot)) = part {
            let turn = &mut self.f.turns[turn];
            if !turn.changed.contains(&slot) {
                turn.changed.push(slot);
            }
            part = turn.parent;
        }
        spot.place()
    }

    /// Notes that a place is used, for the parts of it that are lent now.
    pub fn touch(&mut self, e: &ast::Expr) {
        if self.f.open.is_empty() {
            return;
        }
        let Some(owner) = self.whose(root(e), usize::MAX) else { return };
        let steps = way(e);
        for i in 0..self.f.open.len() {
            let turn = &mut self.f.turns[self.f.open[i]];
            let same = |(a, b): (&Option<String>, &Option<String>)| a.is_none() || b.is_none() || a == b;
            if turn.owner == owner && turn.way.iter().zip(&steps).all(same) {
                turn.uses.push((e.span, false));
            }
        }
    }

    /// The last use of this place gives it a new value.
    pub fn given_anew(&mut self, at: Span) {
        for turn in &mut self.f.turns {
            turn.uses.iter_mut().filter(|(span, _)| *span == at).for_each(|(_, new)| *new = true);
        }
    }

    /// Reports what was done with a place while a part of it was lent.
    pub fn check_turns(&mut self) {
        let mut found = vec![];
        for turn in &self.f.turns {
            let name = turn.names.iter().find(|p| turn.changed.contains(&p.slot));
            let (Some(name), Some((at, new))) = (name, turn.uses.first()) else { continue };
            let (text, name) = (&turn.text, &name.name);
            let hint = match (turn.looped, new) {
                (true, _) => format!("take what you need of it before the for, or write for i in 0..{text}.len() and {text}[i]"),
                (_, true) => format!("give the new value back instead, as in {text} = match {text} {{ ... }}"),
                _ => "take what you need of it before the match".to_string(),
            };
            found.push(Diag::new(
                "C030",
                *at,
                format!("{name} is a part of {text} that changes here, so nothing else can use {text}: {hint}"),
            ));
        }
        self.errors.extend(found);
    }

    // ---- the tree ----

    /// Around a loop or a match, until `lower` knows what its bodies change.
    pub fn lent_later(&self, lending: usize, e: Expr) -> Expr {
        let (ty, span) = (e.ty.clone(), e.span);
        let place = Place { slot: 0, path: vec![], span };
        let mark = Lent { slot: HOLE | lending as u32, ty: Type::Never, place };
        ex(ExprKind::Within { parts: vec![mark], body: Box::new(e) }, ty, span)
    }

    fn slot_of(&mut self, at: usize) -> u32 {
        self.f.slots[at] += 1;
        self.f.slots[at] - 1
    }

    /// The final form of a loop or match that `lent_later` marked, in the frame `at`.
    pub fn lower(&mut self, lending: usize, mut e: Expr, at: usize) -> Expr {
        let Some(Lending { mut spot, over, turns }) = self.f.lendings.get_mut(lending).and_then(Option::take) else { return e };
        if turns.iter().all(|t| self.f.turns[*t].changed.is_empty()) {
            return e;
        }
        let (ty, span) = (e.ty.clone(), e.span);
        let bind = |slot: u32, value: Expr| let_(Pat::Bind(slot), value);
        // The steps to the place are found once, before everything.
        let mut items = vec![];
        for (walk, _) in &mut spot.walks {
            if let Walk::Index(index) = walk {
                if !matches!(index.kind, ExprKind::Const(_)) {
                    let slot = self.slot_of(at);
                    let read = ex(ExprKind::Local(slot), index.ty.clone(), index.span);
                    items.push(bind(slot, std::mem::replace(index, read)));
                }
            }
        }
        match (&mut e.kind, over) {
            (ExprKind::Match { value, arms }, _) => {
                **value = spot.clone().read();
                for (arm, turn) in arms.iter_mut().zip(&turns) {
                    self.around(&mut arm.body, *turn, &spot);
                }
            }
            (ExprKind::For { pat, iter, body }, Some(over)) => {
                let here = spot.span;
                let read = |slot: u32, ty: &Type| ex(ExprKind::Local(slot), ty.clone(), here);
                let (kt, vt) = match self.shallow(&spot.ty) {
                    Type::Map(k, v) => (*k, *v),
                    Type::List(t) => (Type::Int, *t),
                    _ => return e,
                };
                let counts = !matches!(over.count, Pat::Any);
                let (i, k) = (self.slot_of(at), self.slot_of(at));
                let mut first = vec![];
                let keys = over.map.then(|| lib("map.keys", vec![spot.clone().read()], crate::typing::list(kt.clone()), &kt));
                let counted = |of: Expr| {
                    let (from, to) =
                        (Box::new(cst(Value::Int(0), Type::Int, here)), Box::new(lib("list.len", vec![of], Type::Int, &Type::Unit)));
                    ex(ExprKind::Range { from, to, inclusive: false }, Type::Range, here)
                };
                let step = match keys {
                    None => {
                        (*pat, **iter) = (Pat::Bind(i), counted(spot.clone().read()));
                        i
                    }
                    Some(keys) if !counts => {
                        (*pat, **iter) = (Pat::Bind(k), keys);
                        k
                    }
                    Some(keys) => {
                        let (all, of) = (self.slot_of(at), keys.ty.clone());
                        items.push(bind(all, keys));
                        (*pat, **iter) = (Pat::Bind(i), counted(read(all, &of)));
                        let key = ExprKind::Index(Box::new(read(all, &of)), Box::new(read(i, &Type::Int)));
                        first.push(bind(k, ex(key, kt.clone(), here)));
                        k
                    }
                };
                spot.walks.push((Walk::Index(read(step, &kt)), vt.clone()));
                spot.ty = vt;
                for (pat, value) in [(over.count, read(i, &Type::Int)), (over.key, read(k, &kt))] {
                    if !matches!(pat, Pat::Any) {
                        first.push(let_(pat, value));
                    }
                }
                // A single name that is lent needs no copy first.
                let alone = matches!(&over.item, Pat::Bind(slot) if turns.iter().any(|t| self.f.turns[*t].changed.contains(slot)));
                if !alone && !matches!(over.item, Pat::Any) {
                    first.push(let_(over.item, spot.clone().read()));
                }
                for turn in &turns {
                    self.around(body, *turn, &spot);
                }
                if !first.is_empty() {
                    let (of, whole) = (body.ty.clone(), body.span);
                    let last = std::mem::replace(&mut **body, cst(Value::Unit, Type::Unit, whole));
                    first.push(last);
                    **body = ex(ExprKind::Block { items: first, value: true }, of, whole);
                }
            }
            _ => {}
        }
        if items.is_empty() {
            return e;
        }
        items.push(e);
        ex(ExprKind::Block { items, value: true }, ty, span)
    }

    /// Lends to the names that the body changes.
    fn around(&self, body: &mut Expr, turn: usize, spot: &Spot) {
        let turn = &self.f.turns[turn];
        let mut parts = vec![];
        for part in turn.names.iter().filter(|p| turn.changed.contains(&p.slot)) {
            let mut place = spot.clone().place();
            place.path.extend(part.way.iter().cloned());
            parts.push(Lent { slot: part.slot, ty: self.closed(&part.ty), place });
        }
        if parts.is_empty() {
            return;
        }
        let (ty, span) = (body.ty.clone(), body.span);
        let inside = Box::new(std::mem::replace(body, cst(Value::Unit, Type::Unit, span)));
        *body = ex(ExprKind::Within { parts, body: inside }, ty, span);
    }

    /// A name that has the value of a place, and cannot change because its head has no mark.
    /// `over` is the type of what a `for` goes over.
    pub fn could_be_lent(&mut self, head: &Head, pat: &Pat, from: usize, over: Option<&Type>) {
        let mut slots = vec![];
        let mut rest = pat;
        if let (Pat::Tuple(pats), true) = (pat, head.counts) {
            rest = pats.last().unwrap_or(pat);
        }
        slots_of(rest, &mut slots);
        let place = self.text(head.place.span).to_string();
        let json = over == Some(&Type::Json);
        let (at, text) = head.repair;
        let mark = if text.ends_with("mut ") { "&mut" } else { text.trim_start_matches('.').trim_end_matches("()") };
        for local in &mut self.frame().locals[from..] {
            if slots.contains(&local.slot) && json {
                let why = format!("is a copy: Json has no parts that for lends, so write {place}[i] = ... with the position or key");
                local.why = Some((format!("{why}, or let mut {0} = {0}; to change a copy", local.name), None));
            } else if slots.contains(&local.slot) && head.marked {
                // Its mark is there, and what is wrong with the place was said.
                local.why = Some((format!("is a copy: {place} has no parts that can be lent"), None));
            } else if slots.contains(&local.slot) {
                let what = match local.origin {
                    Origin::Case(_) => "what match looks at",
                    _ => "what for goes over",
                };
                let mark = if mark == "&mut" { format!("&mut before {what}") } else { format!(".{mark}() after {what}") };
                local.why = Some((
                    format!("is a copy of a part: write {mark}, to change that, or let mut {0} = {0}; to change a copy", local.name),
                    Some((at, text)),
                ));
            }
        }
    }
}

/// The types of the values in a case
fn variant_types(ty: &Type, case: u32) -> Vec<Type> {
    match ty {
        Type::Option(t) if case == 1 => vec![(**t).clone()],
        Type::Result(t, e) => vec![if case == 0 { (**t).clone() } else { (**e).clone() }],
        Type::Enum(of) => of.variants.get(case as usize).map_or(vec![], |(_, types)| types.clone()),
        _ => vec![],
    }
}

fn slots_of(pat: &Pat, out: &mut Vec<u32>) {
    match pat {
        Pat::Bind(slot) => out.push(*slot),
        Pat::Tuple(pats) | Pat::Variant(_, pats) | Pat::Or(pats) => pats.iter().for_each(|p| slots_of(p, out)),
        Pat::Record(fields) => fields.iter().for_each(|(_, p)| slots_of(p, out)),
        Pat::Any | Pat::Literal(_) | Pat::Range(..) => {}
    }
}

fn let_(pat: Pat, value: Expr) -> Expr {
    let span = value.span;
    ex(ExprKind::Let { pat, value: Box::new(value) }, Type::Unit, span)
}

/// A call of a builtin. `of` is the type of its result that the machine needs, when there is one.
fn lib(name: &str, args: Vec<Expr>, ty: Type, of: &Type) -> Expr {
    let span = args[0].span;
    let types = if *of == Type::Unit { vec![] } else { vec![of.clone()] };
    match crate::builtin(name) {
        Some(id) => ex(ExprKind::Builtin { id, types, change: None, args }, ty, span),
        None => crate::typing::bad(span),
    }
}
