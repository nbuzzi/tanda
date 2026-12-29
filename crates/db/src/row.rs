//! A row of a database as a value of the program. How each column goes into its place is worked out once for a statement and a type.
use std::sync::Arc;
use tanda_core::types::EnumType;
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{Error, Type, Value};

/// What a database gives for one column
#[derive(Debug, Clone, Copy)]
pub enum Raw<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(&'a str),
    Blob(&'a [u8]),
    /// JSON as text, from a column that says so
    #[allow(dead_code)] // SQLite keeps it as text
    Json(&'a str),
    /// The digits of a number that no Float has exactly
    Exact(&'a str),
    List(crate::pg::List<'a>),
}

/// Where the columns of a row come from
pub trait Source {
    /// `room` is for what becomes a text on its way.
    fn get<'a>(&'a self, i: usize, room: &'a mut String) -> Result<Raw<'a>, String>;
}

/// What the program wants of one column
#[derive(Debug, Clone)]
pub enum Cell {
    Bool,
    Int,
    Float,
    Str,
    Bytes,
    Json,
    Option(Box<Cell>),
    /// One without values, by its name
    Enum(Arc<EnumType>),
    /// A list of the database, or one from JSON
    List(Box<Cell>, Type),
    /// Everything else is read from JSON.
    Data(Type),
}

impl Cell {
    pub fn of(ty: &Type) -> Cell {
        match ty {
            Type::Bool => Cell::Bool,
            Type::Int => Cell::Int,
            Type::Float => Cell::Float,
            Type::Str => Cell::Str,
            Type::Bytes => Cell::Bytes,
            Type::Json => Cell::Json,
            Type::Option(t) => Cell::Option(Box::new(Cell::of(t))),
            Type::Enum(e) if e.variants.iter().all(|(_, args)| args.is_empty()) => Cell::Enum(e.clone()),
            Type::List(t) => Cell::List(Box::new(Cell::of(t)), ty.clone()),
            other => Cell::Data(other.clone()),
        }
    }

    /// The type, for a message
    pub fn shown(&self) -> String {
        match self {
            Cell::Bool => "Bool".into(),
            Cell::Int => "Int".into(),
            Cell::Float => "Float".into(),
            Cell::Str => "Str".into(),
            Cell::Bytes => "Bytes".into(),
            Cell::Json => "Json".into(),
            Cell::Option(c) => format!("Option<{}>", c.shown()),
            Cell::Enum(e) => e.name.to_string(),
            Cell::List(_, ty) | Cell::Data(ty) => ty.to_string(),
        }
    }

    /// The value, or what is wrong with it. Nothing is converted, except whole numbers for a Float, as everywhere in the language.
    pub fn read(&self, raw: Raw) -> Result<Value, String> {
        Ok(match (self, raw) {
            (Cell::Int, Raw::Int(x)) => Value::Int(x),
            (Cell::Str, Raw::Text(s)) => Value::Str(Arc::from(s)),
            (Cell::Option(_), Raw::Null) => Value::None,
            (Cell::Option(c), raw) => Value::some(c.read(raw)?),
            (Cell::Float, Raw::Float(x)) => Value::Float(x),
            (Cell::Float, Raw::Int(x)) => Value::Float(x as f64),
            (Cell::Bool, Raw::Bool(b)) => Value::Bool(b),
            // SQLite has no Bool of its own.
            (Cell::Bool, Raw::Int(x @ 0..=1)) => Value::Bool(x == 1),
            (Cell::Bytes, Raw::Blob(b)) => Value::Bytes(Arc::new(b.to_vec())),
            (Cell::Json, Raw::Null) => Value::Null,
            (Cell::Json, Raw::Bool(b)) => Value::Bool(b),
            (Cell::Json, Raw::Int(x)) => Value::Int(x),
            (Cell::Json, Raw::Float(x)) => Value::Float(x),
            (Cell::Json, Raw::Text(s) | Raw::Json(s)) => tanda_std::read_json(s, &Type::Json).map_err(|e| e.msg)?,
            (Cell::Str, Raw::Json(s)) => Value::Str(Arc::from(s)),
            (Cell::Enum(of), Raw::Text(s)) => match of.variants.iter().position(|(name, _)| **name == *s) {
                Some(i) => Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: i as u32, args: vec![] })),
                None => {
                    let names: Vec<&str> = of.variants.iter().map(|(name, _)| &**name).collect();
                    return Err(format!("expected {} ({}), found {}", of.name, names.join(", "), shown(raw)));
                }
            },
            (Cell::List(item, _), Raw::List(list)) => {
                let mut items = vec![];
                list.each(|raw| {
                    items.push(item.read(raw).map_err(|why| format!("[{}]: {why}", items.len()))?);
                    Ok(())
                })?;
                Value::list(items)
            }
            (Cell::Json, Raw::List(list)) => {
                let mut items = vec![];
                list.each(|raw| {
                    items.push(match raw {
                        Raw::Text(s) => Value::str(s),
                        raw => Cell::Json.read(raw)?,
                    });
                    Ok(())
                })?;
                Value::list(items)
            }
            (Cell::Str, Raw::Exact(s)) => Value::str(s),
            (Cell::Int, Raw::Exact(s)) if whole(s).is_some() => Value::Int(whole(s).unwrap_or_default()),
            (Cell::Json, Raw::Exact(s)) => whole(s).map_or_else(|| Value::str(s), Value::Int),
            (Cell::Data(ty) | Cell::List(_, ty), Raw::Text(s) | Raw::Json(s)) => tanda_std::read_json(s, ty).map_err(|e| e.msg)?,
            (cell, raw) => return Err(cell.instead(raw)),
        })
    }

    fn instead(&self, raw: Raw) -> String {
        let hint = match (self, raw) {
            (_, Raw::Null) => format!(": what may be missing is Option<{}>", self.shown()),
            (Cell::Int, Raw::Float(_)) => ": read a Float".into(),
            (Cell::Float, Raw::Exact(_)) => ", a numeric, whose digits a Float may not have: read a Str, or write ::float8 in the SQL".into(),
            (Cell::Bool, Raw::Int(_)) => ": only 0 and 1 are one".into(),
            _ => String::new(),
        };
        format!("expected {}, found {}{hint}", self.shown(), shown(raw))
    }
}

/// `1550` and `1550.00`, when an Int has it
fn whole(digits: &str) -> Option<i64> {
    let (whole, rest) = digits.split_once('.').unwrap_or((digits, ""));
    whole.parse().ok().filter(|_| rest.bytes().all(|b| b == b'0'))
}

fn shown(raw: Raw) -> String {
    let cut = |s: &str| match s.char_indices().nth(40) {
        Some((i, _)) => format!("{:?}...", &s[..i]),
        None => format!("{s:?}"),
    };
    match raw {
        Raw::Null => "null".into(),
        Raw::Bool(b) => b.to_string(),
        Raw::Int(x) => x.to_string(),
        Raw::Float(x) => format!("{x:?}"),
        Raw::Text(s) | Raw::Json(s) => cut(s),
        Raw::Exact(s) => s.to_string(),
        Raw::List(_) => "a list".into(),
        Raw::Blob(b) => format!("{} bytes", b.len()),
    }
}

/// A whole row
#[derive(Debug, Clone)]
pub enum Row {
    /// For each field its column and how it is read
    Record {
        name: Option<Arc<str>>,
        names: Arc<[Arc<str>]>,
        cells: Vec<(usize, Cell)>,
    },
    Tuple(Vec<Cell>),
    One(Cell),
    /// Without a type: a map from the names of the columns
    Json(Vec<Arc<str>>),
}

impl Row {
    /// The columns are those of the statement, in their order.
    pub fn of(ty: &Type, columns: &[Arc<str>]) -> Result<Row, Error> {
        let one = |cell: Cell| match columns.len() {
            1 => Ok(Row::One(cell)),
            n => Err(refused(format!("a {} is one column, and the SQL gives {n}: {}", cell.shown(), list(columns)))),
        };
        match ty {
            Type::Json => match twice(columns) {
                Some(name) => Err(refused(format!("two columns have the name {name:?}: give one of them another with \"as\""))),
                None => Ok(Row::Json(columns.to_vec())),
            },
            Type::Record(shape) => {
                let cells = shape.fields.iter().map(|(field, ty)| {
                    let mut same = columns.iter().enumerate().filter(|(_, c)| **c == *field);
                    let mut alike = columns.iter().enumerate().filter(|(_, c)| c.eq_ignore_ascii_case(field));
                    let found = same.next().or_else(|| alike.next());
                    if same.next().is_some() {
                        return Err(refused(format!("two columns have the name {field:?}: give one of them another with \"as\"")));
                    }
                    match found {
                        Some((i, _)) => Ok((i, Cell::of(ty))),
                        None => Err(Error::new("R003", format!("no column {field:?} in {}", list(columns)))),
                    }
                });
                let cells = cells.collect::<Result<_, _>>()?;
                Ok(Row::Record { name: shape.name.clone(), names: shape.fields.iter().map(|(n, _)| n.clone()).collect(), cells })
            }
            Type::Tuple(items) if items.len() == columns.len() => Ok(Row::Tuple(items.iter().map(Cell::of).collect())),
            Type::Tuple(items) => {
                Err(refused(format!("{ty} has {} values, and the SQL gives {}: {}", items.len(), columns.len(), list(columns))))
            }
            other => one(Cell::of(other)),
        }
    }

    /// `from` gives the columns.
    #[inline]
    pub fn read(&self, from: &impl Source, columns: &[Arc<str>], at: usize) -> Result<Value, Error> {
        let mut room = String::new();
        let mut cell = |i: usize, cell: &Cell| -> Result<Value, Error> {
            from.get(i, &mut room).and_then(|raw| cell.read(raw)).map_err(|why| wrong(columns, at, i, &why))
        };
        Ok(match self {
            Row::Record { name, names, cells } => {
                let mut fields = Vec::with_capacity(cells.len());
                for (i, c) in cells {
                    fields.push(cell(*i, c)?);
                }
                Value::Record(Arc::new(Record { name: name.clone(), names: names.clone(), fields }))
            }
            Row::Tuple(cells) => Value::Tuple(Arc::new(cells.iter().enumerate().map(|(i, c)| cell(i, c)).collect::<Result<_, _>>()?)),
            Row::One(c) => cell(0, c)?,
            Row::Json(names) => {
                let mut map = Map::with_capacity_and_hasher(names.len(), Default::default());
                for (i, name) in names.iter().enumerate() {
                    let value = from.get(i, &mut room).and_then(|raw| match raw {
                        Raw::Text(s) => Ok(Value::str(s)),
                        Raw::Blob(_) => Err("Json has no bytes: read it into a struct with a field of Bytes, or write hex(...)".into()),
                        raw => Cell::Json.read(raw),
                    });
                    map.insert(Key(Value::Str(name.clone())), value.map_err(|why| wrong(columns, at, i, &why))?);
                }
                Value::Map(Arc::new(map))
            }
        })
    }
}

/// `row 3, age: expected Int, found null`
#[cold]
fn wrong(columns: &[Arc<str>], at: usize, i: usize, why: &str) -> Error {
    let name = columns.get(i).map_or("?", |c| c);
    Error::new("R004", format!("row {}, {name}: {why}", at + 1))
}

fn twice(columns: &[Arc<str>]) -> Option<&str> {
    columns.iter().enumerate().find(|(i, c)| columns[..*i].contains(c)).map(|(_, c)| &**c)
}

fn list(columns: &[Arc<str>]) -> String {
    let shown: Vec<&str> = columns.iter().take(20).map(|c| &**c).collect();
    let more = if columns.len() > 20 { format!(", ... {} more", columns.len() - 20) } else { String::new() };
    format!("{{{}{more}}}", shown.join(", "))
}

pub fn refused(msg: String) -> Error {
    Error::new("R015", msg)
}
