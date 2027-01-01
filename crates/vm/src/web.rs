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
use crate::beside::{Job, Pool, Setup};
use crate::code::{Closure, CompiledRoute, Op};
use crate::exec::{too_deep, RunOutcome, Suspended, Vm};
use crate::jobs::Schedule;
use crate::parts::{self, Waiting};
use crate::shield;
use crate::values::{error, fault, owns, Fault};
use crate::watch;
use crate::way::Table;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tanda_core::net::{file_mark, FILE_HEADER};
use tanda_core::open::Kind;
use tanda_core::value::{Key, Map, Record};
use tanda_core::{clock, Host, Value};
use tanda_web::conn::{Connection, Event, Out, NO_KEY};
use tanda_web::cookie::SET_COOKIE;
use tanda_web::frame::{Role, MAX_MESSAGE};
use tanda_web::handshake;
use tanda_web::request::{BodyLimit, Limits as HttpLimits, Method, Parser, Request, Step};
use tanda_web::response::{Context, Response, Stream, CONTINUE};
use tanda_web::route::Found;

const READ_CHUNK: i64 = 64 * 1024;
const WAIT_SLICE: f64 = 0.05;
/// While threads work, so long the server sleeps at most before it looks at the connections again.
const BUSY_SLICE: Duration = Duration::from_micros(500);
const REQ_WAIT: Duration = Duration::from_secs(5);
/// So long nobody looks whether the program has to stop, or whether a connection was silent for too long.
const IDLE: Duration = Duration::from_millis(50);
/// A request has to be here as a whole so long after its first byte. `REQ_WAIT` alone lets one byte now and then keep a connection forever.
const REQ_TOTAL: Duration = Duration::from_secs(30);
/// So long a connection may take nothing of what is to be sent to it.
const WRITE_WAIT: Duration = Duration::from_secs(10);
/// So long it may take for the whole of it, and a second more for each 16 KiB.
const WRITE_TOTAL: Duration = Duration::from_secs(60);
/// Answers that wait for slow connections are kept up to this many bytes. After that the one that waited longest is closed.
const BACKLOG: usize = 64 << 20;
/// The same for WebSockets, open or closing. It is larger, because one message to a room waits once for each member.
const WS_BACKLOG: usize = 256 << 20;
/// Connections of one server. The rest of what may be open at once is for the program.
const MAX_CONNECTIONS: usize = 900;
const MAX_WEBSOCKETS: usize = 800;
/// So much waits for one WebSocket before `ws.send` waits for it, or `ws.broadcast` gives it up.
const WS_HIGH: usize = 1 << 20;
const WS_MOST: usize = 4 << 20;
/// So long the program waits for a WebSocket that takes nothing: nobody else is served meanwhile.
const WS_WAIT: Duration = Duration::from_secs(5);

/// What is to be sent to one connection and was not taken yet.
pub(crate) struct Outbox {
    bytes: Vec<u8>,
    sent: usize,
    /// When something was taken last, or when it began to wait
    moved: Instant,
    end: Instant,
}

impl Default for Outbox {
    fn default() -> Outbox {
        let now = Instant::now();
        Outbox { bytes: Vec::new(), sent: 0, moved: now, end: now }
    }
}

impl Outbox {
    fn len(&self) -> usize {
        self.bytes.len() - self.sent
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn push(&mut self, bytes: Vec<u8>) {
        // A second for each 16 KiB that is new: what waited already has its time.
        let more = Duration::from_micros(bytes.len() as u64 * 1_000_000 / (16 * 1024));
        if self.is_empty() {
            (self.moved, self.sent, self.bytes) = (Instant::now(), 0, bytes);
            self.end = self.moved + WRITE_TOTAL;
        } else {
            self.bytes.drain(..std::mem::take(&mut self.sent));
            self.bytes.extend_from_slice(&bytes);
        }
        self.end += more;
    }

    fn stalled(&self) -> bool {
        !self.is_empty() && (self.moved.elapsed() >= WRITE_WAIT || Instant::now() >= self.end)
    }
}
/// When the server has to end, a connection that is open gets this long to send one more request: a proxy may be sending it just now.
const LINGER: Duration = Duration::from_millis(500);

pub(crate) struct WsState {
    tcp: Value,
    conn: Connection,
    pending: Vec<u8>,
    inbox: VecDeque<String>,
    pending_error: Option<Fault>,
    rooms: HashSet<Arc<str>>,
    closed: bool,
    out: Outbox,
    /// `ws.close` has given the connection to `leave`, which closes it when all is out.
    handed: bool,
}

pub(crate) enum WsRecvOutcome {
    Ready(Value),
    Yield,
}

struct PendingHttp {
    /// Its own, for an answer that another thread makes
    id: u64,
    /// Its request is with a thread, or waits for one. Nothing more of it is read until that one is answered.
    busy: bool,
    tcp: Value,
    parser: Parser,
    pending: Vec<u8>,
    deadline: Instant,
    /// When it came, or when its last request was whole
    since: Instant,
    /// Set by the first byte of a request, until it is whole
    request_end: Option<Instant>,
    out: Outbox,
    /// Nothing more is read, and it is closed when `out` is empty.
    last: bool,
    /// Nothing has come, as far as `Host::readable` could tell
    quiet: bool,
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

impl PendingHttp {
    fn new(id: u64, tcp: Value, body_limit: BodyLimit) -> PendingHttp {
        PendingHttp {
            id,
            busy: false,
            tcp,
            parser: Parser::with_body_limit(HttpLimits::default(), body_limit),
            pending: Vec::new(),
            deadline: Instant::now() + REQ_WAIT,
            since: Instant::now(),
            request_end: None,
            out: Outbox::default(),
            last: false,
            quiet: false,
            closed: false,
            rest: None,
        }
    }

    /// For a server that ends since then: whether nothing is under way on this connection, after a moment for one more request.
    fn done(&self, since: Instant) -> bool {
        !self.busy && self.request_end.is_none() && self.out.is_empty() && self.rest.is_none() && since.elapsed() >= LINGER
    }
}

/// What is left to do for an answer that a thread began to send
pub(crate) struct Sent {
    /// What the connection did not take without waiting
    rest: Vec<u8>,
    /// No other request follows on this connection.
    last: bool,
    /// The other side is not there anymore.
    gone: bool,
}

/// The bytes of an answer, with what every answer gets, and whether the connection ends after it.
fn encode(response: Response, request: &Request, origins: &[String], closing: bool) -> (Vec<u8>, bool) {
    let response = shield::finish(response, request, origins);
    let mut ctx = Context::of(request).at(now());
    // The other side learns with the answer that no other request can follow.
    ctx.keep_alive &= !closing;
    match response.to_bytes(&ctx) {
        Ok(written) => (written.bytes, !written.keep_alive),
        Err(err) => (unwritable(&err), true),
    }
}

/// What is sent when an answer cannot be written.
fn unwritable(err: &dyn std::fmt::Display) -> Vec<u8> {
    let fallback = Response::text(500, &format!("Internal Server Error: {err}\n"));
    fallback.to_bytes(&Context::closing().at(now())).map_or_else(|_| Vec::new(), |written| written.bytes)
}

/// Writes an answer on the thread that made it, as far as the connection takes it without waiting. The thread of the server does the rest.
pub(crate) fn send_now(host: &dyn Host, tcp: &Value, response: Response, request: &Request, origins: &[String]) -> Sent {
    let (mut rest, last) = encode(response, request, origins, host.closing());
    let gone = match clock::paused(|| host.write_now(tcp, &rest)) {
        Some(Ok(taken)) => {
            rest.drain(..taken);
            false
        }
        Some(Err(_)) => {
            // Some of it may be out, and how much is not said.
            rest.clear();
            true
        }
        None => false,
    };
    Sent { rest, last, gone }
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
    /// How long it may work between two messages
    time: Duration,
}

impl Vm<'_> {
    /// Invokes a compiled function directly on `stack` starting at `base`.
    pub(crate) fn invoke_func(&mut self, stack: &mut Vec<Value>, base: usize, func: u32, args: &[Value]) -> Result<Value, Fault> {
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
        let table = self.table()?;
        // When one of them cannot be made, no visitor has to find out.
        self.singletons(stack, base, None)?;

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
        // Before the first line, so that also that one holds up no server.
        self.host.serves(true);
        clock::paused(|| self.host.print(&format!("listening http://{display_host}:{port}")));
        let result = self.serve_all(stack, base, &listener, &table);
        let _ = clock::paused(|| self.host.call("open.close", &[listener], &[]));
        clock::paused(|| self.host.serves(false));
        result
    }

    /// Why `workers` cannot be used for this run, or nothing
    fn one_at_a_time(&self) -> Option<&'static str> {
        if cfg!(all(target_family = "wasm", target_os = "unknown")) {
            Some("there are no threads here")
        } else if self.limits.steps != u64::MAX {
            Some("with a limit of steps, requests are answered one at a time")
        } else if self.code.debug || self.watch.is_some() || self.host.watched().is_some() {
            Some("a program that is watched or debugged answers one at a time")
        } else if self.code.routes.iter().any(|route| route.method == "WS") {
            Some("the program has @ws routes")
        } else if self.code.ops.iter().any(|op| matches!(op, Op::Later { .. })) {
            Some("the program has pages with parts that come later")
        } else if self.is_alone() {
            Some("web_serve is inside of a par_map")
        } else {
            None
        }
    }

    /// Serves with the threads that `workers` asks for, when they can be used.
    fn serve_all(&mut self, stack: &mut Vec<Value>, base: usize, listener: &Value, table: &Arc<Table>) -> Result<Value, Fault> {
        if self.limits.workers < 2 {
            return self.serve_loop(stack, base, listener, table, None);
        }
        if let Some(why) = self.one_at_a_time() {
            clock::paused(|| self.host.print(&format!("workers are not used: {why}")));
            return self.serve_loop(stack, base, listener, table, None);
        }
        let setup = Setup {
            code: self.code,
            host: self.host,
            limits: self.limits,
            until: self.until,
            depth: self.depth,
            maps: self.maps,
            way: self.way.for_thread(),
            table: table.clone(),
        };
        let jobs = Mutex::new(None);
        std::thread::scope(|scope| {
            // It goes when this is left, and with it the threads end.
            let mut pool = Pool::start(scope, &setup, &jobs);
            if let Some(pool) = &pool {
                let routes = self.code.routes.iter();
                let beside =
                    routes.filter(|r| Method::from_name(&r.method).is_some_and(|m| table.beside(self.code, &pool.beside, m, &r.path)));
                let line =
                    format!("{} workers: {} of {} routes can run beside others", pool.threads, beside.count(), self.code.routes.len());
                clock::paused(|| self.host.print(&line));
            }
            self.serve_loop(stack, base, listener, table, pool.as_mut())
        })
    }

    /// Takes the answers of the threads, and begins what waits, as far as the order allows. True when something happened, and the second
    /// is whether the server has to stop.
    fn turn(&mut self, stack: &mut Vec<Value>, base: usize, table: &Table, pool: &mut Pool, pending: &mut [PendingHttp]) -> (bool, bool) {
        let mut progressed = false;
        while let Some(done) = pool.take() {
            progressed = true;
            self.told_origin |= done.told_origin;
            let answer = done.answer.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            // A connection that is busy is not taken away.
            let Some(conn) = pending.iter_mut().find(|conn| conn.id == done.conn) else { continue };
            conn.busy = false;
            let Ok(sent) = answer else { return (true, true) };
            conn.closed |= sent.gone;
            conn.last = sent.last;
            if !sent.rest.is_empty() {
                self.queue(conn, sent.rest);
            }
            conn.deadline = Instant::now() + REQ_WAIT;
        }
        while let Some(&(id, _, beside)) = pool.waiting.front() {
            if pool.job_waits || !beside && pool.running > 0 {
                break;
            }
            if self.host.going().is_err() {
                return (progressed, true);
            }
            progressed = true;
            let Some((_, request, _)) = pool.waiting.pop_front() else { break };
            let Some(conn) = pending.iter_mut().find(|conn| conn.id == id) else { continue };
            if beside {
                pool.give(self.for_thread(conn, request));
            } else {
                conn.busy = false;
                if self.handle(stack, base, table, conn, request) {
                    return (true, true);
                }
            }
        }
        (progressed, false)
    }

    /// Gives a request to a thread or puts it in line, or gives it back for this thread to answer now.
    fn hand_on(&self, table: &Table, pool: &mut Pool, conn: &mut PendingHttp, request: Request) -> Option<Request> {
        let changes = !matches!(request.method, Method::Get | Method::Head | Method::Options);
        // A refused one is said only once, which this thread knows.
        let welcome = !changes || shield::stranger(&request, &self.origins).is_none();
        let beside = welcome && table.beside(self.code, &pool.beside, request.method, &request.path);
        if beside && pool.waiting.is_empty() && !pool.job_waits {
            pool.give(self.for_thread(conn, request));
        } else if !beside && pool.waiting.is_empty() && pool.running == 0 {
            return Some(request);
        } else {
            pool.waiting.push_back((conn.id, request, beside));
        }
        conn.busy = true;
        None
    }

    /// A request for a thread, with what it needs to answer it.
    fn for_thread(&self, conn: &PendingHttp, request: Request) -> Job {
        Job { conn: conn.id, tcp: conn.tcp.clone(), request, origins: self.origins.clone(), told_origin: self.told_origin }
    }

    /// Answers a request on this thread. True when the server has to stop.
    fn handle(&mut self, stack: &mut Vec<Value>, base: usize, table: &Table, conn: &mut PendingHttp, request: Request) -> bool {
        let watched = self.host.watched();
        self.later.open(request.method == Method::Get);
        let served = match watched.filter(|_| request.path.starts_with(watch::HERE)) {
            Some(watched) => Ok(watch::news(watched, &request, self.host)),
            None => self.serve(stack, base, table, request.clone()),
        };
        let mut waiting = self.later.close();
        let Ok(mut response) = served else {
            conn.closed = true;
            return true;
        };
        if !waiting.is_empty() {
            // The handler may have made parts that it did not use.
            let page = String::from_utf8_lossy(&response.body);
            waiting.retain(|one| parts::find(&page, one.number).is_some());
            if !parts::may_wait(&request) || !parts::fits(&response) {
                self.fill(stack, base, &mut response, &mut waiting);
            }
        }
        let response = if watched.is_some() { watch::with_script(response, &request) } else { response };
        self.answer(conn, &request, response, waiting);
        false
    }

    /// Sends the answer of a handler, with what every answer gets.
    fn answer(&mut self, conn: &mut PendingHttp, request: &Request, response: Response, waiting: VecDeque<Waiting>) {
        if !waiting.is_empty() {
            let response = shield::finish(response, request, &self.origins);
            let mut ctx = Context::of(request).at(now());
            ctx.keep_alive &= !self.host.closing();
            match Vm::begin(request, response, &ctx, waiting) {
                Some((first, rest)) => {
                    conn.rest = Some(rest);
                    self.queue(conn, first);
                }
                None => conn.closed = true,
            }
            return;
        }
        let (bytes, last) = encode(response, request, &self.origins, self.host.closing());
        conn.last = last;
        self.queue(conn, bytes);
        conn.deadline = Instant::now() + REQ_WAIT;
    }

    fn serve_loop(
        &mut self,
        stack: &mut Vec<Value>,
        base: usize,
        listener: &Value,
        table: &Arc<Table>,
        mut pool: Option<&mut Pool>,
    ) -> Result<Value, Fault> {
        let bodies = table.clone();
        let body_limit = BodyLimit(Arc::new(move |method, path| bodies.body(method, path)));
        let mut pending_http: Vec<PendingHttp> = Vec::new();
        let mut fibers: Vec<WsFiber> = Vec::new();
        let mut connections = 0u64;
        // Since when it takes nobody new, because it has to end
        let mut ending: Option<Instant> = None;
        // A server that a job starts runs none, so no job runs beside itself.
        let jobs = if self.way.in_job { &[][..] } else { &self.code.jobs[..] };
        let mut schedule = Schedule::new(jobs.iter().map(|job| job.every));

        let result = (|| -> Result<Value, Fault> {
            loop {
                if self.host.going().is_err() {
                    return Ok(Value::Unit);
                }
                let mut progressed = false;

                // 1. Accept any waiting TCP connections (block briefly only when completely idle).
                let last = ending.is_none() && self.host.closing();
                let wait_slice =
                    if pending_http.is_empty() && fibers.is_empty() && self.ws_leaving.is_empty() && !last { WAIT_SLICE } else { 0.0 };
                // When all places are taken, one that only waits makes room: who is new is served, and not who keeps silent.
                let mut full = false;
                for _ in 0..MAX_CONNECTIONS {
                    if ending.is_some() {
                        break;
                    }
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
                    if pending_http.len() + fibers.len() >= MAX_CONNECTIONS {
                        match longest_waiting(&pending_http) {
                            Some(at) => {
                                let gone = pending_http.swap_remove(at);
                                let _ = clock::paused(|| self.host.call("open.close", &[gone.tcp], &[]));
                            }
                            None => {
                                full = true;
                                break;
                            }
                        }
                    }
                    progressed = true;
                    match clock::paused(|| self.host.call("listener.accept", std::slice::from_ref(listener), &[])) {
                        Ok(tcp) => {
                            connections += 1;
                            pending_http.push(PendingHttp::new(connections, tcp, body_limit.clone()));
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

                if last {
                    // Who was waiting is in. Who comes from now on is refused at once, so that a proxy can ask another server.
                    let _ = clock::paused(|| self.host.call("open.close", std::slice::from_ref(listener), &[]));
                    ending = Some(Instant::now());
                }

                if let Some(pool) = pool.as_deref_mut() {
                    let (worked, stop) = self.turn(stack, base, table, pool, &mut pending_http);
                    if stop {
                        return Ok(Value::Unit);
                    }
                    progressed |= worked;
                }

                // 2. Poll pending HTTP / upgrade connections non-blockingly.
                // One question for all of them: asking each one costs a call to the system each time round.
                let open: Vec<Value> = pending_http.iter().map(|conn| conn.tcp.clone()).collect();
                if let Some(ready) = clock::paused(|| self.host.readable(&open)) {
                    for (conn, ready) in pending_http.iter_mut().zip(ready) {
                        conn.quiet = !ready;
                    }
                }
                let mut i = 0;
                while i < pending_http.len() {
                    if self.host.going().is_err() {
                        return Ok(Value::Unit);
                    }
                    let (did_work, upgraded, stop) =
                        self.poll_http(stack, base, &mut pending_http[i], table, &mut fibers, pool.as_deref_mut());
                    if stop {
                        return Ok(Value::Unit);
                    }
                    progressed |= did_work;
                    // In place: a connection is too big to be moved each time round.
                    if upgraded {
                        // TCP handle ownership moved into `self.websockets` / `WsFiber`.
                        pending_http.swap_remove(i);
                    } else if pending_http[i].closed || ending.is_some_and(|since| !did_work && pending_http[i].done(since)) {
                        let gone = pending_http.swap_remove(i);
                        let _ = clock::paused(|| self.host.call("open.close", &[gone.tcp], &[]));
                    } else {
                        i += 1;
                    }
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

                // 5. The job that is due, one in each turn, so that requests are read between two of them.
                let due = schedule.due().filter(|_| ending.is_none() && !self.host.closing());
                if let Some(pool) = pool.as_deref_mut() {
                    pool.job_waits = due.is_some();
                }
                if let Some(at) = due.filter(|_| pool.as_deref().is_none_or(|pool| pool.running == 0)) {
                    match self.run_job(stack, base, at) {
                        Ok(None) => {}
                        Ok(Some(failed)) => clock::paused(|| self.host.print(&format!("{} {}", failed.code, failed.message))),
                        Err(_) => return Ok(Value::Unit),
                    }
                    schedule.done(at, jobs[at].every);
                    if let Some(pool) = pool.as_deref_mut() {
                        pool.job_waits = false;
                    }
                    progressed = true;
                }

                self.drain_leaving();
                self.bound_backlog(&mut pending_http);
                self.bound_ws_backlog();

                // What it has is answered, and taken: then it ends.
                if ending.is_some()
                    && pending_http.is_empty()
                    && self.ws_leaving.is_empty()
                    && self.websockets.values().all(|ws| ws.out.is_empty())
                {
                    return Ok(Value::Unit);
                }

                if !progressed && (!pending_http.is_empty() || !fibers.is_empty() || !self.ws_leaving.is_empty()) {
                    // What waits to be sent is looked at again soon: nothing tells when there is room.
                    let mut waits = !self.ws_leaving.is_empty();
                    let mut open = if full || ending.is_some() { Vec::new() } else { vec![listener.clone()] };
                    for conn in pending_http.iter().filter(|conn| !conn.busy) {
                        match conn.out.is_empty() {
                            true => open.push(conn.tcp.clone()),
                            false => waits = true,
                        }
                    }
                    for ws in fibers.iter().filter_map(|fiber| self.websockets.get(&fiber.id)) {
                        match ws.out.is_empty() {
                            true => open.push(ws.tcp.clone()),
                            false => waits = true,
                        }
                    }
                    match pool.as_deref_mut().filter(|pool| pool.running > 0) {
                        // A thread that is done wakes this one. A connection is looked at again soon.
                        Some(pool) => pool.sleep(BUSY_SLICE),
                        None => clock::paused(|| self.host.wait_any(&open, if waits { Duration::from_millis(2) } else { IDLE })),
                    }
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
        for (tcp, _) in std::mem::take(&mut self.ws_leaving) {
            let _ = clock::paused(|| self.host.call("open.close", &[tcp], &[]));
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
        table: &Arc<Table>,
        fibers: &mut Vec<WsFiber>,
        mut pool: Option<&mut Pool>,
    ) -> (bool, bool, bool) {
        if conn.busy {
            return (false, false, self.host.going().is_err());
        }
        let mut progressed = false;
        // An answer goes out before the next request is looked at, so a connection that does not read has one answer here and no more.
        if !conn.out.is_empty() {
            match self.flush(&conn.tcp, &mut conn.out) {
                Ok(moved) => progressed = moved,
                Err(()) => conn.closed = true,
            }
            if !conn.out.is_empty() {
                conn.closed |= conn.out.stalled();
                return (progressed, false, self.host.going().is_err());
            }
            conn.deadline = Instant::now() + REQ_WAIT;
        }
        if conn.last {
            conn.closed = true;
        }
        if conn.closed {
            return (progressed, false, self.host.going().is_err());
        }
        // The next part of a page is made when the one before it is out.
        if conn.rest.is_some() {
            self.send_rest(stack, base, conn);
            return (true, false, self.host.going().is_err());
        }
        if conn.request_end.is_some_and(|end| Instant::now() >= end) {
            let late = Response::text(408, "Request Timeout\n");
            if let Ok(written) = late.to_bytes(&Context::closing().at(now())) {
                self.queue(conn, written.bytes);
                conn.last = true;
                return (true, false, self.host.going().is_err());
            }
        }
        let mut direct = None;
        if conn.pending.is_empty() && !conn.quiet {
            // One call to the system instead of one to ask and one to read.
            direct = clock::paused(|| self.host.read_now(&conn.tcp, READ_CHUNK as usize));
        }
        match direct {
            Some(Ok(Some(bytes))) if !bytes.is_empty() => {
                progressed = true;
                conn.pending = bytes;
                conn.deadline = Instant::now() + REQ_WAIT;
            }
            Some(Ok(None)) => {
                if Instant::now() >= conn.deadline {
                    conn.closed = true;
                }
                return (progressed, false, false);
            }
            Some(_) => {
                conn.closed = true;
                return (true, false, self.host.going().is_err());
            }
            None => {}
        }
        if conn.pending.is_empty() {
            let ready = match conn.quiet {
                true => Ok(Value::Bool(false)),
                false => clock::paused(|| self.host.call("tcp.wait", &[conn.tcp.clone(), Value::Float(0.0)], &[])),
            };
            match ready {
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
                    return (progressed, false, false);
                }
                _ => {
                    conn.closed = true;
                    return (progressed, false, self.host.going().is_err());
                }
            }
        }

        let mut offset = 0usize;
        while !conn.closed && !conn.last && !conn.busy && conn.out.is_empty() && offset < conn.pending.len() {
            match conn.parser.feed(&conn.pending[offset..]) {
                Ok(Step::More) => {
                    offset = conn.pending.len();
                }
                Ok(Step::Expects) => {
                    offset = conn.pending.len();
                    progressed = true;
                    self.queue(conn, CONTINUE.to_vec());
                }
                Ok(Step::Done { request, used }) => {
                    progressed = true;
                    offset += used;
                    conn.request_end = None;
                    conn.since = Instant::now();
                    if handshake::is_upgrade(&request) {
                        if let Found::Match { value: &ws_idx, params } = table.ws.find(request.method, &request.path) {
                            if fibers.len() >= MAX_WEBSOCKETS {
                                let busy = Response::text(503, "Service Unavailable\n");
                                if let Ok(written) = busy.to_bytes(&Context::closing().at(now())) {
                                    self.queue(conn, written.bytes);
                                }
                                conn.last = true;
                                continue;
                            }
                            let remaining = conn.pending[offset..].to_vec();
                            let opened = match self.opens(stack, base, table, &request, params, ws_idx) {
                                Ok(Ok(opened)) => opened,
                                Ok(Err(answer)) => {
                                    if let Ok(written) = answer.to_bytes(&Context::closing().at(now())) {
                                        self.queue(conn, written.bytes);
                                    }
                                    conn.last = true;
                                    continue;
                                }
                                Err(_) => {
                                    conn.closed = true;
                                    return (progressed, false, true);
                                }
                            };
                            let (upgraded, stop) = self.upgrade_websocket(&conn.tcp, (ws_idx, opened), &request, remaining, fibers);
                            if !upgraded {
                                conn.closed = true;
                            }
                            return (progressed, upgraded, stop);
                        }
                    }
                    let request = match pool.as_deref_mut() {
                        Some(pool) => match self.hand_on(table, pool, conn, request) {
                            Some(request) => request,
                            None => continue,
                        },
                        None => request,
                    };
                    if self.handle(stack, base, table, conn, request) {
                        return (progressed, false, true);
                    }
                    if conn.rest.is_some() {
                        break;
                    }
                }
                Err(refusal) => {
                    progressed = true;
                    if let Ok(written) = refusal.response().to_bytes(&Context::closing().at(now())) {
                        self.queue(conn, written.bytes);
                    }
                    conn.last = true;
                }
            }
        }
        conn.pending.drain(..offset);
        if !conn.parser.is_idle() {
            conn.request_end.get_or_insert_with(|| Instant::now() + REQ_TOTAL);
        }
        if conn.last && conn.out.is_empty() {
            conn.closed = true;
        }
        (progressed, false, self.host.going().is_err())
    }

    /// Sends what the connection takes now and keeps the rest.
    fn queue(&mut self, conn: &mut PendingHttp, bytes: Vec<u8>) {
        conn.out.push(bytes);
        if self.flush(&conn.tcp, &mut conn.out).is_err() {
            // As in `send_now`: what is left must not be written again.
            conn.out = Outbox::default();
            conn.closed = true;
        }
    }

    /// Writes as much as the connection takes without waiting. Says if something went out. An error means that the connection is gone.
    fn flush(&self, tcp: &Value, out: &mut Outbox) -> Result<bool, ()> {
        if out.is_empty() {
            return Ok(false);
        }
        match clock::paused(|| self.host.write_now(tcp, &out.bytes[out.sent..])) {
            Some(Ok(0)) => return Ok(false),
            Some(Ok(n)) => {
                out.sent += n;
                out.moved = Instant::now();
            }
            Some(Err(_)) => return Err(()),
            None => {
                let rest = out.bytes.split_off(out.sent);
                if !self.send_bytes(tcp, rest) {
                    return Err(());
                }
                out.sent = out.bytes.len();
            }
        }
        if out.is_empty() {
            (out.bytes, out.sent) = (Vec::new(), 0);
        }
        Ok(true)
    }

    /// Sends to a connection that nobody reads from anymore, and closes it when all is out or it takes nothing.
    fn drain_leaving(&mut self) {
        let mut i = 0;
        while i < self.ws_leaving.len() {
            let (tcp, mut out) = self.ws_leaving.swap_remove(i);
            if self.flush(&tcp, &mut out).is_err() || out.is_empty() || out.stalled() {
                let _ = clock::paused(|| self.host.call("open.close", &[tcp], &[]));
                continue;
            }
            self.ws_leaving.push((tcp, out));
            let last = self.ws_leaving.len() - 1;
            self.ws_leaving.swap(i, last);
            i += 1;
        }
    }

    /// Many connections that do not read must not make the program keep answers without end.
    fn bound_backlog(&mut self, pending: &mut Vec<PendingHttp>) {
        let mut held: usize = pending.iter().map(|conn| conn.out.len()).sum();
        while held > BACKLOG {
            // The only one stays, however large it is: else an answer of more than the limit could never arrive.
            let mut waiting = pending.iter().enumerate().filter(|(_, conn)| !conn.out.is_empty());
            if waiting.clone().nth(1).is_none() {
                return;
            }
            let Some((at, _)) = waiting.by_ref().min_by_key(|(_, conn)| conn.out.moved) else { return };
            let gone = pending.swap_remove(at);
            held -= gone.out.len();
            let _ = clock::paused(|| self.host.call("open.close", &[gone.tcp], &[]));
        }
    }

    /// Who does not read its messages is let go, the one that took nothing for the longest first, until the rest fits.
    fn bound_ws_backlog(&mut self) {
        loop {
            let open = self.websockets.iter().map(|(id, ws)| (&ws.out, Ok(*id)));
            let leaving = self.ws_leaving.iter().enumerate().map(|(at, (_, out))| (out, Err(at)));
            let (mut held, mut waiting, mut oldest) = (0, 0, None);
            for (out, who) in open.chain(leaving).filter(|(out, _)| !out.is_empty()) {
                held += out.len();
                waiting += 1;
                if oldest.is_none_or(|(moved, _)| out.moved < moved) {
                    oldest = Some((out.moved, who));
                }
            }
            match oldest {
                Some((_, Ok(id))) if held > WS_BACKLOG && waiting > 1 => {
                    self.ws_remove_from_all_rooms(id);
                    if let Some(state) = self.websockets.get_mut(&id) {
                        (state.closed, state.out) = (true, Outbox::default());
                    }
                }
                Some((_, Err(at))) if held > WS_BACKLOG && waiting > 1 => {
                    let (tcp, _) = self.ws_leaving.swap_remove(at);
                    let _ = clock::paused(|| self.host.call("open.close", &[tcp], &[]));
                }
                _ => return,
            }
        }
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

    /// The start of a page without its last parts, and what is left of it. None when it cannot be cut.
    fn begin(request: &Request, mut response: Response, context: &Context, waiting: VecDeque<Waiting>) -> Option<(Vec<u8>, Rest)> {
        let mut page = std::mem::take(&mut response.body);
        let end = page.split_off(parts::end_of_body(&page)?);
        page.extend_from_slice(parts::without_script(&request.target).as_bytes());
        let (head, stream) = response.stream(context).ok()?;
        let first = [head.bytes, stream.chunk(&page)].concat();
        Some((first, Rest { waiting, stream, end, keep_alive: head.keep_alive }))
    }

    /// Makes and sends the next part, or the end of the page. Others are served between two parts.
    fn send_rest(&mut self, stack: &mut Vec<Value>, base: usize, conn: &mut PendingHttp) {
        let Some(mut rest) = conn.rest.take() else { return };
        let Some(one) = rest.waiting.pop_front() else {
            conn.last = !rest.keep_alive;
            self.queue(conn, [rest.stream.chunk(&rest.end), rest.stream.end()].concat());
            conn.deadline = Instant::now() + REQ_WAIT;
            return;
        };
        self.later.open(true);
        let part = self.part(stack, base, &one);
        // A part can have parts that come even later.
        rest.waiting.extend(self.later.close());
        self.queue(conn, rest.stream.chunk(parts::template(one.number, part.as_deref()).as_bytes()));
        if !conn.closed {
            conn.rest = Some(rest);
        }
    }

    /// Performs the RFC 6455 upgrade handshake and registers a new cooperative `WsFiber`.
    /// Returns `(upgraded, should_stop_server)`.
    fn upgrade_websocket(
        &mut self,
        tcp: &Value,
        (ws_idx, (time, services)): (usize, (Duration, Vec<Value>)),
        request: &Request,
        remaining: Vec<u8>,
        fibers: &mut Vec<WsFiber>,
    ) -> (bool, bool) {
        let now = now();
        let answer = match handshake::accept(request, None) {
            Ok(resp) => resp,
            Err(refusal) => {
                if let Ok(written) = refusal.response().to_bytes(&Context::closing().at(now)) {
                    let _ = self.send_bytes(tcp, written.bytes);
                }
                return (false, self.host.going().is_err());
            }
        };
        let written = match answer.to_bytes(&Context::of(request).at(now)) {
            Ok(written) => written,
            Err(err) => {
                let fallback = Response::text(500, &format!("Internal Server Error: {err}\n"));
                if let Ok(written) = fallback.to_bytes(&Context::closing().at(now)) {
                    let _ = self.send_bytes(tcp, written.bytes);
                }
                return (false, self.host.going().is_err());
            }
        };
        // A few hundred bytes on a new connection: they always fit.
        if !self.send_bytes(tcp, written.bytes) {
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
                out: Outbox::default(),
                handed: false,
            },
        );
        let regs = self.code.protos[func as usize].regs.max(1 + services.len());
        let mut ws_stack = vec![Value::Unit; regs];
        ws_stack[0] = Value::Open(ws_kind, id);
        for (reg, service) in ws_stack[1..].iter_mut().zip(services) {
            *reg = service;
        }
        fibers.push(WsFiber { id, stack: ws_stack, state: FiberState::Starting { func }, time });
        (true, false)
    }

    /// Reads any immediately available bytes from a WebSocket TCP socket, answers Pings, and queues complete text messages.
    /// Returns `true` if any progress occurred.
    fn poll_ws(&mut self, id: u64) -> bool {
        let Some(mut state) = self.websockets.remove(&id) else { return false };
        let mut progressed = false;

        match self.flush(&state.tcp, &mut state.out) {
            Ok(moved) => progressed = moved,
            Err(()) => state.closed = true,
        }
        if state.out.stalled() {
            state.closed = true;
        }
        if state.closed {
            state.out = Outbox::default();
        }
        // One that does not read is not read from either: its pings would be answered without end.
        let held = state.out.len() > WS_HIGH;

        if !held && !state.closed && !state.conn.is_closed() {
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

        while !state.closed && !state.pending.is_empty() && state.out.len() <= WS_HIGH {
            let outcome = state.conn.read(&state.pending, NO_KEY);
            if outcome.used > 0 {
                state.pending.drain(..outcome.used);
                progressed = true;
            }
            if !outcome.send.is_empty() {
                state.out.push(outcome.send);
                if self.flush(&state.tcp, &mut state.out).is_err() {
                    state.closed = true;
                    break;
                }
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
        let time = fiber.time;
        let outcome = match std::mem::replace(&mut fiber.state, FiberState::Finished) {
            FiberState::Starting { func } => self.timed(time, |vm| vm.run_inner(&mut fiber.stack, func, 0, None, true)),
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
                    Ok(val) => self.timed(time, |vm| vm.run_inner(&mut fiber.stack, 0, 0, Some((saved, val)), true)),
                    Err(err) => {
                        // It does not go on, so nothing else would end the transactions that it has open.
                        self.abandon(saved);
                        Err(err)
                    }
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
                    state.out.push(frame);
                }
            }
            if !state.handed {
                self.leave(state.tcp, state.out);
            }
        }
    }

    /// Closes a connection after what is still to be sent to it.
    fn leave(&mut self, tcp: Value, mut out: Outbox) {
        match self.flush(&tcp, &mut out) {
            Ok(_) if !out.is_empty() => self.ws_leaving.push((tcp, out)),
            _ => drop(clock::paused(|| self.host.call("open.close", &[tcp], &[]))),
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
                if !outcome.send.is_empty() && !self.send_bytes(&state.tcp, outcome.send.clone()) {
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
            if self.flush(&state.tcp, &mut state.out).is_err() {
                state.closed = true;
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
        state.out.push(frame);
        // A program that sends much waits for who takes it, but not for who takes nothing.
        loop {
            let Some(mut state) = self.websockets.remove(&id) else { return Err(ws_closed().into()) };
            let sent = self.flush(&state.tcp, &mut state.out);
            let over = state.out.len() > WS_HIGH;
            let gone = sent.is_err() || over && state.out.moved.elapsed() >= WS_WAIT;
            state.closed |= gone;
            self.websockets.insert(id, state);
            if gone {
                self.ws_remove_from_all_rooms(id);
                self.host.going()?;
                return Err(error("R013", "WebSocket connection closed while sending"));
            }
            if !over {
                return Ok(Value::Unit);
            }
            self.look()?;
            std::thread::sleep(Duration::from_millis(1));
        }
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
            let Some(mut target) = self.websockets.remove(&target_id) else { continue };
            if !target.closed && !target.conn.is_closed() {
                // Nobody waits here: who does not keep up is let go.
                match target.conn.send(Out::Text(&text), NO_KEY) {
                    Ok(frame) if target.out.len() <= WS_MOST => {
                        target.out.push(frame);
                        target.closed = self.flush(&target.tcp, &mut target.out).is_err();
                    }
                    _ => target.closed = true,
                }
            }
            let closed = target.closed;
            self.websockets.insert(target_id, target);
            if closed {
                self.ws_remove_from_all_rooms(target_id);
                self.host.going()?;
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
                    state.out.push(frame);
                }
            }
            (state.closed, state.handed) = (true, true);
            self.leave(state.tcp.clone(), std::mem::take(&mut state.out));
        }
        self.websockets.insert(id, state);
        Ok(Value::Unit)
    }

    /// May the page that sent this change something here? The first time that one may not, the output says how to let it in.
    pub(crate) fn welcome(&mut self, request: &Request) -> bool {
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

    fn send_bytes(&self, tcp: &Value, bytes: Vec<u8>) -> bool {
        clock::paused(|| self.host.call("tcp.write", &[tcp.clone(), Value::Bytes(Arc::new(bytes))], &[])).is_ok()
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

pub(crate) fn route_pattern(route: &CompiledRoute) -> String {
    format!("{} {}", route.method, route_pattern_of(&route.path))
}

/// `/cats/:id` as people write it: `/cats/{id}`
pub(crate) fn route_pattern_of(path: &str) -> String {
    path.split('/')
        .map(|seg| if let Some(name) = seg.strip_prefix(':') { format!("{{{name}}}") } else { seg.to_string() })
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn ws_route_pattern(route: &CompiledRoute) -> String {
    format!("GET {}", route_pattern_of(&route.path))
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

/// `body` is the text of the body, or nothing when the handler takes it as bytes: it is never changed into a text.
pub(crate) fn build_http_request(request: &Request, body: &str, params: &[(String, String)]) -> Value {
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
    for (name, value) in request.headers.iter() {
        let name = name.to_ascii_lowercase();
        // RFC 9110, 5.3: several lines with one name are one list. RFC 9113, 8.2.3, has the sign for cookies.
        let sign = if name == "cookie" { "; " } else { ", " };
        let key = Key(Value::str(name));
        let all = match headers.get(&key) {
            Some(before) => Value::str(format!("{}{sign}{value}", tanda_std::text(before))),
            None => Value::str(value),
        };
        headers.insert(key, all);
    }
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
            // `Vm::sent` takes it out again. One that somebody else wrote never goes on.
            if name.eq_ignore_ascii_case(FILE_HEADER) && !val.starts_with(file_mark()) {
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

/// The name of this version of a file, in quotes
pub(crate) fn tag_of(bytes: &[u8]) -> String {
    use std::hash::Hasher;
    #[allow(deprecated)]
    let mut hash = std::hash::SipHasher::new();
    hash.write(bytes);
    format!("\"{:x}-{:016x}\"", bytes.len(), hash.finish())
}

/// Puts the file into the answer, or says that the browser has it already.
pub(crate) fn with_file(mut response: Response, request: &Request, path: &str, bytes: &[u8]) -> Result<Response, String> {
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

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Which connection makes room for a new one: one that has no answer under way, and waited longest for a request.
fn longest_waiting(pending: &[PendingHttp]) -> Option<usize> {
    let waiting = pending.iter().enumerate().filter(|(_, conn)| !conn.busy && conn.out.is_empty() && conn.rest.is_none());
    waiting.min_by_key(|(_, conn)| conn.since).map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_messages_do_not_push_the_end_far_away() {
        let mut out = Outbox::default();
        out.push(vec![0; WS_MOST]);
        for _ in 0..1000 {
            out.push(vec![0; 10]);
        }
        let allowed = WRITE_TOTAL + Duration::from_secs((out.len() >> 14) as u64 + 1);
        assert!(out.end - Instant::now() <= allowed, "{:?} for {} bytes", out.end - Instant::now(), out.len());
    }
}
