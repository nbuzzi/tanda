//! Which file it is, whatever path leads to it.
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Which file it is, and when it was changed the last time in any way. Nobody can set that time back, as they can with the other one.
#[derive(Debug, Clone, Copy)]
pub struct Identity {
    disk: u64,
    file: u64,
    /// Nanoseconds since 1970
    changed: i64,
    /// It was looked at some time after that change. Right after it another one could get the same time.
    sure: bool,
}

impl Identity {
    /// Is it this file, under any of its names?
    pub fn is_file(&self, other: &Identity) -> bool {
        (self.disk, self.file) == (other.disk, other.file)
    }

    /// Has nobody touched this file since then? No is only a perhaps.
    pub fn is_untouched(&self, now: &Identity) -> bool {
        self.sure && self.is_file(now) && self.changed == now.changed
    }

    fn new(disk: u64, file: u64, changed: i64) -> Option<Identity> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        (file != 0).then_some(Identity { disk, file, changed, sure: changed > 0 && now.saturating_sub(changed) > 2_000_000_000 })
    }
}

/// Follows links. Also for folders. None when it is not there, and on a disk that has no such numbers.
#[cfg(unix)]
pub fn identity(path: &Path) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Identity::new(meta.dev(), meta.ino(), meta.ctime().saturating_mul(1_000_000_000).saturating_add(meta.ctime_nsec()))
}

#[cfg(windows)]
pub fn identity(path: &Path) -> Option<Identity> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;
    // It asks for no contents, so nobody who has it open is in the way. The flag is for folders.
    let file = std::fs::File::options().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).ok()?;
    // These numbers and not those of `FileIdInfo`, because a disk gives them through the network too, as in //localhost/C$/x.
    // SAFETY: numbers only, for which zeros are values.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open until the end of this function, and `info` has the size and the type that the call writes.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
        return None;
    }
    let mut times = FILE_BASIC_INFO { CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0, FileAttributes: 0 };
    let size = std::mem::size_of_val(&times) as u32;
    // SAFETY: the same, and `size` is that of what it writes into.
    let known = unsafe { GetFileInformationByHandleEx(file.as_raw_handle() as _, FileBasicInfo, (&raw mut times).cast(), size) } != 0;
    // In steps of 100 ns since 1601
    let changed = if known { times.ChangeTime.saturating_sub(116_444_736_000_000_000).saturating_mul(100) } else { 0 };
    let index = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    Identity::new(info.dwVolumeSerialNumber.into(), index, changed)
}

#[cfg(not(any(unix, windows)))]
pub fn identity(_: &Path) -> Option<Identity> {
    let _ = Identity::new;
    None
}
