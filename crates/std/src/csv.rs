//! CSV with a header. The separator is always a comma, and nothing is guessed about the fields: their type comes from the program.
use crate::read::{self, enum_value, expected, plan, variant, At, Bad, Fields, Kind, Plan, Reading, State, Step};
use crate::{bad, kind, maps::describe, quote, room, scan, show, MAX_ITEMS};
use indexmap::IndexSet;
use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write;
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

    /// The next row as the record that it is, when nothing about it is unusual: no field in quotes, as many fields as the header has,
    /// and every value of the kind that its field wants. Any other row is left where it is, for `row` and what comes after it to read
    /// or to refuse. A field that has no column was looked at with the header, and has its default value or None.
    fn record(&mut self, fields: &Fields, places: &[Option<usize>], columns: &mut [Column]) -> Option<Value> {
        let (text, bytes) = (self.text, self.text.as_bytes());
        while let Some(b'\n' | b'\r') = bytes.get(self.pos) {
            self.end_of_line();
        }
        if self.pos == bytes.len() {
            return None;
        }
        let mut values = fields.start();
        let mut start = self.pos;
        for (n, (place, column)) in places.iter().zip(columns).enumerate() {
            if bytes.get(start) == Some(&b'"') {
                return None;
            }
            let end = scan::in_csv(bytes, start);
            if let Some(i) = place {
                values[*i] = field(&text[start..end], &fields.plans[*i], column).ok()?;
            }
            let last = n + 1 == places.len();
            match bytes.get(end) {
                Some(b',') if !last => start = end + 1,
                Some(b'\n' | b'\r') | None if last => {
                    self.pos = end;
                    if end < bytes.len() {
                        self.end_of_line();
                    }
                    return Some(fields.record(values));
                }
                _ => return None,
            }
        }
        None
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
            let end = scan::in_csv(bytes, start);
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
    /// The hash of the name of each column, in maps of this state: the names are hashed once and not in every row.
    Map(&'a Plan<'a>, State, Vec<u64>),
}

/// How many texts a column keeps.
const KEPT: usize = 256;
/// After this many fields a column that found few of them again keeps nothing more.
const TRIAL: u32 = 256;

/// The texts that a column had lately. A column of few different texts, such as a country, has one text for all rows that share it.
#[derive(Default)]
struct Column {
    kept: Vec<Option<Arc<str>>>,
    tries: u32,
    hits: u32,
    off: bool,
}

impl Column {
    fn text(&mut self, text: &str) -> Arc<str> {
        if self.off || text.len() > 32 {
            return Arc::from(text);
        }
        if self.kept.is_empty() {
            self.kept.resize(KEPT, None);
        }
        let hash = text.bytes().fold(text.len(), |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b)));
        let slot = &mut self.kept[hash % KEPT];
        let hit = matches!(slot, Some(kept) if **kept == *text);
        if self.tries < TRIAL {
            self.tries += 1;
            self.hits += u32::from(hit);
            if self.tries == TRIAL && self.hits < TRIAL / 4 {
                (self.off, self.kept) = (true, vec![]);
                return Arc::from(text);
            }
        }
        match slot {
            Some(kept) if hit => kept.clone(),
            _ => slot.insert(Arc::from(text)).clone(),
        }
    }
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
            for (i, (name, plan)) in fields.names.iter().zip(&fields.plans).enumerate() {
                if fields.defaults.of(i).is_some() && !seen.contains(&**name) {
                    continue;
                }
                simple(plan).at(|| Step::Name(name.to_string())).map_err(|e| e.error())?;
                if !matches!(plan.kind, Kind::Option(_)) && !seen.contains(&**name) {
                    let there = read::names(header.iter().map(|n| n.to_string()));
                    return Err(bad(format!("CSV has no column {name:?}, only {there}")));
                }
            }
            Row::Record(fields, header.iter().enumerate().map(|(i, name)| fields.index(name, i)).collect())
        }
        Kind::Json => maps(&text_plan, &header),
        Kind::Map(k, v) if matches!(k.kind, Kind::Str) => {
            simple(v).map_err(|e| e.error())?;
            maps(v, &header)
        }
        _ => return Err(bad(format!("a row of CSV is a record or {{Str: Str}}, not {ty}"))),
    };
    if matches!(kind, Row::Map(..)) && header.len() > MAX_ITEMS {
        return Err(bad(format!("CSV line 1: a map of more than {MAX_ITEMS} values")));
    }
    let mut columns: Vec<Column> = header.iter().map(|_| Column::default()).collect();
    let mut rows = vec![];
    loop {
        if let Row::Record(fields, places) = &kind {
            // The row after the last one that fits is left to `row` below, which says its line.
            let record = if rows.len() < MAX_ITEMS { reader.record(fields, places, &mut columns) } else { None };
            if let Some(record) = record {
                clock::work(1);
                rows.push(record);
                continue;
            }
        }
        let line = reader.row(&mut row)?;
        if line == 0 {
            return Ok(Value::list(rows));
        }
        if row.len() != header.len() {
            return Err(bad(format!("CSV line {line}: {} fields, and the header has {}", row.len(), header.len())));
        }
        if rows.len() == MAX_ITEMS {
            return Err(bad(format!("CSV line {line}: a list of more than {MAX_ITEMS} values")));
        }
        clock::work(1);
        let value = value(&header, &row, &kind, &mut columns).at(|| Step::Index(rows.len()));
        rows.push(value.map_err(|e| {
            let error = e.error();
            Error { msg: format!("{} (line {line})", error.msg), ..error }
        })?);
    }
}

pub enum Cell<'a> {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(&'a str),
    Other(Value),
}

/// Who takes records out of CSV without making values of them
pub trait Records {
    /// One more record. Fields for which there is no column and no default value are None.
    fn begin(&mut self) -> Result<(), Error>;
    /// The field at this position of the type. Each one comes at most once.
    fn put(&mut self, field: usize, cell: Cell) -> Result<(), Error>;
}

/// The same as `read` for a record type, with the same errors
pub fn read_records(text: &str, ty: &Type, to: &mut impl Records) -> Result<(), Error> {
    let mut columns: Vec<Column> = vec![];
    each_row(text, ty, |header, row, kind, place| {
        if columns.len() != header.len() {
            columns = header.iter().map(|_| Column::default()).collect();
        }
        let Row::Record(fields, places) = kind else { return Err(bad(format!("{ty} is no record"))) };
        to.begin()?;
        for (i, value) in fields.defaults.0.iter().enumerate() {
            if let (Some(value), false) = (value, places.contains(&Some(i))) {
                to.put(i, Cell::Other(value.clone()))?;
            }
        }
        for (col_idx, ((column, text), name)) in places.iter().zip(row).zip(header).enumerate() {
            if let Some(i) = column {
                let cell = cell_of(text, &fields.plans[*i], &mut columns[col_idx]).at(|| Step::Name(name.to_string()));
                to.put(*i, place.fits(cell)?)?;
            }
        }
        Ok(())
    })
}

fn cell_of<'a>(text: &'a str, plan: &Plan, column: &mut Column) -> Reading<Cell<'a>> {
    let cell = match &plan.kind {
        Kind::Str => Some(Cell::Str(text)),
        Kind::Int => scan::int(text).map(Cell::Int),
        Kind::Float => scan::float(text).map(Cell::Float),
        Kind::Bool => match field(text, plan, column)? {
            Value::Bool(b) => Some(Cell::Bool(b)),
            _ => None,
        },
        _ => return field(text, plan, column).map(Cell::Other),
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
            for (i, (name, plan)) in fields.names.iter().zip(&fields.plans).enumerate() {
                if fields.defaults.of(i).is_some() && !seen.contains(&**name) {
                    continue;
                }
                simple(plan).at(|| Step::Name(name.to_string())).map_err(|e| e.error())?;
                if !matches!(plan.kind, Kind::Option(_)) && !seen.contains(&**name) {
                    let there = read::names(header.iter().map(|n| n.to_string()));
                    return Err(bad(format!("CSV has no column {name:?}, only {there}")));
                }
            }
            Row::Record(fields, header.iter().enumerate().map(|(i, name)| fields.index(name, i)).collect())
        }
        Kind::Json => maps(&text_plan, &header),
        Kind::Map(k, v) if matches!(k.kind, Kind::Str) => {
            simple(v).map_err(|e| e.error())?;
            maps(v, &header)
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
        if rows == MAX_ITEMS {
            return Err(bad(format!("CSV line {line}: a list of more than {MAX_ITEMS} values")));
        }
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

fn maps<'a>(plan: &'a Plan<'a>, header: &[Arc<str>]) -> Row<'a> {
    let state = State::default();
    let hashes = header.iter().map(|name| read::hash(&state, name)).collect();
    Row::Map(plan, state, hashes)
}

fn value(header: &[Arc<str>], row: &[Cow<str>], kind: &Row, columns: &mut [Column]) -> Reading<Value> {
    match kind {
        Row::Record(fields, places) => {
            let mut found = vec![None; fields.plans.len()];
            for (((place, text), name), column) in places.iter().zip(row).zip(header).zip(columns) {
                if let Some(i) = place {
                    found[*i] = Some(field(text, &fields.plans[*i], column).at(|| Step::Name(name.to_string()))?);
                }
            }
            fields.build(found, &mut std::iter::empty())
        }
        Row::Map(plan, state, hashes) => {
            let mut map = Map::with_capacity_and_hasher(row.len(), state.clone());
            for (((hash, text), name), column) in hashes.iter().zip(row).zip(header).zip(columns) {
                let value = field(text, plan, column).at(|| Step::Name(name.to_string()))?;
                // No column is there twice, so the key is never found.
                let _ = read::insert(&mut map, *hash, name.clone(), value);
            }
            Ok(Value::Map(Arc::new(map)))
        }
    }
}

fn field(text: &str, plan: &Plan, column: &mut Column) -> Reading<Value> {
    let value = match &plan.kind {
        Kind::Str | Kind::Json => Some(Value::Str(column.text(text))),
        Kind::Int => scan::int(text).map(Value::Int),
        Kind::Float => scan::float(text).map(Value::Float),
        Kind::Bool => match text.trim() {
            "true" | "True" | "TRUE" => Some(Value::Bool(true)),
            "false" | "False" | "FALSE" => Some(Value::Bool(false)),
            _ => None,
        },
        Kind::Option(_) if text.is_empty() => Some(Value::None),
        Kind::Option(inner) => return field(text, inner, column).map(Value::some),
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
        // Writing to a String cannot fail.
        Value::Int(x) => drop(write!(out, "{x}")),
        Value::Bool(x) => out.push_str(if *x { "true" } else { "false" }),
        Value::Enum(e) if e.args.is_empty() => put(out, &e.of.variants[e.variant as usize].0),
        other => return Err(bad(format!("a field of CSV cannot be {}; to_json() makes text of it", describe(other)))),
    }
    Ok(())
}

fn put(out: &mut String, text: &str) {
    // Most fields have none of the bytes that need quotes. 0xef is the first one of the mark of the byte order.
    let plain = !text.bytes().any(|b| matches!(b, b',' | b'"' | b'\n' | b'\r' | 0xef));
    if plain || !text.contains([',', '"', '\n', '\r', '\u{feff}']) {
        return out.push_str(text);
    }
    out.push('"');
    for (i, part) in text.split('"').enumerate() {
        out.push_str(if i > 0 { "\"\"" } else { "" });
        out.push_str(part);
    }
    out.push('"');
}
