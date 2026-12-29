//! What a run ends with, before it is written down for a reader. `crates/playground` uses this file too, so it knows nothing of files and threads.
use tanda_core::{Change, Diag, Error, Sources, Span};

/// What stays after a run that failed or was stopped.
#[derive(Debug, Default, PartialEq)]
pub struct Stays {
    /// Programs that were started and libraries that were called
    pub ran: Vec<String>,
    /// What the program wrote with `save()`
    pub saved: Vec<Change>,
}

/// One error, ready to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub msg: String,
    /// The name of the file, when it is not the one of the program itself
    pub file: Option<String>,
    /// Line and column, from 1
    pub place: Option<(usize, usize)>,
    /// The text of that line
    pub line: String,
    pub fix: Option<String>,
}

impl Problem {
    fn new(code: &'static str, msg: String, span: Option<Span>, fix: Option<String>, sources: &Sources) -> Problem {
        let file = span.and_then(|s| sources.other(s)).map(String::from);
        let line = span.map_or("", |s| sources.line(s)).to_string();
        Problem { code, msg, file, place: span.map(|s| sources.place(s)), line, fix }
    }
    pub fn error(error: Error, sources: &Sources) -> Problem {
        Problem::new(error.code, error.msg, error.span, None, sources)
    }
    /// Without a program
    pub fn alone(error: Error) -> Problem {
        Problem::error(error, &Sources::new(""))
    }
    /// For the errors of several programs together
    fn of(&mut self, file: &str) {
        self.file.get_or_insert_with(|| file.into());
    }
    pub fn diag(diag: Diag, sources: &Sources) -> Problem {
        Problem::new(diag.code, diag.msg, Some(diag.span), diag.fix.map(|f| f.text), sources)
    }
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    /// The parser or the checker refused it, and nothing ran.
    Refused(Vec<Problem>),
    Failed(Box<Problem>),
}

impl Failure {
    /// The errors of the program itself get its name.
    pub fn of(&mut self, file: &str) {
        match self {
            Failure::Refused(all) => all.iter_mut().for_each(|p| p.of(file)),
            Failure::Failed(one) => one.of(file),
        }
    }
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Failure {
        Failure::Failed(Box::new(problem))
    }
}

/// What a run did, for who asked: names, and never contents, values, headers or bodies.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Trace {
    pub read: Vec<String>,
    pub wrote: Vec<String>,
    /// Programs that were started and libraries that were called
    pub ran: Vec<String>,
    /// Hosts with their ports
    pub reached: Vec<String>,
    pub env: Vec<String>,
    pub ms: u64,
}

/// What came out of a run. `T` is its value in the form that the reader asked for.
#[derive(Debug)]
pub struct Report<T> {
    pub printed: Vec<String>,
    /// There were lines, and they went out as they were printed.
    pub live: bool,
    /// For an error: what is not taken back.
    pub stays: Stays,
    /// Only when it was asked for, and the program was accepted
    pub trace: Option<Trace>,
    pub end: Result<(T, Vec<Change>), Failure>,
}

impl<T> Report<T> {
    pub fn refused(failure: Failure) -> Self {
        Report { printed: vec![], live: false, stays: Stays::default(), trace: None, end: Err(failure) }
    }
    /// For an error in this program itself, a panic.
    pub fn broken(msg: String) -> Self {
        Report::refused(Problem::alone(Error::new("R009", format!("error inside of tanda: {msg}"))).into())
    }
}

/// One test of a program: its name, what it printed and its error.
pub struct Tested {
    /// The file with the test, when several are tested
    pub file: Option<String>,
    pub name: String,
    pub printed: Vec<String>,
    pub problem: Option<Problem>,
}

impl Tested {
    pub fn of(&mut self, file: &str) {
        self.file = Some(file.into());
        if let Some(problem) = &mut self.problem {
            problem.of(file);
        }
    }
}
