//! Which file it is, whatever path leads to it.
use std::fs::{File, Metadata};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Which file it is, and when anything of it changed last. Programs can set the time of its contents, but not this one. Renames and new
/// links change it too, so after them the contents decide. While somebody holds a file open and writes to it, as mapped memory above all,
/// the system may set this time late.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Identity {
    kind: Kind,
    disk: u64,
    file: u128,
    /// Nanoseconds since 1970, or 0 when the disk does not say it
    changed: i64,
    /// It was looked at some time after that change. Right after it another one could get the same time.
    sure: bool,
}

/// Where the numbers come from. One file has others in each kind, and two files can have the same in different ones.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// The usual ones of the system
    Usual,
    /// Windows, on a disk that does not know the usual ones. They are shorter, and some disks give a file another one later.
    #[cfg_attr(not(windows), allow(dead_code))]
    Short,
}

impl Identity {
    /// Is it this file, under any of its names?
    pub fn is_file(&self, other: &Identity) -> bool {
        (self.kind, self.disk, self.file) == (other.kind, other.disk, other.file)
    }

    /// Is it this file, with the same time of its last change?
    pub fn is(&self, other: &Identity) -> bool {
        self.is_file(other) && self.has_time() && self.changed == other.changed
    }

    /// Has nobody touched this file since then? No is only a perhaps.
    pub fn is_untouched(&self, now: &Identity) -> bool {
        self.sure && self.is(now)
    }

    pub fn has_time(&self) -> bool {
        self.changed > 0
    }

    /// Would every later change be seen in the time?
    pub fn is_sure(&self) -> bool {
        self.sure
    }

    fn new(kind: Kind, disk: u64, file: u128, changed: i64) -> Option<Identity> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        let sure = kind == Kind::Usual && changed > 0 && now.saturating_sub(changed) > 2_000_000_000;
        (file != 0).then_some(Identity { kind, disk, file, changed, sure })
    }

    #[cfg(unix)]
    fn from(meta: &Metadata) -> Option<Identity> {
        use std::os::unix::fs::MetadataExt;
        let changed = meta.ctime().saturating_mul(1_000_000_000).saturating_add(meta.ctime_nsec());
        Identity::new(Kind::Usual, meta.dev(), meta.ino().into(), changed)
    }

    /// Of a file that is open. None on a disk that has no such numbers.
    #[cfg(unix)]
    pub fn of(file: &File) -> Option<Identity> {
        Identity::from(&file.metadata().ok()?)
    }
    #[cfg(windows)]
    pub fn of(file: &File) -> Option<Identity> {
        numbers::usual(file).or_else(|| numbers::short(file))
    }
    #[cfg(not(any(unix, windows)))]
    pub fn of(_: &File) -> Option<Identity> {
        let _ = Identity::new;
        None
    }

    /// Of what is at the path itself, also when that is a link. `meta` is what was just seen there.
    #[cfg(unix)]
    pub fn at(_: &Path, meta: &Metadata) -> Option<Identity> {
        Identity::from(meta)
    }
    #[cfg(windows)]
    pub fn at(path: &Path, _: &Metadata) -> Option<Identity> {
        Identity::of(&numbers::open(path, windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT)?)
    }
    #[cfg(not(any(unix, windows)))]
    pub fn at(_: &Path, _: &Metadata) -> Option<Identity> {
        None
    }
}

/// Follows links. Also for folders. None when it is not there, and on a disk that has no such numbers.
#[cfg(unix)]
pub fn identity(path: &Path) -> Option<Identity> {
    Identity::from(&std::fs::metadata(path).ok()?)
}
#[cfg(windows)]
pub fn identity(path: &Path) -> Option<Identity> {
    Identity::of(&numbers::open(path, 0)?)
}
#[cfg(not(any(unix, windows)))]
pub fn identity(_: &Path) -> Option<Identity> {
    None
}

#[cfg(windows)]
mod numbers {
    use super::{Identity, Kind};
    use std::fs::File;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::*;

    /// It asks for no contents, so nobody who has the file open is in the way.
    pub fn open(path: &Path, flags: u32) -> Option<File> {
        // Without this flag no folder can be opened.
        File::options().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | flags).open(path).ok()
    }

    pub fn usual(file: &File) -> Option<Identity> {
        let id = ask(file, FileIdInfo, FILE_ID_INFO { VolumeSerialNumber: 0, FileId: FILE_ID_128 { Identifier: [0; 16] } })?;
        Identity::new(Kind::Usual, id.VolumeSerialNumber, u128::from_le_bytes(id.FileId.Identifier), changed(file))
    }

    pub fn short(file: &File) -> Option<Identity> {
        // SAFETY: numbers only, for which zeros are values.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is open for as long as `file` is borrowed, and `info` has the size and the type that the call writes.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return None;
        }
        let index = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
        // All ones is how a disk says that the number does not fit.
        if index == u64::MAX {
            return None;
        }
        Identity::new(Kind::Short, info.dwVolumeSerialNumber.into(), index.into(), changed(file))
    }

    fn changed(file: &File) -> i64 {
        let none = FILE_BASIC_INFO { CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0, FileAttributes: 0 };
        // In steps of 100 ns since 1601
        ask(file, FileBasicInfo, none).map_or(0, |i| i.ChangeTime.saturating_sub(116_444_736_000_000_000).saturating_mul(100).max(0))
    }

    fn ask<T: Copy>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, mut info: T) -> Option<T> {
        // SAFETY: the handle is open for as long as `file` is borrowed, and the system writes at most `size_of::<T>()` bytes to `info`,
        // which is a plain struct of numbers that belongs to this class.
        let done = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), class, (&raw mut info).cast(), size_of::<T>() as u32) };
        (done != 0).then_some(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_two_kinds_are_never_the_same_file() {
        let new = |kind, changed| Identity::new(kind, 1, 2, changed).unwrap();
        let (usual, short) = (new(Kind::Usual, 5), new(Kind::Short, 5));
        assert!(usual.is_file(&usual) && usual.is(&usual) && short.is_file(&short) && short.is(&short));
        assert!(!usual.is_file(&short) && !short.is_file(&usual) && !usual.is(&short) && !short.is(&usual));
        // An old change is only trusted with the usual ones, and never without its time.
        assert!(usual.is_untouched(&usual) && !short.is_untouched(&short));
        let timeless = new(Kind::Usual, 0);
        assert!(timeless.is_file(&usual) && !timeless.is(&timeless) && !timeless.is_untouched(&timeless));
        assert!(Identity::new(Kind::Usual, 1, 0, 5).is_none(), "a disk that says 0 for every file");
    }

    #[test]
    fn one_file_by_every_way() {
        let dir = tempfile::tempdir().unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|name| dir.path().join(name));
        std::fs::write(&a, "1").unwrap();
        std::fs::hard_link(&a, &b).unwrap();
        std::fs::copy(&a, &c).unwrap();
        let of = identity(&a).unwrap();
        let open = Identity::of(&File::open(&a).unwrap()).unwrap();
        let at = Identity::at(&b, &std::fs::symlink_metadata(&b).unwrap()).unwrap();
        assert!(of.is(&open) && of.is(&at) && of.has_time() && !of.is_sure());
        assert!(!of.is_file(&identity(&c).unwrap()) && !of.is_file(&identity(dir.path()).unwrap()));
        assert!(identity(&dir.path().join("d")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_followed_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let [a, link] = ["a", "link"].map(|name| dir.path().join(name));
        std::fs::write(&a, "1").unwrap();
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let file = identity(&a).unwrap();
        assert!(identity(&link).unwrap().is_file(&file));
        assert!(!Identity::at(&link, &std::fs::symlink_metadata(&link).unwrap()).unwrap().is_file(&file));
    }

    #[cfg(windows)]
    #[test]
    fn windows_gives_both_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        std::fs::write(&path, "1").unwrap();
        let file = File::open(&path).unwrap();
        let (usual, short) = (numbers::usual(&file).unwrap(), numbers::short(&file).unwrap());
        assert!(!usual.is_file(&short) && identity(&path).unwrap().is(&usual) && numbers::short(&file).unwrap().is(&short));
    }
}
