//! `tanda db`: migrations for people. docs/decisions/041-migrations.md says why they are like this.
//!
//! Whoever types this command allows by that what it does, so nothing here asks for `--allow` options.
use crate::args::{Ask, Migrate, Settings};
use crate::{show, Stop};
use std::path::{Path, PathBuf};
use tanda_core::Error;
use tanda_db::{number, Address, Database, Migration};

fn stop(e: Error) -> Stop {
    Stop(1, e.msg)
}

/// The files with SQL in the folder. When it is not there, there are none.
fn paths(folder: &Path) -> Result<Vec<(String, PathBuf)>, Stop> {
    let at = |path: &Path, e: std::io::Error| Stop(1, format!("{}: {e}", path.display()));
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(at(folder, e)),
    };
    let mut files = vec![];
    for entry in entries {
        let path = entry.map_err(|e| at(folder, e))?.path();
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if name.ends_with(".sql") && path.is_file() {
            files.push((name, path));
        }
    }
    files.sort();
    Ok(files)
}

fn files(folder: &Path) -> Result<Vec<Migration>, Stop> {
    let read = |(name, path): (String, PathBuf)| {
        let text = std::fs::read_to_string(&path).map_err(|e| Stop(1, format!("{}: {e}", path.display())))?;
        Ok((name, text))
    };
    let files = paths(folder)?.into_iter().map(read).collect::<Result<Vec<_>, Stop>>()?;
    Migration::all(files).map_err(stop)
}

/// The next file, with what belongs into it
fn new(folder: &Path, words: &str) -> Result<PathBuf, Stop> {
    let next = paths(folder)?.iter().filter_map(|(name, _)| number(name)).max().unwrap_or(0) + 1;
    let name: String = words.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let name: Vec<&str> = name.split('_').filter(|part| !part.is_empty()).collect();
    if name.is_empty() {
        return Err(Stop(2, "tanda db new needs a name, such as: tanda db new add_email".into()));
    }
    std::fs::create_dir_all(folder).map_err(|e| Stop(1, format!("{}: {e}", folder.display())))?;
    let path = folder.join(format!("{next:04}_{}.sql", name.join("_")));
    let text = "-- up\n\n\n-- down\n\n";
    std::fs::write(&path, text).map_err(|e| Stop(1, format!("{}: {e}", path.display())))?;
    Ok(path)
}

/// The database, and how messages call it. `copy` is for whoever only looks: a file is not made and not changed.
fn open(url: &str, copy: bool) -> Result<(Database, String), Stop> {
    let going = || Ok(());
    if url.starts_with("postgres://") || url.starts_with("postgresql://") {
        let address = Address::parse(url).map_err(stop)?;
        let shown = address.shown();
        let roots = match &address.roots {
            Some(file) => Some(std::fs::read(file).map_err(|e| Stop(1, format!("{file}: {e}")))?),
            None => None,
        };
        let db = Database::postgres(address, roots, copy, &going).map_err(|e| Stop(1, format!("{shown}: {}", e.msg)))?;
        return Ok((db, shown));
    }
    let path = url.strip_prefix("sqlite://").or_else(|| url.strip_prefix("sqlite:")).unwrap_or(url);
    if path.contains("://") {
        // It may have a password in it.
        return Err(Stop(2, "the database is postgres://... or the path of a file for SQLite".into()));
    }
    let db = if copy { Database::sqlite_copy(Path::new(path).exists().then_some(path)) } else { Database::sqlite(path) };
    Ok((db.map_err(|e| Stop(1, format!("{path}: {}", e.msg)))?, path.to_string()))
}

fn count(n: usize) -> String {
    format!("{n} migration{}", if n == 1 { "" } else { "s" })
}

pub fn main(ask: &Migrate, set: &Settings) -> Result<i32, Stop> {
    let folder = set.root.join(&ask.folder);
    if let Ask::New(name) = &ask.what {
        show(&format!(
            "{}: write the SQL after -- up, and after -- down what takes it back",
            new(&folder, name)?.strip_prefix(&set.root).unwrap_or(&folder).display()
        ));
        return Ok(0);
    }
    let all = files(&folder)?;
    if all.is_empty() && !folder.is_dir() {
        return Err(Stop(1, format!("the folder {} is not there: tanda db new NAME makes the first migration", ask.folder.display())));
    }
    let url = ask.url.clone().or_else(|| std::env::var("DATABASE_URL").ok()).filter(|url| !url.is_empty());
    let url = url.ok_or_else(|| Stop(2, "which database? Give --url postgres://... or --url shop.db, or set DATABASE_URL".into()))?;
    let going = || Ok(());
    let looks = matches!(ask.what, Ask::State) || set.plan;
    let (db, name) = open(&url, looks)?;
    let state = db.state(&all, &going).map_err(stop)?;
    match &ask.what {
        Ask::State => {
            if set.json {
                let done: Vec<_> = state.done.iter().map(|(name, ran)| serde_json::json!({"name": name, "ran": ran})).collect();
                let open: Vec<_> = state.open.iter().map(|i| &all[*i].name).collect();
                show(&serde_json::json!({"database": name, "done": done, "open": open}).to_string());
                return Ok(0);
            }
            for (name, ran) in &state.done {
                let gone = if all.iter().any(|m| m.name == *name) { "" } else { "  (the file is not there)" };
                show(&format!("done  {name}  {ran}{gone}"));
            }
            for i in &state.open {
                show(&format!("open  {}", all[*i].name));
            }
            show(&format!("{name}: {} done, {} open", state.done.len(), state.open.len()));
        }
        Ask::Up(most) if set.plan => {
            let open: Vec<&Migration> = state.open.iter().take(*most).map(|i| &all[*i]).collect();
            for m in &open {
                show(&format!("-- {}.sql{}\n{}\n", m.name, if m.without_transaction { ", without transaction" } else { "" }, m.up));
            }
            if open.is_empty() {
                show(&format!("{name}: nothing to do"));
            } else if db.kind() == tanda_db::Kind::Sqlite {
                db.migrate(&all, *most, &going, &mut |_| {}).map_err(stop)?;
                show(&format!("{name}: {} would run, and it works on a copy", count(open.len())));
            } else {
                show(&format!("{name}: {} would run. It was not tried, because that would lock tables", count(open.len())));
            }
        }
        Ask::Down(most) if set.plan => {
            let back = db.way_back(&all, *most, &going).map_err(stop)?;
            for m in &back {
                show(&format!("-- {}.sql, down\n{}\n", m.name, m.down.as_deref().unwrap_or("")));
            }
            show(&format!("{name}: {} would be taken back", count(back.len())));
        }
        Ask::Up(most) => {
            let mut done = 0;
            let ended = db.migrate(&all, *most, &going, &mut |m| {
                done += 1;
                show(&format!("ran  {}", m.name));
            });
            // Those before the one that failed have run, and stay.
            ended.map_err(stop)?;
            show(&if done == 0 { format!("{name}: nothing to do") } else { format!("{name}: {} ran", count(done)) });
        }
        Ask::Down(most) => {
            let mut done = 0;
            let ended = db.back(&all, *most, &going, &mut |m| {
                done += 1;
                show(&format!("took back  {}", m.name));
            });
            ended.map_err(stop)?;
            show(&if done == 0 { format!("{name}: nothing to take back") } else { format!("{name}: {} taken back", count(done)) });
        }
        Ask::New(_) => {}
    }
    Ok(0)
}
