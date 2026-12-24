//! The language server of Tanda: what an editor asks about a program while somebody writes it, over the Language Server Protocol 3.17.
//!
//! `tanda lsp` calls [`serve`] with stdin and stdout. The server keeps the open files in memory and nothing else: it reads no file,
//! starts no program and uses no network.
//!
//! | Module | Does |
//! |---|---|
//! | `server`, `rpc`, `lines` | the protocol, its messages, its positions |
//! | `doc` | one open file: messages, definitions, uses, renaming, outline |
//! | `mend` | reads a program that is not finished |
//! | `types` | types, also when the checker refuses the program |
//! | `names` | which name means what |
//! | `complete`, `help`, `show` | completion; hover and signatures; types as text |
//! | `view` | colours, types after names, folding, the formatted text |
//! | `scan` | words and signs of a broken text |
mod complete;
mod doc;
mod help;
mod lines;
mod mend;
mod names;
mod rpc;
mod scan;
mod server;
mod show;
mod types;
mod view;

pub use server::serve;
