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
//! | `basic` | an engine that has only the texts, until the rest is built |
mod basic;
pub mod paths;
pub mod protocol;
mod serve;
mod session;
mod tokens;

pub use basic::Basic;
pub use protocol::Fault;
pub use serve::serve;
pub use session::{Call, Engine, Events, Session};
pub use tokens::Tokens;
