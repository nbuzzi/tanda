//! Where names are read and changed. It is looked at only when a program is refused: a repair must not give a program that is accepted
//! and does something else than its author meant.
use crate::expr::{is_place, root};
use std::collections::{HashMap, HashSet};
use tanda_core::ast::{Block, Expr, ExprKind as A, FnDecl, Part, Pat, PatKind, Program, Stmt};
use tanda_core::{builtins, Diag, Fix, Span};

/// A repair that is only right when the name is used in a certain way
pub struct Doubt {
    /// The place of the message
    pub at: Span,
    /// Where the name begins
    pub name: Span,
    pub kind: Kind,
}

pub enum Kind {
    /// `let e = &mut xs[0]`: `e` is a copy of this place, and the repair writes the place instead in one of the uses.
    Alias(String),
    /// The repair makes it a copy that can change. Somebody has to read it then. The other message, when there is a better one
    Copy(Option<String>),
    /// The repair changes the place that the value is from. Whoever reads the name afterwards may want a copy.
    Part,
    /// The repair makes the parameter one with `&mut`. Then every call needs a place, and the function is no value any more. This repair
    /// makes it a copy that can change.
    Lent(Fix),
}

/// What a function is given somewhere
struct Given<'p> {
    name: &'p str,
    /// After a dot, where only the type says which function it is
    dotted: bool,
    /// `f(x)`, and not `T::f(x)`
    bare: bool,
    /// For each argument whether it is a place that can change. None when the function is used as a value.
    places: Option<Vec<bool>>,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Read,
    /// `n = n + 1` reads n only for itself.
    Own,
    /// With whether the value of the call that changes it is used, as in `let last = xs.pop();`
    Change(bool),
    /// `x.f()`, and the same. The checker knows if that changes x.
    Called(bool),
    Bind,
}

struct Use<'p> {
    /// Where the name that is meant begins. None for a constant and for what does not exist
    of: Option<Span>,
    text: &'p str,
    at: Span,
    what: What,
    /// The loops and lambdas around it
    turns: Vec<usize>,
    lambdas: usize,
}

/// The uses of all names, in the order in which they happen
#[derive(Default)]
struct Uses<'p> {
    known: Vec<(&'p str, Span)>,
    all: Vec<Use<'p>>,
    turns: Vec<usize>,
    lambdas: usize,
    count: usize,
    /// The name that gets the value which is being read
    into: Option<Span>,
    /// Names of a `let`, with the uses in its value
    lets: HashMap<Span, std::ops::Range<usize>>,
    given: Vec<Given<'p>>,
    /// Names that never lead to a place: parameters of lambdas, and parts of a value
    values: HashSet<Span>,
    /// How many lambdas are around the beginning of a name
    depth: HashMap<Span, usize>,
    contract: bool,
}

/// Takes back the repairs that the use of a name speaks against. `changed` are the names that the checker saw as the place of a change.
pub fn weigh(p: &Program, doubts: &[Doubt], changed: &HashSet<Span>, errors: &mut Vec<Diag>, line: &dyn Fn(Span) -> usize) {
    let mut uses = Uses::default();
    p.funcs.iter().for_each(|f| uses.func(f));
    p.tests.iter().for_each(|t| uses.block(&t.body, true));
    uses.block(&p.main, false);
    for one in &mut uses.all {
        if let What::Called(used) = one.what {
            one.what = if changed.contains(&one.at) { What::Change(used) } else { What::Read };
        }
    }
    let mut told = HashSet::new();
    for doubt in doubts {
        let Some((from, bind)) = uses.bind_of(doubt.name) else { continue };
        let better = match &doubt.kind {
            Kind::Alias(place) if !uses.once(doubt.name, from, bind, place) => Some(uses.places(doubt.name, bind.text, place, line)),
            Kind::Copy(better) if !uses.read_later(doubt.name, bind) && !uses.of(doubt.name).any(|(_, u)| u.what == What::Change(true)) => {
                better.clone()
            }
            Kind::Part if uses.read_later(doubt.name, bind) => None,
            Kind::Lent(copy) => {
                let (place, value) = given(p, &uses.given, doubt.name);
                if !value {
                    continue;
                }
                // The copy is meant when nobody has a place for the change and the function looks at it.
                let seen = uses.read_later(doubt.name, bind) || uses.of(doubt.name).any(|(_, u)| u.what == What::Change(true));
                let fix = (!place && seen).then(|| copy.clone());
                errors.iter_mut().filter(|d| d.code == "C030" && d.span == doubt.at).for_each(|d| d.fix.clone_from(&fix));
                continue;
            }
            _ => continue,
        };
        for diag in errors.iter_mut().filter(|d| d.code == "C030" && d.span == doubt.at) {
            diag.fix = None;
            if let Some(better) = &better {
                diag.msg.clone_from(better);
            }
        }
        // The message for all places is there once.
        if let (Some(better), Kind::Alias(_)) = (better, &doubt.kind) {
            if !told.insert((doubt.name, better.clone())) {
                errors.retain(|d| d.span != doubt.at || d.msg != better);
            }
        }
    }
}

/// Whether some call gives this parameter a place, and whether something gives it only a value.
fn given(p: &Program, all: &[Given], param: Span) -> (bool, bool) {
    let found = p.funcs.iter().find_map(|f| f.params.iter().position(|(name, _)| name.span == param).map(|i| (f, i)));
    let Some((func, index)) = found else { return (false, false) };
    let name = func.name.text.as_str();
    let twins = p.funcs.iter().filter(|f| f.name.text == name).count() > 1
        || builtins::ALL.iter().any(|b| b.name.split_once('.').is_some_and(|(_, n)| n == name));
    // A parameter with a value of its own is no place of the caller: a call may leave it out.
    let left_out = index >= func.params.len() - func.defaults.len();
    let (mut place, mut value) = (false, left_out);
    for one in all.iter().filter(|g| g.name == name && (g.dotted || g.bare == func.of.is_none())) {
        let is = one.places.as_ref().is_some_and(|places| places.get(index).copied().unwrap_or(!left_out));
        // It may be the function of another type.
        place |= is || one.dotted && twins;
        value |= !is;
    }
    (place, value)
}

/// Do both happen in one loop, that began after the name of `bind`? Then each comes after the other.
fn again(bind: &Use, a: &Use, b: &Use) -> bool {
    a.turns.iter().skip(bind.turns.len()).any(|turn| b.turns.contains(turn))
}

impl<'p> Uses<'p> {
    fn of(&self, name: Span) -> impl Iterator<Item = (usize, &Use<'p>)> {
        self.all.iter().enumerate().filter(move |(_, u)| u.of == Some(name) && u.what != What::Bind)
    }

    fn bind_of(&self, name: Span) -> Option<(usize, &Use<'p>)> {
        self.all.iter().enumerate().find(|(_, u)| u.of == Some(name) && u.what == What::Bind)
    }

    /// Is the name read as a value after a change of it, in the text or in the next turn of a loop?
    fn read_later(&self, name: Span, bind: &Use) -> bool {
        let changes: Vec<_> = self.of(name).filter(|(_, u)| matches!(u.what, What::Change(_))).collect();
        let mut reads = self.of(name).filter(|(_, u)| u.what == What::Read);
        reads.any(|(i, read)| changes.iter().any(|(j, change)| i > *j || again(bind, read, change)))
    }

    /// Is the copy used in one place only, where the way to the original still leads to the same one?
    fn once(&self, name: Span, from: usize, bind: &Use, place: &str) -> bool {
        let mut uses = self.of(name);
        let (Some((at, only)), None, Some(way)) = (uses.next(), uses.next(), self.lets.get(&name)) else { return false };
        let way = &self.all[way.clone()];
        let moved = self.all.iter().enumerate().skip(from + 1).any(|(i, u)| {
            matches!(u.what, What::Bind | What::Change(_)) && way.iter().any(|w| w.text == u.text) && (i < at || again(bind, u, only))
        });
        // What a call gives can be another thing the next time.
        !moved && only.lambdas == bind.lambdas && !place.contains('(')
    }

    fn places(&self, name: Span, text: &str, place: &str, line: &dyn Fn(Span) -> usize) -> String {
        let mut lines: Vec<String> = self.of(name).map(|(_, u)| line(u.at).to_string()).collect();
        lines.dedup();
        let last = lines.pop().unwrap_or_default();
        let lines = if lines.is_empty() { format!("line {last}") } else { format!("lines {} and {last}", lines.join(", ")) };
        format!(
            "{text} is a copy of {place}, there are no references: write {place} for {text} in every place, which is in {lines}, and see that it still leads to the same one there"
        )
    }

    fn push(&mut self, text: &'p str, at: Span, what: What) {
        let of = self.known.iter().rev().find(|(name, _)| *name == text).map(|(_, span)| *span);
        let what = if what == What::Read && of.is_some() && of == self.into { What::Own } else { what };
        self.all.push(Use { of, text, at, what, turns: self.turns.clone(), lambdas: self.lambdas });
    }

    fn bind(&mut self, text: &'p str, at: Span) {
        self.known.push((text, at));
        self.depth.insert(at, self.lambdas);
        self.push(text, at, What::Bind);
    }

    fn pat(&mut self, pat: &'p Pat) {
        match &pat.kind {
            PatKind::Bind(name) => self.bind(name, pat.span),
            PatKind::Tuple(pats) | PatKind::Variant { args: pats, .. } | PatKind::Or(pats) => pats.iter().for_each(|p| self.pat(p)),
            PatKind::Record { fields, .. } => fields.iter().for_each(|(_, p)| self.pat(p)),
            PatKind::Any | PatKind::Literal(_) | PatKind::Range(..) => {}
        }
    }

    fn func(&mut self, f: &'p FnDecl) {
        f.params.iter().for_each(|(name, _)| self.bind(&name.text, name.span));
        self.contract = true;
        f.requires.iter().for_each(|e| self.expr(e, What::Read, false));
        self.contract = false;
        self.block(&f.body, f.result.is_none());
        self.contract = true;
        f.ensures.iter().for_each(|e| self.expr(e, What::Read, false));
        self.contract = false;
        self.known.clear();
    }

    /// The names of a pattern, which are parts of this
    fn parts(&mut self, pat: &'p Pat, of: &Expr) {
        let mut of = of.plain();
        while let A::Method { recv, name, .. } = &of.kind {
            if !matches!(name.text.as_str(), "iter" | "iter_mut" | "values" | "values_mut" | "enumerate") {
                break;
            }
            of = recv.plain();
        }
        let (place, from) = (self.leads(of), self.known.len());
        self.pat(pat);
        if !place {
            self.values.extend(self.known[from..].iter().map(|(_, span)| *span));
        }
    }

    /// Is it a place that a repair can make one that changes?
    fn leads(&self, e: &Expr) -> bool {
        let e = e.plain();
        let name = root(e);
        let of = self.known.iter().rev().find(|(n, _)| *n == name).map(|(_, span)| *span);
        is_place(e) && !self.contract && of.is_some_and(|of| !self.values.contains(&of) && self.depth.get(&of) == Some(&self.lambdas))
    }

    fn give(&mut self, name: &'p str, dotted: bool, bare: bool, args: Option<Vec<&Expr>>) {
        if bare && self.known.iter().any(|(n, _)| *n == name) {
            return;
        }
        let places = args.map(|args| args.iter().map(|e| self.leads(e)).collect());
        self.given.push(Given { name, dotted, bare, places });
    }

    /// What happens again, or at another time
    fn turn(&mut self, inside: impl FnOnce(&mut Self)) {
        self.count += 1;
        self.turns.push(self.count);
        let mark = self.known.len();
        inside(self);
        self.known.truncate(mark);
        self.turns.pop();
    }

    fn block(&mut self, b: &'p Block, dropped: bool) {
        let mark = self.known.len();
        for stmt in &b.stmts {
            match stmt {
                Stmt::Let { pat, value, .. } => {
                    let from = self.all.len();
                    self.expr(value, What::Read, false);
                    if let PatKind::Bind(_) = pat.kind {
                        self.lets.insert(pat.span, from..self.all.len());
                    }
                    self.pat(pat);
                }
                Stmt::Expr(e) => self.expr(e, What::Read, true),
            }
        }
        if let Some(tail) = &b.tail {
            self.expr(tail, What::Read, dropped);
        }
        self.known.truncate(mark);
    }

    fn all(&mut self, list: impl IntoIterator<Item = &'p Expr>) {
        list.into_iter().for_each(|e| self.expr(e, What::Read, false));
    }

    /// `what` happens to the place that this is. `dropped`: nobody uses the value.
    fn expr(&mut self, e: &'p Expr, what: What, dropped: bool) {
        match &e.kind {
            A::Unit | A::Bool(_) | A::Int(_) | A::Float(_) | A::Str(_) | A::Continue(_) => {}
            A::Break(_, value) => self.all(value.as_deref()),
            A::Label(_, inner) => self.expr(inner, what, dropped),
            A::Path(_, name) => self.give(&name.text, false, false, None),
            A::Name(name) => {
                self.give(name, false, true, None);
                self.push(name, e.span, what);
            }
            A::Field(of, _) | A::TupleField(of, _) => self.expr(of, what, false),
            A::Index(of, index) => {
                self.expr(index, What::Read, false);
                self.expr(of, what, false);
            }
            A::Lent(of) => self.expr(of, What::Change(false), false),
            A::Assign { place, value, .. } => {
                let name = root(place);
                let into = self.known.iter().rev().find(|(n, _)| *n == name).map(|(_, span)| *span);
                let outer = std::mem::replace(&mut self.into, into);
                self.expr(value, What::Read, false);
                self.into = outer;
                self.expr(place, What::Change(false), false);
            }
            A::Method { recv, name, args, .. } => {
                self.give(&name.text, true, false, Some([&**recv].into_iter().chain(args).collect()));
                self.all(args);
                self.expr(recv, What::Called(!dropped), false);
            }
            A::Call { func, args, .. } => {
                match &func.kind {
                    A::Name(name) => {
                        self.give(name, false, true, Some(args.iter().collect()));
                        self.push(name, func.span, What::Read);
                    }
                    A::Path(_, name) => self.give(&name.text, false, false, Some(args.iter().collect())),
                    _ => self.expr(func, What::Read, false),
                }
                for arg in args {
                    match &arg.kind {
                        A::Lent(place) => self.expr(place, What::Change(!dropped), false),
                        _ => self.expr(arg, What::Read, false),
                    }
                }
            }
            A::Interp(parts) => {
                for part in parts {
                    if let Part::Value(e, _) = part {
                        self.expr(e, What::Read, false);
                    }
                }
            }
            A::List(items) | A::Tuple(items) => self.all(items),
            A::Map(items) => items.iter().for_each(|(k, v)| self.all([k, v])),
            A::Record { fields, base, .. } => {
                self.all(fields.iter().map(|f| &f.1));
                self.all(base.as_deref());
            }
            A::Range { from, to, .. } => self.all([&**from, &**to]),
            A::Binary(_, a, b) => self.all([&**a, &**b]),
            A::Unary(_, a) | A::Propagate(a) => self.expr(a, What::Read, false),
            A::Block(b) | A::Try(b) => self.block(b, dropped),
            A::If { cond, then, other } => {
                self.expr(cond, What::Read, false);
                self.block(then, dropped);
                other.iter().for_each(|e| self.expr(e, What::Read, dropped));
            }
            A::IfLet { pat, value, then, other } => {
                self.expr(value, What::Read, false);
                let mark = self.known.len();
                self.parts(pat, value);
                self.block(then, dropped);
                self.known.truncate(mark);
                other.iter().for_each(|e| self.expr(e, What::Read, dropped));
            }
            A::Match { value, arms } => {
                self.expr(value, What::Read, false);
                for arm in arms {
                    let mark = self.known.len();
                    self.parts(&arm.pat, value);
                    self.all(&arm.guard);
                    self.expr(&arm.body, What::Read, dropped);
                    self.known.truncate(mark);
                }
            }
            A::While { cond, body } => self.turn(|me| {
                me.expr(cond, What::Read, false);
                me.block(body, true);
            }),
            A::WhileLet { pat, value, body } => self.turn(|me| {
                me.expr(value, What::Read, false);
                me.parts(pat, value);
                me.block(body, true);
            }),
            A::For { pat, iter, body } => {
                self.expr(iter, What::Read, false);
                self.turn(|me| {
                    me.parts(pat, iter);
                    me.block(body, true);
                });
            }
            A::Loop(body) => self.turn(|me| me.block(body, true)),
            A::Return(value) => self.all(value.as_deref()),
            A::Lambda { params, body } => self.turn(|me| {
                me.lambdas += 1;
                let from = me.known.len();
                params.iter().for_each(|(pat, _)| me.pat(pat));
                me.values.extend(me.known[from..].iter().map(|(_, span)| *span));
                me.expr(body, What::Read, false);
                me.lambdas -= 1;
            }),
            A::Assert { cond, msg } => {
                self.expr(cond, What::Read, false);
                self.all(msg.as_deref());
            }
        }
    }
}
