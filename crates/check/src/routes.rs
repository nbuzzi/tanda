//! What a function with `@get`, `@post`, `@page` or `@action` takes and gives, and what stands around it: the functions that `@middleware`,
//! `@guard`, `@interceptor` and `@filter` name, on the function or on a `struct` with `@controller`.
use crate::wants::{holds, Want};
use crate::Cx;
use tanda_core::hir::{
    Area, Around, Asks, Filter, Hook, Interceptor, Job, RouteFails, RouteFrom, RouteGives, RouteParam, RouteWrap, Service,
};
use tanda_core::{ast, Type};

/// The most functions of one kind around one route or place. Each of them takes room on the stack while the next one runs.
const MOST: usize = 16;
/// The most services. Making one can go as deep as there are.
const SERVICES: usize = 128;

/// Where an annotation stands
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum On {
    Place,
    Route(RouteGives),
    Socket,
}

fn builtin(name: &str) -> Type {
    tanda_core::types::record(name).unwrap_or_else(|| panic!("{name} is a record"))
}

fn is_param(part: &str) -> bool {
    part.starts_with(':') || (part.starts_with('{') && part.ends_with('}'))
}

/// Is this service, or one that it is made from, made from the request?
fn asks_request(services: &[Service], at: u32) -> bool {
    let mut open = vec![at];
    let mut seen = vec![false; services.len()];
    while let Some(at) = open.pop() {
        if std::mem::replace(&mut seen[at as usize], true) {
            continue;
        }
        for asks in &services[at as usize].params {
            match asks {
                Asks::Request => return true,
                Asks::Service(other) => open.push(*other),
            }
        }
    }
    false
}

/// Is every request of this route below this place?
fn covers(place: &str, route: &str) -> bool {
    let route: Vec<&str> = route.split('/').skip(1).collect();
    let place: Vec<&str> = place.split('/').skip(1).filter(|part| !part.is_empty()).collect();
    place.len() <= route.len() && place.iter().zip(&route).all(|(p, r)| is_param(p) || p == r)
}

/// Can a request of the route be below the place? A part of the path that stands for any text may be the word of the place, and
/// `{rest...}` may be any number of parts.
pub(crate) fn may_cover(place: &str, route: &str) -> bool {
    let route: Vec<&str> = route.split('/').skip(1).collect();
    let place: Vec<&str> = place.split('/').skip(1).filter(|part| !part.is_empty()).collect();
    let rest = route.last().is_some_and(|part| part.ends_with("...}"));
    (place.len() <= route.len() || rest) && place.iter().zip(&route).all(|(p, r)| is_param(p) || is_param(r) || p == r)
}

/// `"5 MB"`, `"2 s"`: a whole number and one of these units
fn amount(text: &str, units: &[(&str, u64)]) -> Option<u64> {
    let text = text.trim();
    // A count, such as that of "parts", has no unit.
    let digits = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let unit = text[digits..].trim();
    let (_, times) = units.iter().find(|(name, _)| name.eq_ignore_ascii_case(unit))?;
    text[..digits].parse::<u64>().ok()?.checked_mul(*times).filter(|n| *n > 0)
}

/// One value of an address: a text, or what can be read from one.
fn scalar(ty: &Type) -> bool {
    matches!(ty, Type::Str | Type::Int | Type::Float | Type::Bool)
}

fn has_upload(ty: &Type) -> bool {
    ty.any(&|t| t.is_upload())
}

/// `Result<New, Form>`: the handler looks at what is wrong itself.
fn checked(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Result(inner, form) if matches!(&**form, Type::Record(s) if s.name.as_deref() == Some("Form")) => Some(inner),
        _ => None,
    }
}

/// The names in `/users/:id/files/{rest...}`
fn names(path: &str) -> Vec<&str> {
    let name = |part: &'_ str| -> Option<(usize, usize)> {
        if part.starts_with(':') {
            Some((1, part.len()))
        } else if part.starts_with('{') && part.ends_with('}') {
            Some((1, part.trim_end_matches('}').trim_end_matches('.').len()))
        } else {
            None
        }
    };
    path.split('/').filter_map(|part| name(part).map(|(from, to)| &part[from..to])).collect()
}

/// Can a service be of this type? Whoever asks for one only says its type, so the type has to say what it is.
fn is_service(ty: &Type) -> bool {
    match ty {
        Type::Record(shape) => shape.name.as_ref().is_some_and(|name| tanda_core::types::record(name).is_none()),
        Type::Enum(_) | Type::Shared(_) => true,
        Type::Open(kind) => kind.word() != "ws",
        Type::Option(inside) => !matches!(**inside, Type::Option(_)) && is_service(inside),
        _ => false,
    }
}

/// Is this one of the types that have the interface `wide`, or stand alone in a variant of it?
fn is_one_of(wide: &Type, ty: &Type) -> bool {
    matches!(wide, Type::Enum(all) if all.variants.iter().any(|(_, args)| args.len() == 1 && args[0] == *ty))
}

/// A service on its way to its place in the list
#[derive(Clone, Copy, PartialEq)]
enum Made {
    No,
    Begun,
    At(u32),
    Wrong,
}

impl Cx<'_> {
    /// The service of this type
    pub(crate) fn service(&self, all: &[Service], ty: &Type) -> Option<u32> {
        all.iter().position(|service| self.types_match(&service.gives, ty)).map(|i| i as u32)
    }

    /// Every function with `@every`.
    pub(crate) fn jobs(&mut self, p: &ast::Program, services: &[Service]) -> Vec<Job> {
        let mut out = vec![];
        for (i, f) in p.funcs.iter().enumerate() {
            let mut attrs = f.attrs.iter().filter(|a| a.name.text == "every");
            let Some(attr) = attrs.next() else { continue };
            let name = &f.name.text;
            if let Some(other) = attrs.next() {
                self.error("C011", other.span, format!("{name} has @every already: write a second function for a second beat"));
                continue;
            }
            const OTHERS: [&str; 13] =
                ["get", "post", "put", "patch", "delete", "head", "options", "ws", "page", "action", "singleton", "scoped", "component"];
            if let Some(other) = f.attrs.iter().find(|a| OTHERS.contains(&a.name.text.as_str())) {
                let msg = format!("{name} has @every, so it is a job and cannot be @{} too", other.name.text);
                self.error("C023", other.span, msg);
                continue;
            }
            const UNITS: [(&str, u64); 5] = [("ms", 1), ("s", 1000), ("min", 60_000), ("h", 3_600_000), ("d", 86_400_000)];
            let every = match attr.args.as_slice() {
                [(text, _)] => amount(text, &UNITS).filter(|ms| (100..=366 * 86_400_000).contains(ms)),
                _ => None,
            };
            let Some(every) = every else {
                let msg =
                    "@every takes how long there is between two runs, from 100 ms to 366 d: @every(\"30 s\"), with ms, s, min, h or d";
                self.error("C022", attr.span, msg);
                continue;
            };
            let sig = &self.sigs[i];
            let (params, result, defaults) = (sig.params.clone(), sig.result.clone(), !sig.defaults.is_empty());
            if !f.generics.is_empty() || defaults {
                let msg = format!("@every {name} has no caller that says its types or values: write them");
                self.error("C023", f.name.span, msg);
                continue;
            }
            if !matches!(result, Type::Unit | Type::Result(..)) {
                let msg = format!("@every {name} has nobody to give a {result} to: give nothing, or a Result whose Err says why it failed");
                self.error("C023", f.name.span, msg);
                continue;
            }
            let taken: Option<Vec<u32>> = params.iter().map(|(_, ty)| self.service(services, ty)).collect();
            let Some(taken) = taken else {
                let msg =
                    format!("@every {name} has no request, so all that it takes are services: a type that a @singleton or @scoped gives");
                self.error("C023", f.name.span, msg);
                continue;
            };
            if let Some(at) = taken.iter().find(|at| asks_request(services, **at)) {
                let gives = &services[*at as usize].gives;
                let msg = format!("@every {name} has no request, and the {gives} is made from one");
                self.error("C023", f.name.span, msg);
                continue;
            }
            out.push(Job { func: i as u32, every, services: taken, fails: matches!(result, Type::Result(..)) });
        }
        out
    }

    /// `web_use(value)`: is there a service that it can stand for? And `web_tick`, without a type, is only for tests too.
    pub(crate) fn uses_of_services(&mut self, services: &[Service]) {
        for (ty, span, in_test, func) in std::mem::take(&mut self.replaced) {
            let outside = !in_test && func.is_none_or(|func| self.alive.contains(&func));
            let Some(ty) = ty else {
                if outside {
                    let msg =
                        "web_tick runs the jobs of a server for one test, so only a `test` calls it, or a function that only tests call";
                    self.error("C023", span, msg);
                }
                continue;
            };
            if outside {
                let msg = "web_use puts a value in the place of a service for one test, so only a `test` calls it, or a function that only tests call";
                self.error("C023", span, msg);
            } else if matches!(ty, Type::Never) || self.service(services, &ty).is_some() {
                continue;
            } else if let Some(wide) = services.iter().find(|service| is_one_of(&service.gives, &ty)) {
                let wide = &wide.gives;
                let msg = format!("the service is a {wide}, so give it one: let other: {wide} = ...; web_use(other)");
                self.error("C023", span, msg);
            } else {
                self.error("C023", span, format!("no function with @singleton or @scoped gives a {ty}, so nothing asks for it"));
            }
        }
    }

    /// Every function with `@singleton` or `@scoped`, after those that it is made from.
    pub(crate) fn services(&mut self, p: &ast::Program) -> Vec<Service> {
        let mut found: Vec<(usize, bool)> = vec![];
        for (i, f) in p.funcs.iter().enumerate() {
            let mut attrs = f.attrs.iter().filter(|a| matches!(a.name.text.as_str(), "singleton" | "scoped"));
            let Some(attr) = attrs.next() else { continue };
            let name = &attr.name.text;
            if let Some(other) = attrs.next() {
                self.error("C011", other.span, format!("{} has @{name} already: it is made once or for each request", f.name.text));
                continue;
            }
            const ROUTES: [&str; 10] = ["get", "post", "put", "patch", "delete", "head", "options", "ws", "page", "action"];
            if let Some(route) = f.attrs.iter().find(|a| ROUTES.contains(&a.name.text.as_str())) {
                self.error("C023", route.span, format!("{} makes a service, so it cannot be a route too", f.name.text));
                continue;
            }
            let sig = &self.sigs[i];
            let gives = if let Type::Result(good, _) = &sig.result { good } else { &sig.result };
            if !is_service(gives) {
                let msg = format!(
                    "@{name} {} gives {gives}, and whoever asks for a service only says its type: give a struct of your own, as in struct Settings {{ ... }}",
                    f.name.text
                );
                self.error("C023", f.name.span, msg);
                continue;
            }
            let same = found.iter().find(|(other, _)| {
                let theirs = &self.sigs[*other].result;
                self.types_match(if let Type::Result(good, _) = theirs { good } else { theirs }, gives)
            });
            if let Some((other, _)) = same {
                let msg = format!("{} makes a {gives} already: put one of them into a struct of its own", self.sigs[*other].name);
                self.error("C011", f.name.span, msg);
                continue;
            }
            found.push((i, name == "scoped"));
        }
        if let Some((i, _)) = found.get(SERVICES) {
            self.error("C022", p.funcs[*i].name.span, format!("more than {SERVICES} services"));
            return vec![];
        }
        let (mut made, mut out) = (vec![Made::No; found.len()], vec![]);
        for at in 0..found.len() {
            self.make(p, &found, at, &mut made, &mut out);
        }
        out
    }

    fn make(&mut self, p: &ast::Program, found: &[(usize, bool)], at: usize, made: &mut [Made], out: &mut Vec<Service>) {
        if made[at] != Made::No {
            return;
        }
        made[at] = Made::Begun;
        let (i, scoped) = found[at];
        let f = &p.funcs[i];
        let of = |cx: &Self, i: usize| match &cx.sigs[i].result {
            Type::Result(good, _) => (**good).clone(),
            ty => ty.clone(),
        };
        let mut wrong = (!self.sigs[i].defaults.is_empty()).then(|| "a service has no parameters with a value".to_string());
        let mut params = vec![];
        for (name, ty) in self.sigs[i].params.clone() {
            if self.types_match(&ty, &builtin("HttpRequest")) {
                if !scoped {
                    wrong = wrong.or(Some("a @singleton is made before the first request, so it cannot take one: use @scoped".into()));
                }
                params.push(Asks::Request);
                continue;
            }
            let Some(other) = found.iter().position(|(j, _)| self.types_match(&of(self, *j), &ty)) else {
                wrong = wrong.or(Some(format!("no function with @singleton or @scoped gives the {ty} of {name}")));
                continue;
            };
            self.make(p, found, other, made, out);
            let theirs = &self.sigs[found[other].0].name;
            if found[other].1 && !scoped {
                let msg =
                    format!("it is made once, and {theirs} for each request: the first one would stay in it for everybody. Use @scoped");
                wrong = wrong.or(Some(msg));
            }
            match made[other] {
                Made::At(n) => params.push(Asks::Service(n)),
                Made::Begun if other == at => wrong = wrong.or(Some("it asks for itself".into())),
                Made::Begun => wrong = wrong.or(Some(format!("it is made from what {theirs} gives, which is made from this one"))),
                // It has its own message.
                _ => {
                    made[at] = Made::Wrong;
                }
            }
        }
        let fails = match &self.sigs[i].result {
            Type::Result(_, error) if self.types_match(error, &builtin("HttpResponse")) => RouteFails::Response,
            Type::Result(_, error) if self.types_match(error, &builtin("HttpError")) => RouteFails::Error,
            Type::Result(_, error) => {
                if scoped {
                    let msg = format!("its Err is a {error}, and only an HttpError or an HttpResponse can be the answer to a request");
                    wrong = wrong.or(Some(msg));
                }
                RouteFails::Typed
            }
            _ => RouteFails::Never,
        };
        if let Some(why) = wrong {
            made[at] = Made::Wrong;
            let name = if scoped { "scoped" } else { "singleton" };
            return self.error("C023", f.name.span, format!("@{name} {}: {why}", f.name.text));
        }
        if made[at] == Made::Wrong {
            return;
        }
        made[at] = Made::At(out.len() as u32);
        // Singletons are there before the first request.
        let inner = |asks: &Asks| matches!(asks, Asks::Service(at) if out[*at as usize].can_fail);
        let can_fail = scoped && (fails != RouteFails::Never || params.iter().any(inner));
        out.push(Service { func: i as u32, scoped, gives: of(self, i), params, fails, can_fail });
    }

    /// Where each parameter comes from. None after an error.
    pub(crate) fn route_params(
        &mut self,
        i: usize,
        f: &ast::FnDecl,
        attr: &str,
        (method, path): (&str, &str),
        services: &[Service],
    ) -> Option<Vec<RouteParam>> {
        let request = builtin("HttpRequest");
        let sig = &self.sigs[i];
        let needed = sig.params.len() - sig.defaults.len();
        let parts = names(path);
        let mut out: Vec<RouteParam> = vec![];
        let mut wrong = None;
        for (k, (name, ty)) in sig.params.iter().enumerate() {
            let default = k.checked_sub(needed).map(|k| sig.defaults[k].0.clone());
            let from = if self.types_match(ty, &request) {
                RouteFrom::Request
            } else if let Some(at) = self.service(services, ty) {
                if default.is_some() {
                    wrong = Some(format!("{name} is a service, so it needs no value"));
                }
                RouteFrom::Service(at)
            } else if parts.contains(&name.as_str()) {
                if !scalar(ty) {
                    wrong = Some(format!("{name} is a part of the path, so it is a Str, Int, Float or Bool, and not {ty}"));
                }
                RouteFrom::Path
            } else if scalar(ty) || matches!(ty, Type::Option(inner) if scalar(inner)) {
                RouteFrom::Query
            } else {
                if matches!(method, "GET" | "HEAD" | "OPTIONS") {
                    wrong = Some(format!(
                        "{name} would be the body, and {method} has none: take a Str, Int, Float, Bool or an Option of one from the address, an HttpRequest, or what a function with @singleton or @scoped gives"
                    ));
                } else if let Some(first) = out.iter().find(|p| p.from == RouteFrom::Body) {
                    wrong = Some(format!("{} and {name} would both be the body: put them into one struct", first.name));
                } else if let Some(inner) = checked(ty).filter(|t| !matches!(t, Type::Record(_)) || t.is_upload()) {
                    wrong = Some(format!("{name} is a form that may be wrong, so it has a struct for its fields and not {inner}"));
                } else if ty.takes_uploads() {
                    // The other fields of a struct with files come from the same form.
                    let other = checked(ty).unwrap_or(ty);
                    if let Type::Record(shape) = other {
                        let lost = shape.fields.iter().find(|(_, t)| !other.is_upload() && !t.is_upload_field() && !holds(Want::Read, t));
                        if let Some((field, t)) = lost.filter(|_| !other.is_upload()) {
                            wrong = Some(format!("{field} of {other} is a {t}, which no field of a form gives"));
                        }
                    }
                } else if *ty != Type::Bytes && !holds(Want::Read, ty) {
                    wrong = Some(match has_upload(ty) {
                        true => format!(
                            "{name} has an Upload deeper inside: an Upload, Option<Upload> or [Upload] is the body itself or a field of it"
                        ),
                        false => format!("{name} would be the body, and {ty} cannot be read from JSON"),
                    });
                }
                RouteFrom::Body
            };
            out.push(RouteParam { name: name.clone(), ty: ty.clone(), from, default });
        }
        // Whoever takes parts of the path by their name takes all of them. Otherwise a slip of the pen would be a query.
        if wrong.is_none() && !out.is_empty() && !out.iter().any(|p| p.from == RouteFrom::Request) {
            if let Some(lost) = parts.iter().find(|part| !out.iter().any(|p| p.name == **part)) {
                wrong = Some(format!("no parameter takes {lost:?} of the path {path}: add {lost}: Str or {lost}: Int"));
            }
        }
        match wrong {
            Some(why) => {
                self.error("C023", f.name.span, format!("@{attr} handler {}: {why}", f.name.text));
                None
            }
            None => Some(out),
        }
    }

    /// What it sends when all is well, and what it does with an error of its own.
    pub(crate) fn route_gives(&mut self, i: usize, f: &ast::FnDecl, attr: &str, wrap: RouteWrap) -> Option<(RouteGives, RouteFails)> {
        let (response, html) = (builtin("HttpResponse"), builtin("HtmlNode"));
        let (ty, fails) = match &self.sigs[i].result {
            Type::Result(ty, error) => {
                let fails = if self.types_match(error, &response) {
                    RouteFails::Response
                } else if self.types_match(error, &builtin("HttpError")) {
                    RouteFails::Error
                } else {
                    RouteFails::Typed
                };
                (&**ty, fails)
            }
            ty => (ty, RouteFails::Never),
        };
        let why = if self.types_match(ty, &response) {
            return Some((RouteGives::Response, fails));
        } else if self.types_match(ty, &html) {
            if wrap != RouteWrap::None {
                return Some((RouteGives::Html, fails));
            }
            "a page is given by @page, and a part of one by @action".to_string()
        } else if wrap != RouteWrap::None {
            format!("must return HttpResponse or HtmlNode, found {ty}")
        } else if *ty == Type::Unit {
            return Some((RouteGives::Nothing, fails));
        } else if holds(Want::Data, ty) {
            return Some((RouteGives::Data, fails));
        } else {
            format!("must return HttpResponse or what fits in JSON, found {ty}")
        };
        let colon = if why.starts_with("must") { "" } else { ":" };
        self.error("C023", f.name.span, format!("@{attr} handler {}{colon} {why}", f.name.text));
        None
    }

    /// Does a filter take what stands in the `Err` of this handler?
    pub(crate) fn is_taken(&mut self, i: usize, path: &str, around: &Around, places: &[Area], span: tanda_core::Span) -> bool {
        let Type::Result(_, error) = &self.sigs[i].result else { return true };
        let near = places.iter().filter(|place| covers(&place.path, path)).flat_map(|place| &place.around.filters);
        if around.filters.iter().chain(near).any(|f| f.takes.as_ref().is_some_and(|ty| self.types_match(ty, error))) {
            return true;
        }
        let msg = format!(
            "no filter takes the {error} of this Result: name a fn({error}, HttpRequest) -> HttpResponse with @filter, or give Err(HttpError {{ status, code, message }})"
        );
        self.error("C023", span, msg);
        false
    }

    /// An annotation that is not looked at would be believed to protect something.
    pub(crate) fn useless(&mut self, f: &ast::FnDecl) {
        const ROUTES: [&str; 10] = ["get", "post", "put", "patch", "delete", "head", "options", "ws", "page", "action"];
        if f.attrs.iter().any(|a| ROUTES.contains(&a.name.text.as_str())) {
            return;
        }
        for attr in f.attrs.iter().filter(|a| matches!(a.name.text.as_str(), "middleware" | "guard" | "interceptor" | "filter" | "limit")) {
            let (name, of) = (&attr.name.text, &f.name.text);
            self.error(
                "C023",
                attr.span,
                format!("@{name} does nothing on {of}, which is no route: put it on one, or on a struct with @controller"),
            );
        }
    }

    /// Every `struct` with `@controller`, the shortest path first.
    pub(crate) fn places(&mut self, p: &ast::Program, services: &[Service]) -> Vec<Area> {
        let mut out: Vec<(Area, tanda_core::Span)> = vec![];
        for s in &p.structs {
            let around = |a: &&ast::Attr| matches!(a.name.text.as_str(), "middleware" | "guard" | "interceptor" | "filter" | "limit");
            let Some(at) = s.attrs.iter().find(|a| a.name.text == "controller") else {
                if let Some(attr) = s.attrs.iter().find(around) {
                    let name = &attr.name.text;
                    self.error(
                        "C023",
                        attr.span,
                        format!("@{name} on a struct needs @controller(\"/path\") beside it: it holds for every path below that one"),
                    );
                }
                continue;
            };
            let [(path, span)] = at.args.as_slice() else { continue };
            if !path.starts_with('/') || !s.attrs.iter().any(|a| around(&a)) {
                continue;
            }
            if path.contains("...") {
                self.error("C023", *span, "a place covers all that is below its path already, so it has no ...");
                continue;
            }
            let key = crate::normalize_route_key(path.trim_end_matches('/'));
            if let Some((_, first)) = out.iter().find(|(other, _)| crate::normalize_route_key(other.path.trim_end_matches('/')) == key) {
                let (line, _) = self.files.place(*first);
                self.error(
                    "C011",
                    *span,
                    format!("{path} has a struct with @controller already, in line {line}: only one says what stands around it"),
                );
                continue;
            }
            let Some(around) = self.around(p, &s.attrs, On::Place, services) else { continue };
            out.push((Area { path: path.clone(), around }, *span));
        }
        let mut out: Vec<Area> = out.into_iter().map(|(place, _)| place).collect();
        out.sort_by_key(|place| place.path.split('/').filter(|part| !part.is_empty()).count());
        out
    }

    /// What the annotations of a route or a place say about its surroundings. None after an error.
    pub(crate) fn around(&mut self, p: &ast::Program, attrs: &[ast::Attr], on: On, services: &[Service]) -> Option<Around> {
        let mut out = Around::default();
        let before = self.errors.len();
        for attr in attrs {
            let kind = attr.name.text.as_str();
            let alone = matches!(kind, "middleware" | "interceptor" | "filter" | "limit");
            if on == On::Socket && alone {
                self.error(
                    "C023",
                    attr.span,
                    format!("@{kind} does not go with @ws: there is no answer. @guard does, and is asked before it opens"),
                );
                continue;
            }
            match (kind, attr.args.as_slice()) {
                ("limit", [what, much]) => self.limit(&mut out, what, much),
                ("middleware", [name]) => {
                    let wanted = Type::Fn(vec![builtin("HttpRequest")], Box::new(builtin("HttpResponse")));
                    let shape = "fn(HttpRequest, fn(HttpRequest) -> HttpResponse) -> HttpResponse";
                    out.middleware.extend(
                        self.hook(p, (kind, 2, services), name, shape, |cx, params, result| {
                            let takes =
                                matches!(params, [req, next] if cx.types_match(req, &builtin("HttpRequest")) && cx.same_fn(next, &wanted));
                            (takes && cx.types_match(result, &builtin("HttpResponse"))).then_some(())
                        })
                        .map(|(hook, ())| hook),
                    );
                }
                ("guard", [name, texts @ ..]) => {
                    let shape = format!("fn(HttpRequest{}) -> Option<HttpResponse>", ", Str".repeat(texts.len()));
                    let found = self.hook(p, (kind, 1 + texts.len(), services), name, &shape, |cx, params, result| {
                        let [req, rest @ ..] = params else { return None };
                        let takes = cx.types_match(req, &builtin("HttpRequest"))
                            && rest.len() == texts.len()
                            && rest.iter().all(|ty| cx.types_match(ty, &Type::Str));
                        let gives = matches!(result, Type::Option(ty) if cx.types_match(ty, &builtin("HttpResponse")));
                        (takes && gives).then_some(())
                    });
                    let texts = texts.iter().map(|(text, _)| text.clone()).collect();
                    out.guards.extend(found.map(|(hook, ())| Hook { texts, ..hook }));
                }
                ("interceptor", [name]) => {
                    let shape = "fn(HttpRequest, fn() -> Json) -> Json, or the same with HttpResponse";
                    let found = self.hook(p, (kind, 2, services), name, shape, |cx, params, result| {
                        let [req, Type::Fn(none, given)] = params else { return None };
                        if !none.is_empty() || !cx.types_match(req, &builtin("HttpRequest")) || !cx.types_match(given, result) {
                            return None;
                        }
                        let data = *result == Type::Json;
                        (data || cx.types_match(result, &builtin("HttpResponse"))).then_some(data)
                    });
                    let Some((hook, data)) = found else { continue };
                    if let (true, On::Route(gives)) = (data, on) {
                        if gives != RouteGives::Data {
                            let msg = format!("{} takes data, and this handler gives none: take a fn() -> HttpResponse", name.0);
                            self.error("C023", name.1, msg);
                            continue;
                        }
                    }
                    out.interceptors.push(Interceptor { hook, data });
                }
                ("filter", [name]) => {
                    let shape = "fn(HttpError, HttpRequest) -> HttpResponse, or the same with a type of your own";
                    let found = self.hook(p, (kind, 2, services), name, shape, |cx, params, result| {
                        let [error, req] = params else { return None };
                        if !cx.types_match(req, &builtin("HttpRequest")) || !cx.types_match(result, &builtin("HttpResponse")) {
                            return None;
                        }
                        Some((!cx.types_match(error, &builtin("HttpError"))).then(|| error.clone()))
                    });
                    let Some((hook, takes)) = found else { continue };
                    if let Some(at) = hook.services.iter().find(|at| services[**at as usize].can_fail) {
                        let gives = &services[*at as usize].gives;
                        let msg =
                            format!("{} is asked when something went wrong, so it cannot take the {gives}, which can go wrong too", name.0);
                        self.error("C023", name.1, msg);
                        continue;
                    }
                    let known = |other: &Filter| match (&other.takes, &takes) {
                        (Some(a), Some(b)) => self.types_match(a, b),
                        (a, b) => a.is_none() && b.is_none(),
                    };
                    if out.filters.iter().any(known) {
                        self.error(
                            "C011",
                            name.1,
                            format!("a filter before {} takes the same type, so this one would never be asked", name.0),
                        );
                        continue;
                    }
                    out.filters.push(Filter { hook, takes });
                }
                _ => continue,
            }
            if [out.middleware.len(), out.guards.len(), out.interceptors.len(), out.filters.len()].into_iter().any(|n| n > MOST) {
                self.error("C022", attr.span, format!("more than {MOST} of @{kind} in one place"));
                return None;
            }
        }
        (self.errors.len() == before).then_some(out)
    }

    /// The function that an annotation names, and what `fits` finds out about its type.
    /// Its first `own` parameters are those that every function of this kind has, and what follows are services.
    pub(crate) fn hook<T>(
        &mut self,
        p: &ast::Program,
        (kind, own, services): (&str, usize, &[Service]),
        (name, span): &(String, tanda_core::Span),
        shape: &str,
        fits: impl Fn(&Self, &[Type], &Type) -> Option<T>,
    ) -> Option<(Hook, T)> {
        // Methods belong to their type, and have no names here.
        let Some(at) = p.funcs.iter().position(|g| g.owner.is_none() && g.name.text == *name) else {
            let all: Vec<&str> = p.funcs.iter().filter(|g| g.owner.is_none()).map(|g| g.name.text.as_str()).collect();
            let close = tanda_core::closest(name, all.iter().copied()).map_or(String::new(), |c| format!(", did you mean {c:?}?"));
            self.error("C010", *span, format!("no function {name:?} for @{kind}{close}"));
            return None;
        };
        let sig = &self.sigs[at];
        let params: Vec<Type> = sig.params.iter().map(|(_, ty)| ty.clone()).collect();
        let (first, more) = params.split_at(own.min(params.len()));
        let found = if sig.defaults.is_empty() && sig.generics.is_empty() { fits(self, first, &sig.result) } else { None };
        if found.is_some() {
            if let Some(lost) = more.iter().find(|ty| self.service(services, ty).is_none()) {
                let msg = match kind {
                    "check" => format!("the check {name} takes a {lost} too, and it only gets the value"),
                    _ => format!("the {kind} {name} takes a {lost}, and no function with @singleton or @scoped gives one"),
                };
                self.error("C023", *span, msg);
                return None;
            }
        }
        let services = more.iter().filter_map(|ty| self.service(services, ty)).collect();
        if found.is_none() {
            let more = if kind == "check" { "" } else { ". Services can follow its arguments" };
            self.error("C023", *span, format!("the {kind} {name} must be a {shape}{more}"));
        }
        found.map(|found| (Hook { func: at as u32, texts: vec![], services }, found))
    }

    fn same_fn(&self, a: &Type, b: &Type) -> bool {
        let (Type::Fn(takes, gives), Type::Fn(others, other)) = (a, b) else { return false };
        takes.len() == others.len() && takes.iter().zip(others).all(|(a, b)| self.types_match(a, b)) && self.types_match(gives, other)
    }

    fn limit(&mut self, out: &mut Around, (what, at): &(String, tanda_core::Span), (much, span): &(String, tanda_core::Span)) {
        let (slot, units, example): (_, &[(&str, u64)], _) = match what.as_str() {
            "body" => (&mut out.body, &[("B", 1), ("KB", 1 << 10), ("MB", 1 << 20)], "\"5 MB\", with B, KB or MB"),
            "time" => (&mut out.time, &[("ms", 1), ("s", 1000), ("min", 60_000)], "\"2 s\", with ms, s or min"),
            "file" => (&mut out.file, &[("B", 1), ("KB", 1 << 10), ("MB", 1 << 20)], "\"1 MB\", with B, KB or MB"),
            "part header" => (&mut out.part_header, &[("B", 1), ("KB", 1 << 10)], "\"8 KB\", with B or KB"),
            "parts" => (&mut out.parts, &[("", 1)], "\"20\""),
            _ => {
                let all = "\"body\", \"time\", \"file\", \"parts\" and \"part header\"";
                return self.error("C010", *at, format!("@limit has no {what:?}: there are {all}"));
            }
        };
        // A body is text in the program, so it cannot be longer than a text.
        let (most, shown) = match what.as_str() {
            "body" | "file" => (64 << 20, "64 MB"),
            "part header" => (64 << 10, "64 KB"),
            "parts" => (1000, "1000"),
            _ => (24 * 3600 * 1000, "1440 min"),
        };
        match amount(much, units) {
            Some(_) if slot.is_some() => self.error("C011", *at, format!("@limit({what:?}) is there twice")),
            Some(n) if n <= most => *slot = Some(n),
            Some(_) => self.error("C022", *span, format!("{much} is more than the most for {what:?}: {shown}")),
            None => self.error("C022", *span, format!("the limit is written as in {example}")),
        }
    }

    pub(crate) fn route_status(&mut self, f: &ast::FnDecl, is_ws: bool, gives: RouteGives) -> Option<Option<u16>> {
        let Some(attr) = f.attrs.iter().find(|a| a.name.text == "status" && a.args.len() == 1) else { return Some(None) };
        if is_ws || gives == RouteGives::Response {
            let why = if is_ws { "a WebSocket has none" } else { "its HttpResponse has one already" };
            self.error("C023", attr.span, format!("@status does nothing on {}: {why}", f.name.text));
            return None;
        }
        Some(attr.args[0].0.parse().ok())
    }
}
