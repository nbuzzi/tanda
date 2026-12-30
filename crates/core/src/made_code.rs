//! Where `tanda` keeps code that it made, so that the next run of the same program need not make it again.
//!
//! What lies there is run as it is. So no program may read or write there, whatever it is allowed: the host asks `is_in` for each path. And
//! as a file that is replaced keeps its mode, no program may move a folder that the code lies in, to change it where it may, and back: the
//! host asks `lies_in` before it moves or removes anything.
//! `crates/native` also loads nothing that its owner could write, which a program cannot make, as it cannot say the mode of a file.
use std::path::{Path, PathBuf};

/// `tanda/code` in the folder for caches of this user: `XDG_CACHE_HOME`, or `.cache` in `HOME`, and `LOCALAPPDATA` on Windows. None
/// without a full path to one.
pub fn folder() -> Option<PathBuf> {
    let full = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let caches = if cfg!(windows) {
        full("LOCALAPPDATA")?
    } else {
        full("XDG_CACHE_HOME").or_else(|| full("HOME").map(|home| home.join(".cache")))?
    };
    Some(caches.join("tanda").join("code"))
}

/// The path with the links of as much of it as is there followed, which is how the host names what a program asks for
fn real(path: &Path) -> PathBuf {
    for known in path.ancestors() {
        if let (Ok(there), Ok(rest)) = (known.canonicalize(), path.strip_prefix(known)) {
            // The host writes paths of a disk without this beginning of Windows.
            let there = match there.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|text| text.get(1..2) == Some(":")) {
                Some(plain) => PathBuf::from(plain),
                None => there,
            };
            return if rest.as_os_str().is_empty() { there } else { there.join(rest) };
        }
    }
    path.to_path_buf()
}

/// The path, and the folder of `folder` as it is named and as it is on the disk, in a form in which they can be compared
fn compared(path: &Path) -> Option<(PathBuf, [PathBuf; 2])> {
    // Windows does not tell `Code` and `code` apart.
    let same = |p: &Path| if cfg!(windows) { PathBuf::from(p.to_string_lossy().to_lowercase()) } else { p.to_path_buf() };
    let folder = folder()?;
    Some((same(path), [same(&folder), same(&real(&folder))]))
}

/// Whether `path` is the folder of `folder`, or lies in it
pub fn is_in(path: &Path) -> bool {
    compared(path).is_some_and(|(path, folders)| folders.iter().any(|folder| path.starts_with(folder)))
}

/// Whether the folder of `folder` lies in `path`, or is it: moving `path` moves the code.
pub fn lies_in(path: &Path) -> bool {
    compared(path).is_some_and(|(path, folders)| folders.iter().any(|folder| folder.starts_with(&path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_in_the_folder_is_known() {
        let Some(folder) = folder() else { return };
        assert!(is_in(&folder) && is_in(&folder.join("a.so")));
        assert!(!is_in(folder.parent().unwrap()) && !is_in(&folder.with_file_name("codes")));
        assert!(lies_in(&folder) && lies_in(folder.parent().unwrap()));
        assert!(!lies_in(&folder.join("a.so")) && !lies_in(&folder.with_file_name("codes")));
    }
}
