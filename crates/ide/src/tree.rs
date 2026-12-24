//! Walking through the open folder, and what Git ignores in it. The files `.gitignore` are read by us and not by a library, because in a
//! folder from somebody else one of them can be a link or a pipe.
use crate::disk::{self, Dir, Root};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The largest `.gitignore` that is read
const RULES: u64 = 1 << 20;

/// The rules of one folder, before those of the folders above it.
pub struct Rules {
    own: Gitignore,
    above: Option<Arc<Rules>>,
}

fn add(folder: &Path, file: &Path, above: Option<Arc<Rules>>) -> Option<Arc<Rules>> {
    let Some(text) = disk::small(file, RULES) else { return above };
    let mut builder = GitignoreBuilder::new(folder);
    for line in text.trim_start_matches('\u{feff}').lines() {
        // Git skips a line that it does not understand too.
        let _ = builder.add_line(None, line);
    }
    match builder.build() {
        Ok(own) => Some(Arc::new(Rules { own, above })),
        Err(_) => above,
    }
}

fn ignored(rules: &Option<Arc<Rules>>, path: &Path, folder: bool) -> bool {
    let mut at = rules.as_ref();
    while let Some(rules) = at {
        match rules.own.matched(path, folder) {
            Match::None => at = rules.above.as_ref(),
            Match::Ignore(_) => return true,
            Match::Whitelist(_) => return false,
        }
    }
    false
}

/// A folder in the open one, with what Git says about its contents.
#[derive(Clone)]
pub struct Place {
    pub real: PathBuf,
    rules: Option<Arc<Rules>>,
    /// Git ignores the folder, and so all that is in it.
    ignored: bool,
}

impl Place {
    /// The open folder itself.
    pub fn top(root: &Root) -> Place {
        let repository = root.real.ancestors().find(|p| p.join(".git").symlink_metadata().is_ok());
        let (own, problem) = GitignoreBuilder::new(repository.unwrap_or(&root.real)).build_global();
        let mut rules = problem.is_none().then(|| Arc::new(Rules { own, above: None }));
        if let Some(top) = repository {
            rules = add(top, &top.join(".git/info/exclude"), rules);
        }
        let mut above: Vec<&Path> = root.real.ancestors().take_while(|p| repository.is_some_and(|top| p.starts_with(top))).collect();
        above.reverse();
        for folder in if above.is_empty() { vec![&*root.real] } else { above } {
            rules = add(folder, &folder.join(".gitignore"), rules);
        }
        Place { real: root.real.clone(), rules, ignored: false }
    }

    /// The folder at this place, which is below of the root.
    pub fn at(root: &Root, real: &Path) -> Place {
        let mut place = Place::top(root);
        for part in real.strip_prefix(&root.real).into_iter().flat_map(Path::components) {
            place = place.below(place.real.join(part));
        }
        place
    }

    pub fn below(&self, real: PathBuf) -> Place {
        let ignored = self.ignored || self.ignores(&real, true);
        Place { rules: add(&real, &real.join(".gitignore"), self.rules.clone()), real, ignored }
    }

    pub fn ignores(&self, path: &Path, folder: bool) -> bool {
        self.ignored || ignored(&self.rules, path, folder)
    }
}

/// What the IDE never looks into by itself: the store of Git and the notes of undo.
pub fn inner(root: &Root, real: &Path) -> bool {
    real.file_name().is_some_and(|n| n == ".git") || real.strip_prefix(&root.real).is_ok_and(|p| p == Path::new(".tanda/undo"))
}

pub enum Seen<'a> {
    Folder(&'a Path),
    File(&'a Path),
}

/// All that is not a link, in the order of the names. `see` says whether it goes on.
pub fn walk(root: &Root, from: Place, all: bool, see: &mut dyn FnMut(Seen) -> bool) {
    let mut todo = vec![(from, true)];
    while let Some((place, folder)) = todo.pop() {
        if !folder {
            if !see(Seen::File(&place.real)) {
                return;
            }
            continue;
        }
        // It is gone, or belongs to somebody else: the rest goes on.
        let Ok(dir) = root.dir_at(&place.real) else { continue };
        if !see(Seen::Folder(&place.real)) {
            return;
        }
        let mut found = contents(root, &place, &dir, all);
        found.sort_by(|(a, _), (b, _)| b.real.cmp(&a.real));
        todo.extend(found);
    }
}

fn contents(root: &Root, place: &Place, dir: &Dir, all: bool) -> Vec<(Place, bool)> {
    let mut found = vec![];
    for entry in dir.entries().into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let real = place.real.join(entry.file_name());
        let wanted = (kind.is_dir() || kind.is_file()) && !inner(root, &real) && (all || !place.ignores(&real, kind.is_dir()));
        if !wanted {
            continue;
        }
        found.push(match kind.is_dir() {
            true if !all => (place.below(real), true),
            // Without rules nothing has to be known about it.
            folder => (Place { real, rules: None, ignored: false }, folder),
        });
    }
    found
}
