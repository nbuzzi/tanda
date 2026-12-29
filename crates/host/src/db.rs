//! Databases for programs. The crate `tanda-db` does the work; here is what a program may open, and what a plan and a test do instead.
//!
//! What a database has written is not taken back when the program fails, as with a program that `exec` started: others may have seen it.
use crate::{lock, refused, text, wrong, LocalHost};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tanda_core::{Error, Type, Value};
use tanda_db::{Address, Cursor, Database, Migration};

/// A database with the name that messages have for it
struct Known {
    db: Database,
    name: String,
}

/// What the run has opened
#[derive(Default)]
pub struct Databases {
    /// With a plan or in a test: one copy in memory for each file, however often it is opened
    copies: Mutex<HashMap<PathBuf, Arc<Known>>>,
    /// What is open, by the text that opened it and by its file. Opening it again gives the same one, so a function that is called for each
    /// request of a server does not open it anew.
    open: Mutex<HashMap<String, Value>>,
    opening: Mutex<()>,
    /// Those of the values of the program, by the number of each
    names: Mutex<HashMap<u64, Arc<str>>>,
    /// Rows that a plan would change, by the name of the database
    rows: Mutex<Vec<(Arc<str>, u64)>>,
}

fn sql(args: &[Value]) -> Result<&Arc<str>, Error> {
    match args.get(1) {
        Some(Value::Str(sql)) => Ok(sql),
        _ => Err(wrong()),
    }
}

fn number(value: &Value) -> u64 {
    if let Value::Open(_, number) = value {
        *number
    } else {
        0
    }
}

impl LocalHost {
    /// Asked while a statement runs
    fn goes_on(&self) -> Result<(), Error> {
        self.left()?;
        match tanda_core::host::given_up() {
            true => Err(Error::new("R009", "stopped")),
            false => Ok(()),
        }
    }

    /// The value that this opened before, unless it was closed
    fn opened(&self, by: &str) -> Option<Value> {
        let value = lock(&self.databases.open).get(by).cloned()?;
        matches!(self.open.get::<Database>(&value), Some(Ok(_))).then_some(value)
    }

    pub fn sqlite(&self, args: &[Value]) -> Result<Value, Error> {
        let name = text(args, 0)?;
        self.left()?;
        if name == ":memory:" {
            return self.keep_db(Database::sqlite_copy(None)?, name);
        }
        if let Some(value) = self.opened(name) {
            return Ok(value);
        }
        // Two threads that open the same file at once get the same one.
        let _one = lock(&self.databases.opening);
        let value = self.sqlite_file(name)?;
        lock(&self.databases.open).insert(name.to_string(), value.clone());
        Ok(value)
    }

    pub fn postgres(&self, args: &[Value]) -> Result<Value, Error> {
        let url = text(args, 0)?;
        self.left()?;
        if let Some(value) = self.opened(url) {
            return Ok(value);
        }
        let address = Address::parse(url)?;
        // The address has the password, so messages have only this.
        let shown = address.shown();
        self.may_reach(&address.host, address.port, &format!("{}:{}", address.host, address.port))?;
        let roots = match &address.roots {
            Some(path) => Some(self.read(path)?.to_vec()),
            None => None,
        };
        // Two threads that open the same one at once get the same one.
        let _one = lock(&self.databases.opening);
        if let Some(value) = self.opened(url) {
            return Ok(value);
        }
        let going = || self.goes_on();
        // A plan reads what is there and changes nothing. A test sees what it writes, and nobody else ever does.
        let db = match self.options.hold {
            true => Database::postgres_trial(address, roots, &going),
            false => Database::postgres(address, roots, self.options.plan, &going),
        };
        let value = self.keep_db(db.map_err(|e| Error { msg: format!("{shown}: {}", e.msg), ..e })?, &shown)?;
        lock(&self.databases.open).insert(url.to_string(), value.clone());
        Ok(value)
    }

    fn sqlite_file(&self, name: &str) -> Result<Value, Error> {
        let path = self.writable(&self.tree(), name)?;
        let shown = self.shown(&path);
        let file = path.to_str().ok_or_else(|| Error::new("R010", format!("the path {} is not valid text", path.display())))?;
        if path.is_dir() {
            return Err(Error::new("R010", format!("{shown} is a folder")));
        }
        if let Some(folder) = path.parent().filter(|folder| !folder.is_dir()) {
            return Err(Error::new("R010", format!("{shown}: the folder {} is not there", self.shown(folder))));
        }
        // What the program has just made with `write` is not on the disk yet, and SQLite reads only there.
        if self.tree().held(&path).is_some() {
            return Err(Error::new("R010", format!("{shown} was changed by this program and is not written yet: call save() before")));
        }
        // A text with a zero is no path, so the two kinds of names never meet.
        let by = format!("\0{file}");
        if let Some(value) = self.opened(&by) {
            return Ok(value);
        }
        let named = |e: Error| Error { msg: format!("{shown}: {}", e.msg), ..e };
        if self.options.plan || self.options.hold {
            let mut copies = lock(&self.databases.copies);
            if !copies.contains_key(&path) {
                let db = Database::sqlite_copy(path.exists().then_some(file)).map_err(named)?;
                copies.insert(path.clone(), Arc::new(Known { db, name: shown.clone() }));
            }
            let known = copies[&path].clone();
            drop(copies);
            let value = self.keep_db(known.db.again(), &known.name)?;
            lock(&self.databases.open).insert(by, value.clone());
            return Ok(value);
        }
        let value = self.keep_db(Database::sqlite(file).map_err(named)?, &shown)?;
        lock(&self.databases.open).insert(by, value.clone());
        Ok(value)
    }

    fn keep_db(&self, db: Database, name: &str) -> Result<Value, Error> {
        let value = self.keep("Db", db)?;
        lock(&self.databases.names).insert(number(&value), Arc::from(name));
        Ok(value)
    }

    /// Everything with a `Db` or a `Cursor`, and the transactions of the machine
    pub fn db(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        let first = args.first().ok_or_else(wrong)?;
        let going = || self.goes_on();
        if name == "cursor.next" {
            let cursor = self.open.get::<Cursor>(first).ok_or_else(wrong)??;
            return cursor.next(types.first().unwrap_or(&Type::Json), &going);
        }
        let db = self.open.get::<Database>(first).ok_or_else(wrong)??;
        let ty = types.first().unwrap_or(&Type::Json);
        let given = args.get(2).unwrap_or(&Value::Unit);
        let done = match name {
            "db.query" => db.query(sql(args)?, given, ty, &going),
            "db.one" => db.one(sql(args)?, given, ty, &going),
            "db.run" => db.run(sql(args)?, given, &going).map(Value::Int),
            "db.many" => db.many(sql(args)?, given, ty, &going),
            "db.cursor" => db.cursor(sql(args)?, given, &going).and_then(|cursor| self.keep("Cursor", cursor)),
            "db.insert" => db.insert(sql(args)?, given, &going).map(Value::Int),
            "db.update" => db.update(sql(args)?, given, text(args, 3)?, &going).map(Value::Int),
            "db.migrate" => self.migrate(&db, text(args, 1)?),
            "db.call" => db.call(sql(args)?, given, ty, &going),
            "db.limit" => match args.get(1) {
                Some(Value::Float(seconds)) => db.limit(*seconds).map(|()| Value::Unit),
                _ => Err(wrong()),
            },
            "db.begin" => db.begin(&going).and_then(|tx| {
                let value = self.keep("Db", tx)?;
                let mut names = lock(&self.databases.names);
                if let Some(name) = names.get(&number(first)).cloned() {
                    names.insert(number(&value), name);
                }
                Ok(value)
            }),
            "db.commit" => db.commit(&going).map(|()| Value::Unit),
            "db.rollback" => db.rollback().map(|()| Value::Unit),
            _ => Err(Error::new("R010", format!("the host has no function {name}"))),
        };
        let done = done.map_err(|e| match self.options.plan && e.msg == tanda_db::READS_ONLY {
            true => refused("this is only a plan, and in a plan a database on a server is only read".into()),
            false => e,
        });
        let rows = db.changed();
        if rows > 0 {
            self.changed(number(first), rows);
        }
        if matches!(name, "db.commit" | "db.rollback") {
            // Closing waits for whoever still has it, so this has to let go before.
            drop(db);
            self.open.close(first);
            lock(&self.databases.names).remove(&number(first));
        }
        done
    }

    fn migrate(&self, db: &Database, folder: &str) -> Result<Value, Error> {
        // A folder that is not there is a slip, and one without files is not.
        if !self.exists(folder)? {
            return Err(Error::new("R010", format!("the folder {folder} is not there")));
        }
        let mut files = vec![];
        for item in self.files(&format!("{}/*.sql", folder.trim_end_matches(['/', '\\'])))? {
            let Value::Str(text) = self.read_text(&item.shown)? else { return Err(wrong()) };
            files.push((item.shown.rsplit(['/', '\\']).next().unwrap_or("").to_string(), text.to_string()));
        }
        let mut names = vec![];
        db.migrate(&Migration::all(files)?, usize::MAX, &|| self.goes_on(), &mut |m| names.push(Value::str(&*m.name)))?;
        Ok(Value::list(names))
    }

    /// Notes that a database has changed, for what is said at the end.
    fn changed(&self, number: u64, rows: u64) {
        let Some(name) = lock(&self.databases.names).get(&number).cloned() else { return };
        if &*name == ":memory:" {
            return;
        }
        if !self.options.plan {
            if !self.options.hold {
                self.starts(&format!("the database {name}"));
            }
            return;
        }
        let mut all = lock(&self.databases.rows);
        match all.iter_mut().find(|(n, _)| *n == name) {
            Some((_, old)) => *old += rows,
            None => all.push((name, rows)),
        }
    }

    /// With a plan: what would have changed in databases
    pub fn plan_of_databases(&self) {
        for (name, rows) in std::mem::take(&mut *lock(&self.databases.rows)) {
            self.say(Some(format!("{name}: {rows} row{} would change", if rows == 1 { "" } else { "s" })));
        }
    }
}
