//! `insert` and `update` of one struct or a list of them: the statement that says each field twice, written for the program.
use crate::row::refused;
use crate::{Database, Going, Kind};
use std::sync::Arc;
use tanda_core::{Error, Value};

/// Names that become a part of the SQL
fn quoted(name: &str, kind: Kind, what: &str) -> Result<String, Error> {
    let good =
        |part: &str| part.starts_with(|c: char| c.is_alphabetic() || c == '_') && part.chars().all(|c| c.is_alphanumeric() || c == '_');
    if !name.split('.').all(good) || (what != "table" && name.contains('.')) {
        return Err(refused(format!("{name:?} is not the name of a {what}")));
    }
    let one = |part: &str| match kind {
        // With "x" SQLite takes a column that is not there for the text x.
        Kind::Sqlite => format!("`{part}`"),
        // Without quotes PostgreSQL makes them lower case, and with them it has more words that can be names.
        Kind::Postgres => format!("\"{}\"", part.to_lowercase()),
    };
    Ok(name.split('.').map(one).collect::<Vec<_>>().join("."))
}

/// The fields of a record or map, and which of them have no value
fn fields(value: &Value) -> Option<Vec<(&str, bool)>> {
    match value {
        Value::Record(r) => Some(r.names.iter().zip(r.fields.iter()).map(|(n, v)| (&**n, matches!(v, Value::None))).collect()),
        Value::Map(map) => {
            map.iter().map(|(k, v)| if let Value::Str(k) = &k.0 { Some((&**k, matches!(v, Value::None))) } else { None }).collect()
        }
        _ => None,
    }
}

fn items(given: &Value) -> &[Value] {
    if let Value::List(items) = given {
        items
    } else {
        std::slice::from_ref(given)
    }
}

impl Database {
    /// Keeps the text of a statement by what it was made of.
    fn made(&self, by: String, make: impl FnOnce() -> Result<String, Error>) -> Result<Arc<str>, Error> {
        if let Some(sql) = self.known(&by) {
            return Ok(sql);
        }
        let sql: Arc<str> = make()?.into();
        self.learn(by, sql.clone());
        Ok(sql)
    }

    /// Writes new rows. A field that is None everywhere is left out, so that the database puts there what it has for that.
    pub fn insert(&self, table: &str, given: &Value, going: Going) -> Result<i64, Error> {
        let not_a_row = || refused(format!("db.insert takes a struct, a record or a list of them, as in db.insert({table:?}, user)"));
        let items = items(given);
        let Some(first) = items.first() else { return Ok(0) };
        let mut names = fields(first).ok_or_else(not_a_row)?;
        for item in &items[1..] {
            if names.iter().all(|(_, empty)| !empty) {
                break;
            }
            for (field, (_, empty)) in names.iter_mut().zip(fields(item).ok_or_else(not_a_row)?) {
                field.1 &= empty;
            }
        }
        let names: Vec<&str> = names.into_iter().filter(|(_, empty)| !empty).map(|(name, _)| name).collect();
        let kind = self.kind();
        let sql = self.made(format!("+{table}({}", names.join(",")), || {
            let table = quoted(table, kind, "table")?;
            if names.is_empty() {
                return Ok(format!("insert into {table} default values"));
            }
            let columns = names.iter().map(|n| quoted(n, kind, "column")).collect::<Result<Vec<_>, _>>()?.join(", ");
            Ok(format!("insert into {table} ({columns}) values ({})", names.iter().map(|n| format!("@{n}")).collect::<Vec<_>>().join(", ")))
        })?;
        if names.is_empty() {
            let mut rows = 0;
            for _ in items {
                rows += self.run(&sql, &Value::Unit, going)?;
            }
            return Ok(rows);
        }
        self.run(&sql, given, going)
    }

    /// Changes the rows whose `key` is the one of the struct: every other field is written.
    pub fn update(&self, table: &str, given: &Value, key: &str, going: Going) -> Result<i64, Error> {
        let Some(first) = items(given).first() else { return Ok(0) };
        let not_a_row =
            || refused(format!("db.update takes a struct, a record or a list of them, as in db.update({table:?}, user, {key:?})"));
        let names: Vec<&str> = fields(first).ok_or_else(not_a_row)?.into_iter().map(|(name, _)| name).collect();
        if !names.contains(&key) {
            return Err(refused(format!("the key {key:?} is not a field of {{{}}}", names.join(", "))));
        }
        let kind = self.kind();
        let sql = self.made(format!("={table}({key})({}", names.join(",")), || {
            let others: Vec<&&str> = names.iter().filter(|n| **n != key).collect();
            if others.is_empty() {
                return Err(refused(format!("there is nothing to change: the only field is the key {key:?}")));
            }
            let set =
                others.iter().map(|n| Ok(format!("{} = @{n}", quoted(n, kind, "column")?))).collect::<Result<Vec<_>, Error>>()?.join(", ");
            Ok(format!("update {} set {set} where {} = @{key}", quoted(table, kind, "table")?, quoted(key, kind, "column")?))
        })?;
        self.run(&sql, given, going)
    }
}
