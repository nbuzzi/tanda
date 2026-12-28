//! What a statement of SQL says about its parameters, `@name`. The checker compares them with the fields that a program gives, and the
//! databases put their own signs there. Nothing here understands SQL: it only knows what is a text, a quoted name or a comment.

/// One `@name`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param<'a> {
    pub name: &'a str,
    /// Where it stands, with the `@`
    pub at: usize,
    pub end: usize,
    pub inside: In,
}

/// Whether it stands right after `in`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum In {
    No,
    /// `in @ids`, and where the `in` begins
    List(usize),
    /// `not in @ids`, and where the `not` begins
    NotList(usize),
    /// The first one in `in (@id, ...)`, where a list is a slip
    Brackets,
}

/// A part of a statement that matters here
enum Piece<'a> {
    Word(&'a str),
    Param(&'a str),
    Semicolon,
    Open,
    /// A text, a quoted name or a sign
    Other,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

impl<'a> Reader<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.text.as_bytes()
    }
    fn byte(&self, at: usize) -> u8 {
        self.bytes().get(at).copied().unwrap_or(0)
    }
    /// From a place on, where the text begins the next time. The end when it does not.
    fn after(&self, from: usize, what: &str) -> usize {
        self.text.get(from..).and_then(|rest| rest.find(what)).map_or(self.text.len(), |i| from + i + what.len())
    }
    fn name_end(&self, from: usize) -> usize {
        from + self.bytes()[from..].iter().take_while(|b| is_name(**b)).count()
    }

    /// After a text or name in quotes. The quote twice stands for itself.
    fn quoted(&self, quote: u8, backslash: bool) -> usize {
        let mut at = self.at + 1;
        while at < self.text.len() {
            match self.byte(at) {
                b'\\' if backslash => at += 2,
                b if b == quote && self.byte(at + 1) == quote => at += 2,
                b if b == quote => return at + 1,
                _ => at += 1,
            }
        }
        self.text.len()
    }

    /// `$$ ... $$` and `$body$ ... $body$` of PostgreSQL
    fn dollar(&self) -> Option<usize> {
        let end = self.name_end(self.at + 1);
        if self.byte(end) != b'$' || self.byte(self.at + 1).is_ascii_digit() {
            return None;
        }
        let tag = &self.text[self.at..=end];
        Some(self.after(end + 1, tag))
    }

    /// Comments of PostgreSQL can be inside of each other.
    fn comment(&self) -> usize {
        let (mut at, mut depth) = (self.at + 2, 1);
        while at < self.text.len() {
            match (self.byte(at), self.byte(at + 1)) {
                (b'/', b'*') => (at, depth) = (at + 2, depth + 1),
                (b'*', b'/') if depth == 1 => return at + 2,
                (b'*', b'/') => (at, depth) = (at + 2, depth - 1),
                _ => at += 1,
            }
        }
        self.text.len()
    }
}

impl<'a> Iterator for Reader<'a> {
    /// Where it begins, where it ends, and what it is
    type Item = (usize, usize, Piece<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let at = self.at;
            if at >= self.text.len() {
                return None;
            }
            let (end, piece) = match (self.byte(at), self.byte(at + 1)) {
                (b, _) if b.is_ascii_whitespace() => {
                    self.at += 1;
                    continue;
                }
                (b'-', b'-') => {
                    self.at = self.after(at, "\n");
                    continue;
                }
                (b'/', b'*') => {
                    self.at = self.comment();
                    continue;
                }
                (b'e' | b'E', b'\'') => {
                    self.at += 1;
                    (self.quoted(b'\'', true), Piece::Other)
                }
                (quote @ (b'\'' | b'"' | b'`'), _) => (self.quoted(quote, false), Piece::Other),
                (b'$', _) => (self.dollar().unwrap_or(at + 1), Piece::Other),
                (b';', _) => (at + 1, Piece::Semicolon),
                (b'(', _) => (at + 1, Piece::Open),
                // `@@` and `<@` are signs of PostgreSQL, and `@@name` is a variable of the server elsewhere.
                (b'@', b'@') => (self.name_end(at + 2), Piece::Other),
                (b'<', b'@') => (at + 2, Piece::Other),
                (b'@', next) if is_name(next) && !next.is_ascii_digit() => {
                    let end = self.name_end(at + 1);
                    (end, Piece::Param(&self.text[at + 1..end]))
                }
                (b, _) if is_name(b) => {
                    let end = self.name_end(at);
                    (end, Piece::Word(&self.text[at..end]))
                }
                _ => (at + 1, Piece::Other),
            };
            self.at = end.max(at + 1);
            return Some((at, self.at, piece));
        }
    }
}

/// Every `@name`, in the order of the text, also one that is there twice
pub fn params(sql: &str) -> Vec<Param<'_>> {
    let mut out = vec![];
    // The last two words, when nothing else stands between them and here
    let mut before: [Option<(usize, &str)>; 2] = [None, None];
    let is = |word: Option<(usize, &str)>, what: &str| word.filter(|(_, w)| w.eq_ignore_ascii_case(what)).map(|(at, _)| at);
    let mut brackets = false;
    for (at, end, piece) in (Reader { text: sql, at: 0 }) {
        match piece {
            Piece::Word(word) => before = [before[1], Some((at, word))],
            Piece::Open if is(before[1], "in").is_some() => {
                (before, brackets) = ([None, None], true);
                continue;
            }
            Piece::Param(name) => {
                let inside = match (is(before[0], "not"), is(before[1], "in")) {
                    _ if brackets => In::Brackets,
                    (Some(not), Some(_)) => In::NotList(not),
                    (None, Some(at)) => In::List(at),
                    _ => In::No,
                };
                out.push(Param { name, at, end, inside });
                before = [None, None];
            }
            _ => before = [None, None],
        }
        brackets = false;
    }
    out
}

/// The statements, without the `;` between them and without empty ones
pub fn statements(sql: &str) -> Vec<&str> {
    let (mut out, mut from, mut any) = (vec![], 0, false);
    for (at, end, piece) in (Reader { text: sql, at: 0 }) {
        if let Piece::Semicolon = piece {
            if any {
                out.push(sql[from..at].trim());
            }
            (from, any) = (end, false);
        } else {
            any = true;
        }
    }
    if any {
        out.push(sql[from..].trim());
    }
    out
}

/// Each `@name` replaced. `sign` gets its position among the different names, and whether it stands after `in`.
pub fn rewrite<'a>(sql: &'a str, sign: impl Fn(usize, In) -> String) -> (String, Vec<&'a str>) {
    let (mut out, mut names, mut from) = (String::with_capacity(sql.len() + 16), vec![], 0);
    for p in params(sql) {
        let i = names.iter().position(|n| *n == p.name).unwrap_or_else(|| {
            names.push(p.name);
            names.len() - 1
        });
        let start = match p.inside {
            In::No | In::Brackets => p.at,
            In::List(at) | In::NotList(at) => at,
        };
        out.push_str(&sql[from..start]);
        out.push_str(&sign(i, p.inside));
        from = p.end;
    }
    out.push_str(&sql[from..]);
    (out, names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(sql: &str) -> Vec<&str> {
        params(sql).iter().map(|p| p.name).collect()
    }

    #[test]
    fn finds_parameters_and_nothing_else() {
        assert_eq!(names("select * from a where x = @x and y=@y_2 or x=@x"), ["x", "y_2", "x"]);
        assert_eq!(names("select '@no', \"@no\", `@no`, 'it''s @no' -- @no\n, @yes /* @no /* @no */ @no */"), ["yes"]);
        assert_eq!(names(r"select e'\'@no', @yes, $$ @no $$, $a$ @no $$ @no $a$, $1"), ["yes"]);
        assert_eq!(names("select a @> @x, a <@ @y, a @@ @z, @@version, a@b"), ["x", "y", "z", "b"]);
        assert_eq!(names("select @"), Vec::<&str>::new());
        assert_eq!(names("select 'open @no"), Vec::<&str>::new());
        assert_eq!(names("/* open @no"), Vec::<&str>::new());
        assert_eq!(names("select @año, 'ñ', @b"), ["año", "b"]);
        assert_eq!(names("select @1"), Vec::<&str>::new());
    }

    #[test]
    fn knows_what_stands_after_in() {
        let sql = "a in @x and b NOT  IN @y and c in (@z) and d = @w and login @v";
        let inside: Vec<In> = params(sql).iter().map(|p| p.inside).collect();
        assert_eq!(inside, [In::List(2), In::NotList(14), In::Brackets, In::No, In::No]);
        let (text, names) = rewrite(sql, |i, inside| match inside {
            In::No | In::Brackets => format!("${}", i + 1),
            In::List(_) => format!("= any(${})", i + 1),
            In::NotList(_) => format!("<> all(${})", i + 1),
        });
        assert_eq!(text, "a = any($1) and b <> all($2) and c in ($3) and d = $4 and login $5");
        assert_eq!(names, ["x", "y", "z", "w", "v"]);
        assert_eq!(rewrite("@a, @b, @a", |i, _| format!("?{}", i + 1)), ("?1, ?2, ?1".to_string(), vec!["a", "b"]));
    }

    #[test]
    fn splits_statements() {
        assert_eq!(statements(" select 1; ; select ';' ;\n-- end;\n"), ["select 1", "select ';'"]);
        assert_eq!(statements("create function f() as $$ a; b; $$; select 2"), ["create function f() as $$ a; b; $$", "select 2"]);
        assert_eq!(statements(" -- nothing\n"), Vec::<&str>::new());
    }
}
