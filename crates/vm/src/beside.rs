//! Several requests at once, for who starts a server with `Limits::workers`. docs/decisions/060-handlers-side-by-side.md has the reasons.
//!
//! A request runs beside others when nothing that can run for it changes anything that another request could see (`Code::beside`). Every
//! other one runs alone, on the thread of the server: it waits until those before it are done, and none begins beside it. Requests begin
//! in the order in which they were read, so each one sees what it would see one at a time.
//!
//! The thread that ran the handler also writes the answer to the connection, as far as that takes it without waiting. Writing costs more
//! than a small handler does, so with one thread that writes all answers, more threads would add almost nothing. A connection has one
//! request under way at most, and the thread of the server leaves it alone until that one is done.
use crate::code::Code;
use crate::exec::Vm;
use crate::values::Fault;
use crate::way::{Table, Way};
use crate::web::{send_now, Sent};
use crate::Limits;
use std::any::Any;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{Builder, Scope};
use std::time::Duration;
use tanda_core::clock::Instant;
use tanda_core::{host, Host, Value};
use tanda_web::request::Request;

/// The most that `Limits::workers` gives
const MOST: usize = 64;

/// The builtins of the host that change nothing that a request could see, also from several threads. Every other one is taken to change
/// something: a new builtin is safe to leave out. Databases are not here: a handler may count on nobody writing between its `select`
/// and its `update`.
const ONLY_LOOKS: [&str; 18] = [
    "args",
    "clock",
    "env",
    "exists",
    "files",
    "get",
    "hmac_sha256",
    "http_file",
    "password_check",
    "password_hash",
    "post",
    "random_bytes",
    "random_token",
    "read",
    "read_bytes",
    "request",
    "same_secret",
    "search",
];
/// The rest of them, apart to keep the list above to what a server usually does
const ALSO_LOOKS: [&str; 8] = ["log_debug", "log_error", "log_info", "log_warn", "session", "stat", "stdin", "wait"];

pub(crate) fn only_looks(builtin: &str) -> bool {
    ONLY_LOOKS.contains(&builtin) || ALSO_LOOKS.contains(&builtin)
}

/// A request on its way to a thread
pub(crate) struct Job {
    /// Of its connection
    pub conn: u64,
    pub tcp: Value,
    pub request: Request,
    pub origins: Vec<String>,
    pub told_origin: bool,
}

/// A request that a thread is done with
pub(crate) struct Done {
    pub conn: u64,
    /// What is left to do with the connection. An error when the whole program has to end. The outer one is a panic.
    pub answer: Result<Result<Sent, Fault>, Box<dyn Any + Send>>,
    pub told_origin: bool,
}

/// What each thread needs to make a machine of its own
pub(crate) struct Setup<'a> {
    pub code: &'a Code,
    pub host: &'a dyn Host,
    pub limits: &'a Limits,
    pub until: Option<Instant>,
    pub depth: usize,
    pub maps: usize,
    /// With the singletons, which are all made
    pub way: Way,
    pub table: Arc<Table>,
}

/// The threads, what they work on, and what waits for them
pub(crate) struct Pool {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    /// What came while the server slept
    early: VecDeque<Done>,
    pub threads: usize,
    /// Requests that were given to the threads and are not answered. There can be more than threads: the rest waits in `jobs`, in order.
    pub running: usize,
    /// Requests that were read and have not begun, in order, each with its connection and whether it may run beside others. A connection
    /// is not read from while it has one here, so there are never more than connections.
    pub waiting: VecDeque<(u64, Request, bool)>,
    /// A job is due, which runs alone: nothing new begins until the threads are done.
    pub job_waits: bool,
    /// `Code::beside`
    pub beside: Vec<bool>,
}

impl Pool {
    /// None when the system gives no threads: then the server does one at a time.
    pub fn start<'scope, 'env>(
        scope: &'scope Scope<'scope, 'env>,
        setup: &'env Setup<'env>,
        jobs: &'env Mutex<Option<Receiver<Job>>>,
    ) -> Option<Pool> {
        let (to_threads, from_server) = channel();
        let (to_server, from_threads) = channel();
        *jobs.lock().unwrap_or_else(PoisonError::into_inner) = Some(from_server);
        // As large as that of the thread that would run it else
        let stack = if setup.code.deep { 256 << 20 } else { 64 << 20 };
        let mut threads = 0;
        for _ in 0..setup.limits.workers.min(MOST) {
            let to_server = to_server.clone();
            let thread = Builder::new().stack_size(stack).spawn_scoped(scope, move || work(setup, jobs, &to_server));
            threads += usize::from(thread.is_ok());
        }
        (threads > 0).then(|| Pool {
            jobs: to_threads,
            done: from_threads,
            early: VecDeque::new(),
            threads,
            running: 0,
            waiting: VecDeque::new(),
            job_waits: false,
            beside: setup.code.beside(),
        })
    }

    pub fn give(&mut self, job: Job) {
        // The threads live as long as this sender.
        if self.jobs.send(job).is_ok() {
            self.running += 1;
        }
    }

    pub fn take(&mut self) -> Option<Done> {
        let done = self.early.pop_front().or_else(|| self.done.try_recv().ok())?;
        self.running -= 1;
        Some(done)
    }

    /// Sleeps until a thread is done, or for this long.
    pub fn sleep(&mut self, longest: Duration) {
        if self.early.is_empty() {
            self.early.extend(self.done.recv_timeout(longest).ok());
        }
    }
}

fn work(setup: &Setup, jobs: &Mutex<Option<Receiver<Job>>>, done: &Sender<Done>) {
    loop {
        // One waits for the next job, and the others wait for their turn to do so.
        let job = match &*jobs.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(jobs) => jobs.recv(),
            None => return,
        };
        let Ok(Job { conn, tcp, request, origins, told_origin }) = job else { return };
        host::set_own_request_time(Some(None));
        let mut vm = Vm::new(setup.code, setup.host, setup.limits, setup.until);
        vm.depth = setup.depth;
        vm.maps = setup.maps;
        vm.way = setup.way.for_thread();
        vm.origins = origins;
        vm.told_origin = told_origin;
        let asked = request.clone();
        let answer = catch_unwind(AssertUnwindSafe(|| {
            let response = vm.serve(&mut vec![], 0, &setup.table, asked)?;
            // What the handler had left of its time does not count for sending what it made.
            host::set_own_request_time(Some(None));
            Ok(send_now(setup.host, &tcp, response, &request, &vm.origins))
        }));
        let told_origin = vm.told_origin;
        if done.send(Done { conn, answer, told_origin }).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_a_builtin_of_the_host() {
        for name in ONLY_LOOKS.iter().chain(&ALSO_LOOKS) {
            assert!(tanda_core::builtins::find(name).is_some(), "{name}");
        }
    }
}
