//! `tanda db`: files of SQL that change a database, step by step.
use super::*;

fn put(root: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(root.join("migrations")).unwrap();
    std::fs::write(root.join("migrations").join(name), text).unwrap();
}

#[test]
fn a_database_gets_each_migration_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("shop.db");
    let db = |args: &[&str]| tanda(root, &[&["db"], args, &["--url", file.to_str().unwrap()]].concat());

    let out = db(&["up"]);
    assert!(out.code == 1 && out.err.contains("tanda db new NAME"), "{}", out.err);
    assert!(db(&["new", "Create users"]).out.starts_with(&format!("migrations{}0001_create_users.sql", std::path::MAIN_SEPARATOR)));
    assert!(db(&["new", "add_email"]).out.contains("0002_add_email.sql"));
    let out = db(&["up"]);
    assert!(out.err.contains("_create_users.sql has no SQL after -- up"), "{}", out.err);
    put(root, "0001_create_users.sql", "-- up\ncreate table users (id integer primary key);\n-- down\ndrop table users;");
    put(root, "0002_add_email.sql", "-- up\nalter table users add email text;\n");

    // Looking changes nothing, and does not even make the file.
    let plan = db(&["plan"]);
    assert!(
        plan.code == 0
            && plan.out.contains("alter table users add email text;")
            && plan.out.ends_with("2 migrations would run, and it works on a copy\n"),
        "{}",
        plan.out
    );
    assert!(db(&["state"]).out.ends_with("0 done, 2 open\n") && !file.exists());
    assert_eq!(db(&["up", "1"]).out.lines().next(), Some("ran  0001_create_users"));
    let state: serde_json::Value = serde_json::from_str(&db(&["state", "--json"]).out).unwrap();
    assert!(state["done"][0]["name"] == "0001_create_users" && state["open"] == json!(["0002_add_email"]), "{state}");
    assert_eq!(db(&["up"]).out.lines().next(), Some("ran  0002_add_email"));
    assert!(db(&["up"]).out.ends_with("nothing to do\n"));

    assert!(db(&["down"]).err.contains("0002_add_email.sql has nothing after -- down"));
    put(root, "0003_bad.sql", "-- up\nselect 1 from no_table;");
    for args in [&["up"][..], &["plan"]] {
        let bad = db(args);
        assert!(bad.code == 1 && bad.err.contains("0003_bad.sql: no such table: no_table"), "{}", bad.err);
    }
    put(root, "0002_add_email.sql", "-- up\nalter table users add mail text;\n");
    assert!(db(&["state"]).err.contains("0002_add_email.sql was changed after it ran here"));
}

#[test]
fn which_database_has_to_be_said() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "1.sql", "-- up\nselect 1;");
    let out = tanda(dir.path(), &["db", "up", "--url", ""]);
    assert!(out.code == 2, "{}", out.err);
    let mut ask = command(dir.path(), &["db", "up"]);
    let out = ask.env_remove("DATABASE_URL").output().unwrap();
    assert!(out.status.code() == Some(2) && String::from_utf8_lossy(&out.stderr).contains("DATABASE_URL"));
    let out = tanda(dir.path(), &["db", "up", "--url", "mysql://me:secret@host/x"]);
    assert!(out.code == 2 && !out.err.contains("secret"), "{}", out.err);
    assert_eq!(tanda(dir.path(), &["db", "sideways"]).code, 2);
    assert_eq!(tanda(dir.path(), &["check", "--url", "x", "a.tanda"]).code, 2);
}

/// Runs with `python3 tools/postgres.py cargo test`.
#[test]
fn postgres_is_only_looked_at_by_a_plan() {
    let Ok(at) = std::env::var("TANDA_TEST_POSTGRES") else { return };
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "1_only_here.sql", "-- up\ncreate table only_here (n int);\n-- down\ndrop table only_here;");
    let db = |word: &str| tanda(dir.path(), &["db", word, "--url", &at]);
    assert!(db("plan").out.contains("1 migration would run. It was not tried"));
    assert!(db("state").out.contains("open  1_only_here"));
    assert!(db("up").out.starts_with("ran  1_only_here"));
    assert!(db("down").out.starts_with("took back  1_only_here"));
}
