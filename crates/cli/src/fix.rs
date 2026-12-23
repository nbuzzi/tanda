//! `tanda check --fix`: puts the repairs that the messages propose into the file.
use std::io;
use std::path::Path;
use tanda_core::{Diag, Fix};

/// Repairs until nothing can be repaired any more. `check` gives the messages for a text.
pub fn repair(source: &str, check: impl Fn(&str) -> Vec<Diag>) -> String {
    let mut seen = vec![source.to_string()];
    // A repair can uncover the next error, and two of them could undo each other.
    while let Some(next) = seen.last().and_then(|text| apply(text, &check(text))) {
        if seen.contains(&next) || seen.len() > 20 {
            break;
        }
        seen.push(next);
    }
    seen.pop().unwrap_or_default()
}

/// None when there is nothing to repair. Of repairs that overlap, the first counts.
fn apply(source: &str, diags: &[Diag]) -> Option<String> {
    let mut fixes: Vec<&Fix> = diags.iter().filter_map(|d| d.fix.as_ref()).collect();
    fixes.sort_by_key(|f| (f.span.start, f.span.end));
    fixes.dedup();
    let (mut out, mut at, mut last) = (String::new(), 0, None);
    for fix in fixes {
        let (start, end) = (fix.span.start as usize, fix.span.end as usize);
        let same_place = last == Some((start, end));
        if start < at || same_place || end < start || source.get(start..end).is_none() {
            continue;
        }
        out.push_str(&source[at..start]);
        let windows = source.contains("\r\n") && !fix.text.contains('\r');
        out.push_str(&if windows { fix.text.replace('\n', "\r\n") } else { fix.text.clone() });
        (at, last) = (end, Some((start, end)));
    }
    last?;
    out.push_str(&source[at..]);
    Some(out)
}

/// Replaces a file through another one next to it, so that it is never half written.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let path = path.canonicalize()?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let new = path.with_file_name(name);
    let done = std::fs::write(&new, text)
        .and_then(|()| std::fs::set_permissions(&new, std::fs::metadata(&path)?.permissions()))
        .and_then(|()| std::fs::rename(&new, &path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanda_core::Span;

    fn fix(start: usize, end: usize, text: &str) -> Diag {
        Diag::new("C010", Span::new(start, end), "x").fix(Span::new(start, end), text)
    }

    #[test]
    fn applies_all_that_do_not_overlap() {
        assert_eq!(apply("abc def", &[fix(4, 7, "x"), fix(0, 3, "yy")]).unwrap(), "yy x");
        assert_eq!(apply("abc def", &[fix(0, 3, "1"), fix(2, 5, "2")]).unwrap(), "1 def");
        // The same line proposed twice goes in once
        assert_eq!(apply("w()", &[fix(0, 0, "needs write\n"), fix(0, 0, "needs write\n")]).unwrap(), "needs write\nw()");
        assert_eq!(apply("a\r\nb", &[fix(0, 0, "n\n")]).unwrap(), "n\r\na\r\nb");
        // Places that do not exist, or inside of a character
        assert_eq!(apply("ñ", &[fix(1, 2, "x")]), None);
        assert_eq!(apply("a", &[fix(5, 9, "x")]), None);
        assert_eq!(apply("a", &[Diag::new("C010", Span::new(0, 1), "x")]), None);
    }

    #[test]
    fn goes_on_until_it_is_clean_and_never_in_circles() {
        let check = |text: &str| match text {
            "a" => vec![fix(0, 1, "b")],
            "b" => vec![fix(0, 1, "c")],
            _ => vec![],
        };
        assert_eq!(repair("a", check), "c");
        let circle = |text: &str| vec![fix(0, 1, if text == "a" { "b" } else { "a" })];
        assert_eq!(repair("a", circle), "b");
        assert!(repair("", |_| vec![fix(0, 0, "x")]).len() <= 20);
    }

    #[test]
    fn replaces_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.tanda");
        std::fs::write(&path, "old").unwrap();
        replace(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(replace(&dir.path().join("none"), "x").is_err());
    }
}
