//! Databases for programs: SQL goes in with its parameters, and rows come out as values of the types that the program asked for.
//!
//! What a program may open is not decided here but in the host, and what `@name` means is in `tanda_core::sql`. Each kind of database is a
//! `Connection`; the rest, such as transactions and several connections at once, is the same for all of them.
mod given;
mod migrate;
mod pg;
mod row;
mod sqlite;
mod write;

pub use migrate::{number, Migration, State as Migrations};
pub use pg::Address;
use row::refused;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::ThreadId;
use std::time::{Duration, Instant};
use tanda_core::open::Thing;
use tanda_core::{Error, Type, Value};

/// Asked every now and then while something takes time. An error ends it.
pub type Going<'a> = &'a dyn Fn() -> Result<(), Error>;

/// What a database says that was opened to read it
pub const READS_ONLY: &str = "the database can only be read here";

/// So many rows fit into one list. More is a mistake of the program, and a cursor has no end.
const MAX_ROWS: usize = 10_000_000;
/// So many connections one `Db` has at most. More threads than that never run at the same time.
const MOST: usize = 16;
/// Whoever waits for a connection looks at the clock after this time.
const PIECE: Duration = Duration::from_millis(20);

/// A statement with what belongs to it
struct Ask<'a> {
    sql: &'a Arc<str>,
    given: &'a Value,
    going: Going<'a>,
}

/// One connection to one database. After an error it can be used again, unless `is_good` says no.
trait Connection: Send {
    /// All rows, as a list
    fn query(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error>;
    /// The only row, as an Option
    fn one(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error>;
    /// How many rows it changed
    fn run(&mut self, ask: &Ask) -> Result<i64, Error>;
    /// Runs it once for each of these. Whoever calls this has begun a transaction.
    fn batch(&mut self, ask: &Ask, items: &[Value]) -> Result<i64, Error>;
    /// The result of each statement that has one. `types` are lists and Options.
    fn many(&mut self, ask: &Ask, types: &[Type]) -> Result<Vec<Value>, Error>;
    /// Transactions inside of each other have the depth 0, 1, 2 ...
    fn begin(&mut self, depth: usize, going: Going) -> Result<(), Error>;
    fn commit(&mut self, depth: usize, going: Going) -> Result<(), Error>;
    fn rollback(&mut self, depth: usize) -> Result<(), Error>;
    /// Begins to give the rows of a statement one by one, under this number.
    fn open(&mut self, ask: &Ask, id: u64) -> Result<(), Error>;
    fn next(&mut self, id: u64, ty: &Type, going: Going) -> Result<Option<Value>, Error>;
    fn shut(&mut self, id: u64);
    /// Rows that were changed since this was asked last
    fn changed(&mut self) -> u64;
    /// Can somebody else use it now? Not in a transaction, and not when the other side is gone.
    fn is_good(&self) -> bool;
    /// The SQL that calls this procedure or function with these arguments
    fn call(&mut self, _name: &str, _args: &[&str], _going: Going) -> Result<String, Error> {
        Err(refused("SQLite has no stored procedures: write the SQL in the program, and use db.query, db.run or db.many".into()))
    }
    /// Is the other side still there? Asked before a connection is used that nobody used for a while.
    fn is_there(&self) -> bool {
        true
    }
}

#[cold]
fn more_than_one() -> Error {
    refused("the SQL gives more than one row, and one takes the only one: add \"limit 1\", or use db.query".into())
}
#[cold]
fn too_many_rows() -> Error {
    Error::new("R009", format!("a list of more than {MAX_ROWS} values: db.cursor gives the rows one by one"))
}
#[cold]
fn other_count(wanted: usize, found: usize) -> Error {
    let found = if found > wanted { "more".to_string() } else { found.to_string() };
    refused(format!("the type has a place for {wanted} results, and the SQL gives {found}"))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

type Open = Box<dyn Fn(Going) -> Result<Box<dyn Connection>, Error> + Send + Sync>;

/// Whose words of SQL a database knows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Sqlite,
    Postgres,
}

/// The connections of one database. They are opened when they are needed.
struct Pool {
    kind: Kind,
    open: Open,
    most: usize,
    state: Mutex<State>,
    news: Condvar,
    /// The most milliseconds of one statement. 0 is no limit.
    limit: AtomicU64,
    /// Rows that were changed, and stay so
    changed: AtomicU64,
    /// The SQL that was made for `call`, `insert` and `update`, by what it was made of
    calls: Mutex<HashMap<String, Arc<str>>>,
    /// Where there is only one connection, the one that a cursor has: all else runs on it too, meanwhile
    lent: Mutex<Weak<Held>>,
}

#[derive(Default)]
struct State {
    idle: Vec<Box<dyn Connection>>,
    /// Those that are idle and those that somebody has
    count: usize,
    closed: bool,
    /// The threads that have a transaction, which keeps its connection
    within: Vec<ThreadId>,
    /// For each connection that cursors keep, the thread that opened them
    reading: Vec<ThreadId>,
}

impl Pool {
    fn take(&self, going: Going) -> Result<Box<dyn Connection>, Error> {
        let mut state = lock(&self.state);
        loop {
            if state.closed {
                return Err(closed());
            }
            // It would wait for a connection or a lock that this thread itself has.
            if state.within.contains(&std::thread::current().id()) {
                let msg = "db is used inside of its own transaction: use what the function gets, as in db.transaction(|tx| tx.run(...))";
                return Err(refused(msg.into()));
            }
            if let Some(conn) = state.idle.pop() {
                if conn.is_there() {
                    return Ok(conn);
                }
                state.count -= 1;
                continue;
            }
            if state.count < self.most {
                state.count += 1;
                drop(state);
                return (self.open)(going).inspect_err(|_| self.lost());
            }
            // Nobody else can end them, so it would wait forever.
            let me = std::thread::current().id();
            if state.reading.iter().filter(|t| **t == me).count() >= self.most {
                let msg = "cursors that are not read to their end keep all connections of db: read each to its end, or close it";
                return Err(refused(msg.into()));
            }
            state = self.news.wait_timeout(state, PIECE).unwrap_or_else(|e| e.into_inner()).0;
            going()?;
        }
    }

    /// The only connection, when a cursor has it
    fn lent(&self) -> Option<Arc<Held>> {
        lock(&self.lent).upgrade()
    }

    /// A connection that a cursor keeps for itself. The only one of a database stays at hand for others.
    fn read_with(self: &Arc<Self>, going: Going) -> Result<Arc<Held>, Error> {
        if let Some(held) = self.lent() {
            return Ok(held);
        }
        let conn = Mutex::new(Some(self.take(going)?));
        let reader = std::thread::current().id();
        lock(&self.state).reading.push(reader);
        let held = Arc::new(Held { pool: self.clone(), conn, reader: Some(reader) });
        if self.most == 1 {
            *lock(&self.lent) = Arc::downgrade(&held);
        }
        Ok(held)
    }

    /// The transaction of this thread is over.
    fn left(&self, thread: ThreadId) {
        let mut state = lock(&self.state);
        if let Some(i) = state.within.iter().position(|t| *t == thread) {
            state.within.swap_remove(i);
        }
    }

    /// A connection is gone, so there is room for another one.
    fn lost(&self) {
        lock(&self.state).count -= 1;
        self.news.notify_one();
    }

    fn give(&self, conn: Box<dyn Connection>) {
        let mut state = lock(&self.state);
        if state.closed || !conn.is_good() {
            state.count -= 1;
        } else {
            state.idle.push(conn);
        }
        drop(state);
        self.news.notify_one();
    }

    /// A limit for the whole statement, together with what the run has left
    fn limited<T>(&self, going: Going, work: impl FnOnce(Going) -> Result<T, Error>) -> Result<T, Error> {
        let limit = self.limit.load(SeqCst);
        if limit == 0 {
            return work(going);
        }
        let end = Instant::now() + Duration::from_millis(limit);
        work(&|| {
            going()?;
            match Instant::now() < end {
                true => Ok(()),
                false => Err(refused(format!("the statement took more than {} s, the limit of this database", limit as f64 / 1000.0))),
            }
        })
    }
}

fn closed() -> Error {
    tanda_core::open::Kind::of("Db").map_or_else(|| Error::new("R010", "closed"), tanda_core::open::Kind::closed)
}

/// A connection that a transaction or a cursor has for itself. It goes back when the last one lets go of it.
struct Held {
    pool: Arc<Pool>,
    conn: Mutex<Option<Box<dyn Connection>>>,
    /// The thread of the cursor that began to keep it. None for a transaction.
    reader: Option<ThreadId>,
}

impl Held {
    fn with<T>(&self, work: impl FnOnce(&mut dyn Connection) -> Result<T, Error>) -> Result<T, Error> {
        match &mut *lock(&self.conn) {
            Some(conn) => work(&mut **conn),
            None => Err(closed()),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(reader) = self.reader {
            let mut state = lock(&self.pool.state);
            if let Some(i) = state.reading.iter().position(|t| *t == reader) {
                state.reading.swap_remove(i);
            }
        }
        if let Some(mut conn) = lock(&self.conn).take() {
            if !conn.is_good() {
                let _ = conn.rollback(0);
            }
            self.pool.give(conn);
        }
    }
}

struct Transaction {
    held: Arc<Held>,
    depth: usize,
    thread: ThreadId,
    over: AtomicBool,
}

impl Drop for Transaction {
    fn drop(&mut self) {
        if self.depth == 0 && !self.over.load(SeqCst) {
            self.held.pool.left(self.thread);
        }
    }
}

/// A database, or a transaction of one. A program sees both as `Db`.
pub struct Database {
    pool: Arc<Pool>,
    transaction: Option<Transaction>,
}

impl Database {
    fn new(kind: Kind, most: usize, open: Open) -> Database {
        let (limit, changed) = (AtomicU64::new(0), AtomicU64::new(0));
        let pool = Pool {
            kind,
            open,
            most,
            state: Mutex::default(),
            news: Condvar::new(),
            limit,
            changed,
            calls: Mutex::default(),
            lent: Mutex::default(),
        };
        Database { pool: Arc::new(pool), transaction: None }
    }

    /// The database in this file, which is made when it is not there. It is opened at once, so that a file that is none is an error here.
    pub fn sqlite(path: &str) -> Result<Database, Error> {
        let path = path.to_string();
        Database::new(Kind::Sqlite, MOST, Box::new(move |_| Ok(Box::new(sqlite::Lite::open(&path)?)))).tried()
    }

    /// A copy in memory of the database in this file, or an empty one
    pub fn sqlite_copy(path: Option<&str>) -> Result<Database, Error> {
        let path = path.map(String::from);
        Database::new(Kind::Sqlite, 1, Box::new(move |_| Ok(Box::new(sqlite::Lite::copy(path.as_deref())?)))).tried()
    }

    /// A database of PostgreSQL. `roots` is what the file of `sslrootcert` has. With `reads_only` nothing can be changed.
    pub fn postgres(address: Address, roots: Option<Vec<u8>>, reads_only: bool, going: Going) -> Result<Database, Error> {
        let address = Arc::new(address);
        let open: Open = Box::new(move |going| Ok(Box::new(pg::Pg::open(&address, roots.as_deref(), reads_only, going)?)));
        let db = Database::new(Kind::Postgres, MOST, open);
        db.pool.give(db.pool.take(going)?);
        Ok(db)
    }

    /// The same for a test: everything happens in one transaction, which nobody ends, so the server takes it back.
    pub fn postgres_trial(address: Address, roots: Option<Vec<u8>>, going: Going) -> Result<Database, Error> {
        let address = Arc::new(address);
        // One connection: what one thread writes another one has to see.
        let once = AtomicBool::new(false);
        let open: Open = Box::new(move |going| {
            if once.swap(true, SeqCst) {
                return Err(refused("the connection of this test is lost, and with it what the test had written".into()));
            }
            Ok(Box::new(pg::Trial::open(&address, roots.as_deref(), going)?))
        });
        let db = Database::new(Kind::Postgres, 1, open);
        db.pool.give(db.pool.take(going)?);
        Ok(db)
    }

    fn tried(self) -> Result<Database, Error> {
        self.pool.give(self.pool.take(&|| Ok(()))?);
        Ok(self)
    }

    /// Another `Db` with the same connections
    pub fn again(&self) -> Database {
        Database { pool: self.pool.clone(), transaction: None }
    }

    /// The most seconds of one statement
    pub fn limit(&self, seconds: f64) -> Result<(), Error> {
        if !(seconds > 0.0 && seconds < 1e9) {
            return Err(Error::new("R001", format!("limit takes seconds above 0, and not {seconds:?}")));
        }
        self.pool.limit.store(((seconds * 1000.0) as u64).max(1), SeqCst);
        Ok(())
    }

    /// Rows that were changed since this was asked last, without those of transactions that are not over
    pub fn changed(&self) -> u64 {
        self.pool.changed.swap(0, SeqCst)
    }

    fn with<T>(&self, going: Going, work: impl FnOnce(&mut dyn Connection, Going) -> Result<T, Error>) -> Result<T, Error> {
        self.pool.limited(going, |going| match &self.transaction {
            Some(tx) if tx.over.load(SeqCst) => Err(closed()),
            Some(tx) => tx.held.with(|conn| work(conn, going)),
            None => {
                if let Some(held) = self.pool.lent() {
                    return held.with(|conn| {
                        let done = work(conn, going);
                        self.pool.changed.fetch_add(conn.changed(), SeqCst);
                        done
                    });
                }
                let mut conn = self.pool.take(going)?;
                let done = work(&mut *conn, going);
                self.pool.changed.fetch_add(conn.changed(), SeqCst);
                self.pool.give(conn);
                done
            }
        })
    }

    pub fn query(&self, sql: &Arc<str>, given: &Value, ty: &Type, going: Going) -> Result<Value, Error> {
        self.with(going, |conn, going| conn.query(&Ask { sql, given, going }, ty))
    }

    pub fn one(&self, sql: &Arc<str>, given: &Value, ty: &Type, going: Going) -> Result<Value, Error> {
        self.with(going, |conn, going| conn.one(&Ask { sql, given, going }, ty))
    }

    pub fn run(&self, sql: &Arc<str>, given: &Value, going: Going) -> Result<i64, Error> {
        self.with(going, |conn, going| {
            let ask = Ask { sql, given, going };
            let Value::List(items) = given else { return conn.run(&ask) };
            // Simple items are one list, for `in @ids`.
            if !matches!(items.first(), None | Some(Value::Record(_) | Value::Map(_))) {
                return conn.run(&ask);
            }
            if items.is_empty() {
                return Ok(0);
            }
            // In a transaction this is a part of it, which fails as a whole.
            let depth = self.transaction.as_ref().map_or(0, |tx| tx.depth + 1);
            conn.begin(depth, going)?;
            let done = conn.batch(&ask, items).and_then(|rows| conn.commit(depth, going).map(|()| rows));
            done.inspect_err(|_| drop(conn.rollback(depth)))
        })
    }

    pub fn many(&self, sql: &Arc<str>, given: &Value, ty: &Type, going: Going) -> Result<Value, Error> {
        let Type::Tuple(types) = ty else { return Err(other_count(0, 1)) };
        self.with(going, |conn, going| conn.many(&Ask { sql, given, going }, types)).map(|all| Value::Tuple(Arc::new(all)))
    }

    pub fn kind(&self) -> Kind {
        self.pool.kind
    }

    fn known(&self, by: &str) -> Option<Arc<str>> {
        lock(&self.pool.calls).get(by).cloned()
    }

    fn learn(&self, by: String, sql: Arc<str>) {
        let mut all = lock(&self.pool.calls);
        // Names that a program makes up would never end.
        if all.len() >= 1000 {
            all.clear();
        }
        all.insert(by, sql);
    }

    /// Calls a stored procedure or a function, and gives its rows.
    pub fn call(&self, name: &str, given: &Value, ty: &Type, going: Going) -> Result<Value, Error> {
        let args: Vec<&str> = match given {
            Value::Unit => vec![],
            Value::Record(r) => r.names.iter().map(|n| &**n).collect(),
            Value::Map(map) => map.keys().filter_map(|k| if let Value::Str(k) = &k.0 { Some(&**k) } else { None }).collect(),
            _ => return Err(refused(format!("{name} takes its arguments by their names, as in db.call(\"{name}\", {{id: 7}})"))),
        };
        let by = [name, "("].into_iter().chain(args.iter().flat_map(|a| [*a, ","])).collect::<String>();
        let sql = match self.known(&by) {
            Some(sql) => sql,
            None => {
                let sql: Arc<str> = self.with(going, |conn, going| conn.call(name, &args, going))?.into();
                self.learn(by, sql.clone());
                sql
            }
        };
        self.query(&sql, given, ty, going)
    }

    /// Begins a transaction, or a part of this one that can be taken back alone.
    pub fn begin(&self, going: Going) -> Result<Database, Error> {
        let thread = std::thread::current().id();
        let (held, depth) = match &self.transaction {
            Some(tx) => {
                self.with(going, |conn, going| conn.begin(tx.depth + 1, going))?;
                (tx.held.clone(), tx.depth + 1)
            }
            None => {
                let mut conn = self.pool.take(going)?;
                if let Err(e) = conn.begin(0, going) {
                    self.pool.give(conn);
                    return Err(e);
                }
                lock(&self.pool.state).within.push(thread);
                (Arc::new(Held { pool: self.pool.clone(), conn: Mutex::new(Some(conn)), reader: None }), 0)
            }
        };
        let tx = Transaction { held, depth, thread, over: AtomicBool::new(false) };
        Ok(Database { pool: self.pool.clone(), transaction: Some(tx) })
    }

    /// Ends the transaction. When it cannot be written, nothing of it is.
    pub fn commit(&self, going: Going) -> Result<(), Error> {
        self.end(|tx, conn| {
            conn.commit(tx.depth, going).inspect_err(|_| drop(conn.rollback(tx.depth)))?;
            if tx.depth == 0 {
                self.pool.changed.fetch_add(conn.changed(), SeqCst);
            }
            Ok(())
        })
    }

    pub fn rollback(&self) -> Result<(), Error> {
        self.end(|tx, conn| {
            let done = conn.rollback(tx.depth);
            if tx.depth == 0 {
                conn.changed();
            }
            done
        })
    }

    fn end(&self, work: impl FnOnce(&Transaction, &mut dyn Connection) -> Result<(), Error>) -> Result<(), Error> {
        let Some(tx) = &self.transaction else { return Ok(()) };
        if tx.over.swap(true, SeqCst) {
            return Ok(());
        }
        let done = tx.held.with(|conn| work(tx, conn));
        if tx.depth == 0 {
            let conn = lock(&tx.held.conn).take();
            self.pool.left(tx.thread);
            if let Some(conn) = conn {
                self.pool.give(conn);
            }
        }
        done
    }

    pub fn cursor(&self, sql: &Arc<str>, given: &Value, going: Going) -> Result<Cursor, Error> {
        let held = match &self.transaction {
            Some(tx) if tx.over.load(SeqCst) => return Err(closed()),
            Some(tx) => tx.held.clone(),
            None => self.pool.read_with(going)?,
        };
        let id = tanda_core::open::number();
        self.pool.limited(going, |going| held.with(|conn| conn.open(&Ask { sql, given, going }, id)))?;
        Ok(Cursor { held: Mutex::new(Some(held)), id })
    }
}

impl Thing for Database {
    fn close(&self) {
        if self.transaction.is_some() {
            drop(self.rollback());
            return;
        }
        let mut state = lock(&self.pool.state);
        state.closed = true;
        state.count -= state.idle.len();
        let idle = std::mem::take(&mut state.idle);
        drop(state);
        self.pool.news.notify_all();
        drop(idle);
    }
}

/// Rows that come one by one
pub struct Cursor {
    /// None after the last row
    held: Mutex<Option<Arc<Held>>>,
    id: u64,
}

impl Cursor {
    pub fn next(&self, ty: &Type, going: Going) -> Result<Value, Error> {
        let Some(held) = lock(&self.held).clone() else { return Ok(Value::None) };
        let row = held.pool.limited(going, |going| held.with(|conn| conn.next(self.id, ty, going)));
        if !matches!(row, Ok(Some(_))) {
            // The connection is free for others now.
            lock(&self.held).take();
        }
        Ok(Value::option(row?))
    }
}

impl Thing for Cursor {
    fn close(&self) {
        if let Some(held) = lock(&self.held).take() {
            let _ = held.with(|conn| {
                conn.shut(self.id);
                Ok(())
            });
        }
    }
}
