//! Builtin REST HTTP/1.1 + WebSocket server (`web_serve`), WebSocket methods (`ws.recv`, `ws.send`, `ws.join`, `ws.leave`,
//! `ws.broadcast`, `ws.close`), and service loop (`service_run`).
//!
//! `web_serve` uses `tanda-web` for strict HTTP/1.1 and RFC 6455 WebSocket parsing, routing, and serialization and goes through the
//! `Host` socket builtins (`listen`, `listener.port`, `listener.wait`, `listener.accept`, `tcp.wait`, `tcp.read`,
//! `tcp.write`, `open.close`) so every grant, `--plan` refusal, timeout, and shutdown signal works identically.
//!
//! Incoming HTTP and WebSocket connections are multiplexed in a single non-blocking polling loop. Each upgraded `@ws` handler runs
//! as a cooperative fiber that yields on `ws.recv()` when no frame is ready, so multiple clients stay connected concurrently and
//! receive broadcasts only for rooms they have joined.
use crate::bind;
use crate::code::{Closure, CompiledRoute};
use crate::exec::{too_deep, RunOutcome, Suspended, Vm};
use crate::parts::{self, Waiting};
use crate::shield;
use crate::values::{error, fault, owns, Fault};
use crate::watch;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tanda_core::hir::RouteFrom;
use tanda_core::net::FILE_HEADER;
use tanda_core::open::Kind;
use tanda_core::value::{Key, Map, Record};
use tanda_core::{clock, Value};
use tanda_web::conn::{Connection, Event, Out, NO_KEY};
use tanda_web::cookie::SET_COOKIE;
use tanda_web::frame::{Role, MAX_MESSAGE};
use tanda_web::handshake;
use tanda_web::request::{Limits as HttpLimits, Method, Parser, Request, Step};
use tanda_web::response::{Context, Response, Stream, CONTINUE};
use tanda_web::route::{Found, Routes};

const READ_CHUNK: i64 = 64 * 1024;
const WAIT_SLICE: f64 = 0.05;
const REQ_WAIT: Duration = Duration::from_secs(5);
/// So long nobody looks whether the program has to stop, or whether a connection was silent for too long.
const IDLE: Duration = Duration::from_millis(50);

pub(crate) struct WsState {
    tcp: Value,
    conn: Connection,
    pending: Vec<u8>,
    inbox: VecDeque<String>,
    pending_error: Option<Fault>,
    rooms: HashSet<Arc<str>>,
    closed: bool,
}

pub(crate) enum WsRecvOutcome {
    Ready(Value),
    Yield,
}

struct PendingHttp {
    tcp: Value,
    parser: Parser,
    pending: Vec<u8>,
    deadline: Instant,
    closed: bool,
    /// The rest of a page whose parts come later. Until it is sent, no other request of this connection is answered.
    rest: Option<Rest>,
}

struct Rest {
    waiting: VecDeque<Waiting>,
    stream: Stream,
    /// From `</body>` on
    end: Vec<u8>,
    keep_alive: bool,
}

enum FiberState {
    Starting { func: u32 },
    WaitingRecv { saved: Suspended },
    Finished,
}

struct WsFiber {
    id: u64,
    stack: Vec<Value>,
    state: FiberState,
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
        let mut pending_http: Vec<PendingHttp> = Vec::new();
        let mut fibers: Vec<WsFiber> = Vec::new();

        let result = (|| -> Result<Value, Fault> {
            loop {
                if self.host.going().is_err() {
                    return Ok(Value::Unit);
                }
                let mut progressed = false;

                // 1. Accept any waiting TCP connections (block briefly only when completely idle).
                let wait_slice = if pending_http.is_empty() && fibers.is_empty() { WAIT_SLICE } else { 0.0 };
                loop {
                    let ready = match clock::paused(|| self.host.call("listener.wait", &[listener.clone(), Value::Float(wait_slice)], &[]))
                    {
                        Ok(Value::Bool(ready)) => ready,
                        Ok(_) => false,
                        Err(_) if self.host.going().is_err() => return Ok(Value::Unit),
                        Err(e) => return Err(e.into()),
                    };
                    if !ready {
                        break;
                    }
                    progressed = true;
                    match clock::paused(|| self.host.call("listener.accept", std::slice::from_ref(listener), &[])) {
                        Ok(tcp) => {
                            pending_http.push(PendingHttp {
                                tcp,
                                parser: Parser::new(HttpLimits::default()),
                                pending: Vec::new(),
                                deadline: Instant::now() + REQ_WAIT,
                                closed: false,
                                rest: None,
                            });
                        }
                        Err(_) if self.host.going().is_err() => return Ok(Value::Unit),
                        Err(e) => {
                            clock::paused(|| self.host.print(&format!("accept error: {}", e.msg)));
                            break;
                        }
                    }
                    // After the first accept, drain any additional queued connections non-blockingly.
                    if wait_slice > 0.0 {
                        break;
                    }
                }

                // 2. Poll pending HTTP / upgrade connections non-blockingly.
                let mut i = 0;
                while i < pending_http.len() {
                    if self.host.going().is_err() {
                        return Ok(Value::Unit);
                    }
                    let mut conn = pending_http.swap_remove(i);
                    let (did_work, upgraded, stop) = self.poll_http(stack, base, &mut conn, http_routes, ws_routes, &mut fibers);
                    if stop {
                        let _ = clock::paused(|| self.host.call("open.close", &[conn.tcp], &[]));
                        return Ok(Value::Unit);
                    }
                    if did_work {
                        progressed = true;
                    }
                    if upgraded {
                        // TCP handle ownership moved into `self.websockets` / `WsFiber`.
                        continue;
                    }
                    if conn.closed {
                        let _ = clock::paused(|| self.host.call("open.close", &[conn.tcp], &[]));
                        continue;
                    }
                    pending_http.push(conn);
                    // Preserve swap_remove order cleanly by only advancing if we put it back at the end.
                    let last = pending_http.len() - 1;
                    if i < last {
                        pending_http.swap(i, last);
                    }
                    i += 1;
                }

                // 3. Poll every active WebSocket socket non-blockingly (Ping/Pong, Close, incoming text frames).
                let ws_ids: Vec<u64> = fibers.iter().map(|f| f.id).collect();
                for id in ws_ids {
                    if self.host.going().is_err() {
                        return Ok(Value::Unit);
                    }
                    if self.poll_ws(id) {
                        progressed = true;
                    }
                }

                // 4. Resume any WebSocket fibers that are newly connected or have input/closure ready.
                let mut f = 0;
                while f < fibers.len() {
                    if self.host.going().is_err() {
                        return Ok(Value::Unit);
                    }
                    let should_run = match &fibers[f].state {
                        FiberState::Starting { .. } => true,
                        FiberState::WaitingRecv { .. } => self.websockets.get(&fibers[f].id).is_none_or(|state| {
                            !state.inbox.is_empty() || state.pending_error.is_some() || state.closed || state.conn.is_closed()
                        }),
                        FiberState::Finished => false,
                    };
                    if !should_run {
                        f += 1;
                        continue;
                    }
                    progressed = true;
                    let mut fiber = fibers.swap_remove(f);
                    let stop = self.step_ws_fiber(&mut fiber);
                    if stop {
                        self.finish_ws(fiber.id, 1000);
                        return Ok(Value::Unit);
                    }
                    if matches!(fiber.state, FiberState::Finished) {
                        continue;
                    }
                    fibers.push(fiber);
                    let last = fibers.len() - 1;
                    if f < last {
                        fibers.swap(f, last);
                    }
                    f += 1;
                }

                if !progressed && (!pending_http.is_empty() || !fibers.is_empty()) {
                    let mut open = vec![listener.clone()];
                    open.extend(pending_http.iter().map(|conn| conn.tcp.clone()));
                    open.extend(fibers.iter().filter_map(|fiber| self.websockets.get(&fiber.id)).map(|ws| ws.tcp.clone()));
                    clock::paused(|| self.host.wait_any(&open, IDLE));
                }
            }
        })();

        // Clean up any remaining open HTTP and WebSocket connections on exit.
        for conn in pending_http {
            let _ = clock::paused(|| self.host.call("open.close", &[conn.tcp], &[]));
        }
        for fiber in fibers {
            self.finish_ws(fiber.id, 1000);
        }
        self.ws_rooms.clear();
        result
    }

    /// Polls one pending HTTP connection without blocking.
    /// Returns `(progressed, upgraded_to_ws, should_stop_server)`.
    fn poll_http(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        conn: &mut PendingHttp,
        http_routes: &Routes<usize>,
        ws_routes: &Routes<usize>,
        fibers: &mut Vec<WsFiber>,
    ) -> (bool, bool, bool) {
        if conn.rest.is_some() {
            self.send_rest(stack, base, conn);
            return (true, false, self.host.going().is_err());
        }
        let mut progressed = false;
        if conn.pending.is_empty() {
            match clock::paused(|| self.host.call("tcp.wait", &[conn.tcp.clone(), Value::Float(0.0)], &[])) {
                Ok(Value::Bool(true)) => {
                    progressed = true;
                    match clock::paused(|| self.host.call("tcp.read", &[conn.tcp.clone(), Value::Int(READ_CHUNK)], &[])) {
                        Ok(Value::Bytes(bytes)) if !bytes.is_empty() => {
                            conn.pending.extend_from_slice(&bytes);
                            conn.deadline = Instant::now() + REQ_WAIT;
                        }
                        _ => {
                            conn.closed = true;
                            return (progressed, false, self.host.going().is_err());
                        }
                    }
                }
                Ok(Value::Bool(false)) => {
                    if Instant::now() >= conn.deadline {
                        conn.closed = true;
                    }
                    return (false, false, false);
                }
                _ => {
                    conn.closed = true;
                    return (progressed, false, self.host.going().is_err());
                }
            }
        }

        let mut offset = 0usize;
        while !conn.closed && offset < conn.pending.len() {
            match conn.parser.feed(&conn.pending[offset..]) {
                Ok(Step::More) => {
                    offset = conn.pending.len();
                }
                Ok(Step::Expects) => {
                    offset = conn.pending.len();
                    progressed = true;
                    if !self.send_bytes(&conn.tcp, CONTINUE) {
                        conn.closed = true;
                        return (progressed, false, self.host.going().is_err());
                    }
                }
                Ok(Step::Done { request, used }) => {
                    progressed = true;
                    offset += used;
                    if handshake::is_upgrade(&request) {
                        if let Found::Match { value: &ws_idx, .. } = ws_routes.find(request.method, &request.path) {
                            // A browser lets a page of any site open a WebSocket, and sends the cookies of the visitor with it.
                            if !self.welcome(&request) {
                                let answer = bind::refusal(403, "this comes from another site");
                                if let Ok(written) = answer.to_bytes(&Context::closing()) {
                                    let _ = self.send_bytes(&conn.tcp, &written.bytes);
                                }
                                conn.closed = true;
                                return (progressed, false, self.host.going().is_err());
                            }
                            let remaining = conn.pending[offset..].to_vec();
                            let (upgraded, stop) = self.upgrade_websocket(&conn.tcp, ws_idx, &request, remaining, fibers);
                            if !upgraded {
                                conn.closed = true;
                            }
                            return (progressed, upgraded, stop);
                        }
                    }
                    self.later.open(request.method == Method::Get);
                    let (mut response, stop) = self.dispatch_request(stack, base, &request, http_routes, ws_routes);
                    let mut waiting = self.later.close();
                    if !waiting.is_empty() {
                        // The handler may have made parts that it did not use.
                        let page = String::from_utf8_lossy(&response.body);
                        waiting.retain(|one| parts::find(&page, one.number).is_some());
                        if !parts::may_wait(&request) || !parts::fits(&response) {
                            self.fill(stack, base, &mut response, &mut waiting);
                        }
                    }
                    let response = if self.host.watched().is_some() { watch::with_script(response, &request) } else { response };
                    let response = shield::finish(response, &request, &self.origins);
                    if stop {
                        conn.closed = true;
                        return (progressed, false, true);
                    }
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    let ctx = Context::of(&request).at(now);
                    if !waiting.is_empty() {
                        match self.begin(&conn.tcp, &request, response, &ctx, waiting) {
                            Some(rest) => conn.rest = Some(rest),
                            None => conn.closed = true,
                        }
                        break;
                    }
                    match response.to_bytes(&ctx) {
                        Ok(written) => {
                            if !self.send_bytes(&conn.tcp, &written.bytes) {
                                conn.closed = true;
                                return (progressed, false, self.host.going().is_err());
                            }
                            if written.keep_alive {
                                conn.deadline = Instant::now() + REQ_WAIT;
                            } else {
                                conn.closed = true;
                            }
                        }
                        Err(err) => {
                            let fallback = Response::text(500, &format!("Internal Server Error: {err}\n"));
                            if let Ok(written) = fallback.to_bytes(&Context::closing().at(now)) {
                                let _ = self.send_bytes(&conn.tcp, &written.bytes);
                            }
                            conn.closed = true;
                        }
                    }
                }
                Err(refusal) => {
                    progressed = true;
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    if let Ok(written) = refusal.response().to_bytes(&Context::closing().at(now)) {
                        let _ = self.send_bytes(&conn.tcp, &written.bytes);
                    }
                    conn.closed = true;
                    return (progressed, false, self.host.going().is_err());
                }
            }
        }
        if offset > 0 {
            conn.pending.drain(..offset);
        }
        (progressed, false, false)
    }

    /// Makes one part of a page that was left for later. None when it failed, which the output says.
    fn part(&mut self, stack: &mut Vec<Value>, base: usize, waiting: &Waiting) -> Option<String> {
        let (func, args) = parts::call_of(&waiting.make)?;
        let save = clock::paused(|| self.host.savepoint());
        match self.invoke_func(stack, base, func, &args) {
            Ok(value) => tanda_std::ssr::markup(&value).map(String::from),
            Err(fault) => {
                let _ = clock::paused(|| self.host.rollback(save));
                clock::paused(|| self.host.print(&format!("500 {}", shield::one_line(&fault.msg))));
                None
            }
        }
    }

    /// Makes the parts that wait and puts them into their places, for who cannot take them later.
    fn fill(&mut self, stack: &mut Vec<Value>, base: usize, response: &mut Response, waiting: &mut VecDeque<Waiting>) {
        let mut page = String::from_utf8_lossy(&std::mem::take(&mut response.body)).into_owned();
        while let Some(one) = waiting.pop_front() {
            if let Some(place) = parts::find(&page, one.number) {
                // The parts inside of this one are made at once.
                if let Some(part) = self.part(stack, base, &one) {
                    page.replace_range(place, &part);
                }
            }
        }
        response.body = page.into_bytes();
    }

    /// Sends a page without its last parts. None when the connection is over.
    fn begin(
        &mut self,
        tcp: &Value,
        request: &Request,
        mut response: Response,
        context: &Context,
        waiting: VecDeque<Waiting>,
    ) -> Option<Rest> {
        let mut page = std::mem::take(&mut response.body);
        let end = page.split_off(parts::end_of_body(&page)?);
        page.extend_from_slice(parts::without_script(&request.target).as_bytes());
        let (head, stream) = response.stream(context).ok()?;
        let first = [head.bytes, stream.chunk(&page)].concat();
        self.send_bytes(tcp, &first).then_some(Rest { waiting, stream, end, keep_alive: head.keep_alive })
    }

    /// Makes and sends the next part, or the end of the page. Others are served between two parts.
    fn send_rest(&mut self, stack: &mut Vec<Value>, base: usize, conn: &mut PendingHttp) {
        let Some(mut rest) = conn.rest.take() else { return };
        let Some(one) = rest.waiting.pop_front() else {
            let last = [rest.stream.chunk(&rest.end), rest.stream.end()].concat();
            conn.closed = !self.send_bytes(&conn.tcp, &last) || !rest.keep_alive;
            conn.deadline = Instant::now() + REQ_WAIT;
            return;
        };
        self.later.open(true);
        let part = self.part(stack, base, &one);
        // A part can have parts that come even later.
        rest.waiting.extend(self.later.close());
        let bytes = rest.stream.chunk(parts::template(one.number, part.as_deref()).as_bytes());
        if self.send_bytes(&conn.tcp, &bytes) {
            conn.rest = Some(rest);
        } else {
            conn.closed = true;
        }
    }

    /// Performs the RFC 6455 upgrade handshake and registers a new cooperative `WsFiber`.
    /// Returns `(upgraded, should_stop_server)`.
    fn upgrade_websocket(
        &mut self,
        tcp: &Value,
        ws_idx: usize,
        request: &Request,
        remaining: Vec<u8>,
        fibers: &mut Vec<WsFiber>,
    ) -> (bool, bool) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let answer = match handshake::accept(request, None) {
            Ok(resp) => resp,
            Err(refusal) => {
                if let Ok(written) = refusal.response().to_bytes(&Context::closing().at(now)) {
                    let _ = self.send_bytes(tcp, &written.bytes);
                }
                return (false, self.host.going().is_err());
            }
        };
        let written = match answer.to_bytes(&Context::of(request).at(now)) {
            Ok(written) => written,
            Err(err) => {
                let fallback = Response::text(500, &format!("Internal Server Error: {err}\n"));
                if let Ok(written) = fallback.to_bytes(&Context::closing().at(now)) {
                    let _ = self.send_bytes(tcp, &written.bytes);
                }
                return (false, self.host.going().is_err());
            }
        };
        if !self.send_bytes(tcp, &written.bytes) {
            return (false, self.host.going().is_err());
        }

        let id = self.next_ws;
        self.next_ws += 1;
        let ws_kind = Kind::of("WebSocket").expect("WebSocket kind");
        let func = self.code.routes[ws_idx].func;
        self.websockets.insert(
            id,
            WsState {
                tcp: tcp.clone(),
                conn: Connection::new(Role::Server, MAX_MESSAGE),
                pending: remaining,
                inbox: VecDeque::new(),
                pending_error: None,
                rooms: HashSet::new(),
                closed: false,
            },
        );
        let regs = self.code.protos[func as usize].regs.max(1);
        let mut ws_stack = vec![Value::Unit; regs];
        ws_stack[0] = Value::Open(ws_kind, id);
        fibers.push(WsFiber { id, stack: ws_stack, state: FiberState::Starting { func } });
        (true, false)
    }

    /// Reads any immediately available bytes from a WebSocket TCP socket, answers Pings, and queues complete text messages.
    /// Returns `true` if any progress occurred.
    fn poll_ws(&mut self, id: u64) -> bool {
        let Some(mut state) = self.websockets.remove(&id) else { return false };
        let mut progressed = false;

        if !state.closed && !state.conn.is_closed() {
            match clock::paused(|| self.host.call("tcp.wait", &[state.tcp.clone(), Value::Float(0.0)], &[])) {
                Ok(Value::Bool(true)) => {
                    progressed = true;
                    match clock::paused(|| self.host.call("tcp.read", &[state.tcp.clone(), Value::Int(READ_CHUNK)], &[])) {
                        Ok(Value::Bytes(bytes)) if !bytes.is_empty() => state.pending.extend_from_slice(&bytes),
                        _ => state.closed = true,
                    }
                }
                Ok(Value::Bool(false)) => {}
                Err(_) => {
                    progressed = true;
                    state.closed = true;
                }
                Ok(_) => {}
            }
        }

        while !state.closed && !state.pending.is_empty() {
            let outcome = state.conn.read(&state.pending, NO_KEY);
            if outcome.used > 0 {
                state.pending.drain(..outcome.used);
                progressed = true;
            }
            if !outcome.send.is_empty() && !self.send_bytes(&state.tcp, &outcome.send) {
                state.closed = true;
                break;
            }
            if outcome.close {
                state.closed = true;
            }
            match outcome.event {
                Some(Event::Text(text)) => {
                    progressed = true;
                    state.inbox.push_back(text);
                }
                Some(Event::Close { .. }) => {
                    progressed = true;
                    state.closed = true;
                }
                Some(Event::Fault(fault)) => {
                    progressed = true;
                    state.closed = true;
                    state.pending_error = Some(error("R013", format!("WebSocket error: {fault}")));
                }
                Some(Event::Binary(_)) => {
                    progressed = true;
                    state.pending_error = Some(error("R004", "received binary WebSocket frame, expected text"));
                }
                Some(Event::Ping(_)) | Some(Event::Pong(_)) => {
                    progressed = true;
                }
                None => {
                    if outcome.used == 0 {
                        break;
                    }
                }
            }
        }

        let is_closed = state.closed;
        self.websockets.insert(id, state);
        if is_closed {
            self.ws_remove_from_all_rooms(id);
        }
        progressed
    }

    /// Runs one turn of a cooperative WebSocket fiber until it yields on `ws.recv()`, completes, or faults.
    /// Returns `true` if the server should shut down.
    fn step_ws_fiber(&mut self, fiber: &mut WsFiber) -> bool {
        let save = clock::paused(|| self.host.savepoint());
        let outcome = match std::mem::replace(&mut fiber.state, FiberState::Finished) {
            FiberState::Starting { func } => self.run_inner(&mut fiber.stack, func, 0, None, true),
            FiberState::WaitingRecv { saved } => {
                let next_val = match self.pop_ws_event(fiber.id) {
                    Ok(Some(val)) => val,
                    Ok(None) => {
                        fiber.state = FiberState::WaitingRecv { saved };
                        return false;
                    }
                    Err(err) => Err(err),
                };
                match next_val {
                    Ok(val) => self.run_inner(&mut fiber.stack, 0, 0, Some((saved, val)), true),
                    Err(err) => Err(err),
                }
            }
            FiberState::Finished => return false,
        };

        match outcome {
            Ok(RunOutcome::YieldedWs { state }) => {
                fiber.state = FiberState::WaitingRecv { saved: state };
                false
            }
            Ok(RunOutcome::Done(_)) => {
                self.finish_ws(fiber.id, 1000);
                fiber.state = FiberState::Finished;
                self.host.going().is_err()
            }
            Err(fault) => {
                let _ = clock::paused(|| self.host.rollback(save));
                if self.host.going().is_err() {
                    self.finish_ws(fiber.id, 1011);
                    fiber.state = FiberState::Finished;
                    return true;
                }
                clock::paused(|| self.host.print(&format!("ws 500 {}", shield::one_line(&fault.msg))));
                self.finish_ws(fiber.id, 1011);
                fiber.state = FiberState::Finished;
                false
            }
        }
    }

    fn pop_ws_event(&mut self, id: u64) -> Result<Option<Result<Value, Fault>>, Fault> {
        let Some(state) = self.websockets.get_mut(&id) else {
            return Ok(Some(Ok(Value::None)));
        };
        if let Some(err) = state.pending_error.take() {
            return Ok(Some(Err(err)));
        }
        if let Some(text) = state.inbox.pop_front() {
            self.step()?;
            return Ok(Some(Ok(Value::some(Value::str(text)))));
        }
        if state.closed || state.conn.is_closed() {
            return Ok(Some(Ok(Value::None)));
        }
        Ok(None)
    }

    fn finish_ws(&mut self, id: u64, close_code: u16) {
        self.ws_remove_from_all_rooms(id);
        if let Some(mut state) = self.websockets.remove(&id) {
            if !state.closed && !state.conn.is_closed() {
                if let Ok(frame) = state.conn.send(Out::Close(Some(close_code), ""), NO_KEY) {
                    let _ = self.send_bytes(&state.tcp, &frame);
                }
            }
            let _ = clock::paused(|| self.host.call("open.close", &[state.tcp], &[]));
        }
    }

    fn ws_remove_from_all_rooms(&mut self, id: u64) {
        let rooms = match self.websockets.get_mut(&id) {
            Some(state) => std::mem::take(&mut state.rooms),
            None => return,
        };
        for room in rooms {
            if let Some(members) = self.ws_rooms.get_mut(&room) {
                members.remove(&id);
                if members.is_empty() {
                    self.ws_rooms.remove(&room);
                }
            }
        }
    }

    pub(crate) fn ws_recv(&mut self, ws: Value, allow_yield: bool) -> Result<WsRecvOutcome, Fault> {
        let id = ws_id(&ws)?;
        self.step()?;
        if allow_yield {
            let Some(state) = self.websockets.get_mut(&id) else { return Err(ws_closed().into()) };
            if let Some(err) = state.pending_error.take() {
                return Err(err);
            }
            if let Some(text) = state.inbox.pop_front() {
                self.step()?;
                return Ok(WsRecvOutcome::Ready(Value::some(Value::str(text))));
            }
            if state.closed || state.conn.is_closed() {
                return Ok(WsRecvOutcome::Ready(Value::None));
            }
            return Ok(WsRecvOutcome::Yield);
        }

        // Blocking fallback when called outside the cooperative `web_serve` fiber loop.
        loop {
            if let Some(state) = self.websockets.get_mut(&id) {
                if let Some(err) = state.pending_error.take() {
                    return Err(err);
                }
                if let Some(text) = state.inbox.pop_front() {
                    self.step()?;
                    return Ok(WsRecvOutcome::Ready(Value::some(Value::str(text))));
                }
                if state.closed || state.conn.is_closed() {
                    return Ok(WsRecvOutcome::Ready(Value::None));
                }
            } else {
                return Err(ws_closed().into());
            }

            let mut state = match self.websockets.remove(&id) {
                Some(state) => state,
                None => return Err(ws_closed().into()),
            };
            while !state.closed && !state.pending.is_empty() {
                let outcome = state.conn.read(&state.pending, NO_KEY);
                if outcome.used > 0 {
                    state.pending.drain(..outcome.used);
                }
                if !outcome.send.is_empty() && !self.send_bytes(&state.tcp, &outcome.send) {
                    state.closed = true;
                    let gone = self.host.going();
                    self.websockets.insert(id, state);
                    self.ws_remove_from_all_rooms(id);
                    return match gone {
                        Err(e) => Err(e.into()),
                        Ok(()) => Ok(WsRecvOutcome::Ready(Value::None)),
                    };
                }
                if outcome.close {
                    state.closed = true;
                }
                match outcome.event {
                    Some(Event::Text(text)) => {
                        state.inbox.push_back(text);
                        break;
                    }
                    Some(Event::Close { .. }) => {
                        state.closed = true;
                        break;
                    }
                    Some(Event::Fault(fault)) => {
                        state.closed = true;
                        self.websockets.insert(id, state);
                        self.ws_remove_from_all_rooms(id);
                        return Err(error("R013", format!("WebSocket error: {fault}")));
                    }
                    Some(Event::Binary(_)) => {
                        self.websockets.insert(id, state);
                        return Err(error("R004", "received binary WebSocket frame, expected text"));
                    }
                    Some(Event::Ping(_)) | Some(Event::Pong(_)) => continue,
                    None if outcome.used == 0 => break,
                    None => {}
                }
            }
            if !state.inbox.is_empty() || state.closed || state.conn.is_closed() {
                let is_closed = state.closed;
                self.websockets.insert(id, state);
                if is_closed {
                    self.ws_remove_from_all_rooms(id);
                }
                continue;
            }
            self.look()?;
            let ready = match clock::paused(|| self.host.call("tcp.wait", &[state.tcp.clone(), Value::Float(WAIT_SLICE)], &[])) {
                Ok(Value::Bool(ready)) => ready,
                Ok(_) => false,
                Err(e) => {
                    state.closed = true;
                    let gone = self.host.going();
                    self.websockets.insert(id, state);
                    self.ws_remove_from_all_rooms(id);
                    return match gone {
                        Err(_) => Err(e.into()),
                        Ok(()) => Ok(WsRecvOutcome::Ready(Value::None)),
                    };
                }
            };
            if ready {
                match clock::paused(|| self.host.call("tcp.read", &[state.tcp.clone(), Value::Int(READ_CHUNK)], &[])) {
                    Ok(Value::Bytes(bytes)) if !bytes.is_empty() => state.pending.extend_from_slice(&bytes),
                    Ok(_) => state.closed = true,
                    Err(e) => {
                        state.closed = true;
                        let gone = self.host.going();
                        self.websockets.insert(id, state);
                        self.ws_remove_from_all_rooms(id);
                        return match gone {
                            Err(_) => Err(e.into()),
                            Ok(()) => Ok(WsRecvOutcome::Ready(Value::None)),
                        };
                    }
                }
            }
            let is_closed = state.closed;
            self.websockets.insert(id, state);
            if is_closed {
                self.ws_remove_from_all_rooms(id);
            }
        }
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
            self.ws_remove_from_all_rooms(id);
            return match self.host.going() {
                Err(e) => Err(e.into()),
                Ok(()) => Err(error("R013", "WebSocket connection closed while sending")),
            };
        }
        Ok(Value::Unit)
    }

    pub(crate) fn ws_join(&mut self, ws: Value, room: Value) -> Result<Value, Fault> {
        let id = ws_id(&ws)?;
        let Value::Str(room_name) = room else { return Err(fault("Str")) };
        self.step()?;
        let Some(state) = self.websockets.get_mut(&id) else { return Err(ws_closed().into()) };
        if state.closed || state.conn.is_closed() {
            return Err(ws_closed().into());
        }
        if state.rooms.insert(room_name.clone()) {
            self.ws_rooms.entry(room_name).or_default().insert(id);
        }
        Ok(Value::Unit)
    }

    pub(crate) fn ws_leave(&mut self, ws: Value, room: Value) -> Result<Value, Fault> {
        let id = ws_id(&ws)?;
        let Value::Str(room_name) = room else { return Err(fault("Str")) };
        self.step()?;
        let Some(state) = self.websockets.get_mut(&id) else { return Err(ws_closed().into()) };
        if state.closed || state.conn.is_closed() {
            return Err(ws_closed().into());
        }
        state.rooms.remove(&room_name);
        if let Some(members) = self.ws_rooms.get_mut(&room_name) {
            members.remove(&id);
            if members.is_empty() {
                self.ws_rooms.remove(&room_name);
            }
        }
        Ok(Value::Unit)
    }

    pub(crate) fn ws_broadcast(&mut self, ws: Value, room: Value, msg: Value) -> Result<Value, Fault> {
        let sender_id = ws_id(&ws)?;
        let Value::Str(room_name) = room else { return Err(fault("Str")) };
        let Value::Str(text) = msg else { return Err(fault("Str")) };
        self.step()?;
        let Some(sender) = self.websockets.get(&sender_id) else { return Err(ws_closed().into()) };
        if sender.closed || sender.conn.is_closed() {
            return Err(ws_closed().into());
        }
        let mut targets: Vec<u64> = match self.ws_rooms.get(&room_name) {
            Some(members) => members.iter().copied().collect(),
            None => return Ok(Value::Unit),
        };
        targets.sort_unstable();
        for target_id in targets {
            let (tcp, frame) = {
                let Some(target) = self.websockets.get_mut(&target_id) else {
                    continue;
                };
                if target.closed || target.conn.is_closed() {
                    continue;
                }
                match target.conn.send(Out::Text(&text), NO_KEY) {
                    Ok(frame) => (target.tcp.clone(), frame),
                    Err(_) => {
                        target.closed = true;
                        continue;
                    }
                }
            };
            if !self.send_bytes(&tcp, &frame) {
                if let Some(target) = self.websockets.get_mut(&target_id) {
                    target.closed = true;
                }
                self.ws_remove_from_all_rooms(target_id);
                if let Err(e) = self.host.going() {
                    return Err(e.into());
                }
            }
        }
        Ok(Value::Unit)
    }

    pub(crate) fn ws_close(&mut self, ws: Value) -> Result<Value, Fault> {
        let id = ws_id(&ws)?;
        self.ws_remove_from_all_rooms(id);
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
        if let Some(watched) = self.host.watched().filter(|_| request.path.starts_with(watch::HERE)) {
            return (watch::news(watched, request, self.host), false);
        }
        match http_routes.find(request.method, &request.path) {
            Found::Match { value: &idx, params } => {
                // The routes live as long as the program, and the machine changes while a handler runs.
                let code = self.code;
                let route = &code.routes[idx];
                if !matches!(request.method, Method::Get | Method::Head | Method::Options) && !self.welcome(request) {
                    return (bind::refusal(403, "this comes from another site"), false);
                }
                let whole = || build_http_request(request, &params);
                let save = clock::paused(|| self.host.savepoint());
                let result = (|| -> Result<Result<Response, String>, Fault> {
                    for (guard, texts) in &route.guards {
                        let args: Vec<Value> = std::iter::once(whole()).chain(texts.iter().cloned()).collect();
                        if let Value::Some(answer) = self.invoke_func(stack, base, *guard, &args)? {
                            return Ok(extract_http_response(&answer));
                        }
                    }
                    match bind::arguments(route, request, &params, whole) {
                        Ok(args) => {
                            let refused =
                                args.iter().zip(&route.params).any(|(arg, p)| p.from == RouteFrom::Body && matches!(arg, Value::Err(_)));
                            let value = self.invoke_func(stack, base, route.func, &args)?;
                            let Some(path) = file_to_send(&value) else { return Ok(bind::answer(route, request, &value, refused)) };
                            let bytes = clock::paused(|| self.host.call("read_bytes", &[Value::str(path)], &[]))?;
                            let Value::Bytes(bytes) = bytes else { return Err(fault("Bytes")) };
                            if let Some(watched) = self.host.watched() {
                                watch::sent(watched, &request.path, path);
                            }
                            Ok(extract_http_response(&value).and_then(|r| with_file(r, request, path, &bytes)))
                        }
                        Err((status, why)) => Ok(Ok(bind::refusal(status, &why))),
                    }
                })();
                match result {
                    Ok(Ok(response)) => (response, false),
                    Ok(Err(msg)) => {
                        let _ = clock::paused(|| self.host.rollback(save));
                        (self.failed(&msg, request), false)
                    }
                    Err(fault) => {
                        let _ = clock::paused(|| self.host.rollback(save));
                        if self.host.going().is_err() {
                            return (bind::refusal(500, "server stopping"), true);
                        }
                        (self.failed(&fault.msg, request), false)
                    }
                }
            }
            Found::WrongMethod { allow } if request.method == Method::Options => {
                let allow_methods = if allow.split(", ").any(|m| m == "OPTIONS") { allow } else { format!("{allow}, OPTIONS") };
                (shield::preflight(request, &allow_methods, &self.origins), false)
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

    /// What went wrong is for who runs the server. A visitor only learns that something did.
    fn failed(&self, msg: &str, request: &Request) -> Response {
        clock::paused(|| self.host.print(&format!("500 {}", shield::one_line(msg))));
        if self.host.watched().is_some() {
            return watch::mistake(msg, request);
        }
        bind::refusal(500, "internal error")
    }

    /// May the page that sent this change something here? The first time that one may not, the output says how to let it in.
    fn welcome(&mut self, request: &Request) -> bool {
        let Some(from) = shield::stranger(request, &self.origins) else { return true };
        if !std::mem::replace(&mut self.told_origin, true) {
            let hint = if from.is_empty() { String::new() } else { format!(": web_allow_origin({from:?}) lets its pages in") };
            clock::paused(|| self.host.print(&format!("403 a page of another site was refused{hint}")));
        }
        false
    }

    pub(crate) fn web_allow_origin(&mut self, origin: Value) -> Result<Value, Fault> {
        let Value::Str(origin) = origin else { return Err(fault("Str")) };
        let origin = shield::origin(&origin).map_err(|why| error("R001", why))?;
        if !self.origins.contains(&origin) {
            self.origins.push(origin);
        }
        Ok(Value::Unit)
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

pub(crate) fn extract_http_response(value: &Value) -> Result<Response, String> {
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
            if name.eq_ignore_ascii_case(FILE_HEADER) {
                continue;
            }
            // One line for each cookie: the name in the map also has the name of the cookie, because a map has each name once.
            let cookie = name.get(..SET_COOKIE.len()).is_some_and(|start| start.eq_ignore_ascii_case(SET_COOKIE));
            resp = resp.with(if cookie { "Set-Cookie" } else { name }, val).map_err(|e| e.to_string())?;
        }
    }
    resp.body = body.as_bytes().to_vec();
    Ok(resp)
}

/// The file that `http_file` meant
fn file_to_send(value: &Value) -> Option<&str> {
    let Value::Record(record) = value else { return None };
    let Some(Value::Map(headers)) = record.fields.get(2).filter(|_| record.name.as_deref() == Some("HttpResponse")) else { return None };
    match headers.get(&Key(Value::str(FILE_HEADER))) {
        Some(Value::Str(text)) => text.strip_prefix(tanda_core::net::file_mark()),
        _ => None,
    }
}

/// The name of this version of a file, in quotes
pub(crate) fn tag_of(bytes: &[u8]) -> String {
    use std::hash::Hasher;
    #[allow(deprecated)]
    let mut hash = std::hash::SipHasher::new();
    hash.write(bytes);
    format!("\"{:x}-{:016x}\"", bytes.len(), hash.finish())
}

/// Puts the file into the answer, or says that the browser has it already.
fn with_file(mut response: Response, request: &Request, path: &str, bytes: &[u8]) -> Result<Response, String> {
    let tag = tag_of(bytes);
    response = response.with("ETag", &tag).map_err(|e| e.to_string())?;
    if response.header("content-type").is_none() {
        response = response.with("Content-Type", tanda_std::web::mime_type(path)).map_err(|e| e.to_string())?;
    }
    let known = request.headers.get("if-none-match").is_some_and(|all| all.split(',').any(|t| t.trim().trim_start_matches("W/") == tag));
    if known && response.status == 200 {
        response.status = 304;
    } else {
        response.body = bytes.to_vec();
    }
    Ok(response)
}

fn clear_slice(regs: &mut [Value]) {
    for reg in regs {
        if owns(reg) {
            *reg = Value::Unit;
        }
    }
}
