//! From source text to `tanda_core::ast`. It accepts what agents write by habit from Rust and Python when it can only mean one thing, and
//! turns it into the plain form, so that no other part has to know about it.
//!
//! Codes: P001 something else was expected, P002 a bracket is not closed, P003 a text or comment is not closed, P004 a character or
//! escape that does not exist, P005 a number that does not fit, P006 nested too deep, P007 something of another language that does not
//! exist here, P008 a place that cannot be assigned, P009 a declaration or statement out of place, P010 a file of `use` that cannot be used,
//! P011 the markup of a view is wrong, or a value stands where it is not safe.
mod expr;
mod habits;
mod html;
mod lexer;
mod load;
mod parser;
mod types;

#[cfg(test)]
mod tests;

use tanda_core::{ast::Program, Diag, NoFiles, Sources};

pub use lexer::{blank, Labels};
pub use load::load;

/// Reads a program of one file; `load` reads one that uses others. The errors come in the order of the text, at most 10, and none of
/// them only follows from another one.
pub fn parse(source: &str) -> Result<Program, Vec<Diag>> {
    load(&mut Sources::new(source), &mut NoFiles)
}

const MAX_ERRORS: usize = 10;

fn sorted(mut errors: Vec<Diag>) -> Vec<Diag> {
    errors.sort_by_key(|e| e.span.start);
    errors.truncate(MAX_ERRORS);
    errors
}

fn line_start(source: &str, error: &Diag) -> usize {
    let at = (error.span.start as usize).min(source.len());
    source.as_bytes()[..at].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}
