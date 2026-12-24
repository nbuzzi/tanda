//! What is on the disk: a short description of it to notice changes, and the few ways in which this crate changes it.
use serde::{Deserialize, Serialize};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind::*, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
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
    let (mut file, mut buf) = (File::open(path)?, vec![0; 1 << 16]);
    let mut state = xxhash_rust::xxh3::Xxh3::new();
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Ok(state.digest()),
            Ok(n) => state.update(&buf[..n]),
            Err(e) if e.kind() == Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Without following a link. None when nothing is there.
pub fn look(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

/// An ordinary file, opened, with what `look` says about it: one question to the system in the place of two. None when it is something
/// else or not there, when it cannot be opened, or when the system cannot do this: then the answer has to be found in the usual way.
#[cfg(windows)]
pub fn open_plain(path: &Path, write: bool) -> Option<(File, Metadata)> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const LINK_ITSELF: u32 = 0x0020_0000; // FILE_FLAG_OPEN_REPARSE_POINT
    const LINK_OR_SIMILAR: u32 = 0x400; // FILE_ATTRIBUTE_REPARSE_POINT, which files in the cloud have too
    let file = File::options().read(true).write(write).custom_flags(LINK_ITSELF).open(path).ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_file() && meta.file_attributes() & LINK_OR_SIMILAR == 0).then_some((file, meta))
}
/// Opening a pipe would wait for its other end, so there the first question is needed.
#[cfg(not(windows))]
pub fn open_plain(_: &Path, _: bool) -> Option<(File, Metadata)> {
    None
}

/// Nanoseconds since 1970.
pub fn time(meta: &Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

pub const TEMP: &str = ".tanda-tmp-";

/// A new name in the closest folder that is there, so that a rename to `path` stays on one disk.
pub fn temp_for(path: &Path) -> io::Result<PathBuf> {
    folder_for(path).map(|folder| temp_in(&folder))
}

pub fn temp_in(folder: &Path) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    folder.join(format!("{TEMP}{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)))
}

/// The closest folder above a path that is there. Links are not entered: one that is about to be deleted may still be in the way.
pub fn folder_for(path: &Path) -> io::Result<PathBuf> {
    let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
    above.reverse();
    let folder = above.into_iter().take_while(|p| look(p).is_ok_and(|m| m.is_some_and(|m| m.is_dir()))).last().ok_or(NotFound)?;
    Ok(folder.into())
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

/// Gives `temp` the rights of the file whose place it takes.
#[cfg(unix)]
pub fn keep_rights(like: &Path, temp: &Path) -> io::Result<()> {
    use std::os::unix::fs::{chown, MetadataExt};
    let (want, have) = (fs::metadata(like)?, fs::metadata(temp)?);
    if want.gid() != have.gid() {
        chown(temp, None, Some(want.gid()))?;
    }
    if want.uid() != have.uid() {
        // Only root can. Without it the file stays with the same group and mode, and belongs to who changed it.
        let _ = chown(temp, Some(want.uid()), None);
    }
    fs::set_permissions(temp, want.permissions())
}
#[cfg(not(unix))]
pub fn keep_rights(like: &Path, temp: &Path) -> io::Result<()> {
    let (want, have) = (fs::metadata(like)?.permissions(), fs::metadata(temp)?.permissions());
    if want == have {
        return Ok(());
    }
    fs::set_permissions(temp, want)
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

/// So many at once: the system does part of the work for each file one after the other, and more threads only wait for it.
const THREADS: usize = 8;
/// For fewer files than this, starting threads takes longer than it saves.
const MANY: usize = 16;

/// Does one step of a commit for each item, side by side when there are many. Gives the results in the order of the items, or the first
/// item that failed: of those after it, some are done and some are not.
pub fn each<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> io::Result<R> + Sync) -> Result<Vec<R>, (usize, io::Error)> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(THREADS);
    if items.len() < MANY || threads < 2 {
        return items.iter().enumerate().map(|(i, item)| trouble::step().and_then(|_| work(item)).map_err(|e| (i, e))).collect();
    }
    // Tests count the steps in this thread.
    let steps: Vec<Mutex<Option<io::Result<()>>>> = items.iter().map(|_| Mutex::new(Some(trouble::step()))).collect();
    let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let run = || {
        let mut done = vec![];
        while !stop.load(Ordering::Relaxed) {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else { break };
            let step = steps[i].lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or(Ok(()));
            let result = step.and_then(|_| work(item));
            if result.is_err() {
                stop.store(true, Ordering::Relaxed);
            }
            done.push((i, result));
        }
        done
    };
    let mut all = std::thread::scope(|scope| {
        // When the system has no thread to give, those that run do all the work.
        let others: Vec<_> = (1..threads).filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, run).ok()).collect();
        let mut all = run();
        for other in others {
            all.extend(other.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        }
        all
    });
    all.sort_unstable_by_key(|(i, _)| *i);
    all.into_iter().map(|(i, result)| result.map_err(|e| (i, e))).collect()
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
