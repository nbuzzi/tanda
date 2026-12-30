//! Databases: which files a program may open, and what a plan, a test and an error leave.
use super::*;

fn exec(p: &Project, db: &Value, sql: &str) -> Result<Value, Error> {
    p.host.call("db.run", &[db.clone(), Value::str(sql), Value::Unit], &[])
}

fn count(p: &Project, db: &Value) -> Result<Value, Error> {
    p.host.call("db.one", &[db.clone(), Value::str("select count(*) from t"), Value::Unit], &[Type::Int])
}

fn some(n: i64) -> Value {
    Value::some(Value::Int(n))
}

#[test]
fn a_database_is_a_file_that_is_written() {
    let p = Project::new(&[]);
    let db = p.ok("sqlite", &["a.db"]);
    exec(&p, &db, "create table t (a); insert into t values (1)").unwrap();
    assert_eq!(count(&p, &db).unwrap(), some(1));
    // It stays after an error, and the output says so.
    assert_eq!(p.host.started(), ["the database a.db"]);
    p.host.take_back().unwrap();
    assert!(p.root.join("a.db").exists());
    assert_eq!(count(&p, &db).unwrap_err().code, "R010");

    p.host.declare(&[need(Effect::Write, &["data"])]).unwrap();
    p.fails("R011", "is not in what the program declares: add write(\"b.db\")", "sqlite", &["b.db"]);
    p.fails("R011", "outside of what the user allowed", "sqlite", &["../b.db"]);
    p.fails("R010", "folder", "sqlite", &["data/../data/no/a.db"]);
    // It touches nothing.
    p.ok("sqlite", &[":memory:"]);
    let p = Project::with(&[], |o| o.read_only = true);
    p.fails("R011", "read only", "sqlite", &["a.db"]);
    assert!(!p.root.join("a.db").exists());
}

#[test]
fn a_plan_and_a_test_have_a_copy() {
    let mut p = Project::new(&[]);
    let db = p.ok("sqlite", &["a.db"]);
    exec(&p, &db, "create table t (a); insert into t values (1)").unwrap();
    p.host.commit().unwrap();
    let changes: [fn(&mut Options); 2] = [|o| o.plan = true, |o| o.hold = true];
    for (i, change) in changes.into_iter().enumerate() {
        p.again(change);
        let (db, same) = (p.ok("sqlite", &["a.db"]), p.ok("sqlite", &["./a.db"]));
        exec(&p, &db, "insert into t values (2), (3)").unwrap();
        assert_eq!(count(&p, &same).unwrap(), some(3), "it sees what it has changed");
        exec(&p, &p.ok("sqlite", &["new.db"]), "create table t (a)").unwrap();
        p.host.commit().unwrap();
        assert!(p.host.started().is_empty() && !p.root.join("new.db").exists());
        let said: &[&str] = if i == 0 { &["a.db: 2 rows would change"] } else { &[] };
        assert_eq!(p.host.printed(), said);
    }
    p.again(|_| {});
    assert_eq!(count(&p, &p.ok("sqlite", &["a.db"])).unwrap(), some(1));
}

#[test]
fn a_file_that_waits_is_not_opened() {
    let p = Project::new(&[]);
    p.host.call("write_bytes", &[Value::str("a.db"), Value::Bytes(Arc::default())], &[]).unwrap();
    p.fails("R010", "call save() before", "sqlite", &["a.db"]);
    p.ok("save", &[]);
    p.ok("sqlite", &["a.db"]);
    p.fails("R010", "a folder", "sqlite", &["."]);
}

#[test]
fn the_same_file_is_open_once() {
    let p = Project::new(&[]);
    let db = p.ok("sqlite", &["a.db"]);
    // A server that opens it for each request
    for name in ["a.db", "./a.db", "a.db"].repeat(500) {
        assert!(p.ok("sqlite", &[name]) == db);
    }
    p.host.call("open.close", std::slice::from_ref(&db), &[]).unwrap();
    let new = p.ok("sqlite", &["a.db"]);
    assert!(new != db);
    exec(&p, &new, "select 1").unwrap();
    assert!(p.ok("sqlite", &[":memory:"]) != p.ok("sqlite", &[":memory:"]));
}

#[test]
fn a_server_is_reached_like_any_other() {
    // Nobody is asked before both have said yes, and no message has the password.
    let p = Project::with(&[], |o| o.net = Allow::These(vec!["db.example.com".into()]));
    p.fails(
        "R011",
        "cannot reach other.example.com:5432: the user has not allowed it",
        "postgres",
        &["postgres://me:secret@other.example.com/shop"],
    );
    p.host.declare(&[need(Effect::Net, &["localhost"])]).unwrap_err();
    p.fails("R013", "write postgres://user:password@host", "postgres", &["mysql://me:secret@db.example.com/shop"]);

    // With `python3 tools/postgres.py cargo test`
    let Ok(at) = std::env::var("TANDA_TEST_POSTGRES") else { return };
    let mut p = Project::with(&[], |o| o.net = Allow::All);
    let db = p.ok("postgres", &[&at]);
    assert!(p.ok("postgres", &[&at]) == db);
    exec(&p, &db, "drop table if exists t; create table t (a int); insert into t values (1)").unwrap();
    assert!(p.host.started().iter().all(|s| s.starts_with("the database postgres on localhost:")), "{:?}", p.host.started());
    p.again(|o| (o.net, o.hold) = (Allow::All, true));
    let db = p.ok("postgres", &[&at]);
    exec(&p, &db, "insert into t values (2)").unwrap();
    assert_eq!(count(&p, &db).unwrap(), some(2));
    assert!(p.host.started().is_empty());
    p.again(|o| (o.net, o.plan) = (Allow::All, true));
    let db = p.ok("postgres", &[&at]);
    assert_eq!(count(&p, &db).unwrap(), some(1));
    let e = exec(&p, &db, "insert into t values (3)").unwrap_err();
    assert!(e.msg.contains("only a plan"), "{e}");
}

#[test]
fn the_end_of_a_transaction_waits_for_nobody() {
    let p = Project::new(&[]);
    let db = p.ok("sqlite", &[":memory:"]);
    let start = std::time::Instant::now();
    for end in ["db.commit", "db.rollback"].repeat(20) {
        let tx = p.host.call("db.begin", std::slice::from_ref(&db), &[]).unwrap();
        exec(&p, &tx, "select 1").unwrap();
        p.host.call(end, std::slice::from_ref(&tx), &[]).unwrap();
        assert_eq!(exec(&p, &tx, "select 1").unwrap_err().code, "R010");
    }
    assert!(start.elapsed().as_millis() < 900, "{:?}", start.elapsed());
}
