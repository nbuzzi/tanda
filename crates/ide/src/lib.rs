//! The engine of the IDE: what the screen may ask of the computer, and what is decided before anything is done.
//!
//! The contract is in `docs/ide-host.md`, and `protocol.json` has its names and numbers for Rust and for JavaScript.
//! A window that is written in Rust makes a [`Session`]; every other one starts `tanda ide-server`, which is [`serve`].
//!
//! | Module | Does |
//! |---|---|
//! | `protocol` | the calls, their errors and the limits |
//! | `session` | one window: the first message, the order of the checks, calls side by side, cancelling |
//! | `serve` | the same over an input and an output, and how it ends |
//! | `paths` | which names of files are accepted at all |
//! | `tokens` | the secrets that make a yes valid |
//! | `engine` | the real engine: which call does what, what is remembered, how everything ends |
//! | `disk`, `tree` | the open folder: what is really opened has to be in it; walking through it, and what Git ignores |
//! | `files`, `search`, `watch` | files, search, and what others change |
//! | `store` | what is kept outside of all folders: settings, trust, permissions, drafts |
//! | `runs`, `needs` | plan, run, test, undo; from what a program declares to what the person is asked |
//! | `apart` | a run of native code, in a process of its own |
//! | `terminal`, `language` | shells, and the language server |
//! | `agents` | what the agents of the person get: settings for them, and a look at what is open |
//! | `basic` | an engine that has only the texts, for tests and for a window that needs no more |
mod agents;
mod ai;
mod apart;
mod basic;
mod debug;
mod disk;
mod engine;
mod files;
mod language;
mod load;
mod needs;
pub mod paths;
pub mod protocol;
mod runs;
mod search;
mod serve;
mod session;
mod store;
mod terminal;
mod tokens;
mod tree;
mod watch;

pub use agents::window_of;
pub use apart::{run_apart, WORD as RUN_WORD};
pub use basic::Basic;
pub use engine::{keep_pipes, Local, Options};
pub use protocol::Fault;
pub use serve::serve;
pub use session::{Call, Engine, Events, Session};
pub use tokens::Tokens;

use std::sync::{Mutex, MutexGuard};

/// A panic somewhere else does not spoil what is behind the lock: every change of it is one step.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}
