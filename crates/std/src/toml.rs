//! Reading TOML into data. Dates and times become text.
use crate::{bad, MAX_ITEMS};
use std::sync::Arc;
use tanda_core::value::{Key, MAX_LEVELS};
use tanda_core::{Error, Value};
use toml::de::{DeTable, DeValue};
use toml_parser::decoder::Encoding;
use toml_parser::parser::{parse_document, EventReceiver};
use toml_parser::{ErrorSink, Source, Span};

/// How many brackets `toml` takes inside of each other, and how many names in one key
const MAX_NESTED: usize = 80;

pub fn read(text: &str) -> Result<Value, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    levels(text).map_err(|why| why.error(text))?;
    let table: toml::Table = toml::from_str(text).map_err(|e| problem(text, &e))?;
    data(toml::Value::Table(table), 1).map_err(|why| match why {
        Refused::Deep(_) => Refused::Deep(below_a_header(text)).error(text),
        why => why.error(text),
    })
}

/// `place` is where it is in the text, in bytes.
fn wrong(text: &str, place: Option<usize>, msg: &str) -> Error {
    let place = place.map_or(String::new(), |at| {
        let (line, column) = tanda_core::Span::new(at, at).place(text);
        format!(" {line}:{column}")
    });
    bad(format!("TOML{place}: {msg}"))
}

fn too_nested(text: &str, place: Option<usize>) -> Error {
    wrong(text, place, &format!("nested deeper than {MAX_NESTED} levels in one value or one key"))
}

/// The first place that is too deep in a text without mistakes, where a header and a value are it only together.
fn below_a_header(text: &str) -> Option<usize> {
    let table = DeTable::parse(text).ok()?;
    let mut left: Vec<_> = table.get_ref().values().map(|v| (v, 2)).collect();
    let mut first: Option<usize> = None;
    while let Some((value, depth)) = left.pop() {
        let inside: Vec<_> = match value.get_ref() {
            DeValue::Table(table) => table.values().collect(),
            DeValue::Array(items) => items.iter().collect(),
            _ => continue,
        };
        if depth > MAX_LEVELS {
            first = Some(first.unwrap_or(usize::MAX).min(value.span().start));
        } else {
            left.extend(inside.into_iter().map(|v| (v, depth + 1)));
        }
    }
    first
}

/// Why a text is refused that `toml` might take, and the place in bytes
#[derive(Debug)]
enum Refused {
    /// The bracket or the name after `MAX_NESTED` others
    Nested(usize),
    /// More than `MAX_LEVELS`. Several mistakes together can hide the place.
    Deep(Option<usize>),
    /// More than `MAX_ITEMS` in one list or map
    Many(&'static str),
}

impl Refused {
    fn error(self, text: &str) -> Error {
        match self {
            Refused::Nested(at) => too_nested(text, Some(at)),
            Refused::Deep(at) => wrong(text, at, &format!("nested deeper than {MAX_LEVELS} levels")),
            Refused::Many(what) => wrong(text, None, &format!("a {what} of more than {MAX_ITEMS} values")),
        }
    }
}

/// Refuses a text with a value that is too deep with its key, without the header above it. The parser of `toml` has a limit for the brackets
/// and another one for the names in a key, so with both a short text makes thousands of levels, and it calls itself for each of them when it
/// lets go of them, also when it refuses the text. So this has to be known before. It counts what that parser builds from, the events, and
/// not what is written: after a mistake they are not what one would expect. For a text without mistakes it is exact, and never less than
/// what is built.
///
/// A text that goes past `MAX_NESTED` is refused by `toml` too. It skips what is inside of the bracket that is one too many, so from there on
/// the events here would not be the same. This limit holds also where a program turns the ones of `toml` off, with a feature of that crate.
fn levels(text: &str) -> Result<(), Refused> {
    match count(text) {
        Ok(levels) if levels > MAX_LEVELS => Err(Refused::Deep(None)),
        Ok(_) => Ok(()),
        Err(refused) => Err(refused),
    }
}

/// How many levels there are
fn count(text: &str) -> Result<usize, Refused> {
    let mut levels = Levels::default();
    parse_document(&Source::new(text).lex().into_vec(), &mut levels, &mut ());
    while !levels.around.is_empty() {
        levels.close();
    }
    levels.refused.map_or_else(|| Ok(levels.here.levels()), Err)
}

#[derive(Default)]
struct Levels {
    around: Vec<Open>,
    here: Open,
    /// The next name belongs to the key before it.
    dotted: bool,
    /// The first that is too much
    refused: Option<Refused>,
}

/// A table or an array that is not closed yet
#[derive(Default)]
struct Open {
    /// How many tables and arrays are around it
    around: usize,
    /// How many names the key has before its last one: each is a table
    names: usize,
    /// The most of these, and the most levels of a value, since the last separator. A mistake can make several of them.
    path: usize,
    value: usize,
    /// The most levels before the last separator
    deepest: usize,
}

impl Open {
    fn next(&mut self) {
        *self = Open { deepest: self.deepest.max(self.path + self.value), around: self.around, ..Open::default() };
    }

    fn levels(&self) -> usize {
        1 + self.deepest.max(self.path + self.value)
    }
}

impl Levels {
    /// Whether the parser goes into it: it calls itself for each.
    fn open(&mut self, at: Span) -> bool {
        let inside = Open { around: self.here.around + self.here.path + 1, ..Open::default() };
        self.around.push(std::mem::replace(&mut self.here, inside));
        if self.around.len() > MAX_NESTED {
            self.refuse(Refused::Nested(at.start()));
        }
        self.look(at);
        self.refused.is_none()
    }

    /// So many levels are there already, whatever comes after.
    fn look(&mut self, at: Span) {
        if self.here.around + self.here.path + 1 > MAX_LEVELS {
            self.refuse(Refused::Deep(Some(at.start())));
        }
    }

    fn refuse(&mut self, why: Refused) {
        self.refused.get_or_insert(why);
    }

    fn close(&mut self) {
        if let Some(around) = self.around.pop() {
            let inside = std::mem::replace(&mut self.here, around).levels();
            self.here.value = self.here.value.max(inside);
        }
    }
}

impl EventReceiver for Levels {
    fn inline_table_open(&mut self, at: Span, _: &mut dyn ErrorSink) -> bool {
        self.open(at)
    }

    fn array_open(&mut self, at: Span, _: &mut dyn ErrorSink) -> bool {
        self.open(at)
    }

    fn inline_table_close(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.close();
    }

    fn array_close(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.close();
    }

    fn simple_key(&mut self, at: Span, _: Option<Encoding>, _: &mut dyn ErrorSink) {
        if std::mem::take(&mut self.dotted) {
            self.here.names += 1;
            self.here.path = self.here.path.max(self.here.names);
            if self.here.names >= MAX_NESTED {
                self.refuse(Refused::Nested(at.start()));
            }
            self.look(at);
            return;
        }
        // Between lines there is no separator.
        if self.around.is_empty() {
            self.here.next();
        }
        self.here.names = 0;
    }

    fn key_sep(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.dotted = true;
    }

    fn value_sep(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.here.next();
    }

    // The names of a header are above the values.
    fn std_table_close(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.here.path = 0;
    }

    fn array_table_close(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.here.path = 0;
    }
}

fn problem(text: &str, error: &toml::de::Error) -> Error {
    let place = error.span().map(|span| span.start);
    // It adds the names of all keys up to the next `=`, which only a text with mistakes has.
    if error.message() == "cannot recurse further; max recursion depth met" {
        return too_nested(text, place);
    }
    wrong(text, place, &error.message().replace('\n', ", "))
}

/// `depth` is how many lists and maps there are with this one, if it is one.
fn data(value: toml::Value, depth: usize) -> Result<Value, Refused> {
    if depth > MAX_LEVELS && matches!(value, toml::Value::Array(_) | toml::Value::Table(_)) {
        return Err(Refused::Deep(None));
    }
    match &value {
        toml::Value::Array(items) if items.len() > MAX_ITEMS => return Err(Refused::Many("list")),
        toml::Value::Table(map) if map.len() > MAX_ITEMS => return Err(Refused::Many("map")),
        _ => {}
    }
    Ok(match value {
        toml::Value::String(s) => Value::str(s),
        toml::Value::Integer(x) => Value::Int(x),
        toml::Value::Float(x) => Value::Float(x),
        toml::Value::Boolean(x) => Value::Bool(x),
        toml::Value::Datetime(x) => Value::str(x.to_string()),
        toml::Value::Array(items) => Value::list(items.into_iter().map(|v| data(v, depth + 1)).collect::<Result<_, _>>()?),
        toml::Value::Table(map) => {
            let entry = |(name, v)| Ok((Key(Value::str(name)), data(v, depth + 1)?));
            Value::Map(Arc::new(map.into_iter().map(entry).collect::<Result<_, Refused>>()?))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use toml_parser::parser::{Event, EventKind};

    /// How deep is what `toml` builds from a text, also from one that it refuses, and why.
    fn built(text: &str) -> (usize, Vec<toml::de::Error>) {
        let (table, errors) = DeTable::parse_recoverable(text);
        let mut deepest = 1;
        let mut left: Vec<(&DeValue, usize)> = table.get_ref().values().map(|v| (v.get_ref(), 2)).collect();
        while let Some((value, depth)) = left.pop() {
            match value {
                DeValue::Table(table) => left.extend(table.values().map(|v| (v.get_ref(), depth + 1))),
                DeValue::Array(items) => left.extend(items.iter().map(|v| (v.get_ref(), depth + 1))),
                _ => continue,
            }
            deepest = deepest.max(depth);
        }
        (deepest, errors)
    }

    /// Compares the count with what `toml` builds with its own limits. `above` is for a header, which is not counted. Returns how deep it is,
    /// or None if it is refused before.
    fn check(text: &str, above: usize) -> Option<usize> {
        let (found, errors) = built(text);
        let fine = errors.is_empty();
        let levels = match (levels(text), count(text)) {
            (Ok(()), Ok(levels)) => levels,
            (Err(Refused::Nested(at)), _) => {
                assert!(!fine && at < text.len(), "refused, but `toml` takes it: {text:?}");
                return None;
            }
            (Err(Refused::Deep(at)), _) => {
                assert!(!fine || found > MAX_LEVELS && at.is_some_and(|at| at < text.len()), "refused with {found} levels: {text:?}");
                return None;
            }
            end => panic!("{end:?}: {text:?}"),
        };
        assert!(levels + above >= found, "{levels} < {found}: {text:?}");
        assert!(!fine || above > 0 || levels == found, "{levels} and {found}: {text:?}");
        // No key is left that `toml` finds too long.
        assert!(errors.iter().all(|error| error.message() != "recursion limit"), "{text:?}");
        Some(found)
    }

    fn random() -> impl FnMut(usize) -> usize {
        let mut state = 1u64;
        move |n| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % n
        }
    }

    fn with_much_stack(work: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new().stack_size(1 << 28).spawn(work).unwrap().join().unwrap();
    }

    /// Whatever stands between a key and its value, with a mistake or without one.
    #[test]
    fn a_key_counts_until_its_value() {
        with_much_stack(|| {
            let key = vec!["a"; 79].join(".");
            let between = [
                " = {",
                "\n= {",
                "\r\n= {",
                " # [ {\n = {",
                " {",
                ", = {",
                "] = {",
                " = = {",
                " = [{",
                "[{",
                " = ] {",
                ". = {",
                " = 1 b = {",
                " = {},,b = {",
                " = 1, = {",
                " 1 = {",
                "\n{",
            ];
            for between in between {
                let text = format!("a = {{{}a = 1{}", format!("{key}{between}").repeat(78), "}".repeat(79));
                // Where they do not get deep there is nothing to refuse.
                assert!(check(&text, 0).is_none_or(|found| found <= MAX_LEVELS), "{between:?}");
            }
        });
    }

    /// `toml` skips what is inside of the bracket that it refuses, so a mistake in there closes other brackets for it.
    #[test]
    fn past_the_limits_it_is_refused() {
        with_much_stack(|| {
            let key = vec!["k"; 79].join(".");
            // How many brackets each has inside
            for (inside, more) in [("{x = 1 ]", 1), ("{x = 1 }]", 1), ("[1 }", 1), ("{x = [ }", 2), ("1 }", 0), ("]", 0)] {
                for brackets in [1, 78, 79, 80, 81, 82, 256, 257] {
                    let (open, close) = ("[".repeat(brackets), "]".repeat(brackets - 1));
                    let text = format!("a = {open}{inside}{close}\n= {{{}a = 1{}", format!("{key} = {{").repeat(78), "}".repeat(79));
                    let found = check(&text, 0);
                    assert!(brackets + more <= 80 || found.is_none(), "{brackets} {inside}: {found:?}");
                }
            }
            for names in [79, 80, 81, 82, 83, 257] {
                let key = vec!["k"; names].join(".");
                for text in
                    [format!("{key} = 1"), format!("a = {{{key} = 1}}"), format!("a = [{{{key} {{"), format!("[{key}]"), format!("[[{key}")]
                {
                    assert_eq!(check(&text, 162).is_some(), names <= 80, "{names}: {text}");
                }
            }
            // Many keys without a value are not one long key.
            for text in ["word\n", "word ", "word.\n", "a.b.c {", "[a.b.c\n"] {
                assert!(text.contains('{') || check(&text.repeat(300), 162).is_some(), "{text:?}");
                assert!(check(&text.repeat(80), 162).is_some(), "{text:?}");
            }
        });
    }

    /// Random texts, and random pieces many times in a row, which is how a small mistake would become a deep one.
    #[test]
    fn never_less_than_what_is_built() {
        const PIECES: &[&str] = &[
            ".",
            ".",
            ".",
            ".",
            "=",
            "=",
            "=",
            " = ",
            ",",
            ",",
            "{",
            "{",
            "{",
            "}",
            "}",
            "[",
            "[",
            "]",
            "]",
            "\n",
            "\n",
            " ",
            "# x = { [ .\n",
            "#",
            "'",
            "\"",
            "'''",
            "\"\"\"",
            "'a.b'",
            "\"{\"",
            "1",
            "1.5",
            "true",
            "\\",
            "a.b.c",
            "a.b = {",
            " = [",
            "\n= {",
            "\r\n",
            "2026-01-31",
            "é",
        ];
        fn some(random: &mut impl FnMut(usize) -> usize, names: &mut usize, most: usize) -> String {
            let mut text = String::new();
            for _ in 0..random(most) {
                // Another name each time, so that few are there twice and dropped.
                if random(3) == 0 {
                    *names += 1;
                    text += &format!("k{names}");
                } else {
                    text += PIECES[random(PIECES.len())];
                }
            }
            text
        }
        with_much_stack(|| {
            let mut random = random();
            let (mut deep, mut refused, mut names) = (0, 0, 0);
            for round in 0..40_000 {
                let [start, piece, end] = [8, 10, 12].map(|most| some(&mut random, &mut names, most));
                let text = if round % 40 == 1 {
                    // About as many brackets or names as `toml` takes, mistakes inside of them, and then what would be thousands of levels
                    let near = 70 + random(20);
                    let first = match random(3) {
                        0 => ["[", "{a = ", "[{a = ", "{a.b = ["][random(4)].repeat(near / [1, 1, 2, 2][random(4)]),
                        1 => vec!["a"; near].join("."),
                        _ => format!("{}{{{} = ", "[".repeat(near), vec!["a"; 70 + random(20)].join(".")),
                    };
                    let close = ["]", "}", "}]", "]}", ""][random(5)].repeat(near - random(4));
                    let (key, open) = (vec!["a"; 1 + random(85)].join("."), [" = {", " {", "\n= {", " = [{"][random(4)]);
                    let again = format!("{key}{open}").repeat(random(85));
                    format!("a = {first}{piece}{close}{}{again}{end}", ["\n= {", "\nb = {", ", = {", "{"][random(4)])
                } else if round % 4 == 0 {
                    // A key, anything, and what opens the next level
                    let (key, open) = (vec!["a"; 1 + random(12)].join("."), ["{", "= {", "= [", "= [{", "\n= {"][random(5)]);
                    let noise = some(&mut random, &mut names, 4);
                    format!("a = {{{}{end}", format!("{key}{noise}{open}").repeat(1 + random(60)))
                } else {
                    format!("{start}{}{end}", piece.repeat([1, 1, 2, 5, 90][random(5)]))
                };
                let mut header = false;
                parse_document(
                    &Source::new(&text).lex().into_vec(),
                    &mut |event: Event| header |= matches!(event.kind(), EventKind::StdTableOpen | EventKind::ArrayTableOpen),
                    &mut (),
                );
                // Each name in a header can be a table in a list.
                match check(&text, if header { 162 } else { 0 }) {
                    Some(found) => deep += usize::from(found > 80),
                    None => refused += 1,
                }
            }
            assert!(deep > 500 && refused > 300, "{deep} {refused}");
        });
    }

    /// Texts without a mistake, where the count is exact.
    #[test]
    fn exact_without_mistakes() {
        fn value(random: &mut impl FnMut(usize) -> usize, left: usize) -> String {
            let kind = if left == 0 { 0 } else { random(5) };
            let items: Vec<String> = (0..random(4)).map(|_| if kind == 0 { String::new() } else { value(random, left - 1) }).collect();
            match kind {
                0 => ["1.5", "'[{.='", "\"\\\"{\"", "2026-01-31", "'''\n{ a.b = [\n'''"][random(5)].to_string(),
                1 | 2 => format!("[{}]", items.join([",", " , ", ", # ]\n"][random(3)])),
                _ => format!("{{{}}}", keys(random, &items).join(", ")),
            }
        }
        fn keys(random: &mut impl FnMut(usize) -> usize, values: &[String]) -> Vec<String> {
            let dots = |n: usize| [".b", " . 'c.d'", ".\"=\""][n % 3].repeat(n);
            values.iter().enumerate().map(|(i, v)| format!("k{i}{} = {v}", dots(random(7)))).collect()
        }
        with_much_stack(|| {
            let mut random = random();
            let mut deepest = 0;
            for _ in 0..5000 {
                let values: Vec<String> = (0..random(4)).map(|_| value(&mut random, 9)).collect();
                let text = keys(&mut random, &values).join("\n");
                assert!(built(&text).1.is_empty(), "{text}");
                deepest = deepest.max(check(&text, 0).unwrap());
            }
            assert!(deepest > 30, "{deepest}");
        });
    }
}
