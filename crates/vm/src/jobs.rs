//! Functions with `@every`: a server runs them again and again, and a test with `web_tick`. docs/decisions/064-jobs-of-a-server.md has
//! the reasons.
//!
//! A job runs on the thread of the server and alone, so it never runs beside itself or beside a request. What goes wrong in it is said,
//! and the server goes on.
use crate::exec::Vm;
use crate::values::{error, fault, Fault};
use crate::way::{plain, TIME};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tanda_core::clock;
use tanda_core::hir::{Asks, RouteFails};
use tanda_core::{Error, Value};

/// The most seconds that one `web_tick` goes forward
const AHEAD: i64 = 366 * 24 * 60 * 60;
/// The most runs of one `web_tick`
const RUNS: usize = 10_000;

/// When each job of a server runs next
pub(crate) struct Schedule {
    due: Vec<Instant>,
}

impl Schedule {
    /// The first run is one interval after the server begins to listen.
    pub fn new(every: impl Iterator<Item = u64>) -> Schedule {
        let now = Instant::now();
        Schedule { due: every.map(|ms| now + Duration::from_millis(ms)).collect() }
    }

    /// The job that has waited longest, if one is due
    pub fn due(&self) -> Option<usize> {
        let now = Instant::now();
        let (at, due) = self.due.iter().enumerate().min_by_key(|(_, due)| **due)?;
        (*due <= now).then_some(at)
    }

    /// The next run of this one: the first point of its own beat that has not passed. A run that took long, or a server that was busy,
    /// is not made up for.
    pub fn done(&mut self, at: usize, every: u64) {
        let late = Instant::now().saturating_duration_since(self.due[at]).as_millis() as u64;
        self.due[at] += Duration::from_millis((late / every + 1) * every);
    }
}

/// A run that went wrong
pub(crate) struct Failed {
    pub code: &'static str,
    /// With the name of the job, on one line
    pub message: String,
}

impl Vm<'_> {
    /// Runs one job once. An error only when the whole program has to end.
    pub(crate) fn run_job(&mut self, stack: &mut Vec<Value>, base: usize, at: usize) -> Result<Option<Failed>, Fault> {
        let save = clock::paused(|| self.host.savepoint());
        let before = (self.depth, self.maps, self.inside);
        let outer = std::mem::replace(&mut self.way.in_job, true);
        let done = self.timed(TIME, |vm| vm.job(stack, base, at));
        self.way.in_job = outer;
        let Err(fault) = done else { return Ok(None) };
        (self.depth, self.maps, self.inside) = before;
        for value in stack.iter_mut().skip(base) {
            *value = Value::Unit;
        }
        let code = self.way.raised().map_or(fault.code, |()| "R009");
        clock::paused(|| self.host.rollback(save))?;
        if self.ends() {
            return Err(fault);
        }
        let name = &self.code.protos[self.code.jobs[at].func as usize].name;
        Ok(Some(Failed { code, message: format!("job {name}: {}", plain(&fault.msg, 2000)) }))
    }

    /// Makes what the job takes, and calls it.
    fn job(&mut self, stack: &mut Vec<Value>, base: usize, at: usize) -> Result<(), Fault> {
        let code = self.code;
        let job = &code.jobs[at];
        let mut needed = vec![false; code.services.len()];
        for service in &job.services {
            needed[*service as usize] = true;
        }
        // Each one is after those that it is made from.
        for at in (0..needed.len()).rev() {
            if needed[at] {
                for asks in &code.services[at].params {
                    if let Asks::Service(other) = asks {
                        needed[*other as usize] = true;
                    }
                }
            }
        }
        self.singletons(stack, base, Some(needed.clone()))?;
        let mut made: HashMap<u32, Value> = HashMap::new();
        for (at, service) in code.services.iter().enumerate().filter(|(at, _)| needed[*at]) {
            let at = at as u32;
            if let Some(value) = self.way.kept(at, service.scoped) {
                made.insert(at, value);
                continue;
            }
            let args = service.params.iter().filter_map(|asks| match asks {
                Asks::Service(other) => made.get(other).cloned(),
                Asks::Request => None,
            });
            let args: Vec<Value> = args.collect();
            let value = match (self.invoke_func(stack, base, service.func, &args)?, service.fails) {
                (value, RouteFails::Never) => value,
                (Value::Ok(value), _) => (*value).clone(),
                (Value::Err(why), _) => {
                    let name = &code.protos[service.func as usize].name;
                    return Err(error("R008", format!("{name} gave Err({})", tanda_std::text(&why))));
                }
                _ => return Err(fault("a Result")),
            };
            made.insert(at, value);
        }
        let args: Option<Vec<Value>> = job.services.iter().map(|at| made.get(at).cloned()).collect();
        let args = args.ok_or_else(|| fault("the services of a job"))?;
        match self.invoke_func(stack, base, job.func, &args)? {
            Value::Err(why) if job.fails => Err(error("R008", format!("it gave Err({})", tanda_std::text(&why)))),
            _ => Ok(()),
        }
    }

    /// `web_tick(seconds)`: the jobs that a server would run in this time, in the order of their times, without waiting for any.
    pub(crate) fn web_tick(&mut self, stack: &mut Vec<Value>, base: usize, seconds: Value) -> Result<Value, Fault> {
        let Value::Int(seconds) = seconds else { return Err(fault("Int")) };
        if !(0..=AHEAD).contains(&seconds) {
            return Err(error("R001", format!("web_tick goes forward 0 to {AHEAD} seconds, and not {seconds}")));
        }
        if self.way.in_job {
            return Err(error("R010", "web_tick cannot be called by a job"));
        }
        if self.inside {
            return Err(error("R011", "web_tick runs jobs one after the other, and cannot be inside of a par_map"));
        }
        let code = self.code;
        if self.way.due.len() != code.jobs.len() {
            self.way.due = code.jobs.iter().map(|job| job.every).collect();
        }
        let end = self.way.ticked + seconds as u64 * 1000;
        let mut first: Option<Failed> = None;
        for runs in 0.. {
            let Some((at, due)) = self.way.due.iter().copied().enumerate().min_by_key(|(_, due)| *due).filter(|(_, due)| *due <= end)
            else {
                break;
            };
            if runs == RUNS {
                return Err(error("R009", format!("web_tick would run jobs more than {RUNS} times")));
            }
            self.step()?;
            (self.way.ticked, self.way.due[at]) = (due, due + code.jobs[at].every);
            if let Some(failed) = self.run_job(stack, base, at)? {
                clock::paused(|| self.host.print(&format!("{} {}", failed.code, failed.message)));
                first.get_or_insert(failed);
            }
        }
        self.way.ticked = end;
        match first {
            Some(failed) => Err(Error::new(failed.code, failed.message).into()),
            None => Ok(Value::Unit),
        }
    }
}
