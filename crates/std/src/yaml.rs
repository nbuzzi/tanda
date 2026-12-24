//! YAML 1.2, read into data and written from it.
//!
//! `no`, `on`, dates and `1_000` are text, and so is `007`, whose zeros would be lost as a number. Keys are always text, as they are
//! written. Anchors and `<<` work. A key twice, a second document and tags for own types are errors.
use crate::{bad, quote, show, MAX_ITEMS};
use indexmap::map::Entry;
use std::collections::HashMap;
use std::str::Chars;
use std::sync::Arc;
use tanda_core::value::{Key, Map, MAX_LEVELS};
use tanda_core::{Error, Value};
use yaml_rust2::parser::{Event, Parser, Tag};
use yaml_rust2::scanner::{Marker, ScanError, TScalarStyle};

pub fn read(text: &str) -> Result<Value, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader { parser: Parser::new_from_str(text), anchors: HashMap::new(), nodes: 0, deepest: 0 };
    let mut value = None;
    loop {
        match reader.next()? {
            (Event::StreamEnd, _) => return Ok(value.unwrap_or(Value::Null)),
            (Event::DocumentStart, mark) => {
                if value.is_some() {
                    return Err(at(&mark, "a second document; split the text at the lines with ---"));
                }
                let first = reader.next()?;
                value = Some(reader.node(first, 0)?);
            }
            _ => {}
        }
    }
}

fn at(mark: &Marker, msg: &str) -> Error {
    bad(format!("YAML {}:{}: {msg}", mark.line(), mark.col() + 1))
}

struct Reader<'a> {
    parser: Parser<Chars<'a>>,
    anchors: HashMap<usize, Anchor>,
    nodes: usize,
    /// The deepest level of the value that is being read
    deepest: usize,
}

#[derive(Clone)]
struct Anchor {
    value: Value,
    /// How many values are in it
    nodes: usize,
    /// How many levels are inside of it
    levels: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<(Event, Marker), Error> {
        self.parser.next_token().map_err(|e: ScanError| match e.info() {
            // It counts brackets in a byte.
            "recursion limit exceeded" => Error::new("R009", "YAML nested deeper than 255 levels in brackets"),
            info => at(e.marker(), info),
        })
    }

    /// `depth` is how many lists and maps are around it.
    fn node(&mut self, (event, mark): (Event, Marker), depth: usize) -> Result<Value, Error> {
        let (before, outer) = (self.nodes, std::mem::replace(&mut self.deepest, depth));
        self.grow(1)?;
        let (value, anchor) = match event {
            Event::Alias(id) => {
                let anchor = self.anchors.get(&id).cloned().ok_or_else(|| at(&mark, "an alias inside of its own anchor"))?;
                self.grow(anchor.nodes)?;
                // An alias inside of an anchor inside of another one: each of them may be deep.
                self.reach(depth + anchor.levels)?;
                self.deepest = self.deepest.max(outer);
                return Ok(anchor.value);
            }
            Event::Scalar(text, style, anchor, tag) => (scalar(text, style, tag).map_err(|e| at(&mark, &e))?, anchor),
            Event::SequenceStart(anchor, tag) => {
                plain_tag(tag, "seq").map_err(|e| at(&mark, &e))?;
                self.reach(depth + 1)?;
                let mut items = vec![];
                loop {
                    let next = self.next()?;
                    if next.0 == Event::SequenceEnd {
                        break (Value::list(items), anchor);
                    }
                    items.push(self.node(next, depth + 1)?);
                }
            }
            Event::MappingStart(anchor, tag) => {
                plain_tag(tag, "map").map_err(|e| at(&mark, &e))?;
                self.reach(depth + 1)?;
                (self.map(depth)?, anchor)
            }
            _ => return Err(at(&mark, "expected a value")),
        };
        if anchor > 0 {
            let anchored = Anchor { value: value.clone(), nodes: self.nodes - before, levels: self.deepest - depth };
            self.anchors.insert(anchor, anchored);
        }
        self.deepest = self.deepest.max(outer);
        Ok(value)
    }

    /// So many lists and maps are inside of each other here.
    fn reach(&mut self, depth: usize) -> Result<(), Error> {
        if depth > MAX_LEVELS {
            return Err(Error::new("R009", format!("YAML nested deeper than {MAX_LEVELS} levels")));
        }
        self.deepest = self.deepest.max(depth);
        Ok(())
    }

    /// Aliases inside of aliases can stand for more values than fit in memory.
    fn grow(&mut self, by: usize) -> Result<(), Error> {
        self.nodes = self.nodes.saturating_add(by);
        if self.nodes > MAX_ITEMS {
            return Err(Error::new("R009", format!("YAML with more than {MAX_ITEMS} values")));
        }
        Ok(())
    }

    fn map(&mut self, depth: usize) -> Result<Value, Error> {
        let mut map = Map::default();
        let mut merged = vec![];
        loop {
            let (event, mark) = self.next()?;
            let (name, merge) = match event {
                Event::MappingEnd => break,
                Event::Scalar(text, style, anchor, _) => {
                    let merge = text == "<<" && style == TScalarStyle::Plain;
                    let name = Value::str(text);
                    if anchor > 0 {
                        self.anchors.insert(anchor, Anchor { value: name.clone(), nodes: 1, levels: 0 });
                    }
                    (name, merge)
                }
                Event::Alias(id) => match self.anchors.get(&id) {
                    Some(Anchor { value: name @ Value::Str(_), .. }) => (name.clone(), false),
                    _ => return Err(at(&mark, "a key has to be text")),
                },
                _ => return Err(at(&mark, "a key has to be text")),
            };
            let next = self.next()?;
            let value = self.node(next, depth + 1)?;
            if merge {
                match value {
                    Value::Map(_) => merged.push(value),
                    Value::List(items) if items.iter().all(|v| matches!(v, Value::Map(_))) => merged.extend(items.iter().cloned()),
                    _ => return Err(at(&mark, "<< takes a map or a list of maps")),
                }
                continue;
            }
            match map.entry(Key(name)) {
                Entry::Vacant(entry) => drop(entry.insert(value)),
                Entry::Occupied(entry) => {
                    return Err(at(&mark, &format!("the key {} is there twice", quote(&crate::text(&entry.key().0)))))
                }
            }
        }
        for from in &merged {
            if let Value::Map(from) = from {
                show::go_on(1 + from.len())?;
                for (key, value) in from.iter() {
                    map.entry(key.clone()).or_insert_with(|| value.clone());
                }
            }
        }
        Ok(Value::Map(Arc::new(map)))
    }
}

/// The name of a tag of YAML itself such as `!!str`. `!` alone asks for text.
fn tag_name(tag: &Tag) -> Result<&str, String> {
    match (&*tag.handle, &*tag.suffix) {
        ("!!" | "tag:yaml.org,2002:", name) => Ok(name),
        ("", "!") | ("!", "") => Ok("str"),
        (handle, name) => Err(format!("the tag {handle}{name} is not supported")),
    }
}

fn plain_tag(tag: Option<Tag>, allowed: &str) -> Result<(), String> {
    match tag.as_ref().map(tag_name).transpose()? {
        Some(name) if name != allowed => Err(format!("the tag !!{name} does not fit here")),
        _ => Ok(()),
    }
}

fn scalar(text: String, style: TScalarStyle, tag: Option<Tag>) -> Result<Value, String> {
    let Some(tag) = &tag else {
        return if style == TScalarStyle::Plain { plain(&text) } else { Ok(Value::str(text)) };
    };
    match (tag_name(tag)?, plain(&text)) {
        ("str", _) => Ok(Value::str(text)),
        ("null", Ok(Value::Null)) => Ok(Value::Null),
        ("bool", Ok(v @ Value::Bool(_))) | ("int", Ok(v @ Value::Int(_))) | ("float", Ok(v @ Value::Float(_))) => Ok(v),
        ("float", Ok(Value::Int(x))) => Ok(Value::Float(x as f64)),
        (name, _) => Err(format!("{} is not !!{name}", quote(&text))),
    }
}

/// What a scalar without quotes is.
fn plain(text: &str) -> Result<Value, String> {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Ok(Value::Null),
        "true" | "True" | "TRUE" => return Ok(Value::Bool(true)),
        "false" | "False" | "FALSE" => return Ok(Value::Bool(false)),
        ".nan" | ".NaN" | ".NAN" => return Ok(Value::Float(f64::NAN)),
        _ => {}
    }
    let large = || format!("{text} does not fit in Int; quotes make it text");
    for (prefix, base) in [("0x", 16), ("0o", 8)] {
        if let Some(digits) = text.strip_prefix(prefix).filter(|d| !d.is_empty() && d.chars().all(|c| c.is_digit(base))) {
            return i64::from_str_radix(digits, base).map(Value::Int).map_err(|_| large());
        }
    }
    let number = text.strip_prefix(['-', '+']).unwrap_or(text);
    if matches!(number, ".inf" | ".Inf" | ".INF") {
        return Ok(Value::Float(if text.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }));
    }
    let zeros = number.len() > 1 && number.starts_with('0') && number.as_bytes()[1].is_ascii_digit();
    if zeros || !number.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return Ok(Value::str(text));
    }
    if number.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().map(Value::Int).map_err(|_| large());
    }
    match text.parse::<f64>() {
        Ok(x) if x.is_finite() => Ok(Value::Float(x)),
        Ok(_) => Err(format!("{text} does not fit in Float; quotes make it text")),
        Err(_) => Ok(Value::str(text)),
    }
}

/// Writes data. Text gets quotes whenever a reader of YAML 1.1 or 1.2 could take it for something else.
pub fn write(data: &Value) -> Result<String, Error> {
    let mut out = String::new();
    match data {
        Value::Map(map) if !map.is_empty() => write_map(&mut out, map, 0, false)?,
        Value::List(items) if !items.is_empty() => write_list(&mut out, items, 0, false)?,
        other => {
            put(&mut out, other);
            out.push('\n');
        }
    }
    Ok(out)
}

fn spaces(out: &mut String, n: usize) {
    out.extend(std::iter::repeat_n(' ', n));
}

/// `inline`: the first line continues one that already has its indentation.
fn write_map(out: &mut String, map: &Map, indent: usize, inline: bool) -> Result<(), Error> {
    show::go_on(1 + map.len())?;
    for (i, (key, value)) in map.iter().enumerate() {
        if i > 0 || !inline {
            spaces(out, indent);
        }
        let start = out.len();
        put(out, &key.0);
        // A key on one line may have 1024 characters at most.
        if out.len() - start > 1000 {
            out.insert_str(start, "? ");
            out.push('\n');
            spaces(out, indent);
        }
        out.push(':');
        match value {
            Value::Map(map) if !map.is_empty() => {
                out.push('\n');
                write_map(out, map, indent + 2, false)?;
            }
            Value::List(items) if !items.is_empty() => {
                out.push('\n');
                write_list(out, items, indent + 2, false)?;
            }
            other => {
                out.push(' ');
                line(out, other, indent + 2);
            }
        }
        crate::room(out.len())?;
    }
    Ok(())
}

fn write_list(out: &mut String, items: &[Value], indent: usize, inline: bool) -> Result<(), Error> {
    show::go_on(1 + items.len())?;
    for (i, value) in items.iter().enumerate() {
        if i > 0 || !inline {
            spaces(out, indent);
        }
        out.push_str("- ");
        match value {
            Value::Map(map) if !map.is_empty() => write_map(out, map, indent + 2, true)?,
            Value::List(items) if !items.is_empty() => write_list(out, items, indent + 2, true)?,
            other => line(out, other, indent + 2),
        }
        crate::room(out.len())?;
    }
    Ok(())
}

/// A simple value and the end of its line. Text of several lines becomes a block with `|` when that keeps it exactly.
fn line(out: &mut String, value: &Value, indent: usize) {
    match value {
        Value::Str(text) if fits_block(text) => {
            let ends = text.len() - text.trim_end_matches('\n').len();
            out.push_str(match ends {
                0 => "|-\n",
                1 => "|\n",
                _ => "|+\n",
            });
            for line in text.strip_suffix('\n').unwrap_or(text).split('\n') {
                if !line.is_empty() {
                    spaces(out, indent);
                    out.push_str(line);
                }
                out.push('\n');
            }
        }
        other => {
            put(out, other);
            out.push('\n');
        }
    }
}

fn fits_block(text: &str) -> bool {
    text.contains('\n')
        && !text.starts_with(['\n', ' '])
        && text.lines().all(|l| l.is_empty() || (!l.trim().is_empty() && !l.starts_with('\t')))
        && !text.chars().any(|c| c != '\n' && c != '\t' && special(c))
}

/// Characters that are safer as `\u`
fn special(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}')
}

fn put(out: &mut String, value: &Value) {
    match value {
        Value::Str(text) if is_safe(text) => out.push_str(text),
        Value::Str(text) => {
            let mut quoted = String::new();
            show::quoted(&mut quoted, text);
            for c in quoted.chars() {
                if special(c) {
                    out.push_str(&format!("\\u{:04x}", c as u32))
                } else {
                    out.push(c)
                }
            }
        }
        // YAML 1.1 only takes 1.0e+16 for a number, not 1e16 or 1e+16.
        Value::Float(x) => {
            let mut text = String::new();
            show::float(&mut text, *x);
            if let Some((digits, exponent)) = text.split_once('e') {
                let point = if digits.contains('.') { "" } else { ".0" };
                let sign = if exponent.starts_with(['-', '+']) { "" } else { "+" };
                text = format!("{digits}{point}e{sign}{exponent}");
            }
            out.push_str(&text);
        }
        Value::List(_) => out.push_str("[]"),
        Value::Map(_) => out.push_str("{}"),
        Value::Null => out.push_str("null"),
        other => out.push_str(&crate::text(other)),
    }
}

/// Text that every reader takes for the same text without quotes: begins with a letter, and is not a word with a meaning.
fn is_safe(text: &str) -> bool {
    const WORDS: &[&str] = &["null", "true", "false", "yes", "no", "on", "off", "y", "n"];
    let inside = |c: char| c.is_alphanumeric() || " _-./+@()%=,;'\"$^!?&<>|~*[]{}".contains(c);
    text.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '/')
        && !text.ends_with(' ')
        && text.chars().all(inside)
        && !WORDS.contains(&&*text.to_ascii_lowercase())
}
