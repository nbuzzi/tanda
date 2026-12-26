//! What is on the disk: a short description of it to notice changes, and the few ways in which this crate changes it.
use serde::{Deserialize, Serialize};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind::*, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// What was at a path at some moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Seal {
    Missing,
    Dir,
    /// A link, or something that is neither file nor folder
    Other,
    /// Without a hash the time decides. Contents that a program has seen always have one.
    File {
        len: u64,
        time: u64,
        hash: Option<u64>,
    },
}

impl Seal {
    pub fn of(path: &Path, hash: bool) -> io::Result<Seal> {
        Ok(match look(path)? {
            None => Seal::Missing,
            Some(meta) if meta.is_dir() => Seal::Dir,
            Some(meta) if !meta.is_file() => Seal::Other,
            Some(meta) => Seal::File { len: meta.len(), time: time(&meta), hash: if hash { Some(hash_file(path)?) } else { None } },
        })
    }
    pub fn text(bytes: &[u8], time: u64) -> Seal {
        Seal::File { len: bytes.len() as u64, time, hash: Some(hash(bytes)) }
    }
    /// Is this still there?
    pub fn holds(&self, path: &Path) -> io::Result<bool> {
        let Seal::File { len, hash: Some(hash), .. } = self else { return Ok(Seal::of(path, false)? == *self) };
        Ok(matches!(look(path)?, Some(meta) if meta.is_file() && meta.len() == *len) && hash_file(path)? == *hash)
    }
    /// Is this still there? Contents that the program has seen can only be checked by reading them, so those of a file of at most
    /// `limit` bytes come back with a yes, for whoever wants to show them.
    pub fn check(&self, path: &Path, limit: u64) -> io::Result<(bool, Option<Vec<u8>>)> {
        let Seal::File { len, hash: Some(hash), .. } = self else { return Ok((self.holds(path)?, None)) };
        if *len > limit {
            return Ok((self.holds(path)?, None));
        }
        if !matches!(look(path)?, Some(meta) if meta.is_file() && meta.len() == *len) {
            return Ok((false, None));
        }
        let mut bytes = Vec::with_capacity(*len as usize + 1);
        File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        let same = bytes.len() as u64 == *len && self::hash(&bytes) == *hash;
        Ok((same, same.then_some(bytes)))
    }
    pub fn is_file(&self) -> bool {
        matches!(self, Seal::File { .. })
    }
    pub fn len(&self) -> u64 {
        if let Seal::File { len, .. } = self {
            *len
        } else {
            0
        }
    }
    /// Can both describe the same contents?
    pub fn agrees(&self, other: &Seal) -> bool {
        match (self, other) {
            (Seal::File { len: a, hash: Some(x), .. }, Seal::File { len: b, hash: Some(y), .. }) => (a, x) == (b, y),
            (Seal::File { len: a, time: x, .. }, Seal::File { len: b, time: y, .. }) => (a, x) == (b, y),
            _ => self == other,
        }
    }
}

pub fn hash(bytes: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(bytes)
}

fn hash_file(path: &Path) -> io::Result<u64> {
    const PART: usize = 1 << 16;
    // Room for one part, which is not filled with zeros first: most files are much smaller than it.
    let (file, mut part) = (File::open(path)?, Vec::with_capacity(PART));
    let mut state = xxhash_rust::xxh3::Xxh3::new();
    loop {
        part.clear();
        (&file).take(PART as u64).read_to_end(&mut part)?;
        state.update(&part);
        if part.len() < PART {
            return Ok(state.digest());
        }
    }
}

/// Without following a link. None when nothing is there.
pub fn look(path: &Path) -> io::Result<Option<Metadata>> {
    looked(fs::symlink_metadata(path))
}

/// What a look without following a link says.
pub fn looked(seen: io::Result<Metadata>) -> io::Result<Option<Metadata>> {
    match seen {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Nanoseconds since 1970.
pub fn time(meta: &Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

pub const TEMP: &str = ".tanda-tmp-";

/// A new name in the closest folder that is there, so that a rename to `path` stays on one disk. Links are not entered: one that is
/// about to be deleted may still be in the way.
pub fn temp_for(path: &Path) -> io::Result<PathBuf> {
    Ok(temp_in(temp_folder(path)?))
}

/// The folder of `temp_for`. It is the same one for all paths with the same folder.
pub fn temp_folder(path: &Path) -> io::Result<&Path> {
    let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
    above.reverse();
    Ok(above.into_iter().take_while(|p| look(p).is_ok_and(|m| m.is_some_and(|m| m.is_dir()))).last().ok_or(NotFound)?)
}

/// A new name in this folder.
pub fn temp_in(folder: &Path) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    // Asking the system for it costs a call each time.
    static PROCESS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let process = PROCESS.get_or_init(std::process::id);
    folder.join(format!("{TEMP}{process}-{}", COUNT.fetch_add(1, Ordering::Relaxed)))
}

/// Writes a file that must not be there yet. A private one is for nobody else until it gets the rights of the file it replaces.
pub fn create(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private; // the folder decides
    options.open(path)?.write_all(bytes)
}

/// A second name for the same file, or a copy with the same time where that is not possible.
pub fn link_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to).or_else(|_| copy(from, to))
}

/// Copies contents, rights and time.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if look(to)?.is_some() {
        return Err(AlreadyExists.into());
    }
    let modified = fs::metadata(from)?.modified()?;
    fs::copy(from, to)?;
    set_time(to, modified)
}

/// Moves a file or link, also to another disk.
pub fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() == CrossesDevices && look(from)?.is_some_and(|m| m.is_file()) => {
            copy(from, to)?;
            fs::remove_file(from)
        }
        done => done,
    }
}

fn set_time(path: &Path, time: SystemTime) -> io::Result<()> {
    let mut options = File::options();
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::access_mode(&mut options, 0x100); // FILE_WRITE_ATTRIBUTES, also for read-only files
    #[cfg(not(windows))]
    options.read(true);
    options.open(path)?.set_modified(time)
}

/// Programs such as make and cargo only see a restored file as changed when it is newer than what they built.
pub fn touch(path: &Path) -> io::Result<()> {
    set_time(path, SystemTime::now())
}

/// Gives `temp` the rights of the file whose place it takes. Where it had to look at `temp` for that, it says when `temp` was written:
/// new rights do not change that time.
#[cfg(unix)]
pub fn keep_rights(like: &Path, temp: &Path) -> io::Result<Option<u64>> {
    use std::os::unix::fs::{chown, MetadataExt};
    let (want, have) = (fs::metadata(like)?, fs::metadata(temp)?);
    if want.gid() != have.gid() {
        chown(temp, None, Some(want.gid()))?;
    }
    if want.uid() != have.uid() {
        // Only root can. Without it the file stays with the same group and mode, and belongs to who changed it.
        let _ = chown(temp, Some(want.uid()), None);
    }
    fs::set_permissions(temp, want.permissions())?;
    Ok(Some(time(&have)))
}
#[cfg(not(unix))]
pub fn keep_rights(like: &Path, temp: &Path) -> io::Result<Option<u64>> {
    fs::set_permissions(temp, fs::metadata(like)?.permissions())?;
    Ok(None)
}

/// Removes a link or file, also one that is a link to a folder on Windows.
pub fn remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
        .or_else(|e| if cfg!(windows) && look(path)?.is_some_and(|m| m.is_symlink()) { fs::remove_dir(path) } else { Err(e) })
}

/// The folder of this path is where it seems to be, and no link leads somewhere else. A folder that is not there yet is made by us.
pub fn in_place(path: &Path) -> io::Result<bool> {
    let Some(folder) = path.ancestors().skip(1).find(|p| look(p).is_ok_and(|m| m.is_some())) else { return Ok(true) };
    Ok(crate::paths::key(&dunce::canonicalize(folder)?) == crate::paths::key(folder))
}

/// Tests make the n-th change of the disk fail.
#[cfg(test)]
pub mod trouble {
    use std::cell::Cell;
    thread_local!(pub static LEFT: Cell<Option<usize>> = const { Cell::new(None) });
    pub fn step() -> std::io::Result<()> {
        match LEFT.get() {
            Some(0) => {
                LEFT.set(None);
                Err(std::io::Error::other("made to fail"))
            }
            left => {
                LEFT.set(left.map(|n| n - 1));
                Ok(())
            }
        }
    }
}
#[cfg(not(test))]
pub mod trouble {
    #[inline]
    pub fn step() -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_the_hash_of_its_bytes_at_every_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        for len in [0, 1, (1 << 16) - 1, 1 << 16, (1 << 16) + 1, 3 << 16, (3 << 16) + 7] {
            let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            fs::write(&path, &bytes).unwrap();
            assert_eq!(hash_file(&path).unwrap(), hash(&bytes), "{len}");
            assert_eq!(Seal::of(&path, true).unwrap(), Seal::text(&bytes, time(&fs::metadata(&path).unwrap())), "{len}");
        }
    }

    #[test]
    fn a_check_gives_what_it_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        fs::write(&path, "seen").unwrap();
        let seal = Seal::of(&path, true).unwrap();
        assert_eq!(seal.check(&path, 4).unwrap(), (true, Some(b"seen".to_vec())));
        // Too long to be given back, and known only by its time: both are only compared.
        assert_eq!(seal.check(&path, 3).unwrap(), (true, None));
        assert_eq!(Seal::of(&path, false).unwrap().check(&path, 4).unwrap(), (true, None));
        for (seal, there) in [(Seal::Missing, false), (Seal::Dir, false), (Seal::Other, false)] {
            assert_eq!(seal.check(&path, 4).unwrap(), (there, None));
        }
        // The same length, another length, and nothing.
        for other in ["sEen", "seen and more", ""] {
            fs::write(&path, other).unwrap();
            assert_eq!((seal.check(&path, 4).unwrap(), seal.check(&path, 3).unwrap()), ((false, None), (false, None)), "{other}");
        }
        fs::remove_file(&path).unwrap();
        assert_eq!(seal.check(&path, 4).unwrap(), (false, None));
        assert_eq!(Seal::Missing.check(&path, 4).unwrap(), (true, None));
        fs::create_dir(&path).unwrap();
        assert_eq!((seal.check(&path, 4).unwrap(), Seal::Dir.check(&path, 4).unwrap()), ((false, None), (true, None)));
    }
}
