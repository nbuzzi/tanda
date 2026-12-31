//! Who is signed in, kept in the memory of the server. The browser gets a random number and nothing else.
//!
//! Who also keeps them on a disk asks for `record` once and then takes, after each call, what happened.
use crate::{hash, token, Trouble};
use std::collections::HashMap;

/// No session lasts longer than this, however often it is used: 30 days.
pub const LONGEST: u64 = 30 * 24 * 60 * 60;
/// So many are kept. Then the one that was not used for the longest time goes.
const MOST: usize = 100_000;

struct Session<T> {
    data: T,
    born: u64,
    used: u64,
    /// It ends after so many seconds without use.
    idle: u64,
    /// The `used` that who keeps them has, which is never later than `used`
    kept: u64,
}

/// A change of one session, by the hash of its token
pub enum Change<T> {
    Began { key: [u8; 32], data: T, born: u64, used: u64, idle: u64 },
    Used { key: [u8; 32], used: u64 },
    Ended { key: [u8; 32] },
}

impl<T> Session<T> {
    fn over(&self, now: u64) -> bool {
        now.saturating_sub(self.used) >= self.idle || now.saturating_sub(self.born) >= LONGEST
    }
}

/// The sessions of one server. Only the hash of a token is kept, so who can read this memory cannot use it to sign in.
pub struct Sessions<T> {
    all: HashMap<[u8; 32], Session<T>>,
    most: usize,
    /// None when nobody keeps them
    changes: Option<Vec<Change<T>>>,
}

impl<T: Clone> Default for Sessions<T> {
    fn default() -> Self {
        Sessions { all: HashMap::new(), most: MOST, changes: None }
    }
}

impl<T: Clone> Sessions<T> {
    #[cfg(test)]
    pub(crate) fn with_most(most: usize) -> Sessions<T> {
        Sessions { most, ..Sessions::default() }
    }

    /// From now on, what happens is written down for `changes`.
    pub fn record(&mut self) {
        self.changes.get_or_insert_with(Vec::new);
    }

    /// What happened since the last call
    pub fn changes(&mut self) -> Vec<Change<T>> {
        self.changes.as_mut().map(std::mem::take).unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn note(&mut self, change: Change<T>) {
        if let Some(changes) = &mut self.changes {
            changes.push(change);
        }
    }

    /// Puts back a session that was kept. `trim` afterwards keeps the number of them.
    pub fn restore(&mut self, key: [u8; 32], data: T, born: u64, used: u64, idle: u64) {
        self.all.insert(key, Session { data, born, used, idle, kept: used });
    }

    /// For a kept change: this one was used then.
    pub fn restore_used(&mut self, key: &[u8; 32], used: u64) {
        if let Some(session) = self.all.get_mut(key) {
            (session.used, session.kept) = (used, used);
        }
    }

    /// For a kept change: this one ended.
    pub fn restore_ended(&mut self, key: &[u8; 32]) {
        self.all.remove(key);
    }

    /// Drops those that are over, and those that were used longest ago when there are more than are kept.
    pub fn trim(&mut self, now: u64) {
        self.all.retain(|_, session| !session.over(now));
        if let Some(more) = self.all.len().checked_sub(self.most).filter(|more| *more > 0) {
            let mut used: Vec<(u64, [u8; 32])> = self.all.iter().map(|(key, session)| (session.used, *key)).collect();
            used.sort_unstable();
            for (_, key) in used.into_iter().take(more) {
                self.all.remove(&key);
            }
        }
    }

    /// Every session, to write all of them anew: each with its key, data, begin, last use and time without use
    pub fn each(&mut self) -> impl Iterator<Item = ([u8; 32], &T, u64, u64, u64)> {
        self.all.iter_mut().map(|(key, s)| {
            s.kept = s.used;
            (*key, &s.data, s.born, s.used, s.idle)
        })
    }

    /// A new session, always under a new token: one that a visitor brought is never taken over, so nobody can prepare it for them.
    /// `before` is the token that the visitor had, and its session ends.
    pub fn start(&mut self, before: Option<&str>, data: T, idle: u64, now: u64) -> Result<String, Trouble> {
        let token = token()?;
        if let Some(before) = before {
            self.end(before);
        }
        if self.all.len() >= self.most {
            self.all.retain(|_, session| !session.over(now));
        }
        if self.all.len() >= self.most {
            // A tenth at once: looking through all of them for each new one would keep the server busy.
            let mut used: Vec<u64> = self.all.values().map(|session| session.used).collect();
            let (_, cut, _) = used.select_nth_unstable(self.most / 10);
            let cut = *cut;
            let mut room = self.most / 10 + 1;
            let changes = &mut self.changes;
            self.all.retain(|key, session| {
                let goes = session.used <= cut && room > 0;
                room -= usize::from(goes);
                if let (true, Some(changes)) = (goes, changes.as_mut()) {
                    changes.push(Change::Ended { key: *key });
                }
                !goes
            });
        }
        let key = hash(token.as_bytes());
        if self.changes.is_some() {
            self.note(Change::Began { key, data: data.clone(), born: now, used: now, idle });
        }
        self.all.insert(key, Session { data, born: now, used: now, idle, kept: now });
        Ok(token)
    }

    /// What was kept for this token, if its session is not over. This counts as a use.
    pub fn get(&mut self, token: &str, now: u64) -> Option<T> {
        let key = hash(token.as_bytes());
        let session = self.all.get_mut(&key)?;
        if session.over(now) {
            self.all.remove(&key);
            self.note(Change::Ended { key });
            return None;
        }
        session.used = now;
        // Not at each use, which would write at each request. A tenth of the time that it may rest: what is restored ends a little sooner.
        let step = (session.idle / 10).clamp(1, 60 * 60);
        let tell = self.changes.is_some() && now.saturating_sub(session.kept) >= step;
        if tell {
            session.kept = now;
        }
        let data = session.data.clone();
        if tell {
            self.note(Change::Used { key, used: now });
        }
        Some(data)
    }

    /// Ends the session of this token. Was there one?
    pub fn end(&mut self, token: &str) -> bool {
        let key = hash(token.as_bytes());
        let was = self.all.remove(&key).is_some();
        if was {
            self.note(Change::Ended { key });
        }
        was
    }
}
