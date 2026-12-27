//! From what a program declares to what the person is asked. One `Grant` is the smallest thing that can be allowed: one name of one kind.
use crate::protocol::Fault;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use tanda_core::{Effect, Error, Need};
use tanda_host::{Allow, Options};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Write,
    Read,
    Exec,
    Net,
    Listen,
    Env,
    Lib,
    Window,
    Sound,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Grant {
    pub kind: Kind,
    /// It reaches something that is not in the open folder. Always true for what is not a file.
    pub outside: bool,
    /// None: everything of this kind. Files in the folder have their path from there, others their whole path.
    pub name: Option<String>,
}

/// Without the form that only Windows understands.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    }
}

/// What this program needs and what is not a matter of course. Reading in the folder is.
pub fn wanted(root: &Path, needs: &[Need], plan: bool) -> Result<Vec<Grant>, Error> {
    let mut all = vec![];
    for need in needs {
        let kind = match need.effect {
            Effect::Write => Kind::Write,
            Effect::Read => Kind::Read,
            // A plan starts nothing, so nobody is asked.
            Effect::Exec if plan => continue,
            Effect::Exec => Kind::Exec,
            Effect::Net => Kind::Net,
            Effect::Listen if plan => continue,
            Effect::Listen => Kind::Listen,
            Effect::Env => Kind::Env,
            Effect::Lib if plan => continue,
            Effect::Lib => Kind::Lib,
            Effect::Window if plan => continue,
            Effect::Window => Kind::Window,
            Effect::Sound if plan => continue,
            Effect::Sound => Kind::Sound,
            Effect::None => continue,
        };
        let files = matches!(kind, Kind::Write | Kind::Read);
        if need.scope.is_empty() {
            // All files that are allowed, and those are the ones of the folder.
            all.push(Grant { kind, outside: !files, name: None });
        }
        for name in &need.scope {
            all.push(if files {
                let (place, inside) = tanda_host::declared_place(root, name)?;
                let text = match inside {
                    true => place.strip_prefix(root).unwrap_or(&place).to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                    false => plain(&place),
                };
                Grant { kind, outside: !inside, name: Some(text).filter(|t| !t.is_empty()) }
            } else {
                Grant { kind, outside: true, name: Some(name.clone()) }
            });
        }
    }
    all.retain(|g| g.kind != Kind::Read || g.outside);
    all.sort();
    all.dedup();
    let whole = all.clone();
    all.retain(|g| !whole.iter().any(|w| w != g && w.covers(g)));
    Ok(all)
}

/// Is it this folder, or in it? With the letters of the system.
fn inside(path: &str, folder: &str) -> bool {
    let key = |text: &str| PathBuf::from(if cfg!(windows) { text.to_lowercase() } else { text.into() });
    key(path).starts_with(key(folder))
}

impl Grant {
    /// Does it already allow the other one?
    pub fn covers(&self, other: &Grant) -> bool {
        if (self.kind, self.outside) != (other.kind, other.outside) {
            return false;
        }
        let (Some(own), Some(name)) = (&self.name, &other.name) else { return self.name.is_none() };
        match self.kind {
            Kind::Write | Kind::Read => inside(name, own),
            // `*.example.com` and `example.com:81` are only the same as themselves: asking once more is better than allowing too much.
            Kind::Net | Kind::Listen => own.eq_ignore_ascii_case(name),
            Kind::Exec | Kind::Env | Kind::Lib if cfg!(windows) => own.eq_ignore_ascii_case(name),
            Kind::Exec | Kind::Env | Kind::Lib | Kind::Window | Kind::Sound => own == name,
        }
    }

    pub fn id(&self) -> String {
        crate::store::id_of(&json!(self).to_string())
    }
}

/// The options of a run that may do exactly this.
pub fn options(root: &Path, wanted: &[Grant], needs: &[Need], plan: bool) -> Options {
    let places = |kind| wanted.iter().filter(|g| g.kind == kind && g.outside).filter_map(|g| g.name.clone().map(PathBuf::from)).collect();
    // As the program writes them, which is how the host compares them. All of them were allowed before this is called.
    let names = |effect| {
        let all: Vec<&Need> = needs.iter().filter(|n| n.effect == effect).collect();
        match all.iter().any(|n| n.scope.is_empty()) {
            true => Allow::All,
            false if all.is_empty() => Allow::Nothing,
            false => Allow::These(all.iter().flat_map(|n| n.scope.clone()).collect()),
        }
    };
    Options {
        root: root.into(),
        read: places(Kind::Read),
        write: places(Kind::Write),
        exec: names(Effect::Exec),
        net: names(Effect::Net),
        listen: names(Effect::Listen),
        env: names(Effect::Env),
        lib: names(Effect::Lib),
        window: wanted.iter().any(|g| g.kind == Kind::Window),
        sound: wanted.iter().any(|g| g.kind == Kind::Sound),
        plan,
        ..Options::default()
    }
}

/// As `Permission` in host.d.ts: one for each kind and reach.
pub fn permissions(grants: &[Grant]) -> Vec<Json> {
    let mut groups: Vec<Vec<&Grant>> = vec![];
    for grant in grants {
        match groups.last_mut().filter(|g| (g[0].kind, g[0].outside) == (grant.kind, grant.outside)) {
            Some(group) => group.push(grant),
            None => groups.push(vec![grant]),
        }
    }
    groups.iter().map(|group| permission(group)).collect()
}

pub fn permission(group: &[&Grant]) -> Json {
    let (kind, outside) = (group[0].kind, group[0].outside);
    let names: Vec<&str> = group.iter().filter_map(|g| g.name.as_deref()).collect();
    let reach = match (kind, outside) {
        (Kind::Exec, _) => "all",
        (_, true) if names.is_empty() => "all",
        (_, true) => "outside",
        (_, false) => "folder",
    };
    let (en, es) = words(kind, outside, &names);
    json!({"kind": kind, "names": names, "reach": reach, "words": {"en": en, "es": es}})
}

fn words(kind: Kind, outside: bool, names: &[&str]) -> (String, String) {
    let (a, b) = (listed(names, "and"), listed(names, "y"));
    let many = names.len() > 1;
    let place = |one: &'static str, more: &'static str| if many { more } else { one };
    match kind {
        Kind::Write if names.is_empty() => (
            "It can change, create and delete every file in this folder.".into(),
            "Puede cambiar, crear y borrar cualquier archivo de esta carpeta.".into(),
        ),
        Kind::Write if !outside => (
            format!("In this folder, it can change, create and delete {a} and all that is in {}.", place("it", "them")),
            format!("En esta carpeta, puede cambiar, crear y borrar {b} y todo lo que {} adentro.", place("tenga", "tengan")),
        ),
        Kind::Write => (
            format!("It can change, create and delete files outside of this folder: {a} and all that is in {}.", place("it", "them")),
            format!(
                "Puede cambiar, crear y borrar archivos fuera de esta carpeta: {b} y todo lo que {} adentro.",
                place("tenga", "tengan")
            ),
        ),
        Kind::Read => (
            format!("It can read files outside of this folder: {a} and all that is in {}.", place("it", "them")),
            format!("Puede leer archivos fuera de esta carpeta: {b} y todo lo que {} adentro.", place("tenga", "tengan")),
        ),
        Kind::Exec if names.is_empty() => (
            "It can start any program of this computer. Tanda does not limit what those do.".into(),
            "Puede iniciar cualquier programa de esta computadora. Tanda no limita lo que hagan esos programas.".into(),
        ),
        Kind::Exec => (
            format!(
                "It can start the {} {a}. Tanda does not limit what {} does.",
                place("program", "programs"),
                place("it", "each of them")
            ),
            format!(
                "Puede iniciar {} {b}. Tanda no limita lo que {}.",
                place("el programa", "los programas"),
                place("haga ese programa", "hagan esos programas")
            ),
        ),
        Kind::Net if names.is_empty() => (
            "It can send and receive data over the network, with any address.".into(),
            "Puede enviar y recibir datos por la red, con cualquier dirección.".into(),
        ),
        Kind::Net => (
            format!("It can send and receive data over the network with {a}."),
            format!("Puede enviar y recibir datos por la red con {b}."),
        ),
        Kind::Listen if names.is_empty() => (
            "It can wait for connections and packets from others on any port.".into(),
            "Puede esperar conexiones y paquetes de otros en cualquier puerto.".into(),
        ),
        Kind::Listen => (
            format!("It can wait for connections and packets from others on {a}."),
            format!("Puede esperar conexiones y paquetes de otros en {b}."),
        ),
        Kind::Env if names.is_empty() => (
            "It can read all environment variables of this computer. They may have passwords and keys.".into(),
            "Puede leer todas las variables de entorno de esta computadora. Pueden tener contraseñas y claves.".into(),
        ),
        Kind::Env => (
            format!("It can read the environment {} {a}.", place("variable", "variables")),
            format!("Puede leer {} de entorno {b}.", place("la variable", "las variables")),
        ),
        Kind::Lib if names.is_empty() => (
            "It can call functions of any library of this computer. A library can do everything that you can.".into(),
            "Puede llamar funciones de cualquier biblioteca de esta computadora. Una biblioteca puede hacer todo lo que podés hacer vos."
                .into(),
        ),
        Kind::Lib => (
            format!("It can call functions of the {} {a}. A library can do everything that you can.", place("library", "libraries")),
            format!(
                "Puede llamar funciones de {} {b}. Una biblioteca puede hacer todo lo que podés hacer vos.",
                place("la biblioteca", "las bibliotecas")
            ),
        ),
        Kind::Window => (
            "It can open windows on your screen and read what is typed into them.".into(),
            "Puede abrir ventanas en tu pantalla y leer lo que se escriba en ellas.".into(),
        ),
        Kind::Sound => ("It can play sounds on this computer.".into(), "Puede reproducir sonidos en esta computadora.".into()),
    }
}

/// `"a", "b" and "c"`. None is left out, however many there are.
fn listed(names: &[&str], and: &str) -> String {
    let quoted: Vec<String> = names.iter().map(|n| quoted(n)).collect();
    match quoted.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} {and} {last}", rest.join(", ")),
        _ => quoted.concat(),
    }
}

/// In quotes that the name cannot end, and with every sign that cannot be seen, or that turns the text, as its code.
pub fn quoted(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || (c.is_whitespace() && c != ' ')
            || matches!(c as u32,
                0xAD | 0x34F | 0x61C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x2028..=0x202E
                | 0x2060..=0x206F | 0x2800 | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB | 0xE0000..=0xE0FFF)
    };
    let mut out = String::from('"');
    for c in name.chars() {
        match c {
            '"' | '“' | '”' | '„' | '«' | '»' => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c if hidden(c) => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// "no", "once" or "folder".
pub fn answer(text: &Json) -> Result<Option<bool>, Fault> {
    match text.as_str() {
        Some("no") => Ok(None),
        Some("once") => Ok(Some(false)),
        Some("folder") => Ok(Some(true)),
        _ => Err(Fault::new("E_INPUT", "the answer is no, once or folder")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(kind: Kind, outside: bool, name: &str) -> Grant {
        Grant { kind, outside, name: Some(name).filter(|n| !n.is_empty()).map(String::from) }
    }

    #[test]
    fn what_was_allowed_covers_the_same_and_what_is_in_it() {
        let git = grant(Kind::Exec, true, "git");
        assert!(git.covers(&git) && !git.covers(&grant(Kind::Exec, true, "npm")) && !git.covers(&grant(Kind::Env, true, "git")));
        assert!(!git.covers(&grant(Kind::Exec, true, "")) && grant(Kind::Exec, true, "").covers(&git));
        assert_eq!(git.covers(&grant(Kind::Exec, true, "GIT")), cfg!(windows));
        let src = grant(Kind::Write, false, "src");
        assert!(src.covers(&grant(Kind::Write, false, "src/a")) && !src.covers(&grant(Kind::Write, false, "src2")));
        assert!(!src.covers(&grant(Kind::Write, true, "src")) && !src.covers(&grant(Kind::Write, false, "")));
        assert!(!grant(Kind::Write, false, "").covers(&grant(Kind::Write, true, "/etc")));
        let net = grant(Kind::Net, true, "*.example.com");
        assert!(!net.covers(&grant(Kind::Net, true, "a.example.com")) && net.covers(&grant(Kind::Net, true, "*.EXAMPLE.com")));
    }

    #[test]
    fn a_name_cannot_become_a_part_of_the_sentence() {
        assert_eq!(quoted("git"), "\"git\"");
        assert_eq!(quoted("a\" and nothing else"), "\"a\\u{22} and nothing else\"");
        assert_eq!(quoted("\u{202e}tig\u{200b}\n"), "\"\\u{202e}tig\\u{200b}\\u{a}\"");
        assert_eq!(quoted("año nuevo"), "\"año nuevo\"");
        let both = [&grant(Kind::Exec, true, "git"), &grant(Kind::Exec, true, "npm")];
        let shown = permission(&both);
        assert_eq!(shown["words"]["es"], "Puede iniciar los programas \"git\" y \"npm\". Tanda no limita lo que hagan esos programas.");
        assert_eq!((&shown["reach"], &shown["names"]), (&json!("all"), &json!(["git", "npm"])));
    }
}
