//! Unified diffs, applied exactly. Hunks may have moved a little, but every line of context has to be there as written.
use crate::text::{ends, Ends};
use tanda_core::Error;

#[derive(Debug, Default)]
pub struct FilePatch {
    /// None when the patch creates the file
    pub from: Option<String>,
    /// None when it deletes the file
    pub to: Option<String>,
    /// The patch says itself that the file gets another name
    pub renamed: bool,
    pub hunks: Vec<Hunk>,
    /// Where it begins in the patch, from 1
    pub line: usize,
    named: bool,
    git: bool,
}

#[derive(Debug)]
pub struct Hunk {
    /// First line of the old file, from 1. Without old lines, the line after which the new ones go.
    start: usize,
    lines: Vec<Line>,
    line: usize,
}

#[derive(Debug)]
struct Line {
    op: u8,
    text: String,
    /// `\ No newline at end of file` follows
    open: bool,
}

/// How far from its place a hunk may be.
const REACH: usize = 200;

pub fn parse(patch: &str) -> Result<Vec<FilePatch>, Error> {
    let lines: Vec<&str> = patch.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let bad = |at: usize, msg: String| Error::new("R004", format!("line {} of the patch: {msg}", at + 1));
    let mut files: Vec<FilePatch> = vec![];
    let (mut i, mut after_hunk) = (0, false);
    while i < lines.len() {
        let line = lines[i];
        let git = files.last_mut().filter(|f| f.git && f.hunks.is_empty());
        if let Some(names) = line.strip_prefix("diff --git ") {
            let mut file = FilePatch { line: i + 1, git: true, ..Default::default() };
            if let Some(name) = same_name(names) {
                (file.from, file.to) = (Some(name.clone()), Some(name));
            }
            files.push(file);
        } else if line.starts_with("--- ") && lines.get(i + 1).is_some_and(|l| l.starts_with("+++ ")) {
            let (from, to) = (name(&line[4..]), name(&lines[i + 1][4..]));
            let (from, to) = (from.map_err(|m| bad(i, m))?, to.map_err(|m| bad(i + 1, m))?);
            let marked = |side: &Option<String>, mark: &str| side.as_ref().is_none_or(|s| s.starts_with(mark));
            let cut = marked(&from, "a/") && marked(&to, "b/");
            let strip = |side: Option<String>| side.map(|s| if cut { s[2..].to_string() } else { s });
            let (from, to) = (strip(from), strip(to));
            if from.is_none() && to.is_none() {
                return Err(bad(i, "both sides are /dev/null".into()));
            }
            match git.filter(|f| !f.named) {
                Some(file) => {
                    file.named = true;
                    if !file.renamed {
                        (file.from, file.to) = (from, to);
                    }
                }
                None => files.push(FilePatch { from, to, line: i + 1, named: true, ..Default::default() }),
            }
            i += 1;
        } else if line.starts_with("@@") {
            let Some(file) = files.last_mut().filter(|f| f.named) else {
                return Err(bad(i, "a hunk before the names of its file: --- a/path and +++ b/path".into()));
            };
            let (hunk, next) = hunk(&lines, i).map_err(|(at, msg)| bad(at, msg))?;
            file.hunks.push(hunk);
            (i, after_hunk) = (next, true);
            continue;
        } else if line.starts_with("GIT binary patch") || (line.starts_with("Binary files ") && line.ends_with(" differ")) {
            return Err(bad(i, "a change of a binary file cannot be applied".into()));
        } else if let Some(file) = git {
            let mode = |prefix: &str| line.strip_prefix(prefix).map(str::trim);
            if let Some(mode) = mode("new file mode ") {
                if mode != "100644" {
                    return Err(bad(i, format!("files of mode {mode} cannot be created by a patch")));
                }
                file.from = None;
            } else if mode("deleted file mode ").is_some() {
                file.to = None;
            } else if mode("old mode ").or(mode("copy from ")).is_some() {
                return Err(bad(i, "changes of mode and copies are not supported".into()));
            } else if let Some(from) = line.strip_prefix("rename from ") {
                (file.from, file.renamed) = (name(from).map_err(|m| bad(i, m))?, true);
            } else if let Some(to) = line.strip_prefix("rename to ") {
                (file.to, file.renamed) = (name(to).map_err(|m| bad(i, m))?, true);
            }
        } else if after_hunk && line != "-- " && line.starts_with(['+', '-', ' ', '\\']) {
            return Err(bad(i, "the hunk before has more lines than its header says".into()));
        }
        after_hunk &= line.is_empty();
        i += 1;
    }
    for file in &files {
        if file.from.is_none() && file.to.is_none() {
            return Err(bad(file.line - 1, "this file has no name".into()));
        }
        if file.hunks.is_empty() && !file.renamed && file.from.is_some() == file.to.is_some() {
            return Err(bad(file.line - 1, "this file has no changes".into()));
        }
    }
    if files.is_empty() {
        return Err(Error::new("R004", "the patch has no file: it needs --- a/path, +++ b/path and @@ -1,2 +1,2 @@"));
    }
    Ok(files)
}

/// `a/x y b/x y`, the only form in which both names can be told apart without quotes.
fn same_name(names: &str) -> Option<String> {
    if names.starts_with('"') {
        let half = names.len() / 2;
        let (a, b) = (names.get(..half)?, names.get(half + 1..)?);
        let (a, b) = (name(a).ok()??, name(b).ok()??);
        return (a.strip_prefix("a/")? == b.strip_prefix("b/")?).then(|| a[2..].to_string());
    }
    let half = names.len() / 2;
    let (a, b) = (names.get(..half)?.strip_prefix("a/")?, names.get(half + 1..)?.strip_prefix("b/")?);
    (a == b).then(|| a.to_string())
}

/// A name as git writes it: a tab begins a date, and special characters are escaped inside quotes. None for /dev/null.
fn name(text: &str) -> Result<Option<String>, String> {
    let text = text.split('\t').next().unwrap_or("").trim_end();
    let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) else {
        return match text {
            "" => Err("the name of the file is missing".into()),
            "/dev/null" => Ok(None),
            text => Ok(Some(text.to_string())),
        };
    };
    let (mut out, mut bytes) = (vec![], inner.bytes());
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        out.push(match bytes.next() {
            Some(b'n') => b'\n',
            Some(b't') => b'\t',
            Some(b'r') => b'\r',
            Some(c @ (b'"' | b'\\')) => c,
            Some(a @ b'0'..=b'3') => match (bytes.next(), bytes.next()) {
                (Some(b @ b'0'..=b'7'), Some(c @ b'0'..=b'7')) => (a - b'0') << 6 | (b - b'0') << 3 | (c - b'0'),
                _ => return Err(format!("cannot read the name {text}")),
            },
            _ => return Err(format!("cannot read the name {text}")),
        });
    }
    String::from_utf8(out).map(Some).map_err(|_| format!("the name {text} is not UTF-8"))
}

/// Reads the hunk whose header is at `at`, and gives the line after it.
fn hunk(lines: &[&str], at: usize) -> Result<(Hunk, usize), (usize, String)> {
    let range = |text: &str, mark: char| -> Option<(usize, usize)> {
        let text = text.strip_prefix(mark)?;
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let header = lines[at].strip_prefix("@@ ").and_then(|h| h.split_once(" @@")).and_then(|(h, _)| h.split_once(' '));
    let Some(((start, old), (_, new))) = header.and_then(|(a, b)| Some((range(a, '-')?, range(b.trim(), '+')?))) else {
        return Err((at, "a hunk begins with @@ -line,count +line,count @@".into()));
    };
    let mut hunk = Hunk { start, lines: vec![], line: at + 1 };
    let (mut left_old, mut left_new, mut i) = (old, new, at + 1);
    while left_old > 0 || left_new > 0 || lines.get(i).is_some_and(|l| l.starts_with('\\')) {
        let line = lines.get(i).copied().unwrap_or("@@");
        // An editor may have removed the space of an empty line of context.
        let (op, text) = if line.is_empty() && i + 1 < lines.len() {
            (b' ', "")
        } else {
            (line.as_bytes().first().copied().unwrap_or(0), line.get(1..).unwrap_or(""))
        };
        let fits = match op {
            b' ' => left_old > 0 && left_new > 0,
            b'-' => left_old > 0,
            b'+' => left_new > 0,
            b'\\' => !hunk.lines.is_empty(),
            _ => false,
        };
        if !fits {
            let (seen_old, seen_new) = (old - left_old, new - left_new);
            return Err((
                i.min(lines.len() - 1),
                format!("the hunk of line {} says {old} old and {new} new lines, and has {seen_old} and {seen_new} up to here", at + 1),
            ));
        }
        match op {
            b'\\' => {
                if let Some(last) = hunk.lines.last_mut() {
                    last.open = true;
                }
            }
            _ => hunk.lines.push(Line { op, text: text.to_string(), open: false }),
        }
        left_old -= usize::from(op == b' ' || op == b'-');
        left_new -= usize::from(op == b' ' || op == b'+');
        i += 1;
    }
    Ok((hunk, i))
}

/// The text after all hunks. Lines that they do not touch keep their line ends.
pub fn apply(path: &str, raw: &str, hunks: &[Hunk]) -> Result<String, Error> {
    let lines: Vec<(&str, &str)> = raw
        .split_inclusive('\n')
        .map(|l| match l.strip_suffix("\r\n") {
            Some(text) => (text, "\r\n"),
            None => l.strip_suffix('\n').map_or((l, ""), |text| (text, "\n")),
        })
        .collect();
    let style = ends(raw);
    let fail = |hunk: &Hunk, msg: String| Err(Error::new("R014", format!("{path}: the hunk of line {} of the patch {msg}", hunk.line)));
    let mut out = String::with_capacity(raw.len() + 256);
    let (mut next, mut moved) = (0usize, 0isize);
    let mut keep_open = false;
    for hunk in hunks {
        let old: Vec<&Line> = hunk.lines.iter().filter(|l| l.op != b'+').collect();
        let place = if old.is_empty() { hunk.start } else { hunk.start.max(1) - 1 };
        let wanted = place.saturating_add_signed(moved);
        let fits = |at: usize| {
            at >= next
                && at + old.len() <= lines.len()
                && old.iter().zip(&lines[at..]).all(|(l, (text, end))| l.text == *text && (!l.open || end.is_empty()))
        };
        let at = if fits(wanted) {
            wanted
        } else if old.is_empty() {
            return fail(hunk, format!("adds lines after line {}, and the file has {}", hunk.start, lines.len()));
        } else {
            let near: Vec<usize> =
                (wanted.saturating_sub(REACH)..=wanted.saturating_add(REACH).min(lines.len())).filter(|at| fits(*at)).collect();
            match near[..] {
                [at] => at,
                [] => return fail(hunk, format!("does not fit at line {}{}", wanted + 1, difference(&old, &lines, wanted, next))),
                _ => {
                    let places: Vec<String> = near.iter().take(10).map(|at| (at + 1).to_string()).collect();
                    return fail(
                        hunk,
                        format!("does not fit at line {}, and fits at lines {}: correct its line number", wanted + 1, places.join(", ")),
                    );
                }
            }
        };
        moved = at as isize - place as isize;
        let mut last = next.max(at).checked_sub(1);
        for (text, end) in &lines[next..at] {
            out.push_str(text);
            out.push_str(end);
        }
        let mut now = at;
        let end_here = |last: Option<usize>| match style {
            Ends::Crlf => "\r\n",
            Ends::Lf | Ends::None => "\n",
            Ends::Mixed => match last.or(Some(0)).and_then(|i| lines.get(i)) {
                Some((_, "")) | None => "\n",
                Some((_, end)) => end,
            },
        };
        let close = |out: &mut String, last| {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(end_here(last));
            }
        };
        for line in &hunk.lines {
            match line.op {
                b'+' => {
                    close(&mut out, last);
                    out.push_str(&line.text);
                    if !line.open {
                        out.push_str(end_here(last));
                    }
                }
                op => {
                    if op == b' ' {
                        close(&mut out, last);
                        out.push_str(lines[now].0);
                        out.push_str(lines[now].1);
                    }
                    last = Some(now);
                    now += 1;
                }
            }
        }
        let open = |l: &Line| l.open && l.op != b'-';
        if now < lines.len() && hunk.lines.iter().any(open) {
            return fail(hunk, "says that the file ends there, and it does not".into());
        }
        // A file without a last line end stays so, unless the patch talks about it.
        keep_open = now == lines.len() && lines.last().is_some_and(|l| l.1.is_empty()) && !hunk.lines.iter().any(|l| l.open);
        next = now;
    }
    for (text, end) in &lines[next..] {
        out.push_str(text);
        out.push_str(end);
    }
    if keep_open && out.ends_with('\n') {
        out.pop();
        if out.ends_with('\r') {
            out.pop();
        }
    }
    Ok(out)
}

/// The first line that is not as the patch says.
fn difference(old: &[&Line], lines: &[(&str, &str)], at: usize, next: usize) -> String {
    if at < next {
        return ", which a hunk before has changed already".into();
    }
    for (i, line) in old.iter().enumerate() {
        match lines.get(at + i) {
            None => return format!(": the file has only {} lines", lines.len()),
            Some((text, _)) if *text != line.text => {
                return format!(": line {} is {text:?}, and the patch says {:?}", at + i + 1, line.text);
            }
            Some((_, end)) if line.open && !end.is_empty() => return ": the file does not end there".into(),
            _ => {}
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(raw: &str, patch: &str) -> Result<String, Error> {
        apply("f", raw, &parse(patch)?[0].hunks)
    }

    const HEAD: &str = "--- a/f\n+++ b/f\n";

    #[test]
    fn applies_exactly_and_near() {
        let patch = format!("{HEAD}@@ -2,2 +2,3 @@\n b\n-c\n+C\n+D\n");
        assert_eq!(run("a\nb\nc\nd\n", &patch).unwrap(), "a\nb\nC\nD\nd\n");
        assert_eq!(run("x\ny\na\nb\nc\nd\n", &patch).unwrap(), "x\ny\na\nb\nC\nD\nd\n");
        let e = run("a\nb\nx\n", &patch).unwrap_err();
        assert!(e.code == "R014" && e.msg.contains("line 3 is \"x\""), "{e}");
        let e = run("b\nc\n-\nb\nc\n", &patch).unwrap_err();
        assert!(e.msg.contains("fits at lines 1, 4"), "{e}");
        assert!(run("a\n b\nc\nd\n", &patch).is_err(), "never fuzzy");
    }

    #[test]
    fn keeps_line_ends() {
        let patch = format!("{HEAD}@@ -1,3 +1,3 @@\n a\n-b\n+X\n c\n");
        assert_eq!(run("a\r\nb\r\nc\r\n", &patch).unwrap(), "a\r\nX\r\nc\r\n");
        assert_eq!(run("a\r\nb\nc\r\n", &patch).unwrap(), "a\r\nX\nc\r\n");
        assert_eq!(run("a\nb\nc", &patch).unwrap(), "a\nX\nc");
        assert_eq!(run("a\nb\nc", &patch.replace('\n', "\r\n")).unwrap(), "a\nX\nc");
    }

    #[test]
    fn last_line_end() {
        let adds = format!("{HEAD}@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+a\n");
        assert_eq!(run("a", &adds).unwrap(), "a\n");
        assert!(run("a\n", &adds).is_err());
        let takes = format!("{HEAD}@@ -1 +1 @@\n-a\n+a\n\\ No newline at end of file\n");
        assert_eq!(run("a\n", &takes).unwrap(), "a");
        assert!(run("a\nb\n", &takes).is_err());
        assert_eq!(run("a", &format!("{HEAD}@@ -1 +1,2 @@\n a\n+b\n")).unwrap(), "a\nb");
        assert_eq!(run("a", &format!("{HEAD}@@ -1,0 +2 @@\n+b\n")).unwrap(), "a\nb");
    }

    #[test]
    fn several_hunks_move_together() {
        let patch = format!("{HEAD}@@ -1,1 +1,2 @@\n a\n+1\n@@ -5,1 +6,1 @@\n-x\n+y\n");
        assert_eq!(run("0\na\nx\nc\nd\nx\n", &patch).unwrap(), "0\na\n1\nx\nc\nd\ny\n");
        assert!(run("a\nx\n", &format!("{HEAD}@@ -2 +2 @@\n-x\n+y\n@@ -1 +1 @@\n-a\n+b\n")).is_err());
    }

    #[test]
    fn reads_what_git_writes() {
        let files = parse(
            "From 1\nSubject: x\n\ndiff --git a/new.txt b/new.txt\nnew file mode 100644\nindex 0..1\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hi\n\
             diff --git a/e b/e\nnew file mode 100644\nindex 0..0\ndiff --git a/old b/old\ndeleted file mode 100644\n--- a/old\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n\
             diff --git a/p q b/r\nsimilarity index 100%\nrename from p q\nrename to \"\\303\\261\"\n-- \n2.40\n",
        )
        .unwrap();
        let names: Vec<_> = files.iter().map(|f| (f.from.as_deref(), f.to.as_deref(), f.hunks.len())).collect();
        assert_eq!(names, [(None, Some("new.txt"), 1), (None, Some("e"), 0), (Some("old"), None, 1), (Some("p q"), Some("ñ"), 0)]);
        assert_eq!(parse("--- src/f\t2026\n+++ src/f\n@@ -1 +1 @@\n-a\n+b\n").unwrap()[0].to.as_deref(), Some("src/f"));
    }

    #[test]
    fn refuses_what_is_broken() {
        for (patch, part) in [
            ("hello", "no file"),
            ("@@ -1 +1 @@\n-a\n+b\n", "before the names"),
            ("--- a/f\n+++ b/f\n", "no changes"),
            ("--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n a\n-b\n+c\n", "says 3 old"),
            ("--- a/f\n+++ b/f\n@@ -1 +1 @@\n-b\n+c\n+d\n", "more lines"),
            ("--- a/f\n+++ b/f\n@@ ... @@\n-b\n+c\n", "begins with"),
            ("diff --git a/x b/x\nold mode 100644\nnew mode 100755\n", "mode"),
            ("diff --git a/x b/x\nBinary files a/x and b/x differ\n", "binary"),
        ] {
            let e = parse(patch).unwrap_err();
            assert!(e.code == "R004" && e.msg.contains(part), "{patch:?}: {e}");
        }
    }

    #[test]
    fn undoes_our_own_diffs() {
        let texts =
            ["", "a\n", "a\nb\nc\nd\ne\nf\ng\nh\n", "x\nb\nc\nd\ne\nf\ng\ny\n", "a\nb", "b\na\nb\na\n", "-- a\n++ b\n", "++ b\n\n\n"];
        for a in texts {
            for b in texts.iter().filter(|b| **b != a) {
                let (_, _, patch) = crate::text::diff(Some(("f", a)), Some(("f", b)));
                assert_eq!(run(a, &patch).unwrap(), *b, "{patch}");
            }
        }
    }
}
