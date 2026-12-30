//! What is on the disk: a short description of it to notice changes, and the few ways in which this crate changes it.
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind::*, Read, Write};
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
                let id = Id::at(path, &meta);
                let hash = match hash || !id.is_some_and(|id| id.sure) {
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
        let now = Id::at(path, &meta);
        if id.is_some_and(|id| (id.sure || hash.is_none()) && now.is_some_and(|now| id.is(&now))) {
            return Ok(true);
        }
        let Some(hash) = hash else { return Ok(false) };
        // Reading takes time, and somebody may write meanwhile.
        Ok(hash_file(path)? == *hash && look(path)?.is_some_and(|meta| Id::at(path, &meta).zip(now).is_none_or(|(a, b)| a.is(&b))))
    }
    /// Is this the same file, with the same length and time of its last change? A no says nothing about its contents, and a yes can
    /// be wrong for a change within the same tick of the clock as the look before: good enough for a note, and not for writing.
    pub fn unmoved(&self, path: &Path) -> bool {
        let Seal::File { len, id: Some(id), .. } = self else { return false };
        let Ok(Some(meta)) = look(path) else { return false };
        meta.is_file() && meta.len() == *len && Id::at(path, &meta).is_some_and(|now| id.is(&now))
    }
    /// The seal of the same file after we have moved it away and back, for one that cannot be read.
    pub fn renewed(&self, path: &Path) -> Option<Seal> {
        let Seal::File { len, hash: None, id: Some(old) } = self else { return None };
        id(path).filter(|now| now.is_file(old)).map(|now| Seal::File { len: *len, hash: None, id: Some(now) })
    }
    pub fn has_hash(&self) -> bool {
        !matches!(self, Seal::File { hash: None, .. })
    }
    /// Is this still there? Contents that the program has seen can only be checked by reading them, so those of a file of at most
    /// `limit` bytes come back with a yes, for whoever wants to show them.
    pub fn check(&self, path: &Path, limit: u64) -> io::Result<(bool, Option<Vec<u8>>)> {
        let Seal::File { len, hash: Some(hash), .. } = self else { return Ok((self.holds(path)?, None)) };
        if *len > limit {
            return Ok((self.holds(path)?, None));
        }
        let Some(meta) = look(path)?.filter(|meta| meta.is_file() && meta.len() == *len) else { return Ok((false, None)) };
        let now = Id::at(path, &meta);
        let mut bytes = Vec::with_capacity(*len as usize + 1);
        open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        // Reading takes time, and somebody may write meanwhile.
        let same = bytes.len() as u64 == *len
            && self::hash(&bytes) == *hash
            && look(path)?.is_some_and(|meta| Id::at(path, &meta).zip(now).is_none_or(|(a, b)| a.is(&b)));
        Ok((same, same.then_some(bytes)))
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

/// Which file it is, and when anything of it changed last. Programs can set the time of its contents, but not this one. Our own renames and
/// links change it too, so after them the contents decide. While somebody holds a file open and writes to it, as mapped memory above all,
/// the system may set this time late. Then a change can be missed here, but the backup has its own hash, and undo notices it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Id {
    disk: u64,
    file: u128,
    changed: i64,
    /// It was looked at some time after that change. Right after it another one could get the same time.
    pub sure: bool,
}

impl Id {
    pub fn is(&self, other: &Id) -> bool {
        self.is_file(other) && self.changed == other.changed
    }
    fn is_file(&self, other: &Id) -> bool {
        (self.disk, self.file) == (other.disk, other.file)
    }
    fn new(disk: u64, file: u128, changed: i64) -> Option<Id> {
        let sure = (now() as i64).saturating_sub(changed) > 2_000_000_000;
        (changed > 0 && !trouble::no_ids()).then_some(Id { disk, file, changed, sure })
    }
    #[cfg(unix)]
    fn at(_: &Path, meta: &Metadata) -> Option<Id> {
        use std::os::unix::fs::MetadataExt;
        Id::new(meta.dev(), meta.ino().into(), meta.ctime().saturating_mul(1_000_000_000).saturating_add(meta.ctime_nsec()))
    }
    #[cfg(unix)]
    pub fn of(file: &File) -> Option<Id> {
        Id::at(Path::new(""), &file.metadata().ok()?)
    }
    #[cfg(windows)]
    fn at(path: &Path, _: &Metadata) -> Option<Id> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES};
        let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
        Id::of(&File::options().access_mode(FILE_READ_ATTRIBUTES).custom_flags(flags).open(path).ok()?)
    }
    /// None on disks without such numbers, such as FAT.
    #[cfg(windows)]
    pub fn of(file: &File) -> Option<Id> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::*;
        fn ask<T: Copy>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, mut info: T) -> Option<T> {
            // SAFETY: the handle is open for as long as `file` is borrowed, and the system writes at most `size_of::<T>()` bytes to `info`,
            // which is a plain struct of numbers that belongs to this class.
            let done = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), class, (&raw mut info).cast(), size_of::<T>() as u32) };
            (done != 0).then_some(info)
        }
        let id = ask(file, FileIdInfo, FILE_ID_INFO { VolumeSerialNumber: 0, FileId: FILE_ID_128 { Identifier: [0; 16] } })?;
        let none = FILE_BASIC_INFO { CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0, FileAttributes: 0 };
        // In steps of 100 ns since 1601
        let changed = ask(file, FileBasicInfo, none)?.ChangeTime.saturating_sub(116_444_736_000_000_000).saturating_mul(100);
        Id::new(id.VolumeSerialNumber, u128::from_le_bytes(id.FileId.Identifier), changed)
    }
}

pub fn id(path: &Path) -> Option<Id> {
    look(path).ok()?.filter(|meta| meta.is_file()).and_then(|meta| Id::at(path, &meta))
}

/// Two names of one file, so that both always have the same contents
pub fn one_file(a: &Path, b: &Path) -> bool {
    id(a).zip(id(b)).is_some_and(|(a, b)| a.is_file(&b))
}

/// What is at the end of this path, open in the way in which the system opens it to find its name: nobody is hindered by it.
#[cfg(windows)]
pub fn pin(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
    File::options().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)
}

/// Whether both are one file or folder. None on a disk without numbers for them.
#[cfg(windows)]
pub fn same_file(a: &File, b: &File) -> Option<bool> {
    Id::of(a).zip(Id::of(b)).map(|(a, b)| a.is_file(&b))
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
    const PART: usize = 1 << 16;
    // Room for one part, which is not filled with zeros first: most files are much smaller than it.
    let (file, mut part) = (open_once(path, File::options().read(true))?, Vec::with_capacity(PART));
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
    temp_in(temp_folder(path)?)
}

/// The folder of `temp_for`. It is the same one for all paths with the same folder.
pub fn temp_folder(path: &Path) -> io::Result<&Path> {
    let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
    above.reverse();
    Ok(above.into_iter().take_while(|p| look(p).is_ok_and(|m| m.is_some_and(|m| m.is_dir()))).last().ok_or(NotFound)?)
}

/// A new name in this folder.
pub fn temp_in(folder: &Path) -> io::Result<PathBuf> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    // Asking the system for it costs a call each time.
    static PROCESS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let process = PROCESS.get_or_init(std::process::id);
    loop {
        let temp = folder.join(format!("{TEMP}{process}-{}", COUNT.fetch_add(1, Ordering::Relaxed)));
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
/// Between two tries, in milliseconds, and then from the start. A program that opens the file again and again has a rhythm, and with waits of
/// one length each try could meet it at the same point of that.
const WAITS: [u64; 11] = [5, 12, 4, 8, 3, 5, 6, 5, 8, 19, 12];
thread_local!(static GAVE_UP: Cell<Option<Instant>> = const { Cell::new(None) });
thread_local!(static GOING: RefCell<Option<Rc<dyn Fn() -> bool>>> = const { RefCell::new(None) });

/// Windows says "access denied" too when another program has the file, and that one may have let go of it before anybody could ask who it
/// was. So this is tried again, but only a few times, and not at each file when it is really not allowed.
const DENIED: usize = 3;
thread_local!(static WAS_DENIED: Cell<Option<Instant>> = const { Cell::new(None) });

/// For as long as this is there, `patient` ends early when the function says no.
pub struct While(Option<Rc<dyn Fn() -> bool>>);

pub fn wait_while(going: Rc<dyn Fn() -> bool>) -> While {
    While(GOING.replace(Some(going)))
}

impl Drop for While {
    fn drop(&mut self) {
        GOING.set(self.0.take());
    }
}

/// Another program has it open and does not share it, or has locked a part of it.
pub fn in_use(e: &io::Error) -> bool {
    cfg!(any(windows, test)) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// Tries again for a while when a file is in use. Whatever has to be true right before a change belongs into `f`.
pub fn patient<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let (start, mut tries, mut denied) = (Instant::now(), 0, 0);
    let recent = |at: Option<Instant>| at.is_some_and(|at| at.elapsed() < LATER);
    loop {
        let e = match f() {
            Err(e) if in_use(&e) => e,
            Err(e) if cfg!(any(windows, test)) && e.kind() == PermissionDenied && !recent(WAS_DENIED.get()) => {
                denied += 1;
                if denied > DENIED {
                    WAS_DENIED.set(Some(Instant::now()));
                    return Err(e);
                }
                e
            }
            done => return done,
        };
        if (in_use(&e) && recent(GAVE_UP.get())) || GOING.with_borrow(|going| going.as_ref().is_some_and(|going| !going())) {
            return Err(e);
        }
        let wait = Duration::from_millis(WAITS[tries % WAITS.len()]);
        tries += 1;
        // Tests count, because a busy computer is slow, or have a clock of their own.
        let clock = trouble::clock(Duration::ZERO);
        let enough = if cfg!(test) && clock.is_none() { tries > 20 } else { clock.unwrap_or_else(|| start.elapsed()) >= PATIENCE };
        if enough && in_use(&e) {
            GAVE_UP.set(Some(Instant::now()));
            return Err(e);
        }
        if trouble::clock(wait).is_none() {
            std::thread::sleep(wait);
        }
    }
}

pub fn open_once(path: &Path, options: &fs::OpenOptions) -> io::Result<File> {
    trouble::held()?;
    trouble::held_at(path)?;
    options.open(path)
}

pub fn open(path: &Path) -> io::Result<File> {
    patient(|| open_once(path, File::options().read(true)))
}

/// Without waiting, because the caller compares the file before each try.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    trouble::held()?;
    fs::rename(from, to).map_err(|e| or_in_use(e, &[to, from]))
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
    trouble::held()?;
    fs::remove_file(path).map_err(|e| or_in_use(e, &[path])).or_else(|e| {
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
    Ok(crate::paths::key(&crate::paths::real(folder)?) == crate::paths::key(folder))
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
    thread_local!(pub static LIMIT: Cell<Option<u64>> = const { Cell::new(None) });
    /// How many bytes the old contents of all runs may have
    pub fn limit(bytes: u64) -> u64 {
        LIMIT.get().unwrap_or(bytes)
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
    thread_local!(pub static DENIED: Cell<usize> = const { Cell::new(0) });
    /// Another program holds the file for so many tries, and may write something meanwhile. Or the system only says that it is not allowed.
    pub fn held() -> std::io::Result<()> {
        if let Some(left) = DENIED.get().checked_sub(1) {
            DENIED.set(left);
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let Some(left) = HELD.get().checked_sub(1) else { return Ok(()) };
        HELD.set(left);
        WRITES.take().into_iter().for_each(|write| write());
        Err(std::io::Error::from_raw_os_error(32))
    }
    thread_local!(pub static HELD_AT: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) });
    /// Another program holds this file, and no other one.
    pub fn held_at(path: &std::path::Path) -> std::io::Result<()> {
        match HELD_AT.with_borrow(|held| held.as_deref() == Some(path)) {
            true => Err(std::io::Error::from_raw_os_error(32)),
            false => Ok(()),
        }
    }
    thread_local!(pub static CLOCK: Cell<Option<std::time::Duration>> = const { Cell::new(None) });
    /// The time by the clock of a test, which goes on by `more` and by nothing else.
    pub fn clock(more: std::time::Duration) -> Option<std::time::Duration> {
        CLOCK.set(CLOCK.get().map(|now| now + more));
        CLOCK.get()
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
    pub fn clock(_: std::time::Duration) -> Option<std::time::Duration> {
        None
    }
    #[inline]
    pub fn limit(bytes: u64) -> u64 {
        bytes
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
    pub fn held_at(_: &std::path::Path) -> std::io::Result<()> {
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
            assert!(Seal::of(&path, true).unwrap().agrees(&Seal::text(&bytes, None)), "{len}");
        }
    }

    #[test]
    fn a_check_gives_what_it_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        fs::write(&path, "seen").unwrap();
        let seal = Seal::of(&path, true).unwrap();
        assert_eq!(seal.check(&path, 4).unwrap(), (true, Some(b"seen".to_vec())));
        // Too long to be given back: it is only compared.
        assert_eq!(seal.check(&path, 3).unwrap(), (true, None));
        // One that was not asked to be read has its contents only when its `Id` could not be trusted.
        assert!(Seal::of(&path, false).unwrap().check(&path, 4).unwrap().0);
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
