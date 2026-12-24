//! A limit of time for what has none. The crate `tanda-window` has the same for its server.
use std::io::ErrorKind;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Does something that has no limit of its own on another thread, and waits only so long. The next one who wants the same goes on waiting
/// for that thread, so that a program that tries again and again does not fill the memory with them.
pub(crate) struct Tries<T>(Mutex<Vec<(String, Receiver<std::io::Result<T>>)>>);

impl<T: Send + 'static> Tries<T> {
    pub const fn new() -> Tries<T> {
        Tries(Mutex::new(vec![]))
    }

    pub fn in_time(&self, name: &str, time: Duration, work: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> std::io::Result<T> {
        let tries = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let old = {
            let mut tries = tries();
            // What came when nobody waited is too old to be used.
            tries.retain(|(_, wait)| matches!(wait.try_recv(), Err(TryRecvError::Empty)));
            tries.iter().position(|(what, _)| what == name).map(|i| tries.swap_remove(i).1)
        };
        let wait = match old {
            Some(wait) => wait,
            None => {
                let (done, wait) = std::sync::mpsc::channel();
                std::thread::Builder::new().spawn(move || done.send(work()))?;
                wait
            }
        };
        match wait.recv_timeout(time) {
            Ok(done) => done,
            Err(e) => {
                if e == RecvTimeoutError::Timeout {
                    tries().push((name.into(), wait));
                }
                Err(ErrorKind::TimedOut.into())
            }
        }
    }
}
