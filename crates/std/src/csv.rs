//! CSV with a header. The separator is always a comma, and nothing is guessed about the fields: their type comes from the program.
use crate::read::{enum_value, expected, names, plan, variant, At, Bad, Fields, Kind, Plan, Reading, Step};
use crate::{bad, count, kind, maps::describe, quote, room, show, strings};
use indexmap::IndexSet;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use tanda_core::value::{Key, Map};
use tanda_core::{clock, Error, Type, Value};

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
            let end = bytes[start..].iter().position(|b| matches!(b, b',' | b'\n' | b'\r')).map_or(bytes.len(), |n| start + n);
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

/// `ty` is the type of one row, `{Str: Str}` when there is none.
pub fn read(text: &str, ty: Option<&Type>) -> Result<Value, Error> {
    let text_map = Type::Map(Box::new(Type::Str), Box::new(Type::Str));
    let mut rows = vec![];
    each_row(text, ty.unwrap_or(&text_map), |header, row, kind, place| {
        rows.push(place.fits(value(header, row, kind))?);
        Ok(())
    })?;
    Ok(Value::list(rows))
}

/// What is in a field. Only what is neither a number nor a text is a value.
pub enum Cell<'a> {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(&'a str),
    Other(Value),
}

/// Who takes records out of CSV without making values of them
pub trait Records {
    /// One more record. Fields for which there is no column are None.
    fn begin(&mut self) -> Result<(), Error>;
    /// The field at this position of the type. Each one comes at most once.
    fn put(&mut self, field: usize, cell: Cell) -> Result<(), Error>;
}

/// The same as `read` for a record type, with the same errors
pub fn read_records(text: &str, ty: &Type, to: &mut impl Records) -> Result<(), Error> {
    each_row(text, ty, |header, row, kind, place| {
        let Row::Record(fields, places) = kind else { return Err(bad(format!("{ty} is no record"))) };
        to.begin()?;
        for ((column, text), name) in places.iter().zip(row).zip(header) {
            if let Some(i) = column {
                let cell = cell_of(text, &fields.plans[*i]).at(|| Step::Name(name.to_string()));
                to.put(*i, place.fits(cell)?)?;
            }
        }
        Ok(())
    })
}

fn cell_of<'a>(text: &'a str, plan: &Plan) -> Reading<Cell<'a>> {
    let cell = match &plan.kind {
        Kind::Str => Some(Cell::Str(text)),
        Kind::Int => strings::parse_int(text).map(Cell::Int),
        Kind::Float => strings::parse_float(text).map(Cell::Float),
        Kind::Bool => match field(text, plan)? {
            Value::Bool(b) => Some(Cell::Bool(b)),
            _ => None,
        },
        _ => return field(text, plan).map(Cell::Other),
    };
    cell.ok_or_else(|| expected(plan.ty, &quote(text)))
}

/// Where a row is, for its errors
struct Place {
    row: usize,
    line: usize,
}

impl Place {
    fn fits<T>(&self, value: Reading<T>) -> Result<T, Error> {
        value.at(|| Step::Index(self.row)).map_err(|e| {
            let error = e.error();
            Error { msg: format!("{} (line {})", error.msg, self.line), ..error }
        })
    }
}

/// Calls `run` with the header and each row below it, which has as many fields.
fn each_row(text: &str, ty: &Type, mut run: impl FnMut(&[Arc<str>], &[Cow<str>], &Row, &Place) -> Result<(), Error>) -> Result<(), Error> {
    let plan = plan(ty)?;
    let mut reader = Reader { text: text.strip_prefix('\u{feff}').unwrap_or(text), pos: 0, line: 1 };
    let mut row = vec![];
    if reader.row(&mut row)? == 0 {
        return Ok(());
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
    let mut rows = 0;
    loop {
        let line = reader.row(&mut row)?;
        if line == 0 {
            return Ok(());
        }
        if row.len() != header.len() {
            return Err(bad(format!("CSV line {line}: {} fields, and the header has {}", row.len(), header.len())));
        }
        count(rows + 1)?;
        clock::work(1);
        run(&header, &row, &kind, &Place { row: rows, line })?;
        rows += 1;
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

fn value(header: &[Arc<str>], row: &[Cow<str>], kind: &Row) -> Reading<Value> {
    match kind {
        Row::Record(fields, places) => {
            let mut found = vec![None; fields.plans.len()];
            for ((place, text), name) in places.iter().zip(row).zip(header) {
                if let Some(i) = place {
                    found[*i] = Some(field(text, &fields.plans[*i]).at(|| Step::Name(name.to_string()))?);
                }
            }
            fields.build(found, &mut std::iter::empty())
        }
        Row::Map(plan) => {
            let mut map = Map::with_capacity_and_hasher(row.len(), Default::default());
            for (name, text) in header.iter().zip(row) {
                map.insert(Key(Value::Str(name.clone())), field(text, plan).at(|| Step::Name(name.to_string()))?);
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
        Value::Int(_) | Value::Bool(_) => out.push_str(&crate::text(value)),
        Value::Enum(e) if e.args.is_empty() => put(out, &e.of.variants[e.variant as usize].0),
        other => return Err(bad(format!("a field of CSV cannot be {}; to_json() makes text of it", describe(other)))),
    }
    Ok(())
}

fn put(out: &mut String, text: &str) {
    if text.contains([',', '"', '\n', '\r', '\u{feff}']) {
        out.push('"');
        out.push_str(&text.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(text);
    }
}
