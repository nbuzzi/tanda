//! PostgreSQL as programs see it. These tests run only with `python3 tools/postgres.py cargo test -p tanda-db`, which starts a server of
//! its own: without that there is nothing to ask.
mod shared;

use shared::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::types::EnumType;
use tanda_core::{Error, Type, Value};
use tanda_db::{Address, Database};

fn address(more: &str) -> Option<(Address, Option<Vec<u8>>)> {
    let Ok(at) = std::env::var("TANDA_TEST_POSTGRES") else {
        eprintln!("without a PostgreSQL: python3 tools/postgres.py cargo test -p tanda-db");
        return None;
    };
    let root = std::fs::read(std::env::var("TANDA_TEST_POSTGRES_ROOT").unwrap()).unwrap();
    Some((Address::parse(&format!("{at}{more}")).unwrap(), Some(root)))
}

/// A database of its own for each test
fn fresh() -> Option<Database> {
    static N: AtomicU32 = AtomicU32::new(0);
    let (at, _) = address("")?;
    let main = Database::postgres(at, None, false, &go).unwrap();
    let name = format!("t{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    main.r(&format!("create database {name}"), Value::Unit).unwrap();
    let there = std::env::var("TANDA_TEST_POSTGRES").unwrap().replace("/postgres", &format!("/{name}"));
    let there = there.replacen(&format!("/{name}://"), "/postgres://", 1);
    let there = if there.starts_with("postgres://") { there } else { panic!("{there}") };
    Some(Database::postgres(Address::parse(&there).unwrap(), None, false, &go).unwrap())
}

macro_rules! db {
    () => {
        match fresh() {
            Some(db) => db,
            None => return,
        }
    };
}

fn none() -> Value {
    Value::option(None)
}

#[test]
fn values_go_in_and_come_out_the_same() {
    let db = db!();
    db.r(
        "create table t (i2 int2, i4 int4, i8 int8, f4 float4, f8 float8, n numeric(20, 4), s text, c varchar(9), b bytea, y boolean, j json, jb jsonb,
         d date, ts timestamp, tz timestamptz, tm time, u uuid, l int4[], ls text[])",
        Value::Unit,
    )
    .unwrap();
    let kind = Arc::new(EnumType {
        name: "Kind".into(),
        args: vec![],
        interface: false,
        variants: vec![("Admin".into(), vec![]), ("Guest".into(), vec![])],
    });
    let guest = Value::Enum(Arc::new(tanda_core::value::EnumValue { of: kind.clone(), variant: 1, args: vec![] }));
    let given = record(&[
        ("i2", Value::Int(-7)),
        ("i4", Value::Int(1 << 30)),
        ("i8", Value::Int(i64::MIN)),
        ("f4", Value::Float(0.5)),
        ("f8", Value::Float(1.0 / 3.0)),
        ("n", Value::str("1234567890123456.7800")),
        ("s", Value::str("ñandú 🦤 ' \" \\ @x")),
        ("c", guest),
        ("b", Value::Bytes(Arc::new(b"\0\xff".to_vec()))),
        ("y", Value::Bool(true)),
        ("j", record(&[("a", Value::list(vec![Value::Int(1), none()]))])),
        ("jb", record(&[("a", Value::list(vec![Value::Int(1), none()]))])),
        ("d", Value::str("2024-02-29")),
        ("ts", Value::str("2024-02-29T23:59:59.5")),
        ("tz", Value::str("2024-02-29T23:59:59+02:00")),
        ("tm", Value::str("07:05")),
        ("u", Value::str("0B0E0000-0000-4000-8000-00000000000F")),
        ("l", Value::list(vec![Value::Int(1), Value::Int(-2)])),
        ("ls", Value::list(vec![Value::str("a,b"), Value::str("\"{}\\"), Value::str("NULL"), Value::str("")])),
    ]);
    let n =
        db.r("insert into t values (@i2, @i4, @i8, @f4, @f8, @n, @s, @c, @b, @y, @j, @jb, @d, @ts, @tz, @tm, @u, @l, @ls)", given).unwrap();
    assert_eq!(n, 1);
    let list = |ty| Type::List(Box::new(ty));
    let all = [
        ("i2", Type::Int, "-7"),
        ("i4", Type::Int, "1073741824"),
        ("i4", Type::Float, "1073741824.0"),
        ("i8", Type::Int, "-9223372036854775808"),
        ("f4", Type::Float, "0.5"),
        ("f8", Type::Float, "0.3333333333333333"),
        ("n", Type::Str, "1234567890123456.7800"),
        ("s", Type::Str, "ñandú 🦤 ' \" \\ @x"),
        ("c", Type::Enum(kind), "Guest"),
        ("b", Type::Bytes, "[0, 255]"),
        ("y", Type::Bool, "true"),
        ("j", Type::Json, r#"{"j":{"a":[1,null]}}"#),
        ("jb", Type::Json, r#"{"jb":{"a":[1,null]}}"#),
        ("d", Type::Str, "2024-02-29"),
        ("ts", Type::Str, "2024-02-29T23:59:59.5"),
        ("tz", Type::Str, "2024-02-29T21:59:59Z"),
        ("tm", Type::Str, "07:05:00"),
        ("u", Type::Str, "0b0e0000-0000-4000-8000-00000000000f"),
        ("l", list(Type::Int), "[1,-2]"),
        ("ls", list(Type::Str), r#"["a,b","\"{}\\","NULL",""]"#),
    ];
    let mut wrong = vec![];
    for (column, ty, shown) in all {
        let got = match db.one(&sql(&format!("select {column} from t")), &Value::Unit, &ty, &go) {
            Ok(Value::Some(value)) => match &*value {
                Value::Bytes(bytes) => format!("{bytes:?}"),
                value => tanda_std::text(value),
            },
            other => format!("{other:?}"),
        };
        if got != shown {
            wrong.push(format!("{column}: {got}, and not {shown}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Without a type, a row is Json.
    let row = db.q("select i4, y, d, l, null as x from t", Value::Unit, Type::Json).unwrap();
    assert_eq!(row, r#"[{"i4":1073741824,"y":true,"d":"2024-02-29","l":[1,-2],"x":null}]"#);
}

#[test]
fn null_needs_an_option_and_a_wrong_type_is_an_error() {
    let db = db!();
    let user = shape(&[("id", Type::Int), ("name", option(Type::Str))]);
    assert_eq!(db.q("select 1 as id, null::text as name", Value::Unit, user.clone()).unwrap(), r#"[{"id":1,"name":null}]"#);
    fails(db.q("select null::int as id, 'a' as name", Value::Unit, user.clone()), "R004", "found null");
    fails(db.q("select 'x' as id, 'a' as name", Value::Unit, user.clone()), "R004", "row 1, id: expected Int");
    fails(db.q("select 1 as id", Value::Unit, user), "R003", "no column \"name\"");
    fails(db.q("select 1.5::numeric", Value::Unit, Type::Int), "R004", "found 1.5");
    // The same connection goes on.
    assert_eq!(db.q("select 7", Value::Unit, Type::Int).unwrap(), "[7]");
}

#[test]
fn what_is_given_is_never_a_part_of_the_sql() {
    let db = db!();
    db.r("create table users (id int primary key, name text)", Value::Unit).unwrap();
    db.r("insert into users values (1, 'Ana'), (2, 'Beto')", Value::Unit).unwrap();
    let evil = "x' or '1'='1'; drop table users; --";
    let sql = "select id from users where name = @name";
    assert_eq!(db.q(sql, record(&[("name", Value::str(evil))]), Type::Int).unwrap(), "[]");
    let ids = record(&[("ids", Value::list(vec![Value::Int(2), Value::Int(9)]))]);
    assert_eq!(db.q("select name from users where id in @ids", ids.clone(), Type::Str).unwrap(), "[\"Beto\"]");
    assert_eq!(db.q("select name from users where id not in @ids", ids, Type::Str).unwrap(), "[\"Ana\"]");
    let nobody = record(&[("ids", Value::list(vec![]))]);
    assert_eq!(db.q("select name from users where id in @ids", nobody.clone(), Type::Str).unwrap(), "[]");
    assert_eq!(db.q("select name from users where id not in @ids order by id", nobody, Type::Str).unwrap(), r#"["Ana","Beto"]"#);
    fails(db.q("select $1::int", Value::Unit, Type::Int), "R015", "@name");
    fails(db.r("select 1; select 2 where 1 = @id", record(&[("id", Value::Int(1))])), "R015", "one statement");
    fails(db.r("insert into users values (3000000000, 'x')", Value::Unit), "R015", "out of range");
    fails(db.r("insert into users values (@id, 'x')", record(&[("id", Value::Int(3_000_000_000))])), "R001", "@id");
}

#[test]
fn an_error_of_the_database_says_its_words_and_no_data() {
    let db = db!();
    db.r("create table users (id int primary key, mail text unique)", Value::Unit).unwrap();
    db.r("insert into users values (1, 'secret@example.com')", Value::Unit).unwrap();
    let e = db.r("insert into users values (2, 'secret@example.com')", Value::Unit).unwrap_err();
    assert!(e.code == "R015" && e.msg.contains("users_mail_key") && !e.msg.contains("secret"), "{e}");
    fails(db.r("selec 1", Value::Unit), "R015", "syntax error");
    fails(db.r("", Value::Unit), "R015", "empty");
    assert_eq!(db.q("select count(*) from users", Value::Unit, Type::Int).unwrap(), "[1]");
}

#[test]
fn a_transaction_is_all_or_nothing() {
    let db = db!();
    db.r("create table a (n int)", Value::Unit).unwrap();
    let put = |db: &Database, n| db.run(&sql("insert into a values (@n)"), &record(&[("n", Value::Int(n))]), &go);
    let tx = db.begin(&go).unwrap();
    put(&tx, 1).unwrap();
    // Another one does not see it yet.
    let seen = std::thread::scope(|s| s.spawn(|| db.q("select n from a", Value::Unit, Type::Int)).join().unwrap());
    assert_eq!(seen.unwrap(), "[]");
    let inner = tx.begin(&go).unwrap();
    put(&inner, 2).unwrap();
    inner.rollback().unwrap();
    let inner = tx.begin(&go).unwrap();
    put(&inner, 3).unwrap();
    inner.commit(&go).unwrap();
    tx.commit(&go).unwrap();
    assert_eq!(db.q("select n from a order by n", Value::Unit, Type::Int).unwrap(), "[1,3]");
    let tx = db.begin(&go).unwrap();
    put(&tx, 4).unwrap();
    fails(tx.run(&sql("insert into nothing values (1)"), &Value::Unit, &go), "R015", "nothing");
    // After an error the server refuses the rest, and so the end.
    fails(put(&tx, 5), "R015", "aborted");
    fails(tx.commit(&go), "R015", "");
    // One that is forgotten is taken back.
    let tx = db.begin(&go).unwrap();
    put(&tx, 6).unwrap();
    drop(tx);
    // An error in an inner one leaves the outer one as it was.
    let tx = db.begin(&go).unwrap();
    let inner = tx.begin(&go).unwrap();
    assert!(inner.run(&sql("insert into nothing values (1)"), &Value::Unit, &go).is_err());
    inner.rollback().unwrap();
    put(&tx, 7).unwrap();
    tx.commit(&go).unwrap();
    assert_eq!(db.q("select n from a order by n", Value::Unit, Type::Int).unwrap(), "[1,3,7]");
}

#[test]
fn a_list_of_records_is_sent_together() {
    let db = db!();
    db.r("create table a (n int primary key, s text)", Value::Unit).unwrap();
    let items: Vec<Value> = (0..25_000).map(|n| record(&[("n", Value::Int(n)), ("s", Value::str("x".repeat(20)))])).collect();
    let insert = "insert into a values (@n, @s)";
    assert_eq!(db.r(insert, Value::list(items)).unwrap(), 25_000);
    assert_eq!(db.q("select sum(n) from a", Value::Unit, Type::Int).unwrap(), "[312487500]");
    // The last one is there already, so none is written.
    let more = (30_000..30_010).chain([5]).map(|n| record(&[("n", Value::Int(n)), ("s", Value::str("y"))])).collect();
    fails(db.r(insert, Value::list(more)), "R015", "a_pkey");
    // One that does not fit is found on this side.
    let more = [40_000, 5_000_000_000].map(|n| record(&[("n", Value::Int(n)), ("s", Value::str("y"))]));
    fails(db.r(insert, Value::list(more.to_vec())), "R001", "does not fit into integer");
    assert_eq!(db.q("select count(*) from a", Value::Unit, Type::Int).unwrap(), "[25000]");
}

#[test]
fn several_results_come_in_one_way() {
    let db = db!();
    db.r("create table u (id int, name text); create table o (u int, total float8); insert into u values (1, 'Ana'); insert into o values (1, 2.5), (1, 3)", Value::Unit)
        .unwrap();
    let types = Type::Tuple(vec![option(Type::Str), Type::List(Box::new(Type::Float))]);
    let one = Type::Tuple(vec![option(Type::Str)]);
    let text = sql("select name from u where id = @id; select total from o where u = @id order by total");
    for _ in 0..2 {
        let all = db.many(&text, &record(&[("id", Value::Int(1))]), &types, &go).unwrap();
        assert_eq!(tanda_std::text(&all), r#"["Ana",[2.5,3.0]]"#);
    }
    fails(db.many(&text, &record(&[("id", Value::Int(1))]), &one, &go).map(drop), "R015", "more");
    fails(db.many(&sql("select total from o; select 1"), &Value::Unit, &types, &go).map(drop), "R004", "total: expected Str");
    assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
}

#[test]
fn a_cursor_gives_many_rows_with_little_memory() {
    let db = db!();
    let rows = |from: &tanda_db::Cursor| {
        let mut n = 0;
        while let Value::Some(v) = from.next(&Type::Int, &go).unwrap() {
            n += 1;
            assert_eq!(tanda_std::text(&v), n.to_string());
        }
        n
    };
    let text = sql("select generate_series(1, @n::int)");
    let given = |n| record(&[("n", Value::Int(n))]);
    assert_eq!(rows(&db.cursor(&text, &given(5_500), &go).unwrap()), 5_500);
    assert_eq!(rows(&db.cursor(&text, &given(0), &go).unwrap()), 0);
    assert_eq!(rows(&db.cursor(&text, &given(1000), &go).unwrap()), 1000);
    // One that is left in the middle leaves a connection that can be used.
    let half = db.cursor(&text, &given(100_000), &go).unwrap();
    half.next(&Type::Int, &go).unwrap();
    drop(half);
    assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
    let tx = db.begin(&go).unwrap();
    let (a, b) = (tx.cursor(&text, &given(3000), &go).unwrap(), tx.cursor(&text, &given(2000), &go).unwrap());
    a.next(&Type::Int, &go).unwrap();
    assert_eq!(rows(&b), 2000);
    assert_eq!(tanda_std::text(&a.next(&Type::Int, &go).unwrap()), "2");
    tx.commit(&go).unwrap();
    fails(db.cursor(&sql("select nothing"), &Value::Unit, &go).map(drop), "R015", "nothing");
}

#[test]
fn when_the_time_is_over_the_server_stops_too() {
    let db = db!();
    let start = Instant::now();
    let late = || if start.elapsed() < Duration::from_millis(200) { Ok(()) } else { Err(Error::new("L003", "the time is over")) };
    let long = sql("select pg_sleep(20)::text");
    fails(db.query(&long, &Value::Unit, &Type::Str, &late).map(drop), "L003", "time");
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    std::thread::sleep(Duration::from_millis(200));
    let still = "select count(*) from pg_stat_activity where query like '%pg_sleep(20)%' and state = 'active' and pid <> pg_backend_pid() and datname = current_database()";
    assert_eq!(db.q(still, Value::Unit, Type::Int).unwrap(), "[0]");
}

#[test]
fn changed_tables_and_lost_connections_are_noticed() {
    let db = db!();
    db.r("create table a (n int)", Value::Unit).unwrap();
    db.r("insert into a values (1)", Value::Unit).unwrap();
    let all = "select * from a";
    assert_eq!(db.q(all, Value::Unit, Type::Json).unwrap(), r#"[{"n":1}]"#);
    db.r("alter table a add m text default 'x'", Value::Unit).unwrap();
    assert_eq!(db.q(all, Value::Unit, Type::Json).unwrap(), r#"[{"n":1,"m":"x"}]"#);
    // All the others are sent away, as when a server starts again.
    let tx = db.begin(&go).unwrap();
    let another = std::thread::scope(|s| s.spawn(|| db.q("select 1", Value::Unit, Type::Int)).join().unwrap());
    assert_eq!(another.unwrap(), "[1]");
    let away =
        "select count(pg_terminate_backend(pid)) from pg_stat_activity where datname = current_database() and pid <> pg_backend_pid()";
    tx.query(&sql(away), &Value::Unit, &Type::Int, &go).unwrap();
    tx.commit(&go).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..3 {
        assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
    }
}

#[test]
fn many_threads_share_few_connections() {
    let db = db!();
    std::thread::scope(|scope| {
        for t in 0..40 {
            let db = &db;
            scope.spawn(move || {
                for i in 0..50 {
                    assert_eq!(db.q("select @a::int + 1", Value::Int(t * i), Type::Int).unwrap(), format!("[{}]", t * i + 1));
                }
            });
        }
    });
    let n = db.q("select count(*) from pg_stat_activity where datname = current_database()", Value::Unit, Type::Int).unwrap();
    let n: i64 = n.trim_matches(['[', ']']).parse().unwrap();
    assert!((1..=16).contains(&n), "{n}");
}

#[test]
fn a_password_and_a_certificate_are_checked() {
    let Some((at, root)) = address("?sslmode=verify-full") else { return };
    let db = Database::postgres(at, root.clone(), false, &go).unwrap();
    assert_eq!(db.q("select ssl from pg_stat_ssl where pid = pg_backend_pid()", Value::Unit, Type::Bool).unwrap(), "[true]");
    // Nobody that browsers trust has signed it.
    fails(Database::postgres(address("?sslmode=verify-full").unwrap().0, None, false, &go).map(drop), "R013", "certificate");
    let at = std::env::var("TANDA_TEST_POSTGRES").unwrap();
    let open = |at: String, root: Option<Vec<u8>>| Database::postgres(Address::parse(&at).unwrap(), root, false, &go);
    fails(open(at.replace("localhost", "127.0.0.1") + "?sslmode=verify-full", root).map(drop), "R013", "certificate");
    let wrong = at.replace("p%40ss", "other");
    let e = open(wrong, None).map(drop).unwrap_err();
    assert!(e.code == "R013" && e.msg.contains("password authentication failed") && !e.msg.contains("other"), "{e}");
    // The two older ways to log in
    db.r("set password_encryption = 'md5'; create role old login password 'x y'; create role plain login password 'x y'", Value::Unit)
        .unwrap();
    for user in ["old", "plain"] {
        let at = at.replacen("tester:p%40ss%20word%3A1%2F%C3%B1@localhost", &format!("{user}:x%20y@127.0.0.1"), 1);
        assert_eq!(open(at, None).unwrap().q("select current_user::text", Value::Unit, Type::Str).unwrap(), format!("[\"{user}\"]"));
    }
}

#[test]
fn one_that_only_reads_changes_nothing() {
    let Some((at, _)) = address("") else { return };
    let db = Database::postgres(at, None, true, &go).unwrap();
    assert_eq!(db.q("select 1", Value::Unit, Type::Int).unwrap(), "[1]");
    fails(db.r("create table never (n int)", Value::Unit), "R015", "only be read");
}

#[test]
fn procedures_and_functions_are_called_by_name() {
    let db = db!();
    db.r(
        "create table accounts (id int primary key, cents bigint not null check (cents >= 0));
         insert into accounts values (1, 500), (2, 0);
         create procedure transfer(source int, target int, amount bigint, inout moved bigint default 0) language plpgsql as $$
           begin
             update accounts set cents = cents - amount where id = source;
             update accounts set cents = cents + amount where id = target;
             moved := amount;
           end $$;
         create function richer(than bigint) returns table (id int, cents bigint) language sql as $$ select id, cents from accounts where cents > than order by id $$;
         create schema bank; create function bank.total() returns bigint language sql as $$ select sum(cents)::bigint from accounts $$",
        Value::Unit,
    )
    .unwrap();
    let call = |name: &str, given: Value, ty: Type| db.call(name, &given, &ty, &go).map(|v| tanda_std::text(&v));
    let pay = |cents| record(&[("source", Value::Int(1)), ("target", Value::Int(2)), ("amount", Value::Int(cents))]);
    for _ in 0..2 {
        assert_eq!(call("transfer", pay(100), Type::Int).unwrap(), "[100]");
    }
    fails(call("transfer", pay(1000), Type::Int), "R015", "accounts_cents_check");
    assert_eq!(call("richer", record(&[("than", Value::Int(250))]), Type::Json).unwrap(), r#"[{"id":1,"cents":300}]"#);
    assert_eq!(call("bank.total", Value::Unit, Type::Int).unwrap(), "[500]");
    fails(call("nothing", Value::Unit, Type::Int), "R015", "no procedure and no function nothing");
    fails(call("richer(1); drop table accounts; --", Value::Unit, Type::Int), "R015", "not the name");
    fails(call("richer", record(&[("then", Value::Int(1))]), Type::Int), "R015", "does not exist");
    fails(call("richer", Value::Int(1), Type::Int), "R015", "by their names");
}

#[test]
fn what_a_test_writes_is_taken_back() {
    let db = db!();
    db.r("create table a (n int)", Value::Unit).unwrap();
    let name = db.q("select current_database()::text", Value::Unit, Type::Str).unwrap();
    let at = std::env::var("TANDA_TEST_POSTGRES").unwrap().replace("/postgres", &format!("/{}", name.trim_matches(['[', ']', '"'])));
    let trial = Database::postgres_trial(Address::parse(&at).unwrap(), None, &go).unwrap();
    let count = "select count(*) from a";
    trial.r("insert into a values (1)", Value::Unit).unwrap();
    // An error leaves what was written before.
    assert!(trial.r("insert into a values ('x')", Value::Unit).is_err());
    let rows = (0..3).map(|n| record(&[("n", Value::Int(n))])).collect();
    trial.r("insert into a values (@n)", Value::list(rows)).unwrap();
    let tx = trial.begin(&go).unwrap();
    tx.r("insert into a values (9)", Value::Unit).unwrap();
    assert_eq!(tx.q(count, Value::Unit, Type::Int).unwrap(), "[5]");
    tx.rollback().unwrap();
    let rows = trial.cursor(&sql("select n from a"), &Value::Unit, &go).unwrap();
    rows.next(&Type::Int, &go).unwrap();
    drop(rows);
    assert_eq!(trial.q(count, Value::Unit, Type::Int).unwrap(), "[4]");
    drop(trial);
    assert_eq!(db.q(count, Value::Unit, Type::Int).unwrap(), "[0]");
}

#[test]
fn a_server_without_encryption_gets_no_password() {
    use std::io::{Read, Write};
    let there = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = there.local_addr().unwrap().port();
    let heard = std::thread::spawn(move || {
        let (mut stream, _) = there.accept().unwrap();
        let mut ask = [0; 8];
        stream.read_exact(&mut ask).unwrap();
        stream.write_all(b"N").unwrap();
        let mut rest = vec![];
        let _ = stream.read_to_end(&mut rest);
        (ask, rest)
    });
    let at = Address::parse(&format!("postgres://me:secret@127.0.0.1:{port}/x?sslmode=require")).unwrap();
    fails(Database::postgres(at, None, false, &go).map(drop), "R013", "encrypt");
    let (ask, rest) = heard.join().unwrap();
    assert_eq!((ask, rest.len()), ([0, 0, 0, 8, 4, 210, 22, 47], 0));
}

#[test]
fn migrations_run_once_and_in_order() {
    migrations::migrations(&db!());
    migrations::several_at_once(&db!());
    // One that refuses to be in a transaction
    let db = db!();
    let text = "-- up without transaction\ncreate table a (n int);\ncreate index concurrently a_n on a (n);\n-- down\ndrop index concurrently a_n;\ndrop table a;";
    let all = tanda_db::Migration::all([("1_index.sql".to_string(), text.to_string())]).unwrap();
    db.migrate(&all, 9, &go, &mut |_| {}).unwrap();
    db.back(&all, 9, &go, &mut |_| {}).unwrap();
    assert_eq!(db.state(&all, &go).unwrap().open, [0]);
}

#[test]
fn structs_are_written_by_their_fields() {
    migrations::insert_and_update(&db!(), "int generated by default as identity primary key");
}
