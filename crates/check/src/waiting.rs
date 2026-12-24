//! What waits for a type, and which of it has to be looked at again. A step that makes one type known only touches what waits for that type,
//! and not everything that waits in the function.
use crate::settle::{Job, Pending};
use crate::typing::Var;
use std::collections::btree_map::IntoValues;
use std::collections::{BTreeMap, BTreeSet};
use tanda_core::Type;

/// Everything goes by the numbers of the jobs, in the order in which they were made: that order decides what is found first.
#[derive(Default)]
pub struct Waiting {
    jobs: BTreeMap<u32, Pending>,
    made: u32,
    /// By open type
    watch: Vec<Watch>,
    /// Types that became known, if it was not taken back since
    turned: Vec<u32>,
    /// Types that have a default now
    given: Vec<u32>,
    /// Jobs of which something changed since `look_back`, `ready` and `guess` saw them. What is not in there would say the same again.
    pub back: BTreeSet<u32>,
    pub ready: BTreeSet<u32>,
    pub guess: BTreeSet<u32>,
}

#[derive(Default)]
struct Watch {
    /// Jobs with this type outside
    jobs: Vec<u32>,
    /// Open types that became this one
    same: Vec<u32>,
}

impl Waiting {
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    pub fn get(&self, id: u32) -> Option<&Pending> {
        self.jobs.get(&id)
    }

    pub fn remove(&mut self, id: u32) -> Option<Pending> {
        self.guess.remove(&id);
        self.jobs.remove(&id)
    }

    pub fn take(&mut self) -> IntoValues<u32, Pending> {
        std::mem::take(&mut self.jobs).into_values()
    }

    /// Watches the types that `ready`, `look_back` and `guess` may ask about: the result of the job, its blocker, and the right side of an
    /// operator. When one of them asks about another type, such as an argument of a method, it has to be watched here too. Otherwise nobody
    /// looks at the job again when that type becomes known.
    pub fn add(&mut self, p: Pending) {
        let id = self.made;
        self.made += 1;
        let (one, other) = match &p.job {
            Job::Binary(_, l, r) => (&l.ty, Some(&r.ty)),
            job => (job.blocker(), None),
        };
        for ty in [Some(&p.ty), Some(one), other].into_iter().flatten() {
            if let Type::Var(v) = ty {
                self.at(*v).jobs.push(id);
            }
        }
        self.jobs.insert(id, p);
        self.again(id);
    }

    pub fn len(&self) -> usize {
        self.jobs.len()
    }

    /// Everything is looked at again, whether something changed or not.
    pub fn all_again(&mut self) {
        let all: Vec<u32> = self.jobs.keys().copied().collect();
        all.into_iter().for_each(|id| self.again(id));
    }

    fn again(&mut self, id: u32) {
        self.back.insert(id);
        self.ready.insert(id);
        self.guess.insert(id);
    }

    fn at(&mut self, var: u32) -> &mut Watch {
        let var = var as usize;
        if self.watch.len() <= var {
            self.watch.resize_with(var + 1, Watch::default);
        }
        &mut self.watch[var]
    }

    /// `var` was `old` and is `new`. Has to be told of every change, in order.
    pub fn changed(&mut self, var: u32, old: &Var, new: &Var, root_has_default: bool) {
        match &new.to {
            Some(Type::Var(to)) => {
                self.at(*to).same.push(var);
                if root_has_default && old.default.is_none() {
                    self.given.push(var);
                }
            }
            Some(_) => self.turned.push(var),
            None if new.default.is_some() && old.default.is_none() => self.given.push(var),
            None => {}
        }
    }

    /// Takes back the last change: its type was `was`. Between a try and its end nothing calls `tell`, so no job was told of it.
    pub fn undone(&mut self, was: &Var) {
        if let Some(Type::Var(to)) = &was.to {
            self.at(*to).same.pop();
        }
    }

    /// Finds the jobs that the changes until now are about. `known` says whether a type was found for one.
    pub fn tell(&mut self, known: impl Fn(u32) -> bool) {
        while let Some(var) = self.turned.pop() {
            if known(var) {
                self.tell_all(var);
            }
        }
        while let Some(var) = self.given.pop() {
            self.tell_all(var);
        }
    }

    fn tell_all(&mut self, var: u32) {
        let mut all = vec![var];
        while let Some(var) = all.pop() {
            let watch = self.at(var);
            all.extend(&watch.same);
            let jobs = std::mem::take(&mut watch.jobs);
            // Those that are done never come back.
            let jobs: Vec<u32> = jobs.into_iter().filter(|id| self.jobs.contains_key(id)).collect();
            jobs.iter().for_each(|id| self.again(*id));
            self.at(var).jobs = jobs;
        }
    }
}
