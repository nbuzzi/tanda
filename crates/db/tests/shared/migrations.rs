//! What migrations and `insert` do is the same with every database, so the tests are too.
use super::*;
use tanda_db::{Database, Migration};

fn files(all: &[(&str, &str)]) -> Result<Vec<Migration>, Error> {
    Migration::all(all.iter().map(|(n, t)| (n.to_string(), t.to_string())))
}

fn up(db: &Database, all: &[Migration], most: usize) -> Result<Vec<String>, Error> {
    let mut ran = vec![];
    db.migrate(all, most, &go, &mut |m| ran.push(m.name.clone())).map(|()| ran)
}

pub fn migrations(db: &Database) {
    let users = ("0001_users.sql", "-- Who can log in\n\n-- up\ncreate table users (id int primary key, name text);\ninsert into users values (1, '-- up; @x');\n\n-- down\ndrop table users;\n");
    let mail = ("0002_mail.sql", "-- UP\r\nalter table users add mail text;\r\n--down\r\nalter table users drop column mail;\r\n");
    let ten = ("10_last.sql", "-- up\ncreate table last (n int);");
    let all = files(&[ten, mail, users]).unwrap();
    assert_eq!(all.iter().map(|m| &*m.name).collect::<Vec<_>>(), ["0001_users", "0002_mail", "10_last"]);
    // Looking makes nothing.
    assert_eq!((db.state(&all, &go).unwrap().done.len(), db.state(&all, &go).unwrap().open), (0, vec![0, 1, 2]));
    assert_eq!(up(db, &all, 1).unwrap(), ["0001_users"]);
    assert_eq!(up(db, &all, 99).unwrap(), ["0002_mail", "10_last"]);
    assert_eq!(up(db, &all, 99).unwrap(), [""; 0]);
    assert_eq!(db.q("select mail from users", Value::Unit, option(Type::Str)).unwrap(), "[null]");
    let state = db.state(&all, &go).unwrap();
    assert!(state.open.is_empty() && state.done[0].1.starts_with("20") && state.done[0].1.ends_with('Z'), "{state:?}");

    // Line ends do not count, and anything else does.
    let same = (mail.0, &*mail.1.replace("\r\n", "\n"));
    assert!(db.state(&files(&[users, same, ten]).unwrap(), &go).unwrap().open.is_empty());
    let other = (mail.0, "-- up\nalter table users add email text;");
    fails(db.state(&files(&[users, other, ten]).unwrap(), &go), "R015", "0002_mail.sql was changed after it ran");
    // One of another branch comes late, and runs. One that fails leaves nothing, and those before it stay.
    let late = ("0003_late.sql", "-- up\ncreate table late (n int);");
    let bad = ("0011_bad.sql", "-- up\ncreate table half (n int);\ninsert into nothing values (1);");
    let more = files(&[users, mail, late, ten, bad]).unwrap();
    fails(up(db, &more, 99), "R015", "0011_bad.sql: ");
    let state = db.state(&more, &go).unwrap();
    assert_eq!((state.done.len(), state.open), (4, vec![4]));
    fails(db.q("select * from half", Value::Unit, Type::Int), "R015", "half");

    // Back
    let mut gone = vec![];
    fails(db.back(&more, 1, &go, &mut |_| {}), "R015", "10_last.sql has nothing after -- down");
    db.r("delete from tanda_migrations where name in ('10_last', '0003_late')", Value::Unit).unwrap();
    db.back(&more, 9, &go, &mut |m| gone.push(m.name.clone())).unwrap();
    assert_eq!(gone, ["0002_mail", "0001_users"]);
    fails(db.q("select * from users", Value::Unit, Type::Json), "R015", "users");
    fails(
        db.back(&files(&[users]).unwrap(), 1, &go, &mut |_| {})
            .and_then(|()| up(db, &files(&[users]).unwrap(), 9))
            .and_then(|_| db.back(&[], 1, &go, &mut |_| {})),
        "R015",
        "the file is not there",
    );
}

pub fn files_that_are_wrong() {
    for (text, why) in [
        ("create table a (n int);", "SQL before the line -- up"),
        ("", "no line -- up"),
        ("-- up\n-- nothing\n", "no SQL after"),
        ("-- down\ndrop table a;", "another order"),
        ("-- up\nselect 1;\n-- up\nselect 2;", "twice"),
    ] {
        fails(files(&[("1.sql", text)]), "R004", why);
    }
    fails(files(&[("1_a.sql", "-- up\nselect 1"), ("0001_b.sql", "-- up\nselect 1")]), "R015", "have the same number");
}

pub fn several_at_once(db: &Database) {
    let all = files(&[("1.sql", "-- up\ncreate table once (n int);"), ("2.sql", "-- up\ninsert into once values (1);")]).unwrap();
    let ran: usize = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8).map(|_| s.spawn(|| up(db, &all, 99).unwrap().len())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert_eq!(ran, 2);
    assert_eq!(db.q("select count(*) from once", Value::Unit, Type::Int).unwrap(), "[1]");
}

pub fn insert_and_update(db: &Database, key: &str) {
    db.r(&format!("create table people (id {key}, name text not null default 'nobody', \"order\" int, email text)"), Value::Unit).unwrap();
    let person = |id: Option<i64>, name: &str, order: i64, email: Option<&str>| {
        record(&[
            ("id", Value::option(id.map(Value::Int))),
            ("name", Value::str(name)),
            ("order", Value::Int(order)),
            ("email", Value::option(email.map(Value::str))),
        ])
    };
    let all = |db: &Database| {
        db.q(
            "select id, name, \"order\" as o, email from people order by id",
            Value::Unit,
            Type::Tuple(vec![Type::Int, Type::Str, option(Type::Int), option(Type::Str)]),
        )
        .unwrap()
    };
    // A key that is None is made by the database.
    assert_eq!(db.insert("people", &person(None, "Ana", 1, None), &go).unwrap(), 1);
    let list = Value::list(vec![person(None, "Leo", 2, None), person(None, "Eva", 3, Some("e@x"))]);
    assert_eq!(db.insert("people", &list, &go).unwrap(), 2);
    assert_eq!(all(db), r#"[[1,"Ana",1,null],[2,"Leo",2,null],[3,"Eva",3,"e@x"]]"#);
    assert_eq!(db.update("people", &person(Some(3), "Eve", 4, None), "id", &go).unwrap(), 1);
    assert_eq!(
        db.update("people", &Value::list(vec![person(Some(1), "A", 1, None), person(Some(9), "B", 1, None)]), "id", &go).unwrap(),
        1
    );
    assert_eq!(all(db), r#"[[1,"A",1,null],[2,"Leo",2,null],[3,"Eve",4,null]]"#);
    assert_eq!(db.insert("people", &Value::list(vec![]), &go).unwrap(), 0);
    assert_eq!(db.insert("people", &record(&[("name", Value::option(None))]), &go).unwrap(), 1);
    assert!(all(db).ends_with(r#"[4,"nobody",null,null]]"#), "{}", all(db));
    // Names are nothing but names.
    let evil = record(&[("id", Value::Int(1)), ("name) values ('x'); drop table people; --", Value::str("x"))]);
    fails(db.insert("people", &evil, &go), "R015", "is not the name of a column");
    fails(db.insert("people; drop table people", &person(None, "x", 1, None), &go), "R015", "is not the name of a table");
    fails(db.update("people", &person(None, "x", 1, None), "key", &go), "R015", "not a field of {id, name, order, email}");
    fails(db.update("people", &record(&[("id", Value::Int(1)), ("nme", Value::Int(1))]), "id", &go), "R015", "nme");
    fails(db.update("people", &record(&[("id", Value::Int(1))]), "id", &go), "R015", "nothing to change");
    fails(db.insert("people", &Value::Int(1), &go), "R015", "takes a struct");
}
