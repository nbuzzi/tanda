//! How often something may be done: sign in with one name, ask for a mail, call an API with one key.
use std::collections::HashMap;

/// So many keys are kept. Visitors choose them, so there has to be an end.
const MOST: usize = 100_000;

struct Bucket {
    /// How many are left, as parts of one
    left: f64,
    seen: f64,
    /// Seconds until it is full again
    full: f64,
}

/// A bucket for each key: it holds `times`, and fills up again evenly over `seconds`.
pub struct Limits {
    all: HashMap<String, Bucket>,
    most: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { all: HashMap::new(), most: MOST }
    }
}

impl Limits {
    #[cfg(test)]
    pub(crate) fn with_most(most: usize) -> Limits {
        Limits { most, ..Limits::default() }
    }

    /// May this be done once more? A no does not count as a try. `now` is a clock that never goes back.
    pub fn take(&mut self, key: &str, times: u32, seconds: f64, now: f64) -> bool {
        let times = f64::from(times);
        if !self.all.contains_key(key) && self.all.len() >= self.most {
            self.all.retain(|_, bucket| now - bucket.seen < bucket.full);
            if self.all.len() >= self.most {
                // Somebody sends many keys. To forget one would let them try again, so new ones wait.
                return false;
            }
        }
        let bucket = self.all.entry(key.to_string()).or_insert(Bucket { left: times, seen: now, full: seconds });
        bucket.left = (bucket.left + (now - bucket.seen).max(0.0) * times / seconds).min(times);
        bucket.seen = now;
        bucket.full = seconds;
        if bucket.left < 1.0 {
            return false;
        }
        bucket.left -= 1.0;
        true
    }
}
