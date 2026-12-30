//! `par_map`: the same as `map`, on several threads.
use crate::code::Closure;
use crate::exec::Vm;
use crate::values::{error, fault, Fault};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{Builder, Scope};
use tanda_core::clock::Instant;
use tanda_core::{host, Value};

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
    failed: Arc<AtomicUsize>,
    error: Mutex<Option<Failed>>,
    results: Mutex<Vec<Done>>,
}

/// Part of the items, from `start` on
struct Done {
    start: usize,
    steps: u64,
    values: Vec<Value>,
}

struct Failed {
    at: usize,
    /// Where its part begins, and the steps from there to the error
    start: usize,
    steps: u64,
    error: Fault,
}

impl Vm<'_> {
    pub fn par_map(&mut self, stack: &mut Vec<Value>, base: usize, list: Value, f: Value) -> Result<Value, Fault> {
        let list = if let Value::List(_) = list { list } else { self.list_of(&list)? };
        let (Value::List(items), Value::Func(f)) = (&list, &f) else { return Err(fault("a list and a function")) };
        let Some(f) = f.downcast_ref::<Closure>() else { return Err(fault("a function")) };
        let proto = &self.code.protos[f.func as usize];
        let (parallel, waits) = self.code.parallel(f.func);
        // One item may wait for what another one does, such as two ends of a connection, so all of them get a thread.
        let threads = if waits { MAX_THREADS } else { processors() }.min(items.len());
        // One after the other, the limit of steps is passed at the same place on every computer.
        let counts = self.limits.steps != u64::MAX;
        let alone = counts || self.is_alone() || !parallel || (proto.does.light && items.len() <= SMALL);
        if alone || threads < 2 {
            if self.maps == 0 {
                return Err(error("R009", format!("more than {} par_map inside of each other", crate::MAX_MAPS)));
            }
            self.maps -= 1;
            let outer = std::mem::replace(&mut self.inside, true);
            let result = items.iter().map(|item| self.invoke(stack, base, f, item.clone())).collect::<Result<_, _>>();
            self.inside = outer;
            self.maps += 1;
            return result.map(Value::list);
        }
        let job = Job {
            vm: self,
            items,
            f,
            chunk: (items.len() / (threads * 16)).clamp(1, 1024),
            next: AtomicUsize::new(0),
            failed: Arc::new(AtomicUsize::new(usize::MAX)),
            error: Mutex::new(None),
            results: Mutex::new(vec![]),
        };
        let time = host::own_request_time();
        std::thread::scope(|scope| job.work(scope, threads - 1, time));
        host::works_for(None);
        let mut results = job.results.into_inner().unwrap_or_else(PoisonError::into_inner);
        if let Some(failed) = job.error.into_inner().unwrap_or_else(PoisonError::into_inner) {
            // As if they had run one after the other: what others did beyond this item does not count.
            let before = results.iter().filter(|done| done.start < failed.start).map(|done| done.steps);
            self.pay_much(before.sum::<u64>() + failed.steps)?;
            return Err(failed.error);
        }
        results.sort_unstable_by_key(|done| done.start);
        let mut all = Vec::with_capacity(items.len());
        for mut done in results {
            all.append(&mut done.values);
            self.pay_much(done.steps)?;
        }
        self.look()?;
        Ok(Value::list(all))
    }
}

impl Job<'_, '_> {
    /// Each thread starts the next one before it takes work, so a short list is done before many of them exist.
    fn work<'s>(&'s self, scope: &'s Scope<'s, '_>, more: usize, time: Option<Option<Instant>>) {
        // What a request waits for on another thread still ends with the time of that request.
        host::set_own_request_time(time);
        if more > 0 && self.next.load(Ordering::Relaxed) < self.items.len() {
            // When the system has no thread to give, those that run do all the work.
            let _ = Builder::new().stack_size(STACK).spawn_scoped(scope, move || self.work(scope, more - 1, time));
        }
        let mut vm = Vm::new(self.vm.code, self.vm.host, self.vm.limits, self.vm.until);
        vm.depth = self.vm.depth;
        vm.alone(self.vm.maps);
        vm.inside = true;
        vm.origins = self.vm.origins.clone();
        vm.way = self.vm.way.for_thread();
        let mut stack = vec![];
        host::works_for(Some(self.failed.clone()));
        loop {
            let start = self.next.fetch_add(self.chunk, Ordering::Relaxed);
            if start >= self.items.len() || start > self.failed.load(Ordering::Relaxed) {
                return;
            }
            let part = &self.items[start..self.items.len().min(start + self.chunk)];
            let (mut values, before) = (Vec::with_capacity(part.len()), vm.used());
            let end = vm.in_time(|vm| {
                part.iter().try_for_each(|item| {
                    values.push(vm.invoke(&mut stack, 0, self.f, item.clone())?);
                    Ok(())
                })
            });
            if let Err(error) = end {
                // Another one failed, and that error is the one to show.
                if host::gave_up() {
                    host::works_for(Some(self.failed.clone()));
                    continue;
                }
                return self.fail(Failed { at: start + values.len(), start, steps: vm.used() - before, error });
            }
            let done = Done { start, steps: vm.used() - before, values };
            self.results.lock().unwrap_or_else(PoisonError::into_inner).push(done);
        }
    }

    fn fail(&self, failed: Failed) {
        self.failed.fetch_min(failed.at, Ordering::Relaxed);
        let mut first = self.error.lock().unwrap_or_else(PoisonError::into_inner);
        if first.as_ref().is_none_or(|other| failed.at < other.at) {
            *first = Some(failed);
        }
    }
}
