//! Who is signed in, kept in the memory of the server. The browser gets a random number and nothing else.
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
}

impl<T: Clone> Default for Sessions<T> {
    fn default() -> Self {
        Sessions { all: HashMap::new(), most: MOST }
    }
}

impl<T: Clone> Sessions<T> {
    #[cfg(test)]
    pub(crate) fn with_most(most: usize) -> Sessions<T> {
        Sessions { most, ..Sessions::default() }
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
            self.all.retain(|_, session| {
                let goes = session.used <= cut && room > 0;
                room -= usize::from(goes);
                !goes
            });
        }
        self.all.insert(hash(token.as_bytes()), Session { data, born: now, used: now, idle });
        Ok(token)
    }

    /// What was kept for this token, if its session is not over. This counts as a use.
    pub fn get(&mut self, token: &str, now: u64) -> Option<T> {
        let key = hash(token.as_bytes());
        let session = self.all.get_mut(&key)?;
        if session.over(now) {
            self.all.remove(&key);
            return None;
        }
        session.used = now;
        Some(session.data.clone())
    }

    /// Ends the session of this token. Was there one?
    pub fn end(&mut self, token: &str) -> bool {
        self.all.remove(&hash(token.as_bytes())).is_some()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.all.len()
    }
}
