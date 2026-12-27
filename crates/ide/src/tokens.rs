//! A question to the user has a secret. It goes to the window together with the question and nowhere else, and only an answer that brings it
//! back counts. So whoever talks to the engine in another way, as an agent does, can cause a question and cannot answer it.
use crate::protocol::Fault;
use std::sync::Mutex;

/// Questions that are open at the same time. The oldest one stops being valid when there are more.
const MOST: usize = 16;

/// `T` is what exactly was asked. It comes back with the right token, and never from the answer.
pub struct Tokens<T>(Mutex<Vec<(String, T)>>);

impl<T> Default for Tokens<T> {
    fn default() -> Self {
        Tokens(Mutex::default())
    }
}

impl<T> Tokens<T> {
    /// 256 bits from the system, as hexadecimal digits.
    pub fn give(&self, asked: T) -> Result<String, Fault> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|e| Fault::new("E_IO", format!("the system has no random numbers: {e}")))?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut open = self.open();
        if open.len() == MOST {
            open.remove(0);
        }
        open.push((token.clone(), asked));
        Ok(token)
    }

    /// Works once for each token.
    pub fn take(&self, token: &str) -> Result<T, Fault> {
        let mut open = self.open();
        // All of them are compared to their end, so that the time says nothing.
        let same = |ours: &str| ours.len() == token.len() && ours.bytes().zip(token.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0;
        let found = open.iter().enumerate().filter(|(_, (ours, _))| same(ours)).map(|(at, _)| at).last();
        found.map(|at| open.remove(at).1).ok_or_else(|| Fault::new("E_TOKEN", "this is not the answer to an open question"))
    }

    /// Ends all open questions: the folder was closed, or it is not trusted any more.
    pub fn clear(&self) {
        self.open().clear();
    }

    fn open(&self) -> std::sync::MutexGuard<'_, Vec<(String, T)>> {
        self.0.lock().unwrap_or_else(|broken| broken.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_works_once_and_for_what_was_asked() {
        let tokens = Tokens::default();
        let (a, b) = (tokens.give("a").unwrap(), tokens.give("b").unwrap());
        assert_eq!((a.len(), a == b), (64, false));
        for wrong in ["", "x", &a[..63], &"0".repeat(64)] {
            assert_eq!(tokens.take(wrong).unwrap_err().code, "E_TOKEN");
        }
        assert_eq!(tokens.take(&b), Ok("b"));
        assert_eq!(tokens.take(&b).unwrap_err().code, "E_TOKEN");
        assert_eq!(tokens.take(&a), Ok("a"));
        let old = tokens.give("old").unwrap();
        tokens.clear();
        assert!(tokens.take(&old).is_err());
    }

    #[test]
    fn old_questions_make_room() {
        let tokens = Tokens::default();
        let first = tokens.give(0).unwrap();
        let rest: Vec<_> = (1..=MOST).map(|n| tokens.give(n).unwrap()).collect();
        assert!(tokens.take(&first).is_err());
        assert!(rest.iter().enumerate().all(|(i, t)| tokens.take(t) == Ok(i + 1)));
    }
}
