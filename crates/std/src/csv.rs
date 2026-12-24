//! CSV with a header. The separator is always a comma, and nothing is guessed about the fields: their type comes from the program.
use crate::read::{enum_value, expected, names, plan, variant, At, Bad, Fields, Kind, Plan, Reading, Step};
use crate::share::{Name, Names, Pool};
use crate::{bad, count, kind, maps::describe, quote, room, scan, show, strings};
use indexmap::IndexSet;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use tanda_core::value::{Key, Record};
use tanda_core::{Error, Type, Value};

struct Reader<'a> {
    text: &'a str,
    pos: usize,
    line: usize,
}

impl<'a> Reader<'a> {
    /// The next row that is not empty, into `row`. Says in which line it starts, or 0 at the end of the text.
    fn row(&mut self, row: &mut Vec<Cow<'a, str>>) -> Result<usize, Error> {
        row.clear();
        let bytes = self.text.as_bytes();
        while let Some(b'\n' | b'\r') = bytes.get(self.pos) {
            self.end_of_line();
        }
        if self.pos == bytes.len() {
            return Ok(0);
        }
        let first = self.line;
        loop {
            row.push(self.field()?);
            match bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(_) => {
                    self.end_of_line();
                    return Ok(first);
                }
                None => return Ok(first),
            }
        }
    }

    /// A line ends with CR LF, LF or CR.
    fn end_of_line(&mut self) {
        let crlf = self.text.as_bytes()[self.pos..].starts_with(b"\r\n");
        self.pos += if crlf { 2 } else { 1 };
        self.line += 1;
    }

    fn field(&mut self) -> Result<Cow<'a, str>, Error> {
        let (text, bytes) = (self.text, self.text.as_bytes());
        if bytes.get(self.pos) != Some(&b'"') {
            let start = self.pos;
            let end = scan::field_end(bytes, start);
            self.pos = end;
            return Ok(Cow::Borrowed(&text[start..end]));
        }
        let first = self.line;
        let mut out = String::new();
        let mut start = self.pos + 1;
        loop {
            let Some(end) = text[start..].find('"').map(|n| start + n) else {
                return Err(bad(format!("CSV line {first}: a quoted field has no end")));
            };
            let part = &text[start..end];
            self.line += part.bytes().enumerate().filter(|(i, b)| *b == b'\n' || (*b == b'\r' && bytes[start + i + 1] != b'\n')).count();
            self.pos = end + 1;
            match bytes.get(self.pos) {
                Some(b'"') => {
                    out.push_str(part);
                    out.push('"');
                    start = end + 2;
                }
                None | Some(b',' | b'\n' | b'\r') => {
                    return Ok(if out.is_empty() { Cow::Borrowed(part) } else { Cow::Owned(out + part) });
                }
                Some(_) => {
                    return Err(bad(format!(
                        "CSV line {}: text after the closing quote of a field; a quote inside is written \"\"",
                        self.line
                    )))
                }
            }
        }
    }
}

/// Where the values of a row go.
enum Row<'a> {
    /// The field that stands in each column, if the type has it
    Record(&'a Fields<'a>, Vec<Option<usize>>),
    Map(&'a Plan<'a>),
}

/// Texts that are kept for one column, to share them
const TEXTS: usize = 256;

/// A column whose place and type are known
struct Column<'a> {
    /// Nobody asked for it when there is none
    goal: Option<(usize, &'a Plan<'a>)>,
    texts: Pool,
}

/// The next row straight into its record, when everything in it is as it should be. Otherwise None, and the row has to be read again in
/// the usual way, which finds out what is wrong, or that this was the last one.
fn record(reader: &mut Reader, columns: &mut [Column], fields: &Fields) -> Option<Value> {
    let bytes = reader.text.as_bytes();
    while let Some(b'\n' | b'\r') = bytes.get(reader.pos) {
        reader.end_of_line();
    }
    if reader.pos == bytes.len() {
        return None;
    }
    // A field without a column stays None: the type allows it, or the header was refused.
    let mut values = vec![Value::None; fields.plans.len()];
    let last = columns.len() - 1;
    for (i, column) in columns.iter_mut().enumerate() {
        let text = reader.field().ok()?;
        if let Some((at, plan)) = column.goal {
            values[at] = match &plan.kind {
                Kind::Str => Value::Str(column.texts.text(&text)),
                _ => field(&text, plan).ok()?,
            };
        }
        match bytes.get(reader.pos) {
            Some(b',') if i < last => reader.pos += 1,
            Some(b'\n' | b'\r') if i == last => reader.end_of_line(),
            None if i == last => {}
            _ => return None,
        }
    }
    Some(Value::Record(Arc::new(Record { name: fields.name.clone(), names: fields.names.clone(), fields: values })))
}

/// `ty` is the type of one row, `{Str: Str}` when there is none.
pub fn read(text: &str, ty: Option<&Type>) -> Result<Value, Error> {
    let text_map = Type::Map(Box::new(Type::Str), Box::new(Type::Str));
    let ty = ty.unwrap_or(&text_map);
    let plan = plan(ty)?;
    let mut reader = Reader { text: text.strip_prefix('\u{feff}').unwrap_or(text), pos: 0, line: 1 };
    let mut row = vec![];
    if reader.row(&mut row)? == 0 {
        return Ok(Value::list(vec![]));
    }
    let header: Vec<Arc<str>> = row.iter().map(|name| Arc::from(&**name)).collect();
    let mut seen = HashSet::new();
    if let Some(name) = header.iter().find(|name| !seen.insert(&***name)) {
        return Err(bad(format!("CSV: the column {} is there twice", quote(name))));
    }
    let text_plan = Plan { ty: &Type::Str, kind: Kind::Str };
    let kind = match &plan.kind {
        Kind::Record(fields) => {
            for (name, plan) in fields.names.iter().zip(&fields.plans) {
                simple(plan).at(|| Step::Name(name.to_string())).map_err(|e| e.error())?;
                if !matches!(plan.kind, Kind::Option(_)) && !seen.contains(&**name) {
                    let there = names(header.iter().map(|n| n.to_string()));
                    return Err(bad(format!("CSV has no column {name:?}, only {there}")));
                }
            }
            Row::Record(fields, header.iter().enumerate().map(|(i, name)| fields.index(name, i)).collect())
        }
        Kind::Json => Row::Map(&text_plan),
        Kind::Map(k, v) if matches!(k.kind, Kind::Str) => {
            simple(v).map_err(|e| e.error())?;
            Row::Map(v)
        }
        _ => return Err(bad(format!("a row of CSV is a record or {{Str: Str}}, not {ty}"))),
    };
    let shared = Names::new(text.len());
    let title: Vec<Name> = header.iter().map(|name| shared.name(name.clone())).collect();
    let mut columns: Vec<Column> = match &kind {
        Row::Record(fields, places) if !scan::simply() => {
            let goal = |place: &Option<usize>| place.map(|i| (i, &fields.plans[i]));
            places.iter().map(|place| Column { goal: goal(place), texts: Pool::new(TEXTS, text.len()) }).collect()
        }
        _ => vec![],
    };
    let mut rows = vec![];
    loop {
        if let (Row::Record(fields, _), false) = (&kind, columns.is_empty()) {
            let mut before = (reader.pos, reader.line);
            while let Some(value) = record(&mut reader, &mut columns, fields) {
                count(rows.len() + 1)?;
                rows.push(value);
                before = (reader.pos, reader.line);
            }
            (reader.pos, reader.line) = before;
        }
        let line = reader.row(&mut row)?;
        if line == 0 {
            return Ok(Value::list(rows));
        }
        if row.len() != header.len() {
            return Err(bad(format!("CSV line {line}: {} fields, and the header has {}", row.len(), header.len())));
        }
        count(rows.len() + 1)?;
        let value = value(&title, &shared, &row, &kind).at(|| Step::Index(rows.len()));
        rows.push(value.map_err(|e| {
            let error = e.error();
            Error { msg: format!("{} (line {line})", error.msg), ..error }
        })?);
    }
}

/// Refuses types that one field cannot hold.
fn simple(plan: &Plan) -> Reading<()> {
    match &plan.kind {
        Kind::Str | Kind::Int | Kind::Float | Kind::Bool | Kind::Json => Ok(()),
        Kind::Option(inner) if !matches!(inner.kind, Kind::Option(_)) => simple(inner),
        Kind::Enum(of, _) if of.variants.iter().all(|(_, args)| args.is_empty()) => Ok(()),
        _ => Err(Bad::new(format!("a field of CSV cannot be {}", plan.ty))),
    }
}

fn value(header: &[Name], shared: &Names, row: &[Cow<str>], kind: &Row) -> Reading<Value> {
    match kind {
        Row::Record(fields, places) => {
            let mut found = vec![None; fields.plans.len()];
            for ((place, text), name) in places.iter().zip(row).zip(header) {
                if let Some(i) = place {
                    found[*i] = Some(field(text, &fields.plans[*i]).at(|| Step::Name(name.text.to_string()))?);
                }
            }
            fields.build(found, &mut std::iter::empty())
        }
        Row::Map(plan) => {
            let mut map = shared.map(row.len());
            for (name, text) in header.iter().zip(row) {
                let value = field(text, plan).at(|| Step::Name(name.text.to_string()))?;
                Names::put(&mut map, name.clone(), value);
            }
            Ok(Value::Map(Arc::new(map)))
        }
    }
}

fn field(text: &str, plan: &Plan) -> Reading<Value> {
    let value = match &plan.kind {
        Kind::Str | Kind::Json => Some(Value::str(text)),
        Kind::Int => strings::parse_int(text).map(Value::Int),
        Kind::Float => strings::parse_float(text).map(Value::Float),
        Kind::Bool => match text.trim() {
            "true" | "True" | "TRUE" => Some(Value::Bool(true)),
            "false" | "False" | "FALSE" => Some(Value::Bool(false)),
            _ => None,
        },
        Kind::Option(_) if text.is_empty() => Some(Value::None),
        Kind::Option(inner) => return field(text, inner).map(Value::some),
        Kind::Enum(of, _) => return enum_value(of, variant(of, text)?, vec![]),
        _ => None,
    };
    value.ok_or_else(|| expected(plan.ty, &quote(text)))
}

/// From records, or from maps with text as keys, where a key that a row does not have leaves its field empty.
pub fn write(rows: &[Value]) -> Result<String, Error> {
    let mut out = String::new();
    let mut columns: IndexSet<Key> = IndexSet::new();
    for (i, row) in rows.iter().enumerate() {
        match row {
            Value::Record(r) if i == 0 => columns.extend(r.names.iter().map(|n| Key(Value::Str(n.clone())))),
            Value::Record(_) => {}
            Value::Map(map) => {
                if let Some(key) = map.keys().find(|k| !matches!(k.0, Value::Str(_))) {
                    return Err(bad(format!("a column of CSV needs a name, this is {}", kind(&key.0))));
                }
                if map.len() != columns.len() || !map.keys().all(|k| columns.contains(k)) {
                    columns.extend(map.keys().cloned());
                }
            }
            other => return Err(bad(format!("a row of CSV is a record or a map, this is {}", kind(other)))),
        }
    }
    if rows.is_empty() {
        return Ok(out);
    }
    if columns.is_empty() {
        return Err(bad("rows without fields cannot be CSV"));
    }
    line(&mut out, columns.iter().map(|c| &c.0).map(Some), 0)?;
    for (i, row) in rows.iter().enumerate() {
        match row {
            Value::Record(r) if r.fields.len() == columns.len() => line(&mut out, r.fields.iter().map(Some), i + 1)?,
            Value::Map(map) => line(&mut out, columns.iter().map(|c| map.get(c)), i + 1)?,
            _ => return Err(bad("the rows of CSV do not have the same fields")),
        }
        room(out.len())?;
    }
    Ok(out)
}

fn line<'a>(out: &mut String, cells: impl Iterator<Item = Option<&'a Value>>, row: usize) -> Result<(), Error> {
    let start = out.len();
    let mut more = false;
    for value in cells {
        if more {
            out.push(',');
        }
        cell(out, value.unwrap_or(&Value::None)).map_err(|e| Error { msg: format!("row {row}: {}", e.msg), ..e })?;
        more = true;
    }
    // A line with nothing in it would be skipped by readers.
    if out.len() == start {
        out.push_str("\"\"");
    }
    out.push('\n');
    Ok(())
}

fn cell(out: &mut String, value: &Value) -> Result<(), Error> {
    match value {
        Value::Some(v) => cell(out, v)?,
        Value::None | Value::Null => {}
        Value::Str(s) => put(out, s),
        Value::Float(x) => show::float(out, *x),
        Value::Int(x) => show::int(out, *x),
        Value::Bool(x) => out.push_str(if *x { "true" } else { "false" }),
        Value::Enum(e) if e.args.is_empty() => put(out, &e.of.variants[e.variant as usize].0),
        other => return Err(bad(format!("a field of CSV cannot be {}; to_json() makes text of it", describe(other)))),
    }
    Ok(())
}

fn put(out: &mut String, text: &str) {
    if scan::needs_quotes(text) {
        out.push('"');
        out.push_str(&text.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(text);
    }
}
