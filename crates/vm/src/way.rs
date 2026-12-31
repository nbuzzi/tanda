//! The way of one request through the program: middleware, guards, parameters, interceptors, the handler, and filters for what went wrong.
//! docs/decisions/035-the-way-of-a-request.md has the order and the reasons.
//!
//! `web_serve` and `web_ask` both go through here. What is called with `next` is a small function of the program with a number inside, and
//! `Way::links` knows what that number stands for as long as whoever got it is running.
use crate::bind;
use crate::code::{Closure, Code, CompiledRoute};
use crate::exec::Vm;
use crate::shield;
use crate::values::{error, fault, owns, Fault};
use crate::watch;
use crate::web::{build_http_request, extract_http_response, route_pattern, with_file, ws_route_pattern};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tanda_core::clock::{self, Instant};
use tanda_core::hir::{Around, Asks, Hook, RouteFails, RouteFrom, RouteGives};
use tanda_core::net::{file_mark, FILE_HEADER};
use tanda_core::types::alike;
use tanda_core::value::{Map, Record};
use tanda_core::{Type, Value};
use tanda_std::rules;
use tanda_web::multipart;
use tanda_web::request::{Limits, Method, Parser, Request, Step, MAX_BODY};
use tanda_web::response::Response;
use tanda_web::route::{Found, Routes};

/// How long the program may work on one request, when no `@limit` says something else.
pub(crate) const TIME: Duration = Duration::from_secs(30);
/// How many `web_ask` may run inside of handlers that `web_ask` called. Each takes room on the stack.
const ASKS: usize = 4;
/// The code of an error that `Way::wrong` says more about. It never leaves this file.
const RAISED: &str = "HTTP";

/// A piece of the path of a place
enum Piece {
    Word(String),
    Any,
}

/// The routes and places of a program, made once
pub(crate) struct Table {
    pub http: Routes<usize>,
    pub ws: Routes<usize>,
    /// For each of `Code::places`
    places: Vec<Vec<Piece>>,
    /// The `@limit("body", ...)` of each route and of each place
    bodies: (Vec<Option<u64>>, Vec<Option<u64>>),
    /// The limits of a form with files, those of each route and then of each place: `file`, `parts`, `part header`
    uploads: (Vec<UploadLimits>, Vec<UploadLimits>),
}

impl Table {
    fn new(code: &Code) -> Result<Table, Fault> {
        let of = |ws: bool| -> Result<Routes<usize>, Fault> {
            let all = code.routes.iter().enumerate().filter(|(_, r)| (r.method == "WS") == ws);
            let patterns: Vec<(String, usize)> = all.map(|(i, r)| (if ws { ws_route_pattern(r) } else { route_pattern(r) }, i)).collect();
            let what = if ws { "WebSocket" } else { "HTTP" };
            Routes::build(patterns.iter().map(|(p, i)| (p.as_str(), *i)).collect())
                .map_err(|e| error("R004", format!("invalid {what} route table: {e}")))
        };
        let piece = |part: &str| match part.starts_with([':', '{']) {
            true => Piece::Any,
            false => Piece::Word(part.to_string()),
        };
        let places = code.places.iter().map(|place| place.path.split('/').filter(|part| !part.is_empty()).map(piece).collect());
        let bodies = (code.routes.iter().map(|r| r.around.body).collect(), code.places.iter().map(|p| p.around.body).collect());
        let upload = |around: &Around| [around.file, around.parts, around.part_header];
        let uploads = (code.routes.iter().map(|r| upload(&r.around)).collect(), code.places.iter().map(|p| upload(&p.around)).collect());
        Ok(Table { http: of(false)?, ws: of(true)?, places: places.collect(), bodies, uploads })
    }

    /// The places that cover this path, from the outside to the inside.
    fn around(&self, path: &str) -> Vec<usize> {
        let parts: Vec<&str> = path.strip_prefix('/').unwrap_or("").split('/').collect();
        let covers = |place: &[Piece]| {
            place.len() <= parts.len()
                && place
                    .iter()
                    .zip(&parts)
                    .all(|(piece, part)| matches!(piece, Piece::Any) || matches!(piece, Piece::Word(word) if word == part))
        };
        (0..self.places.len()).filter(|i| covers(&self.places[*i])).collect()
    }

    /// May this request be answered while others are? `beside` is what `Code::beside` says. All that could run for it has to be so: what
    /// stands around the handler, its filters, and the services that are made for each request.
    pub fn beside(&self, code: &Code, beside: &[bool], method: Method, path: &str) -> bool {
        let route = match self.http.find(method, path) {
            Found::Match { value, .. } => Some(&code.routes[*value]),
            _ => None,
        };
        let places = self.around(path).into_iter().map(|i| &code.places[i].around);
        let arounds: Vec<_> = places.chain(route.map(|route| &route.around)).collect();
        if !arounds.iter().flat_map(|around| around.funcs()).chain(route.map(|route| route.func)).all(|func| beside[func as usize]) {
            return false;
        }
        // The functions of `@check` look at the body.
        let bodies = route.into_iter().flat_map(|route| &route.params).filter(|param| param.from == RouteFrom::Body);
        let checked =
            |of: &Arc<str>| bodies.clone().any(|param| param.ty.any(&|ty| matches!(ty, Type::Record(s) if s.name.as_ref() == Some(of))));
        if !code.rules.iter().all(|rules| rules.checks.iter().all(|func| beside[*func as usize]) || !checked(&rules.of)) {
            return false;
        }
        let params = route.into_iter().flat_map(|route| &route.params).filter_map(|param| match param.from {
            RouteFrom::Service(at) => Some(at),
            _ => None,
        });
        let mut services: Vec<u32> =
            arounds.iter().flat_map(|around| around.hooks()).flat_map(|hook| hook.services.iter().copied()).chain(params).collect();
        let mut seen = vec![false; code.services.len()];
        while let Some(at) = services.pop() {
            let service = &code.services[at as usize];
            // A @singleton was made before the server listened.
            if !std::mem::replace(&mut seen[at as usize], true) && service.scoped {
                if !beside[service.func as usize] {
                    return false;
                }
                services.extend(service.params.iter().filter_map(|asks| match asks {
                    Asks::Service(other) => Some(*other),
                    Asks::Request => None,
                }));
            }
        }
        true
    }

    /// The most bytes of a body for this method and path: what the nearest `@limit` says, that of the route or of the place that is deepest
    /// inside.
    pub fn body(&self, method: Method, path: &str) -> usize {
        let own = match self.http.find(method, path) {
            Found::Match { value, .. } => self.bodies.0[*value],
            _ => None,
        };
        let near = own.or_else(|| self.around(path).into_iter().rev().find_map(|i| self.bodies.1[i]));
        near.map_or(MAX_BODY, |bytes| bytes as usize)
    }

    /// The limits of a form with files for this route and path, each from the nearest `@limit` as that of the body.
    fn upload(&self, route: usize, path: &str) -> multipart::Limits {
        let places = self.around(path);
        let near =
            |at: usize| self.uploads.0[route][at].or_else(|| places.iter().rev().find_map(|i| self.uploads.1[*i][at])).map(|n| n as usize);
        let usual = multipart::Limits::default();
        multipart::Limits {
            file: near(0).unwrap_or(usual.file),
            parts: near(1).unwrap_or(usual.parts),
            header: near(2).unwrap_or(usual.header),
        }
    }
}

type UploadLimits = [Option<u64>; 3];

/// What a request is for
#[derive(Clone)]
enum Goes {
    Route(usize),
    /// No handler: 404, 405, or the answer to an `OPTIONS` that nobody wrote a handler for
    Nowhere(Response),
}

fn takes_raw(route: &CompiledRoute) -> bool {
    route.params.iter().any(|param| param.takes_raw())
}

/// `HttpRequest.body` is a text, and nothing is converted without saying so. So a body that is no text is for a handler with a parameter of
/// `Bytes` or one that takes files, and otherwise no function of the program sees the request. This is the answer then.
fn not_text(code: &Code, request: &Request, goes: &Goes) -> Option<Response> {
    if std::str::from_utf8(&request.body).is_ok() {
        return None;
    }
    match goes {
        Goes::Route(i) if takes_raw(&code.routes[*i]) => None,
        Goes::Route(_) => Some(bind::refusal(400, "the body is not UTF-8", "")),
        Goes::Nowhere(answer) => Some(answer.clone()),
    }
}

/// One request, and all that stands around its handler
pub(crate) struct Served {
    request: Request,
    whole: Value,
    params: Vec<(String, String)>,
    /// Which of `Code::places`, from the outside to the inside
    places: Vec<usize>,
    goes: Goes,
    middleware: Vec<Hook>,
    /// Interceptors, those of answers around those of data
    answers: Vec<Hook>,
    data: Vec<Hook>,
    pub time: Duration,
    /// The services with `@scoped` that were made for this request, by their position in `Code::services`. The same ones when a middleware
    /// passes on another request.
    made: Arc<Mutex<HashMap<u32, Value>>>,
}

impl Served {
    fn new(code: &Code, table: &Table, request: Request, goes: Goes, params: Vec<(String, String)>) -> Served {
        let places = table.around(&request.path);
        let route = match goes {
            Goes::Route(i) => Some(i),
            Goes::Nowhere(_) => None,
        };
        let around = || places.iter().map(|i| &code.places[*i].around).chain(route.map(|i| &code.routes[i].around));
        let middleware = around().flat_map(|a| a.middleware.iter().cloned()).collect();
        let gives_data = route.is_some_and(|i| code.routes[i].gives == RouteGives::Data);
        let inner = |data: bool| -> Vec<Hook> {
            if route.is_none() || (data && !gives_data) {
                return vec![];
            }
            around().flat_map(|a| a.interceptors.iter().filter(|i| i.data == data).map(|i| i.hook.clone())).collect()
        };
        let (answers, data) = (inner(false), inner(true));
        let time = around().filter_map(|a| a.time).next_back().map_or(TIME, Duration::from_millis);
        // `serve` and `opens` have refused a body that is no text, unless the handler takes it as bytes or takes files.
        let body = match route.is_some_and(|i| takes_raw(&code.routes[i])) {
            true => "",
            false => std::str::from_utf8(&request.body).unwrap_or_default(),
        };
        let whole = build_http_request(&request, body, &params);
        Served { request, whole, params, places, goes, middleware, answers, data, time, made: Arc::default() }
    }

    /// Which services the handler and what stands around it may ask for, by position
    fn needs(&self, code: &Code) -> Vec<bool> {
        let mut needs = vec![false; code.services.len()];
        let mut around = self.places.iter().map(|i| &code.places[*i].around).collect::<Vec<_>>();
        if let Goes::Route(i) = self.goes {
            let route = &code.routes[i];
            around.push(&route.around);
            for param in &route.params {
                if let RouteFrom::Service(at) = param.from {
                    needs[at as usize] = true;
                }
            }
        }
        for at in around.iter().flat_map(|around| around.hooks()).flat_map(|hook| &hook.services) {
            needs[*at as usize] = true;
        }
        // Each one is after those that it is made from.
        for at in (0..needs.len()).rev() {
            if needs[at] {
                for asks in &code.services[at].params {
                    if let Asks::Service(other) = asks {
                        needs[*other as usize] = true;
                    }
                }
            }
        }
        needs
    }

    /// The same request on its way, with what a middleware changed in it.
    fn with(self: &Arc<Served>, whole: Value) -> Result<Arc<Served>, Fault> {
        let (Value::Record(new), Value::Record(old)) = (&whole, &self.whole) else { return Err(fault("HttpRequest")) };
        if Arc::ptr_eq(new, old) {
            return Ok(self.clone());
        }
        let ([method, path, body, query, headers, params], [old_method, old_path, old_body, old_query, old_headers, old_params]) =
            (&new.fields[..], &old.fields[..])
        else {
            return Err(fault("HttpRequest"));
        };
        if method != old_method || path != old_path {
            return Err(error("R004", "next() got a request with another method or path, but the route of this one is chosen already"));
        }
        let mut request = self.request.clone();
        if query != old_query {
            request.query = pairs(query);
        }
        if headers != old_headers {
            request.headers = tanda_web::request::Headers::of(pairs(headers));
        }
        if let (true, Value::Str(text)) = (body != old_body, body) {
            request.body = text.as_bytes().to_vec();
        }
        let params = if params != old_params { pairs(params) } else { self.params.clone() };
        Ok(Arc::new(Served {
            request,
            whole,
            params,
            places: self.places.clone(),
            goes: self.goes.clone(),
            middleware: self.middleware.clone(),
            answers: self.answers.clone(),
            data: self.data.clone(),
            time: self.time,
            made: self.made.clone(),
        }))
    }
}

fn pairs(map: &Value) -> Vec<(String, String)> {
    let Value::Map(map) = map else { return vec![] };
    map.iter().map(|(name, value)| (tanda_std::text(&name.0), tanda_std::text(value))).collect()
}

/// What a `next` goes on with
#[derive(Clone)]
enum Link {
    Middleware { served: Arc<Served>, at: usize },
    Answers { served: Arc<Served>, args: Arc<Vec<Value>>, at: usize },
    Data { served: Arc<Served>, args: Arc<Vec<Value>>, at: usize },
}

/// Why there is no answer yet
enum Wrong {
    /// The handler gave `Err(HttpResponse)`
    Answer(Value),
    /// The handler gave `Err(e)`, and a filter takes its type
    Typed(Value),
    /// The body does not fit the rules of its struct: a `Form` that says why
    Rules(Value),
    /// The visitor did something wrong, or the handler gave None or `Err(HttpError)`
    Http { status: i64, code: String, message: String },
    /// The program worked on it for longer than this
    Time(Duration),
    /// The program has a mistake, or something that it needs is not there
    Program(tanda_core::Error),
}

#[derive(Default)]
pub(crate) struct Way {
    table: Option<Arc<Table>>,
    /// With whether it was made inside of a `par_map`
    links: HashMap<u64, (Link, bool)>,
    last: u64,
    /// The services with `@singleton`, by their position in `Code::services`
    services: HashMap<u32, Value>,
    /// What `web_use` put in the place of some
    fixed: HashMap<u32, Value>,
    /// All of them are there.
    ready: bool,
    /// One of them is being made.
    making: bool,
    /// More about the last error with the code `RAISED`
    wrong: Option<Wrong>,
    /// The end of the time of the whole program, while `Vm::until` is that of a request
    end: Option<Instant>,
    timed: usize,
    asks: usize,
    /// A job runs.
    pub in_job: bool,
    /// The time that `web_tick` has reached, and when each job runs next, in milliseconds
    pub ticked: u64,
    pub due: Vec<u64>,
}

impl Way {
    /// For a thread of `par_map`: the same services, and no request of its own yet
    /// The service at this position when it is there already: a singleton, or what `web_use` put there
    pub fn kept(&self, at: u32, scoped: bool) -> Option<Value> {
        match scoped {
            true => self.fixed.get(&at).cloned(),
            false => self.services.get(&at).cloned(),
        }
    }

    /// Was the last error one of the time? It is taken away then.
    pub fn raised(&mut self) -> Option<()> {
        matches!(self.wrong.take(), Some(Wrong::Time(_))).then_some(())
    }

    pub fn for_thread(&self) -> Way {
        let (services, fixed) = (self.services.clone(), self.fixed.clone());
        Way { table: self.table.clone(), services, fixed, ready: self.ready, asks: self.asks, ..Way::default() }
    }
}

impl Vm<'_> {
    pub(crate) fn table(&mut self) -> Result<Arc<Table>, Fault> {
        if let Some(table) = &self.way.table {
            return Ok(table.clone());
        }
        let table = Arc::new(Table::new(self.code)?);
        self.way.table = Some(table.clone());
        Ok(table)
    }

    /// Makes the services with `@singleton` that are not there yet: all of them for a server, before the first visitor comes, and for one
    /// request or job those that it may need, which `needed` says by position.
    pub(crate) fn singletons(&mut self, stack: &mut Vec<Value>, base: usize, needed: Option<Vec<bool>>) -> Result<(), Fault> {
        let code = self.code;
        if self.way.ready || code.services.is_empty() {
            return Ok(());
        }
        for (at, service) in code.services.iter().enumerate() {
            let at = at as u32;
            if service.scoped || self.way.services.contains_key(&at) || needed.as_ref().is_some_and(|needed| !needed[at as usize]) {
                continue;
            }
            let name = &code.protos[service.func as usize].name;
            if self.way.making {
                return Err(error("R010", format!("{name} is needed for a request that a @singleton sends while it is being made")));
            }
            // Each thread would make its own.
            if self.inside {
                let msg = format!("{name} is made with the first request, and that cannot be inside of a par_map: send one before it");
                return Err(error("R011", msg));
            }
            let args = service.params.iter().filter_map(|asks| match asks {
                Asks::Service(at) => self.way.services.get(at).cloned(),
                Asks::Request => None,
            });
            let args: Vec<Value> = args.collect();
            self.way.making = true;
            let value = self.invoke_func(stack, base, service.func, &args);
            self.way.making = false;
            let value = match (value?, service.fails) {
                (value, RouteFails::Never) => value,
                (Value::Ok(value), _) => (*value).clone(),
                (Value::Err(why), _) => return Err(error("R007", format!("{name} gave Err({})", tanda_std::text(&why)))),
                _ => return Err(fault("a Result")),
            };
            self.way.services.insert(at, value);
        }
        self.way.ready = needed.is_none();
        Ok(())
    }

    /// The service at this position, made for this request when it is not there yet.
    fn service(&mut self, stack: &mut Vec<Value>, base: usize, served: &Served, at: u32) -> Result<Value, Fault> {
        let service = &self.code.services[at as usize];
        if !service.scoped {
            return self.way.services.get(&at).cloned().ok_or_else(|| fault("a service"));
        }
        if let Some(value) = self.way.fixed.get(&at) {
            return Ok(value.clone());
        }
        let made = |served: &Served| served.made.lock().unwrap_or_else(PoisonError::into_inner).get(&at).cloned();
        if let Some(value) = made(served) {
            return Ok(value);
        }
        let mut args = Vec::with_capacity(service.params.len());
        for asks in &service.params {
            args.push(match asks {
                Asks::Request => served.whole.clone(),
                Asks::Service(at) => self.service(stack, base, served, *at)?,
            });
        }
        let value = match (self.invoke_func(stack, base, service.func, &args)?, service.fails) {
            (value, RouteFails::Never) => value,
            (Value::Ok(value), _) => (*value).clone(),
            (Value::Err(why), fails) => {
                let text = format!("a service gave Err({})", tanda_std::text(&why));
                let wrong = if fails == RouteFails::Response { Wrong::Answer((*why).clone()) } else { http_error(&why)? };
                return Err(self.raise(wrong, text));
            }
            _ => return Err(fault("a Result")),
        };
        served.made.lock().unwrap_or_else(PoisonError::into_inner).insert(at, value.clone());
        Ok(value)
    }

    /// Calls a function that stands around a handler, with its own arguments and then its services.
    fn hook(&mut self, stack: &mut Vec<Value>, base: usize, served: &Served, hook: &Hook, own: Vec<Value>) -> Result<Value, Fault> {
        let mut args = own;
        for at in &hook.services {
            args.push(self.service(stack, base, served, *at)?);
        }
        self.invoke_func(stack, base, hook.func, &args)
    }

    /// The answer to a request. An error only when the whole program has to end.
    pub(crate) fn serve(&mut self, stack: &mut Vec<Value>, base: usize, table: &Table, request: Request) -> Result<Response, Fault> {
        let nowhere = |resp: Response| (Goes::Nowhere(resp), vec![]);
        let (goes, params) = match table.http.find(request.method, &request.path) {
            Found::Match { value, params } => (Goes::Route(*value), params),
            Found::WrongMethod { allow } if request.method == Method::Options => {
                let methods = if allow.split(", ").any(|m| m == "OPTIONS") { allow } else { format!("{allow}, OPTIONS") };
                nowhere(shield::preflight(&request, &methods, &self.origins))
            }
            Found::NotFound if matches!(table.ws.find(Method::Get, &request.path), Found::Match { .. }) => {
                let resp = Response::text(426, "Upgrade Required\n");
                let resp = resp.with("Upgrade", "websocket").and_then(|r| r.with("Sec-WebSocket-Version", "13"));
                nowhere(resp.unwrap_or_else(|_| Response::text(426, "Upgrade Required\n")))
            }
            other => nowhere(other.response().unwrap_or_else(|| Response::text(404, "Not Found\n"))),
        };
        if let Some(refused) = not_text(self.code, &request, &goes) {
            return Ok(refused);
        }
        let served = Arc::new(Served::new(self.code, table, request, goes, params));
        self.singletons(stack, base, Some(served.needs(self.code)))?;
        let answer = match served.middleware.is_empty() {
            true => self.route(stack, base, &served)?,
            false => self.timed(served.time, |vm| vm.through(stack, base, &served, 0))?,
        };
        Ok(self.sent(&served, answer))
    }

    /// Puts the file into an answer of `http_file`. On its way the answer only says which file it is, because the body that the program
    /// sees is text. When something on the way gave it a body, that one is sent.
    fn sent(&mut self, served: &Served, mut answer: Response) -> Response {
        let Some(name) = answer.take(FILE_HEADER) else { return answer };
        let path = name.strip_prefix(file_mark()).unwrap_or_default();
        if !answer.body.is_empty() || path.is_empty() {
            return answer;
        }
        if let Some(watched) = self.host.watched() {
            watch::sent(watched, &served.request.path, path);
        }
        let made = match clock::paused(|| self.host.call("read_bytes", &[Value::str(path)], &[])) {
            Ok(Value::Bytes(bytes)) => with_file(answer, &served.request, path, &bytes).map_err(|why| error("R004", why)),
            Ok(_) => Err(fault("Bytes")),
            Err(error) => Err(error.into()),
        };
        made.unwrap_or_else(|fault| {
            self.log(served, 500, fault.code, &fault.msg);
            self.internal(served, &fault.msg)
        })
    }

    /// Asks the guards of a WebSocket, and makes the services of its handler. `Err` is an answer in the place of the handshake, and `Ok` has
    /// the time for each turn of the handler, and the services.
    pub(crate) fn opens(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        table: &Table,
        request: &Request,
        params: Vec<(String, String)>,
        route: usize,
    ) -> Result<Result<(Duration, Vec<Value>), Response>, Fault> {
        if let Some(refused) = not_text(self.code, request, &Goes::Route(route)) {
            return Ok(Err(refused));
        }
        let served = Arc::new(Served::new(self.code, table, request.clone(), Goes::Route(route), params));
        let mut opens = None;
        let answer = self.guarded(stack, base, &served, |vm, stack| {
            vm.timed(served.time, |vm| {
                // A browser lets a page of any site open a WebSocket, and sends the cookies of the visitor with it.
                if !vm.welcome(request) {
                    return Err(vm.refused(403, "this comes from another site"));
                }
                Ok(match vm.guards(stack, base, &served, route)? {
                    Some(answer) => answer,
                    None => {
                        let asked = vm.code.routes[route].params.iter().filter_map(|param| match param.from {
                            RouteFrom::Service(at) => Some(at),
                            _ => None,
                        });
                        opens = Some(asked.map(|at| vm.service(stack, base, &served, at)).collect::<Result<Vec<Value>, Fault>>()?);
                        Response::new(204)
                    }
                })
            })
        })?;
        Ok(opens.map(|services| (served.time, services)).ok_or_else(|| self.sent(&served, answer)))
    }

    /// The middleware at this place in its list, and what is behind it.
    fn through(&mut self, stack: &mut Vec<Value>, base: usize, served: &Arc<Served>, at: usize) -> Result<Response, Fault> {
        let Some(hook) = served.middleware.get(at) else { return self.route(stack, base, served) };
        let next = Link::Middleware { served: served.clone(), at: at + 1 };
        self.guarded(stack, base, served, |vm, stack| {
            let answer =
                vm.linked(next, Nexts::Request, |vm, next| vm.hook(stack, base, served, hook, vec![served.whole.clone(), next]))?;
            extract_http_response(&answer).map_err(|why| error("R004", why))
        })
    }

    /// Guards, parameters, and the handler with its interceptors.
    fn route(&mut self, stack: &mut Vec<Value>, base: usize, served: &Arc<Served>) -> Result<Response, Fault> {
        let at = match &served.goes {
            Goes::Route(at) => *at,
            Goes::Nowhere(answer) => return self.nowhere(stack, base, served, answer),
        };
        let code = self.code;
        let route = &code.routes[at];
        self.guarded(stack, base, served, |vm, stack| {
            vm.timed(served.time, |vm| {
                // A page of any site can send a request here, and the browser adds the cookies of the visitor to it.
                let changes = !matches!(served.request.method, Method::Get | Method::Head | Method::Options);
                if changes && !vm.welcome(&served.request) {
                    return Err(vm.refused(403, "this comes from another site"));
                }
                if let Some(answer) = vm.guards(stack, base, served, at)? {
                    return Ok(answer);
                }
                // Before anything of the visitor is read: who may not come in is not told what is wrong with the body.
                let mut services = vec![];
                for param in &route.params {
                    if let RouteFrom::Service(at) = param.from {
                        services.push(vm.service(stack, base, served, at)?);
                    }
                }
                let limits = vm.table()?.upload(at, &served.request.path);
                let sent = bind::sent(route, &served.request, &limits);
                let sent = sent.map_err(|(status, why)| vm.refused(status.into(), why))?;
                let args = bind::arguments(route, &served.request, &sent, &served.params, &services, &code.rules, || served.whole.clone());
                let mut args = args.map_err(|no| match no {
                    bind::No::Says(status, why) => vm.refused(status.into(), why),
                    bind::No::Rules(form) => vm.raise(Wrong::Rules(form), "the body does not fit the rules"),
                })?;
                vm.checked(stack, base, route, &served.request, &sent, &mut args)?;
                vm.answers(stack, base, served, route, &Arc::new(args), 0)
            })
        })
    }

    /// Asks the functions of `@check` about the body. What they say goes into the `Form`, for a handler that takes one.
    fn checked(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        route: &CompiledRoute,
        request: &Request,
        sent: &bind::Sent,
        args: &mut [Value],
    ) -> Result<(), Fault> {
        for (arg, param) in args.iter_mut().zip(&route.params) {
            let inner = bind::of_form(&param.ty);
            let value = match (param.from, &*arg) {
                (RouteFrom::Body, Value::Err(_)) if inner.is_some() => continue,
                (RouteFrom::Body, Value::Ok(value)) if inner.is_some() => (**value).clone(),
                (RouteFrom::Body, value) => value.clone(),
                _ => continue,
            };
            let mut errors = Map::default();
            self.checks(stack, base, &value, 0, &mut String::new(), &mut errors)?;
            if errors.is_empty() {
                continue;
            }
            let form = bind::form(route, request, sent, inner.unwrap_or(&param.ty), errors);
            if inner.is_none() {
                return Err(self.raise(Wrong::Rules(form), "the body does not fit the rules"));
            }
            *arg = Value::Err(Arc::new(form));
        }
        Ok(())
    }

    /// What the functions of `@check` say about this value and what is inside of it
    fn checks(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        value: &Value,
        deep: usize,
        at: &mut String,
        out: &mut Map,
    ) -> Result<(), Fault> {
        let code = self.code;
        if rules::full(out) || rules::simple(value, deep) || code.rules.iter().all(|rules| rules.checks.is_empty()) {
            return Ok(());
        }
        for func in rules::of(&code.rules, value).into_iter().flat_map(|rules| &rules.checks) {
            let said = self.invoke_func(stack, base, *func, std::slice::from_ref(value))?;
            let Value::Map(said) = said else { return Err(fault("a map")) };
            rules::add(out, at, &said);
        }
        rules::inside(value, at, &mut |value, at| self.checks(stack, base, value, deep + 1, at, out))
    }

    /// `mistakes(value)`: the rules of fields first, and what `@check` says about a value whose fields are right.
    pub(crate) fn mistakes(&mut self, stack: &mut Vec<Value>, base: usize, value: &Value) -> Result<Value, Fault> {
        let mut out = rules::mistakes(&self.code.rules, value)?;
        if out.is_empty() {
            self.checks(stack, base, value, 0, &mut String::new(), &mut out)?;
        }
        Ok(Value::Map(Arc::new(out)))
    }

    /// `web_use(value)`: a test puts something in the place of a service.
    pub(crate) fn web_use(&mut self, at: u32, value: Value) -> Result<Value, Fault> {
        let service = &self.code.services[at as usize];
        if !service.scoped {
            if self.way.services.contains_key(&at) && !self.way.fixed.contains_key(&at) {
                let name = &self.code.protos[service.func as usize].name;
                return Err(error("R010", format!("{name} has made its service already: web_use stands before the first web_ask")));
            }
            self.way.services.insert(at, value.clone());
        }
        self.way.fixed.insert(at, value);
        Ok(Value::Unit)
    }

    /// The answer of the first guard that has one.
    fn guards(&mut self, stack: &mut Vec<Value>, base: usize, served: &Served, route: usize) -> Result<Option<Response>, Fault> {
        let code = self.code;
        let places = served.places.iter().flat_map(|i| &code.places[*i].around.guards);
        for guard in places.chain(&code.routes[route].around.guards) {
            let args: Vec<Value> = std::iter::once(served.whole.clone()).chain(guard.texts.iter().map(Value::str)).collect();
            if let Value::Some(answer) = self.hook(stack, base, served, guard, args)? {
                return extract_http_response(&answer).map(Some).map_err(|why| error("R004", why));
            }
        }
        Ok(None)
    }

    /// The interceptor of answers at this place in its list, and what is behind it.
    fn answers(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        served: &Arc<Served>,
        route: &CompiledRoute,
        args: &Arc<Vec<Value>>,
        at: usize,
    ) -> Result<Response, Fault> {
        let Some(hook) = served.answers.get(at) else {
            let value = self.data(stack, base, served, route, args, 0)?;
            // The handler got a form with mistakes.
            let refused = args.iter().zip(&route.params).any(|(arg, p)| p.from == RouteFrom::Body && matches!(arg, Value::Err(_)));
            return bind::answer(route, &served.request, &value, refused).map_err(|why| error("R004", why));
        };
        let next = Link::Answers { served: served.clone(), args: args.clone(), at: at + 1 };
        let answer = self.linked(next, Nexts::Nothing, |vm, next| vm.hook(stack, base, served, hook, vec![served.whole.clone(), next]))?;
        extract_http_response(&answer).map_err(|why| error("R004", why))
    }

    /// The interceptor of data at this place in its list, and behind the last one the handler.
    fn data(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        served: &Arc<Served>,
        route: &CompiledRoute,
        args: &Arc<Vec<Value>>,
        at: usize,
    ) -> Result<Value, Fault> {
        if let Some(hook) = served.data.get(at) {
            let next = Link::Data { served: served.clone(), args: args.clone(), at: at + 1 };
            return self.linked(next, Nexts::Nothing, |vm, next| vm.hook(stack, base, served, hook, vec![served.whole.clone(), next]));
        }
        let mut value = self.invoke_func(stack, base, route.func, args)?;
        match (&value, &route.fails) {
            (_, RouteFails::Never) => {}
            (Value::Ok(inner), _) => value = (**inner).clone(),
            (Value::Err(inner), fails) => {
                let inner = (**inner).clone();
                let text = format!("the handler gave Err({})", tanda_std::text(&inner));
                let wrong = match fails {
                    RouteFails::Response => Wrong::Answer(inner),
                    RouteFails::Error => http_error(&inner)?,
                    _ => Wrong::Typed(inner),
                };
                return Err(self.raise(wrong, text));
            }
            _ => return Err(fault("a Result")),
        }
        if route.gives == RouteGives::Data {
            if matches!(value, Value::None) {
                return Err(self.refused(404, "not found"));
            }
            if !served.data.is_empty() {
                return Ok(tanda_std::to_data(value)?);
            }
        }
        Ok(value)
    }

    // What goes wrong

    fn raise(&mut self, wrong: Wrong, text: impl Into<String>) -> Fault {
        self.way.wrong = Some(wrong);
        error(RAISED, text)
    }

    fn refused(&mut self, status: i64, message: impl Into<String>) -> Fault {
        let message = message.into();
        self.raise(Wrong::Http { status, code: String::new(), message: message.clone() }, message)
    }

    /// Runs a part of the way, and makes an answer of what goes wrong in it. An error only when the whole program has to end.
    fn guarded(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        served: &Served,
        run: impl FnOnce(&mut Self, &mut Vec<Value>) -> Result<Response, Fault>,
    ) -> Result<Response, Fault> {
        let save = clock::paused(|| self.host.savepoint());
        let before = (self.depth, self.maps, self.inside);
        let fault = match run(self, stack) {
            Ok(answer) => return Ok(answer),
            Err(fault) => fault,
        };
        (self.depth, self.maps, self.inside) = before;
        clear(stack, base);
        let over = fault.code == "R009" && clock::THERE && self.until.is_some_and(|until| Instant::now() >= until);
        let wrong = match fault.code {
            RAISED => self.way.wrong.take(),
            // An interceptor asked for this with next(), inside of the time of the request.
            _ if over => Some(Wrong::Time(served.time)),
            _ => None,
        };
        let wrong = match wrong {
            // These are values of the program, so what it did before stays.
            Some(wrong @ (Wrong::Answer(_) | Wrong::Typed(_) | Wrong::Rules(_) | Wrong::Http { .. })) => wrong,
            other => {
                clock::paused(|| self.host.rollback(save))?;
                if self.ends() {
                    return Err(fault);
                }
                other.unwrap_or_else(|| Wrong::Program(*fault))
            }
        };
        self.answer_to(stack, base, served, wrong)
    }

    /// Whether nothing of the program can go on
    pub(crate) fn ends(&self) -> bool {
        self.is_spent()
            || clock::paused(|| self.host.going()).is_err()
            || (clock::THERE && self.way.end.is_some_and(|end| Instant::now() >= end))
    }

    fn answer_to(&mut self, stack: &mut Vec<Value>, base: usize, served: &Served, wrong: Wrong) -> Result<Response, Fault> {
        let (status, code, message, usual) = match wrong {
            Wrong::Answer(answer) => match extract_http_response(&answer) {
                Ok(answer) => return Ok(answer),
                Err(why) => (500, "R004".to_string(), why, None),
            },
            Wrong::Typed(value) => {
                let of = match served.goes {
                    Goes::Route(i) => self.code.routes[i].error.clone(),
                    Goes::Nowhere(_) => None,
                };
                return match self.filter(served, of.as_ref()) {
                    Some(hook) => self.filtered(stack, base, served, &hook, value),
                    None => Ok(self.internal(served, "no filter takes this Err")),
                };
            }
            Wrong::Rules(form) => {
                if let Some(hook) = self.filter(served, tanda_core::types::record("Form").as_ref()) {
                    return self.filtered(stack, base, served, &hook, form);
                }
                let (message, usual) = bind::invalid(&form);
                (422, "invalid".into(), message, Some(usual))
            }
            Wrong::Http { status, code, message } => {
                let usual = bind::refusal(status as u16, &message, &code);
                (status, code, message, Some(usual))
            }
            Wrong::Time(limit) => {
                let message = format!("it took more than {} s", limit.as_secs_f64());
                (503, "R009".into(), message, Some(bind::refusal(503, "it took too long", "")))
            }
            Wrong::Program(error) => (500, error.code.to_string(), error.msg, None),
        };
        if status >= 500 {
            self.log(served, status, &code, &message);
        }
        match self.filter(served, None) {
            Some(hook) => self.filtered(stack, base, served, &hook, http_error_value(status, &code, &message)),
            None => Ok(usual.unwrap_or_else(|| self.internal(served, &message))),
        }
    }

    /// The answer when no route takes the request.
    fn nowhere(&mut self, stack: &mut Vec<Value>, base: usize, served: &Served, answer: &Response) -> Result<Response, Fault> {
        let message = match answer.status {
            404 => "not found",
            405 => "method not allowed",
            _ => return Ok(answer.clone()),
        };
        let Some(hook) = self.filter(served, None) else { return Ok(answer.clone()) };
        let mut made = self.filtered(stack, base, served, &hook, http_error_value(answer.status.into(), "", message))?;
        // RFC 9110, 15.5.6: a 405 says which methods there are.
        if let (405, Some(allow), None) = (made.status, answer.header("Allow"), made.header("Allow")) {
            let _ = made.set("Allow", allow);
        }
        Ok(made)
    }

    /// The nearest filter for this type, or for `HttpError`.
    fn filter(&self, served: &Served, takes: Option<&Type>) -> Option<Hook> {
        let code = self.code;
        let own = match served.goes {
            Goes::Route(i) => Some(&code.routes[i].around),
            Goes::Nowhere(_) => None,
        };
        let places = served.places.iter().rev().map(|i| &code.places[*i].around);
        let fits = |f: &&tanda_core::hir::Filter| match (&f.takes, takes) {
            (Some(a), Some(b)) => alike(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        own.into_iter().chain(places).flat_map(|around| &around.filters).find(fits).map(|f| f.hook.clone())
    }

    /// Asks a filter. When it fails itself, there is only the answer that says nothing.
    fn filtered(&mut self, stack: &mut Vec<Value>, base: usize, served: &Served, hook: &Hook, value: Value) -> Result<Response, Fault> {
        let save = clock::paused(|| self.host.savepoint());
        let before = (self.depth, self.maps, self.inside);
        let answer = self.timed(served.time, |vm| {
            let answer = vm.hook(stack, base, served, hook, vec![value, served.whole.clone()])?;
            extract_http_response(&answer).map_err(|why| error("R004", why))
        });
        answer.or_else(|fault| {
            (self.depth, self.maps, self.inside) = before;
            clear(stack, base);
            self.way.wrong = None;
            clock::paused(|| self.host.rollback(save))?;
            if self.ends() {
                return Err(fault);
            }
            self.log(served, 500, if fault.code == RAISED { "R009" } else { fault.code }, &format!("in a filter: {}", fault.msg));
            Ok(self.internal(served, &fault.msg))
        })
    }

    /// A visitor only learns that something went wrong. With `--watch` the visitor is who writes the program.
    fn internal(&self, served: &Served, message: &str) -> Response {
        match self.host.watched() {
            Some(_) => watch::mistake(message, &served.request),
            None => bind::refusal(500, "internal error", ""),
        }
    }

    /// One line for whoever runs the server. What a visitor sent cannot begin another one.
    fn log(&self, served: &Served, status: i64, code: &str, message: &str) {
        let (method, path) = (served.request.method.as_str(), plain(&served.request.path, 200));
        let code = if code.is_empty() { String::new() } else { format!(" {}", plain(code, 60)) };
        clock::paused(|| self.host.print(&format!("{status} {method} {path}{code} {}", plain(message, 1000))));
    }

    /// Runs something that may take so long, and gives the time to whoever is around it back.
    pub(crate) fn timed<T>(&mut self, limit: Duration, run: impl FnOnce(&mut Self) -> Result<T, Fault>) -> Result<T, Fault> {
        // Who looks at a program in the debugger takes as long as it takes.
        if !clock::THERE || self.watch.is_some() {
            return run(self);
        }
        let earlier = |a: Option<Instant>, b: Option<Instant>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let (outer, began) = (self.until, Instant::now());
        if self.way.timed == 0 {
            self.way.end = outer;
        }
        self.way.timed += 1;
        let mine = began.checked_add(limit);
        self.until = earlier(mine, self.way.end);
        // What waits in the host has no other way to learn of it. Threads of a `par_map` share the one of their request.
        if !self.inside {
            self.host.request_until(self.until);
        }
        let before = (self.depth, self.maps, self.inside);
        let result = clock::within(self.until, || run(self)).unwrap_or_else(|clock::Over| {
            // Unwinding left without putting these back, as in a `par_map` on this thread. Who stays `inside` sets no time for the host.
            (self.depth, self.maps, self.inside) = before;
            Err(error("R009", "the time is over"))
        });
        self.way.timed -= 1;
        let over = matches!(&result, Err(fault) if fault.code == "R009") && mine.is_some_and(|end| Instant::now() >= end);
        self.until = match self.way.timed {
            0 => outer,
            _ => earlier(outer.and_then(|outer| outer.checked_add(began.elapsed())), self.way.end),
        };
        clock::move_to(self.until);
        if !self.inside {
            self.host.request_until(self.until.filter(|_| self.way.timed > 0));
        }
        if over && !self.ends() {
            return Err(self.raise(Wrong::Time(limit), format!("it took more than {} s", limit.as_secs_f64())));
        }
        result
    }

    // next

    fn linked(&mut self, link: Link, kind: Nexts, run: impl FnOnce(&mut Self, Value) -> Result<Value, Fault>) -> Result<Value, Fault> {
        self.way.last += 1;
        let id = self.way.last;
        self.way.links.insert(id, (link, self.inside));
        let func = match kind {
            Nexts::Request => self.code.nexts.0,
            Nexts::Nothing => self.code.nexts.1,
        };
        let result = run(self, Value::Func(Arc::new(Closure { func, captures: vec![Value::Int(id as i64)] })));
        self.way.links.remove(&id);
        result
    }

    fn link(&self, id: &Value) -> Result<Link, Fault> {
        let link = if let Value::Int(id) = id { self.way.links.get(&(*id as u64)) } else { None };
        // Whether a `par_map` has other threads depends on the computer, so it is refused there also when it has none.
        let here = link.filter(|(_, inside)| *inside == self.inside).map(|(link, _)| link.clone());
        here.ok_or_else(|| error("R010", "next() only works while the function that got it runs, and not in a par_map"))
    }

    pub(crate) fn web_next(&mut self, stack: &mut Vec<Value>, base: usize, req: Value, id: Value) -> Result<Value, Fault> {
        let Link::Middleware { served, at } = self.link(&id)? else { return Err(fault("a middleware")) };
        let served = served.with(req)?;
        self.through(stack, base, &served, at).map(|answer| response_value(answer, false))
    }

    pub(crate) fn web_inner(&mut self, stack: &mut Vec<Value>, base: usize, id: Value) -> Result<Value, Fault> {
        let code = self.code;
        let route = |served: &Served| match served.goes {
            Goes::Route(i) => Ok(&code.routes[i]),
            Goes::Nowhere(_) => Err(fault("a route")),
        };
        match self.link(&id)? {
            Link::Answers { served, args, at } => {
                let route = route(&served)?;
                // Here too, what went wrong is an answer for whoever asked with next().
                let answer = self.guarded(stack, base, &served, |vm, stack| vm.answers(stack, base, &served, route, &args, at))?;
                Ok(response_value(answer, false))
            }
            Link::Data { served, args, at } => self.data(stack, base, &served, route(&served)?, &args, at),
            Link::Middleware { .. } => Err(fault("an interceptor")),
        }
    }

    // web_ask

    /// A request from the program to its own routes. It is written and read as HTTP, so it meets the same rules as one from outside.
    pub(crate) fn web_ask(&mut self, stack: &mut Vec<Value>, base: usize, args: [Value; 4]) -> Result<Value, Fault> {
        let [Value::Str(method), Value::Str(address), sent, headers @ Value::Map(_)] = &args else {
            return Err(fault("the arguments of web_ask"));
        };
        let body: &[u8] = match sent {
            Value::Str(text) => text.as_bytes(),
            Value::Bytes(bytes) => bytes,
            _ => return Err(fault("the body of web_ask")),
        };
        if Method::from_name(method).is_none() {
            let all = Method::ALL.map(Method::as_str).join(", ");
            return Err(error("R004", format!("web_ask: {method:?} is no method: there are {all}")));
        }
        if !address.starts_with('/') || !address.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(error(
                "R004",
                format!("web_ask: {address:?} is no address: it begins with /, and what is not plain ASCII is written with %"),
            ));
        }
        let headers = pairs(headers);
        let mut text = format!("{method} {address} HTTP/1.1\r\n");
        let mut host = "Host: localhost\r\n";
        for (name, value) in &headers {
            // The same check as for the headers of an answer: no line end, and none that says how long the body is.
            Response::new(200).with(name, value).map_err(|e| error("R004", format!("web_ask: {e}")))?;
            if name.eq_ignore_ascii_case("host") {
                host = "";
            }
            text.push_str(&format!("{name}: {value}\r\n"));
        }
        text.push_str(host);
        if !body.is_empty() {
            text.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        text.push_str("\r\n");
        let mut text = text.into_bytes();
        text.extend_from_slice(body);
        if self.way.asks >= ASKS {
            return Err(error("R009", format!("more than {ASKS} web_ask inside of each other")));
        }
        let table = self.table()?;
        let path = address.split('?').next().unwrap_or("");
        let head = &**method == "HEAD";
        // The path is only read by the parser, so the limit for the body is looked up with what stands there. It is the same for all but
        // odd ways to write a path, and nobody sends those here.
        let limits = Limits { body: table.body(Method::from_name(method).unwrap_or(Method::Get), path), ..Limits::default() };
        let request = match Parser::new(limits).feed(&text) {
            Ok(Step::Done { request, .. }) => request,
            Ok(_) => return Err(fault("a whole request")),
            Err(refusal) => return Ok(response_value(refusal.response(), true)),
        };
        self.way.asks += 1;
        let answer = self.serve(stack, base, &table, request.clone());
        self.way.asks -= 1;
        let mut answer = shield::finish(answer?, &request, &self.origins);
        if head {
            answer.body.clear();
        }
        Ok(response_value(answer, true))
    }
}

enum Nexts {
    /// `next(req)`
    Request,
    /// `next()`
    Nothing,
}

fn http_error(value: &Value) -> Result<Wrong, Fault> {
    let Value::Record(rec) = value else { return Err(fault("HttpError")) };
    let [Value::Int(status), Value::Str(code), Value::Str(message)] = &rec.fields[..] else { return Err(fault("HttpError")) };
    if !(400..=599).contains(status) {
        return Err(error("R004", format!("the status {status} of an HttpError is not from 400 to 599")));
    }
    Ok(Wrong::Http { status: *status, code: code.to_string(), message: message.to_string() })
}

/// The text on one line, at most so long
pub(crate) fn plain(text: &str, most: usize) -> String {
    let safe = |c: char| match c.is_control() || shield::turns(c) || matches!(c, '\u{2028}' | '\u{2029}') {
        true => c.escape_default().to_string(),
        false => c.to_string(),
    };
    let mut out: String = text.chars().take(most).map(safe).collect();
    if text.chars().nth(most).is_some() {
        out.push_str("...");
    }
    out
}

/// A record of the builtins with these fields
pub(crate) fn record(name: &str, fields: Vec<Value>) -> Value {
    let names = match tanda_core::types::record(name) {
        Some(Type::Record(shape)) => shape.fields.iter().map(|(n, _)| n.clone()).collect(),
        _ => Arc::from([]),
    };
    Value::Record(Arc::new(Record { name: Some(Arc::from(name)), names, fields }))
}

fn http_error_value(status: i64, code: &str, message: &str) -> Value {
    record("HttpError", vec![Value::Int(status), Value::str(code), Value::str(message)])
}

/// An answer as the program sees it. Whoever asks from outside gets the names of headers in small letters.
fn response_value(answer: Response, small: bool) -> Value {
    let mut headers: Vec<(String, String)> = vec![];
    for (name, value) in answer.headers() {
        // Each cookie has a name of its own, as `http_set_cookie` gives it. Of two for the same cookie a browser keeps the last one.
        let cookie = name.eq_ignore_ascii_case("set-cookie");
        let mut shown = if small { name.to_ascii_lowercase() } else { name.clone() };
        if cookie {
            shown = format!("{}#{}", if small { "set-cookie" } else { "Set-Cookie" }, value.split('=').next().unwrap_or(""));
        }
        match headers.iter_mut().find(|(n, _)| if cookie { *n == shown } else { n.eq_ignore_ascii_case(&shown) }) {
            Some((_, last)) if cookie => *last = value.clone(),
            Some((_, all)) => all.push_str(&format!(", {value}")),
            None => headers.push((shown, value.clone())),
        }
    }
    let body = match String::from_utf8(answer.body) {
        Ok(text) => Value::str(text),
        Err(e) => Value::str(String::from_utf8_lossy(e.as_bytes())),
    };
    let headers = headers.into_iter().map(|(name, value)| (tanda_core::value::Key(Value::str(name)), Value::str(value))).collect();
    record("HttpResponse", vec![Value::Int(answer.status.into()), body, Value::Map(Arc::new(headers))])
}

fn clear(stack: &mut [Value], base: usize) {
    for reg in stack.get_mut(base..).unwrap_or_default() {
        if owns(reg) {
            *reg = Value::Unit;
        }
    }
}
