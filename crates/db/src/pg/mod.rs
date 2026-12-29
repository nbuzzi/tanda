//! PostgreSQL, by its protocol of messages (version 3), as chapter 55 of its documentation has it.
//!
//! A statement is sent with its parameters, and rows come back in the form in which the server has them, so a number is never written as
//! text and read again. What needs no answer waits in `out` and travels with the next question: beginning a transaction costs no way of
//! its own.
mod address;
mod login;
mod stream;
mod trial;
mod types;

pub use address::Address;
pub use trial::Trial;
pub use types::List;

use crate::given::Names;
use crate::row::{refused, Raw, Row, Source};
use crate::{too_many_rows, Ask, Connection, Going, MAX_ROWS};
use std::collections::HashMap;
use std::sync::Arc;
use stream::{gone, network, Stream};
use tanda_core::sql::{self, In};
use tanda_core::value::Record;
use tanda_core::{Error, Type, Value};
use types::Kind;

/// So many statements are kept ready.
const KEPT: usize = 200;
/// So much is read at once.
const CHUNK: usize = 64 << 10;
/// No message of a server is as long as this. More is another protocol.
const LONGEST: usize = 1 << 30;
/// So many rows a cursor asks for.
const ROWS: u32 = 1000;
/// Of a long list, so much is sent before the answers are read. Neither side waits with full hands for the other then.
const PART: usize = 128 << 10;
const MANY: usize = 2000;

/// A statement that the server has read
struct Ready {
    id: u64,
    names: Names,
    params: Vec<u32>,
    columns: Vec<Arc<str>>,
    kinds: Vec<(Kind, u32)>,
    row: Option<(Type, Row)>,
    used: u64,
}

/// A cursor
struct Reading {
    sql: Arc<str>,
    ready: Ready,
    /// Rows that are here already: the messages without their heads
    rows: std::collections::VecDeque<Vec<u8>>,
    /// The server has more.
    more: bool,
    at: usize,
}

pub struct Pg {
    stream: Stream,
    address: Arc<Address>,
    input: Vec<u8>,
    /// What of `input` is not used yet
    from: usize,
    to: usize,
    out: Vec<u8>,
    /// So many answers are still to come for what was sent before the question of now.
    owed: usize,
    /// `I` outside of a transaction, `T` in one, `E` in one that has failed
    status: u8,
    /// What a server wants to know to end a statement
    key: Vec<u8>,
    broken: bool,
    /// A cursor outside of a transaction has the connection open in the middle of a statement.
    open: bool,
    ready: HashMap<Arc<str>, Ready, foldhash::fast::RandomState>,
    /// The names in `ready` of the statements of texts that have several
    several: HashMap<Arc<str>, Arc<[Arc<str>]>, foldhash::fast::RandomState>,
    cursors: HashMap<u64, Reading>,
    turn: u64,
    changed: u64,
    offsets: Vec<(usize, i32)>,
    /// The code of the last error of the server, such as 23505
    last_code: String,
}

/// `@name` as PostgreSQL takes it
fn sign(i: usize, inside: In) -> String {
    let i = i + 1;
    match inside {
        In::No | In::Brackets => format!("${i}"),
        In::List(_) => format!("= any(${i})"),
        In::NotList(_) => format!("<> all(${i})"),
    }
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data.split(|b| *b == 0).next().unwrap_or(&[])).into_owned()
}

/// The words of an error, and its code when it is one of the server
fn failure(message: &[u8]) -> (Error, String) {
    let parts = message.split(|b| *b == 0).filter(|part| !part.is_empty());
    let find = |field: u8| parts.clone().find(|p| p[0] == field).map(|p| String::from_utf8_lossy(&p[1..]).into_owned());
    let (code, msg) = (find(b'C').unwrap_or_default(), find(b'M').unwrap_or_else(|| "an error without words".into()));
    // Classes 08 and 28 are the connection and the login, 57P what ends it. The detail is left out: it has values of other people.
    let error = match &code {
        c if c.starts_with("08") || c.starts_with("28") || c.starts_with("57P") || c.starts_with("53") => {
            network(format!("the database says: {msg}"))
        }
        c if c == "25006" => refused(crate::READS_ONLY.into()),
        _ => refused(msg),
    };
    (error, code)
}

fn bad_message() -> Error {
    network("the database sent a message that PostgreSQL does not have")
}

fn number(data: &[u8], at: usize) -> Result<i32, Error> {
    data.get(at..at + 4).and_then(|b| b.try_into().ok()).map(i32::from_be_bytes).ok_or_else(bad_message)
}
fn short(data: &[u8], at: usize) -> Result<usize, Error> {
    data.get(at..at + 2).and_then(|b| b.try_into().ok()).map(|b| u16::from_be_bytes(b).into()).ok_or_else(bad_message)
}

/// Reads a row: the places of its columns, and then its values.
fn read_row(
    data: &[u8],
    row: &Row,
    columns: &[Arc<str>],
    kinds: &[(Kind, u32)],
    offsets: &mut Vec<(usize, i32)>,
    at: usize,
) -> Result<Value, Error> {
    offsets.clear();
    let mut place = 2;
    for _ in 0..short(data, 0)? {
        let len = number(data, place)?;
        place += 4;
        offsets.push((place, len));
        place += usize::try_from(len).unwrap_or(0);
    }
    if place > data.len() || offsets.len() != kinds.len() {
        return Err(bad_message());
    }
    row.read(&Columns { data, offsets, kinds }, columns, at)
}

/// A row, with the places of its columns
struct Columns<'a> {
    data: &'a [u8],
    offsets: &'a [(usize, i32)],
    kinds: &'a [(Kind, u32)],
}

impl Source for Columns<'_> {
    #[inline]
    fn get<'a>(&'a self, i: usize, room: &'a mut String) -> Result<Raw<'a>, String> {
        let ((from, len), (kind, oid)) = (self.offsets[i], self.kinds[i]);
        types::raw(kind, oid, usize::try_from(len).ok().map(|len| &self.data[from..from + len]), room)
    }
}

/// How many rows `INSERT 0 5` and `UPDATE 5` changed
fn changed_by(tag: &[u8]) -> i64 {
    let tag = text(tag);
    let mut words = tag.split(' ');
    match words.next() {
        Some("INSERT" | "UPDATE" | "DELETE" | "MERGE" | "COPY") => words.next_back().and_then(|n| n.parse().ok()).unwrap_or(0),
        _ => 0,
    }
}

impl Pg {
    /// Can it be asked something?
    pub fn goes(&self) -> bool {
        !self.broken && !self.open
    }

    pub fn open(address: &Arc<Address>, roots: Option<&[u8]>, reads_only: bool, going: Going) -> Result<Pg, Error> {
        let mut pg = Pg {
            stream: Stream::open(address, roots, going)?,
            address: address.clone(),
            input: vec![0; CHUNK],
            from: 0,
            to: 0,
            out: Vec::with_capacity(1024),
            owed: 0,
            status: b'I',
            key: vec![],
            broken: false,
            open: false,
            ready: HashMap::default(),
            several: HashMap::default(),
            cursors: HashMap::new(),
            turn: 0,
            changed: 0,
            offsets: vec![],
            last_code: String::new(),
        };
        pg.login(reads_only, going)?;
        Ok(pg)
    }

    fn login(&mut self, reads_only: bool, going: Going) -> Result<(), Error> {
        let address = self.address.clone();
        let mut start = 196_608u32.to_be_bytes().to_vec();
        let mut options =
            vec![("user", &*address.user), ("database", &*address.database), ("client_encoding", "UTF8"), ("application_name", "tanda")];
        if reads_only {
            options.push(("default_transaction_read_only", "on"));
        }
        for (name, value) in options {
            for part in [name, value] {
                start.extend(part.as_bytes());
                start.push(0);
            }
        }
        start.push(0);
        self.out.extend((start.len() as u32 + 4).to_be_bytes());
        self.out.extend(start);
        self.flush(going)?;
        let mut scram = None;
        let password = || {
            let msg = "the database asks for a password, and its address has none";
            address.password.as_deref().ok_or_else(|| network(msg))
        };
        // Whoever listens on this computer or behind TLS may see it.
        let is_private = !matches!(self.stream, Stream::Plain(_)) || address::is_here(&address.host);
        loop {
            let (tag, range) = self.message(going)?;
            let data = &self.input[range];
            match tag {
                b'R' => {
                    let answer = match number(data, 0)? {
                        0 => continue,
                        3 if is_private => password()?.to_string() + "\0",
                        3 => return Err(network("the database asks for the password without protection: use sslmode=verify-full")),
                        5 => login::md5(&address.user, password()?, data.get(4..8).ok_or_else(bad_message)?) + "\0",
                        10 => {
                            if !data[4..].split(|b| *b == 0).any(|way| way == b"SCRAM-SHA-256") {
                                return Err(network("the database knows no way to log in that is supported here"));
                            }
                            let new = login::Scram::new(password()?)?;
                            let first = new.first();
                            scram = Some(new);
                            let mut out = b"SCRAM-SHA-256\0".to_vec();
                            out.extend((first.len() as u32).to_be_bytes());
                            out.extend(first.as_bytes());
                            self.put(b'p', |o| o.extend(out));
                            self.flush(going)?;
                            continue;
                        }
                        11 => scram.as_mut().ok_or_else(bad_message)?.answer(&text(&data[4..]))?,
                        12 => {
                            scram.as_ref().ok_or_else(bad_message)?.check(&text(&data[4..]))?;
                            continue;
                        }
                        _ => {
                            return Err(network(
                                "the database asks for a way to log in that is not supported: scram-sha-256, md5 and password are",
                            ))
                        }
                    };
                    self.put(b'p', |o| o.extend(answer.into_bytes()));
                    self.flush(going)?;
                }
                b'K' => self.key = data.to_vec(),
                b'E' => return Err(failure(data).0),
                b'Z' => return Ok(()),
                // A server that speaks an older version of 3 says what it does not know.
                b'v' => {}
                _ => return Err(bad_message()),
            }
        }
    }

    // ---- messages ----

    /// Adds a message, with its length.
    fn put(&mut self, tag: u8, body: impl FnOnce(&mut Vec<u8>)) {
        self.out.push(tag);
        let at = self.out.len();
        self.out.extend([0; 4]);
        body(&mut self.out);
        let len = (self.out.len() - at) as u32;
        self.out[at..at + 4].copy_from_slice(&len.to_be_bytes());
    }

    fn flush(&mut self, going: Going) -> Result<(), Error> {
        let out = std::mem::take(&mut self.out);
        let sent = self.guarded(going, |me, going| me.stream.send(&out, going));
        self.out = out;
        self.out.clear();
        if self.out.capacity() > 1 << 20 {
            self.out = Vec::with_capacity(1024);
        }
        sent
    }

    /// When waiting ends with an error, nobody knows what still comes, so the connection is not used again. Then the server is told to stop.
    fn guarded<T>(&mut self, going: Going, work: impl FnOnce(&mut Self, Going) -> Result<T, Error>) -> Result<T, Error> {
        let mut stopped = false;
        let stops = std::cell::Cell::new(false);
        let done = work(self, &|| going().inspect_err(|_| stops.set(true)));
        if done.is_err() {
            self.broken = true;
            stopped = stops.get();
        }
        if stopped && !self.key.is_empty() {
            stream::cancel(&self.address, &self.key);
        }
        done
    }

    /// The next message that says something: its kind, and where its contents are in `input`
    fn message(&mut self, going: Going) -> Result<(u8, std::ops::Range<usize>), Error> {
        loop {
            let have = self.to - self.from;
            if have >= 5 {
                let len = number(&self.input, self.from + 1)?;
                let len = usize::try_from(len).ok().filter(|l| (4..LONGEST).contains(l)).ok_or_else(|| {
                    self.broken = true;
                    bad_message()
                })?;
                if have > len {
                    let (tag, start) = (self.input[self.from], self.from + 5);
                    self.from += len + 1;
                    // Notices, settings and what others said with `notify`
                    if matches!(tag, b'N' | b'S' | b'A') {
                        continue;
                    }
                    return Ok((tag, start..start + len - 4));
                }
                self.room(len + 1);
            } else {
                self.room(5);
            }
            let to = self.to;
            let n = self.guarded(going, |me, going| {
                let Pg { stream, input, .. } = me;
                stream.receive(&mut input[to..], going)
            })?;
            self.to += n;
        }
    }

    /// Makes room for a message of this length, from `from` on.
    fn room(&mut self, len: usize) {
        if self.from == self.to {
            (self.from, self.to) = (0, 0);
        }
        if self.input.len() - self.from < len || self.to == self.input.len() {
            self.input.copy_within(self.from..self.to, 0);
            (self.from, self.to) = (0, self.to - self.from);
            if self.input.len() < len.max(self.to + 1) {
                self.input.resize(len.max(self.to + 1).next_power_of_two(), 0);
            }
        }
    }

    fn sync(&mut self) {
        self.put(b'S', |_| {});
    }

    fn simple(&mut self, sql: &str) {
        self.put(b'Q', |o| {
            o.extend(sql.as_bytes());
            o.push(0);
        });
    }

    /// Reads until the server is ready for the next question. `each` gets every message on the way, and its first error is the result,
    /// after the rest was read.
    fn until_ready(
        &mut self,
        going: Going,
        mut each: impl FnMut(&mut Self, u8, std::ops::Range<usize>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut error = None;
        loop {
            let (tag, range) = self.message(going)?;
            match tag {
                b'Z' => {
                    self.status = self.input.get(range.start).copied().unwrap_or(b'I');
                    return error.map_or(Ok(()), Err);
                }
                b'E' => {
                    let (e, code) = failure(&self.input[range]);
                    // The server ends the connection after these.
                    self.broken |= e.code == "R013";
                    if error.is_none() {
                        (error, self.last_code) = (Some(e), code);
                    }
                    if self.broken {
                        return Err(error.unwrap_or_else(gone));
                    }
                }
                // Copying from or to the program is not there.
                b'G' | b'W' => {
                    self.put(b'f', |o| o.extend(b"not supported\0"));
                    self.flush(going)?;
                }
                _ if error.is_some() => {}
                _ => {
                    if let Err(e) = each(self, tag, range) {
                        error = Some(e);
                    }
                }
            }
        }
    }

    /// Reads the answers to what was sent before without waiting, such as `begin`.
    fn settle(&mut self, going: Going) -> Result<(), Error> {
        if self.owed > 0 && !self.out.is_empty() {
            self.flush(going)?;
        }
        while self.owed > 0 {
            self.owed -= 1;
            self.until_ready(going, |_, _, _| Ok(()))?;
        }
        Ok(())
    }

    // ---- statements ----

    /// The statement of this text, taken out of those that are ready. `keep` puts it back.
    fn take(&mut self, sql: &Arc<str>, going: Going) -> Result<Ready, Error> {
        if let Some(ready) = self.ready.remove(sql) {
            return Ok(ready);
        }
        let (text, _) = sql::rewrite(sql, sign);
        let statements = sql::statements(&text);
        if statements.len() != 1 {
            let several = "this takes one statement: db.run runs several without parameters, and db.many gives all results";
            return Err(refused(if statements.is_empty() { "the SQL is empty" } else { several }.into()));
        }
        self.read(&text, Names::of(sql), going)
    }

    /// Lets the server read a statement, and learns what it takes and gives.
    fn read(&mut self, text: &str, names: Names, going: Going) -> Result<Ready, Error> {
        self.turn += 1;
        let id = self.turn;
        self.put(b'P', |o| {
            o.extend(format!("s{id}\0{text}\0").as_bytes());
            o.extend([0, 0]);
        });
        self.put(b'D', |o| o.extend(format!("Ss{id}\0").as_bytes()));
        self.sync();
        self.flush(going)?;
        self.settle(going)?;
        let mut ready = Ready { id, names, params: vec![], columns: vec![], kinds: vec![], row: None, used: 0 };
        self.until_ready(going, |me, tag, range| {
            let data = &me.input[range];
            match tag {
                b't' => {
                    ready.params = (0..short(data, 0)?).map(|i| number(data, 2 + 4 * i).map(|n| n as u32)).collect::<Result<_, _>>()?;
                }
                b'T' => {
                    let mut at = 2;
                    for _ in 0..short(data, 0)? {
                        let name = text_at(data, at)?;
                        at += name.len() + 1;
                        let oid = number(data, at + 6)? as u32;
                        ready.kinds.push((types::kind(oid), oid));
                        ready.columns.push(name.into());
                        at += 18;
                    }
                }
                _ => {}
            }
            Ok(())
        })?;
        if ready.params.len() > ready.names.len() {
            self.forget(ready.id);
            return Err(refused("parameters are written @name in the SQL, and not $1".into()));
        }
        Ok(ready)
    }

    /// The server may forget a statement. It is told with the next question.
    fn forget(&mut self, id: u64) {
        self.put(b'C', |o| o.extend(format!("Ss{id}\0").as_bytes()));
        self.sync();
        self.owed += 1;
    }

    fn keep(&mut self, sql: &Arc<str>, mut ready: Ready) {
        self.turn += 1;
        ready.used = self.turn;
        if self.ready.len() >= KEPT {
            if let Some(old) = self.ready.iter().min_by_key(|(_, r)| r.used).map(|(sql, _)| sql.clone()) {
                if let Some(old) = self.ready.remove(&old) {
                    self.forget(old.id);
                }
            }
        }
        if let Some(old) = self.ready.insert(sql.clone(), ready) {
            self.forget(old.id);
        }
    }

    /// Sends the parameters, and asks for the rows. `most` is 0 for all of them.
    fn ask(&mut self, ready: &mut Ready, given: &Value, portal: &str, most: u32) -> Result<(), Error> {
        let start = self.out.len();
        let Ready { names, params, id, kinds, .. } = ready;
        // The forms are not known before the values were written, and stand before them.
        let mut values = vec![];
        let mut forms = vec![0u16; params.len()];
        let bound = names.each(given, |i, name, value| {
            let Some(oid) = params.get(i) else { return Ok(()) };
            forms[i] = u16::from(types::put(&mut values, *oid, value, name)?);
            Ok(())
        });
        if let Err(e) = bound {
            self.out.truncate(start);
            return Err(e);
        }
        self.put(b'B', |o| {
            o.extend(portal.as_bytes());
            o.extend(b"\0s");
            o.extend(id.to_string().as_bytes());
            o.push(0);
            for form in [&[forms.len() as u16][..], &forms, &[params.len() as u16]].concat() {
                o.extend(form.to_be_bytes());
            }
            o.extend(&values);
            o.extend((kinds.len() as u16).to_be_bytes());
            for (kind, _) in kinds.iter() {
                o.extend(u16::from(kind.is_binary()).to_be_bytes());
            }
        });
        self.put(b'E', |o| {
            o.extend(portal.as_bytes());
            o.push(0);
            o.extend(most.to_be_bytes());
        });
        Ok(())
    }

    /// Reads the result of one statement, whose rows go to `give`.
    fn rows(&mut self, going: Going, mut give: impl FnMut(&mut Self, std::ops::Range<usize>) -> Result<(), Error>) -> Result<i64, Error> {
        let mut rows = 0;
        self.until_ready(going, |me, tag, range| {
            match tag {
                b'D' => give(me, range)?,
                b'C' => rows += changed_by(&me.input[range]),
                _ => {}
            }
            Ok(())
        })?;
        Ok(rows)
    }

    /// One statement with its rows. When somebody has changed the tables since it was read, it is read again, once.
    fn whole<T>(
        &mut self,
        ask: &Ask,
        ty: Option<&Type>,
        mut give: impl FnMut(Value) -> Result<(), Error>,
        end: impl FnOnce() -> T,
    ) -> Result<(T, i64), Error> {
        let mut again = true;
        loop {
            let free = self.status == b'I' && self.owed == 0;
            let mut ready = self.take(ask.sql, ask.going)?;
            if let Some(ty) = ty {
                if let Err(e) = ready.fit(ty) {
                    self.keep(ask.sql, ready);
                    return Err(e);
                }
            }
            if let Err(e) = self.ask(&mut ready, ask.given, "", 0) {
                self.keep(ask.sql, ready);
                return Err(e);
            }
            self.sync();
            self.flush(ask.going)?;
            self.last_code.clear();
            if let Err(e) = self.settle(ask.going) {
                // The answer to this question still comes, and says the same.
                let _ = self.until_ready(ask.going, |_, _, _| Ok(()));
                return Err(e);
            }
            let mut at = 0;
            let done = self.rows(ask.going, |me, range| {
                let Some((_, row)) = &ready.row else { return Ok(()) };
                let value = read_row(&me.input[range], row, &ready.columns, &ready.kinds, &mut me.offsets, at)?;
                at += 1;
                give(value)
            });
            // `cached plan must not change result type`, and a statement that somebody between here and the server has forgotten
            let stale = matches!(&*self.last_code, "0A000" | "26000") && done.is_err();
            if stale && free && again && at == 0 && !self.broken {
                self.forget(ready.id);
                again = false;
                continue;
            }
            if stale {
                self.forget(ready.id);
            } else {
                self.keep(ask.sql, ready);
            }
            return done.map(|rows| (end(), rows));
        }
    }

    fn count(&mut self, rows: i64) {
        self.changed += rows as u64;
    }

    fn one_of(first: &mut Option<Value>, value: Value) -> Result<(), Error> {
        match first {
            None => *first = Some(value),
            Some(_) => return Err(crate::more_than_one()),
        }
        Ok(())
    }

    /// The next rows of a cursor
    fn more(&mut self, id: u64, going: Going) -> Result<(), Error> {
        let Some(mut reading) = self.cursors.remove(&id) else { return Ok(()) };
        self.put(b'E', |o| {
            o.extend(format!("c{id}\0").as_bytes());
            o.extend(ROWS.to_be_bytes());
        });
        let done = self.part(&mut reading, going);
        self.cursors.insert(id, reading);
        done
    }

    /// Reads the rows that `E` asked for. Outside of a transaction the server must not be told that this is the end, because the rest of
    /// the rows would go with it.
    fn part(&mut self, reading: &mut Reading, going: Going) -> Result<(), Error> {
        if self.open {
            self.put(b'H', |_| {});
        } else {
            self.sync();
        }
        self.flush(going)?;
        self.settle(going)?;
        reading.more = false;
        if !self.open {
            let Reading { rows, more, .. } = reading;
            return self.until_ready(going, |me, tag, range| {
                match tag {
                    b'D' => rows.push_back(me.input[range].to_vec()),
                    b's' => *more = true,
                    _ => {}
                }
                Ok(())
            });
        }
        loop {
            let (tag, range) = self.message(going)?;
            match tag {
                b'D' => reading.rows.push_back(self.input[range].to_vec()),
                b's' => {
                    reading.more = true;
                    return Ok(());
                }
                b'C' => {
                    let rows = changed_by(&self.input[range]);
                    self.count(rows);
                    return self.finish(going);
                }
                b'I' => return self.finish(going),
                b'E' => {
                    let error = failure(&self.input[range]).0;
                    let _ = self.finish(going);
                    return Err(error);
                }
                _ => {}
            }
        }
    }

    /// Ends the open statement of a cursor.
    fn finish(&mut self, going: Going) -> Result<(), Error> {
        self.open = false;
        self.sync();
        self.flush(going)?;
        self.until_ready(going, |_, _, _| Ok(()))
    }
}

fn text_at(data: &[u8], at: usize) -> Result<&str, Error> {
    let rest = data.get(at..).ok_or_else(bad_message)?;
    let end = rest.iter().position(|b| *b == 0).ok_or_else(bad_message)?;
    std::str::from_utf8(&rest[..end]).map_err(|_| bad_message())
}

impl Ready {
    fn fit(&mut self, ty: &Type) -> Result<(), Error> {
        if !matches!(&self.row, Some((old, _)) if old == ty) {
            self.row = Some((ty.clone(), Row::of(ty, &self.columns)?));
        }
        Ok(())
    }
}

impl Connection for Pg {
    fn query(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error> {
        let mut all = vec![];
        let ((), rows) = self.whole(
            ask,
            Some(ty),
            |value| {
                all.push(value);
                if all.len() > MAX_ROWS {
                    return Err(too_many_rows());
                }
                Ok(())
            },
            || (),
        )?;
        self.count(rows);
        Ok(Value::list(all))
    }

    fn one(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error> {
        let mut first = None;
        let ((), rows) = self.whole(ask, Some(ty), |value| Pg::one_of(&mut first, value), || ())?;
        self.count(rows);
        Ok(Value::option(first))
    }

    fn run(&mut self, ask: &Ask) -> Result<i64, Error> {
        let rows = if matches!(ask.given, Value::Unit) && !self.ready.contains_key(ask.sql) && sql::statements(ask.sql).len() > 1 {
            if let Some(p) = sql::params(ask.sql).first() {
                return Err(refused(format!("the SQL has @{}, and nothing gives it a value", p.name)));
            }
            self.simple(ask.sql);
            self.flush(ask.going)?;
            self.settle(ask.going)?;
            self.rows(ask.going, |_, _| Ok(()))?
        } else {
            self.whole(ask, None, |_| Ok(()), || ())?.1
        };
        self.count(rows);
        Ok(rows)
    }

    fn batch(&mut self, ask: &Ask, items: &[Value]) -> Result<i64, Error> {
        let mut ready = self.take(ask.sql, ask.going)?;
        let (mut rows, mut from) = (0, 0);
        let mut done = Ok(());
        while from < items.len() && done.is_ok() {
            let start = self.out.len();
            let mut to = from;
            while to < items.len() && to - from < MANY && self.out.len() - start < PART {
                if let Err(e) = self.ask(&mut ready, &items[to], "", 0) {
                    done = Err(e);
                    break;
                }
                to += 1;
            }
            self.sync();
            self.flush(ask.going)?;
            self.settle(ask.going)?;
            match self.rows(ask.going, |_, _| Ok(())) {
                Ok(n) => rows += n,
                // What the database says is about an earlier one than what could not be sent.
                Err(e) => done = Err(e),
            }
            from = to;
        }
        self.keep(ask.sql, ready);
        done?;
        self.count(rows);
        Ok(rows)
    }

    fn many(&mut self, ask: &Ask, types: &[Type]) -> Result<Vec<Value>, Error> {
        // Each is kept by the whole text and its place in it.
        let keys = match self.several.get(ask.sql) {
            Some(keys) => keys.clone(),
            None => {
                let count = sql::statements(&sql::rewrite(ask.sql, sign).0).len();
                let keys: Arc<[Arc<str>]> = (0..count).map(|i| Arc::from(format!("{i}\0{}", ask.sql))).collect();
                if self.several.len() >= KEPT {
                    self.several.clear();
                }
                self.several.insert(ask.sql.clone(), keys.clone());
                keys
            }
        };
        let mut all = vec![];
        for (i, by) in keys.iter().cloned().enumerate() {
            let ready = match self.ready.remove(&by) {
                Some(ready) => Ok(ready),
                None => {
                    let (text, _) = sql::rewrite(ask.sql, sign);
                    self.read(sql::statements(&text)[i], Names::of(ask.sql), ask.going)
                }
            };
            match ready {
                Ok(ready) => all.push((by, ready)),
                Err(e) => {
                    all.into_iter().for_each(|(by, ready)| self.keep(&by, ready));
                    return Err(e);
                }
            }
        }
        let results = all.iter().filter(|(_, r)| !r.columns.is_empty()).count();
        let mut done = if results == types.len() { Ok(()) } else { Err(crate::other_count(types.len(), results)) };
        let mut out: Vec<Vec<Value>> = vec![];
        for (_, ready) in &mut all {
            if ready.columns.is_empty() {
                continue;
            }
            if let (Ok(()), Some(Type::List(ty) | Type::Option(ty))) = (&done, types.get(out.len())) {
                done = ready.fit(ty);
            }
            out.push(vec![]);
        }
        let start = self.out.len();
        for (_, ready) in &mut all {
            if done.is_ok() {
                done = self.ask(ready, ask.given, "", 0);
            }
        }
        if done.is_err() {
            self.out.truncate(start);
        } else {
            self.sync();
            self.flush(ask.going)?;
            self.settle(ask.going)?;
            let (mut which, mut result) = (0, 0);
            let mut rows = 0;
            done = self.until_ready(ask.going, |me, tag, range| {
                match tag {
                    b'D' => {
                        let ready = &all[which].1;
                        let Some((_, row)) = &ready.row else { return Ok(()) };
                        let at = out[result].len();
                        out[result].push(read_row(&me.input[range], row, &ready.columns, &ready.kinds, &mut me.offsets, at)?);
                    }
                    b'C' | b'I' => {
                        rows += changed_by(&me.input[range]);
                        result += usize::from(!all[which].1.columns.is_empty());
                        which += 1;
                    }
                    _ => {}
                }
                Ok(())
            });
            self.count(rows);
        }
        all.into_iter().for_each(|(by, ready)| self.keep(&by, ready));
        done?;
        let of = out.into_iter().zip(types).map(|(mut rows, ty)| match ty {
            Type::Option(_) if rows.len() > 1 => Err(crate::more_than_one()),
            Type::Option(_) => Ok(Value::option(rows.pop())),
            _ => Ok(Value::list(rows)),
        });
        of.collect()
    }

    fn begin(&mut self, depth: usize, _: Going) -> Result<(), Error> {
        // It travels with the first statement.
        self.simple(&if depth == 0 { "begin".into() } else { format!("savepoint tanda_{depth}") });
        self.owed += 1;
        if depth == 0 {
            self.status = b'T';
        }
        Ok(())
    }

    fn commit(&mut self, depth: usize, going: Going) -> Result<(), Error> {
        self.settle(going)?;
        match self.status {
            b'I' => return Err(refused("the transaction is over already: the SQL has ended it".into())),
            b'E' => {
                return Err(refused("the transaction cannot be written: a statement in it has failed, and its error was caught".into()))
            }
            _ => {}
        }
        self.simple(&if depth == 0 { "commit".into() } else { format!("release savepoint tanda_{depth}") });
        self.flush(going)?;
        self.until_ready(going, |_, _, _| Ok(()))
    }

    fn rollback(&mut self, depth: usize) -> Result<(), Error> {
        if self.broken {
            return Ok(());
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let going = || if std::time::Instant::now() < end { Ok(()) } else { Err(gone()) };
        if depth == 0 {
            self.cursors.clear();
        }
        self.simple(&if depth == 0 {
            "rollback".into()
        } else {
            format!("rollback to savepoint tanda_{depth}; release savepoint tanda_{depth}")
        });
        self.flush(&going)?;
        let _ = self.settle(&going);
        self.until_ready(&going, |_, _, _| Ok(()))
    }

    fn open(&mut self, ask: &Ask, id: u64) -> Result<(), Error> {
        self.settle(ask.going)?;
        let mut ready = self.take(ask.sql, ask.going)?;
        if let Err(e) = self.ask(&mut ready, ask.given, &format!("c{id}"), ROWS) {
            self.keep(ask.sql, ready);
            return Err(e);
        }
        self.open = self.status == b'I';
        let mut reading = Reading { sql: ask.sql.clone(), ready, rows: Default::default(), more: false, at: 0 };
        self.part(&mut reading, ask.going)?;
        self.cursors.insert(id, reading);
        Ok(())
    }

    fn next(&mut self, id: u64, ty: &Type, going: Going) -> Result<Option<Value>, Error> {
        loop {
            let Some(reading) = self.cursors.get_mut(&id) else {
                return Err(refused("the transaction of these rows is over".into()));
            };
            let Reading { ready, rows, at, .. } = reading;
            ready.fit(ty)?;
            if let (Some(data), Some((_, row))) = (rows.pop_front(), &ready.row) {
                *at += 1;
                return read_row(&data, row, &ready.columns, &ready.kinds, &mut self.offsets, *at - 1).map(Some);
            }
            if !reading.more {
                self.shut(id);
                return Ok(None);
            }
            self.more(id, going)?;
        }
    }

    fn shut(&mut self, id: u64) {
        let Some(reading) = self.cursors.remove(&id) else { return };
        if self.broken {
            return;
        }
        if self.open {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let _ = self.finish(&|| if std::time::Instant::now() < end { Ok(()) } else { Err(gone()) });
        } else if self.status == b'T' {
            self.put(b'C', |o| o.extend(format!("Pc{id}\0").as_bytes()));
            self.sync();
            self.owed += 1;
        }
        self.keep(&reading.sql.clone(), reading.ready);
    }

    fn changed(&mut self) -> u64 {
        std::mem::take(&mut self.changed)
    }

    fn is_good(&self) -> bool {
        !self.broken && !self.open && self.status == b'I'
    }

    fn call(&mut self, name: &str, args: &[&str], going: Going) -> Result<String, Error> {
        // The name becomes a part of the SQL, so it has to be nothing but a name.
        let is_name = |part: &str| {
            part.starts_with(|c: char| c.is_alphabetic() || c == '_') && part.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        };
        if name.split('.').count() > 2 || !name.split('.').all(is_name) {
            return Err(refused(format!("{name:?} is not the name of a procedure: it looks like transfer or bank.transfer")));
        }
        const KIND: &str = "select p.prokind::text from pg_proc p where p.oid in (select oid from pg_proc where proname = lower(@name)) and
            case when @schema = '' then pg_function_is_visible(p.oid) else p.pronamespace = to_regnamespace(@schema) end limit 1";
        let (schema, short) = name.split_once('.').unwrap_or(("", name));
        let given = Value::Record(Arc::new(Record {
            name: None,
            names: [Arc::from("name"), Arc::from("schema")].into(),
            fields: [Value::str(short), Value::str(schema)].into(),
        }));
        let kind = self.one(&Ask { sql: &Arc::from(KIND), given: &given, going }, &Type::Str)?;
        let Value::Some(kind) = kind else {
            return Err(refused(format!("the database has no procedure and no function {name}")));
        };
        let args: Vec<String> = args.iter().map(|a| format!("\"{}\" => @{a}", a.to_lowercase())).collect();
        let args = args.join(", ");
        Ok(if *kind == Value::str("p") { format!("call {name}({args})") } else { format!("select * from {name}({args})") })
    }

    fn is_there(&self) -> bool {
        // What the server still owes may come at any time.
        self.owed > 0 || self.from != self.to || self.stream.is_quiet()
    }
}

impl Drop for Pg {
    fn drop(&mut self) {
        // A goodbye, so that the server does not note a lost connection. Nobody waits for it.
        let _ = self.stream.send(&[b'X', 0, 0, 0, 4], &|| Err(gone()));
    }
}
