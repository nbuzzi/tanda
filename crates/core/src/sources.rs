//! The texts of one program: its own file, and the files that it takes in with `use "lib/a.tanda";`. They lie behind each other in one
//! space of offsets, so a `Span` stays two numbers. Which file it belongs to is looked up here, when a message is made.
//!
//! Nothing in the language opens a file. Whoever loads a program has something that finds them: `Files`.
use crate::{Diag, Span};
use std::borrow::Cow;
use std::ops::Range;

/// All files of a program together, in bytes. The places in them stay below 2^31.
const MOST: usize = (1 << 31) - 1;

/// Where the files of `use` come from. A function from a path to its text is enough; `None` means that there is no such file.
pub trait Files {
    /// Where the program itself lies, in the form of the paths that `find` gets. "" when it has no file: then its paths begin at the
    /// project. An error says why it can use no files. It is only asked when the program uses one.
    fn main(&mut self) -> Result<String, String> {
        Ok(String::new())
    }
    /// The path begins at the project, is written with `/`, and has no `.` or `..` in it.
    fn find(&mut self, path: &str) -> Result<Found, Lost>;
}

impl<F: FnMut(&str) -> Option<String>> Files for F {
    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        self(path).map(|text| Found { name: path.into(), text }).ok_or(Lost::Missing(None))
    }
}

/// For who has only the text of the program
pub struct NoFiles;

impl Files for NoFiles {
    fn find(&mut self, _: &str) -> Result<Found, Lost> {
        Err(Lost::Because("there are no other files here".into()))
    }
}

pub struct Found {
    /// The path from the project. Two paths to the same file have the same name, so that it is there once.
    pub name: String,
    pub text: String,
}

pub enum Lost {
    /// Perhaps with the path from the project that was probably meant
    Missing(Option<String>),
    Because(String),
}

struct File {
    name: String,
    base: usize,
    /// The `use` that brought it, which may stand in another file that is used
    from: Span,
}

pub struct Sources<'a> {
    text: Cow<'a, str>,
    /// The first one is the program itself, whose places are those in its own text.
    files: Vec<File>,
}

impl<'a> Sources<'a> {
    pub fn new(text: impl Into<Cow<'a, str>>) -> Self {
        Sources { text: text.into(), files: vec![File { name: String::new(), base: 0, from: Span::default() }] }
    }

    /// The same texts, on their own: for a thread that lives longer than what they came from.
    pub fn owned(self) -> Sources<'static> {
        Sources { text: Cow::Owned(self.text.into_owned()), files: self.files }
    }

    /// All texts, with a line break between two of them. A `Span` is a place in this.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text of the program itself
    pub fn main(&self) -> &str {
        &self.text[self.range(0)]
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    /// "" for a program without a file
    pub fn name(&self, file: usize) -> &str {
        &self.files[file].name
    }

    pub fn range(&self, file: usize) -> Range<usize> {
        self.files[file].base..self.files.get(file + 1).map_or(self.text.len(), |next| next.base - 1)
    }

    /// Takes away the files that were added, and gives the program its name.
    pub fn restart(&mut self, name: String) {
        let end = self.range(0).end;
        self.files.truncate(1);
        self.files[0].name = name;
        if end < self.text.len() {
            self.text.to_mut().truncate(end);
        }
    }

    /// False when all of them together are too large.
    pub fn add(&mut self, name: String, text: &str, from: Span) -> bool {
        let base = self.text.len() + 1;
        if base + text.len() > MOST {
            return false;
        }
        let all = self.text.to_mut();
        all.push('\n');
        all.push_str(text);
        self.files.push(File { name, base, from });
        true
    }

    fn file(&self, span: Span) -> usize {
        self.files.partition_point(|f| f.base <= span.start as usize).max(1) - 1
    }

    /// The name of the file, when it is not the program itself
    pub fn other(&self, span: Span) -> Option<&str> {
        Some(self.file(span)).filter(|file| *file > 0).map(|file| self.name(file))
    }

    pub fn same_file(&self, a: Span, b: Span) -> bool {
        self.file(a) == self.file(b)
    }

    /// The place in the program itself: this one, or the `use` through which the other file came in.
    pub fn entry(&self, mut span: Span) -> Span {
        // A file is behind the one that brought it, so this ends.
        while let file @ 1.. = self.file(span) {
            span = self.files[file].from;
        }
        span
    }

    /// Line and column in its own file, both from 1
    pub fn place(&self, span: Span) -> (usize, usize) {
        let range = self.range(self.file(span));
        let start = (span.start as usize).saturating_sub(range.start);
        Span::new(start, start).place(&self.text[range])
    }

    /// The text of the line in which it begins
    pub fn line(&self, span: Span) -> &str {
        let own = &self.text[self.range(self.file(span))];
        own.split('\n').nth(self.place(span).0 - 1).unwrap_or("").trim_end_matches('\r')
    }

    /// One line, as `Diag::render`. A message about another file begins with its name.
    pub fn render(&self, diag: &Diag) -> String {
        let name = self.other(diag.span).map(|name| format!("{name}: ")).unwrap_or_default();
        name + &diag.shown(self.place(diag.span))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_has_its_file() {
        let mut all = Sources::new("ab\nc");
        assert!(all.add("x".into(), "", Span::new(1, 2)));
        assert!(all.add("lib/y".into(), "ñ\r\nñz", Span::new(5, 5)));
        assert_eq!(all.text(), "ab\nc\n\nñ\r\nñz");
        let at = |start: usize| (all.other(Span::new(start, start)), all.place(Span::new(start, start)));
        assert_eq!([at(0), at(3), at(4)], [(None, (1, 1)), (None, (2, 1)), (None, (2, 2))]);
        assert_eq!(at(5), (Some("x"), (1, 1)));
        assert_eq!([at(6), at(12), at(13)], [(Some("lib/y"), (1, 1)), (Some("lib/y"), (2, 2)), (Some("lib/y"), (2, 3))]);
        assert_eq!((all.line(Span::new(6, 6)), all.line(Span::new(12, 13)), all.line(Span::new(3, 3))), ("ñ", "ñz", "c"));
        assert_eq!(all.entry(Span::new(12, 13)), Span::new(1, 2));
        assert_eq!(all.entry(Span::new(3, 4)), Span::new(3, 4));
        assert_eq!(all.render(&Diag::new("C010", Span::new(12, 13), "no z").fix(Span::new(12, 13), "y")), "lib/y: C010 2:2 no z fix: y");
        assert_eq!(all.render(&Diag::new("C010", Span::new(3, 4), "no c")), "C010 2:1 no c");
        all.restart("m".into());
        assert_eq!((all.text(), all.main(), all.count(), all.name(0)), ("ab\nc", "ab\nc", 1, "m"));
    }

    #[test]
    fn a_place_behind_the_end_is_the_end() {
        assert_eq!(Sources::new("ab").place(Span::new(9, 9)), (1, 3));
        assert_eq!(Sources::new("ab").line(Span::new(9, 9)), "ab");
    }
}
