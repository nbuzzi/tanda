//! Reading TOML into data. Dates and times become text.
use crate::bad;
use std::sync::Arc;
use tanda_core::value::{Key, MAX_LEVELS};
use tanda_core::{Error, Value};
use toml_parser::decoder::Encoding;
use toml_parser::parser::{parse_document, EventReceiver, RecursionGuard};
use toml_parser::{ErrorSink, Source, Span};

pub fn read(text: &str) -> Result<Value, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if levels(text) > MAX_LEVELS {
        return Err(too_deep());
    }
    let table: toml::Table = toml::from_str(text).map_err(|e| problem(text, &e))?;
    data(toml::Value::Table(table), 1)
}

fn too_deep() -> Error {
    Error::new("R009", format!("TOML nested deeper than {MAX_LEVELS} levels"))
}

/// How deep one value is with its key, without the header above it. The parser of `toml` has a limit for the brackets and another one for
/// the names in a key, so with both a short text makes thousands of levels, and it calls itself for each of them when it lets go of them,
/// also when it refuses the text. So this has to be known before. It counts what that parser builds from, the events, and not what is
/// written: after a mistake they are not what one would expect. For a text without mistakes it is exact, and never less than what is built.
fn levels(text: &str) -> usize {
    let mut levels = Levels::default();
    // Not the limit of `toml`, which a program can turn off with a feature of that crate.
    let mut guard = RecursionGuard::new(&mut levels, MAX_LEVELS as u32);
    parse_document(&Source::new(text).lex().into_vec(), &mut guard, &mut ());
    while !levels.around.is_empty() {
        levels.close();
    }
    levels.here.levels()
}

#[derive(Default)]
struct Levels {
    around: Vec<Open>,
    here: Open,
    /// The next name belongs to the key before it.
    dotted: bool,
}

/// A table or an array that is not closed yet
#[derive(Default)]
struct Open {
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
        *self = Open { deepest: self.deepest.max(self.path + self.value), ..Open::default() };
    }

    fn levels(&self) -> usize {
        1 + self.deepest.max(self.path + self.value)
    }
}

impl Levels {
    fn open(&mut self) -> bool {
        self.around.push(std::mem::take(&mut self.here));
        true
    }

    fn close(&mut self) {
        if let Some(around) = self.around.pop() {
            let inside = std::mem::replace(&mut self.here, around).levels();
            self.here.value = self.here.value.max(inside);
        }
    }
}

impl EventReceiver for Levels {
    fn inline_table_open(&mut self, _: Span, _: &mut dyn ErrorSink) -> bool {
        self.open()
    }

    fn array_open(&mut self, _: Span, _: &mut dyn ErrorSink) -> bool {
        self.open()
    }

    fn inline_table_close(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.close();
    }

    fn array_close(&mut self, _: Span, _: &mut dyn ErrorSink) {
        self.close();
    }

    fn simple_key(&mut self, _: Span, _: Option<Encoding>, _: &mut dyn ErrorSink) {
        if std::mem::take(&mut self.dotted) {
            self.here.names += 1;
            self.here.path = self.here.path.max(self.here.names);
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
    // Its own limits, for brackets and for the names in a key
    if ["cannot recurse further; max recursion depth met", "recursion limit"].contains(&error.message()) {
        return Error::new("R009", "TOML nested deeper than 80 levels in one value or one key");
    }
    let place = error.span().map_or(String::new(), |span| {
        let (line, column) = tanda_core::Span::new(span.start, span.end).place(text);
        format!(" {line}:{column}")
    });
    bad(format!("TOML{place}: {}", error.message().replace('\n', ", ")))
}

/// `depth` is how many lists and maps there are with this one, if it is one.
fn data(value: toml::Value, depth: usize) -> Result<Value, Error> {
    if depth > MAX_LEVELS && matches!(value, toml::Value::Array(_) | toml::Value::Table(_)) {
        return Err(too_deep());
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
            Value::Map(Arc::new(map.into_iter().map(entry).collect::<Result<_, Error>>()?))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use toml::de::{DeTable, DeValue};
    use toml_parser::parser::{Event, EventKind};

    /// How deep is what `toml` builds from a text, also from one that it refuses, and whether it takes it.
    fn built(text: &str) -> (usize, bool) {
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
        (deepest, errors.is_empty())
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
                let (levels, (found, _)) = (levels(&text), built(&text));
                assert!(levels >= found, "{between:?}: {levels} < {found}");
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
            let (mut deep, mut names) = (0, 0);
            for round in 0..40_000 {
                let [start, piece, end] = [8, 10, 12].map(|most| some(&mut random, &mut names, most));
                let text = if round % 4 == 0 {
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
                let (levels, (found, fine)) = (levels(&text), built(&text));
                // Each name in a header can be a table in a list.
                let above = if header { 162 } else { 0 };
                assert!(levels + above >= found, "{levels} < {found}: {text:?}");
                assert!(!fine || header || levels == found, "{levels} and {found}: {text:?}");
                deep += usize::from(found > 80);
            }
            assert!(deep > 500, "{deep}");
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
                let (found, fine) = built(&text);
                assert!(fine && levels(&text) == found, "{} and {found}, {fine}: {text}", levels(&text));
                deepest = deepest.max(found);
            }
            assert!(deepest > 30, "{deepest}");
        });
    }
}
