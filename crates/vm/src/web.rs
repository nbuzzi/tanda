//! Builtin REST HTTP/1.1 + WebSocket server (`web_serve`), WebSocket methods (`ws.recv`, `ws.send`, `ws.close`), and service loop (`service_run`).
//!
//! `web_serve` uses `tanda-web` for strict HTTP/1.1 and RFC 6455 WebSocket parsing, routing, and serialization and goes through the
//! `Host` socket builtins (`listen`, `listener.port`, `listener.wait`, `listener.accept`, `tcp.wait`, `tcp.read`,
//! `tcp.write`, `open.close`) so every grant, `--plan` refusal, timeout, and shutdown signal works identically.
use crate::code::{Closure, CompiledRoute};
use crate::exec::{too_deep, Vm};
use crate::values::{error, fault, owns, Fault};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tanda_core::open::Kind;
use tanda_core::value::{Key, Map, Record};
use tanda_core::{clock, Value};
use tanda_web::conn::{Connection, Event, Out, NO_KEY};
use tanda_web::frame::{Role, MAX_MESSAGE};
use tanda_web::handshake;
use tanda_web::request::{Limits as HttpLimits, Method, Parser, Request, Step};
use tanda_web::response::{Context, Response, CONTINUE};
use tanda_web::route::{Found, Routes};

const READ_CHUNK: i64 = 64 * 1024;
const WAIT_SLICE: f64 = 0.05;
const REQ_WAIT: f64 = 5.0;

pub(crate) struct WsState {
    tcp: Value,
    conn: Connection,
    pending: Vec<u8>,
    closed: bool,
}

impl Vm<'_> {
    /// Invokes a compiled function directly on `stack` starting at `base`.
    fn invoke_func(&mut self, stack: &mut Vec<Value>, base: usize, func: u32, args: &[Value]) -> Result<Value, Fault> {
        self.step()?;
        if self.depth > self.limits.depth {
            return Err(too_deep(self.limits.depth));
        }
        let regs = self.code.protos[func as usize].regs;
        if stack.len() < base + regs.max(args.len()) {
            stack.resize(base + regs.max(args.len()), Value::Unit);
        }
        for (i, arg) in args.iter().enumerate() {
            stack[base + i] = arg.clone();
        }
        let result = self.run(stack, func, base);
        if result.is_err() {
            clear_slice(&mut stack[base..]);
        }
        result
    }

    pub(crate) fn web_serve(&mut self, stack: &mut Vec<Value>, base: usize, addr: Value) -> Result<Value, Fault> {
        let Value::Str(addr_text) = addr else { return Err(fault("Str")) };
        let http_patterns: Vec<(String, usize)> =
            self.code.routes.iter().enumerate().filter(|(_, r)| r.method != "WS").map(|(i, r)| (route_pattern(r), i)).collect();
        let ws_patterns: Vec<(String, usize)> =
            self.code.routes.iter().enumerate().filter(|(_, r)| r.method == "WS").map(|(i, r)| (ws_route_pattern(r), i)).collect();
        let http_entries: Vec<(&str, usize)> = http_patterns.iter().map(|(p, i)| (p.as_str(), *i)).collect();
        let ws_entries: Vec<(&str, usize)> = ws_patterns.iter().map(|(p, i)| (p.as_str(), *i)).collect();
        let http_routes = Routes::build(http_entries).map_err(|e| error("R004", format!("invalid HTTP route table: {e}")))?;
        let ws_routes = Routes::build(ws_entries).map_err(|e| error("R004", format!("invalid WebSocket route table: {e}")))?;

        let listener = clock::paused(|| self.host.call("listen", &[Value::Str(addr_text.clone())], &[]))?;
        let port = match clock::paused(|| self.host.call("listener.port", std::slice::from_ref(&listener), &[])) {
            Ok(Value::Int(port)) => port,
            Ok(_) => 0,
            Err(e) => {
                let _ = self.host.call("open.close", &[listener], &[]);
                return Err(e.into());
            }
        };
        let display_host = display_host(&addr_text);
        clock::paused(|| self.host.print(&format!("listening http://{display_host}:{port}")));

        let result = self.serve_loop(stack, base, &listener, &http_routes, &ws_routes);
        let _ = clock::paused(|| self.host.call("open.close", &[listener], &[]));
        result
    }

    fn serve_loop(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        listener: &Value,
        http_routes: &Routes<usize>,
        ws_routes: &Routes<usize>,
    ) -> Result<Value, Fault> {
        loop {
            if self.host.going().is_err() {
                return Ok(Value::Unit);
            }
            let ready = match clock::paused(|| self.host.call("listener.wait", &[listener.clone(), Value::Float(WAIT_SLICE)], &[])) {
                Ok(Value::Bool(ready)) => ready,
                Ok(_) => false,
                Err(_) if self.host.going().is_err() => return Ok(Value::Unit),
                Err(e) => return Err(e.into()),
            };
            if !ready {
                continue;
            }
            let tcp = match clock::paused(|| self.host.call("listener.accept", std::slice::from_ref(listener), &[])) {
                Ok(tcp) => tcp,
                Err(_) if self.host.going().is_err() => return Ok(Value::Unit),
                Err(e) => {
                    clock::paused(|| self.host.print(&format!("accept error: {}", e.msg)));
                    continue;
                }
            };
            let stop = self.handle_connection(stack, base, &tcp, http_routes, ws_routes);
            let _ = clock::paused(|| self.host.call("open.close", &[tcp], &[]));
            if stop {
                return Ok(Value::Unit);
            }
        }
    }

    /// Serves one TCP connection (HTTP/1.1 keep-alive or WebSocket upgrade). Returns true when the server should shut down.
    fn handle_connection(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        tcp: &Value,
        http_routes: &Routes<usize>,
        ws_routes: &Routes<usize>,
    ) -> bool {
        let mut parser = Parser::new(HttpLimits::default());
        let mut pending: Vec<u8> = Vec::new();
        let mut open = true;
        while open {
            if self.host.going().is_err() {
                return true;
            }
            if pending.is_empty() {
                let ready = match clock::paused(|| self.host.call("tcp.wait", &[tcp.clone(), Value::Float(REQ_WAIT)], &[])) {
                    Ok(Value::Bool(true)) => true,
                    _ => {
                        return self.host.going().is_err();
                    }
                };
                if !ready {
                    break;
                }
                let chunk = match clock::paused(|| self.host.call("tcp.read", &[tcp.clone(), Value::Int(READ_CHUNK)], &[])) {
                    Ok(Value::Bytes(bytes)) if !bytes.is_empty() => bytes,
                    _ => return self.host.going().is_err(),
                };
                pending.extend_from_slice(&chunk);
            }
            let mut offset = 0usize;
            while open && offset < pending.len() {
                match parser.feed(&pending[offset..]) {
                    Ok(Step::More) => {
                        offset = pending.len();
                    }
                    Ok(Step::Expects) => {
                        offset = pending.len();
                        if !self.send_bytes(tcp, CONTINUE) {
                            return self.host.going().is_err();
                        }
                    }
                    Ok(Step::Done { request, used }) => {
                        offset += used;
                        if handshake::is_upgrade(&request) {
                            if let Found::Match { value: &ws_idx, .. } = ws_routes.find(request.method, &request.path) {
                                let remaining = pending[offset..].to_vec();
                                return self.handle_websocket(stack, base, tcp, ws_idx, &request, remaining);
                            }
                        }
                        let (response, stop) = self.dispatch_request(stack, base, &request, http_routes, ws_routes);
                        if stop {
                            return true;
                        }
                        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                        let ctx = Context::of(&request).at(now);
                        match response.to_bytes(&ctx) {
                            Ok(written) => {
                                if !self.send_bytes(tcp, &written.bytes) {
                                    return self.host.going().is_err();
                                }
                                open = written.keep_alive;
                            }
                            Err(err) => {
                                let fallback = Response::text(500, &format!("Internal Server Error: {err}\n"));
                                if let Ok(written) = fallback.to_bytes(&Context::closing().at(now)) {
                                    let _ = self.send_bytes(tcp, &written.bytes);
                                }
                                open = false;
                            }
                        }
                    }
                    Err(refusal) => {
                        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                        if let Ok(written) = refusal.response().to_bytes(&Context::closing().at(now)) {
                            let _ = self.send_bytes(tcp, &written.bytes);
                        }
                        return self.host.going().is_err();
                    }
                }
            }
            if offset > 0 {
                pending.drain(..offset);
            }
        }
        false
    }

    fn handle_websocket(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        tcp: &Value,
        ws_idx: usize,
        request: &Request,
        remaining: Vec<u8>,
    ) -> bool {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let answer = match handshake::accept(request, None) {
            Ok(resp) => resp,
            Err(refusal) => {
                if let Ok(written) = refusal.response().to_bytes(&Context::closing().at(now)) {
                    let _ = self.send_bytes(tcp, &written.bytes);
                }
                return self.host.going().is_err();
            }
        };
        let written = match answer.to_bytes(&Context::of(request).at(now)) {
            Ok(written) => written,
            Err(err) => {
                let fallback = Response::text(500, &format!("Internal Server Error: {err}\n"));
                if let Ok(written) = fallback.to_bytes(&Context::closing().at(now)) {
                    let _ = self.send_bytes(tcp, &written.bytes);
                }
                return self.host.going().is_err();
            }
        };
        if !self.send_bytes(tcp, &written.bytes) {
            return self.host.going().is_err();
        }

        let ws_id = self.next_ws;
        self.next_ws += 1;
        let ws_kind = Kind::of("WebSocket").expect("WebSocket kind");
        self.websockets.insert(
            ws_id,
            WsState { tcp: tcp.clone(), conn: Connection::new(Role::Server, MAX_MESSAGE), pending: remaining, closed: false },
        );
        let func = self.code.routes[ws_idx].func;
        let save = clock::paused(|| self.host.savepoint());
        let res = self.invoke_func(stack, base, func, &[Value::Open(ws_kind, ws_id)]);
        let close_code = match res {
            Ok(_) => 1000,
            Err(fault) => {
                let _ = clock::paused(|| self.host.rollback(save));
                if self.host.going().is_err() {
                    self.websockets.remove(&ws_id);
                    return true;
                }
                clock::paused(|| self.host.print(&format!("ws 500 {}", fault.msg)));
                1011
            }
        };
        if let Some(mut state) = self.websockets.remove(&ws_id) {
            if !state.closed && !state.conn.is_closed() {
                if let Ok(frame) = state.conn.send(Out::Close(Some(close_code), ""), NO_KEY) {
                    let _ = self.send_bytes(&state.tcp, &frame);
                }
            }
        }
        self.host.going().is_err()
    }

    pub(crate) fn ws_recv(&mut self, ws: Value) -> Result<Value, Fault> {
        let id = ws_id(&ws)?;
        self.step()?;
        let mut state = match self.websockets.remove(&id) {
            Some(state) => state,
            None => return Err(ws_closed().into()),
        };
        let result = (|| -> Result<Value, Fault> {
            loop {
                while !state.closed && !state.pending.is_empty() {
                    let outcome = state.conn.read(&state.pending, NO_KEY);
                    if outcome.used > 0 {
                        state.pending.drain(..outcome.used);
                    }
                    if !outcome.send.is_empty() && !self.send_bytes(&state.tcp, &outcome.send) {
                        state.closed = true;
                        return match self.host.going() {
                            Err(e) => Err(e.into()),
                            Ok(()) => Ok(Value::None),
                        };
                    }
                    if outcome.close {
                        state.closed = true;
                    }
                    match outcome.event {
                        Some(Event::Text(text)) => {
                            self.step()?;
                            return Ok(Value::some(Value::str(text)));
                        }
                        Some(Event::Close { .. }) => {
                            state.closed = true;
                            return Ok(Value::None);
                        }
                        Some(Event::Fault(fault)) => {
                            state.closed = true;
                            return Err(error("R013", format!("WebSocket error: {fault}")));
                        }
                        Some(Event::Binary(_)) => {
                            return Err(error("R004", "received binary WebSocket frame, expected text"));
                        }
                        Some(Event::Ping(_)) | Some(Event::Pong(_)) => continue,
                        None => {
                            if outcome.close {
                                return Ok(Value::None);
                            }
                            if outcome.used == 0 {
                                break;
                            }
                        }
                    }
                }
                if state.closed || state.conn.is_closed() {
                    return Ok(Value::None);
                }
                self.look()?;
                let ready = match clock::paused(|| self.host.call("tcp.wait", &[state.tcp.clone(), Value::Float(WAIT_SLICE)], &[])) {
                    Ok(Value::Bool(ready)) => ready,
                    Ok(_) => false,
                    Err(e) => {
                        state.closed = true;
                        return match self.host.going() {
                            Err(_) => Err(e.into()),
                            Ok(()) => Ok(Value::None),
                        };
                    }
                };
                if !ready {
                    continue;
                }
                match clock::paused(|| self.host.call("tcp.read", &[state.tcp.clone(), Value::Int(READ_CHUNK)], &[])) {
                    Ok(Value::Bytes(bytes)) if !bytes.is_empty() => state.pending.extend_from_slice(&bytes),
                    Ok(_) => {
                        state.closed = true;
                        return match self.host.going() {
                            Err(e) => Err(e.into()),
                            Ok(()) => Ok(Value::None),
                        };
                    }
                    Err(e) => {
                        state.closed = true;
                        return match self.host.going() {
                            Err(_) => Err(e.into()),
                            Ok(()) => Ok(Value::None),
                        };
                    }
                }
            }
        })();
        self.websockets.insert(id, state);
        result
    }

    pub(crate) fn ws_send(&mut self, ws: Value, msg: Value) -> Result<Value, Fault> {
        let id = ws_id(&ws)?;
        let Value::Str(text) = msg else { return Err(fault("Str")) };
        self.step()?;
        let Some(state) = self.websockets.get_mut(&id) else { return Err(ws_closed().into()) };
        if state.closed || state.conn.is_closed() {
            return Err(ws_closed().into());
        }
        let frame = state.conn.send(Out::Text(&text), NO_KEY).map_err(|e| error("R013", format!("WebSocket send failed: {e}")))?;
        let tcp = state.tcp.clone();
        if !self.send_bytes(&tcp, &frame) {
            if let Some(state) = self.websockets.get_mut(&id) {
                state.closed = true;
            }
            return match self.host.going() {
                Err(e) => Err(e.into()),
                Ok(()) => Err(error("R013", "WebSocket connection closed while sending")),
            };
        }
        Ok(Value::Unit)
    }

    pub(crate) fn ws_close(&mut self, ws: Value) -> Result<Value, Fault> {
        let id = ws_id(&ws)?;
        let Some(mut state) = self.websockets.remove(&id) else { return Ok(Value::Unit) };
        if !state.closed {
            if !state.conn.is_closed() {
                if let Ok(frame) = state.conn.send(Out::Close(Some(1000), ""), NO_KEY) {
                    let _ = self.send_bytes(&state.tcp, &frame);
                }
            }
            state.closed = true;
            let _ = clock::paused(|| self.host.call("open.close", &[state.tcp.clone()], &[]));
        }
        self.websockets.insert(id, state);
        Ok(Value::Unit)
    }

    fn dispatch_request(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        request: &Request,
        http_routes: &Routes<usize>,
        ws_routes: &Routes<usize>,
    ) -> (Response, bool) {
        match http_routes.find(request.method, &request.path) {
            Found::Match { value: &idx, params } => {
                let route = &self.code.routes[idx];
                let (func, takes_request, wrap, path) = (route.func, route.takes_request, route.wrap, route.path.clone());
                let args = if takes_request { vec![build_http_request(request, &params)] } else { vec![] };
                let save = clock::paused(|| self.host.savepoint());
                match self.invoke_func(stack, base, func, &args) {
                    Ok(value) => match extract_route_response(&value, wrap, &path) {
                        Ok(resp) => (resp, false),
                        Err(msg) => {
                            let _ = clock::paused(|| self.host.rollback(save));
                            (error_500(&msg), false)
                        }
                    },
                    Err(fault) => {
                        let _ = clock::paused(|| self.host.rollback(save));
                        if self.host.going().is_err() {
                            return (error_500("server stopping"), true);
                        }
                        clock::paused(|| self.host.print(&format!("500 {}", fault.msg)));
                        (error_500(&fault.msg), false)
                    }
                }
            }
            Found::WrongMethod { allow } if request.method == Method::Options => {
                let allow_methods = if allow.split(", ").any(|m| m == "OPTIONS") { allow } else { format!("{allow}, OPTIONS") };
                let req_headers = request.headers.get("access-control-request-headers").unwrap_or("Content-Type, Authorization");
                let mut resp = Response::new(204);
                resp = resp
                    .with("Allow", &allow_methods)
                    .and_then(|r| r.with("Access-Control-Allow-Origin", "*"))
                    .and_then(|r| r.with("Access-Control-Allow-Methods", &allow_methods))
                    .and_then(|r| r.with("Access-Control-Allow-Headers", req_headers))
                    .unwrap_or_else(|_| Response::new(204));
                (resp, false)
            }
            Found::NotFound if matches!(ws_routes.find(Method::Get, &request.path), Found::Match { .. }) => {
                let resp = Response::text(426, "Upgrade Required\n")
                    .with("Upgrade", "websocket")
                    .and_then(|r| r.with("Sec-WebSocket-Version", "13"))
                    .unwrap_or_else(|_| Response::text(426, "Upgrade Required\n"));
                (resp, false)
            }
            other => {
                let resp = other.response().unwrap_or_else(|| Response::text(404, "Not Found\n"));
                (resp, false)
            }
        }
    }

    fn send_bytes(&self, tcp: &Value, bytes: &[u8]) -> bool {
        clock::paused(|| self.host.call("tcp.write", &[tcp.clone(), Value::Bytes(Arc::new(bytes.to_vec()))], &[])).is_ok()
    }

    pub(crate) fn service_run(&mut self, stack: &mut Vec<Value>, base: usize, name: Value, tick: Value) -> Result<Value, Fault> {
        let Value::Str(service_name) = name else { return Err(fault("Str")) };
        let Value::Func(any) = tick else { return Err(fault("a function")) };
        let Some(closure) = any.downcast_ref::<Closure>() else { return Err(fault("a function")) };
        let (func, captures) = (closure.func, closure.captures.clone());

        let stop = Arc::new(AtomicBool::new(false));
        let _guard = clock::paused(|| self.host.service_begin(&service_name, stop.clone()))?;

        while !stop.load(Ordering::Relaxed) {
            if self.host.going().is_err() {
                break;
            }
            let save = clock::paused(|| self.host.savepoint());
            let regs = self.code.protos[func as usize].regs;
            if stack.len() < base + regs.max(captures.len()) {
                stack.resize(base + regs.max(captures.len()), Value::Unit);
            }
            for (i, cap) in captures.iter().enumerate() {
                stack[base + i] = cap.clone();
            }
            let res = self.step().and_then(|()| {
                if self.depth > self.limits.depth {
                    return Err(too_deep(self.limits.depth));
                }
                self.run(stack, func, base)
            });
            match res {
                Ok(Value::Bool(true)) => {}
                Ok(Value::Bool(false)) => break,
                Ok(_) => break,
                Err(fault) => {
                    clear_slice(&mut stack[base..]);
                    let _ = clock::paused(|| self.host.rollback(save));
                    return Err(fault);
                }
            }
        }
        Ok(Value::Unit)
    }
}

fn ws_id(value: &Value) -> Result<u64, Fault> {
    let ws_kind = Kind::of("WebSocket").expect("WebSocket kind");
    match value {
        Value::Open(kind, id) if *kind == ws_kind => Ok(*id),
        _ => Err(fault("WebSocket")),
    }
}

fn ws_closed() -> tanda_core::Error {
    Kind::of("WebSocket").expect("WebSocket kind").closed()
}

fn route_pattern(route: &CompiledRoute) -> String {
    let path: String = route
        .path
        .split('/')
        .map(|seg| if let Some(name) = seg.strip_prefix(':') { format!("{{{name}}}") } else { seg.to_string() })
        .collect::<Vec<_>>()
        .join("/");
    format!("{} {path}", route.method)
}

fn ws_route_pattern(route: &CompiledRoute) -> String {
    let path: String = route
        .path
        .split('/')
        .map(|seg| if let Some(name) = seg.strip_prefix(':') { format!("{{{name}}}") } else { seg.to_string() })
        .collect::<Vec<_>>()
        .join("/");
    format!("GET {path}")
}

fn display_host(addr: &str) -> &str {
    let trimmed = addr.trim();
    if let Some((host, _)) = trimmed.rsplit_once(':') {
        if host.is_empty() {
            "127.0.0.1"
        } else {
            host
        }
    } else {
        "127.0.0.1"
    }
}

fn build_http_request(request: &Request, params: &[(String, String)]) -> Value {
    type Shape = (Arc<str>, Arc<[Arc<str>]>);
    static NAMES: OnceLock<Shape> = OnceLock::new();
    let (label, names) = NAMES
        .get_or_init(|| {
            let names: Arc<[Arc<str>]> = match tanda_core::types::record("HttpRequest") {
                Some(tanda_core::Type::Record(shape)) => shape.fields.iter().map(|(n, _)| n.clone()).collect(),
                _ => Arc::from([]),
            };
            (Arc::from("HttpRequest"), names)
        })
        .clone();

    let to_map = |pairs: &[(String, String)]| {
        let mut map = Map::default();
        for (k, v) in pairs {
            map.insert(Key(Value::str(k)), Value::str(v));
        }
        Value::Map(Arc::new(map))
    };
    let mut headers = Map::default();
    for (k, v) in request.headers.iter() {
        headers.insert(Key(Value::str(k.to_ascii_lowercase())), Value::str(v));
    }
    let body = String::from_utf8_lossy(&request.body).into_owned();
    Value::Record(Arc::new(Record {
        name: Some(label),
        names,
        fields: vec![
            Value::str(request.method.as_str()),
            Value::str(&request.path),
            Value::str(body),
            to_map(&request.query),
            Value::Map(Arc::new(headers)),
            to_map(params),
        ],
    }))
}

fn extract_route_response(value: &Value, wrap: tanda_core::hir::RouteWrap, path: &str) -> Result<Response, String> {
    if wrap != tanda_core::hir::RouteWrap::None && tanda_std::ssr::is_html_node(value) {
        let html = match wrap {
            tanda_core::hir::RouteWrap::Page => {
                let title = if path == "/" { "Tanda App" } else { path.trim_start_matches('/') };
                tanda_std::ssr::render_page_html(title, value).map_err(|e| e.msg)?
            }
            tanda_core::hir::RouteWrap::Action => tanda_std::ssr::render_node(value).map_err(|e| e.msg)?,
            tanda_core::hir::RouteWrap::None => unreachable!(),
        };
        let mut resp = Response::new(200).with("Content-Type", "text/html; charset=utf-8").map_err(|e| e.to_string())?;
        resp.body = html.into_bytes();
        return Ok(resp);
    }
    extract_http_response(value)
}

fn extract_http_response(value: &Value) -> Result<Response, String> {
    let Value::Record(rec) = value else { return Err("handler must return HttpResponse".into()) };
    let (Some(Value::Int(status)), Some(Value::Str(body)), Some(Value::Map(headers))) =
        (rec.fields.first(), rec.fields.get(1), rec.fields.get(2))
    else {
        return Err("invalid HttpResponse record".into());
    };
    let status = u16::try_from(*status).ok().filter(|s| (100..=599).contains(s)).ok_or_else(|| format!("invalid HTTP status {status}"))?;
    let mut resp = Response::new(status);
    for (k, v) in headers.iter() {
        if let (Value::Str(name), Value::Str(val)) = (&k.0, v) {
            resp = resp.with(name, val).map_err(|e| e.to_string())?;
        }
    }
    resp.body = body.as_bytes().to_vec();
    Ok(resp)
}

fn clear_slice(regs: &mut [Value]) {
    for reg in regs {
        if owns(reg) {
            *reg = Value::Unit;
        }
    }
}

fn error_500(msg: &str) -> Response {
    let escaped = msg.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r");
    Response::json(500, format!("{{\"error\":\"{escaped}\"}}").into_bytes())
}
