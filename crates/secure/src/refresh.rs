//! Tokens that get a new token (RFC 9700, 4.14): each one works once. When one comes back that was used before, somebody has a copy, and
//! nobody knows who of the two is the thief. So all of that sign-in ends.
use crate::{hash, token, Trouble, LONGEST};
use std::collections::HashMap;

/// So many sign-ins are kept. Then the one that was not used for the longest time goes.
const MOST: usize = 100_000;
/// An app that asks twice at the same moment is no thief: within these seconds the token before is refused and nothing ends.
const SAME_MOMENT: u64 = 10;
/// So many used tokens of one sign-in are remembered.
const USED: usize = 64;

struct Family<T> {
    data: T,
    born: u64,
    changed: u64,
    seconds: u64,
    now: [u8; 32],
    used: Vec<[u8; 32]>,
}

/// The sign-ins of one server. Only hashes of tokens are kept.
pub struct Refresh<T> {
    all: HashMap<u64, Family<T>>,
    tokens: HashMap<[u8; 32], u64>,
    next: u64,
    most: usize,
}

impl<T> Default for Refresh<T> {
    fn default() -> Self {
        Refresh { all: HashMap::new(), tokens: HashMap::new(), next: 0, most: MOST }
    }
}

impl<T: Clone> Refresh<T> {
    #[cfg(test)]
    pub(crate) fn with_most(most: usize) -> Refresh<T> {
        Refresh { most, ..Refresh::default() }
    }

    /// The first token of a sign-in. Each token counts for so many seconds.
    pub fn start(&mut self, data: T, seconds: u64, now: u64) -> Result<String, Trouble> {
        let first = token()?;
        if self.all.len() >= self.most {
            let over: Vec<u64> = self.all.iter().filter(|(_, family)| family.over(now)).map(|(id, _)| *id).collect();
            over.into_iter().for_each(|id| self.forget(id));
        }
        if self.all.len() >= self.most {
            let mut old: Vec<(u64, u64)> = self.all.iter().map(|(id, family)| (family.changed, *id)).collect();
            old.sort_unstable();
            old.truncate(self.most / 10 + 1);
            old.into_iter().for_each(|(_, id)| self.forget(id));
        }
        let id = self.next;
        self.next += 1;
        let key = hash(first.as_bytes());
        self.tokens.insert(key, id);
        self.all.insert(id, Family { data, born: now, changed: now, seconds, now: key, used: vec![] });
        Ok(first)
    }

    /// The next token and what was kept, when this one is the last of its sign-in and still counts.
    pub fn next(&mut self, old: &str, now: u64) -> Result<Option<(String, T)>, Trouble> {
        let key = hash(old.as_bytes());
        let Some(&id) = self.tokens.get(&key) else { return Ok(None) };
        let Some(family) = self.all.get_mut(&id) else { return Ok(None) };
        if family.now != key {
            let just = family.used.last() == Some(&key) && now.saturating_sub(family.changed) < SAME_MOMENT;
            if !just {
                self.forget(id);
            }
            return Ok(None);
        }
        if family.over(now) {
            self.forget(id);
            return Ok(None);
        }
        let new = token()?;
        family.used.push(std::mem::replace(&mut family.now, hash(new.as_bytes())));
        family.changed = now;
        let dropped = (family.used.len() > USED).then(|| family.used.remove(0));
        self.tokens.insert(family.now, id);
        let data = family.data.clone();
        if let Some(dropped) = dropped {
            self.tokens.remove(&dropped);
        }
        Ok(Some((new, data)))
    }

    /// Ends the sign-in that this token belongs to, also when it is an old one. Was there one?
    pub fn end(&mut self, token: &str) -> bool {
        let id = self.tokens.get(&hash(token.as_bytes())).copied();
        id.is_some_and(|id| {
            self.forget(id);
            true
        })
    }

    fn forget(&mut self, id: u64) {
        if let Some(family) = self.all.remove(&id) {
            self.tokens.remove(&family.now);
            for used in &family.used {
                self.tokens.remove(used);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn sizes(&self) -> (usize, usize) {
        (self.all.len(), self.tokens.len())
    }
}

impl<T> Family<T> {
    fn over(&self, now: u64) -> bool {
        now.saturating_sub(self.changed) >= self.seconds || now.saturating_sub(self.born) >= LONGEST
    }
}
