//! Places in a text. LSP counts lines from 0 and columns in units of UTF-16; everything else here counts bytes.
use serde_json::{json, Value};
use tanda_core::Span;

pub struct Lines {
    /// Where each line begins
    starts: Vec<usize>,
}

impl Lines {
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        for (i, b) in bytes.iter().enumerate() {
            // A line ends with \n, \r\n or \r.
            if *b == b'\n' || (*b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                starts.push(i + 1);
            }
        }
        Lines { starts }
    }

    pub fn line_of(&self, at: usize) -> usize {
        self.starts.partition_point(|s| *s <= at) - 1
    }

    /// The line without its end
    pub fn range(&self, text: &str, line: usize) -> (usize, usize) {
        let start = self.starts.get(line).copied().unwrap_or(text.len());
        let end = self.starts.get(line + 1).copied().unwrap_or(text.len());
        (start, start + text[start..end].trim_end_matches(['\n', '\r']).len())
    }

    /// A place that is not there becomes the closest one before it.
    pub fn offset(&self, text: &str, line: u64, column: u64) -> usize {
        let line = usize::try_from(line).unwrap_or(usize::MAX);
        if line >= self.starts.len() {
            return text.len();
        }
        let (start, end) = self.range(text, line);
        let mut left = column;
        for (i, c) in text[start..end].char_indices() {
            let units = c.len_utf16() as u64;
            if left < units {
                return start + i;
            }
            left -= units;
        }
        end
    }

    pub fn position(&self, text: &str, at: usize) -> Value {
        let mut at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let line = self.line_of(at);
        let column: usize = text[self.starts[line]..at].chars().map(char::len_utf16).sum();
        json!({"line": line, "character": column})
    }

    pub fn span(&self, text: &str, span: Span) -> Value {
        let (start, end) = (span.start as usize, span.end.max(span.start) as usize);
        json!({"start": self.position(text, start), "end": self.position(text, end)})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_in_utf_16() {
        let text = "a\r\nñ😀b\rc\n";
        let lines = Lines::new(text);
        let b = text.find('b').unwrap();
        assert_eq!(lines.position(text, b), json!({"line": 1, "character": 3}));
        assert_eq!(lines.offset(text, 1, 3), b);
        // In the middle of a pair
        assert_eq!(lines.offset(text, 1, 2), text.find('😀').unwrap());
        assert_eq!(lines.offset(text, 1, 99), b + 1);
        assert_eq!(lines.offset(text, 2, 1), text.find('c').unwrap() + 1);
        assert_eq!(lines.offset(text, 99, 0), text.len());
        assert_eq!(lines.position(text, 999), json!({"line": 3, "character": 0}));
    }
}
