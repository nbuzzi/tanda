//! `use "lib/vec.tanda";`: finds the files of a program, each of them once, and makes one tree of all.
use crate::html::{self, Signatures};
use crate::lexer::{lex, Lexed, Maybe, Tok, Token};
use crate::parser::{aliases, classes, declared, Parser, ALIAS, CLASS};
use crate::{line_start, sorted};
use std::collections::{HashMap, HashSet};
use tanda_core::ast::{ExprKind, Program, Stmt};
use tanda_core::{Diag, Files, Lost, Sources, Span};

/// Reads a program and the files that it uses, which are added to `sources`. The tree has the declarations of all of them; what the program
/// itself declares comes first, and the tests of the others are left out. A `needs` of another file is there too, and its place tells
/// whose it is. A program without `use "..."` never asks `files` for anything.
pub fn load(sources: &mut Sources, files: &mut dyn Files) -> Result<Program, Vec<Diag>> {
    sources.restart(String::new());
    let first = lex(sources.text(), 0);
    let uses = uses(&first);
    if uses.is_empty() {
        return parse(sources.text(), 0, first, &HashSet::new());
    }
    let names = names(&first.tokens).collect();
    let mut funcs = Signatures::new();
    html::signatures(&first, &mut funcs);
    drop(first);
    match files.main() {
        Ok(name) => sources.restart(name),
        Err(why) => return Err(vec![Diag::new("P010", uses[0].1, format!("this program cannot use files: {why}"))]),
    }
    let mut loader = Loader { known: HashMap::from([(sources.name(0).to_string(), 0)]), sources, files, names, funcs, errors: vec![] };
    loader.all(uses);
    let Loader { names, funcs, mut errors, .. } = loader;

    let mut whole = Program::default();
    for file in 0..sources.count() {
        let range = sources.range(file);
        let src = &sources.text()[..range.end];
        let read = match html::is_view(sources.name(file)) {
            true => html::parse(sources.text(), src, range.start, &names, &funcs),
            false => parse(src, range.start, lex(src, range.start), &names),
        };
        match read {
            Err(found) => errors.extend(found),
            Ok(program) if file == 0 => whole = program,
            Ok(program) => {
                errors.extend(statement(&program));
                // Every part by its name, so that a new kind of declaration cannot be forgotten here.
                let Program {
                    needs,
                    imports,
                    consts,
                    aliases,
                    structs,
                    enums,
                    interfaces,
                    impls,
                    classes,
                    funcs,
                    externs,
                    tests: _,
                    main: _,
                } = program;
                whole.needs.extend(needs);
                whole.imports.extend(imports);
                whole.consts.extend(consts);
                whole.aliases.extend(aliases);
                whole.structs.extend(structs);
                whole.enums.extend(enums);
                whole.interfaces.extend(interfaces);
                whole.impls.extend(impls);
                whole.classes.extend(classes);
                whole.funcs.extend(funcs);
                whole.externs.extend(externs);
            }
        }
    }
    if errors.is_empty() {
        Ok(whole)
    } else {
        Err(sorted(errors))
    }
}

/// One file, which begins at `from` and goes to the end of `src`
fn parse(src: &str, from: usize, lexed: Lexed, others: &HashSet<String>) -> Result<Program, Vec<Diag>> {
    let mut errors = lexed.errors.clone();
    let maybe = lexed.maybe.clone();
    if !lexed.open_text {
        let bad: Vec<usize> = errors.iter().map(|e| line_start(src, e)).collect();
        match Parser::new(src, from, lexed, others).program() {
            Ok(program) if errors.is_empty() => return Ok(program),
            Ok(_) => {}
            // What the parser says about a line with a bad character is most likely about that character.
            Err(found) => errors.extend(found.into_iter().filter(|e| !bad.contains(&line_start(src, e)))),
        }
    }
    let mut errors = sorted(errors);
    labels_meant(src, &maybe, &mut errors);
    Err(errors)
}

/// A label that was read as a text gives messages about something else. The first one that comes from it says so.
fn labels_meant(src: &str, maybe: &[Maybe], errors: &mut [Diag]) {
    for m in maybe {
        let name = &src[m.start..m.end];
        let line = src[..m.start].rfind('\n').map_or(0, |i| i + 1)..src[m.after..].find('\n').map_or(src.len(), |i| m.after + i);
        let text = &src[m.start..m.after];
        // The brackets of the loop are missing then, wherever that is seen.
        let torn = text.matches('{').count() != text.matches('}').count();
        let from = |e: &&mut Diag| {
            let at = e.span.start as usize;
            // A text that does not end is told at its quote, and a hole at its brace.
            let quotes = (m.hole || e.code == "P003") && line.contains(&at);
            quotes || !m.hole && at >= m.after && (torn || src[m.after..at].trim().is_empty())
        };
        let Some(e) = errors.iter_mut().find(from) else { continue };
        e.msg.push_str(&match m.hole {
            true => format!(". If {name} is a label: a loop with a label cannot stand inside of a text"),
            false => format!(
                ". If {name} is a label: its line may have no other `'`, so put the body of the loop on lines of its own, and write texts with `\"`"
            ),
        });
        // What repairs a text would not repair a loop, and what comes after it was read wrong too.
        errors.iter_mut().filter(|e| e.span.start as usize >= m.start).for_each(|e| e.fix = None);
        return;
    }
}

/// The path in a `use`, and where it stands
type Use = (String, Span);

/// The paths after `use` outside of all brackets. Inside of them the parser refuses it.
fn uses(lexed: &Lexed) -> Vec<Use> {
    let mut out = vec![];
    let mut depth = 0usize;
    for (i, token) in lexed.tokens.iter().enumerate() {
        match token.tok {
            Tok::Word("(" | "[" | "{") | Tok::Hole => depth += 1,
            Tok::Word(")" | "]" | "}") | Tok::HoleEnd(_) => depth = depth.saturating_sub(1),
            Tok::Name("use") if depth == 0 && !lexed.open_text => {
                // On the next line it is a statement of its own, after a variable with the name `use`.
                if let Some(Token { tok: Tok::Str(at), span, nl: false }) = lexed.tokens.get(i + 1) {
                    out.push((lexed.texts[*at as usize].clone(), *span));
                }
            }
            _ => {}
        }
    }
    out
}

/// A file that is used only declares. Says where it does something.
fn statement(program: &Program) -> Option<Diag> {
    let main = &program.main;
    let tail = main.tail.as_ref();
    let span = match main.stmts.first() {
        Some(Stmt::Let { span, .. }) => *span,
        Some(Stmt::Expr(e)) => e.span,
        None => tail?.span,
    };
    // The parser made this call.
    let made = main.stmts.is_empty()
        && matches!(tail.map(|t| &t.kind), Some(ExprKind::Call { func, .. }) if func.span == span)
        && program.funcs.iter().any(|f| f.name.text == "main" && f.name.span == span);
    let msg = if made {
        "a file that is used has declarations only, and `fn main()` is what a program does: give it another name"
    } else {
        "a file that is used has declarations only: put this into a `fn`"
    };
    Some(Diag::new("P009", span, msg))
}

struct Loader<'l, 's, 'f> {
    sources: &'l mut Sources<'s>,
    files: &'l mut (dyn Files + 'f),
    /// By the name that `files` gave them
    known: HashMap<String, usize>,
    names: HashSet<String>,
    /// The parameters of all functions, for the tags of views
    funcs: Signatures,
    errors: Vec<Diag>,
}

/// A file whose `use` are being followed, and the ones that are left
type Open = (usize, std::vec::IntoIter<Use>);

impl Loader<'_, '_, '_> {
    /// Without calling itself, because a chain of files can be as long as somebody likes.
    fn all(&mut self, uses: Vec<Use>) {
        let mut open: Vec<Open> = vec![(0, uses.into_iter())];
        let mut asked: HashMap<String, usize> = HashMap::new();
        let mut inside = HashSet::from([0]);
        while let Some((user, left)) = open.last_mut() {
            let user = *user;
            let Some((path, span)) = left.next() else {
                inside.remove(&user);
                open.pop();
                continue;
            };
            let folder = folder(self.sources.name(user)).to_string();
            let full = match locate(&folder, &path) {
                Ok(full) => full,
                Err(why) => {
                    let near = near(&folder, &path, None, self.files);
                    self.refuse(span, &format!("the path {path:?} {why}"), near);
                    continue;
                }
            };
            let file = match asked.get(&full) {
                Some(file) => *file,
                None => match self.open(&folder, &path, &full, span) {
                    Some((file, uses)) => {
                        asked.insert(full, file);
                        if let Some(uses) = uses {
                            inside.insert(file);
                            open.push((file, uses.into_iter()));
                            continue;
                        }
                        file
                    }
                    None => continue,
                },
            };
            if inside.contains(&file) {
                let from = open.iter().position(|(f, _)| *f == file).unwrap_or(0);
                let way: Vec<usize> = open[from..].iter().map(|(f, _)| *f).chain([file]).collect();
                self.refuse(span, &format!("files use each other in a circle: {}", self.shown(&way)), None);
            }
        }
    }

    fn shown(&self, way: &[usize]) -> String {
        let name = |file: &usize| Some(self.sources.name(*file)).filter(|n| !n.is_empty()).unwrap_or("the program").to_string();
        let mut names: Vec<String> = way.iter().map(name).collect();
        if names.len() > 6 {
            names.splice(3..names.len() - 2, ["...".to_string()]);
        }
        names.join(" -> ")
    }

    fn refuse(&mut self, span: Span, msg: &str, near: Option<String>) {
        let mut diag = Diag::new("P010", span, msg);
        // What stands in a text without a mark
        if let Some(near) = near.filter(|n| !n.contains(['"', '\\']) && !n.contains(char::is_control)) {
            diag.msg.push_str(&format!(", did you mean \"{near}\"?"));
            diag = diag.fix(span, format!("\"{near}\""));
        }
        self.errors.push(diag);
    }

    /// The file at `full`, and what it uses when it is new
    fn open(&mut self, folder: &str, path: &str, full: &str, span: Span) -> Option<(usize, Option<Vec<Use>>)> {
        let found = match self.files.find(full) {
            Ok(found) => found,
            Err(Lost::Because(why)) => {
                self.refuse(span, &format!("cannot use {path:?}: {why}"), None);
                return None;
            }
            Err(Lost::Missing(other)) => {
                let near = near(folder, path, other, self.files);
                let place = if folder.is_empty() || near.is_some() { String::new() } else { format!(" in {folder}") };
                self.refuse(span, &format!("there is no file {path:?}{place}"), near);
                return None;
            }
        };
        if let Some(file) = self.known.get(&found.name) {
            return Some((*file, None));
        }
        let text = found.text.strip_prefix('\u{feff}').unwrap_or(&found.text);
        if !self.sources.add(found.name.clone(), text, span) {
            self.refuse(span, &format!("cannot use {path:?}: all files of the program together are larger than 2 GB"), None);
            return None;
        }
        let file = self.sources.count() - 1;
        self.known.insert(found.name, file);
        if html::is_view(self.sources.name(file)) {
            let (uses, views) = html::outline(self.sources.text(), self.sources.range(file).start, &mut self.funcs);
            self.names.extend(views);
            return Some((file, Some(uses)));
        }
        let lexed = lex(self.sources.text(), self.sources.range(file).start);
        html::signatures(&lexed, &mut self.funcs);
        self.names.extend(names(&lexed.tokens));
        Some((file, Some(uses(&lexed))))
    }
}

/// What a file declares that others have to know to read their own text
fn names<'t>(tokens: &'t [Token]) -> impl Iterator<Item = String> + 't {
    let other = aliases(tokens).map(|name| format!("{ALIAS}{name}")).chain(classes(tokens).map(|name| format!("{CLASS}{name}")));
    declared(tokens).map(String::from).chain(other)
}

fn folder(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The path from the project, for one that is written in a file of this folder
fn locate(folder: &str, path: &str) -> Result<String, &'static str> {
    if path.is_empty() {
        return Err("is empty");
    }
    if path.starts_with(['/', '\\']) || path.contains(':') {
        return Err("has to begin at the file that has the `use`, and stay inside of the project");
    }
    if path.contains('\\') {
        return Err("has to be written with `/`");
    }
    let mut out: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(out.pop().ok_or("leads out of the project")?),
            part => out.push(part),
        }
    }
    Ok(out.join("/"))
}

/// How a file of this folder writes the path to `full`
fn relative(folder: &str, full: &str) -> String {
    let (from, to): (Vec<&str>, Vec<&str>) = (folder.split('/').filter(|p| !p.is_empty()).collect(), full.split('/').collect());
    let same = from.iter().zip(&to[..to.len() - 1]).take_while(|(a, b)| a == b).count();
    [vec![".."; from.len() - same], to[same..].to_vec()].concat().join("/")
}

/// What was probably meant, as it has to be written. Only a file that is there.
fn near(folder: &str, path: &str, other: Option<String>, files: &mut dyn Files) -> Option<String> {
    let plain = path.replace('\\', "/");
    let ending = format!("{plain}.tanda");
    let from_project = locate("", &plain).ok().map(|full| relative(folder, &full));
    let tries = [Some(plain), Some(ending), from_project, other.map(|full| relative(folder, &full))];
    tries.into_iter().flatten().find(|try_| *try_ != path && locate(folder, try_).is_ok_and(|full| files.find(&full).is_ok()))
}
