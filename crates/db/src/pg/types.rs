//! Values of PostgreSQL in the form in which it has them itself, and in which its messages carry them.
use crate::given::{json, param, Param};
use crate::row::{refused, Raw};
use std::fmt::Write;
use tanda_core::{Error, Value};

/// How a column comes, worked out once for a statement
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Int2,
    Int4,
    Int8,
    Oid,
    Float4,
    Float8,
    Text,
    Bytes,
    Json,
    /// With a byte for its version
    Jsonb,
    Uuid,
    Date,
    Time,
    Timestamp,
    /// The same with the time zone UTC
    Timestamptz,
    /// `numeric`, as the text of its digits
    Exact,
    /// A list of one of these
    List,
    /// Everything else, as PostgreSQL writes it
    Written,
}

pub fn kind(oid: u32) -> Kind {
    match oid {
        16 => Kind::Bool,
        17 => Kind::Bytes,
        20 => Kind::Int8,
        21 => Kind::Int2,
        23 => Kind::Int4,
        26 => Kind::Oid,
        18 | 19 | 25 | 142 | 705 | 1042 | 1043 => Kind::Text,
        114 => Kind::Json,
        700 => Kind::Float4,
        701 => Kind::Float8,
        1082 => Kind::Date,
        1083 => Kind::Time,
        1114 => Kind::Timestamp,
        1184 => Kind::Timestamptz,
        1700 => Kind::Exact,
        2950 => Kind::Uuid,
        3802 => Kind::Jsonb,
        _ if item(oid).is_some() => Kind::List,
        _ => Kind::Written,
    }
}

impl Kind {
    /// Does the server send it in its own form, or as text?
    pub fn is_binary(self) -> bool {
        !matches!(self, Kind::Exact | Kind::Written)
    }
}

/// The type of the items of a list
fn item(list: u32) -> Option<u32> {
    Some(match list {
        199 => 114,
        1000 => 16,
        1001 => 17,
        1002 => 18,
        1003 => 19,
        1005 => 21,
        1007 => 23,
        1009 => 25,
        1014 => 1042,
        1015 => 1043,
        1016 => 20,
        1021 => 700,
        1022 => 701,
        1028 => 26,
        1115 => 1114,
        1182 => 1082,
        1183 => 1083,
        1185 => 1184,
        2951 => 2950,
        3807 => 3802,
        _ => return None,
    })
}

fn wrong() -> String {
    "the database sent a value that is not as it should be".into()
}

fn fixed<const N: usize>(data: &[u8]) -> Result<[u8; N], String> {
    data.try_into().map_err(|_| wrong())
}

/// Year, month and day of a number of days since 2000-01-01, by the usual way with years that begin in March
fn date(out: &mut String, days: i64) {
    let z = days + 730_425;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * of_year + 2) / 153;
    let day = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    // As PostgreSQL writes it: there is no year 0.
    let (year, before) = if year <= 0 { (1 - year, " BC") } else { (year, "") };
    let _ = write!(out, "{year:04}-{month:02}-{day:02}{before}");
}

fn time(out: &mut String, micros: i64) {
    let (seconds, rest) = (micros / 1_000_000, micros % 1_000_000);
    let _ = write!(out, "{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if rest != 0 {
        let digits = format!("{rest:06}");
        let _ = write!(out, ".{}", digits.trim_end_matches('0'));
    }
}

/// A value of the message as what the program can take. `text` is room for those that become a text here.
#[inline]
pub fn raw<'a>(kind: Kind, oid: u32, data: Option<&'a [u8]>, text: &'a mut String) -> Result<Raw<'a>, String> {
    let Some(data) = data else { return Ok(Raw::Null) };
    let utf8 = |data: &'a [u8]| std::str::from_utf8(data).map_err(|_| wrong());
    Ok(match kind {
        Kind::Int4 => Raw::Int(i64::from(i32::from_be_bytes(fixed(data)?))),
        Kind::Int8 => Raw::Int(i64::from_be_bytes(fixed(data)?)),
        Kind::Text => Raw::Text(utf8(data)?),
        Kind::Bool => Raw::Bool(fixed::<1>(data)?[0] != 0),
        Kind::Int2 => Raw::Int(i64::from(i16::from_be_bytes(fixed(data)?))),
        Kind::Oid => Raw::Int(i64::from(u32::from_be_bytes(fixed(data)?))),
        Kind::Float4 => Raw::Float(f64::from(f32::from_be_bytes(fixed(data)?))),
        Kind::Float8 => Raw::Float(f64::from_be_bytes(fixed(data)?)),
        Kind::Bytes => Raw::Blob(data),
        Kind::Json => Raw::Json(utf8(data)?),
        Kind::Jsonb => Raw::Json(utf8(data.get(1..).ok_or_else(wrong)?)?),
        Kind::Exact => Raw::Exact(utf8(data)?),
        Kind::Written => Raw::Text(utf8(data)?),
        Kind::Uuid => {
            text.clear();
            for (i, b) in fixed::<16>(data)?.iter().enumerate() {
                let _ = write!(text, "{}{b:02x}", if matches!(i, 4 | 6 | 8 | 10) { "-" } else { "" });
            }
            Raw::Text(text)
        }
        Kind::Date => {
            text.clear();
            match i32::from_be_bytes(fixed(data)?) {
                i32::MAX => text.push_str("infinity"),
                i32::MIN => text.push_str("-infinity"),
                days => date(text, i64::from(days)),
            }
            Raw::Text(text)
        }
        Kind::Time => {
            text.clear();
            time(text, i64::from_be_bytes(fixed(data)?));
            Raw::Text(text)
        }
        Kind::Timestamp | Kind::Timestamptz => {
            text.clear();
            const DAY: i64 = 86_400_000_000;
            match i64::from_be_bytes(fixed(data)?) {
                i64::MAX => text.push_str("infinity"),
                i64::MIN => text.push_str("-infinity"),
                micros => {
                    date(text, micros.div_euclid(DAY));
                    let at = text.find(" BC").unwrap_or(text.len());
                    let mut rest = String::from("T");
                    time(&mut rest, micros.rem_euclid(DAY));
                    if kind == Kind::Timestamptz {
                        rest.push('Z');
                    }
                    text.insert_str(at, &rest);
                }
            }
            Raw::Text(text)
        }
        Kind::List => Raw::List(List { oid: item(oid).ok_or_else(wrong)?, data }),
    })
}

/// A list as the server sends it
#[derive(Debug, Clone, Copy)]
pub struct List<'a> {
    oid: u32,
    data: &'a [u8],
}

impl List<'_> {
    pub fn each(&self, mut give: impl FnMut(Raw) -> Result<(), String>) -> Result<(), String> {
        let int = |at: usize| -> Result<i32, String> { Ok(i32::from_be_bytes(fixed(self.data.get(at..at + 4).ok_or_else(wrong)?)?)) };
        match int(0)? {
            0 => return Ok(()),
            1 => {}
            n => return Err(format!("a list with {n} dimensions: take it as text, with ::text, or as to_jsonb(...)")),
        }
        let (kind, mut at, mut text) = (kind(self.oid), 20, String::new());
        for _ in 0..int(12)? {
            let len = int(at)?;
            at += 4;
            let data = match usize::try_from(len) {
                Ok(len) => {
                    let data = self.data.get(at..at + len).ok_or_else(wrong)?;
                    at += len;
                    Some(data)
                }
                Err(_) => None,
            };
            give(raw(kind, self.oid, data, &mut text)?)?;
        }
        Ok(())
    }
}

/// The name of a type, for a message
fn name(oid: u32) -> &'static str {
    match kind(oid) {
        Kind::Bool => "boolean",
        Kind::Int2 => "smallint",
        Kind::Int4 => "integer",
        Kind::Int8 | Kind::Oid => "bigint",
        Kind::Float4 | Kind::Float8 => "double precision",
        Kind::Text => "text",
        Kind::Bytes => "bytea",
        Kind::Json | Kind::Jsonb => "jsonb",
        Kind::Exact => "numeric",
        Kind::Uuid => "uuid",
        Kind::Date => "date",
        Kind::Time => "time",
        Kind::Timestamp => "timestamp",
        Kind::Timestamptz => "timestamptz",
        Kind::List => "a list",
        Kind::Written => "another type",
    }
}

/// A parameter at the end of `out`, with its length before it. Says whether it is in the form of the server, or as text.
pub fn put(out: &mut Vec<u8>, oid: u32, value: &Value, called: &str) -> Result<bool, Error> {
    let kind = kind(oid);
    let fits = |x: i64, low: i64, high: i64| match (low..=high).contains(&x) {
        true => Ok(x),
        false => Err(Error::new("R001", format!("@{called}: {x} does not fit into {}", name(oid)))),
    };
    let mut binary = |bytes: &[u8], is_binary: bool| -> Result<bool, Error> {
        out.extend((bytes.len() as u32).to_be_bytes());
        out.extend(bytes);
        Ok(is_binary)
    };
    match (param(value), kind) {
        (Param::Null, _) => {
            out.extend((-1i32).to_be_bytes());
            Ok(true)
        }
        (Param::Int(x), Kind::Int4) => binary(&(fits(x, i32::MIN.into(), i32::MAX.into())? as i32).to_be_bytes(), true),
        (Param::Int(x), Kind::Int8) => binary(&x.to_be_bytes(), true),
        (Param::Int(x), Kind::Int2) => binary(&(fits(x, i16::MIN.into(), i16::MAX.into())? as i16).to_be_bytes(), true),
        (Param::Int(x), Kind::Oid) => binary(&(fits(x, 0, u32::MAX.into())? as u32).to_be_bytes(), true),
        (Param::Int(x), Kind::Float8) => binary(&(x as f64).to_be_bytes(), true),
        (Param::Float(x), Kind::Float8) => binary(&x.to_be_bytes(), true),
        (Param::Float(x), Kind::Float4) => binary(&(x as f32).to_be_bytes(), true),
        (Param::Int(x), Kind::Float4) => binary(&(x as f32).to_be_bytes(), true),
        (Param::Int(x), Kind::Exact) => binary(x.to_string().as_bytes(), false),
        (Param::Float(x), Kind::Exact) if x.is_finite() => binary(x.to_string().as_bytes(), false),
        (Param::Bool(b), Kind::Bool) => binary(&[u8::from(b)], true),
        (Param::Blob(b), Kind::Bytes) => binary(b, true),
        (Param::Text(s), Kind::Text) => {
            if s.contains('\0') {
                return Err(refused(format!("@{called}: a text of PostgreSQL cannot have the character \\0")));
            }
            binary(s.as_bytes(), true)
        }
        // A text goes in as the server reads it: a date, a uuid, a name of an enum, the digits of a numeric.
        (Param::Text(s), Kind::Exact | Kind::Uuid | Kind::Date | Kind::Time | Kind::Timestamp | Kind::Timestamptz | Kind::Written) => {
            binary(s.as_bytes(), false)
        }
        (Param::Data(_), Kind::List) => {
            let mut text = String::new();
            list(&mut text, oid, value, called)?;
            binary(text.as_bytes(), false)
        }
        (Param::Data(value), Kind::Json | Kind::Jsonb | Kind::Text | Kind::Written) => binary(json(value)?.as_bytes(), false),
        // Json holds simple values too.
        (Param::Int(_) | Param::Float(_) | Param::Bool(_) | Param::Text(_), Kind::Json | Kind::Jsonb) => {
            binary(json(value)?.as_bytes(), false)
        }
        (given, _) => {
            let is = match given {
                Param::Bool(_) => "Bool",
                Param::Int(_) => "Int",
                Param::Float(_) => "Float",
                Param::Text(_) => "Str",
                Param::Blob(_) => "Bytes",
                _ => "a value with parts",
            };
            let msg = format!(
                "@{called} is {} for the database, and the program gives {is}: say what it is in the SQL, as in @{called}::int8",
                name(oid)
            );
            Err(refused(msg))
        }
    }
}

/// `{1,NULL,"a \"b\""}`
fn list(out: &mut String, oid: u32, value: &Value, called: &str) -> Result<(), Error> {
    let of = item(oid).unwrap_or(25);
    let one = |out: &mut String, i: usize, value: &Value| -> Result<(), Error> {
        if i > 0 {
            out.push(',');
        }
        match param(value) {
            Param::Null => out.push_str("NULL"),
            Param::Data(_) if kind(of) == Kind::List => {
                return Err(refused(format!("@{called}: a list inside of a list has to go in as JSON")))
            }
            _ => {
                // The same checks as for a value alone
                let mut bytes = vec![];
                put(&mut bytes, of, value, called)?;
                let text = match param(value) {
                    Param::Text(s) if !matches!(kind(of), Kind::Json | Kind::Jsonb) => s.into_owned(),
                    Param::Blob(b) => format!("\\x{}", b.iter().map(|b| format!("{b:02x}")).collect::<String>()),
                    Param::Float(x) => x.to_string(),
                    _ => json(value)?,
                };
                out.push('"');
                text.chars().for_each(|c| {
                    if matches!(c, '"' | '\\') {
                        out.push('\\');
                    }
                    out.push(c);
                });
                out.push('"');
            }
        }
        Ok(())
    };
    out.push('{');
    match value {
        Value::List(items) | Value::Tuple(items) => items.iter().enumerate().try_for_each(|(i, v)| one(out, i, v))?,
        Value::Range(from, to) => (*from..*to).enumerate().try_for_each(|(i, x)| one(out, i, &Value::Int(x)))?,
        _ => return Err(refused(format!("@{called} takes a list"))),
    }
    out.push('}');
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_the_server_writes_them() {
        let text = |days: i64| {
            let mut out = String::new();
            date(&mut out, days);
            out
        };
        assert_eq!(text(0), "2000-01-01");
        assert_eq!(text(-1), "1999-12-31");
        assert_eq!(text(59), "2000-02-29");
        assert_eq!(text(-10_957), "1970-01-01");
        assert_eq!(text(9_494), "2025-12-29");
        assert_eq!(text(-730_119), "0001-01-01");
        assert_eq!(text(-730_120), "0001-12-31 BC");
        assert_eq!(text(2_921_939), "9999-12-31");
        let mut out = String::new();
        time(&mut out, 86_399_999_900);
        assert_eq!(out, "23:59:59.9999");
    }
}
