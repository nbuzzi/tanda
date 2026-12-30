//! Migrations: files with SQL that change the tables of a database step by step, each once. docs/decisions/041-migrations.md says why it
//! is made like this.
use crate::row::refused;
use crate::{Database, Going, Kind};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tanda_core::types::Shape;
use tanda_core::value::Record;
use tanda_core::{Error, Type, Value};

/// One file
#[derive(Debug, Clone, PartialEq)]
pub struct Migration {
    /// The name of the file, without `.sql`
    pub name: String,
    pub up: String,
    pub down: Option<String>,
    /// A few statements of PostgreSQL refuse to be in a transaction.
    pub without_transaction: bool,
    hash: String,
}

/// What a database has, compared with the files
#[derive(Debug, Default, PartialEq)]
pub struct State {
    /// Names, and when they ran, in the order of the names
    pub done: Vec<(String, String)>,
    /// Places in the list of files
    pub open: Vec<usize>,
}

fn wrong(name: &str, why: &str) -> Error {
    Error::new("R004", format!("{name}.sql {why}"))
}

/// The number at the beginning of a name
pub fn number(name: &str) -> Option<u64> {
    name[..name.bytes().take_while(u8::is_ascii_digit).count()].parse().ok()
}

impl Migration {
    pub fn parse(name: &str, text: &str) -> Result<Migration, Error> {
        enum Part {
            Before,
            Up,
            Down,
        }
        let (mut part, mut up, mut down, mut without_transaction) = (Part::Before, String::new(), None::<String>, false);
        for line in text.trim_start_matches('\u{feff}').lines() {
            let mark =
                line.trim().strip_prefix("--").map(|rest| rest.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase());
            match (mark.as_deref(), &part) {
                (Some("up" | "up without transaction"), Part::Before) => {
                    without_transaction = mark.as_deref() != Some("up");
                    part = Part::Up;
                }
                (Some("down"), Part::Up) => {
                    down = Some(String::new());
                    part = Part::Down;
                }
                (Some("up" | "up without transaction" | "down"), _) => {
                    return Err(wrong(name, "has its lines -- up and -- down in another order, or twice"))
                }
                (_, Part::Before) if line.trim().is_empty() || line.trim().starts_with("--") => {}
                (_, Part::Before) => return Err(wrong(name, "has SQL before the line -- up")),
                (_, Part::Up) => up = up + line + "\n",
                (_, Part::Down) => down = down.map(|down| down + line + "\n"),
            }
        }
        if matches!(part, Part::Before) {
            return Err(wrong(name, "has no line -- up, after which the SQL stands"));
        }
        let is_empty = |sql: &str| tanda_core::sql::statements(sql).is_empty();
        if is_empty(&up) {
            return Err(wrong(name, "has no SQL after -- up"));
        }
        let up = up.trim_end().to_string();
        let hash = Sha256::digest(up.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let down = down.map(|down| down.trim_end().to_string()).filter(|down| !is_empty(down));
        Ok(Migration { name: name.into(), up, down, without_transaction, hash })
    }

    /// The files of a folder, by their names with `.sql`, in the order in which they run
    pub fn all(files: impl IntoIterator<Item = (String, String)>) -> Result<Vec<Migration>, Error> {
        let mut all = vec![];
        for (name, text) in files {
            all.push(Migration::parse(name.strip_suffix(".sql").unwrap_or(&name), &text)?);
        }
        all.sort_by(|a, b| (number(&a.name).unwrap_or(u64::MAX), &a.name).cmp(&(number(&b.name).unwrap_or(u64::MAX), &b.name)));
        if let Some(two) = all.windows(2).find(|two| number(&two[0].name).is_some_and(|n| number(&two[1].name) == Some(n))) {
            let msg = "have the same number: give the one that nobody has run yet the next one";
            return Err(refused(format!("{}.sql and {}.sql {msg}", two[0].name, two[1].name)));
        }
        Ok(all)
    }
}

/// So that two servers that start together do not both run them. The number is `tanda` as text.
const LOCK: &str = "select pg_advisory_xact_lock(500135322721)::text";

impl Database {
    fn text(&self, sql: &str, going: Going) -> Result<(), Error> {
        self.run(&Arc::from(sql), &Value::Unit, going).map(drop)
    }

    fn rows(&self, going: Going) -> Result<Vec<[String; 3]>, Error> {
        let there = match self.kind() {
            Kind::Sqlite => "select count(*) from sqlite_master where type = 'table' and name = 'tanda_migrations'",
            Kind::Postgres => "select count(to_regclass('tanda_migrations'))",
        };
        if self.one(&Arc::from(there), &Value::Unit, &Type::Int, going)? != Value::some(Value::Int(1)) {
            return Ok(vec![]);
        }
        let shape = Shape {
            name: None,
            args: [].into(),
            defaults: Default::default(),
            guard: Default::default(),
            fields: ["name", "hash", "ran"].map(|n| (Arc::from(n), Type::Str)).into(),
        };
        let rows =
            self.query(&Arc::from("select name, hash, ran from tanda_migrations"), &Value::Unit, &Type::Record(Arc::new(shape)), going)?;
        let Value::List(rows) = rows else { return Ok(vec![]) };
        let row = |row: &Value| match row {
            Value::Record(r) => {
                Some([0, 1, 2].map(|i| if let Some(Value::Str(s)) = r.fields.get(i) { s.to_string() } else { String::new() }))
            }
            _ => None,
        };
        Ok(rows.iter().filter_map(row).collect())
    }

    /// What has run, and what has not. A file that was changed after it ran is an error.
    pub fn state(&self, all: &[Migration], going: Going) -> Result<State, Error> {
        let mut rows = self.rows(going)?;
        for [name, hash, _] in &rows {
            if let Some(changed) = all.iter().find(|m| m.name == *name && m.hash != *hash) {
                let msg = "was changed after it ran here, so other databases may have something else: put it back, and make the change in a new one";
                return Err(refused(format!("{}.sql {msg}", changed.name)));
            }
        }
        rows.sort_by(|a, b| (number(&a[0]).unwrap_or(u64::MAX), &a[0]).cmp(&(number(&b[0]).unwrap_or(u64::MAX), &b[0])));
        let open = (0..all.len()).filter(|i| rows.iter().all(|[name, ..]| *name != all[*i].name)).collect();
        Ok(State { done: rows.into_iter().map(|[name, _, ran]| (name, ran)).collect(), open })
    }

    /// Runs `work` in a transaction while nobody else changes the migrations.
    fn alone(&self, going: Going, work: impl FnOnce(&Database) -> Result<(), Error>) -> Result<(), Error> {
        let tx = self.begin(going)?;
        let done = match self.kind() {
            Kind::Postgres => tx.one(&Arc::from(LOCK), &Value::Unit, &Type::Str, going).map(drop),
            Kind::Sqlite => Ok(()),
        };
        match done.and_then(|()| work(&tx)) {
            Ok(()) => tx.commit(going),
            Err(e) => {
                let _ = tx.rollback();
                Err(e)
            }
        }
    }

    fn note(&self, m: &Migration, going: Going) -> Result<(), Error> {
        let now = match self.kind() {
            Kind::Sqlite => "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            Kind::Postgres => "to_char(now() at time zone 'utc', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
        };
        let given = named(&[("name", &m.name), ("hash", &m.hash)]);
        self.run(&format!("insert into tanda_migrations (name, hash, ran) values (@name, @hash, {now})").into(), &given, going).map(drop)
    }

    /// Runs what has not run yet, at most `most` of them. `each` hears of every one that is done. An error ends it, and those before stay.
    pub fn migrate(&self, all: &[Migration], most: usize, going: Going, each: &mut dyn FnMut(&Migration)) -> Result<(), Error> {
        let open = self.state(all, going)?.open;
        if open.is_empty() {
            return Ok(());
        }
        self.alone(going, |tx| {
            tx.text("create table if not exists tanda_migrations (name text primary key, hash text not null, ran text not null)", going)
        })?;
        for m in open.into_iter().take(most).map(|i| &all[i]) {
            let named = |e: Error| Error { msg: format!("{}.sql: {}", m.name, e.msg), ..e };
            // Somebody else may have been faster.
            let is_done = |db: &Database| Ok::<_, Error>(db.rows(going)?.iter().any(|[name, ..]| *name == m.name));
            let mut ran = true;
            if m.without_transaction {
                ran = !is_done(self)?;
                if ran {
                    for statement in tanda_core::sql::statements(&m.up) {
                        self.text(statement, going).map_err(named)?;
                    }
                    self.note(m, going)?;
                }
            } else {
                self.alone(going, |tx| {
                    ran = !is_done(tx)?;
                    if ran {
                        tx.text(&m.up, going).map_err(named)?;
                        tx.note(m, going).map_err(named)?;
                    }
                    Ok(())
                })?;
            }
            if ran {
                each(m);
            }
        }
        Ok(())
    }

    /// The files that `back` would take back, the last one first
    pub fn way_back<'a>(&self, all: &'a [Migration], count: usize, going: Going) -> Result<Vec<&'a Migration>, Error> {
        let done = self.state(all, going)?.done;
        let mut out = vec![];
        for (name, _) in done.iter().rev().take(count) {
            let m = all
                .iter()
                .find(|m| m.name == *name)
                .ok_or_else(|| refused(format!("{name}.sql has run here, and the file is not there")))?;
            if m.down.is_none() {
                return Err(refused(format!("{name}.sql has nothing after -- down, so it cannot be taken back")));
            }
            out.push(m);
        }
        Ok(out)
    }

    /// Takes back the last ones.
    pub fn back(&self, all: &[Migration], count: usize, going: Going, each: &mut dyn FnMut(&Migration)) -> Result<(), Error> {
        for m in self.way_back(all, count, going)? {
            let named_error = |e: Error| Error { msg: format!("{}.sql, down: {}", m.name, e.msg), ..e };
            let gone = |db: &Database| {
                let sql = Arc::from("delete from tanda_migrations where name = @name");
                match db.run(&sql, &named(&[("name", &m.name)]), going)? {
                    1 => Ok(()),
                    _ => Err(refused("somebody else has taken it back in the meantime".into())),
                }
            };
            let down = m.down.as_deref().unwrap_or("");
            if m.without_transaction {
                for statement in tanda_core::sql::statements(down) {
                    self.text(statement, going).map_err(named_error)?;
                }
                gone(self).map_err(named_error)?;
            } else {
                self.alone(going, |tx| gone(tx).and_then(|()| tx.text(down, going)).map_err(named_error))?;
            }
            each(m);
        }
        Ok(())
    }
}

fn named(fields: &[(&str, &str)]) -> Value {
    let (names, fields) = fields.iter().map(|(n, v)| (Arc::<str>::from(*n), Value::str(*v))).unzip();
    let (names, fields): (Vec<Arc<str>>, Vec<Value>) = (names, fields);
    Value::Record(Arc::new(Record { name: None, names: names.into(), fields }))
}
