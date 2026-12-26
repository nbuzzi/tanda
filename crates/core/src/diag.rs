//! Messages of the parser and the checker. Written for an agent: one line, the place, and the text that repairs it.

/// Byte offsets in the source, end not included. With several files, in all of them behind each other: `Sources`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start: start as u32, end: end as u32 }
    }
    pub fn to(self, other: Span) -> Span {
        Span { start: self.start.min(other.start), end: self.end.max(other.end) }
    }
    /// Line and column, both from 1. The column counts characters.
    pub fn place(self, source: &str) -> (usize, usize) {
        let mut at = (self.start as usize).min(source.len());
        while !source.is_char_boundary(at) {
            at -= 1;
        }
        let before = &source[..at];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        (line, column)
    }
}

/// Replaces `span` with `text`. An empty span inserts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub span: Span,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    /// `P...` for the parser, `C...` for the checker. Stable: tests and agents rely on it.
    pub code: &'static str,
    pub msg: String,
    pub span: Span,
    pub fix: Option<Fix>,
}

impl Diag {
    pub fn new(code: &'static str, span: Span, msg: impl Into<String>) -> Self {
        Diag { code, msg: msg.into(), span, fix: None }
    }
    pub fn fix(mut self, span: Span, text: impl Into<String>) -> Self {
        self.fix = Some(Fix { span, text: text.into() });
        self
    }
    /// `C020 3:14 Row has no field "sise", did you mean "size"? fix: size`
    pub fn render(&self, source: &str) -> String {
        self.shown(self.span.place(source))
    }
    pub(crate) fn shown(&self, (line, column): (usize, usize)) -> String {
        let mut out = format!("{} {line}:{column} {}", self.code, self.msg);
        if let Some(fix) = &self.fix {
            out.push_str(" fix: ");
            out.push_str(&fix.text);
        }
        out
    }
}

/// The closest name, when it is close enough to be a typing mistake. Nothing when another one is as close, or when `name` has a single
/// letter: then it could be any of them, and a repair would guess.
pub fn closest<'a>(name: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (name.chars().count() / 3).max(1);
    name.chars().nth(1)?;
    let (mut best, mut twice) = (None, false);
    for other in names.into_iter().filter(|other| *other != name) {
        let d = distance(&name.to_lowercase(), &other.to_lowercase());
        match best {
            Some((least, found)) if d == least => twice |= found != other,
            Some((least, _)) if d > least => {}
            _ if d <= limit => (best, twice) = (Some((d, other)), false),
            _ => {}
        }
    }
    best.filter(|_| !twice).map(|(_, other)| other)
}

/// Edits between two words. Two swapped neighbours count as one.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_typing_mistakes_only() {
        assert_eq!(closest("sise", ["name", "size"]), Some("size"));
        assert_eq!(closest("fliter", ["map", "filter"]), Some("filter"));
        assert_eq!(closest("owner", ["name", "size"]), None);
        assert_eq!(closest("", ["a"]), None);
    }

    #[test]
    fn does_not_guess_between_two() {
        assert_eq!(closest("cat", ["car", "cap"]), None);
        assert_eq!(closest("cat", ["car", "car"]), Some("car"));
        assert_eq!(closest("sizes", ["sixes", "size", "sizes2", "sized"]), None);
        assert_eq!(closest("fliter", ["flitters", "filter", "flute"]), Some("filter"));
        assert_eq!(closest("count", ["mount", "Count"]), Some("Count"));
        assert_eq!(closest("b", ["a", "row"]), None);
        assert_eq!(closest("ñ", ["n"]), None);
        assert_eq!(closest("xs", ["x"]), Some("x"));
    }

    #[test]
    fn places_count_characters() {
        let d = Diag::new("C020", Span::new(4, 5), "x").fix(Span::new(4, 5), "y");
        assert_eq!(d.render("a\nñb"), "C020 2:2 x fix: y");
    }
}
