//! SQLite: a database in one file.
mod raw;

use crate::given::{json, param, Names, Param};
use crate::row::{refused, Raw, Row, Source};
use crate::{too_many_rows, Ask, Connection, Going, MAX_ROWS};
use raw::{Conn, Stmt};
use std::collections::HashMap;
use std::sync::Arc;
use tanda_core::sql::{self, In};
use tanda_core::{Error, Type, Value};

/// So many statements are kept ready.
const KEPT: usize = 200;

/// A statement that is ready to run
struct Ready {
    stmt: Stmt,
    names: Names,
    columns: Vec<Arc<str>>,
    /// The number of `Stmt::read_again` that `columns` and `row` belong to
    read: i32,
    row: Option<(Type, Row)>,
    /// When it was used last
    used: u64,
}

/// The row at which a statement stands
struct Here<'a>(&'a Stmt);

impl Source for Here<'_> {
    #[inline]
    fn get<'a>(&'a self, i: usize, _: &'a mut String) -> Result<Raw<'a>, String> {
        // SAFETY: only made when `step` said that there is a row, `Row::of` only names columns that are there, and `Row::read` copies each
        // one before it goes on.
        unsafe { self.0.column(i) }
    }
}

impl Ready {
    fn new(stmt: Stmt, names: Names) -> Ready {
        Ready { columns: stmt.columns(), read: stmt.read_again(), stmt, names, row: None, used: 0 }
    }

    /// After a step, because that is when SQLite looks at whether the tables are still the same.
    fn row(&mut self, ty: &Type) -> Result<&Row, Error> {
        let read = self.stmt.read_again();
        if read != self.read {
            (self.columns, self.read, self.row) = (self.stmt.columns(), read, None);
        }
        if !matches!(&self.row, Some((old, _)) if old == ty) {
            self.row = Some((ty.clone(), Row::of(ty, &self.columns)?));
        }
        self.row.as_ref().map(|(_, row)| row).ok_or_else(|| refused("no row".into()))
    }

    fn read(&mut self, ty: &Type, at: usize) -> Result<Value, Error> {
        self.row(ty)?;
        let Some((_, row)) = &self.row else { return Ok(Value::Unit) };
        row.read(&Here(&self.stmt), &self.columns, at)
    }

    fn bind(&mut self, given: &Value, copy: bool) -> Result<(), Error> {
        let (stmt, places) = (&self.stmt, self.stmt.params());
        if places > self.names.len() {
            return Err(refused("parameters are written @name in the SQL, and not ?, $1 or :name".into()));
        }
        self.names.each(given, |i, _, value| {
            // A statement of several may not have the last ones.
            if i >= places {
                return Ok(());
            }
            let text;
            let (raw, copy) = match param(value) {
                Param::Null => (Raw::Null, copy),
                Param::Bool(b) => (Raw::Bool(b), copy),
                Param::Int(x) => (Raw::Int(x), copy),
                Param::Float(x) => (Raw::Float(x), copy),
                Param::Text(std::borrow::Cow::Borrowed(s)) => {
                    // SAFETY: `given` stays as it is until the statement was reset, or `copy` is set.
                    return unsafe { stmt.bind(i + 1, Raw::Text(s), copy) };
                }
                Param::Text(std::borrow::Cow::Owned(s)) => {
                    text = s;
                    (Raw::Text(&text), true)
                }
                // SAFETY: as above
                Param::Blob(b) => return unsafe { stmt.bind(i + 1, Raw::Blob(b), copy) },
                Param::Data(value) => {
                    text = json(value)?;
                    (Raw::Text(&text), true)
                }
            };
            // SAFETY: a text of our own is copied, and nothing else refers to memory.
            unsafe { stmt.bind(i + 1, raw, copy) }
        })
    }
}

/// Puts a statement back at its beginning, however its use ended.
struct Using<'a>(&'a mut Ready);

impl Drop for Using<'_> {
    fn drop(&mut self) {
        self.0.stmt.reset();
    }
}

/// `@name` as SQLite takes it. A list after `in` is one parameter with JSON, so the statement is the same for every length.
fn sign(i: usize, inside: In) -> String {
    let i = i + 1;
    match inside {
        In::No | In::Brackets => format!("?{i}"),
        In::List(_) => format!("in (select value from json_each(?{i}))"),
        In::NotList(_) => format!("not in (select value from json_each(?{i}))"),
    }
}

pub struct Lite {
    // Before `conn`, so that they go first.
    ready: HashMap<Arc<str>, Ready, foldhash::fast::RandomState>,
    /// The statements of texts that have several
    several: HashMap<Arc<str>, Vec<Ready>, foldhash::fast::RandomState>,
    cursors: HashMap<u64, (Ready, usize)>,
    conn: Conn,
    turn: u64,
    changed: u64,
}

impl Lite {
    pub fn open(path: &str) -> Result<Lite, Error> {
        Ok(Lite::of(Conn::open(path, false)?))
    }

    fn of(conn: Conn) -> Lite {
        Lite { ready: HashMap::default(), several: HashMap::default(), cursors: HashMap::new(), conn, turn: 0, changed: 0 }
    }

    /// A copy in memory of the file, or an empty database when there is none
    pub fn copy(path: Option<&str>) -> Result<Lite, Error> {
        let conn = Conn::open(":memory:", false)?;
        if let Some(path) = path {
            conn.copy_from(&Conn::open(path, true)?)?;
        }
        Ok(Lite::of(conn))
    }

    /// The statement of this text, taken out of the ones that are ready. `keep` puts it back. None when there are several.
    fn take(&mut self, sql: &Arc<str>) -> Result<Option<Ready>, Error> {
        if let Some(ready) = self.ready.remove(sql) {
            return Ok(Some(ready));
        }
        let (text, _) = sql::rewrite(sql, sign);
        let (stmt, end) = self.conn.prepare(&text, true)?;
        // A later one may need what this one makes, so it is not read yet.
        if !sql::statements(&text[end..]).is_empty() {
            return Ok(None);
        }
        let stmt = stmt.ok_or_else(|| refused("the SQL is empty".into()))?;
        Ok(Some(Ready::new(stmt, Names::of(sql))))
    }

    fn only(&mut self, sql: &Arc<str>) -> Result<Ready, Error> {
        let several = "this takes one statement: db.run runs several, and db.many gives all results";
        self.take(sql)?.ok_or_else(|| refused(several.into()))
    }

    fn keep(&mut self, sql: &Arc<str>, mut ready: Ready) {
        self.turn += 1;
        ready.used = self.turn;
        if self.ready.len() >= KEPT {
            if let Some(old) = self.ready.iter().min_by_key(|(_, r)| r.used).map(|(sql, _)| sql.clone()) {
                self.ready.remove(&old);
            }
        }
        self.ready.insert(sql.clone(), ready);
    }

    /// Runs `work` with the ready statement, which begins anew and is kept.
    fn with<T>(&mut self, ask: &Ask, work: impl FnOnce(&Conn, &mut Ready) -> Result<T, Error>) -> Result<T, Error> {
        let known = self.ready.get_mut(ask.sql);
        if let Some(ready) = known {
            self.turn += 1;
            ready.used = self.turn;
            let using = Using(ready);
            return self.conn.watched(ask.going, || work(&self.conn, using.0));
        }
        let mut ready = self.only(ask.sql)?;
        let done = {
            let using = Using(&mut ready);
            self.conn.watched(ask.going, || work(&self.conn, using.0))
        };
        self.keep(ask.sql, ready);
        done
    }

    /// Runs statement after statement, those of `known` or those of the text, and keeps them.
    fn results(&mut self, ask: &Ask, types: &[Type], known: Option<Vec<Ready>>, text: &str) -> Result<Vec<Value>, Error> {
        let (mut known, mut used) = (known.map(Vec::into_iter), vec![]);
        let conn = &self.conn;
        let done = conn.watched(ask.going, || {
            let (mut rest, mut out) = (text, vec![]);
            loop {
                // Each is read when the ones before it have run, because it may need what they make.
                let next = match &mut known {
                    Some(known) => known.next(),
                    None => {
                        let (stmt, end) = conn.prepare(rest, true)?;
                        rest = &rest[end..];
                        stmt.map(|stmt| Ready::new(stmt, Names::of(ask.sql)))
                    }
                };
                let Some(mut ready) = next else { break };
                {
                    let using = Using(&mut ready);
                    let ready = &mut *using.0;
                    ready.bind(ask.given, false)?;
                    if ready.columns.is_empty() {
                        finish(conn, &ready.stmt)?;
                    } else {
                        match types.get(out.len()) {
                            Some(Type::List(ty)) => out.push(all(ready, ty)?),
                            Some(Type::Option(ty)) => out.push(only(ready, ty)?),
                            _ => return Err(crate::other_count(types.len(), out.len() + 1)),
                        }
                    }
                }
                used.push(ready);
            }
            match out.len() == types.len() {
                true => Ok(out),
                false => Err(crate::other_count(types.len(), out.len())),
            }
        })?;
        if self.several.len() >= KEPT {
            self.several.clear();
        }
        self.several.insert(ask.sql.clone(), used);
        Ok(done)
    }

    /// Adds what a statement changed.
    fn count(&mut self, rows: i64) {
        self.changed += rows as u64;
    }
}

/// Runs it to its end, and says how many rows it changed.
fn finish(conn: &Conn, stmt: &Stmt) -> Result<i64, Error> {
    let before = conn.total_changes();
    while stmt.step()? {}
    Ok(if conn.total_changes() == before { 0 } else { conn.changes() })
}

fn all(ready: &mut Ready, ty: &Type) -> Result<Value, Error> {
    let mut rows = vec![];
    while ready.stmt.step()? {
        rows.push(ready.read(ty, rows.len())?);
        if rows.len() > MAX_ROWS {
            return Err(too_many_rows());
        }
    }
    // A type that does not fit is a slip also when there is no row.
    if rows.is_empty() {
        ready.row(ty)?;
    }
    Ok(Value::list(rows))
}

fn only(ready: &mut Ready, ty: &Type) -> Result<Value, Error> {
    if !ready.stmt.step()? {
        ready.row(ty)?;
        return Ok(Value::None);
    }
    let first = ready.read(ty, 0)?;
    match ready.stmt.step()? {
        true => Err(crate::more_than_one()),
        false => Ok(Value::some(first)),
    }
}

impl Connection for Lite {
    fn query(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error> {
        let (rows, changed) = self.with(ask, |conn, ready| {
            ready.bind(ask.given, false)?;
            let before = conn.total_changes();
            let rows = all(ready, ty)?;
            Ok((rows, if conn.total_changes() == before { 0 } else { conn.changes() }))
        })?;
        self.count(changed);
        Ok(rows)
    }

    fn one(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error> {
        let (row, changed) = self.with(ask, |conn, ready| {
            ready.bind(ask.given, false)?;
            let before = conn.total_changes();
            let row = only(ready, ty)?;
            Ok((row, if conn.total_changes() == before { 0 } else { conn.changes() }))
        })?;
        self.count(changed);
        Ok(row)
    }

    fn run(&mut self, ask: &Ask) -> Result<i64, Error> {
        if !self.ready.contains_key(ask.sql) {
            match self.take(ask.sql)? {
                Some(ready) => self.keep(ask.sql, ready),
                None => {
                    let rows = self.each(ask)?;
                    self.count(rows);
                    return Ok(rows);
                }
            }
        }
        let rows = self.with(ask, |conn, ready| {
            ready.bind(ask.given, false)?;
            finish(conn, &ready.stmt)
        })?;
        self.count(rows);
        Ok(rows)
    }

    fn batch(&mut self, ask: &Ask, items: &[Value]) -> Result<i64, Error> {
        let rows = self.with(ask, |conn, ready| {
            let mut rows = 0;
            for item in items {
                ready.bind(item, false)?;
                rows += finish(conn, &ready.stmt)?;
                ready.stmt.reset();
            }
            Ok(rows)
        })?;
        self.count(rows);
        Ok(rows)
    }

    fn many(&mut self, ask: &Ask, types: &[Type]) -> Result<Vec<Value>, Error> {
        let known = self.several.remove(ask.sql);
        let text = if known.is_none() { sql::rewrite(ask.sql, sign).0 } else { String::new() };
        // Statements that only read see the same moment, and look at the file once and not each time.
        let same = !self.conn.in_transaction()
            && known.as_ref().is_some_and(|all| all.iter().all(|r| r.stmt.reads_only() && !r.columns.is_empty()));
        if same {
            self.quick("begin", ask.going)?;
        }
        let done = self.results(ask, types, known, &text);
        if same {
            let end = self.quick("commit", &|| Ok(()));
            return done.and_then(|done| end.map(|()| done));
        }
        done
    }

    fn begin(&mut self, depth: usize, going: Going) -> Result<(), Error> {
        // Whoever only reads first and writes later could find that somebody else has written between, and would have to begin again.
        self.quick(&if depth == 0 { "begin immediate".into() } else { format!("savepoint tanda_{depth}") }, going)
    }

    fn commit(&mut self, depth: usize, going: Going) -> Result<(), Error> {
        if !self.conn.in_transaction() {
            return Err(refused("the transaction is over already: an error or the SQL has ended it".into()));
        }
        self.quick(&if depth == 0 { "commit".into() } else { format!("release tanda_{depth}") }, going)
    }

    fn rollback(&mut self, depth: usize) -> Result<(), Error> {
        // They would keep it from ending.
        self.cursors.clear();
        if !self.conn.in_transaction() {
            return Ok(());
        }
        let sql = if depth == 0 { "rollback".into() } else { format!("rollback to tanda_{depth}; release tanda_{depth}") };
        self.simple(&sql, &|| Ok(()))
    }

    fn open(&mut self, ask: &Ask, id: u64) -> Result<(), Error> {
        let mut ready = self.only(ask.sql)?;
        // The values of the program may be gone before the last row.
        if let Err(e) = ready.bind(ask.given, true) {
            ready.stmt.reset();
            return Err(e);
        }
        self.cursors.insert(id, (ready, 0));
        Ok(())
    }

    fn next(&mut self, id: u64, ty: &Type, going: Going) -> Result<Option<Value>, Error> {
        let Some((ready, at)) = self.cursors.get_mut(&id) else { return Ok(None) };
        let row = self.conn.watched(going, || match ready.stmt.step()? {
            true => ready.read(ty, *at).map(Some),
            false => ready.row(ty).map(|_| None),
        });
        *at += 1;
        if !matches!(row, Ok(Some(_))) {
            self.cursors.remove(&id);
        }
        row
    }

    fn shut(&mut self, id: u64) {
        self.cursors.remove(&id);
    }

    fn changed(&mut self) -> u64 {
        std::mem::take(&mut self.changed)
    }

    fn is_good(&self) -> bool {
        !self.conn.in_transaction()
    }
}

impl Lite {
    /// Statements without parameters and without rows, each one read once
    /// One statement without values, which stays ready
    fn quick(&mut self, sql: &str, going: Going) -> Result<(), Error> {
        self.with(&Ask { sql: &Arc::from(sql), given: &Value::Unit, going }, |conn, ready| finish(conn, &ready.stmt).map(drop))
    }

    fn simple(&mut self, sql: &str, going: Going) -> Result<(), Error> {
        self.each(&Ask { sql: &Arc::from(sql), given: &Value::Unit, going }).map(drop)
    }

    /// Several statements, where a later one may need what an earlier one made
    fn each(&mut self, ask: &Ask) -> Result<i64, Error> {
        let (text, _) = sql::rewrite(ask.sql, sign);
        let conn = &self.conn;
        conn.watched(ask.going, || {
            let (mut rest, mut rows) = (&text[..], 0);
            loop {
                let (stmt, end) = conn.prepare(rest, false)?;
                rest = &rest[end..];
                let Some(stmt) = stmt else { return Ok(rows) };
                let mut ready = Ready::new(stmt, Names::of(ask.sql));
                ready.bind(ask.given, false)?;
                rows += finish(conn, &ready.stmt)?;
            }
        })
    }
}
