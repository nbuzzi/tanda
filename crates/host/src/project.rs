//! The files that a program takes in with `use`. They are read before it runs, from the project and from nowhere else, whatever else the
//! user allowed.
use crate::{paths, Options};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use tanda_core::{closest, Files, Found, Lost};

pub struct Project {
    root: PathBuf,
    /// The file of the program, unless it came as a text
    program: Option<PathBuf>,
}

impl Project {
    /// Looks at nothing yet: most programs use no other file.
    pub fn new(root: &Path, program: Option<&Path>) -> Project {
        Project { root: root.into(), program: program.map(Path::to_path_buf) }
    }

    fn root(&self) -> Result<PathBuf, String> {
        dunce::canonicalize(&self.root).map_err(|e| format!("{}: {e}", self.root.display()))
    }
}

impl Files for Project {
    fn main(&mut self) -> Result<String, String> {
        let Some(program) = &self.program else { return Ok(String::new()) };
        let (root, real) = (self.root()?, dunce::canonicalize(program).map_err(|e| format!("{}: {e}", program.display()))?);
        if !paths::inside(&real, &root) {
            return Err("it lies outside of the project, and --root says which folder that is".into());
        }
        Ok(paths::shown(&root, &real))
    }

    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        let because = |why: &str| Lost::Because(why.into());
        let root = self.root().map_err(Lost::Because)?;
        let real = paths::resolve(&root, path, true, &[], &|_| None).map_err(|e| Lost::Because(e.msg))?;
        if !paths::inside(&real, &root) {
            return Err(because("a link leads out of the project"));
        }
        let Ok(meta) = fs::metadata(&real) else { return Err(Lost::Missing(near(&root, path))) };
        // Where the system does not look at the case of letters, the program would work here and not on another computer.
        if let Some(other) = near(&root, path).filter(|other| *other != path && other.to_lowercase() == path.to_lowercase()) {
            return Err(Lost::Missing(Some(other)));
        }
        if !meta.is_file() {
            return Err(because(if meta.is_dir() { "it is a folder" } else { "it is not a file" }));
        }
        let most = Options::default().file_bytes;
        let mut bytes = vec![];
        let read = fs::File::open(&real).and_then(|file| file.take(most + 1).read_to_end(&mut bytes));
        read.map_err(|e| Lost::Because(e.to_string()))?;
        if bytes.len() as u64 > most {
            return Err(Lost::Because(format!("it is larger than {} MB", most >> 20)));
        }
        let text = String::from_utf8(bytes).map_err(|_| because("it is not UTF-8 text"))?;
        Ok(Found { name: paths::shown(&root, &real), text })
    }
}

/// The path as the folders write it, or the closest one where a part is not there. Only looks into folders of the project.
fn near(root: &Path, path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    let mut folder = root.to_path_buf();
    let mut out: Vec<String> = vec![];
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        if !paths::inside(&dunce::canonicalize(&folder).ok()?, root) {
            return None;
        }
        let entries = fs::read_dir(&folder).ok()?.filter_map(|e| e.ok()?.file_name().into_string().ok());
        let mut names: Vec<String> = entries.collect();
        names.sort();
        let name = if names.iter().any(|n| n == part) {
            part.to_string()
        } else {
            // Compared without their ending, which would make all of them alike.
            let end = if last { ".tanda" } else { "" };
            let fits = |n: &String| if last { n.len() > end.len() } else { folder.join(n).is_dir() };
            let stems = names.iter().filter(|n| fits(n)).filter_map(|n| n.strip_suffix(end));
            closest(part.strip_suffix(end).unwrap_or(part), stems)?.to_string() + end
        };
        folder.push(&name);
        out.push(name);
    }
    Some(out.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("p/lib/deep")).unwrap();
        fs::write(dir.path().join("secret.tanda"), "const A = 1;").unwrap();
        fs::write(dir.path().join("p/main.tanda"), "1").unwrap();
        fs::write(dir.path().join("p/lib/vec.tanda"), "const V = 1;").unwrap();
        fs::write(dir.path().join("p/lib/bad.tanda"), b"\xff\xfe").unwrap();
        dir
    }
    fn find(root: &Path, path: &str) -> Result<String, String> {
        match Project::new(root, None).find(path) {
            Ok(found) => Ok(found.name),
            Err(Lost::Because(why)) => Err(why),
            Err(Lost::Missing(near)) => Err(format!("missing {near:?}")),
        }
    }

    #[test]
    fn finds_files_of_the_project() {
        let dir = project();
        let root = dir.path().join("p");
        assert_eq!(find(&root, "lib/vec.tanda"), Ok("lib/vec.tanda".into()));
        assert_eq!(find(&root, "lib/bad.tanda").unwrap_err(), "it is not UTF-8 text");
        assert_eq!(find(&root, "lib/deep").unwrap_err(), "it is a folder");
        assert_eq!(find(&root, "lib/vce.tanda").unwrap_err(), "missing Some(\"lib/vec.tanda\")");
        assert_eq!(find(&root, "lbi/vec.tanda").unwrap_err(), "missing Some(\"lib/vec.tanda\")");
        assert_eq!(find(&root, "lib/other.tanda").unwrap_err(), "missing None");
        // The same on every system, also where the file would open
        assert_eq!(find(&root, "Lib/Vec.tanda").unwrap_err(), "missing Some(\"lib/vec.tanda\")");
    }

    #[test]
    fn a_program_outside_of_the_project_uses_nothing() {
        let dir = project();
        let root = dir.path().join("p");
        let main = |path: &str| Project::new(&root, Some(&dir.path().join(path))).main();
        assert_eq!(main("p/lib/vec.tanda"), Ok("lib/vec.tanda".into()));
        assert!(main("secret.tanda").unwrap_err().contains("outside of the project"));
        assert_eq!(Project::new(&root, None).main(), Ok(String::new()));
    }

    #[cfg(unix)]
    #[test]
    fn links_stay_in_the_project() {
        let dir = project();
        let root = dir.path().join("p");
        let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, root.join(at)).unwrap();
        link("../secret.tanda", "out.tanda");
        link("..", "up");
        link("nowhere", "lost.tanda");
        link("lib/vec.tanda", "same.tanda");
        for path in ["out.tanda", "up/secret.tanda", "up/secrte.tanda"] {
            assert_eq!(find(&root, path).unwrap_err(), "a link leads out of the project", "{path}");
        }
        assert!(find(&root, "lost.tanda").unwrap_err().contains(paths::DANGLING));
        assert_eq!(find(&root, "same.tanda"), Ok("lib/vec.tanda".into()));
        // Reading a pipe would wait for ever.
        let name = std::ffi::CString::new(root.join("pipe.tanda").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(find(&root, "pipe.tanda").unwrap_err(), "it is not a file");
    }
}
