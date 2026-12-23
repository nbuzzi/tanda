//! `par_map`: the same as `map`, on several threads.
use crate::code::Closure;
use crate::exec::{too_deep, Vm};
use crate::values::{fault, Fault};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::{Builder, Scope};
use tanda_core::Value;

/// Room for one thread. The system only gives what is used.
const STACK: usize = 64 << 20;
const MAX_THREADS: usize = 16;
/// Lists of simple work up to this size are done faster by one thread.
const SMALL: usize = 4096;

/// Asking the system reads several files on Linux, so it is done once.
fn processors() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from).min(MAX_THREADS))
}

struct Job<'a, 'vm> {
    vm: &'a Vm<'vm>,
    items: &'a [Value],
    f: &'a Closure,
    chunk: usize,
    next: AtomicUsize,
    /// The first item known to fail. Later ones do not matter any more.
    failed: AtomicUsize,
    error: Mutex<Option<(usize, Fault)>>,
    results: Mutex<Vec<(usize, Vec<Value>)>>,
}

impl Vm<'_> {
    pub fn par_map(&mut self, stack: &mut Vec<Value>, base: usize, list: Value, f: Value) -> Result<Value, Fault> {
        let list = if let Value::List(_) = list { list } else { self.list_of(&list)? };
        let (Value::List(items), Value::Func(f)) = (&list, &f) else { return Err(fault("a list and a function")) };
        let Some(f) = f.downcast_ref::<Closure>() else { return Err(fault("a function")) };
        if self.depth > self.limits.depth {
            return Err(too_deep(self.limits.depth));
        }
        let proto = &self.code.protos[f.func as usize];
        let threads = processors().min(items.len());
        let alone = self.worker || !self.code.parallel(f.func) || (proto.does.light && items.len() <= SMALL);
        if alone || threads < 2 {
            return items.iter().map(|item| self.invoke(stack, base, f, item.clone())).collect::<Result<_, _>>().map(Value::list);
        }
        let job = Job {
            vm: self,
            items,
            f,
            chunk: (items.len() / (threads * 16)).clamp(1, 1024),
            next: AtomicUsize::new(0),
            failed: AtomicUsize::new(usize::MAX),
            error: Mutex::new(None),
            results: Mutex::new(vec![]),
        };
        std::thread::scope(|scope| job.work(scope, threads - 1));
        if let Some((_, error)) = job.error.into_inner().unwrap_or_else(PoisonError::into_inner) {
            return Err(error);
        }
        let mut results = job.results.into_inner().unwrap_or_else(PoisonError::into_inner);
        results.sort_unstable_by_key(|(start, _)| *start);
        let mut all = Vec::with_capacity(items.len());
        results.into_iter().for_each(|(_, mut part)| all.append(&mut part));
        self.look()?;
        Ok(Value::list(all))
    }
}

impl Job<'_, '_> {
    /// Each thread starts the next one before it takes work, so a short list is done before many of them exist.
    fn work<'s>(&'s self, scope: &'s Scope<'s, '_>, more: usize) {
        if more > 0 && self.next.load(Ordering::Relaxed) < self.items.len() {
            // When the system has no thread to give, those that run do all the work.
            let _ = Builder::new().stack_size(STACK).spawn_scoped(scope, move || self.work(scope, more - 1));
        }
        let mut vm = Vm::new(self.vm.code, self.vm.host, self.vm.limits, self.vm.until);
        vm.depth = self.vm.depth;
        vm.worker = true;
        let mut stack = vec![];
        loop {
            let start = self.next.fetch_add(self.chunk, Ordering::Relaxed);
            if start >= self.items.len() || start > self.failed.load(Ordering::Relaxed) {
                return;
            }
            let part = &self.items[start..self.items.len().min(start + self.chunk)];
            let mut done = Vec::with_capacity(part.len());
            for (i, item) in part.iter().enumerate() {
                match vm.invoke(&mut stack, 0, self.f, item.clone()) {
                    Ok(value) => done.push(value),
                    Err(error) => return self.fail(start + i, error),
                }
            }
            self.results.lock().unwrap_or_else(PoisonError::into_inner).push((start, done));
        }
    }

    fn fail(&self, at: usize, error: Fault) {
        self.failed.fetch_min(at, Ordering::Relaxed);
        let mut first = self.error.lock().unwrap_or_else(PoisonError::into_inner);
        if first.as_ref().is_none_or(|(i, _)| at < *i) {
            *first = Some((at, error));
        }
    }
}
