//! What a function with `@get`, `@post`, `@page` or `@action` takes and gives, and the functions that `@guard` names.
use crate::wants::{holds, Want};
use crate::Cx;
use tanda_core::hir::{RouteFrom, RouteGives, RouteParam, RouteWrap};
use tanda_core::{ast, Type};

/// One value of an address: a text, or what can be read from one.
fn scalar(ty: &Type) -> bool {
    matches!(ty, Type::Str | Type::Int | Type::Float | Type::Bool)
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

impl Cx<'_> {
    /// Where each parameter comes from. None after an error.
    pub(crate) fn route_params(&mut self, i: usize, f: &ast::FnDecl, attr: &str, method: &str, path: &str) -> Option<Vec<RouteParam>> {
        let request = tanda_core::types::record("HttpRequest").expect("HttpRequest record");
        let sig = &self.sigs[i];
        let needed = sig.params.len() - sig.defaults.len();
        let parts = names(path);
        let mut out: Vec<RouteParam> = vec![];
        let mut wrong = None;
        for (k, (name, ty)) in sig.params.iter().enumerate() {
            let default = k.checked_sub(needed).map(|k| sig.defaults[k].0.clone());
            let from = if self.types_match(ty, &request) {
                RouteFrom::Request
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
                        "{name} would be the body, and {method} has none: take a Str, Int, Float, Bool or an Option of one from the address, or an HttpRequest"
                    ));
                } else if let Some(first) = out.iter().find(|p| p.from == RouteFrom::Body) {
                    wrong = Some(format!("{} and {name} would both be the body: put them into one struct", first.name));
                } else if let Some(inner) = checked(ty).filter(|t| !matches!(t, Type::Record(_))) {
                    wrong = Some(format!("{name} is a form that may be wrong, so it has a struct for its fields and not {inner}"));
                } else if !holds(Want::Read, ty) {
                    wrong = Some(format!("{name} would be the body, and {ty} cannot be read from JSON"));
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

    pub(crate) fn route_gives(&mut self, i: usize, f: &ast::FnDecl, attr: &str, wrap: RouteWrap) -> Option<RouteGives> {
        let response = tanda_core::types::record("HttpResponse").expect("HttpResponse record");
        let html = tanda_core::types::record("HtmlNode").expect("HtmlNode record");
        let ty = &self.sigs[i].result;
        let why = if self.types_match(ty, &response) {
            return Some(RouteGives::Response);
        } else if self.types_match(ty, &html) {
            if wrap != RouteWrap::None {
                return Some(RouteGives::Html);
            }
            "a page is given by @page, and a part of one by @action".to_string()
        } else if wrap != RouteWrap::None {
            format!("must return HttpResponse or HtmlNode, found {ty}")
        } else if *ty == Type::Unit {
            return Some(RouteGives::Nothing);
        } else if holds(Want::Data, ty) {
            return Some(RouteGives::Data);
        } else {
            format!("must return HttpResponse or what fits in JSON, found {ty}")
        };
        let colon = if why.starts_with("must") { "" } else { ":" };
        self.error("C023", f.name.span, format!("@{attr} handler {}{colon} {why}", f.name.text));
        None
    }

    /// `@guard("signed_in")`: a function that takes the request and gives None to go on, or the answer. `@guard("may", "orders:write")`
    /// gives it a text more, so one function can guard many handlers.
    pub(crate) fn route_guards(&mut self, p: &ast::Program, f: &ast::FnDecl, is_ws: bool) -> Option<Vec<(u32, Vec<String>)>> {
        let request = tanda_core::types::record("HttpRequest").expect("HttpRequest record");
        let response = tanda_core::types::record("HttpResponse").expect("HttpResponse record");
        let mut out = vec![];
        for attr in f.attrs.iter().filter(|a| a.name.text == "guard" && !a.args.is_empty()) {
            let (name, span) = &attr.args[0];
            if is_ws {
                self.error("C023", attr.span, "@guard does not go with @ws yet: look at the first message instead");
                return None;
            }
            let Some(at) = p.funcs.iter().position(|g| g.name.text == *name) else {
                let all: Vec<&str> = p.funcs.iter().map(|g| g.name.text.as_str()).collect();
                let close = tanda_core::closest(name, all.iter().copied()).map_or(String::new(), |c| format!(", did you mean {c:?}?"));
                self.error("C010", *span, format!("no function {name:?} for @guard{close}"));
                return None;
            };
            let sig = &self.sigs[at];
            let texts = &attr.args[1..];
            let takes = match sig.params.as_slice() {
                [(_, first), rest @ ..] => {
                    self.types_match(first, &request)
                        && rest.len() == texts.len()
                        && rest.iter().all(|(_, ty)| self.types_match(ty, &Type::Str))
                }
                [] => false,
            };
            let gives = matches!(&sig.result, Type::Option(ty) if self.types_match(ty, &response));
            if !takes || !gives {
                self.error(
                    "C023",
                    *span,
                    format!("the guard {name} must be a fn(HttpRequest{}) -> Option<HttpResponse>", ", Str".repeat(texts.len())),
                );
                return None;
            }
            out.push((at as u32, texts.iter().map(|(text, _)| text.clone()).collect()));
        }
        Some(out)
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
