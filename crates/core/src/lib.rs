//! What every part of the language shares. It has no logic of its own beyond small helpers.
pub mod ast;
pub mod builtins;
pub mod clock;
pub mod diag;
pub mod foreign;
pub mod hir;
pub mod host;
pub mod made_code;
pub mod memory;
pub mod net;
pub mod open;
pub mod rules;
pub mod sources;
pub mod sql;
pub mod types;
pub mod value;
pub mod window;

pub use diag::{closest, Diag, Fix, Span};
pub use foreign::{CType, Extern};
pub use host::{Change, Effect, Error, Host, Need, Watched};
pub use sources::{Files, Found, Lost, NoFiles, Sources};
pub use types::Type;
pub use value::Value;
