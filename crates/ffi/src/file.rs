//! Which file it is, whatever path leads to it.
use std::io;
use std::path::Path;

/// The number of the disk, and that of the file on it. The same for all names of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity(u64, u64);

/// Follows links. Also for folders. An error on a disk that has no such numbers.
#[cfg(unix)]
pub fn identity(path: &Path) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map(|meta| Identity(meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub fn identity(path: &Path) -> io::Result<Identity> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS};
    // Without any right to its contents, so nobody who has it open is in the way. The flag is for folders.
    let file = std::fs::File::options().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
    // SAFETY: numbers only, for which zeros are values.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open until the end of this function, and `info` has the size and the type that the call writes.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    match u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow) {
        0 => Err(io::ErrorKind::Unsupported.into()),
        index => Ok(Identity(info.dwVolumeSerialNumber.into(), index)),
    }
}

#[cfg(not(any(unix, windows)))]
pub fn identity(_: &Path) -> io::Result<Identity> {
    Err(io::ErrorKind::Unsupported.into())
}
