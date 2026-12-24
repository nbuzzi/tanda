//! One window and its engine. A line comes in, lines go out. What is allowed is checked here, in one place and from the table of
//! `protocol.json`, so that an engine cannot forget it.
use crate::protocol::{self, Fault};
use serde_json::{json, Value as Json};
use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What JavaScript can hold exactly
const LARGEST_ID: u64 = (1 << 53) - 1;

pub trait Engine: Send + Sync + 'static {
    /// The calls of `protocol.json` that work in this version. The window hides what is not here.
    fn methods(&self) -> Vec<&'static str>;
    fn folder_open(&self) -> bool;
    /// Does the user trust the open folder?
    fn trusted(&self) -> bool;
    /// On a thread of its own. It has to look at `call.cancelled()` when it takes long.
    fn call(&self, method: &str, input: &Json, call: &Call) -> Result<Json, Fault>;
    /// Calls with the same lane are done one after the other, in the order in which they came. None: side by side with all others.
    fn lane(&self, method: &str, input: &Json) -> Option<String> {
        let _ = (method, input);
        None
    }
    /// Stops everything that was started, and takes back what an unfinished run changed. It can be called twice.
    fn end(&self);
}

/// Sends events to the window.
#[derive(Clone)]
pub struct Events(Arc<Out>);

impl Events {
    pub fn send(&self, name: &str, data: Json) {
        debug_assert!(protocol::events().any(|e| e == name), "{name} is not in protocol.json");
        self.0.line(&json!({"event": name, "data": data}));
    }
}

pub struct Call {
    cancelled: AtomicBool,
    pub events: Events,
}

impl Call {
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(SeqCst)
    }
}

struct Out(Box<dyn Fn(String) + Send + Sync>);

impl Out {
    fn line(&self, message: &Json) -> bool {
        let text = message.to_string();
        let fits = text.len() < protocol::limit("lineBytes");
        if fits {
            (self.0)(text);
        }
        fits
    }
    fn answer(&self, id: Json, answer: Result<Json, Fault>) {
        let fault = |f: Fault| json!({"id": id, "error": f.json()});
        let message = match answer {
            Ok(result) => json!({"id": id, "result": result}),
            Err(f) => fault(f),
        };
        if !self.line(&message) {
            self.line(&fault(Fault::new("E_TOO_LARGE", "the answer is too large")));
        }
    }
}

#[derive(Default)]
struct Calls {
    open: HashMap<u64, Arc<Call>>,
    /// Those that are open, and those whose answer is being written
    running: usize,
}

#[derive(Default)]
struct Pending {
    calls: Mutex<Calls>,
    less: Condvar,
    /// The lanes in which something runs, and what waits there
    lanes: Mutex<HashMap<String, VecDeque<Work>>>,
}

type Work = Box<dyn FnOnce() + Send>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

pub struct Session<E> {
    engine: Arc<E>,
    out: Arc<Out>,
    pending: Arc<Pending>,
    greeted: AtomicBool,
    ended: AtomicBool,
}

impl<E: Engine> Session<E> {
    /// `make` gets the way to send events. `out` takes one line without its end, from any thread, and one after the other.
    pub fn new(make: impl FnOnce(Events) -> E, out: impl Fn(String) + Send + Sync + 'static) -> Session<E> {
        let out = Arc::new(Out(Box::new(out)));
        let engine = Arc::new(make(Events(out.clone())));
        Session { engine, out, pending: Arc::default(), greeted: AtomicBool::new(false), ended: AtomicBool::new(false) }
    }

    /// Takes one message. False when it was the last one: the window said `shutdown`, or the two do not understand each other.
    pub fn take(&self, line: &[u8]) -> bool {
        if line.len() > protocol::limit("lineBytes") {
            self.too_long();
            return true;
        }
        let refuse = |id: Json, why: &str| {
            self.out.answer(id, Err(Fault::new("E_INPUT", why)));
            true
        };
        let Ok(message) = serde_json::from_slice::<Json>(line) else { return refuse(Json::Null, "this line is not JSON") };
        let (Some(method), input) = (message["method"].as_str(), message.get("params").cloned().unwrap_or_else(|| json!({}))) else {
            return refuse(Json::Null, "a message needs a method");
        };
        if !input.is_object() {
            return refuse(message["id"].clone(), "params has to be an object");
        }
        if method == "cancel" {
            if let Some(call) = input["id"].as_u64().and_then(|id| lock(&self.pending.calls).open.get(&id).cloned()) {
                call.cancelled.store(true, SeqCst);
            }
            return true;
        }
        let Some(id) = message["id"].as_u64().filter(|id| *id <= LARGEST_ID) else {
            return refuse(Json::Null, "a call needs an id: a whole number from 0 to 2^53 - 1");
        };
        if method == "hello" {
            return self.hello(id, &input);
        }
        if !self.greeted.load(SeqCst) {
            return refuse(id.into(), "the first message has to be hello");
        }
        if method == "shutdown" {
            self.end();
            self.out.answer(id.into(), Ok(json!({})));
            return false;
        }
        if let Err(fault) = self.start(id, method, input) {
            self.out.answer(id.into(), Err(fault));
        }
        true
    }

    /// For a line that was not even kept.
    pub fn too_long(&self) {
        let most = protocol::limit("lineBytes");
        self.out.answer(Json::Null, Err(Fault::new("E_TOO_LARGE", format!("a line may have {most} bytes"))));
    }

    fn hello(&self, id: u64, input: &Json) -> bool {
        let version = protocol::version();
        let knows = input["protocols"].as_array().is_some_and(|all| all.iter().any(|v| v.as_u64() == Some(version)));
        if !knows {
            let fault = Fault::new("E_PROTOCOL", format!("this engine speaks version {version} of the protocol"));
            self.out.answer(id.into(), Err(fault.data(json!({"protocols": [version]}))));
            return false;
        }
        if self.greeted.swap(true, SeqCst) {
            self.out.answer(id.into(), Err(Fault::new("E_INPUT", "hello comes once")));
            return true;
        }
        let answer = json!({
            "protocol": version,
            "tanda": env!("CARGO_PKG_VERSION"),
            "system": std::env::consts::OS,
            "methods": self.engine.methods(),
            "limits": protocol::limits(),
        });
        self.out.answer(id.into(), Ok(answer));
        true
    }

    fn allowed(&self, name: &str) -> Result<(), Fault> {
        let method = protocol::method(name).ok_or_else(|| Fault::new("E_METHOD", format!("there is no call {name:?}")))?;
        if !self.engine.methods().contains(&name) {
            return Err(Fault::new("E_NOT_BUILT", format!("{name} is not in this version")));
        }
        if method.folder && !self.engine.folder_open() {
            return Err(Fault::new("E_NO_FOLDER", "no folder is open"));
        }
        if method.trust && !self.engine.trusted() {
            return Err(Fault::new("E_TRUST", "the user has not said that this folder is trusted"));
        }
        Ok(())
    }

    fn start(&self, id: u64, method: &str, input: Json) -> Result<(), Fault> {
        self.allowed(method)?;
        let call = Arc::new(Call { cancelled: AtomicBool::new(false), events: Events(self.out.clone()) });
        {
            let mut calls = lock(&self.pending.calls);
            if self.ended.load(SeqCst) {
                return Err(Fault::new("E_ENDED", "the engine is ending"));
            }
            if calls.open.contains_key(&id) {
                return Err(Fault::new("E_INPUT", format!("the call {id} has no answer yet")));
            }
            if calls.running >= protocol::limit("pendingCalls") {
                return Err(Fault::new("E_BUSY", "too many calls without an answer"));
            }
            calls.open.insert(id, call.clone());
            calls.running += 1;
        }
        let lane = self.engine.lane(method, &input);
        let (engine, out, pending, method) = (self.engine.clone(), self.out.clone(), self.pending.clone(), method.to_string());
        let work = move || {
            let work = || match call.cancelled() {
                // It waited for another one.
                true => Err(Fault::new("E_CANCELLED", "it was stopped before it began")),
                false => engine.call(&method, &input, &call),
            };
            let answer = catch_unwind(AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err(Fault::new("E_INTERNAL", format!("error inside of tanda in {method}"))));
            // Before the answer: whoever has it may use the id again at once.
            lock(&pending.calls).open.remove(&id);
            out.answer(id.into(), answer);
            lock(&pending.calls).running -= 1;
            pending.less.notify_all();
        };
        let failed = |e: std::io::Error| {
            let mut calls = lock(&self.pending.calls);
            calls.open.remove(&id);
            calls.running -= 1;
            Fault::new("E_IO", format!("no thread for the call: {e}"))
        };
        let Some(lane) = lane else { return std::thread::Builder::new().spawn(work).map(drop).map_err(failed) };
        // Held until the thread is there: nobody waits behind one that never came.
        let mut lanes = lock(&self.pending.lanes);
        if let Some(waiting) = lanes.get_mut(&lane) {
            waiting.push_back(Box::new(work));
            return Ok(());
        }
        let (pending, own) = (self.pending.clone(), lane.clone());
        let all = move || {
            work();
            loop {
                let mut lanes = lock(&pending.lanes);
                let Some(next) = lanes.get_mut(&own).and_then(VecDeque::pop_front) else {
                    lanes.remove(&own);
                    return;
                };
                drop(lanes);
                next();
            }
        };
        std::thread::Builder::new().spawn(all).map_err(failed)?;
        lanes.insert(lane, VecDeque::new());
        Ok(())
    }

    /// Cancels all calls, ends the engine, and waits a moment for the last answers.
    pub fn end(&self) {
        {
            let calls = lock(&self.pending.calls);
            self.ended.store(true, SeqCst);
            calls.open.values().for_each(|call| call.cancelled.store(true, SeqCst));
        }
        self.engine.end();
        let until = Instant::now() + Duration::from_secs(protocol::limit("endSeconds") as u64);
        let mut calls = lock(&self.pending.calls);
        while calls.running > 0 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            calls = self.pending.less.wait_timeout(calls, left).unwrap_or_else(|broken| broken.into_inner()).0;
        }
    }
}
