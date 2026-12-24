//! The two limits of a program: what it declares with `needs`, and what the user allows.
use crate::net::Rule;
use crate::{exec, paths, Allow, Options};
use std::path::{Path, PathBuf};
use tanda_core::foreign::plain;
use tanda_core::net::Local;
use tanda_core::{Effect, Error, Need};

/// What is granted of one kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope<T> {
    Nothing,
    All,
    These(Vec<T>),
}

impl<T> Scope<T> {
    pub fn has(&self, fits: impl Fn(&T) -> bool) -> bool {
        match self {
            Scope::Nothing => false,
            Scope::All => true,
            Scope::These(items) => items.iter().any(fits),
        }
    }
    /// Nothing named means all of this kind.
    fn add(&mut self, items: Vec<T>) {
        match self {
            Scope::All => {}
            _ if items.is_empty() => *self = Scope::All,
            Scope::These(all) => all.extend(items),
            Scope::Nothing => *self = Scope::These(items),
        }
    }
    fn of(allow: &Allow, read: impl Fn(&str) -> Result<T, Error>) -> Result<Scope<T>, Error> {
        Ok(match allow {
            Allow::Nothing => Scope::Nothing,
            Allow::All => Scope::All,
            Allow::These(items) => Scope::These(items.iter().map(|i| read(i)).collect::<Result<_, _>>()?),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Grants {
    pub read: Scope<PathBuf>,
    pub write: Scope<PathBuf>,
    pub exec: Scope<String>,
    pub net: Scope<Rule>,
    pub listen: Scope<Local>,
    pub env: Scope<String>,
    /// As `foreign::plain` writes them
    pub lib: Scope<String>,
    /// It has no names: all windows, or none
    pub window: bool,
    pub sound: bool,
}

impl Grants {
    pub fn none() -> Grants {
        Grants {
            read: Scope::Nothing,
            write: Scope::Nothing,
            exec: Scope::Nothing,
            net: Scope::Nothing,
            listen: Scope::Nothing,
            env: Scope::Nothing,
            lib: Scope::Nothing,
            window: false,
            sound: false,
        }
    }

    pub fn allowed(root: &Path, options: &Options) -> Result<Grants, Error> {
        let folder = |path: &PathBuf| {
            let text = path.to_str().ok_or_else(|| Error::new("R010", format!("the path {} is not valid text", path.display())))?;
            paths::resolve(root, text, true, &|_| None)
        };
        let folders = |more: &[PathBuf], with_root: bool| -> Result<Scope<PathBuf>, Error> {
            let more = more.iter().map(folder).collect::<Result<Vec<_>, _>>()?;
            Ok(Scope::These(with_root.then(|| root.to_path_buf()).into_iter().chain(more).collect()))
        };
        Ok(Grants {
            read: folders(&options.read, true)?,
            write: folders(&options.write, !options.read_only)?,
            exec: Scope::of(&options.exec, |s| Ok(s.to_string()))?,
            net: Scope::of(&options.net, Rule::parse)?,
            listen: Scope::of(&options.listen, local)?,
            env: Scope::of(&options.env, |s| Ok(s.to_string()))?,
            lib: Scope::of(&options.lib, |s| Ok(library(s)))?,
            window: options.window,
            sound: options.sound,
        })
    }

    /// What a program declares, which has to be inside of these grants of the user.
    pub fn declared(&self, root: &Path, needs: &[Need]) -> Result<Grants, Error> {
        let mut all = Grants::none();
        for need in needs {
            let word = need.effect.word();
            let more = |what: &str| format!("needs {word}({what:?}) is more than what the user allowed");
            let folders = |allowed: &Scope<PathBuf>| -> Result<Vec<PathBuf>, Error> {
                let place = |text: &String| {
                    let path = declared_path(root, text)?;
                    if allowed.has(|folder| paths::inside(&path, folder)) {
                        Ok(path)
                    } else {
                        Err(refused(more(text)))
                    }
                };
                need.scope.iter().map(place).collect()
            };
            let names = |allowed: &Scope<String>| match need.scope.iter().find(|n| !allowed.has(|a| same_name(a, n))) {
                Some(name) => Err(not_allowed(more(name), need.effect, name)),
                None => Ok(need.scope.clone()),
            };
            match need.effect {
                Effect::Read => all.read.add(folders(&self.read)?),
                Effect::Write => all.write.add(folders(&self.write)?),
                Effect::Exec => all.exec.add(names(&self.exec)?),
                Effect::Env => all.env.add(names(&self.env)?),
                Effect::Lib => {
                    if let Some(name) = need.scope.iter().find(|n| !self.lib.has(|a| *a == library(n))) {
                        return Err(library_not_allowed(more(name), name));
                    }
                    all.lib.add(need.scope.iter().map(|n| library(n)).collect());
                }
                Effect::Net => {
                    let hosts = need.scope.iter().map(|host| Rule::parse(host)).collect::<Result<Vec<_>, _>>()?;
                    if let Some(i) = hosts.iter().position(|h| !self.net.has(|a| a.covers(h))) {
                        return Err(not_allowed(more(&need.scope[i]), Effect::Net, &hosts[i].to_string()));
                    }
                    all.net.add(hosts);
                }
                Effect::Listen => {
                    let places = need.scope.iter().map(|place| local(place)).collect::<Result<Vec<_>, _>>()?;
                    if let Some(i) = places.iter().position(|p| !self.listen.has(|a| a.covers(p))) {
                        return Err(not_allowed(more(&need.scope[i]), Effect::Listen, &places[i].to_string()));
                    }
                    all.listen.add(places);
                }
                Effect::Window => all.window = true,
                Effect::Sound => all.sound = true,
                Effect::None => {}
            }
        }
        Ok(all)
    }
}

/// Where a program may listen
fn local(text: &str) -> Result<Local, Error> {
    Local::parse(text).ok_or_else(|| {
        refused(format!("{text:?} is not a place to listen: write it like \"8080\", for this computer only, or \"0.0.0.0:8080\""))
    })
}

/// A path of `needs`, also written as `src/**`.
fn declared_path(root: &Path, text: &str) -> Result<PathBuf, Error> {
    let folder = text.strip_suffix("/**").unwrap_or(text);
    if folder.contains(['*', '?']) {
        return Err(refused(format!("needs takes a file or a folder, and {text:?} is a glob")));
    }
    paths::resolve(root, folder, true, &|_| None)
}

/// Programs and variables have no upper and lower case on Windows.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

pub fn check_path(effect: Effect, path: &Path, shown: &str, allowed: &Scope<PathBuf>, declared: &Scope<PathBuf>) -> Result<(), Error> {
    let under = |folder: &PathBuf| paths::inside(path, folder);
    if !allowed.has(under) {
        return Err(refused(format!("cannot {} {shown}: it is outside of what the user allowed", effect.word())));
    }
    if !declared.has(under) {
        return Err(undeclared(effect, shown, declared));
    }
    Ok(())
}

pub fn check_name(effect: Effect, name: &str, allowed: &Scope<String>, declared: &Scope<String>) -> Result<(), Error> {
    let same = |other: &String| same_name(other, name);
    if !allowed.has(same) {
        let msg = match effect {
            Effect::Exec if exec::is_path(name) => format!("cannot run {name}: a path has to be allowed by the user as it is written"),
            Effect::Exec => format!("cannot run {name}: the user has not allowed it"),
            _ => format!("cannot read the variable {name}: the user has not allowed it"),
        };
        return Err(not_allowed(msg, effect, name));
    }
    if !declared.has(same) {
        return Err(undeclared(effect, name, declared));
    }
    Ok(())
}

/// Names of libraries have no upper and lower case on Windows, and `user32.dll` is `user32`. A path stays as it is written.
fn library(name: &str) -> String {
    if cfg!(windows) && !tanda_ffi::is_path(name) {
        plain(name)
    } else {
        name.to_string()
    }
}

/// Who follows the message has to know what it means.
fn library_not_allowed(msg: String, lib: &str) -> Error {
    not_allowed(format!("{msg}, and allowing a library is allowing everything"), Effect::Lib, lib)
}

pub fn check_library(lib: &str, allowed: &Scope<String>, declared: &Scope<String>) -> Result<(), Error> {
    let name = library(lib);
    if !allowed.has(|a| *a == name) {
        return Err(library_not_allowed(format!("cannot load the library {lib}: the user has not allowed it"), lib));
    }
    if !declared.has(|d| *d == name) {
        return Err(undeclared(Effect::Lib, lib, declared));
    }
    Ok(())
}

pub fn refused(msg: String) -> Error {
    Error::new("R011", msg)
}

/// With the option that allows it, as the command and the configuration of the MCP server take it.
pub fn not_allowed(msg: String, effect: Effect, name: &str) -> Error {
    let word = effect.word();
    let plain = |c: char| c.is_alphanumeric() || "-_./:*[]\\".contains(c);
    // The option has several names with commas between them, so this one cannot be named. Without a name it would allow everything,
    // which nobody should do because of a message.
    if name.trim() != name || name.is_empty() || name.contains(|c: char| c == ',' || c.is_control()) {
        return refused(msg);
    }
    let option = match name.chars().all(plain) {
        true => format!("--allow-{word}={name}"),
        false => format!("\"--allow-{word}={name}\""),
    };
    refused(format!("{msg}; the option {option} allows it"))
}

/// The same for what has no names.
pub fn not_allowed_at_all(msg: &str, effect: Effect) -> Error {
    refused(format!("{msg}; the option --allow-{} allows it", effect.word()))
}

pub fn undeclared<T>(effect: Effect, what: &str, declared: &Scope<T>) -> Error {
    let word = effect.word();
    refused(match declared {
        Scope::Nothing => format!("{what} is not declared: the program has to begin with needs {word}({what:?})"),
        _ => format!("{what} is not in what the program declares: add {word}({what:?}) to its needs"),
    })
}
