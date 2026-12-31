//! The file of `session_file`: the sessions of a server, so that a restart signs nobody out. docs/decisions/063-sessions-that-stay.md
//! has the reasons.
//!
//! It is a list of what happened, one change in each line, so that a sign-in adds a line and does not write all of them. It is written
//! anew when it is opened and when most of its lines are old. It has the hash of each token and never the token, so who can read it cannot
//! sign in with it. Beside it are `.lock`, which one program at a time holds, and for a moment `.new`.
use crate::disk;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::value::{Key, Map};
use tanda_core::{Error, Value};
use tanda_secure::{Change, Sessions, LONGEST};

/// The first line. A file without it is somebody else's, and is not written over.
const HEAD: &str = "tanda sessions 1";
/// A line of ours is far shorter: a session keeps 4096 bytes.
const LINE: u64 = 256 << 10;
/// So many lines are added before all are written anew, and then only when more than half of the lines are old.
const ADDED: usize = 1000;
/// So long one waits for the program that has the file, which may be ending.
const PATIENCE: Duration = Duration::from_secs(5);

type All = Sessions<Arc<Map>>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Line {
    /// Began: the hash of the token, the data, and when it began and was used, and after how long without use it ends
    B { s: String, d: Vec<(String, String)>, b: u64, u: u64, i: u64 },
    /// Used
    U { s: String, u: u64 },
    /// Ended
    E { s: String },
}

pub(crate) struct Keep {
    pub path: PathBuf,
    /// As messages name it
    shown: String,
    /// Where new lines go. None after a write that failed: then the file is written anew, so that no half line stays in the middle.
    pub(crate) file: Option<File>,
    added: usize,
    _lock: File,
}

/// The names that the file of sessions takes: its own and those beside it
pub(crate) const ENDS: [&str; 3] = ["", ".lock", ".new"];

pub(crate) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    PathBuf::from(name)
}

/// New files of ours are for this account only, where the system knows accounts.
fn private(options: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

/// Nothing is there, or a file. A link or a pipe in its place could lead anywhere.
fn plain(path: &Path) -> io::Result<bool> {
    match disk::look(path)? {
        None => Ok(false),
        Some(meta) if meta.is_file() => Ok(true),
        Some(_) => Err(io::Error::other("it is no plain file")),
    }
}

/// Takes away what a program left that was stopped while it wrote a new file, also before the disk had the text, which then is zeros.
/// Somebody else may have a file with this name, and that one stays.
fn leftover(new: &Path) -> io::Result<()> {
    let Some(meta) = disk::look(new)? else { return Ok(()) };
    if meta.is_file() {
        let mut start = Vec::new();
        File::open(new)?.take(HEAD.len() as u64).read_to_end(&mut start)?;
        if !start.iter().zip(HEAD.bytes()).all(|(&there, ours)| there == ours || there == 0) {
            let name = new.file_name().unwrap_or_default().to_string_lossy();
            return Err(io::Error::other(format!("{name} is not a file of sessions, so it is not removed")));
        }
    }
    fs::remove_file(new)
}

fn hex(key: &[u8; 32]) -> String {
    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    let mut key = [0; 32];
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(key)
}

fn pairs(data: &Map) -> Vec<(String, String)> {
    let text = |value: &Value| if let Value::Str(text) = value { text.to_string() } else { String::new() };
    data.iter().map(|(key, value)| (text(&key.0), text(value))).collect()
}

fn began(key: &[u8; 32], data: &Map, born: u64, used: u64, idle: u64) -> Line {
    Line::B { s: hex(key), d: pairs(data), b: born, u: used, i: idle }
}

fn put(out: &mut impl Write, line: &Line) -> io::Result<()> {
    serde_json::to_writer(&mut *out, line)?;
    out.write_all(b"\n")
}

/// Does what a line says. None when it is not one of ours.
fn replay(all: &mut All, line: &[u8], most_data: usize) -> Option<()> {
    match serde_json::from_slice(line).ok()? {
        Line::B { s, d, b, u, i } => {
            if !(1..=LONGEST).contains(&i) || d.iter().map(|(key, value)| key.len() + value.len()).sum::<usize>() > most_data {
                return None;
            }
            let data: Map = d.into_iter().map(|(key, value)| (Key(Value::str(key)), Value::str(value))).collect();
            all.restore(unhex(&s)?, Arc::new(data), b, u, i);
        }
        Line::U { s, u } => all.restore_used(&unhex(&s)?, u),
        Line::E { s } => all.restore_ended(&unhex(&s)?),
    }
    Some(())
}

/// The sessions of a file that are not over. A last line without its end is of a program that was stopped while it wrote, and is left out.
fn read(path: &Path, shown: &str, now: u64, most_data: usize) -> Result<All, Error> {
    let mut all = All::default();
    let io = |e: io::Error| failure(shown, &e);
    if !plain(path).map_err(io)? {
        return Ok(all);
    }
    let mut from = BufReader::new(File::open(path).map_err(io)?);
    let mut line = Vec::new();
    for number in 1.. {
        line.clear();
        (&mut from).take(LINE).read_until(b'\n', &mut line).map_err(io)?;
        let whole = line.last() == Some(&b'\n');
        line.truncate(line.len() - usize::from(whole));
        if number == 1 {
            if line.is_empty() && !whole {
                break;
            }
            if line != HEAD.as_bytes() || !whole {
                return Err(Error::new("R004", format!("{shown} is not a file of sessions, so nothing is written into it")));
            }
            continue;
        }
        if !whole && (line.len() as u64) < LINE {
            break;
        }
        if !whole || replay(&mut all, &line, most_data).is_none() {
            let msg = format!("{shown} is damaged in line {number}: delete it, and everybody signs in again");
            return Err(Error::new("R004", msg));
        }
        // A file that grew for long has more ends than sessions.
        if all.len() > 200_000 {
            all.trim(now);
        }
    }
    all.trim(now);
    Ok(all)
}

fn failure(shown: &str, e: &io::Error) -> Error {
    Error::new("R010", format!("cannot keep the sessions in {shown}: {e}"))
}

impl Keep {
    /// Takes the file for this program, reads it and writes it anew. `going` is asked while another program has it.
    pub fn open(
        path: PathBuf,
        shown: String,
        now: u64,
        most_data: usize,
        going: impl Fn() -> Result<(), Error>,
    ) -> Result<(Keep, All), Error> {
        let io = |e: io::Error| failure(&shown, &e);
        let lock_path = beside(&path, ".lock");
        plain(&lock_path).map_err(io)?;
        let lock = private(File::options().write(true).create(true).truncate(false)).open(&lock_path).map_err(io)?;
        let end = Instant::now() + PATIENCE;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(e)) => return Err(io(e)),
                Err(TryLockError::WouldBlock) if Instant::now() < end => {
                    going()?;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(Error::new("R010", format!("another program keeps its sessions in {shown}")));
                }
            }
        }
        let mut all = read(&path, &shown, now, most_data)?;
        let mut keep = Keep { path, shown, file: None, added: 0, _lock: lock };
        keep.anew(&mut all).map_err(|e| failure(&keep.shown, &e))?;
        Ok((keep, all))
    }

    /// Writes all sessions into a new file and puts it in the place of the old one, which stays whole until then.
    fn anew(&mut self, all: &mut All) -> io::Result<()> {
        self.file = None;
        let new = beside(&self.path, ".new");
        leftover(&new)?;
        let mut out = BufWriter::new(private(File::options().write(true).create_new(true)).open(&new)?);
        writeln!(out, "{HEAD}")?;
        for (key, data, born, used, idle) in all.each() {
            put(&mut out, &began(&key, data, born, used, idle))?;
        }
        let file = out.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.sync_all()?;
        disk::patient(|| fs::rename(&new, &self.path))?;
        // Or the old file could be back after a loss of power, without what was added to this one since.
        if let Some(folder) = self.path.parent() {
            disk::settle_folder(folder);
        }
        (self.file, self.added) = (Some(file), 0);
        Ok(())
    }

    /// Adds what happened. `all` is how it is now.
    pub fn add(&mut self, all: &mut All, changes: Vec<Change<Arc<Map>>>) -> Result<(), Error> {
        let count = changes.len();
        let wrote = match &mut self.file {
            Some(file) => {
                let mut out = Vec::new();
                // A sign-in and a sign-out have to be there also when the computer loses its power. When one was last used need not.
                let mut must = false;
                for change in &changes {
                    let line = match change {
                        Change::Began { key, data, born, used, idle } => began(key, data, *born, *used, *idle),
                        Change::Used { key, used } => Line::U { s: hex(key), u: *used },
                        Change::Ended { key } => Line::E { s: hex(key) },
                    };
                    must |= !matches!(change, Change::Used { .. });
                    put(&mut out, &line).map_err(|e| failure(&self.shown, &e))?;
                }
                file.write_all(&out).and_then(|()| if must { file.sync_data() } else { Ok(()) })
            }
            None => self.anew(all),
        };
        if let Err(e) = wrote {
            self.file = None;
            return Err(failure(&self.shown, &e));
        }
        self.added += count;
        if self.added > ADDED && self.added > all.len() {
            // What was added is in the old file, so nothing is lost when this fails. The next change tries again.
            let _ = self.anew(all);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn open(path: &Path, now: u64) -> Result<(Keep, All), Error> {
        Keep::open(path.to_path_buf(), "s".into(), now, 4096, || Ok(())).map(|(keep, mut all)| {
            all.record();
            (keep, all)
        })
    }

    fn refused(path: &Path) -> String {
        open(path, NOW).err().expect("refused").msg
    }

    fn data(user: &str) -> Arc<Map> {
        Arc::new([(Key(Value::str("user")), Value::str(user))].into_iter().collect())
    }

    fn start(keep: &mut Keep, all: &mut All, user: &str, idle: u64, now: u64) -> String {
        let token = all.start(None, data(user), idle, now).unwrap();
        let changes = all.changes();
        keep.add(all, changes).unwrap();
        token
    }

    fn end(keep: &mut Keep, all: &mut All, token: &str) {
        all.end(token);
        let changes = all.changes();
        keep.add(all, changes).unwrap();
    }

    fn user(all: &mut All, token: &str, now: u64) -> Option<String> {
        all.get(token, now).map(|data| pairs(&data).remove(0).1)
    }

    fn file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions");
        (dir, path)
    }

    #[test]
    fn what_began_stays_and_what_ended_does_not() {
        let (_dir, path) = file();
        let (mut keep, mut all) = open(&path, NOW).unwrap();
        let ana = start(&mut keep, &mut all, "ana \"q\"\nB", 100, NOW);
        let eva = start(&mut keep, &mut all, "eva", 100, NOW);
        end(&mut keep, &mut all, &eva);
        drop(keep);
        let written = fs::read_to_string(&path).unwrap();
        assert!(!written.contains(&ana) && !written.contains(&eva), "a token is in the file: {written}");
        let (_keep, mut all) = open(&path, NOW + 1).unwrap();
        assert_eq!(user(&mut all, &ana, NOW + 1).as_deref(), Some("ana \"q\"\nB"));
        assert_eq!(user(&mut all, &eva, NOW + 1), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for name in [path.clone(), beside(&path, ".lock")] {
                assert_eq!(fs::metadata(&name).unwrap().permissions().mode() & 0o777, 0o600, "{}", name.display());
            }
        }
    }

    #[test]
    fn a_session_is_over_after_a_restart_no_later_than_without_one() {
        let (_dir, path) = file();
        let (mut keep, mut all) = open(&path, NOW).unwrap();
        let used = start(&mut keep, &mut all, "ana", 1000, NOW);
        let idle = start(&mut keep, &mut all, "eva", 1000, NOW);
        assert!(all.get(&used, NOW + 900).is_some());
        let changes = all.changes();
        keep.add(&mut all, changes).unwrap();
        drop(keep);
        let (keep, mut all) = open(&path, NOW + 1000).unwrap();
        assert_eq!((user(&mut all, &used, NOW + 1000).as_deref(), user(&mut all, &idle, NOW + 1000)), (Some("ana"), None));
        drop(keep);
        // Also the longest time of a session counts from its begin, and not from the restart.
        let (_keep, mut all) = open(&path, NOW + LONGEST).unwrap();
        assert_eq!(user(&mut all, &used, NOW + LONGEST), None);
    }

    #[test]
    fn a_line_that_was_cut_is_left_out_and_damage_is_said() {
        let (_dir, path) = file();
        let (mut keep, mut all) = open(&path, NOW).unwrap();
        let ana = start(&mut keep, &mut all, "ana", 100, NOW);
        drop(keep);
        let whole = fs::read(&path).unwrap();
        fs::write(&path, [&whole[..], b"{\"E\":{\"s\":\"12"].concat()).unwrap();
        let (keep, mut all) = open(&path, NOW).unwrap();
        assert!(user(&mut all, &ana, NOW).is_some());
        drop(keep);
        assert_eq!(fs::read(&path).unwrap(), whole, "written anew without the half line");

        let long = format!("{{\"E\":{{\"s\":\"{}\"}}}}\n", "a".repeat(LINE as usize));
        let bad: [&[u8]; 7] = [
            b"nonsense\n",
            b"\n",
            b"\xff\xfe\n",
            b"{\"E\":{\"s\":\"zz\"}}\n",
            b"{\"E\":{\"s\":\"\",\"more\":1}}\n",
            b"{\"B\":{\"s\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"d\":[],\"b\":1,\"u\":1,\"i\":0}}\n",
            long.as_bytes(),
        ];
        for line in bad {
            let text = [&whole[..], line].concat();
            fs::write(&path, &text).unwrap();
            assert!(refused(&path).contains("is damaged in line 3"), "{}", refused(&path));
            assert_eq!(fs::read(&path).unwrap(), text, "what is damaged stays for who looks at it");
        }
    }

    #[test]
    fn a_file_of_somebody_else_is_not_written_over() {
        let (_dir, path) = file();
        for text in ["print(1)\n", "tanda sessions 1", "tanda sessions 2\n", "\n"] {
            fs::write(&path, text).unwrap();
            assert!(refused(&path).contains("is not a file of sessions"), "{text:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        fs::write(&path, "").unwrap();
        assert!(open(&path, NOW).is_ok());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(refused(&path).contains("no plain file"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_beside_the_file_is_not_followed() {
        let (dir, path) = file();
        let other = dir.path().join("other");
        fs::write(&other, "mine").unwrap();
        std::os::unix::fs::symlink(&other, beside(&path, ".lock")).unwrap();
        assert!(refused(&path).contains("no plain file"));
        fs::remove_file(beside(&path, ".lock")).unwrap();
        std::os::unix::fs::symlink(&other, beside(&path, ".new")).unwrap();
        let (_keep, _) = open(&path, NOW).unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "mine");
    }

    #[test]
    fn a_file_beside_it_that_is_not_ours_is_not_removed() {
        let (_dir, path) = file();
        let new = beside(&path, ".new");
        for text in ["mine\n", "tanda sessions 2\n", "tandem"] {
            fs::write(&new, text).unwrap();
            assert!(refused(&path).contains("is not a file of sessions"), "{text:?}");
            assert_eq!(fs::read_to_string(&new).unwrap(), text);
        }
        // What a program left behind that was stopped while it wrote, also before the disk had the text
        for text in ["", "tanda ses", "tanda sessions 1\n{\"E\"", "\0\0\0\0"] {
            fs::write(&new, text).unwrap();
            drop(open(&path, NOW).unwrap());
            assert!(!new.exists(), "{text:?}");
        }
    }

    #[test]
    fn one_program_at_a_time_has_the_file() {
        let (_dir, path) = file();
        let (_keep, _) = open(&path, NOW).unwrap();
        let stopped = Keep::open(path.clone(), "s".into(), NOW, 4096, || Err(Error::new("R009", "stopped")));
        assert_eq!(stopped.err().expect("locked").code, "R009");
    }

    #[test]
    fn old_lines_do_not_pile_up() {
        let (_dir, path) = file();
        let (mut keep, mut all) = open(&path, NOW).unwrap();
        let stays = start(&mut keep, &mut all, "ana", 100_000, NOW);
        for _ in 0..3 * ADDED {
            let token = start(&mut keep, &mut all, "eva", 100_000, NOW);
            end(&mut keep, &mut all, &token);
        }
        let lines = fs::read_to_string(&path).unwrap().lines().count();
        assert!(lines <= ADDED + 3, "{lines} lines");
        drop(keep);
        let (_keep, mut all) = open(&path, NOW).unwrap();
        assert_eq!((all.len(), user(&mut all, &stays, NOW).as_deref()), (1, Some("ana")));
    }
}
