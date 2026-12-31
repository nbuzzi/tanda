//! In a route that takes the body as `Bytes`, or files as `Upload`, `req.body` is empty: a text cannot hold every body as it was sent. A function that read it there
//! would check nothing and let everything through, so no function that the route gives its request to may read it.
//!
//! What cannot be followed counts as reading: a request that is stored, printed, returned or given to a function value.
use std::collections::HashSet;
use tanda_core::builtins;
use tanda_core::hir::{Asks, Expr, ExprKind, Func, Route, RouteFrom, Service, Step};
use tanda_core::{Span, Type};

/// `body` is this field of `HttpRequest`
const BODY: u32 = 2;
/// The builtins that take an `HttpRequest` and look at other fields than `body`. One that is not named here counts as reading it.
const BESIDE_THE_BODY: [&str; 6] = ["http_cookies", "http_bearer", "session", "session_start", "session_end", "oidc_finish"];

struct Look<'a> {
    funcs: &'a [Func],
    seen: HashSet<(u32, u32)>,
}

impl Look<'_> {
    /// Where the function with the request in this slot reads the body, and in which function.
    fn func(&mut self, func: u32, slot: u32, next: Option<u32>) -> Option<(u32, Span)> {
        if !self.seen.insert((func, slot)) {
            return None;
        }
        let it = &self.funcs[func as usize];
        it.requires.iter().chain(&it.ensures).chain([&it.body]).find_map(|e| self.expr(&mut e.clone(), func, slot, next))
    }

    fn expr(&mut self, e: &mut Expr, inside: u32, slot: u32, next: Option<u32>) -> Option<(u32, Span)> {
        let here = Some((inside, e.span));
        match &mut e.kind {
            ExprKind::Local(at) if *at == slot => here,
            ExprKind::Take(place) if place.slot == slot => match place.path.first() {
                Some(Step::Field(field)) if *field != BODY => None,
                _ => here,
            },
            ExprKind::Field(of, field) if is_slot(of, slot) => here.filter(|_| *field == BODY),
            ExprKind::Call(to, args) => {
                let to = *to;
                for (at, arg) in args.iter_mut().enumerate() {
                    let found = match is_slot(arg, slot) {
                        true => self.func(to, at as u32, None),
                        false => self.expr(arg, inside, slot, next),
                    };
                    if found.is_some() {
                        return found;
                    }
                }
                None
            }
            // `next(req)` goes on to what is looked at by itself, also with other fields: `next(HttpRequest { headers, ..req })`.
            ExprKind::CallValue(to, args) if next.is_some_and(|next| is_slot(to, next)) => args.iter_mut().find_map(|arg| {
                if is_slot(arg, slot) {
                    return None;
                }
                match &mut arg.kind {
                    ExprKind::Update { base, fields } if is_slot(base, slot) => {
                        fields.iter_mut().find_map(|(_, value)| self.expr(value, inside, slot, next))
                    }
                    _ => self.expr(arg, inside, slot, next),
                }
            }),
            ExprKind::Builtin { id, args, .. } => {
                let beside = BESIDE_THE_BODY.contains(&builtins::ALL[*id as usize].name);
                args.iter_mut().filter(|arg| !(beside && is_slot(arg, slot))).find_map(|arg| self.expr(arg, inside, slot, next))
            }
            // A lambda has its own slots: what it took along stands behind its parameters.
            ExprKind::Lambda(lambda) => {
                let at = lambda.captures.iter().position(|taken| *taken == slot)?;
                let next = next.and_then(|next| lambda.captures.iter().position(|taken| *taken == next));
                let next = next.map(|at| lambda.params + at as u32);
                self.expr(&mut lambda.body.clone(), inside, lambda.params + at as u32, next)
            }
            _ => {
                let mut found = None;
                e.inside(&mut |e| {
                    if found.is_none() {
                        found = self.expr(e, inside, slot, next);
                    }
                });
                found
            }
        }
    }
}

fn is_slot(e: &Expr, slot: u32) -> bool {
    match &e.kind {
        ExprKind::Local(at) => *at == slot,
        ExprKind::Take(place) => place.slot == slot && place.path.is_empty(),
        _ => false,
    }
}

/// The first reading of the body by each function that gets the request of this route: where, and what to say.
pub(crate) fn readers(route: &Route, places: &[&tanda_core::hir::Around], services: &[Service], funcs: &[Func]) -> Vec<(Span, String)> {
    let Some(body) = route.params.iter().find(|p| p.takes_raw()) else { return vec![] };
    let (kind, instead) = match body.ty == Type::Bytes {
        true => ("the body as Bytes", "the Bytes parameter"),
        false => ("files", "the parameters that take them"),
    };
    // Each function, the slot of the request in it, and that of `next` for a middleware
    let mut given: Vec<(u32, u32, Option<u32>)> = vec![];
    let mut asked: Vec<u32> = vec![];
    if let Some(at) = route.params.iter().position(|p| p.from == RouteFrom::Request) {
        given.push((route.func, at as u32, None));
    }
    for around in places.iter().copied().chain([&route.around]) {
        given.extend(around.middleware.iter().map(|hook| (hook.func, 0, Some(1))));
        given.extend(around.guards.iter().map(|hook| (hook.func, 0, None)));
        given.extend(around.interceptors.iter().map(|i| (i.hook.func, 0, None)));
        given.extend(around.filters.iter().map(|f| (f.hook.func, 1, None)));
        asked.extend(around.hooks().flat_map(|hook| hook.services.iter().copied()));
    }
    asked.extend(route.params.iter().filter_map(|p| match p.from {
        RouteFrom::Service(at) => Some(at),
        _ => None,
    }));
    let mut had = HashSet::new();
    while let Some(at) = asked.pop() {
        if !had.insert(at) {
            continue;
        }
        let service = &services[at as usize];
        for (slot, asks) in service.params.iter().enumerate() {
            match asks {
                Asks::Request => given.push((service.func, slot as u32, None)),
                Asks::Service(other) => asked.push(*other),
            }
        }
    }
    let mut out = vec![];
    for (func, slot, next) in given {
        let Some((inside, span)) = (Look { funcs, seen: HashSet::new() }).func(func, slot, next) else { continue };
        let name = &funcs[inside as usize].name;
        let route_name = format!("{} {}", route.method, route.path);
        let why = match func == route.func {
            true => format!("{name} reads req.body, or passes the request where that cannot be seen, but {route_name} takes {kind}: req.body is empty there, so use {instead}"),
            false => format!("{name} reads req.body, or passes the request where that cannot be seen, and stands around {route_name}, which takes {kind}: req.body is empty there, so a check of it would check nothing"),
        };
        out.push((span, why));
    }
    out
}
