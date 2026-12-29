//! SQLite as programs see it, without a program around it.
mod shared;

use shared::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::open::Thing;
use tanda_core::types::EnumType;
use tanda_core::{Error, Type, Value};
use tanda_db::Database;

fn memory() -> Database {
    Database::sqlite_copy(None).unwrap()
}

#[test]
fn values_go_in_and_come_out_the_same() {
    let db = memory();
    db.r("create table t (n, i integer, f real, s text, b blob, y integer, j text)", Value::Unit).unwrap();
    let kind = Arc::new(EnumType {
        name: "Kind".into(),
        args: vec![],
        interface: false,
        variants: vec![("Admin".into(), vec![]), ("Guest".into(), vec![])],
    });
    let guest = Value::Enum(Arc::new(tanda_core::value::EnumValue { of: kind.clone(), variant: 1, args: vec![] }));
    let list = Value::list(vec![Value::Int(1), Value::Int(2)]);
    let long = "ñ€🎈\0x".repeat(5000);
    let blob = Value::Bytes(Arc::new((0..=255).collect()));
    let row = [
        ("n", Value::None),
        ("i", Value::Int(i64::MIN)),
        ("f", Value::Float(0.1)),
        ("s", Value::str(&long)),
        ("b", blob.clone()),
        ("y", Value::Bool(true)),
        ("j", list.clone()),
    ];
    assert_eq!(db.r("insert into t values (@n, @i, @f, @s, @b, @y, @j)", record(&row)).unwrap(), 1);
    let ty = shape(&[
        ("j", Type::List(Box::new(Type::Int))),
        ("s", Type::Str),
        ("n", option(Type::Int)),
        ("i", Type::Int),
        ("f", Type::Float),
        ("b", option(Type::Bytes)),
        ("y", Type::Bool),
    ]);
    let got = db.one(&sql("select * from t"), &Value::Unit, &ty, &go).unwrap();
    let Value::Some(got) = got else { panic!() };
    let Value::Record(got) = &*got else { panic!() };
    let want = [list, Value::str(&long), Value::None, Value::Int(i64::MIN), Value::Float(0.1), Value::some(blob), Value::Bool(true)];
    assert!(got.fields == want);
    assert_eq!(db.q("select @k", guest, Type::Enum(kind.clone())).unwrap(), "[\"Guest\"]");
    fails(db.q("select 'Gast'", Value::Unit, Type::Enum(kind)), "R004", "expected Kind (Admin, Guest), found \"Gast\"");
    // Empty is not missing.
    assert_eq!(
        db.q(
            "select @a is null, @b is null",
            record(&[("a", Value::str("")), ("b", Value::Bytes(Arc::default()))]),
            Type::Tuple(vec![Type::Int, Type::Int])
        )
        .unwrap(),
        "[[0,0]]"
    );
    // A whole number fits a Float, and nothing else is converted.
    assert_eq!(db.q("select 3", Value::Unit, Type::Float).unwrap(), "[3.0]");
    fails(db.q("select '3'", Value::Unit, Type::Int), "R004", "row 1, '3': expected Int, found \"3\"");
    fails(db.q("select 3", Value::Unit, Type::Str), "R004", "expected Str, found 3");
    fails(db.q("select 2", Value::Unit, Type::Bool), "R004", "only 0 and 1");
    fails(db.q("select null", Value::Unit, Type::Str), "R004", "Option<Str>");
    fails(db.q("select x'ff'", Value::Unit, Type::Str), "R004", "found 1 bytes");
    fails(db.q("select cast(x'ff' as text)", Value::Unit, Type::Str), "R004", "not UTF-8");
    fails(db.q("select 1 union all select null", Value::Unit, Type::Int), "R004", "row 2");
}

#[test]
fn json_when_no_type_is_given() {
    let db = memory();
    assert_eq!(
        db.q("select 1 as a, 'x' as b, null as c, 1.5 as d", Value::Unit, Type::Json).unwrap(),
        r#"[{"a":1,"b":"x","c":null,"d":1.5}]"#
    );
    fails(db.q("select 1 as a, 2 as a", Value::Unit, Type::Json), "R015", "two columns have the name \"a\"");
    fails(db.q("select x'00' as a", Value::Unit, Type::Json), "R004", "no bytes");
    assert_eq!(db.q("select 1 where 0", Value::Unit, Type::Json).unwrap(), "[]");
}

#[test]
fn a_type_that_does_not_fit_is_said_also_without_rows() {
    let db = memory();
    fails(db.q("select 1 as a where 0", Value::Unit, shape(&[("b", option(Type::Int))])), "R003", "no column \"b\" in {a}");
    fails(db.q("select 1, 2 where 0", Value::Unit, Type::Int), "R015", "one column, and the SQL gives 2");
    fails(db.q("select 1 where 0", Value::Unit, Type::Tuple(vec![Type::Int, Type::Int])), "R015", "2 values");
    // Names of columns without upper and lower case, when no other is the same
    assert_eq!(db.q("select 1 as A, 2 as b", Value::Unit, shape(&[("a", Type::Int), ("b", Type::Int)])).unwrap(), r#"[{"a":1,"b":2}]"#);
    assert_eq!(db.q("select 1 as A, 2 as a", Value::Unit, shape(&[("a", Type::Int)])).unwrap(), r#"[{"a":2}]"#);
}

#[test]
fn lists_after_in() {
    let db = memory();
    db.r("create table t (a integer, s text); insert into t values (1, 'a'), (2, 'b'), (3, null)", Value::Unit).unwrap();
    let ints = |items: &[i64]| Value::list(items.iter().map(|i| Value::Int(*i)).collect());
    for _ in 0..2 {
        assert_eq!(db.q("select a from t where a in @ids", ints(&[1, 3, 9]), Type::Int).unwrap(), "[1,3]");
        assert_eq!(db.q("select a from t where a in @ids", ints(&[]), Type::Int).unwrap(), "[]");
        assert_eq!(db.q("select a from t where a not in @ids", ints(&[1]), Type::Int).unwrap(), "[2,3]");
        assert_eq!(db.q("select a from t where a in @ids", Value::Range(2, 4), Type::Int).unwrap(), "[2,3]");
    }
    assert_eq!(db.q("select a from t where s in @s", Value::list(vec![Value::str("b"), Value::str("it's")]), Type::Int).unwrap(), "[2]");
    fails(db.q("select a from t where a in @ids", Value::Int(1), Type::Int), "R015", "takes a list");
    fails(db.q("select a from t where a in (@ids)", ints(&[1]), Type::Int), "R015", "without brackets");
    assert_eq!(db.r("delete from t where a in @ids", ints(&[1, 2])).unwrap(), 2);
}

#[test]
fn the_same_statement_runs_again_with_other_things() {
    let db = memory();
    db.r("create table t (a integer)", Value::Unit).unwrap();
    db.r("insert into t values (@a)", Value::Int(1)).unwrap();
    // Another record has its fields in another order.
    assert_eq!(db.q("select @a - @b", record(&[("a", Value::Int(5)), ("b", Value::Int(1))]), Type::Int).unwrap(), "[4]");
    assert_eq!(db.q("select @a - @b", record(&[("b", Value::Int(5)), ("a", Value::Int(1))]), Type::Int).unwrap(), "[-4]");
    fails(db.q("select @a - @b", record(&[("b", Value::Int(5))]), Type::Int), "R003", "no field \"a\"");
    // The table has a new column, so the kept statement gives another row.
    let all = "select * from t";
    assert_eq!(db.q(all, Value::Unit, Type::Json).unwrap(), r#"[{"a":1}]"#);
    db.r("alter table t add column b text default 'x'", Value::Unit).unwrap();
    assert_eq!(db.q(all, Value::Unit, Type::Json).unwrap(), r#"[{"a":1,"b":"x"}]"#);
    assert_eq!(db.q(all, Value::Unit, shape(&[("b", Type::Str)])).unwrap(), r#"[{"b":"x"}]"#);
    db.r("alter table t drop column a", Value::Unit).unwrap();
    assert_eq!(db.q(all, Value::Unit, shape(&[("b", Type::Str)])).unwrap(), r#"[{"b":"x"}]"#);
    // More different statements than are kept
    for i in 0..500 {
        assert_eq!(db.q(&format!("select {i}"), Value::Unit, Type::Int).unwrap(), format!("[{i}]"));
    }
}

#[test]
fn one_and_only_one() {
    let db = memory();
    let one = |text: &str| db.one(&sql(text), &Value::Unit, &Type::Int, &go);
    assert_eq!(one("select 1").unwrap(), Value::some(Value::Int(1)));
    assert_eq!(one("select 1 where 0").unwrap(), Value::None);
    fails(one("select 1 union all select 2"), "R015", "more than one row");
    // It is at its beginning again.
    assert_eq!(one("select 1").unwrap(), Value::some(Value::Int(1)));
    fails(one("select 1; select 2"), "R015", "one statement");
    fails(one("select ?"), "R015", "@name");
    fails(one("select :a"), "R015", "@name");
    fails(one(""), "R015", "empty");
    fails(one("-- nothing"), "R015", "empty");
}

#[test]
fn counts_what_changed() {
    let db = memory();
    assert_eq!(db.r("create table t (a integer unique)", Value::Unit).unwrap(), 0);
    assert_eq!(db.r("insert into t values (1), (2)", Value::Unit).unwrap(), 2);
    assert_eq!(db.r("update t set a = a where a > 5", Value::Unit).unwrap(), 0);
    assert_eq!(db.r("create index i on t (a)", Value::Unit).unwrap(), 0);
    assert_eq!(db.r("insert into t values (7); delete from t where a < 3; select 1", Value::Unit).unwrap(), 3);
    assert_eq!(db.q("insert into t values (8) returning a", Value::Unit, Type::Int).unwrap(), "[8]");
    assert_eq!(db.changed(), 6);
    assert_eq!(db.changed(), 0);
    // A trigger has statements and semicolons of its own.
    db.r(
        "create trigger x after insert on t begin delete from t where a = 7; delete from t where a = 8; end; insert into t values (9)",
        Value::Unit,
    )
    .unwrap();
    assert_eq!(db.q("select a from t", Value::Unit, Type::Int).unwrap(), "[9]");
}

#[test]
fn a_list_of_records_is_all_or_nothing() {
    let db = memory();
    db.r("create table t (a integer unique)", Value::Unit).unwrap();
    let items = |all: &[i64]| Value::list(all.iter().map(|i| record(&[("a", Value::Int(*i))])).collect());
    let insert = "insert into t values (@a)";
    assert_eq!(db.r(insert, items(&[1, 2, 3])).unwrap(), 3);
    fails(db.r(insert, items(&[4, 5, 1])), "R015", "UNIQUE constraint failed: t.a");
    assert_eq!(db.r(insert, items(&[])).unwrap(), 0);
    assert_eq!(db.q("select a from t", Value::Unit, Type::Int).unwrap(), "[1,2,3]");
    // Inside of a transaction only this part is taken back.
    let tx = db.begin(&go).unwrap();
    tx.r(insert, items(&[4])).unwrap();
    fails(tx.r(insert, items(&[5, 1])), "R015", "UNIQUE");
    tx.commit(&go).unwrap();
    assert_eq!(db.q("select a from t", Value::Unit, Type::Int).unwrap(), "[1,2,3,4]");
}

#[test]
fn transactions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    let db = Database::sqlite(path.to_str().unwrap()).unwrap();
    let other = Database::sqlite(path.to_str().unwrap()).unwrap();
    db.r("create table t (a integer)", Value::Unit).unwrap();
    let count = |db: &Database| db.q("select count(*) from t", Value::Unit, Type::Int).unwrap();
    let insert = "insert into t values (1)";

    let tx = db.begin(&go).unwrap();
    tx.r(insert, Value::Unit).unwrap();
    assert_eq!((count(&tx), count(&other)), ("[1]".into(), "[0]".into()));
    fails(db.q("select 1", Value::Unit, Type::Int), "R015", "inside of its own transaction");
    // One inside of it
    let inner = tx.begin(&go).unwrap();
    inner.r(insert, Value::Unit).unwrap();
    inner.rollback().unwrap();
    fails(inner.r(insert, Value::Unit), "R010", "closed");
    let inner = tx.begin(&go).unwrap();
    inner.r(insert, Value::Unit).unwrap();
    inner.commit(&go).unwrap();
    assert_eq!(db.changed(), 0);
    tx.commit(&go).unwrap();
    assert_eq!(count(&other), "[2]");
    assert!(db.changed() > 0);

    let tx = db.begin(&go).unwrap();
    tx.r(insert, Value::Unit).unwrap();
    tx.rollback().unwrap();
    tx.rollback().unwrap();
    fails(tx.r(insert, Value::Unit), "R010", "closed");
    assert_eq!((count(&db), db.changed()), ("[2]".into(), 0));

    // The SQL ended it itself.
    let tx = db.begin(&go).unwrap();
    tx.r("rollback", Value::Unit).unwrap();
    fails(tx.commit(&go), "R015", "over already");
    // Left open, and the last one that knows it goes
    let tx = db.begin(&go).unwrap();
    tx.r(insert, Value::Unit).unwrap();
    tx.close();
    assert_eq!(count(&db), "[2]");
    assert_eq!(db.r("insert into t values (3)", Value::Unit).unwrap(), 1);
}

#[test]
fn cursors() {
    let db = memory();
    let numbers = "with recursive a(x) as (select 1 union all select x + 1 from a where x < @n) select x from a";
    let c = db.cursor(&sql(numbers), &Value::Int(1000), &go).unwrap();
    let mut sum = 0;
    while let Value::Some(row) = c.next(&Type::Int, &go).unwrap() {
        let Value::Int(x) = &*row else { panic!() };
        sum += x;
    }
    assert_eq!(sum, 500_500);
    assert_eq!(c.next(&Type::Int, &go).unwrap(), Value::None);
    // After its end the only connection is free, and also after `close`.
    let c = db.cursor(&sql(numbers), &Value::Int(1000), &go).unwrap();
    c.next(&Type::Int, &go).unwrap();
    c.close();
    assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
    // Texts that the program has forgotten
    let c = db.cursor(&sql("select @a"), &Value::str("a".repeat(100_000)), &go).unwrap();
    assert_eq!(c.next(&Type::Str, &go).unwrap(), Value::some(Value::str("a".repeat(100_000))));
    drop(c);
    // A wrong type ends it.
    let c = db.cursor(&sql("select 1"), &Value::Unit, &go).unwrap();
    fails(c.next(&Type::Str, &go), "R004", "expected Str");
    assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
    // In a transaction, while the transaction changes things
    let tx = db.begin(&go).unwrap();
    tx.r("create table t (a integer); insert into t values (1), (2), (3)", Value::Unit).unwrap();
    let c = tx.cursor(&sql("select a from t order by a"), &Value::Unit, &go).unwrap();
    c.next(&Type::Int, &go).unwrap();
    tx.r("update t set a = a", Value::Unit).unwrap();
    c.next(&Type::Int, &go).unwrap();
    tx.rollback().unwrap();
    assert!(c.next(&Type::Int, &go).is_err());
}

#[test]
fn several_results() {
    let db = memory();
    let ty = Type::Tuple(vec![Type::List(Box::new(Type::Int)), option(Type::Str)]);
    let many = |text: &str| db.many(&sql(text), &record(&[("a", Value::Int(1)), ("b", Value::str("x"))]), &ty, &go);
    let got = many("select @a union all select 2; create table t (a); select @b").unwrap();
    assert_eq!(tanda_std::text(&got), "[[1,2],\"x\"]");
    fails(many("select @a"), "R015", "a place for 2 results, and the SQL gives 1");
    fails(many("select 1; select 'a'; select 3"), "R015", "gives more");
}

#[test]
fn a_statement_can_be_stopped() {
    let db = memory();
    let endless = "with recursive a(x) as (select 1 union all select x + 1 from a) select count(*) from a";
    db.limit(0.05).unwrap();
    let start = Instant::now();
    fails(db.q(endless, Value::Unit, Type::Int), "R015", "more than 0.05 s");
    assert!(start.elapsed() < Duration::from_secs(5));
    db.limit(1000.0).unwrap();
    let stop = || Err(Error::new("R009", "stopped"));
    fails(db.query(&sql(endless), &Value::Unit, &Type::Int, &stop), "R009", "stopped");
    assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
    for wrong in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        fails(db.limit(wrong), "R001", "above 0");
    }
}

#[test]
fn many_threads_write() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::sqlite(dir.path().join("a.db").to_str().unwrap()).unwrap();
    db.r("pragma journal_mode = wal; create table t (a integer)", Value::Unit).unwrap();
    std::thread::scope(|scope| {
        for thread in 0..20 {
            let db = &db;
            scope.spawn(move || {
                for i in 0..20 {
                    if i % 2 == 0 {
                        db.r("insert into t values (@a)", Value::Int(thread)).unwrap();
                    } else {
                        let tx = db.begin(&go).unwrap();
                        let n = tx.q("select count(*) from t", Value::Unit, Type::Int).unwrap();
                        tx.r("insert into t values (@a)", Value::Int(i)).unwrap();
                        assert_ne!(tx.q("select count(*) from t", Value::Unit, Type::Int).unwrap(), n);
                        tx.commit(&go).unwrap();
                    }
                }
            });
        }
    });
    assert_eq!(db.q("select count(*) from t", Value::Unit, Type::Int).unwrap(), "[400]");
}

#[test]
fn other_files_stay_closed() {
    let dir = tempfile::tempdir().unwrap();
    let db = memory();
    let out = dir.path().join("x.db").display().to_string();
    for text in [format!("attach '{out}' as x"), format!("vacuum into '{out}'")] {
        fails(db.r(&text, Value::Unit), "R011", "other files");
    }
    // A name that is not written as a text: it is known only when the statement runs.
    let given = record(&[("p", Value::str(&out))]);
    fails(db.r("attach @p as x", given.clone()), "R011", "other files");
    fails(db.r("vacuum into @p", given), "R011", "other files");
    let (head, tail) = out.split_at(out.len() - 1);
    fails(db.r(&format!("attach '{head}' || '{tail}' as x"), Value::Unit), "R011", "other files");
    fails(db.r("pragma temp_store_directory = '.'", Value::Unit), "R011", "");
    fails(db.q("select load_extension('x')", Value::Unit, Type::Json), "R015", "");
    db.r("create table t (a); insert into t values (1); vacuum; attach ':memory:' as m; detach m", Value::Unit).unwrap();
    assert!(!std::path::Path::new(&out).exists());
}

#[test]
fn a_file_that_is_no_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "this is only a text, and longer than the first bytes of a database would be".repeat(20)).unwrap();
    let db = Database::sqlite(path.to_str().unwrap()).unwrap();
    fails(db.q("select * from sqlite_master", Value::Unit, Type::Json), "R015", "not a database");
    assert!(Database::sqlite_copy(path.to_str()).is_err());
    let missing = dir.path().join("no/a.db");
    fails(Database::sqlite(missing.to_str().unwrap()).map(|_| ()), "R010", "unable to open");
}

#[test]
fn a_copy_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    let file = path.to_str().unwrap();
    let db = Database::sqlite(file).unwrap();
    db.r("pragma journal_mode = wal; create table t (a); insert into t values (1)", Value::Unit).unwrap();
    let copy = Database::sqlite_copy(Some(file)).unwrap();
    let again = copy.again();
    copy.r("delete from t", Value::Unit).unwrap();
    assert_eq!(again.q("select count(*) from t", Value::Unit, Type::Int).unwrap(), "[0]");
    assert_eq!(db.q("select count(*) from t", Value::Unit, Type::Int).unwrap(), "[1]");
}

/// A wait that would never end fails the test after two seconds, and does not hang it.
fn soon() -> impl Fn() -> Result<(), Error> {
    let end = Instant::now() + Duration::from_secs(2);
    move || match Instant::now() < end {
        true => Ok(()),
        false => Err(Error::new("R009", "waited for itself")),
    }
}

#[test]
fn a_database_in_memory_can_be_used_while_a_cursor_of_it_is_open() {
    let db = memory();
    db.r("create table t (x integer)", Value::Unit).unwrap();
    db.r("insert into t values (1), (2)", Value::Unit).unwrap();
    let going = soon();
    let cursor = db.cursor(&sql("select x from t order by x"), &Value::Unit, &going).unwrap();
    assert_eq!(tanda_std::text(&cursor.next(&Type::Int, &going).unwrap()), "1");
    assert_eq!(db.run(&sql("update t set x = x + 10 where x = 2"), &Value::Unit, &going).unwrap(), 1);
    let second = db.cursor(&sql("select count(*) from t"), &Value::Unit, &going).unwrap();
    assert_eq!(tanda_std::text(&second.next(&Type::Int, &going).unwrap()), "2");
    assert_eq!(tanda_std::text(&cursor.next(&Type::Int, &going).unwrap()), "2");
    assert_eq!(db.changed(), 3);
    // Several rows at once are a transaction of their own, also now.
    let rows = Value::list(vec![record(&[("x", Value::Int(3))]), record(&[("x", Value::Int(4))])]);
    assert_eq!(db.run(&sql("insert into t values (@x)"), &rows, &going).unwrap(), 2);
    drop((cursor, second));
    db.q("select x from t", Value::Unit, Type::Json).unwrap();
}

#[test]
fn cursors_that_are_never_read_to_the_end_are_an_error_and_no_endless_wait() {
    let path = std::env::temp_dir().join(format!("tanda-cursors-{}.db", std::process::id()));
    let db = Database::sqlite(path.to_str().unwrap()).unwrap();
    let going = soon();
    let open: Vec<_> = (0..16).map(|_| db.cursor(&sql("select 1"), &Value::Unit, &going).unwrap()).collect();
    fails(db.query(&sql("select 1"), &Value::Unit, &Type::Json, &going), "R015", "cursors");
    // One that is closed makes room.
    open[0].close();
    db.query(&sql("select 1"), &Value::Unit, &Type::Json, &going).unwrap();
    drop(open);
    let _ = std::fs::remove_file(path);
}

#[test]
fn more_of_a_file_stays_in_memory() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::sqlite(dir.path().join("a.db").to_str().unwrap()).unwrap();
    assert_eq!(db.q("pragma cache_size", Value::Unit, Type::Int).unwrap(), "[-16000]");
}

#[test]
fn migrations_run_once_and_in_order() {
    migrations::migrations(&memory());
    migrations::files_that_are_wrong();
    let dir = tempfile::tempdir().unwrap();
    migrations::several_at_once(&Database::sqlite(dir.path().join("a.db").to_str().unwrap()).unwrap());
}

#[test]
fn structs_are_written_by_their_fields() {
    migrations::insert_and_update(&memory(), "integer primary key");
}
