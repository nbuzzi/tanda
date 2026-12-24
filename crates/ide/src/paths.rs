//! Which text can be the path of a file in the open folder. This is the first of two walls: it looks only at the text. The second one is at
//! the disk, where links are followed and the place that was really opened has to be inside of the folder.
use crate::protocol::{limit, Fault};

/// The parts of a path such as `src/a.tanda`. An empty path is the folder itself.
pub fn parts(path: &str) -> Result<Vec<&str>, Fault> {
    let refuse = |why: &str| Err(Fault::new("E_PATH", format!("the path {:?} {why}", path.chars().take(200).collect::<String>())));
    if path.len() > limit("pathBytes") {
        return refuse("is too long");
    }
    if path.is_empty() {
        return Ok(vec![]);
    }
    let parts: Vec<&str> = path.split('/').collect();
    for part in &parts {
        if part.is_empty() {
            return refuse("has an empty part, or begins or ends with /");
        }
        if *part == "." || *part == ".." {
            return refuse("has . or .. in it");
        }
        if part.contains('\0') {
            return refuse("has a zero character");
        }
        if let Some(why) = windows(part).filter(|_| cfg!(windows)) {
            return refuse(why);
        }
    }
    Ok(parts)
}

/// Why Windows would open something else than a file with this name.
fn windows(name: &str) -> Option<&'static str> {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered =
        |s: &str| (s.starts_with("COM") || s.starts_with("LPT")) && s.chars().count() == 4 && s.ends_with(|c| "0123456789¹²³".contains(c));
    if name.contains(['\\', ':']) {
        Some("has a character that leads somewhere else on Windows")
    } else if matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered(&stem) {
        Some("has the name of a device on Windows")
    } else if name.ends_with(['.', ' ']) {
        Some("has a part that ends in a dot or a space, which Windows drops")
    } else if name.contains(|c: char| c < ' ' || "<>\"|?*".contains(c)) {
        Some("has a character that Windows does not allow")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_as_text() {
        assert_eq!(parts("src/año nuevo.tanda").unwrap(), ["src", "año nuevo.tanda"]);
        assert!(parts("").unwrap().is_empty());
        for bad in ["/etc/passwd", "../x", "a/../../x", "a//b", "a/", "./a", "a\0b", &"x".repeat(4097)] {
            assert_eq!(parts(bad).unwrap_err().code, "E_PATH", "{bad:?}");
        }
    }

    #[test]
    fn names_that_windows_reads_differently() {
        for bad in ["C:", "a:stream", "a\\b", "..\\x", "nul", "COM1.txt", "x.", "x ", "a?b"] {
            assert!(windows(bad).is_some(), "{bad:?}");
        }
        for good in ["a.tanda", "null", ".env", "console.log", "a~1"] {
            assert!(windows(good).is_none(), "{good:?}");
        }
        assert_eq!(parts("C:/x").is_err(), cfg!(windows));
    }
}
