//! From what a program writes to one real place, and whether it may go there.
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf, Prefix};
use tanda_core::Error;

pub const DANGLING: &str = "goes through a link that leads nowhere";

/// Two paths with the same key are the same file.
pub fn key(path: &Path) -> Cow<'_, Path> {
    if cfg!(windows) {
        Cow::Owned(PathBuf::from(path.to_string_lossy().to_lowercase()))
    } else {
        Cow::Borrowed(path)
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

/// A folder that a computer shares: the names of both. To look into it is to use the network.
pub type Share = (String, String);

/// The share in which a path of Windows is, such as `//server/share/file`
pub fn share(path: &Path) -> Option<Share> {
    let low = |name: &std::ffi::OsStr| name.to_string_lossy().to_lowercase();
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => Some((low(server), low(share))),
            _ => None,
        },
        _ => None,
    }
}

/// `dunce::canonicalize`, for a path where something can be replaced or moved at this moment. Windows finds the file first and asks
/// for its name afterwards. When somebody gives the path another file in between, the name is that of the old one: a place in
/// `$Extend/$Deleted`, or wherever it was moved to. So an answer that is not the path as it was asked counts only when the path leads
/// to the same file before and after it. It is judged like any other answer, and so is the last one when the file never stays.
#[cfg(windows)]
pub fn real(path: &Path) -> std::io::Result<PathBuf> {
    match dunce::canonicalize(path) {
        Ok(found) if found.as_os_str() != path.as_os_str() => real_while_it_stays(path),
        found => found,
    }
}

/// Elsewhere the name of a file is found on the way to it, so it cannot be that of another one.
#[cfg(not(windows))]
pub fn real(path: &Path) -> std::io::Result<PathBuf> {
    dunce::canonicalize(path)
}

#[cfg(windows)]
fn real_while_it_stays(path: &Path) -> std::io::Result<PathBuf> {
    let there = || crate::disk::pin(path).map_err(|e| e.kind());
    let same_name = |a: &Path, b: &Path| a.as_os_str() == b.as_os_str();
    let (mut looks, mut last) = (0, None::<PathBuf>);
    loop {
        // Open until the end of this look, so that no new file can get its number meanwhile.
        let before = there();
        let found = dunce::canonicalize(path);
        let stays = match (&before, &there(), &found) {
            (_, _, Ok(name)) if same_name(name, path) => true,
            // Without numbers for files, only the same answer twice in a row says that the file stayed.
            (Ok(a), Ok(b), Ok(name)) => crate::disk::same_file(a, b).unwrap_or_else(|| last.as_deref().is_some_and(|l| same_name(l, name))),
            // Nothing to open, again and again. An answer between two such looks was about a file that is gone.
            (Err(a), Err(b), Err(_)) => a == b,
            _ => false,
        };
        looks += 1;
        if stays || looks == LOOKS {
            return found;
        }
        last = found.ok();
    }
}

/// How often `real` looks again, and `resolve` at a link that for a moment seems to lead nowhere. Far more than a replaced file needs.
const LOOKS: usize = 100;

/// Where a link leads. While what is there is replaced, Windows may say for a moment that there is nothing.
fn end_of_link(path: &Path) -> std::io::Result<PathBuf> {
    let mut found = real(path);
    for _ in 0..LOOKS {
        if !cfg!(windows) || found.is_ok() {
            break;
        }
        std::thread::yield_now();
        found = real(path);
    }
    found
}

/// What the disk has at a path, as someone saw it who looked a moment ago, so that the next one does not look again.
pub type Seen = Option<std::io::Result<std::fs::Metadata>>;

/// `held` says what the program itself has put at a path, if anything: links on the disk do not count there.
/// Links are followed, except the last part when `follow` is false. What does not exist yet is fine.
/// Where a path begins with a share that is not one of `shares`, nothing is looked at: not even the question may leave this computer.
pub fn resolve(root: &Path, text: &str, follow: bool, shares: &[Share], held: &dyn Fn(&Path) -> Option<PathBuf>) -> Result<PathBuf, Error> {
    resolve_seen(root, text, follow, shares, held).map(|(path, _)| path)
}

/// As `resolve`, with what it saw at the place itself when its last look was there.
pub fn resolve_seen(
    root: &Path,
    text: &str,
    follow: bool,
    shares: &[Share],
    held: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Result<(PathBuf, Seen), Error> {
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
    let near = share(Path::new(text)).is_none_or(|s| shares.contains(&s));
    let mut out = root.to_path_buf();
    let mut seen = None;
    for (i, part) in parts.iter().enumerate() {
        // Whatever was seen, it was at a path that is now left.
        seen = None;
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
                } else if near && (follow || i + 1 < parts.len()) {
                    let look = std::fs::symlink_metadata(&out);
                    let link = matches!(&look, Ok(meta) if meta.is_symlink());
                    if link || (cfg!(windows) && name.contains('~')) {
                        out = match if link { end_of_link(&out) } else { real(&out) } {
                            Ok(path) => path,
                            Err(_) if !link => out,
                            Err(_) => return refuse(DANGLING),
                        };
                    } else {
                        seen = Some(look);
                    }
                }
            }
        }
    }
    // In a share that is not allowed nothing was looked at, and nothing is.
    if !near || !cfg!(any(windows, target_os = "macos")) {
        return Ok((out, seen));
    }
    let real = real_case(out.clone(), follow, held);
    // Another spelling is another path to ask about.
    Ok(if real == out { (real, seen) } else { (real, None) })
}

/// Where the case of letters does not matter, the names as they are on the disk.
fn real_case(path: PathBuf, follow: bool, held: &dyn Fn(&Path) -> Option<PathBuf>) -> PathBuf {
    if !cfg!(any(windows, target_os = "macos")) || held(&path).is_some() {
        return path;
    }
    for known in path.ancestors().skip(usize::from(!follow)) {
        if let (Ok(there), Ok(rest)) = (real(known), path.strip_prefix(known)) {
            return if rest.as_os_str().is_empty() { there } else { there.join(rest) };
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
