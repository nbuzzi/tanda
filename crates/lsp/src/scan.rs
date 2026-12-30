//! A rough cut of a text into words, signs, texts and comments. The parser refuses a broken program as a whole; this never refuses
//! anything, so it says where the cursor is while a line is being written.
use tanda_syntax::{blank, Labels};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Word,
    Number,
    Sign,
    /// A part of a text: what stands between its quotes and its holes
    Text,
    Comment,
}

#[derive(Debug, Clone, Copy)]
pub struct Bit {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    /// It begins after a hole, so its first place is already inside of it.
    after_hole: bool,
    /// It goes on up to and including `end`: a line comment, a text before a hole, a text without its last quote.
    pub open: bool,
}

impl Bit {
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

pub fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub fn scan(src: &str) -> Vec<Bit> {
    let mut s = Scan { src, bytes: src.as_bytes(), labels: Labels::default(), at: 0, bits: vec![], holes: 0 };
    while s.at < s.bytes.len() {
        s.code(false);
    }
    s.bits
}

const SIGNS: &[&[u8]] = &[b"..=", b"::", b"->", b"=>", b"||", b"&&", b"..", b"==", b"!=", b"<=", b">="];
/// Deeper than the parser reads
const MAX_HOLES: usize = 100;

struct Scan<'a> {
    src: &'a str,
    bytes: &'a [u8],
    labels: Labels,
    at: usize,
    bits: Vec<Bit>,
    holes: usize,
}

impl Scan<'_> {
    fn byte(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn push(&mut self, kind: Kind, start: usize, after_hole: bool, open: bool) {
        self.bits.push(Bit { kind, start, end: self.at, after_hole, open });
    }

    /// The plain code up to the end, or up to the `}` that closes a hole.
    fn code(&mut self, hole: bool) {
        let mut braces = 0usize;
        while self.at < self.bytes.len() {
            let (start, b) = (self.at, self.byte(0));
            match b {
                b' ' | b'\t' | b'\r' | b'\n' => self.at += 1,
                128.. if blank(&self.src[self.at..]) > 0 => self.at += blank(&self.src[self.at..]),
                b'/' if self.byte(1) == b'/' => self.line(),
                b'#' => self.line(),
                b'/' if self.byte(1) == b'*' => self.comment(),
                b'0'..=b'9' => {
                    while word_byte(self.byte(0)) || (self.byte(0) == b'.' && self.byte(1).is_ascii_digit()) {
                        self.at += 1;
                    }
                    self.push(Kind::Number, start, false, false);
                }
                b'"' => self.text(start, false, false),
                b'\'' => {
                    let leaves = self.bits.last().is_some_and(|b| matches!(b.text(self.src), "break" | "continue"));
                    let mark = self.bits.last().is_some_and(|p| p.end == start && matches!(self.bytes[p.start], b'&'));
                    if mark {
                        self.at += 1
                    } else if let Some(end) = self.labels.end(self.src, start, leaves) {
                        self.at = end;
                        self.push(Kind::Word, start, false, false);
                    } else {
                        self.text(start, false, false)
                    }
                }
                _ if word_byte(b) || b >= 128 => {
                    let rest = &self.src[start..];
                    let ends = |(i, c): &(usize, char)| if c.is_ascii() { !word_byte(*c as u8) } else { blank(&rest[*i..]) > 0 };
                    self.at += rest.char_indices().find(ends).map_or(rest.len(), |(i, _)| i);
                    let word = &self.bytes[start..self.at];
                    let quote = matches!(self.byte(0), b'"' | b'\'');
                    let hashes = self.bytes[self.at..].iter().take_while(|b| **b == b'#').count();
                    let raw = word == b"r" && hashes > 0 && matches!(self.byte(hashes), b'"' | b'\'');
                    if raw || (quote && matches!(word, b"r" | b"f" | b"rf" | b"fr")) {
                        let (holes, raw) = (word.contains(&b'f'), word.contains(&b'r'));
                        self.text(start, holes, raw);
                    } else {
                        self.push(Kind::Word, start, false, false);
                    }
                }
                _ => {
                    if hole && b == b'}' && braces == 0 {
                        return;
                    }
                    braces = if b == b'{' { braces + 1 } else { braces.saturating_sub(usize::from(b == b'}')) };
                    let sign = SIGNS.iter().find(|s| self.bytes[start..].starts_with(s));
                    self.at += sign.map_or(1, |s| s.len());
                    self.push(Kind::Sign, start, false, false);
                }
            }
        }
    }

    fn line(&mut self) {
        let start = self.at;
        while self.at < self.bytes.len() && self.byte(0) != b'\n' {
            self.at += 1;
        }
        self.push(Kind::Comment, start, false, true);
    }

    fn comment(&mut self) {
        let (start, mut depth) = (self.at, 0);
        while self.at < self.bytes.len() {
            let step = match (self.byte(0), self.byte(1)) {
                (b'/', b'*') => 1,
                (b'*', b'/') => -1,
                _ => {
                    self.at += 1;
                    continue;
                }
            };
            depth += step;
            self.at += 2;
            if depth == 0 {
                return self.push(Kind::Comment, start, false, false);
            }
        }
        self.at = self.bytes.len();
        self.push(Kind::Comment, start, false, true);
    }

    fn text(&mut self, start: usize, holes: bool, raw: bool) {
        let hashes = self.bytes[self.at..].iter().take_while(|b| **b == b'#').count();
        self.at += hashes;
        let quote = self.byte(0);
        let triple = hashes == 0 && self.byte(1) == quote && self.byte(2) == quote;
        self.at += if triple { 3 } else { 1 };
        let (mut from, mut after_hole) = (start, false);
        while self.at < self.bytes.len() {
            let b = self.byte(0);
            if b == b'\\' && !raw && !triple {
                self.at = (self.at + 2).min(self.bytes.len());
            } else if b == quote {
                let count = self.bytes[self.at..].iter().take_while(|b| **b == quote).count();
                if triple && count < 3 {
                    self.at += count;
                    continue;
                }
                self.at += if triple { count } else { 1 };
                if self.bytes[self.at..].iter().take(hashes).filter(|b| **b == b'#').count() == hashes {
                    self.at += hashes;
                    return self.push(Kind::Text, from, after_hole, false);
                }
            } else if b == b'\n' && quote == b'\'' && !triple && hashes == 0 {
                return self.push(Kind::Text, from, after_hole, true);
            } else if holes && b == b'{' && self.byte(1) == b'{' {
                self.at += 2;
            } else if holes && b == b'{' && self.holes < MAX_HOLES {
                self.push(Kind::Text, from, after_hole, true);
                self.at += 1;
                self.push(Kind::Sign, self.at - 1, false, false);
                self.holes += 1;
                self.code(true);
                self.holes -= 1;
                if self.at >= self.bytes.len() {
                    return;
                }
                self.at += 1;
                self.push(Kind::Sign, self.at - 1, false, false);
                (from, after_hole) = (self.at, true);
            } else {
                self.at += 1;
            }
        }
        self.at = self.bytes.len();
        self.push(Kind::Text, from, after_hole, true);
    }
}

/// The text or comment that the place between two characters is in
pub fn inside(bits: &[Bit], at: usize) -> Option<Bit> {
    let hit = |b: &&Bit| {
        let begins = b.start < at || (b.after_hole && b.start == at);
        let ends = at < b.end || (b.open && at == b.end);
        begins && ends && matches!(b.kind, Kind::Text | Kind::Comment)
    };
    let from = bits.partition_point(|b| b.end < at);
    bits[from..].iter().take_while(|b| b.start <= at).find(hit).copied()
}

/// The word at a place, also when the place is right behind it. Empty when there is none.
pub fn word_at(src: &str, at: usize) -> (usize, usize) {
    let bytes = src.as_bytes();
    let start = bytes[..at].iter().rposition(|b| !word_byte(*b)).map_or(0, |i| i + 1);
    let end = at + bytes[at..].iter().take_while(|b| word_byte(**b)).count();
    (start, end)
}

/// The position of the last bit that is code and begins before `at`
pub fn before(bits: &[Bit], at: usize) -> Option<usize> {
    let end = bits.partition_point(|b| b.start < at);
    bits[..end].iter().rposition(|b| b.kind != Kind::Comment)
}

/// Does this place stand between the braces of a `struct`, among its fields?
pub fn in_struct(src: &str, bits: &[Bit], at: usize) -> bool {
    let mut depth = 0usize;
    let end = bits.partition_point(|b| b.start < at);
    let mut signs = bits[..end].iter().enumerate().rev().filter(|(_, b)| b.kind == Kind::Sign);
    let open = signs.find(|(_, b)| match b.text(src) {
        ")" | "]" | "}" => {
            depth += 1;
            false
        }
        "(" | "[" | "{" if depth > 0 => {
            depth -= 1;
            false
        }
        text => matches!(text, "(" | "[" | "{"),
    });
    let Some((open, bit)) = open else { return false };
    let head = bits[..open].iter().rev().map(|b| b.text(src));
    bit.text(src) == "{" && head.take_while(|text| !matches!(*text, ";" | "{" | "}")).any(|text| text == "struct")
}

/// The bracket that closes the one at `open`, or the last bit
pub fn closing(src: &str, bits: &[Bit], open: usize) -> usize {
    let mut depth = 0usize;
    for (i, b) in bits.iter().enumerate().skip(open) {
        if b.kind == Kind::Sign {
            match b.text(src) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return i;
                    }
                }
                _ => {}
            }
        }
    }
    bits.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(src: &str) -> Vec<&str> {
        scan(src).iter().map(|b| b.text(src)).collect()
    }

    #[test]
    fn cuts_holes_out_of_texts() {
        assert_eq!(cut(r#"f"a{x.y("}")}b" + 'c'"#), ["f\"a", "{", "x", ".", "y", "(", "\"}\"", ")", "}", "b\"", "+", "'c'"]);
        assert_eq!(cut("r#\"a\"b\"# 1.5 1..2 a::b"), ["r#\"a\"b\"#", "1.5", "1", "..", "2", "a", "::", "b"]);
        assert_eq!(cut("/* a /* b */ */ x // y\nz"), ["/* a /* b */ */", "x", "// y", "z"]);
        assert_eq!(cut("'a: for c in ['x'] { break 'a; }"), ["'a", ":", "for", "c", "in", "[", "'x'", "]", "{", "break", "'a", ";", "}"]);
        assert_eq!(cut("'a : loop { break\u{a0}'a }"), ["'a", ":", "loop", "{", "break", "'a", "}"]);
        assert_eq!(cut("['a: for b'\u{a0}, 'c']"), ["[", "'a: for b'", ",", "'c'", "]"]);
        assert_eq!(cut("['a: for b', 'c']"), ["[", "'a: for b'", ",", "'c'", "]"]);
    }

    #[test]
    fn knows_what_is_inside_of_a_text() {
        let src = "f\"a{b}c\" // d\ne \"f";
        let bits = scan(src);
        let at = |what: &str| inside(&bits, src.find(what).unwrap()).is_some();
        assert!(at("a") && at("{") && at("c") && at("d\n") && !at("b") && !at("e "));
        assert!(!at(" //") && inside(&bits, src.len()).is_some() && inside(&bits, 0).is_none());
        assert!(inside(&bits, src.find("\ne").unwrap()).is_some());
    }

    #[test]
    fn never_fails() {
        for src in ["", "\"", "f\"{", "f\"{\"", "'", "/*", "r#", "é", "f'''{{", "\\", "f\"{f\"{f\"{", "&'a"] {
            let bits = scan(src);
            for at in (0..=src.len()).filter(|i| src.is_char_boundary(*i)) {
                inside(&bits, at);
                word_at(src, at);
            }
            assert!(bits.iter().all(|b| b.start <= b.end && src.is_char_boundary(b.end)), "{src}");
        }
    }
}
