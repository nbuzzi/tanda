//! What is on the disk: a short description of it to notice changes, and the few ways in which this crate changes it.
use serde::{Deserialize, Serialize};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind::*, Read, Seek, Write};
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
    /// Is this a copy of it? Without a hash its time may be up to 2 seconds away, because some disks round it.
    pub fn is_copied(&self, path: &Path) -> io::Result<bool> {
        match (self, Seal::of(path, false)?) {
            (Seal::File { len, time, hash: None }, Seal::File { len: now, time: other, .. }) => {
                Ok(*len == now && time.abs_diff(other) <= 2_000_000_000)
            }
            _ => self.holds(path),
        }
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

/// Does this file begin as what a system loads as a library? One that cannot be read may be anything.
pub fn is_library(path: &Path) -> bool {
    let look = || -> io::Result<bool> {
        let mut file = File::open(path)?;
        let mut head = vec![];
        (&file).take(0x40).read_to_end(&mut head)?;
        // Windows has the place of its header there, and a text can begin with the same two letters.
        if let (true, Some(at)) = (head.starts_with(b"MZ"), head.get(0x3C..0x40)) {
            let mut mark = vec![];
            file.seek(io::SeekFrom::Start(at.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b))))?;
            file.take(4).read_to_end(&mut mark)?;
            return Ok(mark == b"PE\0\0");
        }
        // Linux, and the kinds of macOS
        const OTHERS: [&[u8]; 5] =
            [b"\x7fELF", &[0xCF, 0xFA, 0xED, 0xFE], &[0xCE, 0xFA, 0xED, 0xFE], &[0xCA, 0xFE, 0xBA, 0xBE], &[0xCA, 0xFE, 0xBA, 0xBF]];
        Ok(OTHERS.iter().any(|mark| head.starts_with(mark)))
    };
    look().unwrap_or(true)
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
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
    above.reverse();
    let folder = above.into_iter().take_while(|p| look(p).is_ok_and(|m| m.is_some_and(|m| m.is_dir()))).last().ok_or(NotFound)?;
    loop {
        let temp = folder.join(format!("{TEMP}{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        // One that a crash left may have the same name: in a container each run can get the same process number.
        if look(&temp)?.is_none() {
            return Ok(temp);
        }
    }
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

/// Waits until the disk has the contents of this file, so that not even a power cut leaves a part of them.
pub fn settle(path: &Path) -> io::Result<()> {
    // Windows wants the right to write for this. Without it, the file is one that cannot be changed.
    let mut options = File::options();
    options.read(true).write(cfg!(windows));
    // A pipe that somebody has put there does not hold us up.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    match options.open(path) {
        Err(e) if cfg!(windows) && e.kind() == PermissionDenied => Ok(()),
        file => file.and_then(|file| if file.metadata()?.is_file() { file.sync_all() } else { Ok(()) }),
    }
}

/// The same for the names in a folder. The disks of Windows keep these in order by themselves, and some others cannot do it.
pub fn settle_folder(path: &Path) {
    if cfg!(unix) {
        let _ = File::open(path).and_then(|folder| folder.sync_all());
    }
}

/// A second name for the same file, or a copy with the same time where that is not possible.
pub fn link_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    if trouble::other_disk() {
        return copy(from, to);
    }
    fs::hard_link(from, to).or_else(|_| copy(from, to))
}

/// Copies contents, rights and time.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if look(to)?.is_some() {
        return Err(AlreadyExists.into());
    }
    let modified = fs::metadata(from)?.modified()?;
    fs::copy(from, to)?;
    set_time(
        to,
        if trouble::other_disk() {
            UNIX_EPOCH + std::time::Duration::from_secs(time(&fs::metadata(from)?) / 2_000_000_000 * 2)
        } else {
            modified
        },
    )
}

/// Moves a file or link, also to another disk.
pub fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    let moved = if trouble::other_disk() { Err(CrossesDevices.into()) } else { fs::rename(from, to) };
    match moved {
        Err(e) if e.kind() == CrossesDevices && look(from)?.is_some_and(|m| m.is_file()) => {
            copy(from, to)?;
            settle(to)?;
            if let Some(folder) = to.parent() {
                settle_folder(folder);
            }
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
    fs::set_permissions(temp, fs::metadata(like)?.permissions())
}

/// The rights of a folder, as a number for the journal. On Windows the folder above decides.
#[cfg(unix)]
pub fn rights(folder: &Path) -> Option<u32> {
    fs::metadata(folder).ok().map(|meta| std::os::unix::fs::MetadataExt::mode(&meta) & 0o7777)
}
#[cfg(not(unix))]
pub fn rights(_: &Path) -> Option<u32> {
    None
}
#[cfg(unix)]
pub fn set_rights(folder: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(mode))
}
#[cfg(not(unix))]
pub fn set_rights(_: &Path, _: u32) -> io::Result<()> {
    Ok(())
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

/// Tests make the n-th change of the disk fail, or do something else right before it.
#[cfg(test)]
pub mod trouble {
    use std::cell::Cell;
    thread_local!(pub static LEFT: Cell<Option<usize>> = const { Cell::new(None) });
    thread_local!(pub static BEFORE: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) });
    thread_local!(pub static OTHER_DISK: Cell<bool> = const { Cell::new(false) });
    /// Backups are copies, on a disk that knows only every second second.
    pub fn other_disk() -> bool {
        OTHER_DISK.get()
    }
    /// A place where the process may end or somebody else may do something, but nothing fails.
    pub fn point() {
        BEFORE.with_borrow_mut(|before| before.iter_mut().for_each(|f| f()));
    }
    pub fn step() -> std::io::Result<()> {
        point();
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
    pub fn point() {}
    #[inline]
    pub fn other_disk() -> bool {
        false
    }
    #[inline]
    pub fn step() -> std::io::Result<()> {
        Ok(())
    }
}
