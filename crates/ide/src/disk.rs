//! The second wall around the open folder. A name of the screen becomes a place in two steps: `walk` follows the links by reading them, and
//! then the place is opened and the system says what was really opened. Only that decides whether it is inside, so a link that is exchanged
//! in between leads nowhere. A folder stays open while something in it is changed, and the change goes through what was opened.
use crate::paths;
use crate::protocol::Fault;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf, Prefix};

/// As many links as Linux follows
const LINKS: usize = 40;
/// How our unfinished files begin, those of a run of `tanda` too
pub const TEMP: &str = ".tanda-tmp-";

pub struct Root {
    /// As the system names it. Everything below is compared with it.
    pub real: PathBuf,
}

/// An open folder that is inside of the root.
pub struct Dir {
    /// The way to it that nobody can exchange as long as this value lives
    base: PathBuf,
    pub real: PathBuf,
    _open: File,
}

/// What the system said about a file.
pub fn fault(error: &io::Error) -> Fault {
    let code = match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => "E_NOT_FOUND",
        ErrorKind::AlreadyExists | ErrorKind::DirectoryNotEmpty => "E_EXISTS",
        _ => "E_IO",
    };
    Fault::new(code, error.to_string())
}

fn outside() -> Fault {
    Fault::new("E_OUTSIDE", "this leads out of the open folder")
}

impl Root {
    pub fn new(path: &Path) -> Result<Root, Fault> {
        // This path comes from the person and not from a page: links in it are followed.
        let open = |path: &Path| real(&handle(&fs::canonicalize(path)?)?);
        let real = open(path).map_err(|e| fault(&e))?;
        match real.is_dir() {
            true => Ok(Root { real }),
            false => Err(Fault::new("E_NOT_FOUND", "this is not a folder")),
        }
    }

    /// The place of a path, with every link in it replaced by where it leads. It may be outside, or not be there at all. Without `last`, a
    /// link at the end stands for itself.
    fn walk(&self, path: &str, last: bool) -> Result<PathBuf, Fault> {
        let mut todo: Vec<OsString> = paths::parts(path)?.into_iter().rev().map(OsString::from).collect();
        let mut at = self.real.clone();
        let mut links = 0;
        while let Some(part) = todo.pop() {
            // Only links have these. What is above of the end of a link is not a link any more.
            if part == ".." {
                at.pop();
                continue;
            }
            at.push(part);
            if todo.is_empty() && !last {
                break;
            }
            if !fs::symlink_metadata(&at).is_ok_and(|m| m.is_symlink()) {
                continue;
            }
            links += 1;
            if links > LINKS {
                return Err(Fault::new("E_IO", "too many links that lead to links"));
            }
            let target = fs::read_link(&at).map_err(|e| fault(&e))?;
            at.pop();
            let parts: Vec<Component> = target.components().collect();
            for part in &parts {
                match part {
                    // Another computer or a device: even looking there would do something.
                    Component::Prefix(p) => match p.kind() {
                        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => at = PathBuf::from(format!(r"\\?\{}:\", d as char)),
                        _ => return Err(outside()),
                    },
                    Component::RootDir if cfg!(windows) && !matches!(parts[0], Component::Prefix(_)) => return Err(outside()),
                    Component::RootDir if !cfg!(windows) => at = PathBuf::from("/"),
                    _ => {}
                }
            }
            todo.extend(parts.iter().rev().filter_map(|p| match p {
                Component::Normal(name) => Some(name.to_os_string()),
                Component::ParentDir => Some("..".into()),
                _ => None,
            }));
        }
        Ok(at)
    }

    /// A file for reading: an ordinary one, and inside.
    pub fn file(&self, path: &str) -> Result<File, Fault> {
        self.ordinary(&self.walk(path, true)?)
    }

    /// The same for a place that was found while walking through the folder.
    pub fn ordinary(&self, place: &Path) -> Result<File, Fault> {
        let open = self.inside(place)?;
        if !open.metadata().map_err(|e| fault(&e))?.is_file() {
            return Err(Fault::new("E_NOT_TEXT", "this is not an ordinary file"));
        }
        readable(open, place).map_err(|e| fault(&e))
    }

    /// Where the open file really is, when that is inside.
    pub fn check(&self, open: &File) -> Result<PathBuf, Fault> {
        let real = real(open).map_err(|e| fault(&e))?;
        // Both come from the system, which knows the letters as they are on the disk. So no case is ignored here.
        match real.starts_with(&self.real) {
            true => Ok(real),
            false => Err(outside()),
        }
    }

    /// Opens a place, and gives it when it is inside. A file that somebody replaced between the two has no place any more: Windows
    /// says that it is in `$Extend/$Deleted`. Then the file that has its name now is opened and checked, as if it was asked just then.
    fn inside(&self, place: &Path) -> Result<File, Fault> {
        let mut looks = 0;
        loop {
            let open = handle(place).map_err(|e| self.why(place, &e))?;
            looks += 1;
            match self.check(&open) {
                Err(_) if looks < LOOKS && replaced(&open) => {}
                checked => return checked.map(|_| open),
            }
        }
    }

    /// Why a place could not be opened. Nobody learns from it what there is outside.
    fn why(&self, place: &Path, error: &io::Error) -> Fault {
        let there = place.ancestors().skip(1).find_map(|above| handle(above).ok());
        match there.map(|open| self.check(&open)) {
            Some(Err(e)) => e,
            _ => fault(error),
        }
    }

    pub fn dir(&self, path: &str) -> Result<Dir, Fault> {
        self.dir_at(&self.walk(path, true)?)
    }

    pub fn dir_at(&self, place: &Path) -> Result<Dir, Fault> {
        let (open, base) = pinned(place).map_err(|e| self.why(place, &e))?;
        let real = self.check(&open)?;
        if !open.metadata().map_err(|e| fault(&e))?.is_dir() {
            return Err(Fault::new("E_NOT_FOUND", "this is not a folder"));
        }
        Ok(Dir { base: base.unwrap_or_else(|| real.clone()), real, _open: open })
    }

    /// The folder that holds this, and its name there. Without `follow`, a link at the end stands for itself.
    pub fn parent(&self, path: &str, follow: bool) -> Result<(Dir, OsString), Fault> {
        if path.is_empty() {
            return Err(Fault::new("E_INPUT", "this is the open folder itself"));
        }
        let place = self.walk(path, follow)?;
        let (Some(above), Some(name)) = (place.parent(), place.file_name()) else { return Err(outside()) };
        let dir = self.dir_at(above)?;
        let name = dir.spelled(name);
        Ok((dir, name))
    }

    /// The same, and makes the folders above when they are not there.
    pub fn parent_made(&self, path: &str) -> Result<(Dir, OsString), Fault> {
        let parts = paths::parts(path)?;
        for n in 1..parts.len() {
            let above = parts[..n].join("/");
            match self.dir(&above) {
                Err(e) if e.code == "E_NOT_FOUND" => {
                    let (dir, name) = self.parent(&above, false)?;
                    dir.free(self, &name)?;
                    dir.make_folder(&name).map_err(|e| fault(&e))?;
                }
                found => drop(found?),
            }
        }
        self.parent(path, false)
    }

    /// With `/`, as the screen writes it. None when it is outside, or has a name that is not text.
    pub fn shown(&self, real: &Path) -> Option<String> {
        let parts = real.strip_prefix(&self.real).ok()?.components();
        parts.map(|p| p.as_os_str().to_str()).collect::<Option<Vec<_>>>().map(|all| all.join("/"))
    }

    /// What is at the end of a link: "file", "folder", "outside", or "nothing".
    pub fn end_of(&self, path: &str) -> &'static str {
        let look = || {
            let place = self.walk(path, true)?;
            let open = self.inside(&place)?;
            open.metadata().map_err(|e| fault(&e))
        };
        match look() {
            Ok(meta) if meta.is_dir() => "folder",
            Ok(meta) if meta.is_file() => "file",
            Err(e) if e.code == "E_OUTSIDE" => "outside",
            _ => "nothing",
        }
    }
}

impl Dir {
    pub fn look(&self, name: &OsStr) -> Result<Option<Metadata>, Fault> {
        match fs::symlink_metadata(self.base.join(name)) {
            Ok(meta) => Ok(Some(meta)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(fault(&e)),
        }
    }

    /// A name can have several spellings on Windows: `PROGRA~1`, or other cases.
    fn spelled(&self, name: &OsStr) -> OsString {
        if cfg!(windows) && !self.look(name).ok().flatten().is_none_or(|m| m.is_symlink()) {
            // Another name only counts for another case of the letters or for a short name, and only in this folder: a file that is
            // replaced or moved right now has the name that it was moved to.
            if let Ok(there) = handle(&self.base.join(name)).and_then(|h| real(&h)) {
                let (asked, found) = (name.to_string_lossy(), there.file_name().unwrap_or(name));
                if there.parent() == Some(&self.real)
                    && (asked.contains('~') || asked.to_lowercase() == found.to_string_lossy().to_lowercase())
                {
                    return found.into();
                }
            }
        }
        name.into()
    }

    /// Nobody but `undo` changes its notes.
    pub fn free(&self, root: &Root, name: &OsStr) -> Result<(), Fault> {
        let place = self.real.join(name);
        let inside = place.strip_prefix(&root.real).unwrap_or(&place);
        let mut parts = inside.components().map(|p| p.as_os_str().to_string_lossy().to_lowercase());
        let own = parts.next().as_deref() == Some(".tanda") && parts.next().is_none_or(|second| second == "undo");
        match own {
            true => Err(Fault::new("E_IO", ".tanda/undo belongs to undo")),
            false => Ok(()),
        }
    }

    pub fn entries(&self) -> io::Result<fs::ReadDir> {
        fs::read_dir(&self.base)
    }

    /// An ordinary file in it, for reading. None: not there.
    pub fn file(&self, name: &OsStr) -> Result<Option<File>, Fault> {
        let place = self.base.join(name);
        let Some(meta) = self.look(name)? else { return Ok(None) };
        if meta.is_dir() {
            return Err(Fault::new("E_EXISTS", "there is a folder with this name"));
        }
        if !meta.is_file() {
            return Err(Fault::new("E_NOT_TEXT", "this is not an ordinary file"));
        }
        let open = handle(&place).map_err(|e| fault(&e))?;
        if !open.metadata().is_ok_and(|m| m.is_file()) {
            return Err(outside());
        }
        readable(open, &place).map(Some).map_err(|e| fault(&e))
    }

    /// A new file. A private one is for nobody else, until it gets the rights of the file that it replaces.
    pub fn create(&self, name: &OsStr, private: bool) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        #[cfg(not(unix))]
        let _ = private; // the folder decides
        options.open(self.base.join(name))
    }

    pub fn make_folder(&self, name: &OsStr) -> io::Result<()> {
        fs::create_dir(self.base.join(name))
    }

    /// Can the person write this file, and put another one in its place?
    pub fn writable(&self, name: &OsStr) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let may = |path: &Path| {
                let text = std::ffi::CString::new(path.as_os_str().as_bytes());
                // SAFETY: the text ends in a zero and lives until the call is over.
                text.is_ok_and(|t| unsafe { libc::access(t.as_ptr(), libc::W_OK) } == 0)
            };
            may(&self.base.join(name)) && may(&self.base)
        }
        #[cfg(not(unix))]
        self.look(name).ok().flatten().is_some_and(|m| !m.permissions().readonly())
    }

    pub fn delete_file(&self, name: &OsStr) -> io::Result<()> {
        fs::remove_file(self.base.join(name))
    }

    /// A file, a link, or a folder with all that is in it. No link is followed.
    pub fn delete(&self, name: &OsStr) -> io::Result<()> {
        delete(&self.base.join(name))
    }

    /// Never on top of something.
    pub fn move_to(&self, name: &OsStr, to: &Dir, new: &OsStr) -> io::Result<()> {
        move_new(&self.base.join(name), &to.base.join(new))
    }

    /// Puts a file in the place of another one.
    pub fn replace(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        put_over(&self.base.join(from), &self.base.join(to))
    }

    /// For what is done with a whole tree. The name is not a link to follow.
    pub fn way(&self, name: &OsStr) -> PathBuf {
        self.base.join(name)
    }
}

/// A small ordinary file, without following a link. Whatever else has this name counts as not there.
pub fn small(place: &Path, most: u64) -> Option<String> {
    let open = handle(place).ok()?;
    let meta = open.metadata().ok()?;
    if !meta.is_file() || meta.len() > most {
        return None;
    }
    let mut bytes = vec![];
    io::Read::read_to_end(&mut io::Read::take(readable(open, place).ok()?, most), &mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn delete(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        return fs::remove_dir_all(path);
    }
    // On Windows a link to a folder goes away like a folder.
    fs::remove_file(path).or_else(|e| if cfg!(windows) && meta.is_symlink() { fs::remove_dir(path) } else { Err(e) })
}

/// Opens a place without doing anything with it, also when it is a pipe or a device. A link at the end is not followed.
#[cfg(unix)]
fn handle(place: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(target_os = "linux")]
    let flags = libc::O_PATH | libc::O_NOFOLLOW;
    #[cfg(not(target_os = "linux"))]
    let flags = libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW;
    OpenOptions::new().read(true).custom_flags(flags).open(place)
}

#[cfg(windows)]
fn handle(place: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES};
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(flags).open(place)
}

/// From looking to reading, still the same file.
#[cfg(target_os = "linux")]
fn readable(open: File, _: &Path) -> io::Result<File> {
    File::open(way_of(&open))
}
#[cfg(all(unix, not(target_os = "linux")))]
fn readable(open: File, _: &Path) -> io::Result<File> {
    Ok(open)
}
/// Windows cannot open an open file again. The new one has to be at the same place, and without a link.
#[cfg(windows)]
fn readable(open: File, place: &Path) -> io::Result<File> {
    let again = File::open(place)?;
    match real(&again)? == real(&open)? {
        true => Ok(again),
        false => Err(io::Error::other("somebody exchanged this file in this moment")),
    }
}

#[cfg(target_os = "linux")]
fn way_of(open: &File) -> PathBuf {
    use std::os::fd::AsRawFd;
    PathBuf::from(format!("/proc/self/fd/{}", open.as_raw_fd()))
}

/// How often a file that is replaced again and again is opened anew
const LOOKS: usize = 100;

/// Whether this open file has no name any more, because another one took it or it was deleted
fn replaced(open: &File) -> bool {
    cfg!(windows)
        && real(open).is_ok_and(|real| {
            let mut parts = real.components().skip_while(|part| !matches!(part, Component::RootDir)).skip(1);
            parts.next().is_some_and(|p| p.as_os_str() == "$Extend") && parts.next().is_some_and(|p| p.as_os_str() == "$Deleted")
        })
}

/// Where an open file is, without links.
#[cfg(target_os = "linux")]
pub fn real(open: &File) -> io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    // Its name would end in " (deleted)".
    let meta = open.metadata()?;
    if meta.nlink() == 0 {
        return Err(ErrorKind::NotFound.into());
    }
    fs::read_link(way_of(open))
}
#[cfg(target_os = "macos")]
pub fn real(open: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;
    let mut buffer = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: the buffer is as long as the system asks for.
    if unsafe { libc::fcntl(open.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(buffer.iter().position(|b| *b == 0).unwrap_or(0));
    Ok(OsString::from_vec(buffer).into())
}
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub fn real(_: &File) -> io::Result<PathBuf> {
    Err(io::Error::new(ErrorKind::Unsupported, "Tanda cannot find out on this system where an open file is"))
}
#[cfg(windows)]
pub fn real(open: &File) -> io::Result<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: the handle is open, and the buffer has the length that is said.
        let length = unsafe { GetFinalPathNameByHandleW(open.as_raw_handle() as _, buffer.as_mut_ptr(), buffer.len() as u32, 0) } as usize;
        match length {
            0 => return Err(io::Error::last_os_error()),
            n if n < buffer.len() => return Ok(OsString::from_wide(&buffer[..n]).into()),
            n => buffer.resize(n + 1, 0),
        }
    }
}

/// A folder that stays what it is as long as it is open, and the way to it if that is not its real place.
#[cfg(target_os = "linux")]
fn pinned(place: &Path) -> io::Result<(File, Option<PathBuf>)> {
    let open = handle(place)?;
    let way = way_of(&open);
    Ok((open, Some(way)))
}
/// Without such a way the place is used by its name, and somebody who is fast enough could exchange it.
#[cfg(all(unix, not(target_os = "linux")))]
fn pinned(place: &Path) -> io::Result<(File, Option<PathBuf>)> {
    Ok((handle(place)?, None))
}
/// Windows does not let anybody rename or delete a folder, nor those above it, that is open and not shared for that.
#[cfg(windows)]
fn pinned(place: &Path) -> io::Result<(File, Option<PathBuf>)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let open = || {
        let mut options = OpenOptions::new();
        options.access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).custom_flags(flags);
        options.open(place)
    };
    Ok((patient(open)?, None))
}

/// Virus scanners and others hold files for a moment, without asking.
#[cfg(windows)]
fn patient<T>(f: impl Fn() -> io::Result<T>) -> io::Result<T> {
    // Access denied, and two kinds of "somebody else uses it"
    let held = |e: &io::Error| matches!(e.raw_os_error(), Some(5 | 32 | 33));
    for wait in [5, 20, 50, 100, 200] {
        match f() {
            Err(e) if held(&e) => std::thread::sleep(std::time::Duration::from_millis(wait)),
            end => return end,
        }
    }
    f()
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect()
}

/// Moves something to a name that is still free. The system looks, so nobody can come in between.
#[cfg(target_os = "linux")]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (text(from)?, text(to)?);
    // SAFETY: both texts end in a zero and live until the call is over.
    let done = unsafe {
        libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE as libc::c_uint)
    };
    if done == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if !matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
        return Err(error);
    }
    // A disk that cannot do it, or a folder that should go into itself: that one fails below too.
    match fs::symlink_metadata(to) {
        Ok(_) => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}
#[cfg(target_os = "macos")]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (text(from)?, text(to)?);
    // SAFETY: both texts end in a zero and live until the call is over.
    match unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    match fs::symlink_metadata(to) {
        Ok(_) => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}
#[cfg(windows)]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let (a, b) = (wide(from), wide(to));
    patient(|| {
        // SAFETY: both texts end in a zero and live until the call is over.
        match unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn text(path: &Path) -> io::Result<std::ffi::CString> {
    Ok(std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()))?)
}

#[cfg(not(windows))]
pub fn put_over(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}
/// Keeps who may read the old file, which a rename would not.
#[cfg(windows)]
pub fn put_over(from: &Path, to: &Path) -> io::Result<()> {
    use std::ptr::null;
    use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS};
    let (new, old) = (wide(from), wide(to));
    let flags = REPLACEFILE_IGNORE_ACL_ERRORS | REPLACEFILE_IGNORE_MERGE_ERRORS;
    patient(|| {
        // SAFETY: both texts end in a zero and live until the call is over; the rest may be null.
        match unsafe { ReplaceFileW(old.as_ptr(), new.as_ptr(), null(), flags, null(), null()) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    })
    // Some disks cannot do it. The rename fails too when the reason was another one.
    .or_else(|_| patient(|| fs::rename(from, to)))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    #[test]
    fn a_file_that_is_replaced_stays_inside_and_keeps_its_name() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("n"), "0").unwrap();
        let root = Root::new(folder.path()).unwrap();
        let over = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                let (n, new) = (folder.path().join("n"), folder.path().join("new"));
                while !over.load(Relaxed) {
                    let _ = fs::write(&new, "1");
                    let _ = fs::rename(&new, &n);
                }
            });
            let wrong = (0..500).find_map(|_| {
                let outside = root.file("n").err().filter(|e| e.code == "E_OUTSIDE").map(|_| "outside".to_string());
                let name = root.parent("n", true).ok().map(|(_, name)| name).filter(|name| name != "n");
                outside.or(name.map(|name| format!("{name:?}")))
            });
            over.store(true, Relaxed);
            assert_eq!(wrong, None);
        });
    }
}
