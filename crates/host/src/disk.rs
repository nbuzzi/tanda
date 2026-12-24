//! What is on the disk: a short description of it to notice changes, and the few ways in which this crate changes it.
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind::*, Read, Seek, Write};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What was at a path at some moment.
///
/// The length and time of a file never decide alone, because other contents can have the same. In the journal all files have a hash. Only
/// one that could not be read has none, and then nobody can say later whether something is the same.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Seal {
    Missing,
    Dir,
    /// A link, by the hash of where it leads
    Link(u64),
    /// Neither file, folder nor link
    Other,
    File {
        len: u64,
        hash: Option<u64>,
        /// Only for this process, and for as long as nobody changes the file, not even its name
        #[serde(skip)]
        id: Option<Id>,
    },
}

impl Seal {
    /// Without `hash` a file is only read when its `Id` cannot be trusted.
    pub fn of(path: &Path, hash: bool) -> io::Result<Seal> {
        Ok(match look(path)? {
            None => Seal::Missing,
            Some(meta) if meta.is_dir() => Seal::Dir,
            Some(meta) if meta.is_symlink() => Seal::Link(hash_link(path)?),
            Some(meta) if !meta.is_file() => Seal::Other,
            Some(meta) => {
                // Before the contents are read, so that a change meanwhile makes it another one.
                let id = id_at(path, &meta);
                let hash = match hash || !id.is_some_and(|id| id.is_sure()) {
                    false => None,
                    true => match hash_file(path) {
                        Err(e) if e.kind() == PermissionDenied => None,
                        hash => Some(hash?),
                    },
                };
                Seal::File { len: meta.len(), hash, id }
            }
        })
    }
    pub fn text(bytes: &[u8], id: Option<Id>) -> Seal {
        Seal::File { len: bytes.len() as u64, hash: Some(hash(bytes)), id }
    }
    /// Is this still there?
    pub fn holds(&self, path: &Path) -> io::Result<bool> {
        let Some(meta) = look(path)? else { return Ok(matches!(self, Seal::Missing)) };
        let Seal::File { len, hash, id } = self else {
            return Ok(match self {
                Seal::Dir => meta.is_dir(),
                Seal::Link(to) => meta.is_symlink() && hash_link(path)? == *to,
                Seal::Other => !meta.is_dir() && !meta.is_symlink() && !meta.is_file(),
                _ => false,
            });
        };
        if !meta.is_file() || meta.len() != *len {
            return Ok(false);
        }
        let now = id_at(path, &meta);
        if id.is_some_and(|id| (id.is_sure() || hash.is_none()) && now.is_some_and(|now| id.is(&now))) {
            return Ok(true);
        }
        let Some(hash) = hash else { return Ok(false) };
        // Reading takes time, and somebody may write meanwhile.
        Ok(hash_file(path)? == *hash && look(path)?.is_some_and(|meta| id_at(path, &meta).zip(now).is_none_or(|(a, b)| a.is(&b))))
    }
    /// The seal of the same file after we have moved it away and back, for one that cannot be read.
    pub fn renewed(&self, path: &Path) -> Option<Seal> {
        let Seal::File { len, hash: None, id: Some(old) } = self else { return None };
        id(path).filter(|now| now.is_file(old)).map(|now| Seal::File { len: *len, hash: None, id: Some(now) })
    }
    pub fn has_hash(&self) -> bool {
        !matches!(self, Seal::File { hash: None, .. })
    }
    pub fn is_file(&self) -> bool {
        matches!(self, Seal::File { .. })
    }
    /// A link, or something else that has no contents
    pub fn is_other(&self) -> bool {
        matches!(self, Seal::Link(_) | Seal::Other)
    }
    pub fn len(&self) -> u64 {
        if let Seal::File { len, .. } = self {
            *len
        } else {
            0
        }
    }
    /// Do both describe the same contents? False too when nobody can say.
    pub fn agrees(&self, other: &Seal) -> bool {
        match (self, other) {
            (Seal::File { len: a, hash: x, id: i }, Seal::File { len: b, hash: y, id: j }) => {
                a == b
                    && match (x, y) {
                        (Some(x), Some(y)) => x == y,
                        _ => i.zip(*j).is_some_and(|(i, j)| i.is(&j)),
                    }
            }
            (Seal::Link(a), Seal::Link(b)) => a == b,
            (Seal::Missing, Seal::Missing) | (Seal::Dir, Seal::Dir) | (Seal::Other, Seal::Other) => true,
            _ => false,
        }
    }
}

/// Our own renames and links change its time too, so after them the contents decide. A change that the system notes late can be missed here,
/// but the backup has its own hash, and undo notices it.
pub use tanda_ffi::Identity as Id;

/// None as well on a disk that does not say when a file changed, and then the contents always decide.
fn usable(id: Option<Id>) -> Option<Id> {
    id.filter(|id| id.has_time() && !trouble::no_ids())
}
fn id_at(path: &Path, meta: &Metadata) -> Option<Id> {
    usable(Id::at(path, meta))
}
pub fn id_of(file: &File) -> Option<Id> {
    usable(Id::of(file))
}
pub fn id(path: &Path) -> Option<Id> {
    look(path).ok()?.filter(|meta| meta.is_file()).and_then(|meta| id_at(path, &meta))
}

/// Two names of one file, so that both always have the same contents
pub fn one_file(a: &Path, b: &Path) -> bool {
    id(a).zip(id(b)).is_some_and(|(a, b)| a.is_file(&b))
}

fn hash_link(path: &Path) -> io::Result<u64> {
    Ok(hash(fs::read_link(path)?.as_os_str().as_encoded_bytes()))
}

pub fn hash(bytes: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(bytes)
}

fn hash_file(path: &Path) -> io::Result<u64> {
    patient(|| hash_once(path))
}

fn hash_once(path: &Path) -> io::Result<u64> {
    let (mut file, mut buf) = (open_once(path, File::options().read(true))?, vec![0; 1 << 16]);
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

/// How long to wait for a file that another program is using, such as a virus scanner that looks at new files. Only Windows has this.
const PATIENCE: Duration = Duration::from_millis(500);
/// Nobody waits again for so long after a file did not become free: a run with many files would stand still at each of them.
const LATER: Duration = Duration::from_secs(if cfg!(test) { 3600 } else { 5 });
thread_local!(static GAVE_UP: Cell<Option<Instant>> = const { Cell::new(None) });
type Going = Option<Rc<dyn Fn() -> bool>>;
// `While` drops it. If the thread did that at its end, Linux would let the first use wait for a library that another thread is loading, and
// so a stop would wait for it too.
thread_local!(static GOING: RefCell<ManuallyDrop<Going>> = const { RefCell::new(ManuallyDrop::new(None)) });

/// For as long as this is there, `patient` ends early when the function says no.
pub struct While(Going);

pub fn wait_while(going: Rc<dyn Fn() -> bool>) -> While {
    While(ManuallyDrop::into_inner(GOING.replace(ManuallyDrop::new(Some(going)))))
}

impl Drop for While {
    fn drop(&mut self) {
        drop(ManuallyDrop::into_inner(GOING.replace(ManuallyDrop::new(self.0.take()))));
    }
}

/// Another program has it open and does not share it, or has locked a part of it.
pub fn in_use(e: &io::Error) -> bool {
    cfg!(any(windows, test)) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// Tries again for a while when a file is in use. Whatever has to be true right before a change belongs into `f`.
pub fn patient<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let (start, mut tries) = (Instant::now(), 0);
    loop {
        let e = match f() {
            Err(e) if in_use(&e) => e,
            done => return done,
        };
        if GAVE_UP.get().is_some_and(|at| at.elapsed() < LATER) || GOING.with_borrow(|going| going.as_ref().is_some_and(|going| !going())) {
            return Err(e);
        }
        tries += 1;
        // Tests count, because a busy computer is slow.
        let enough = if cfg!(test) { tries > 20 } else { start.elapsed() >= PATIENCE };
        if enough {
            GAVE_UP.set(Some(Instant::now()));
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A library that this process has loaded is in use until the process ends, so nobody waits for it.
fn or_library(e: io::Error, paths: &[&Path]) -> io::Error {
    let is = |path: &&Path| tanda_ffi::is_loaded(path) || crate::written::is_loading(path);
    match in_use(&e) && paths.iter().any(is) {
        true => io::Error::other("it is loaded as a library in this process"),
        false => e,
    }
}

pub fn open_once(path: &Path, options: &fs::OpenOptions) -> io::Result<File> {
    trouble::held().and_then(|_| options.open(path)).map_err(|e| or_library(e, &[path]))
}

pub fn open(path: &Path) -> io::Result<File> {
    patient(|| open_once(path, File::options().read(true)))
}

/// Without waiting, because the caller compares the file before each try.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    trouble::held().and_then(|_| fs::rename(from, to)).map_err(|e| or_library(or_in_use(e, &[to, from]), &[to, from]))
}

/// Windows says "access denied" when another program holds the file whose place is to be taken. This finds out.
#[cfg(windows)]
fn or_in_use(e: io::Error, paths: &[&Path]) -> io::Error {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
    if e.kind() != PermissionDenied {
        return e;
    }
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let held = |path: &&Path| File::options().access_mode(DELETE).custom_flags(flags).open(path).err().filter(in_use);
    paths.iter().find_map(held).unwrap_or(e)
}
#[cfg(not(windows))]
fn or_in_use(e: io::Error, _: &[&Path]) -> io::Error {
    e
}

/// Waits until the disk has the contents of this file, so that not even a power cut leaves a part of them.
/// This is also where a disk tells late that it could not write: Rust drops the errors of closing a file, so a run that never calls `save`
/// does not hear of them.
pub fn settle(path: &Path) -> io::Result<()> {
    // Windows wants the right to write for this. Without it, the file is one that cannot be changed.
    let mut options = File::options();
    options.read(true).write(cfg!(windows));
    // A pipe that somebody has put there does not hold us up.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    match patient(|| open_once(path, &options)) {
        Err(e) if cfg!(windows) && e.kind() == PermissionDenied => Ok(()),
        file => file.and_then(|file| {
            if !file.metadata()?.is_file() {
                return Ok(());
            }
            trouble::settled()?;
            if trouble::waits() {
                file.sync_all()
            } else {
                Ok(())
            }
        }),
    }
}

/// The same for the names in a folder. The disks of Windows keep these in order by themselves, and some others cannot do it and say so with an
/// error. That one cannot be told from a real one, so none is reported here. A name that is lost leaves the file as it was before.
pub fn settle_folder(path: &Path) {
    if cfg!(unix) && trouble::waits() {
        let _ = File::open(path).and_then(|folder| folder.sync_all());
    }
}

/// A second name for the same file, or a copy with the same time where that is not possible.
pub fn link_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    if trouble::other_disk() {
        return copy(from, to);
    }
    patient(|| trouble::held().and_then(|_| fs::hard_link(from, to).or_else(|_| copy(from, to))))
}

/// Copies contents, rights and time.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if look(to)?.is_some() {
        return Err(AlreadyExists.into());
    }
    let modified = fs::metadata(from)?.modified()?;
    patient(|| fs::copy(from, to))?;
    set_time(
        to,
        if trouble::other_disk() {
            UNIX_EPOCH + std::time::Duration::from_secs(time(&fs::metadata(from)?) / 2_000_000_000 * 2)
        } else {
            modified
        },
    )
}

/// Moves a file or link, also to another disk. `seal` is what is there.
pub fn move_to(from: &Path, to: &Path, seal: &Seal) -> io::Result<()> {
    let moved = if trouble::other_disk() { Err(CrossesDevices.into()) } else { rename(from, to) };
    match moved {
        Err(e) if e.kind() == CrossesDevices && look(from)?.is_some_and(|m| m.is_file()) => {
            copy(from, to)?;
            settle(to)?;
            if let Some(folder) = to.parent() {
                settle_folder(folder);
            }
            // What is deleted now has no other copy.
            patient(|| {
                if !seal.holds(from)? || (seal.has_hash() && !seal.holds(to)?) {
                    return Err(io::Error::other("it was changed meanwhile"));
                }
                remove(from)
            })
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
    patient(|| open_once(path, &options))?.set_modified(time)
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
    trouble::held().and_then(|_| fs::remove_file(path)).map_err(|e| or_library(or_in_use(e, &[path]), &[path])).or_else(|e| {
        if cfg!(windows) && look(path)?.is_some_and(|m| m.is_symlink()) {
            fs::remove_dir(path)
        } else {
            Err(e)
        }
    })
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
    // What `LEFT` is after a step failed: the next one that fails, or `Some(0)` for all of them with `BROKEN`.
    thread_local!(pub static AGAIN: Cell<Option<usize>> = const { Cell::new(None) });
    thread_local!(pub static BROKEN: Cell<bool> = const { Cell::new(false) });
    thread_local!(pub static BEFORE: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) });
    thread_local!(pub static OTHER_DISK: Cell<bool> = const { Cell::new(false) });
    /// Backups are copies, on a disk that knows only every second second.
    pub fn other_disk() -> bool {
        OTHER_DISK.get()
    }
    thread_local!(pub static WAITS: Cell<bool> = const { Cell::new(false) });
    /// Tests cut between steps and not the power, so they do not wait for the disk. One of them does.
    pub fn waits() -> bool {
        WAITS.get()
    }
    thread_local!(pub static BAD: Cell<Option<usize>> = const { Cell::new(None) });
    /// After so many files the disk says once that it could not write one.
    pub fn settled() -> std::io::Result<()> {
        let left = BAD.get();
        BAD.set(left.and_then(|n| n.checked_sub(1)));
        if left == Some(0) {
            Err(std::io::Error::other("the disk is broken"))
        } else {
            Ok(())
        }
    }
    thread_local!(pub static HELD: Cell<usize> = const { Cell::new(0) });
    thread_local!(pub static WRITES: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) });
    /// Another program holds the file for so many tries, and may write something meanwhile.
    pub fn held() -> std::io::Result<()> {
        let Some(left) = HELD.get().checked_sub(1) else { return Ok(()) };
        HELD.set(left);
        WRITES.take().into_iter().for_each(|write| write());
        Err(std::io::Error::from_raw_os_error(32))
    }
    /// Files have no numbers, as on FAT.
    pub fn no_ids() -> bool {
        static NO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *NO.get_or_init(|| std::env::var_os("TANDA_TEST_NO_IDS").is_some())
    }
    /// A place where the process may end or somebody else may do something, but nothing fails.
    pub fn point() {
        BEFORE.with_borrow_mut(|before| before.iter_mut().for_each(|f| f()));
    }
    pub fn step() -> std::io::Result<()> {
        point();
        match LEFT.get() {
            Some(0) => {
                LEFT.set(if BROKEN.get() { Some(0) } else { AGAIN.take() });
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
    pub fn waits() -> bool {
        true
    }
    #[inline]
    pub fn held() -> std::io::Result<()> {
        Ok(())
    }
    #[inline]
    pub fn settled() -> std::io::Result<()> {
        Ok(())
    }
    #[inline]
    pub fn no_ids() -> bool {
        false
    }
    #[inline]
    pub fn step() -> std::io::Result<()> {
        Ok(())
    }
}
