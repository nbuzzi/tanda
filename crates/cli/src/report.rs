//! What a run ends with, before it is written down for a reader. `crates/web` uses this file too, so it knows nothing of files and threads.
use tanda_core::{Change, Diag, Error, Span};

/// One error, ready to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub msg: String,
    /// Line and column, from 1
    pub place: Option<(usize, usize)>,
    /// The text of that line
    pub line: String,
    pub fix: Option<String>,
}

impl Problem {
    pub fn new(code: &'static str, msg: String, span: Option<Span>, fix: Option<String>, source: &str) -> Problem {
        let place = span.map(|s| s.place(source));
        let line = place.and_then(|(line, _)| source.split('\n').nth(line - 1)).unwrap_or("").trim_end_matches('\r').to_string();
        Problem { code, msg, place, line, fix }
    }
    pub fn error(error: Error, source: &str) -> Problem {
        Problem::new(error.code, error.msg, error.span, None, source)
    }
    pub fn diag(diag: Diag, source: &str) -> Problem {
        Problem::new(diag.code, diag.msg, Some(diag.span), diag.fix.map(|f| f.text), source)
    }
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    /// The parser or the checker refused it, and nothing ran.
    Refused(Vec<Problem>),
    Failed(Problem),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Failure {
        Failure::Failed(problem)
    }
}

/// What came out of a run. `T` is its value in the form that the reader asked for.
#[derive(Debug)]
pub struct Report<T> {
    pub printed: Vec<String>,
    /// Programs that were started, for an error: what they did is not taken back.
    pub ran: Vec<String>,
    pub end: Result<(T, Vec<Change>), Failure>,
}

impl<T> Report<T> {
    pub fn refused(failure: Failure) -> Self {
        Report { printed: vec![], ran: vec![], end: Err(failure) }
    }
    /// For an error in this program itself, a panic.
    pub fn broken(msg: String) -> Self {
        Report::refused(Problem::error(Error::new("R009", format!("error inside of tanda: {msg}")), "").into())
    }
}

/// One test of a program: its name, what it printed and its error.
pub struct Tested {
    pub name: String,
    pub printed: Vec<String>,
    pub problem: Option<Problem>,
}
