//! Text files: how they are encoded, their line ends, and changes that leave everything else as it was.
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
    let (all, _, crlf) = line_ends(text.as_bytes());
    match (all, crlf) {
        (0, _) => Ends::None,
        (_, 0) => Ends::Lf,
        (all, crlf) if all == crlf => Ends::Crlf,
        _ => Ends::Mixed,
    }
}

/// How many `\n` and how many `\r` a text has, and how many of them stand together as `\r\n`.
fn line_ends(text: &[u8]) -> (usize, usize, usize) {
    // In pieces whose count fits into a byte, which the processor does many at a time.
    let count = |byte: u8| text.chunks(255).map(|part| part.iter().fold(0u8, |n, c| n + u8::from(*c == byte)) as usize).sum::<usize>();
    let (feeds, returns) = (count(b'\n'), count(b'\r'));
    // Most texts have no `\r` at all, and then there are no pairs to look for.
    let both = if feeds > 0 && returns > 0 { text.windows(2).filter(|pair| pair == b"\r\n").count() } else { 0 };
    (feeds, returns, both)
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
    let diff = compare(old.map_or("", |o| o.1), new.map_or("", |n| n.1));
    let (added, removed) = tally(&diff);
    let name = |side: Option<(&str, &str)>, mark: &str| side.map_or("/dev/null".to_string(), |(path, _)| format!("{mark}/{path}"));
    let text = diff.unified_diff().context_radius(2).header(&name(old, "a"), &name(new, "b")).to_string();
    (added, removed, text)
}

type Compared<'a> = similar::TextDiff<'a, 'a, 'a, str>;

fn compare<'a>(old: &'a str, new: &'a str) -> Compared<'a> {
    similar::TextDiff::configure().timeout(std::time::Duration::from_secs(2)).diff_lines(old, new)
}

fn tally(diff: &Compared) -> (usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => added += 1,
            similar::ChangeTag::Delete => removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

/// Lines added and removed, the same numbers as `diff` gives, for when nobody reads the diff itself.
///
/// Both are fixed by the shortest way from one text to the other, so only its length is looked for, and only between the first and
/// the last line that differ. Texts that have little in common are left to `diff`, which gives up after a while.
pub fn count(old: &str, new: &str) -> (usize, usize) {
    if old.is_empty() || new.is_empty() {
        return (count_lines(new), count_lines(old));
    }
    let (a, b) = (old.as_bytes(), new.as_bytes());
    // A line feed always ends a line, so what stands before the last one that both begin with is the same lines in both.
    let same = same_start(a, b);
    let head = a[..same].iter().rposition(|c| *c == b'\n').map_or(0, |at| at + 1);
    let (a, b) = (&a[head..], &b[head..]);
    let same = same_end(a, b);
    let tail = a[a.len() - same..].iter().position(|c| *c == b'\n').map_or(0, |at| same - at - 1);
    let (a, b) = (lines(&a[..a.len() - tail]), lines(&b[..b.len() - tail]));
    let steps = match a.is_empty() || b.is_empty() {
        true => Some(a.len() + b.len()),
        false => distance(&a, &b, 4 * (old.len() + new.len() - 2 * (head + tail)) + 4096),
    };
    match steps {
        Some(steps) => ((steps + b.len() - a.len()) / 2, (steps + a.len() - b.len()) / 2),
        None => tally(&compare(old, new)),
    }
}

/// How many bytes both begin with, and end with.
fn same_start(a: &[u8], b: &[u8]) -> usize {
    let whole = 64 * a.as_chunks::<64>().0.iter().zip(b.as_chunks::<64>().0).take_while(|(x, y)| x == y).count();
    whole + a[whole..].iter().zip(&b[whole..]).take_while(|(x, y)| x == y).count()
}

fn same_end(a: &[u8], b: &[u8]) -> usize {
    let whole = 64 * a.as_rchunks::<64>().1.iter().rev().zip(b.as_rchunks::<64>().1.iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[..a.len() - whole], &b[..b.len() - whole]);
    whole + a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count()
}

/// The lines as `similar` cuts them: each with its end, which is `\n`, `\r\n` or a `\r` alone.
fn lines(mut text: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::with_capacity(text.len() / 64 + 1);
    while let Some(at) = line_end(text) {
        let end = at + if text[at..].starts_with(b"\r\n") { 2 } else { 1 };
        out.push(&text[..end]);
        text = &text[end..];
    }
    if !text.is_empty() {
        out.push(text);
    }
    out
}

/// Where the first `\n` or `\r` is, looked for eight bytes at a time.
fn line_end(text: &[u8]) -> Option<usize> {
    const ONES: u64 = u64::MAX / 255;
    // Marks the bytes that are zero. Above the first of them it may mark too much, and only the first one is used.
    let zeros = |word: u64| word.wrapping_sub(ONES) & !word & (ONES << 7);
    let (words, rest) = text.as_chunks::<8>();
    for (i, word) in words.iter().enumerate() {
        let word = u64::from_le_bytes(*word);
        let found = zeros(word ^ (ONES * b'\n' as u64)) | zeros(word ^ (ONES * b'\r' as u64));
        if found != 0 {
            return Some(8 * i + found.trailing_zeros() as usize / 8);
        }
    }
    rest.iter().position(|c| matches!(c, b'\n' | b'\r')).map(|at| 8 * words.len() + at)
}

fn count_lines(text: &str) -> usize {
    let text = text.as_bytes();
    let (feeds, returns, both) = line_ends(text);
    feeds + returns - both + usize::from(text.last().is_some_and(|c| !matches!(c, b'\n' | b'\r')))
}

/// How many lines have to go and to come to make `b` out of `a`, by Myers: for every number of steps, how far each diagonal gets.
/// None when finding it out takes more than `budget`, counted in lines compared and in their bytes.
fn distance(a: &[&[u8]], b: &[&[u8]], mut budget: usize) -> Option<usize> {
    const NONE: isize = -1;
    let (n, m) = (a.len() as isize, b.len() as isize);
    let middle = n + m + 1;
    // The furthest line of `a` reached on each diagonal, where diagonal k has line x of `a` beside line x - k of `b`.
    let mut far = vec![NONE; 2 * middle as usize + 1];
    for steps in 0..=n + m {
        for k in (-steps..=steps).step_by(2) {
            budget = budget.checked_sub(1)?;
            let at = |k: isize| (middle + k) as usize;
            let (right, down) = (far[at(k - 1)], far[at(k + 1)]);
            let mut x = match steps {
                0 => 0,
                // One line of `a` goes, or one line of `b` comes, from where the neighbours got with one step less.
                _ => {
                    (if right != NONE && right < n { right + 1 } else { NONE }).max(if down != NONE && down - k <= m { down } else { NONE })
                }
            };
            if x != NONE {
                while x < n && x - k < m {
                    let (one, other) = (a[x as usize], b[(x - k) as usize]);
                    let cost = 1 + if one.len() == other.len() { one.len() / 8 } else { 0 };
                    if cost > budget {
                        return None;
                    }
                    budget -= cost;
                    if one != other {
                        break;
                    }
                    x += 1;
                }
                if x == n && x - k == m {
                    return Some(steps as usize);
                }
            }
            far[at(k)] = x;
        }
    }
    None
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

    #[test]
    fn counting_agrees_with_the_diff() {
        let both = |a: &str, b: &str| {
            let (added, removed, _) = diff(Some(("f", a)), Some(("f", b)));
            assert_eq!(count(a, b), (added, removed), "{a:?} -> {b:?}");
        };
        let fixed = ["", "a", "a\n", "\n", "\r", "\r\n", "a\rb", "a\r\nb", "a\nb\n", "a\n\nb", "x\r\ny", "x\ny", "ñ\n😀", "\n\r", "\r\r\n"];
        for a in fixed {
            for b in fixed {
                both(a, b);
            }
        }
        let mut seed = 11u64;
        let mut pick = move |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        // Few different lines, so that they repeat, and every kind of line end.
        let parts = [
            "a",
            "b",
            "c",
            "",
            "ñ",
            "a long line that is the same up to its last letter x",
            "a long line that is the same up to its last letter y",
        ];
        let ends = ["\n", "\n", "\n", "\r\n", "\r", ""];
        for round in 0..3000 {
            let mut text =
                |lines: usize| -> String { (0..lines).map(|_| [parts[pick(parts.len())], ends[pick(ends.len())]].concat()).collect() };
            let a = text(round % 40);
            // Now a text of its own, now the first one with a few lines changed, as an edit leaves it.
            let b = if round % 3 == 0 { text(round % 23) } else { a.replacen(['a', '\r'], "b\nc", round % 4) + &text(round % 2) };
            both(&a, &b);
        }
    }

    #[test]
    fn line_ends_are_told_apart() {
        let cases = [
            ("", Ends::None),
            ("a\rb", Ends::None),
            ("\n", Ends::Lf),
            ("a\n\rb\n", Ends::Lf),
            ("\r\n", Ends::Crlf),
            ("a\r\nb\n", Ends::Mixed),
        ];
        for (text, kind) in cases {
            assert_eq!(ends(text), kind, "{text:?}");
            // Long enough for every way of counting, and with letters of more than one byte.
            let long = ["ñ".repeat(700), text.repeat(300)].concat();
            assert_eq!(ends(&long), kind, "{text:?}");
            let count = |end: &str| 300 * text.matches(end).count();
            assert_eq!(line_ends(long.as_bytes()), (count("\n"), count("\r"), count("\r\n")));
        }
    }

    #[test]
    fn line_ends_are_found_at_every_place() {
        for len in 0..40 {
            assert_eq!(line_end("é".repeat(len).as_bytes()), None);
            for at in 0..len {
                for end in *b"\n\r" {
                    let mut text = vec![b'x'; len];
                    (text[at], text[len - 1]) = (end, b'\n');
                    text[..at].iter_mut().step_by(3).for_each(|c| *c = 0xff);
                    assert_eq!(line_end(&text), Some(at), "{text:?}");
                }
            }
        }
    }

    #[test]
    fn counting_gives_up_and_asks_the_diff() {
        let lines = |n: usize, word: &str| (0..n).map(|i| format!("{word} {i}\n")).collect::<String>();
        let (old, new) = (lines(400, "old"), lines(300, "new"));
        let (a, b) = (super::lines(old.as_bytes()), super::lines(new.as_bytes()));
        assert_eq!(distance(&a, &b, 10_000), None);
        assert_eq!(distance(&a, &b, usize::MAX), Some(700));
        assert_eq!(count(&old, &new), (300, 400));
        assert_eq!(count(&lines(400, "old"), &(lines(399, "old") + "new\n")), (1, 1));
    }
}
