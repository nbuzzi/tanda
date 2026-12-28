//! Text to tokens. The holes of an f-string are cut into tokens in place, so that their spans are right and nothing is read twice.
use crate::MAX_ERRORS;
use tanda_core::{Diag, Span};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Tok<'a> {
    Name(&'a str),
    /// A word of the language, an operator or a bracket
    Word(&'a str),
    Int(u64),
    Float(f64),
    /// A position in `Lexed::texts`
    Str(u32),
    /// `f"a{b:>3}c"` is Open, Text, Hole, the tokens of `b`, HoleEnd, Text, Close. Empty texts are there too.
    Open,
    Text(u32),
    Hole,
    HoleEnd(Option<&'a str>),
    Close,
    /// `'out` of a loop, without its quote
    Label(&'a str),
    /// `@` for annotations
    At,
    End,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Token<'a> {
    pub tok: Tok<'a>,
    pub span: Span,
    /// A line break stands before it
    pub nl: bool,
}

/// A text in single quotes that could be meant as the label of a loop
#[derive(Debug, Clone, Copy)]
pub(crate) struct Maybe {
    pub start: usize,
    /// After the name
    pub end: usize,
    /// After the text that it was read as, or the end of the line
    pub after: usize,
    /// It stands in a hole of a text.
    pub hole: bool,
}

pub(crate) struct Lexed<'a> {
    /// The last one is `End`.
    pub tokens: Vec<Token<'a>>,
    pub texts: Vec<String>,
    pub errors: Vec<Diag>,
    /// A text or comment is not closed, so the tokens after it mean nothing.
    pub open_text: bool,
    pub maybe: Vec<Maybe>,
}

const WORDS: &[&str] = &[
    "const", "struct", "enum", "fn", "let", "mut", "if", "else", "match", "while", "for", "in", "loop", "break", "continue", "return",
    "try", "assert", "true", "false",
];
/// Longer ones first
const SYMBOLS: &[&str] = &[
    "===", "!==", "..=", "...", "::", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "**", "..", "(", ")",
    "[", "]", "{", "}", "<", ">", "+", "-", "*", "/", "%", "=", "!", "&", "|", "?", ".", ",", ":", ";", "@",
];
/// What may follow a number as in Rust: `1u64`, `2.0f64`
const INT_ENDS: &[&str] = &["i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize"];
const ATTRIBUTES: &[&str] = &["derive", "allow", "warn", "deny", "cfg", "inline", "must_use", "test", "doc", "rustfmt", "tokio"];
const MAX_HOLES: usize = 100;

/// Reads the file that begins at `from` and goes to the end of `src`.
pub(crate) fn lex(src: &str, from: usize) -> Lexed<'_> {
    let mut lexer = Lexer::new(src, from);
    if src[from..].starts_with('\u{feff}') {
        lexer.at += 3;
    }
    loop {
        lexer.space();
        if lexer.stopped || lexer.at >= src.len() {
            return lexer.finish();
        }
        lexer.token();
    }
}

/// Reads the plain text that begins at `start` again as if it were an f-string, for `println!("{} {x}", y)`.
pub(crate) fn lex_holes(src: &str, start: usize) -> Lexed<'_> {
    let mut lexer = Lexer::new(src, start);
    let (raw, escaped) = (lexer.byte(0) == b'r', lexer.byte(0) == b'\\');
    lexer.at += usize::from(raw || escaped);
    lexer.text(start, true, raw, escaped);
    lexer.finish()
}

/// Where a piece of a program ends that stands in a file of views
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Until {
    /// `{value}` or `{value:format}`, from after the `{`
    Hole,
    /// The sign that ends it, outside of all brackets: the `{` of a block, `;` or `=>`
    Sign(&'static str),
    /// Brackets, from the opening one to the one that closes it
    Brackets,
}

pub(crate) struct Piece<'a> {
    /// The sign that ends it is there too, so that a message can name it.
    pub lexed: Lexed<'a>,
    pub format: Option<&'a str>,
    /// After that sign
    pub end: usize,
}

/// Reads the piece that begins at `from`. None when its end is not there.
pub(crate) fn lex_piece(src: &str, from: usize, until: Until) -> Option<Piece<'_>> {
    let mut lexer = Lexer::new(src, from);
    let (mut depth, mut format) = (0usize, None);
    loop {
        lexer.space();
        if lexer.stopped || lexer.at >= src.len() {
            return None;
        }
        if until == Until::Hole && depth == 0 && lexer.byte(0) == b':' && lexer.byte(1) != b':' {
            let start = lexer.at + 1;
            let len = src[start..].find(['}', '{', '\n'])?;
            lexer.at = start + len;
            format = Some(&src[start..start + len]);
            if lexer.byte(0) != b'}' {
                return None;
            }
        }
        lexer.token();
        let sign = match lexer.tokens.last() {
            Some(Token { tok: Tok::Word(sign), .. }) => *sign,
            _ => continue,
        };
        let ends = match until {
            Until::Hole => sign == "}" && depth == 0,
            Until::Sign(end) => sign == end && depth == 0,
            Until::Brackets => matches!(sign, ")" | "]" | "}") && depth == 1,
        };
        if ends {
            let end = lexer.at;
            return Some(Piece { lexed: lexer.finish(), format, end });
        }
        match sign {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
}

/// How long a space at the beginning of `rest` is. A line break is none. Copied text has special ones, such as U+00A0.
pub fn blank(rest: &str) -> usize {
    match rest.chars().next() {
        Some(' ' | '\t' | '\r') => 1,
        Some(c) if !c.is_ascii() && (c.is_whitespace() || c == '\u{feff}') => c.len_utf8(),
        _ => 0,
    }
}

/// What comes after the spaces
fn skip_blank(mut rest: &str) -> &str {
    loop {
        match blank(rest) {
            0 => return rest,
            n => rest = &rest[n..],
        }
    }
}

/// Finds the labels of loops, as in `'out: for`, `break 'out` and `continue 'out`. Whatever can be read as a text in single quotes is one.
#[derive(Default)]
pub struct Labels {
    /// Up to here the quotes of this line make sense as those of texts.
    texts_to: usize,
}

impl Labels {
    /// Where the label ends whose quote is at `at`. `leaves` says that it stands right after `break` or `continue`.
    pub fn end(&mut self, src: &str, at: usize, leaves: bool) -> Option<usize> {
        let bytes = src.as_bytes();
        let len = bytes[at + 1..].iter().take_while(|b| word_byte(**b)).count();
        let end = at + 1 + len;
        let rest = &src[end..];
        if len == 0 || bytes[at + 1].is_ascii_digit() || rest.starts_with('\'') {
            return None;
        }
        ((leaves || names_loop(rest, true)) && !self.text(src, at)).then_some(end)
    }

    /// Whether the line can go on like this when a text in single quotes begins here. After a text there is no other value.
    fn text(&mut self, src: &str, at: usize) -> bool {
        if at < self.texts_to {
            return true;
        }
        let line = &src.as_bytes()[at..];
        let ends = |i: usize| line.get(i).is_none_or(|b| *b == b'\n');
        // The place after the text that begins at `i`
        let after = |mut i: usize| {
            let quote = line[i];
            i += 1;
            while !ends(i) && line[i] != quote {
                i += if line[i] == b'\\' && !ends(i + 1) { 2 } else { 1 };
            }
            (!ends(i)).then_some(i + 1)
        };
        let goes_on = |word: &str| ["if", "and", "or", "in", "else", "as", "is", "requires", "ensures"].contains(&word);
        let mut i = 0;
        while !ends(i) {
            match line[i] {
                // A comment, or a text of another kind, which has other rules
                b'#' => break,
                b'/' if matches!(line.get(i + 1), Some(b'/' | b'*')) => break,
                b'\'' | b'"' if line[i..].starts_with(&[line[i]; 3]) => break,
                b'\'' | b'"' if i > 0 && word_byte(line[i - 1]) && !goes_on(word_before(line, i)) => match word_before(line, i) {
                    "f" | "r" | "fr" | "rf" => break,
                    // Values can begin right after these. After another word there is none.
                    "not" | "match" | "return" | "while" => match after(i) {
                        Some(end) => i = end,
                        None => return false,
                    },
                    _ => return false,
                },
                b'\\' => return false,
                b'"' => match after(i) {
                    Some(end) => i = end,
                    None => break,
                },
                b'\'' => {
                    let Some(end) = after(i) else { return false };
                    // After a quote, so it is the beginning of a character.
                    let rest = skip_blank(&src[at + end..]);
                    i = line.len() - rest.len();
                    let word = &rest[..rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len())];
                    if matches!(line.get(i), Some(b'\'' | b'"')) || !word.is_empty() && !goes_on(word) {
                        return false;
                    }
                    i += word.len();
                }
                _ => i += 1,
            }
        }
        self.texts_to = at + line.iter().position(|b| *b == b'\n').unwrap_or(line.len());
        true
    }
}

/// The word that ends at `end`
fn word_before(line: &[u8], end: usize) -> &str {
    let len = line[..end].iter().rev().take_while(|b| word_byte(**b)).count();
    std::str::from_utf8(&line[end - len..end]).unwrap_or("")
}

/// `: for` after the name of a label, and with `block` also `: {`
fn names_loop(rest: &str, block: bool) -> bool {
    let Some(mut rest) = skip_blank(rest).strip_prefix(':') else { return false };
    rest = skip_blank(rest);
    while let Some(next) = rest.strip_prefix('\n') {
        rest = skip_blank(next);
    }
    let word = &rest[..rest.bytes().take_while(|b| word_byte(*b)).count()];
    word == "for" || word == "while" || word == "loop" || block && rest.starts_with('{')
}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    at: usize,
    nl: bool,
    tokens: Vec<Token<'a>>,
    texts: Vec<String>,
    errors: Vec<Diag>,
    holes: usize,

    labels: Labels,
    maybe: Vec<Maybe>,
    /// Where a text begins whose end is followed by a letter: most likely its real end is missing.
    odd: Option<Span>,
    open_text: bool,
    /// The rest makes no sense any more.
    stopped: bool,
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, at: usize) -> Self {
        let (tokens, texts, errors) = (vec![], vec![], vec![]);
        let bytes = src.as_bytes();

        Lexer {
            src,
            bytes,
            at,
            nl: true,
            tokens,
            texts,
            errors,
            holes: 0,
            labels: Labels::default(),
            maybe: vec![],
            odd: None,
            open_text: false,
            stopped: false,
        }
    }

    fn finish(mut self) -> Lexed<'a> {
        self.at = self.src.len();
        self.push(Tok::End, self.at);
        Lexed { tokens: self.tokens, texts: self.texts, errors: self.errors, open_text: self.open_text, maybe: self.maybe }
    }

    fn byte(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn rest(&self) -> &'a str {
        &self.src[self.at..]
    }

    fn push(&mut self, tok: Tok<'a>, start: usize) {
        self.tokens.push(Token { tok, span: Span::new(start, self.at), nl: std::mem::take(&mut self.nl) });
    }

    fn keep(&mut self, text: String) -> u32 {
        self.texts.push(text);
        self.texts.len() as u32 - 1
    }

    fn error(&mut self, diag: Diag) {
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(diag);
        }
    }

    /// The rest of the file is inside of this, so what was said about it means nothing.
    fn unclosed(&mut self, span: Span, msg: impl Into<String>) {
        self.errors.retain(|e| e.span.start < span.start);
        self.open_text = true;
        self.stopped = true;
        self.error(Diag::new("P003", span, msg));
    }

    /// Skips spaces and comments.
    fn space(&mut self) {
        while let Some(&b) = self.bytes.get(self.at) {
            match b {
                b'\n' => {
                    self.nl = true;
                    self.at += 1;
                }
                b'/' if self.byte(1) == b'/' => self.line(),
                b'/' if self.byte(1) == b'*' => self.comment(),
                b'#' if !self.attribute() => self.line(),
                b'#' => {}
                _ => match blank(self.rest()) {
                    0 => return,
                    n => self.at += n,
                },
            }
        }
    }

    fn line(&mut self) {
        self.at += self.rest().find('\n').unwrap_or(self.rest().len());
    }

    fn comment(&mut self) {
        let (start, mut depth) = (self.at, 0);
        while self.at < self.bytes.len() {
            match (self.byte(0), self.byte(1)) {
                (b'/', b'*') => depth += 1,
                (b'*', b'/') => depth -= 1,
                (b, _) => {
                    self.nl |= b == b'\n';
                    self.at += 1;
                    continue;
                }
            }
            self.at += 2;
            if depth == 0 {
                return;
            }
        }
        self.unclosed(Span::new(start, start + 2), "this comment is not closed, expected `*/`");
    }

    /// Skips `#[derive(Debug)]`, which code by habit may follow on the same line. Anything else after `#` is a comment.
    fn attribute(&mut self) -> bool {
        let rest = self.rest();
        let Some(inner) = rest.strip_prefix("#[").or_else(|| rest.strip_prefix("#![")) else { return false };
        let word = inner.bytes().take_while(|b| word_byte(*b)).count();
        if !ATTRIBUTES.contains(&&inner[..word]) {
            return false;
        }
        let mut depth = 0;
        for (i, b) in rest.bytes().take(1000).enumerate() {
            match b {
                b'[' => depth += 1,
                b']' if depth == 1 => {
                    self.at += i + 1;
                    return true;
                }
                b']' => depth -= 1,
                _ => {}
            }
        }
        false
    }

    /// Reads one token. There is one: `space` was called and the end is not reached.
    fn token(&mut self) {
        let (start, b) = (self.at, self.byte(0));
        match b {
            b'0'..=b'9' => self.number(),
            b'"' => self.text(start, false, false, false),
            b'\'' if self.lifetime() || self.label() => {}
            b'\'' => self.text(start, false, false, false),
            b'\\' if self.holes > 0 && matches!(self.byte(1), b'"' | b'\'') => {
                self.at += 1;
                self.text(start, false, false, true);
            }
            _ if b == b'_' || b.is_ascii_alphabetic() || b >= 128 => self.word(),
            _ => self.symbol(),
        }
    }

    fn symbol(&mut self) {
        let (start, rest) = (self.at, self.rest());
        let Some(symbol) = SYMBOLS.iter().find(|s| rest.starts_with(**s)) else {
            let c = rest.chars().next().unwrap_or(' ');
            self.at += c.len_utf8();
            let span = Span::new(start, self.at);
            return self.error(match c {
                '^' => Diag::new("P007", span, "there is no `^`: bits are joined with `x.bit_xor(y)`, and a power is `x.pow(n)`"),
                '~' => Diag::new("P007", span, "there is no `~`, use `x.bit_not()`"),
                '\\' => Diag::new("P004", span, "`\\` only stands inside of a text, and a line needs no mark to go on"),
                c => Diag::new("P004", span, format!("unexpected character `{}`", c.escape_debug())),
            });
        };
        self.at += symbol.len();
        if let "===" | "!==" = *symbol {
            let span = Span::new(start, self.at);
            self.error(Diag::new("P007", span, format!("expected `{}`", &symbol[..2])).fix(span, &symbol[..2]));
        }
        self.push(if *symbol == "@" { Tok::At } else { Tok::Word(if symbol.ends_with("==") { &symbol[..2] } else { symbol }) }, start);
    }

    fn word(&mut self) {
        let start = self.at;
        while word_byte(self.byte(0)) {
            self.at += 1;
        }
        let next = self.byte(0);
        if next >= 128 {
            return self.foreign(start);
        }
        let text = &self.src[start..self.at];
        let raw = text == "r" && next == b'#' && self.rest().trim_start_matches('#').starts_with(['"', '\'']);
        if raw || (matches!(text, "r" | "f" | "rf" | "fr") && matches!(next, b'"' | b'\'')) {
            return self.text(start, text.contains('f'), text.contains('r'), false);
        }
        self.push_word(start);
    }

    fn push_word(&mut self, start: usize) {
        let text = &self.src[start..self.at];
        self.push(if WORDS.contains(&text) { Tok::Word(text) } else { Tok::Name(text) }, start);
    }

    /// Letters that names may not have, or a character that has no meaning here.
    fn foreign(&mut self, start: usize) {
        let rest = &self.src[start..];
        let len = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        if len > 0 && start + len > self.at {
            self.at = start + len;
            self.error(Diag::new("P004", Span::new(start, self.at), "a name has only the letters a to z, digits and `_`"));
            return self.push_word(start);
        }
        if self.at > start {
            return self.push_word(start);
        }
        let c = rest.chars().next().unwrap_or(' ');
        self.at += c.len_utf8();
        let span = Span::new(start, self.at);
        let same = match c {
            '\u{201c}' | '\u{201d}' => "\"",
            '\u{2018}' | '\u{2019}' => "'",
            '\u{2013}' | '\u{2212}' => "-",
            '\u{2264}' => "<=",
            '\u{2265}' => ">=",
            '\u{2260}' => "!=",
            '\u{2192}' => "->",
            _ => "",
        };
        let diag = Diag::new("P004", span, format!("unexpected character `{}`", c.escape_debug()));
        self.error(if same.is_empty() { diag } else { diag.fix(span, same) });
    }

    fn number(&mut self) {
        let start = self.at;
        let radix = match (self.byte(0), self.byte(1)) {
            (b'0', b'x' | b'X') => 16,
            (b'0', b'b' | b'B') => 2,
            (b'0', b'o' | b'O') => 8,
            _ => 10,
        };
        if radix != 10 {
            self.at += 2;
        }
        let digits = |l: &mut Self, radix: u32| {
            let from = l.at;
            while l.byte(0) == b'_' || (l.byte(0) as char).is_digit(radix) {
                l.at += 1;
            }
            l.at > from
        };
        let some = digits(self, radix);
        // `pair.0.1` is two fields and not the number 0.1.
        let field = matches!(self.tokens.last(), Some(Token { tok: Tok::Word("."), .. }));
        let mut float = false;
        if radix == 10 && !field {
            if self.byte(0) == b'.' && self.byte(1).is_ascii_digit() {
                float = true;
                self.at += 1;
                digits(self, 10);
            }
            let sign = usize::from(matches!(self.byte(1), b'+' | b'-'));
            if matches!(self.byte(0), b'e' | b'E') && self.byte(1 + sign).is_ascii_digit() {
                float = true;
                self.at += 1 + sign;
                digits(self, 10);
            }
        }
        let text: String = self.src[start..self.at].chars().filter(|c| *c != '_').collect();
        let end = self.at;
        while word_byte(self.byte(0)) {
            self.at += 1;
        }
        let ending = self.src[end..self.at].trim_start_matches('_');
        let span = Span::new(start, self.at);
        float |= radix == 10 && !field && matches!(ending, "f32" | "f64");
        if !(ending.is_empty() || INT_ENDS.contains(&ending) && !float || matches!(ending, "f32" | "f64") && float) || !some {
            self.error(Diag::new("P005", span, format!("`{}` is not a number", &self.src[start..self.at])));
            return self.push(Tok::Int(0), start);
        }
        if float {
            // The text has digits only, so it can be read. A value out of range is infinite.
            let value: f64 = text.parse().unwrap_or(f64::INFINITY);
            if value.is_infinite() {
                self.error(Diag::new("P005", span, "this number is too large for a Float"));
            }
            return self.push(Tok::Float(value), start);
        }
        let value = u64::from_str_radix(if radix == 10 { &text } else { &text[2..] }, radix);
        if value.is_err() {
            self.error(Diag::new("P005", span, "this number does not fit in 64 bits with sign"));
        }
        self.push(Tok::Int(value.unwrap_or(0)), start);
    }

    /// Skips the `'static` of `&'static str`.
    fn lifetime(&mut self) -> bool {
        let word = self.bytes[self.at + 1..].iter().take_while(|b| word_byte(**b)).count();
        let after = matches!(self.tokens.last(), Some(t) if matches!(t.tok, Tok::Word("&" | "&&")) && t.span.end as usize == self.at);
        let found = after && word > 0 && self.byte(1 + word) != b'\'';
        if found {
            self.at += 1 + word;
        }
        found
    }

    fn label(&mut self) -> bool {
        let start = self.at;
        let leaves = !self.nl && matches!(self.tokens.last(), Some(Token { tok: Tok::Word("break" | "continue"), .. }));
        let found = if leaves || self.holes == 0 { self.labels.end(self.src, start, leaves) } else { None };
        let Some(end) = found else {
            self.doubt(start, leaves);
            return false;
        };
        self.at = end;
        self.push(Tok::Label(&self.src[start + 1..end]), start);
        true
    }

    /// Keeps the place of a text that may be meant as a label, for what is said about a mistake after it.
    fn doubt(&mut self, start: usize, leaves: bool) {
        let len = self.bytes[start + 1..].iter().take_while(|b| word_byte(**b)).count();
        let end = start + 1 + len;
        // Where a loop with a label can begin
        let begins = self.nl
            || matches!(self.tokens.last(), Some(t) if matches!(t.tok, Tok::Hole | Tok::Word(";" | "{" | "}" | "=" | "=>" | "break" | "return")));
        let closed = self.bytes.get(end) == Some(&b'\'');
        if len > 0 && !closed && !self.bytes[start + 1].is_ascii_digit() && (leaves || begins && names_loop(&self.src[end..], false)) {
            let line = self.src[end..].split('\n').next().unwrap_or("");
            let after = end + line.find('\'').map_or(line.len(), |i| i + 1);
            // `{'a: for b': 1}` is a map.
            if !skip_blank(&self.src[after..]).starts_with(':') {
                self.maybe.push(Maybe { start, end, after, hole: self.holes > 0 });
            }
        }
    }

    /// A text of any kind. `at` is on its first quote, or on the `#` before it. With `holes` the values in `{}` are read as well.
    /// `escaped` is for `f"{m.get(\"a\")}"`, where the quotes have a backslash.
    fn text(&mut self, start: usize, holes: bool, raw: bool, escaped: bool) {
        let hashes = self.bytes[self.at..].iter().take_while(|b| **b == b'#').count();
        self.at += hashes;
        let quote = self.byte(0);
        let triple = !escaped && hashes == 0 && self.byte(1) == quote && self.byte(2) == quote;
        let raw = raw || triple;
        self.at += if triple { 3 } else { 1 };
        let opening = Span::new(start, self.at);
        if holes {
            self.push(Tok::Open, start);
        }
        let mut broken_off = false;
        if triple {
            let len = if self.rest().starts_with("\r\n") { 2 } else { usize::from(self.byte(0) == b'\n') };
            broken_off = len > 0;
            self.at += len;
        }
        let (mut buf, mut from, mut slots) = (String::new(), self.at, vec![]);
        loop {
            let run = self.at;
            while let Some(&b) = self.bytes.get(self.at) {
                if b == quote || matches!(b, b'\\' | b'\r' | b'\n') || (holes && matches!(b, b'{' | b'}')) {
                    break;
                }
                self.at += 1;
            }
            buf.push_str(&self.src[run..self.at]);
            let b = match self.bytes.get(self.at) {
                None if quote == b'\'' && !triple && hashes == 0 => b'\n',
                b => b.copied().unwrap_or(0),
            };
            if self.at >= self.bytes.len() && b == 0 {
                let span = self.odd.unwrap_or(opening);
                return self.unclosed(span, format!("this text is not closed, or a `{0}` inside needs `\\{0}`", quote as char));
            }
            match b {
                b'\\' if escaped && self.byte(1) == quote => {
                    self.at += 2;
                    break;
                }
                _ if b == quote && escaped => {
                    return self.unclosed(opening, format!("this text is not closed, expected `\\{}`", quote as char));
                }
                _ if b == quote && triple => {
                    let count = self.bytes[self.at..].iter().take_while(|b| **b == quote).count();
                    self.at += count;
                    let inside = if count < 3 { count } else { count - 3 };
                    (0..inside).for_each(|_| buf.push(quote as char));
                    if count >= 3 {
                        break;
                    }
                }
                _ if b == quote => {
                    self.at += 1;
                    if self.bytes[self.at..].iter().take(hashes).filter(|b| **b == b'#').count() == hashes {
                        self.at += hashes;
                        break;
                    }
                    buf.push(quote as char);
                }
                b'\\' if !raw => self.escape(&mut buf),
                b'\n' if quote == b'\'' && !triple && hashes == 0 => {
                    self.open_text = true;
                    self.error(Diag::new("P003", Span::new(start, self.at), "this text is not closed, expected `'`"));
                    break;
                }
                b'\r' => {
                    self.at += 1;
                    if self.byte(0) != b'\n' {
                        buf.push('\r');
                    }
                }
                b'{' if self.byte(1) != b'{' => {
                    let text = self.keep(std::mem::take(&mut buf));
                    slots.push(text as usize);
                    self.push(Tok::Text(text), from);
                    self.hole();
                    if self.stopped {
                        return;
                    }
                    from = self.at;
                }
                b'{' | b'}' => {
                    let double = self.byte(1) == b;
                    let span = Span::new(self.at, self.at + 1);
                    if !double {
                        self.error(Diag::new("P001", span, "a `}` in a text with holes is written `}}`").fix(span, "}}"));
                    }
                    buf.push(b as char);
                    self.at += 1 + usize::from(double);
                }
                _ => {
                    buf.push(b as char);
                    self.at += 1;
                }
            }
        }
        if quote == b'"' && self.odd.is_none() && word_byte(self.byte(0)) {
            self.odd = Some(opening);
        }
        if holes {
            let text = self.keep(buf);
            slots.push(text as usize);
            self.push(Tok::Text(text), from);
            if triple {
                let mut parts: Vec<String> = slots.iter().map(|i| std::mem::take(&mut self.texts[*i])).collect();
                dedent(&mut parts, broken_off);
                slots.iter().zip(parts).for_each(|(i, part)| self.texts[*i] = part);
            }
            return self.push(Tok::Close, self.at);
        }
        if triple {
            dedent(std::slice::from_mut(&mut buf), broken_off);
        }
        let text = self.keep(buf);
        self.push(Tok::Str(text), start);
    }

    /// `{value}` or `{value:format}`
    fn hole(&mut self) {
        let start = self.at;
        self.at += 1;
        self.push(Tok::Hole, start);
        self.holes += 1;
        if self.holes > MAX_HOLES {
            self.open_text = true;
            self.stopped = true;
            return self.error(Diag::new("P006", Span::new(start, start + 1), "texts are nested too deep"));
        }
        let (mut braces, mut others) = (0usize, 0usize);
        loop {
            self.space();
            match self.byte(0) {
                b'}' if braces == 0 => {
                    self.at += 1;
                    self.push(Tok::HoleEnd(None), self.at - 1);
                    break;
                }
                b':' if braces + others == 0 && self.byte(1) != b':' => {
                    let from = self.at + 1;
                    let len = self.src[from..].find(['}', '{', '\n']).unwrap_or(self.src.len() - from);
                    let end = from + len;
                    if self.bytes.get(end) != Some(&b'}') {
                        self.stopped = true;
                    } else {
                        let start = self.at;
                        self.at = end + 1;
                        self.push(Tok::HoleEnd(Some(&self.src[from..end])), start);
                        break;
                    }
                }
                b'{' => braces += 1,
                b'}' => braces -= 1,
                b'(' | b'[' => others += 1,
                b')' | b']' => others = others.saturating_sub(1),
                _ => {}
            }
            if !self.stopped && self.at < self.src.len() {
                self.token();
            } else {
                self.stopped = true;
            }
            if self.stopped {
                // Whatever is not closed inside, the outermost hole explains it best.
                if self.errors.last().is_none_or(|e| e.code != "P006") {
                    let msg = "this hole is not closed, expected `}` or `:` and a plain format. A brace in a text is `{{`";
                    self.unclosed(Span::new(start, start + 1), msg);
                }
                break;
            }
        }
        self.holes -= 1;
    }

    fn escape(&mut self, buf: &mut String) {
        let start = self.at;
        self.at += 1;
        let Some(c) = self.rest().chars().next() else { return };
        self.at += c.len_utf8();
        buf.push(match c {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            '\\' | '"' | '\'' | '/' | '{' | '}' => c,
            '\n' | '\r' => {
                // As in Rust: the text goes on at the first letter of the next line.
                let rest = self.rest();
                self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
                return;
            }
            'x' | 'u' => match self.code(c) {
                Some(c) => c,
                None => {
                    // What was meant is not a hole.
                    let digits = self.rest().trim_start_matches(['{']).trim_start_matches(|c: char| c.is_ascii_hexdigit());
                    self.at = self.src.len() - digits.len();
                    let span = Span::new(start, self.at);
                    return self.error(Diag::new("P004", span, "expected a character such as `\\u{1F600}` or `\\x41`"));
                }
            },
            _ => {
                let span = Span::new(start, self.at);
                let msg = format!("there is no `\\{0}` in a text, write `\\\\{0}`, or `r\"...\"` for a regex", c.escape_debug());
                self.error(Diag::new("P004", span, msg).fix(Span::new(start, start), "\\"));
                c
            }
        });
    }

    /// The rest of `\x41`, `\u{1F600}` or `\u00e9`. JSON writes large ones as two halves.
    fn code(&mut self, kind: char) -> Option<char> {
        let rest = self.rest();
        let hex =
            |text: Option<&str>| text.filter(|t| t.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|t| u32::from_str_radix(t, 16).ok());
        if kind == 'x' {
            let code = hex(rest.get(..2))?;
            self.at += 2;
            return char::from_u32(code);
        }
        if let Some(inner) = rest.strip_prefix('{') {
            let len = inner.bytes().take(9).position(|b| b == b'}')?;
            self.at += len + 2;
            return char::from_u32(hex(Some(&inner[..len]))?);
        }
        let high = hex(rest.get(..4))?;
        self.at += 4;
        if let (0xD800..=0xDBFF, Some("\\u")) = (high, rest.get(4..6)) {
            let low = hex(rest.get(6..10)).filter(|low| (0xDC00..=0xDFFF).contains(low))?;
            self.at += 6;
            return char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00));
        }
        char::from_u32(high)
    }
}

/// Takes away the indentation that the lines of a `"""` text share, up to the column of the closing quotes, if those stand alone on
/// their line. `parts` are the texts between holes. `first` says that the first line begins after the opening quotes.
fn dedent(parts: &mut [String], first: bool) {
    let blank = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let single = parts.len() == 1;
    let Some(last) = parts.last_mut() else { return };
    let from = match last.rfind('\n') {
        Some(i) => i + 1,
        None if single && first => 0,
        None => return,
    };
    let column = last.len() - from;
    if blank(&last[from..]) != column {
        return;
    }
    last.truncate(from);
    let mut shared: Option<&str> = None;
    for (n, part) in parts.iter().enumerate() {
        let mut lines = part.split('\n').enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            let pad = &line[..blank(line)];
            let hole_follows = lines.peek().is_none() && n + 1 < parts.len();
            if (i == 0 && (n > 0 || !first)) || (pad.len() == line.len() && !hole_follows) {
                continue;
            }
            let same = |other: &str| other.bytes().zip(pad.bytes()).take_while(|(a, b)| a == b).count();
            shared = Some(shared.map_or(pad, |s| &s[..same(s)]));
        }
    }
    let width = shared.map_or(0, str::len).min(column);
    if width == 0 {
        return;
    }
    for (n, part) in parts.iter_mut().enumerate() {
        let mut out = String::with_capacity(part.len());
        for (i, line) in part.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let cut = if i == 0 && (n > 0 || !first) { 0 } else { blank(line).min(width) };
            out.push_str(&line[cut..]);
        }
        *part = out;
    }
}
