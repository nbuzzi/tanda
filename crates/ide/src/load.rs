//! A program with the files that it uses: the text of the editor, and the others as they are on disk, read from the folder and from
//! nowhere else, as the command does it. What is wrong says which file it is in.
use crate::protocol::{limit, Fault};
use crate::{files, paths};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::path::Path;
use tanda_core::{hir, Diag, Error, Files, Found, Lost, Sources, Span};
use tanda_host::Project;

/// For what calls itself for nested programs and values. It is only reserved.
pub const STACK: usize = 256 << 20;

/// A program, and the line of each of its tests
type Compiled = (hir::Program, Vec<usize>);

/// A file that a program took in: what it asked for, and what was found.
#[derive(Serialize, Deserialize)]
pub struct Used {
    asked: String,
    name: String,
    text: String,
}

/// The folder of the editor. `name` is the file whose text the editor has, and `text` is given when it is one that is used.
struct Editor<'a> {
    disk: Project,
    name: String,
    text: Option<&'a str>,
    used: Vec<Used>,
}

impl Files for Editor<'_> {
    fn main(&mut self) -> Result<String, String> {
        // It may be a file that is not saved yet, so nothing on the disk says where it lies.
        Ok(if self.text.is_some() { String::new() } else { self.name.clone() })
    }

    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        match self.text {
            Some(text) if path == self.name => Ok(Found { name: path.into(), text: text.into() }),
            _ => {
                let found = self.disk.find(path)?;
                self.used.push(Used { asked: path.into(), name: found.name.clone(), text: found.text.clone() });
                Ok(found)
            }
        }
    }
}

/// The files of a program that was loaded before, and nothing from the disk.
struct Given<'a> {
    main: &'a str,
    used: &'a [Used],
}

impl Files for Given<'_> {
    fn main(&mut self) -> Result<String, String> {
        Ok(self.main.into())
    }

    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        let used = self.used.iter().find(|used| used.asked == path).ok_or(Lost::Missing(None))?;
        Ok(Found { name: used.name.clone(), text: used.text.clone() })
    }
}

fn check(sources: &mut Sources, files: &mut impl Files) -> Result<Compiled, Vec<Diag>> {
    let tree = tanda_syntax::load(sources, files)?;
    // The tests of the files that are used are left out.
    let lines = tree.tests.iter().map(|t| sources.place(t.span).0).collect();
    Ok((tanda_check::check_here(&tree, sources)?, lines))
}

/// The program of the editor, and the line of each of its tests.
pub fn compile<'s>(root: &Path, path: &str, source: &'s str) -> (Result<Compiled, Vec<Diag>>, Sources<'s>) {
    let (compiled, sources, _) = compile_keeping(root, path, source);
    (compiled, sources)
}

/// As `compile`, and the files that the program took in, for `compile_given`.
pub fn compile_keeping<'s>(root: &Path, path: &str, source: &'s str) -> (Result<Compiled, Vec<Diag>>, Sources<'s>, Vec<Used>) {
    let mut sources = Sources::new(source);
    let mut files = Editor { disk: Project::new(root, None), name: path.into(), text: None, used: vec![] };
    let compiled = check(&mut sources, &mut files);
    (compiled, sources, files.used)
}

/// The same program again, from what `compile_keeping` kept, whatever the disk has now.
pub fn compile_given<'s>(path: &str, source: &'s str, used: &[Used]) -> (Result<Compiled, Vec<Diag>>, Sources<'s>) {
    let mut sources = Sources::new(source);
    (check(&mut sources, &mut Given { main: path, used }), sources)
}

/// What is wrong with a program or a view, by itself. Nothing is run.
pub fn mistakes(root: &Path, input: &Json) -> Result<Json, Fault> {
    let wrong = |why: &str| Fault::new("E_INPUT", why);
    let path = input["path"].as_str().ok_or_else(|| wrong("path is the name of the file"))?;
    let view = path.ends_with(".tanda.html");
    if paths::parts(path)?.is_empty() || !(view || path.ends_with(".tanda")) {
        return Err(wrong("path is a program or a view"));
    }
    let text = input["text"].as_str().ok_or_else(|| wrong("text is what the file has"))?;
    if text.len() > limit("fileBytes") {
        return Err(files::large("fileBytes"));
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let work = || {
        // A view is looked at by a program that uses it and does nothing else.
        let main = if view { format!("use {};\n", Json::from(path)) } else { text.to_string() };
        let mut sources = Sources::new(main);
        let mut files = Editor { disk: Project::new(root, None), name: path.into(), text: view.then_some(text), used: vec![] };
        let diags = check(&mut sources, &mut files).err().unwrap_or_default();
        let problems: Vec<Json> = diags.iter().map(|d| one(d, &sources, view.then_some(path))).collect();
        json!({ "problems": problems })
    };
    let broken = |why: &str| Fault::new("E_INTERNAL", format!("error inside of tanda: {why}"));
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, work).map_err(|e| broken(&e.to_string()))?;
        thread.join().map_err(|_| broken("the file cannot be checked"))
    })
}

/// `own`: the file that was asked about, when it is not the program itself. What is wrong in it needs no name.
fn one(diag: &Diag, sources: &Sources, own: Option<&str>) -> Json {
    let fix = diag.fix.as_ref().map(|f| &*f.text);
    let mut out = problem(diag.code, &diag.msg, Some(diag.span), fix, sources);
    if own.is_some() && out["file"].as_str() == own {
        out.as_object_mut().map(|all| all.remove("file"));
    }
    out
}

/// Line and column are those of its own file, and `file` says which one when it is not the program itself.
fn problem(code: &str, msg: &str, span: Option<Span>, fix: Option<&str>, sources: &Sources) -> Json {
    let place = span.map(|s| sources.place(s));
    let mut out = json!({"code": code, "message": msg, "line": place.map(|p| p.0), "column": place.map(|p| p.1), "fix": fix});
    if let Some(file) = span.and_then(|s| sources.other(s)) {
        out["file"] = file.into();
    }
    out
}

pub fn failed(error: &Error, sources: &Sources) -> Json {
    problem(error.code, &error.msg, error.span, None, sources)
}

pub fn refused(diags: &[Diag], sources: &Sources) -> Vec<Json> {
    diags.iter().map(|d| one(d, sources, None)).collect()
}
