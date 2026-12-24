//! What has to be known about a function before its instructions are written: which reads of a variable are the last ones, so that the
//! value can be handed over instead of shared, and which variables are changed.
use std::ptr::null;
use tanda_core::ast::BinOp;
use tanda_core::hir::{Arg, Expr, ExprKind, Func, Lambda, Part, Pat, Place, Step};
use tanda_core::types::{Def, Shape, Types};
use tanda_core::Type;

/// Kinds of values that own memory. Sharing one of these makes a later change copy it.
pub fn heap(ty: &Type) -> bool {
    !matches!(ty, Type::Unit | Type::Bool | Type::Int | Type::Float | Type::Range | Type::Ptr | Type::Never)
}

#[derive(Default)]
pub struct Info<'e> {
    /// The expression that reads the slot last, when its value may be taken there
    pub last: Vec<*const Expr>,
    /// Reads of `x` in `x = f(x)`, whose value may be taken because it is replaced right after
    pub replaced: Vec<*const Expr>,
    pub changed: Vec<bool>,
    /// Texts that grow with `+=`, which are held as a buffer
    pub grows: Vec<bool>,
    /// What `let` gave the slot, for those that are changed in some part. None for everything else.
    types: Vec<Option<&'e Type>>,
    /// The structs and enums of the program
    defs: Option<&'e Types>,
    /// Something leaves the function before its end
    pub leaves: bool,
    /// The loop in which the slot gets its value. A read in another loop may run again.
    home: Vec<u32>,
    now: u32,
    loops: u32,
    trys: u32,
}

const NEVER: u32 = u32::MAX;

impl<'e> Info<'e> {
    fn new(slots: u32, defs: &'e Types) -> Self {
        let n = slots as usize;
        Info {
            last: vec![null(); n],
            changed: vec![false; n],
            grows: vec![false; n],
            types: vec![None; n],
            defs: Some(defs),
            home: vec![0; n],
            ..Info::default()
        }
    }

    pub fn of_func(func: &'e Func, defs: &'e Types) -> Self {
        let mut info = Info::new(func.slots, defs);
        func.requires.iter().chain([&func.body]).chain(&func.ensures).for_each(|e| info.walk(e));
        if !func.ensures.is_empty() {
            info.last[func.result_slot as usize] = null();
        }
        info
    }

    pub fn of_lambda(lambda: &'e Lambda, defs: &'e Types) -> Self {
        let mut info = Info::new(lambda.slots, defs);
        let captured = lambda.params as usize..lambda.params as usize + lambda.captures.len();
        info.home[captured].fill(NEVER);
        info.walk(&lambda.body);
        info
    }

    /// Whether running `e` changes the slot or takes its value.
    pub fn disturbs(&self, e: &Expr, slot: u32) -> bool {
        let found = match &e.kind {
            ExprKind::Local(s) => *s == slot && (std::ptr::eq(self.last[slot as usize], e) || self.replaced.contains(&(e as *const _))),
            ExprKind::Assign { place, .. } | ExprKind::Builtin { change: Some(place), .. } => place.slot == slot,
            ExprKind::Extern(_, args) => args.iter().any(|a| matches!(a, Arg::Place(place) if place.slot == slot)),
            _ => false,
        };
        found || any(e, &mut |child| self.disturbs(child, slot))
    }

    fn walk(&mut self, e: &'e Expr) {
        match &e.kind {
            ExprKind::Local(slot) => {
                let slot = *slot as usize;
                self.last[slot] = if heap(&e.ty) && self.home[slot] == self.now { e } else { null() };
            }
            ExprKind::Let { pat, value } => {
                self.walk(value);
                self.bind(pat);
                self.name(pat, &value.ty);
            }
            ExprKind::Assign { place, op, value } => {
                self.steps(place);
                self.walk(value);
                let slot = place.slot as usize;
                if place.path.is_empty() {
                    match op {
                        Some(BinOp::Add) if value.ty == Type::Str => self.grows[slot] = true,
                        None if grown(value) == Some(place.slot) => self.grows[slot] = true,
                        None if self.trys == 0 => self.replaced.extend(handed_over(value, place.slot)),
                        _ => {}
                    }
                }
                self.change(slot);
            }
            ExprKind::Builtin { change: Some(place), args, .. } => {
                self.steps(place);
                args.iter().for_each(|a| self.walk(a));
                self.change(place.slot as usize);
            }
            ExprKind::Extern(_, args) => {
                args.iter().for_each(|a| match a {
                    Arg::Value(e) => self.walk(e),
                    Arg::Place(place) => self.steps(place),
                });
                args.iter().for_each(|a| {
                    if let Arg::Place(place) = a {
                        self.change(place.slot as usize);
                    }
                });
            }
            ExprKind::Lambda(lambda) => lambda.captures.iter().for_each(|slot| self.last[*slot as usize] = null()),
            ExprKind::While(cond, body) => self.inside(|me| {
                me.walk(cond);
                me.walk(body);
            }),
            ExprKind::For { pat, iter, body } => {
                self.walk(iter);
                self.inside(|me| {
                    me.bind(pat);
                    me.walk(body);
                });
            }
            ExprKind::Match { value, arms } => {
                self.walk(value);
                for arm in arms {
                    self.bind(&arm.pat);
                    arm.guard.iter().chain([&arm.body]).for_each(|e| self.walk(e));
                }
            }
            ExprKind::Try(body) => {
                self.trys += 1;
                self.walk(body);
                self.trys -= 1;
            }
            kind => {
                self.leaves |= matches!(kind, ExprKind::Return(_) | ExprKind::Propagate { leaves: true, .. });
                any(e, &mut |child| {
                    self.walk(child);
                    false
                });
            }
        }
    }

    fn change(&mut self, slot: usize) {
        self.last[slot] = null();
        self.changed[slot] = true;
    }

    fn steps(&mut self, place: &'e Place) {
        indexes(place).for_each(|e| self.walk(e));
    }

    fn inside(&mut self, run: impl FnOnce(&mut Self)) {
        let outer = self.now;
        self.loops += 1;
        self.now = self.loops;
        run(self);
        self.now = outer;
    }

    /// The fields of a record or a struct
    fn shape(&self, ty: &'e Type) -> Option<&'e Shape> {
        match (ty, self.defs?) {
            (Type::Record(shape), _) => Some(shape),
            (Type::Own(own), defs) => match defs.get(own) {
                Def::Struct(shape) => Some(shape),
                Def::Enum(_) => None,
            },
            _ => None,
        }
    }

    fn name(&mut self, pat: &Pat, ty: &'e Type) {
        match (pat, ty) {
            (Pat::Bind(slot), ty) => self.types[*slot as usize] = Some(ty),
            (Pat::Tuple(pats), Type::Tuple(types)) => pats.iter().zip(types).for_each(|(pat, ty)| self.name(pat, ty)),
            (Pat::Record(pats), ty) => {
                if let Some(shape) = self.shape(ty) {
                    pats.iter().for_each(|(i, pat)| self.name(pat, &shape.fields[*i as usize].1));
                }
            }
            _ => {}
        }
    }

    /// How many lists and maps of Json data are around this place. A list with the type `[Json]` is none of them: its items are as deep as
    /// data may be. When the type is not known, each index counts.
    pub fn above(&self, place: &Place) -> usize {
        let mut levels = 0;
        let mut at = self.types[place.slot as usize];
        for step in &place.path {
            at = match (step, at) {
                (Step::Index(_), Some(Type::List(ty) | Type::Map(_, ty))) => Some(ty),
                (Step::Index(_), ty) => {
                    levels += 1;
                    ty
                }
                (Step::Field(i), Some(Type::Tuple(types))) => types.get(*i as usize),
                (Step::Field(i), ty) => ty.and_then(|ty| self.shape(ty)?.fields.get(*i as usize)).map(|(_, ty)| ty),
            };
        }
        levels
    }

    fn bind(&mut self, pat: &Pat) {
        match pat {
            Pat::Bind(slot) => self.home[*slot as usize] = self.now,
            Pat::Tuple(pats) | Pat::Variant(_, pats) | Pat::Or(pats) => pats.iter().for_each(|p| self.bind(p)),
            Pat::Record(fields) => fields.iter().for_each(|(_, p)| self.bind(p)),
            Pat::Any | Pat::Literal(_) | Pat::Range(..) => {}
        }
    }
}

/// The variable at the start of `s + a + b` for texts.
fn grown(e: &Expr) -> Option<u32> {
    match &e.kind {
        ExprKind::Binary(BinOp::Add, left, _) if e.ty == Type::Str => match &left.kind {
            ExprKind::Local(slot) => Some(*slot),
            _ => grown(left),
        },
        _ => None,
    }
}

/// In `x = f(a, x, b)`, the read of `x`, when nothing between it and the call can fail, leave or read it again.
fn handed_over(value: &Expr, slot: u32) -> Option<*const Expr> {
    let (ExprKind::Call(_, args) | ExprKind::Builtin { change: None, args, .. }) = &value.kind else { return None };
    let at = args.iter().position(|a| matches!(a.kind, ExprKind::Local(s) if s == slot))?;
    let plain = |e: &Expr| matches!(e.kind, ExprKind::Local(s) if s != slot) || matches!(e.kind, ExprKind::Const(_) | ExprKind::FuncRef(_));
    let before = args[..at].iter().any(|a| reads(a, slot));
    (!before && args[at + 1..].iter().all(plain)).then_some(&args[at] as *const _)
}

fn reads(e: &Expr, slot: u32) -> bool {
    match &e.kind {
        ExprKind::Local(s) => *s == slot,
        ExprKind::Lambda(lambda) => lambda.captures.contains(&slot),
        _ => any(e, &mut |child| reads(child, slot)),
    }
}

pub fn indexes(place: &Place) -> impl Iterator<Item = &Expr> {
    place.path.iter().filter_map(|step| match step {
        Step::Index(e) => Some(e),
        Step::Field(_) => None,
    })
}

/// What is evaluated for an argument of a function of a library
pub fn parts(arg: &Arg) -> impl Iterator<Item = &Expr> {
    let (value, place) = match arg {
        Arg::Value(e) => (Some(e), None),
        Arg::Place(place) => (None, Some(place)),
    };
    value.into_iter().chain(place.into_iter().flat_map(indexes))
}

/// Asks about the parts of an expression in the order in which they run, until one says yes. Does not go into lambdas.
fn any<'e>(e: &'e Expr, ask: &mut dyn FnMut(&'e Expr) -> bool) -> bool {
    use ExprKind::*;
    match &e.kind {
        Const(_) | Local(_) | FuncRef(_) | Lambda(_) | Break | Continue | Return(None) => false,
        Let { value: a, .. }
        | Unary(_, a)
        | IntToFloat(a)
        | RangeToList(a)
        | ToJson(a)
        | Field(a, _)
        | JsonField(a, _)
        | Propagate { value: a, .. }
        | Return(Some(a))
        | Try(a) => ask(a),
        Binary(_, a, b) | Range { from: a, to: b, .. } | Index(a, b) | Slice(a, b) | While(a, b) | For { iter: a, body: b, .. } => {
            ask(a) || ask(b)
        }
        Block { items, .. } | Call(_, items) | List(items) | Tuple(items) | Record(items) | Variant(_, items) => items.iter().any(ask),
        Assign { place, value, .. } => indexes(place).any(&mut *ask) || ask(value),
        CallValue(f, args) => ask(f) || args.iter().any(ask),
        Builtin { change, args, .. } => change.iter().flat_map(indexes).any(&mut *ask) || args.iter().any(ask),
        Extern(_, args) => args.iter().flat_map(parts).any(ask),
        Map(pairs) => pairs.iter().any(|(k, v)| ask(k) || ask(v)),
        Update { base, fields } => ask(base) || fields.iter().any(|(_, v)| ask(v)),
        If(a, b, c) => ask(a) || ask(b) || c.as_ref().is_some_and(|c| ask(c)),
        Match { value, arms } => ask(value) || arms.iter().any(|arm| arm.guard.as_ref().is_some_and(&mut *ask) || ask(&arm.body)),
        Assert { cond, msg, .. } => ask(cond) || msg.as_ref().is_some_and(|m| ask(m)),
        Interp(parts) => parts.iter().any(|p| matches!(p, Part::Value(e, _) if ask(e))),
    }
}
