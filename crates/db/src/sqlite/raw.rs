//! The library SQLite. This is the only place for `unsafe` code of databases.
//!
//! A `Conn` and its `Stmt` belong to one thread at a time, so it is opened without the locks of the library. A `Stmt` holds what its `Conn`
//! is made of, so it can never be used after the end of it.
use crate::row::{refused, Raw};
use libsqlite3_sys as ffi;
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};
use tanda_core::Error;

/// Asked every now and then while a statement runs. An error ends it.
pub type Going<'a> = &'a dyn Fn() -> Result<(), Error>;

/// So many instructions of SQLite are between two looks at the clock, which take less than a millisecond.
const LOOK: c_int = 4000;
/// So long a statement waits for a database that somebody else is writing, when nothing else is said
const BUSY: Duration = Duration::from_secs(30);

/// What the functions find that SQLite calls while it works
struct Watch {
    going: Cell<Option<Going<'static>>>,
    error: UnsafeCell<Option<Error>>,
    waits: Cell<Option<Instant>>,
}

impl Watch {
    /// Is it over?
    fn ends(&self) -> bool {
        let Some(going) = self.going.get() else { return false };
        match going() {
            Ok(()) => false,
            Err(e) => {
                // SAFETY: only the thread that runs the statement comes here, and nobody holds a reference.
                unsafe { *self.error.get() = Some(e) };
                true
            }
        }
    }
}

struct Handle {
    db: *mut ffi::sqlite3,
    watch: Box<Watch>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the last one that knows it. Every statement holds this, so none is left.
        unsafe { ffi::sqlite3_close(self.db) };
    }
}

pub struct Conn(Rc<Handle>);

/// A statement that was read once and can run many times
pub struct Stmt {
    stmt: *mut ffi::sqlite3_stmt,
    conn: Rc<Handle>,
}

// SAFETY: a `Conn` is moved to another thread only as a whole, with all of its statements: both are private to `sqlite::Lite`, which has
// them together and gives none away. SQLite allows that for a connection that one thread uses at a time.
unsafe impl Send for Conn {}
unsafe impl Send for Stmt {}

fn text(from: *const c_char) -> String {
    if from.is_null() {
        return String::new();
    }
    // SAFETY: SQLite gives texts that end in 0, and they are copied at once.
    unsafe { CStr::from_ptr(from) }.to_string_lossy().into_owned()
}

unsafe extern "C" fn progress(watch: *mut c_void) -> c_int {
    // SAFETY: `watch` lives as long as the connection.
    c_int::from(unsafe { &*watch.cast::<Watch>() }.ends())
}

unsafe extern "C" fn busy(watch: *mut c_void, times: c_int) -> c_int {
    // SAFETY: as above
    let watch = unsafe { &*watch.cast::<Watch>() };
    let since = match (times, watch.waits.get()) {
        (1.., Some(since)) => since,
        _ => Instant::now(),
    };
    watch.waits.set(Some(since));
    if since.elapsed() > BUSY || watch.ends() {
        return 0;
    }
    std::thread::sleep(Duration::from_millis([0, 1, 1, 2, 5, 10, 20].get(times as usize).copied().unwrap_or(25)));
    1
}

/// Another file is none that the user allowed. `vacuum` alone uses one without a name.
unsafe extern "C" fn authorize(
    _: *mut c_void,
    action: c_int,
    first: *const c_char,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> c_int {
    match action {
        // No name is one that is not written as a text, as in `attach @path`: it is known only when the statement runs.
        ffi::SQLITE_ATTACH if first.is_null() || !matches!(text(first).as_str(), "" | ":memory:") => ffi::SQLITE_DENY,
        // These say in which folder SQLite makes files of its own.
        ffi::SQLITE_PRAGMA if matches!(text(first).to_ascii_lowercase().as_str(), "temp_store_directory" | "data_store_directory") => {
            ffi::SQLITE_DENY
        }
        _ => ffi::SQLITE_OK,
    }
}

impl Handle {
    #[cold]
    fn error(&self, code: c_int) -> Error {
        // SAFETY: nobody else holds a reference to it.
        if let Some(error) = unsafe { (*self.watch.error.get()).take() } {
            return error;
        }
        // SAFETY: the connection is open.
        let msg = text(unsafe { ffi::sqlite3_errmsg(self.db) });
        match code & 0xff {
            ffi::SQLITE_AUTH => Error::new("R011", "SQL cannot open other files: attach and vacuum into are not allowed"),
            ffi::SQLITE_BUSY | ffi::SQLITE_LOCKED => refused("the database is locked: another program or transaction is writing".into()),
            ffi::SQLITE_READONLY => refused("the database can only be read".into()),
            _ => refused(msg),
        }
    }
    fn check(&self, code: c_int) -> Result<(), Error> {
        match code {
            ffi::SQLITE_OK => Ok(()),
            code => Err(self.error(code)),
        }
    }
}

impl Conn {
    /// `:memory:` has no file.
    pub fn open(path: &str, reads_only: bool) -> Result<Conn, Error> {
        static ONCE: Once = Once::new();
        // SAFETY: before anything else is called. Without the count of all memory no lock is taken for each allocation.
        ONCE.call_once(|| unsafe {
            ffi::sqlite3_config(ffi::SQLITE_CONFIG_MEMSTATUS, 0 as c_int);
        });
        let name = CString::new(path).map_err(|_| Error::new("R010", "a path has a character that no path can have"))?;
        let access = if reads_only { ffi::SQLITE_OPEN_READONLY } else { ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE };
        let mut db = null_mut();
        // SAFETY: the name ends in 0, and `db` is filled in, also when this fails.
        let code = unsafe { ffi::sqlite3_open_v2(name.as_ptr(), &mut db, access | ffi::SQLITE_OPEN_NOMUTEX, null()) };
        let watch = Watch { going: Cell::new(None), error: UnsafeCell::new(None), waits: Cell::new(None) };
        let handle = Handle { db, watch: Box::new(watch) };
        if db.is_null() {
            return Err(Error::new("R009", "no memory for a database"));
        }
        if code != ffi::SQLITE_OK {
            // SAFETY: the connection is there, and only good for its message.
            return Err(Error::new("R010", text(unsafe { ffi::sqlite3_errmsg(db) })));
        }
        let watch: *mut c_void = (&raw const *handle.watch).cast_mut().cast();
        // SAFETY: the connection is open, and `watch` does not move and goes after it.
        unsafe {
            ffi::sqlite3_extended_result_codes(db, 1);
            ffi::sqlite3_progress_handler(db, LOOK, Some(progress), watch);
            ffi::sqlite3_busy_handler(db, Some(busy), watch);
            ffi::sqlite3_set_authorizer(db, Some(authorize), null_mut());
            // SQL of a file that somebody else made cannot do more than SQL of the program.
            ffi::sqlite3_db_config(db, ffi::SQLITE_DBCONFIG_DEFENSIVE, 1 as c_int, null_mut::<c_int>());
            ffi::sqlite3_db_config(db, ffi::SQLITE_DBCONFIG_TRUSTED_SCHEMA, 0 as c_int, null_mut::<c_int>());
            // Up to 16 MB of the file stay in memory, and not 2 as SQLite has it since the computers of 2004. It only takes what is read.
            // When this fails, everything is as before, only slower.
            ffi::sqlite3_exec(db, c"pragma cache_size = -16000".as_ptr(), None, null_mut(), null_mut());
        }
        Ok(Conn(Rc::new(handle)))
    }

    /// Everything that `from` has, for a copy that nobody else sees
    pub fn copy_from(&self, from: &Conn) -> Result<(), Error> {
        // SAFETY: both are open, and different.
        let code = unsafe {
            let backup = ffi::sqlite3_backup_init(self.0.db, c"main".as_ptr(), from.0.db, c"main".as_ptr());
            if backup.is_null() {
                return Err(self.0.error(ffi::SQLITE_ERROR));
            }
            ffi::sqlite3_backup_step(backup, -1);
            ffi::sqlite3_backup_finish(backup)
        };
        self.0.check(code)
    }

    /// Runs `work` while `going` is asked.
    pub fn watched<T>(&self, going: Going, work: impl FnOnce() -> T) -> T {
        struct Reset<'a>(&'a Watch);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.going.set(None);
            }
        }
        let watch = &self.0.watch;
        let _reset = Reset(watch);
        // SAFETY: taken out again before this function ends, also after a panic, so nobody sees it longer than it lives.
        watch.going.set(Some(unsafe { std::mem::transmute::<Going<'_>, Going<'static>>(going) }));
        work()
    }

    /// The first statement of the text, and where the next one begins. None when there is only space.
    pub fn prepare(&self, sql: &str, keep: bool) -> Result<(Option<Stmt>, usize), Error> {
        let flags = if keep { ffi::SQLITE_PREPARE_PERSISTENT } else { 0 };
        let len = c_int::try_from(sql.len()).map_err(|_| Error::new("R009", "SQL of more than 2 GB"))?;
        let (mut stmt, mut tail) = (null_mut(), null());
        // SAFETY: the text has this length, and nothing keeps it.
        let code = unsafe { ffi::sqlite3_prepare_v3(self.0.db, sql.as_ptr().cast(), len, flags, &mut stmt, &mut tail) };
        self.0.check(code)?;
        let end = if tail.is_null() { sql.len() } else { tail as usize - sql.as_ptr() as usize };
        Ok(((!stmt.is_null()).then(|| Stmt { stmt, conn: self.0.clone() }), end))
    }

    /// Rows that the last statement changed. Only of what inserts, updates or deletes.
    pub fn changes(&self) -> i64 {
        // SAFETY: the connection is open.
        unsafe { ffi::sqlite3_changes64(self.0.db) }
    }
    pub fn total_changes(&self) -> i64 {
        // SAFETY: as above
        unsafe { ffi::sqlite3_total_changes64(self.0.db) }
    }
    /// Is there a transaction? Some errors end it.
    pub fn in_transaction(&self) -> bool {
        // SAFETY: as above
        unsafe { ffi::sqlite3_get_autocommit(self.0.db) == 0 }
    }
}

impl Drop for Stmt {
    fn drop(&mut self) {
        // SAFETY: the connection is still there, and nobody else has this statement.
        unsafe { ffi::sqlite3_finalize(self.stmt) };
    }
}

impl Stmt {
    /// Binds a parameter from 1 on. What it refers to has to stay until `reset`, or is copied with `copy`.
    ///
    /// # Safety
    /// Without `copy`, texts and bytes have to live and stay as they are until the next `reset` or `bind`.
    pub unsafe fn bind(&self, at: usize, value: Raw, copy: bool) -> Result<(), Error> {
        let (s, i) = (self.stmt, at as c_int);
        let life = if copy { ffi::SQLITE_TRANSIENT() } else { ffi::SQLITE_STATIC() };
        // SAFETY: the statement is there, and the caller promises the rest.
        let code = unsafe {
            match value {
                Raw::Null => ffi::sqlite3_bind_null(s, i),
                Raw::Bool(b) => ffi::sqlite3_bind_int64(s, i, i64::from(b)),
                Raw::Int(x) => ffi::sqlite3_bind_int64(s, i, x),
                Raw::Float(x) => ffi::sqlite3_bind_double(s, i, x),
                // Only a server has lists.
                Raw::List(_) => ffi::SQLITE_MISMATCH,
                Raw::Text(t) | Raw::Json(t) | Raw::Exact(t) => {
                    ffi::sqlite3_bind_text64(s, i, t.as_ptr().cast(), t.len() as u64, life, ffi::SQLITE_UTF8 as u8)
                }
                Raw::Blob([]) => ffi::sqlite3_bind_zeroblob(s, i, 0),
                Raw::Blob(b) => ffi::sqlite3_bind_blob64(s, i, b.as_ptr().cast(), b.len() as u64, life),
            }
        };
        self.conn.check(code)
    }

    /// How many places for parameters it has
    pub fn params(&self) -> usize {
        // SAFETY: the statement is there.
        unsafe { ffi::sqlite3_bind_parameter_count(self.stmt) as usize }
    }

    /// Goes to the next row, if there is one.
    #[inline]
    pub fn step(&self) -> Result<bool, Error> {
        // SAFETY: the statement is there.
        match unsafe { ffi::sqlite3_step(self.stmt) } {
            ffi::SQLITE_ROW => Ok(true),
            ffi::SQLITE_DONE => Ok(false),
            code => Err(self.conn.error(code)),
        }
    }

    /// Ready to run again. It forgets its parameters, so nothing refers to values that are gone.
    pub fn reset(&self) {
        // SAFETY: as above. The result is the error of the last step, which was given already.
        unsafe {
            ffi::sqlite3_reset(self.stmt);
            ffi::sqlite3_clear_bindings(self.stmt);
        }
    }

    pub fn columns(&self) -> Vec<Arc<str>> {
        // SAFETY: as above
        (0..unsafe { ffi::sqlite3_column_count(self.stmt) })
            .map(|i| text(unsafe { ffi::sqlite3_column_name(self.stmt, i) }).into())
            .collect()
    }

    /// How often SQLite has read it again, because somebody changed the tables. Then its columns may be others.
    pub fn read_again(&self) -> i32 {
        // SAFETY: as above
        unsafe { ffi::sqlite3_stmt_status(self.stmt, ffi::SQLITE_STMTSTATUS_REPREPARE, 0) }
    }

    /// Does it change nothing? `begin` and `commit` are such statements too.
    pub fn reads_only(&self) -> bool {
        // SAFETY: as above
        unsafe { ffi::sqlite3_stmt_readonly(self.stmt) != 0 }
    }

    /// A column of the row where it stands. It lives until the next `step` or `reset`, which the caller has to keep to.
    ///
    /// # Safety
    /// `step` said that there is a row, `at` is one of its columns, and the result is gone before the next `step`, `reset` or `drop`.
    #[inline]
    pub unsafe fn column(&self, at: usize) -> Result<Raw<'_>, String> {
        let (s, i) = (self.stmt, at as c_int);
        // SAFETY: the caller promises that there is a row. Length and address belong together, because nothing converts the value between.
        unsafe {
            Ok(match ffi::sqlite3_column_type(s, i) {
                ffi::SQLITE_INTEGER => Raw::Int(ffi::sqlite3_column_int64(s, i)),
                ffi::SQLITE_FLOAT => Raw::Float(ffi::sqlite3_column_double(s, i)),
                ffi::SQLITE_TEXT => {
                    let from = ffi::sqlite3_column_text(s, i);
                    let bytes = slice(from, ffi::sqlite3_column_bytes(s, i));
                    Raw::Text(std::str::from_utf8(bytes).map_err(|_| "this text is not UTF-8: read it with cast(... as blob)".to_string())?)
                }
                ffi::SQLITE_BLOB => {
                    let from = ffi::sqlite3_column_blob(s, i);
                    Raw::Blob(slice(from.cast(), ffi::sqlite3_column_bytes(s, i)))
                }
                _ => Raw::Null,
            })
        }
    }
}

/// # Safety
/// There are `len` bytes at `from`, or it is null.
unsafe fn slice<'a>(from: *const u8, len: c_int) -> &'a [u8] {
    if from.is_null() || len <= 0 {
        return &[];
    }
    // SAFETY: the caller promises it.
    unsafe { std::slice::from_raw_parts(from, len as usize) }
}
