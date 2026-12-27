//! Search in the files of the open folder, line by line.
use crate::disk::Root;
use crate::protocol::{limit, Fault};
use crate::session::Events;
use crate::tree::{walk, Place, Seen};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexBuilder};
use serde_json::{json, Value as Json};
use std::io::Read;
use std::path::PathBuf;

/// Files that are read side by side, before their hits are told in their order
const AT_ONCE: usize = 64;
const THREADS: usize = 4;
/// Signs before the first hit of a long line
const BEFORE: usize = 100;

pub struct Search {
    wanted: Regex,
    include: Option<GlobSet>,
    exclude: GlobSet,
    all: bool,
}

fn input(why: impl Into<String>) -> Fault {
    Fault::new("E_INPUT", why)
}

fn globs(list: &Json) -> Result<GlobSet, Fault> {
    let mut set = GlobSetBuilder::new();
    let none = vec![];
    let list = if list.is_null() { &none } else { list.as_array().ok_or_else(|| input("include and exclude are lists"))? };
    for glob in list {
        let glob = glob.as_str().filter(|g| g.len() <= limit("patternBytes")).ok_or_else(|| input("a glob is a text"))?;
        let wrong = |e: globset::Error| input(e.to_string()).data(json!({"reason": "glob"}));
        // `*.csv` means all of them, wherever they are, as in Git. `docs/` means what is in it.
        let mut glob = glob.strip_prefix("./").unwrap_or(glob).to_string();
        if !glob.trim_end_matches('/').contains('/') {
            glob = format!("**/{glob}");
        }
        let glob = glob.trim_start_matches('/').trim_end_matches('/').to_string();
        for form in [glob.clone(), format!("{glob}/**")] {
            set.add(GlobBuilder::new(&form).literal_separator(true).backslash_escape(true).build().map_err(wrong)?);
        }
    }
    set.build().map_err(|e| input(e.to_string()))
}

impl Search {
    pub fn new(ask: &Json) -> Result<Search, Fault> {
        let text = ask["text"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| input("text is what to look for"))?;
        if text.len() > limit("patternBytes") {
            return Err(crate::files::large("patternBytes"));
        }
        let wrong = |e: regex::Error| input(e.to_string()).data(json!({"reason": "pattern"}));
        let pattern = if ask["regex"] == true { text.to_string() } else { regex::escape(text) };
        // Alone first, so that `a)|(b` is refused.
        Regex::new(&pattern).map_err(wrong)?;
        let pattern = if ask["word"] == true { format!(r"\b(?:{pattern})\b") } else { pattern };
        let wanted = RegexBuilder::new(&pattern).case_insensitive(ask["case"] != true).build().map_err(wrong)?;
        let include = Some(globs(&ask["include"])?).filter(|g| !g.is_empty());
        Ok(Search { wanted, include, exclude: globs(&ask["exclude"])?, all: ask["ignored"] == true })
    }

    pub fn run(&self, root: &Root, tag: &str, events: &Events, stopped: &(dyn Fn() -> bool + Sync)) -> Result<Json, Fault> {
        let (mut files, mut hits, mut more) = (0, 0, false);
        let most = limit("searchHits");
        let mut batch = vec![];
        let mut flush = |batch: &mut Vec<(PathBuf, String)>| {
            for mut found in self.side_by_side(root, batch, stopped) {
                if more || found.is_empty() {
                    continue;
                }
                if hits + found.len() > most {
                    more = true;
                    found.truncate(most - hits);
                }
                if found.is_empty() {
                    continue;
                }
                files += 1;
                hits += found.len();
                events.send("search.found", json!({"tag": tag, "found": found}));
            }
            batch.clear();
            !more && !stopped()
        };
        let mut goes_on = true;
        walk(root, Place::top(root), self.all, &mut |seen| {
            if let Seen::File(path) = seen {
                if let Some(shown) = root.shown(path).filter(|p| self.fits(p)) {
                    batch.push((path.into(), shown));
                }
            }
            goes_on = if batch.len() >= AT_ONCE { flush(&mut batch) } else { !stopped() };
            goes_on
        });
        if goes_on {
            flush(&mut batch);
        }
        if stopped() {
            return Err(Fault::new("E_CANCELLED", "the search was stopped"));
        }
        Ok(json!({"files": files, "hits": hits, "more": more}))
    }

    fn fits(&self, path: &str) -> bool {
        self.include.as_ref().is_none_or(|g| g.is_match(path)) && !self.exclude.is_match(path)
    }

    fn side_by_side(&self, root: &Root, batch: &[(PathBuf, String)], stopped: &(dyn Fn() -> bool + Sync)) -> Vec<Vec<Json>> {
        let mut out = vec![vec![]; batch.len()];
        let part = batch.len().div_ceil(THREADS).max(1);
        std::thread::scope(|scope| {
            for (files, out) in batch.chunks(part).zip(out.chunks_mut(part)) {
                scope.spawn(move || {
                    for ((place, shown), out) in files.iter().zip(out) {
                        if stopped() {
                            return;
                        }
                        *out = self.file(root, place, shown).unwrap_or_default();
                    }
                });
            }
        });
        out
    }

    /// None: it is not text, too large to be opened, or gone.
    fn file(&self, root: &Root, place: &std::path::Path, shown: &str) -> Option<Vec<Json>> {
        let most = limit("fileBytes") as u64;
        let mut file = root.ordinary(place).ok()?;
        if file.metadata().ok()?.len() > most {
            return None;
        }
        let mut bytes = vec![0; 8192];
        let begin = file.read(&mut bytes).ok()?;
        bytes.truncate(begin);
        if bytes.contains(&0) {
            return None;
        }
        file.take(most).read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let mut out = vec![];
        for (n, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let marks: Vec<_> = self.wanted.find_iter(line).filter(|m| !m.is_empty()).map(|m| (m.start(), m.end())).collect();
            if !marks.is_empty() {
                let (part, marks) = shorten(line, &marks);
                out.push(json!({"path": shown, "line": n + 1, "text": part, "marks": marks}));
            }
            if out.len() > limit("searchHits") {
                break;
            }
        }
        Some(out)
    }
}

/// The part of a line that is shown, and the places in it as JavaScript counts them.
fn shorten<'a>(line: &'a str, marks: &[(usize, usize)]) -> (&'a str, Vec<[usize; 2]>) {
    let most = limit("searchHitCharacters");
    let mut part = 0..line.len();
    if line.len() > most && line.chars().count() > most {
        let before = line[..marks[0].0].char_indices().rev().take(BEFORE).last().map_or(marks[0].0, |(at, _)| at);
        // Not less than what fits when the hit is at the end
        let from = before.min(line.char_indices().rev().nth(most - 1).map_or(0, |(at, _)| at));
        let to = line[from..].char_indices().nth(most).map_or(line.len(), |(at, _)| from + at);
        part = from..to;
    }
    let units = |at: usize| line[part.start..at].encode_utf16().count();
    let inside = marks.iter().map(|(a, b)| ((*a).max(part.start), (*b).min(part.end))).filter(|(a, b)| a < b);
    (&line[part.clone()], inside.map(|(a, b)| [units(a), units(b)]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_shown_around_the_hit() {
        assert_eq!(shorten("año 😀 x", &[(10, 11)]), ("año 😀 x", vec![[7, 8]]));
        let line = format!("{}ñhit{}", "é".repeat(700), "z".repeat(700));
        let at = 1402;
        let (part, marks) = shorten(&line, &[(at, at + 3), (at + 600, at + 601)]);
        assert_eq!((part.chars().count(), marks), (500, vec![[100, 103]]));
        let end = format!("{}hit", "é".repeat(700));
        let (part, marks) = shorten(&end, &[(1400, 1403)]);
        assert_eq!((part.chars().count(), marks), (500, vec![[497, 500]]));
    }

    #[test]
    fn globs_mean_what_git_means() {
        let is = |glob: &str, path: &str| globs(&json!([glob])).unwrap().is_match(path);
        assert!(is("*.csv", "data/a.csv") && !is("*.csv", "a.csv.txt") && is("docs/", "docs/a/b.md") && is("docs", "x/docs/a.md"));
        assert!(is("src/*.ts", "src/a.ts") && !is("src/*.ts", "src/b/a.ts") && is("src/**/*.ts", "src/b/a.ts") && is("/src", "src/a"));
        assert!(globs(&json!(["{a"])).is_err() && globs(&json!("a")).is_err());
    }
}
