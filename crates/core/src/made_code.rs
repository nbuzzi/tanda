//! Where `tanda` keeps code that it made, so that the next run of the same program need not make it again.
//!
//! What lies there is run as it is. So no program may read or write there, whatever it is allowed: the host asks `is_in` for each path.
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
            return if rest.as_os_str().is_empty() { there } else { there.join(rest) };
        }
    }
    path.to_path_buf()
}

/// Whether `path` is the folder of `folder`, or lies in it
pub fn is_in(path: &Path) -> bool {
    // Windows does not tell `Code` and `code` apart.
    let same = |p: &Path| if cfg!(windows) { PathBuf::from(p.to_string_lossy().to_lowercase()) } else { p.to_path_buf() };
    let path = same(path);
    folder().is_some_and(|folder| path.starts_with(same(&folder)) || path.starts_with(same(&real(&folder))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_in_the_folder_is_known() {
        let Some(folder) = folder() else { return };
        assert!(is_in(&folder) && is_in(&folder.join("a.so")));
        assert!(!is_in(folder.parent().unwrap()) && !is_in(&folder.with_file_name("codes")));
    }
}
