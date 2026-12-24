//! From what a program writes to one real place, and whether it may go there.
use std::path::{Component, Path, PathBuf, Prefix};
use tanda_core::Error;

pub const DANGLING: &str = "goes through a link that leads nowhere";

/// Two paths with the same key are the same file.
pub fn key(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_path_buf()
    }
}

/// With `/`, and relative to the project when it is inside.
pub fn shown(root: &Path, path: &Path) -> String {
    let text = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
    match text.is_empty() {
        true => ".".into(),
        false if cfg!(windows) => text.replace('\\', "/"),
        false => text.into_owned(),
    }
}

/// Is it this folder, or in it?
pub fn inside(path: &Path, folder: &Path) -> bool {
    if cfg!(windows) {
        key(path).starts_with(key(folder))
    } else {
        path.starts_with(folder)
    }
}

/// Our own notes about what to take back, and the folder that holds them. A program may not change them, in no spelling that some
/// disk takes for the same.
pub fn is_journal(root: &Path, path: &Path) -> bool {
    let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let (path, own) = (low(path), low(&root.join(crate::store::FOLDER)));
    path.starts_with(&own) || Some(&*path) == own.parent()
}

/// Why Windows would open something else than a file with this name.
pub fn windows_trouble(name: &str) -> Option<&'static str> {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered =
        |s: &str| (s.starts_with("COM") || s.starts_with("LPT")) && s.chars().count() == 4 && s.ends_with(|c| "0123456789¹²³".contains(c));
    if name.contains(':') {
        Some("has a colon, which opens a hidden stream on Windows")
    } else if matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered(&stem) {
        Some("is the name of a device on Windows")
    } else if name.ends_with(['.', ' ']) {
        Some("ends in a dot or space, which Windows drops")
    } else if name.contains(|c: char| c < ' ' || "<>\"|?*".contains(c)) {
        Some("has a character that Windows does not allow")
    } else {
        None
    }
}

/// `held` says what the program itself has put at a path, if anything: links on the disk do not count there.
/// Links are followed, except the last part when `follow` is false. What does not exist yet is fine.
pub fn resolve(root: &Path, text: &str, follow: bool, held: &dyn Fn(&Path) -> Option<PathBuf>) -> Result<PathBuf, Error> {
    let refuse = |why: &str| Err(Error::new("R010", format!("the path {text:?} {why}")));
    if text.is_empty() || text.contains('\0') {
        return refuse(if text.is_empty() { "is empty" } else { "has a zero character" });
    }
    let parts: Vec<Component> = Path::new(text).components().collect();
    if let Some(Component::Prefix(prefix)) = parts.first() {
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(..)) || !Path::new(text).has_root() {
            return refuse("has a form that is not accepted: write C:/folder/file");
        }
    }
    if let Some(path) = as_written(root, &parts, held).filter(|_| follow) {
        return Ok(path);
    }
    let mut out = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        match part {
            Component::Prefix(prefix) => out = PathBuf::from(prefix.as_os_str()),
            Component::RootDir => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => {
                let name = name.to_str().unwrap_or("");
                if let Some(why) = windows_trouble(name).filter(|_| cfg!(windows)) {
                    return refuse(why);
                }
                out.push(name);
                if let Some(path) = held(&out) {
                    out = path;
                } else if follow || i + 1 < parts.len() {
                    let link = matches!(std::fs::symlink_metadata(&out), Ok(meta) if meta.is_symlink());
                    if link || (cfg!(windows) && name.contains('~')) {
                        out = match dunce::canonicalize(&out) {
                            Ok(path) => path,
                            Err(_) if !link => out,
                            Err(_) => return refuse(DANGLING),
                        };
                    }
                }
            }
        }
    }
    Ok(real_case(out, follow, held))
}

/// The usual case on Windows, with one question to the system in the place of one for each part, where each costs as much as opening a
/// file: no part is a link when the real path is the one that is written. None says nothing.
fn as_written(root: &Path, parts: &[Component], held: &dyn Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let mut out = root.to_path_buf();
    for part in parts {
        match part {
            Component::CurDir => {}
            Component::Normal(name) if windows_trouble(name.to_str()?).is_none() => {
                out.push(name);
                if held(&out).is_some() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    dunce::canonicalize(&out).ok().filter(|real| key(real) == key(&out))
}

/// Where the case of letters does not matter, the names as they are on the disk.
fn real_case(path: PathBuf, follow: bool, held: &dyn Fn(&Path) -> Option<PathBuf>) -> PathBuf {
    if !cfg!(any(windows, target_os = "macos")) || held(&path).is_some() {
        return path;
    }
    for known in path.ancestors().skip(usize::from(!follow)) {
        if let (Ok(real), Ok(rest)) = (dunce::canonicalize(known), path.strip_prefix(known)) {
            return if rest.as_os_str().is_empty() { real } else { real.join(rest) };
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_windows_reads_differently() {
        for bad in ["CON", "nul", "NUL.txt", "com1.log", "a:b", "x.", "x ", "Aux .c", "a?b", "conin$", "LPT²"] {
            assert!(windows_trouble(bad).is_some(), "{bad}");
        }
        for good in ["CONFIG", "com10", "a.b.c", ".gitignore", "null", "console.log", "COM", "ñ"] {
            assert!(windows_trouble(good).is_none(), "{good}");
        }
    }

    #[test]
    fn shows_paths_from_the_project() {
        let root = Path::new("/p/x");
        assert_eq!(shown(root, Path::new("/p/x/a/b")), "a/b");
        assert_eq!(shown(root, root), ".");
        assert_eq!(shown(root, Path::new("/p/xy")).trim_start_matches('/'), "p/xy");
        assert!(is_journal(root, Path::new("/p/x/.TANDA/undo/1")));
        assert!(!is_journal(root, Path::new("/p/x/.tanda/notes")));
        assert!(is_journal(root, Path::new("/p/x/.tanda")));
        assert!(!inside(Path::new("/p/xy"), root) && inside(root, root));
    }
}
