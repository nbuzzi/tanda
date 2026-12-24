//! Text files: how they are encoded, their line ends, and changes that leave everything else as it was.
use similar::{DiffOp, DiffTag};
use std::borrow::Cow;
use tanda_core::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

/// The text without its BOM, or None when it is not UTF-8 or UTF-16 with a BOM.
pub fn decode(bytes: &[u8]) -> Option<(Cow<'_, str>, Coding)> {
    let wide = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units = bytes.as_chunks::<2>().0.iter().map(|b| unit(*b));
        bytes.len().is_multiple_of(2).then(|| char::decode_utf16(units).collect::<Result<String, _>>().ok()).flatten()
    };
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => Some((Cow::Borrowed(std::str::from_utf8(rest).ok()?), Coding::Utf8Bom)),
        [0xff, 0xfe, 0, 0, ..] => None, // UTF-32
        [0xff, 0xfe, rest @ ..] => Some((Cow::Owned(wide(rest, u16::from_le_bytes)?), Coding::Utf16Le)),
        [0xfe, 0xff, rest @ ..] => Some((Cow::Owned(wide(rest, u16::from_be_bytes)?), Coding::Utf16Be)),
        _ => Some((Cow::Borrowed(std::str::from_utf8(bytes).ok()?), Coding::Utf8)),
    }
}

pub fn encode(text: &str, coding: Coding) -> Vec<u8> {
    let bare = if coding == Coding::Utf8 { text } else { text.strip_prefix('\u{feff}').unwrap_or(text) };
    match coding {
        Coding::Utf8 => bare.as_bytes().to_vec(),
        Coding::Utf8Bom => [b"\xef\xbb\xbf", bare.as_bytes()].concat(),
        Coding::Utf16Le => [0xff, 0xfe].into_iter().chain(bare.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        Coding::Utf16Be => [0xfe, 0xff].into_iter().chain(bare.encode_utf16().flat_map(u16::to_be_bytes)).collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    None,
    Lf,
    Crlf,
    Mixed,
}

pub fn ends(text: &str) -> Ends {
    let all = text.bytes().filter(|b| *b == b'\n').count();
    match (all, text.matches("\r\n").count()) {
        (0, _) => Ends::None,
        (_, 0) => Ends::Lf,
        (all, crlf) if all == crlf => Ends::Crlf,
        _ => Ends::Mixed,
    }
}

fn to_lf(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

fn to_crlf(text: &str) -> String {
    to_lf(text).replace('\n', "\r\n")
}

/// New text for a file that has `old` now: a file that only uses CRLF keeps doing so.
pub fn like(old: &str, new: &str) -> String {
    if ends(old) == Ends::Crlf {
        to_crlf(new)
    } else {
        new.to_string()
    }
}

/// Puts `new` in the place of `old`: once when `all` is false, and then `old` has to be there exactly once. Gives the text and how many.
pub fn replace(path: &str, raw: &str, old: &str, new: &str, all: bool) -> Result<(String, usize), Error> {
    let fail = |msg: String| Err(Error::new("R014", msg));
    if old.is_empty() {
        return fail(format!("the old text for {path} is empty"));
    }
    let (flat, old, plain) = (to_lf(raw), to_lf(old), to_lf(new));
    let spots: Vec<usize> = if all { flat.match_indices(&*old).map(|(at, _)| at).collect() } else { overlapping(&flat, &old) };
    if spots.is_empty() {
        return fail(format!("the old text is not in {path}{}", similar(&flat, &old)));
    }
    if !all && spots.len() > 1 {
        let shown: Vec<String> = spots.iter().take(20).map(|at| line_of(&flat, *at).to_string()).collect();
        let more = if spots.len() > 20 { ", ..." } else { "" };
        let lines = shown.join(", ");
        return fail(format!(
            "the old text is {} times in {path}, at lines {lines}{more}: add lines around it, or use edit_all",
            spots.len()
        ));
    }
    // Only the part that differs is replaced, so that lines which stay the same keep their line ends in a mixed file.
    let head: usize = old.chars().zip(plain.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let tail: usize =
        old[head..].chars().rev().zip(plain[head..].chars().rev()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let middle = &plain[head..plain.len() - tail];
    let style = ends(raw);
    let crlfs: Vec<usize> =
        if flat.len() == raw.len() { vec![] } else { raw.match_indices("\r\n").enumerate().map(|(i, (at, _))| at - i).collect() };
    let in_raw = |at: usize| at + crlfs.partition_point(|c| *c < at);
    let mut out = String::with_capacity(raw.len() + spots.len() * new.len());
    let mut done = 0;
    for spot in &spots {
        let (from, to) = (spot + head, spot + old.len() - tail);
        out.push_str(&raw[done..in_raw(from)]);
        done = in_raw(to);
        let crlf = match style {
            Ends::Crlf => true,
            Ends::Lf => false,
            Ends::None => ends(new) == Ends::Crlf,
            Ends::Mixed => {
                let near = flat[from..to].find('\n').map(|i| from + i).or_else(|| flat[..from].rfind('\n'));
                near.or_else(|| flat[to..].find('\n').map(|i| to + i)).is_some_and(|at| crlfs.binary_search(&at).is_ok())
            }
        };
        if crlf {
            out.push_str(&to_crlf(middle));
        } else {
            out.push_str(middle);
        }
    }
    out.push_str(&raw[done..]);
    Ok((out, spots.len()))
}

/// Counts "aa" twice in "aaa", because there it is not clear which one is meant.
fn overlapping(text: &str, part: &str) -> Vec<usize> {
    let step = part.chars().next().map_or(1, char::len_utf8);
    let (mut spots, mut from) = (vec![], 0);
    while let Some(at) = text[from..].find(part) {
        spots.push(from + at);
        from += at + step;
    }
    spots
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at].bytes().filter(|b| *b == b'\n').count() + 1
}

/// The lines that look most like `old`, with their numbers, as the end of a message.
fn similar(text: &str, old: &str) -> String {
    const SHOWN: usize = 8;
    let lines: Vec<&str> = text.lines().collect();
    let wanted: Vec<&str> = old.trim_matches('\n').lines().collect();
    let squeeze = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let show = |at: usize, count: usize| -> String {
        let end = (at + count.min(SHOWN)).min(lines.len());
        (at..end).map(|i| format!("\n{}: {}", i + 1, clip(lines[i]))).collect()
    };
    if lines.is_empty() || wanted.is_empty() {
        return if lines.is_empty() { ", which is empty".into() } else { String::new() };
    }
    let squeezed: Vec<String> = wanted.iter().map(|l| squeeze(l)).collect();
    if lines.len() >= wanted.len() && lines.len() <= 200_000 {
        let same = |at: &usize| squeezed.iter().zip(&lines[*at..]).all(|(a, b)| *a == squeeze(b));
        if let Some(at) = (0..=lines.len() - wanted.len()).find(same) {
            return format!("; these lines differ from it only in spaces:{}", show(at, wanted.len()));
        }
    }
    let wanted_pairs: Vec<Vec<u64>> = squeezed.iter().take(SHOWN).map(|l| pairs(l)).collect();
    let line_pairs: Vec<Vec<u64>> = lines.iter().take(20_000).map(|l| pairs(&squeeze(l))).collect();
    let score = |at: usize| {
        let sum: f64 = wanted_pairs.iter().enumerate().map(|(i, w)| line_pairs.get(at + i).map_or(0.0, |l| alike(w, l))).sum();
        sum / wanted_pairs.len() as f64
    };
    let mut best: Vec<(f64, usize)> = (0..line_pairs.len()).map(|at| (score(at), at)).filter(|(s, _)| *s >= 0.4).collect();
    best.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    best.truncate(if wanted.len() == 1 { 3 } else { 1 });
    if best.is_empty() {
        return ", and no line looks like it".into();
    }
    format!("; the most similar:{}", best.iter().map(|(_, at)| show(*at, wanted.len())).collect::<String>())
}

fn clip(line: &str) -> Cow<'_, str> {
    match line.char_indices().nth(200) {
        Some((at, _)) => Cow::Owned(format!("{}...", &line[..at])),
        None => Cow::Borrowed(line),
    }
}

/// Neighbouring characters, sorted.
fn pairs(line: &str) -> Vec<u64> {
    let chars: Vec<char> = line.chars().take(200).collect();
    let mut out: Vec<u64> = chars.windows(2).map(|w| (w[0] as u64) << 32 | w[1] as u64).collect();
    out.sort_unstable();
    out
}

/// 1 for the same pairs, 0 for none in common. Two lines without pairs count as the same.
fn alike(a: &[u64], b: &[u64]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (mut i, mut j, mut same) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => (i, j, same) = (i + 1, j + 1, same + 1),
        }
    }
    2.0 * same as f64 / (a.len() + b.len()) as f64
}

/// Lines added and removed, and a unified diff. None stands for a file that is not there.
pub fn diff(old: Option<(&str, &str)>, new: Option<(&str, &str)>) -> (usize, usize, String) {
    let (a, b) = (lines_of(old.map_or("", |o| o.1)), lines_of(new.map_or("", |n| n.1)));
    let ops = differences(&a, &b);
    let added = ops.iter().filter(|op| op.tag() != DiffTag::Equal).map(|op| op.new_range().len()).sum();
    let removed = ops.iter().filter(|op| op.tag() != DiffTag::Equal).map(|op| op.old_range().len()).sum();
    let name = |side: Option<(&str, &str)>, mark: &str| side.map_or("/dev/null".to_string(), |(path, _)| format!("{mark}/{path}"));
    (added, removed, unified(ops, &a, &b, &name(old, "a"), &name(new, "b")))
}

/// Each line with its end, which is LF, CR LF or CR.
fn lines_of(text: &str) -> Vec<&str> {
    if !text.contains('\r') {
        return text.split_inclusive('\n').collect();
    }
    let mut lines = vec![];
    for mut line in text.split_inclusive('\n') {
        while let Some(at) = line.find('\r').filter(|at| at + 1 < line.len() && line[at + 1..] != *"\n") {
            lines.push(&line[..=at]);
            line = &line[at + 1..];
        }
        lines.push(line);
    }
    lines
}

fn differences(a: &[&str], b: &[&str]) -> Vec<DiffOp> {
    let head = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (gone, new) = (a.len() - head - tail, b.len() - head - tail);
    // For large differences each line gets a number first, which takes longer than comparing a few lines.
    if gone.saturating_mul(new) <= 10_000 {
        return similar::capture_diff_slices(similar::Algorithm::Myers, a, b);
    }
    similar::TextDiff::configure().timeout(std::time::Duration::from_secs(2)).diff_slices(a, b).ops().to_vec()
}

/// The form of `diff -u`, with two lines around each change. Nothing when there is no change.
fn unified(ops: Vec<DiffOp>, a: &[&str], b: &[&str], old: &str, new: &str) -> String {
    let range = |start: usize, end: usize| match end - start {
        1 => format!("{}", start + 1),
        0 => format!("{start},0"),
        count => format!("{},{count}", start + 1),
    };
    let mut out = String::new();
    for hunk in similar::group_diff_ops(ops, 2) {
        let (Some(first), Some(last)) = (hunk.first(), hunk.last()) else { continue };
        if out.is_empty() {
            out = format!("--- {old}\n+++ {new}\n");
        }
        let before = range(first.old_range().start, last.old_range().end);
        out.push_str(&format!("@@ -{before} +{} @@\n", range(first.new_range().start, last.new_range().end)));
        let mut put = |mark: char, lines: &[&str]| {
            out.reserve(lines.iter().map(|line| line.len() + 1).sum());
            for line in lines {
                out.push(mark);
                out.push_str(line);
                if !line.ends_with(['\n', '\r']) {
                    out.push_str("\n\\ No newline at end of file\n");
                }
            }
        };
        for op in &hunk {
            if op.tag() == DiffTag::Equal {
                put(' ', &a[op.old_range()]);
            } else {
                put('-', &a[op.old_range()]);
                put('+', &b[op.new_range()]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(raw: &str, old: &str, new: &str) -> String {
        replace("f", raw, old, new, false).unwrap().0
    }

    #[test]
    fn codings_go_round() {
        for coding in [Coding::Utf8, Coding::Utf8Bom, Coding::Utf16Le, Coding::Utf16Be] {
            let bytes = encode("añ😀\r\n", coding);
            assert_eq!(decode(&bytes).unwrap(), (Cow::Borrowed("añ😀\r\n"), coding));
            assert_eq!(encode("", coding).len(), [0, 3, 2, 2][coding as usize]);
        }
        assert_eq!(encode("\u{feff}a", Coding::Utf8Bom), b"\xef\xbb\xbfa");
        for bad in [&b"caf\xe9"[..], b"\xff\xfea", b"\xff\xfe\x00\xd8", b"\xff\xfe\0\0a\0\0\0", b"\xef\xbb\xbf\xff"] {
            assert!(decode(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn edits_do_not_care_about_line_ends_and_keep_them() {
        assert_eq!(edit("a\r\nb\r\nc\r\n", "a\nb", "a\nx\ny"), "a\r\nx\r\ny\r\nc\r\n");
        assert_eq!(edit("a\nb\n", "a\r\nb", "a\r\nz"), "a\nz\n");
        // mixed: only what changes gets a new line end
        assert_eq!(edit("a\r\nb\nc\r\nd\n", "a\nb\nc", "a\nX\nc"), "a\r\nX\nc\r\nd\n");
        assert_eq!(edit("a\r\nb\nc\r\nd\n", "b\nc", "b\nn\nc"), "a\r\nb\nn\nc\r\nd\n");
        assert_eq!(edit("ñandú\r\nñu\n", "ñu", "ñoño"), "ñandú\r\nñoño\n");
        assert_eq!(edit("x", "x", "a\r\nb"), "a\r\nb");
        assert_eq!(edit("a\r\n", "a\n", ""), "");
        assert_eq!(edit("aXa", "aXa", "aa"), "aa");
        assert_eq!(edit("aa", "aa", "aXa"), "aXa");
    }

    #[test]
    fn edit_wants_exactly_one() {
        let e = replace("f", "aaa", "aa", "b", false).unwrap_err();
        assert!(e.msg.contains("2 times"), "{e}");
        let e = replace("f", "x\ny\nx\n", "x", "b", false).unwrap_err();
        assert_eq!((e.code, e.msg.contains("lines 1, 3")), ("R014", true), "{e}");
        assert_eq!(replace("f", "x\ny\r\nx\n", "x", "b\nb", true).unwrap(), ("b\nb\ny\r\nb\r\nb\n".into(), 2));
        assert_eq!(replace("f", "", "x", "", true).unwrap_err().code, "R014");
        assert_eq!(replace("f", "x", "", "y", true).unwrap_err().code, "R014");
    }

    #[test]
    fn shows_what_is_similar() {
        let text = "use std;\n\nfn total(rows: i64) -> i64 {\n    rows\n}\n";
        let e = replace("f", text, "fn totals(row: i64) -> i64 {", "", false).unwrap_err();
        assert!(e.msg.contains("3: fn total(rows: i64)"), "{e}");
        let e = replace("f", text, "fn total(rows: i64) -> i64 {\n  rows\n}", "", false).unwrap_err();
        assert!(e.msg.contains("only in spaces:\n3: fn total") && e.msg.contains("\n4:     rows\n5: }"), "{e}");
        let e = replace("f", text, "@@@@@", "", false).unwrap_err();
        assert!(e.msg.contains("no line looks like it"), "{e}");
    }

    #[test]
    fn diffs_count_lines() {
        let (added, removed, text) = diff(Some(("f", "a\nb\nc\nd\n")), Some(("f", "a\nb\nX\nc\nd\n")));
        assert_eq!((added, removed), (1, 0));
        assert!(text.starts_with("--- a/f\n+++ b/f\n@@ -1,4 +1,5 @@\n"), "{text}");
        assert!(diff(None, Some(("f", "a\n"))).2.starts_with("--- /dev/null\n+++ b/f\n"));
        assert_eq!(diff(Some(("f", "a")), Some(("f", "a"))), (0, 0, String::new()));
    }

    /// The same as the crate `similar` makes by itself, which takes longer.
    #[test]
    fn diffs_are_those_of_similar() {
        let mut state = 7u64;
        let mut next = |n: usize| {
            state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            (state >> 33) as usize % n
        };
        let mut large = 0;
        for round in 0..6000 {
            let (ends, words) = ([&["\n"][..], &["\r\n"], &["\n", "\r\n", "\r", "\n\r", ""]][round % 3], [2, 5, 400][next(3)]);
            let size = if round % 20 == 0 { 400 } else { 14 };
            let a: Vec<String> =
                (0..next(size)).map(|_| format!("{}{}", ["", "ñ", "x"][next(3)], next(words)) + ends[next(ends.len())]).collect();
            let mut b = a.clone();
            let changes = if next(4) == 0 { size } else { 4 };
            for _ in 0..next(changes) {
                let at = next(b.len() + 1);
                match next(3) {
                    0 if at < b.len() => drop(b.remove(at)),
                    1 if at < b.len() => b[at] = format!("{}{}", next(words), ends[next(ends.len())]),
                    _ => b.insert(at, format!("{}{}", next(words), ends[next(ends.len())])),
                }
            }
            let cut = |text: String| if round % 7 == 0 { text.trim_end().to_string() } else { text };
            let (a, b) = (cut(a.concat()), cut(b.concat()));
            let theirs = similar::TextDiff::configure().diff_lines(&a, &b);
            let count = |tag| theirs.iter_all_changes().filter(|c| c.tag() == tag).count();
            let text = theirs.unified_diff().context_radius(2).header("a/f", "b/f").to_string();
            large += usize::from(count(similar::ChangeTag::Delete) > 100);
            let ours = diff(Some(("f", &a)), Some(("f", &b)));
            assert_eq!(ours, (count(similar::ChangeTag::Insert), count(similar::ChangeTag::Delete), text), "{a:?} and {b:?}");
        }
        assert!(large > 5, "{large}");
    }
}
