//! From source text to `tanda_core::ast`. It accepts what agents write by habit from Rust and Python when it can only mean one thing, and
//! turns it into the plain form, so that no other part has to know about it.
//!
//! Codes: P001 something else was expected, P002 a bracket is not closed, P003 a text or comment is not closed, P004 a character or
//! escape that does not exist, P005 a number that does not fit, P006 nested too deep, P007 something of another language that does not
//! exist here, P008 a place that cannot be assigned, P009 a declaration out of place.
mod expr;
mod format;
mod habits;
mod lexer;
mod parser;
mod types;
pub mod walk;

#[cfg(test)]
mod tests;

pub use format::format;
use tanda_core::{ast::Program, Diag};

/// Reads a program. The errors come in the order of the text, at most 10, and none of them only follows from another one.
pub fn parse(source: &str) -> Result<Program, Vec<Diag>> {
    read(source).map(|(program, _)| program)
}

/// The tree, and the parser with its tokens and what it noted about them
fn read(source: &str) -> Result<(Program, parser::Parser<'_>), Vec<Diag>> {
    let lexed = lexer::lex(source);
    let mut errors = lexed.errors.clone();
    if !lexed.open_text {
        let bad: Vec<usize> = errors.iter().map(|e| line_start(source, e)).collect();
        let mut parser = parser::Parser::new(source, lexed);
        match parser.program() {
            Ok(program) if errors.is_empty() => return Ok((program, parser)),
            Ok(_) => {}
            // What the parser says about a line with a bad character is most likely about that character.
            Err(found) => errors.extend(found.into_iter().filter(|e| !bad.contains(&line_start(source, e)))),
        }
    }
    errors.sort_by_key(|e| e.span.start);
    errors.truncate(MAX_ERRORS);
    Err(errors)
}

const MAX_ERRORS: usize = 10;

fn line_start(source: &str, error: &Diag) -> usize {
    let at = (error.span.start as usize).min(source.len());
    source.as_bytes()[..at].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}
