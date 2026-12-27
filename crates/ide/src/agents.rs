//! What the agents of the person get from the IDE: `tanda mcp` in their settings, after the person saw the change, and a look at what is
//! open. An agent never talks to the engine. The engine writes a file that only this user can read, and `tanda mcp --ide` reads it. So there
//! is no way back by which an agent could do or allow something.
use crate::disk::Root;
use crate::protocol::Fault;
use crate::runs::How;
use crate::store::{home, private_folder, write_whole};
use crate::{files, lock, needs, Tokens};
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct Agent {
    id: &'static str,
    name: &'static str,
    /// Its settings for one project. The one of the person is not touched.
    file: &'static str,
    /// Under which name it keeps its servers. None: the file is TOML.
    servers: Option<&'static str>,
}

const AGENTS: [Agent; 4] = [
    Agent { id: "claude", name: "Claude Code", file: ".mcp.json", servers: Some("mcpServers") },
    Agent { id: "codex", name: "Codex", file: ".codex/config.toml", servers: None },
    Agent { id: "cursor", name: "Cursor", file: ".cursor/mcp.json", servers: Some("mcpServers") },
    Agent { id: "vscode", name: "VS Code", file: ".vscode/mcp.json", servers: Some("servers") },
];

/// A change that was shown and waits for the yes.
struct Shown {
    path: &'static str,
    text: String,
    mark: bool,
    version: Option<String>,
}

#[derive(Default)]
pub struct Agents(Tokens<Shown>);

fn broken(path: &str, why: impl std::fmt::Display) -> Fault {
    Fault::new("E_IO", format!("{path} cannot be read as settings, so it stays as it is: {why}"))
}

/// The name of the program for the settings: short when every program of this user finds it.
fn command(tanda: Option<&Path>) -> String {
    let file = if cfg!(windows) { "tanda.exe" } else { "tanda" };
    let found = std::env::var_os("PATH").is_some_and(|all| std::env::split_paths(&all).any(|p| p.is_absolute() && p.join(file).is_file()));
    match tanda {
        Some(tanda) if !found => needs::plain(tanda),
        _ => "tanda".into(),
    }
}

/// The arguments that are there already, with ours.
fn with_ide(args: Option<&Json>) -> Json {
    let mut args = args.and_then(Json::as_array).cloned().unwrap_or_default();
    if args.first().and_then(Json::as_str) != Some("mcp") {
        args = vec!["mcp".into()];
    }
    if !args.iter().any(|a| a == "--ide") {
        args.push("--ide".into());
    }
    args.into()
}

/// The new text of the settings. The same one when nothing is missing.
fn settings(agent: &Agent, old: &str, command: &str) -> Result<String, Fault> {
    let Some(servers) = agent.servers else {
        let now: toml::Table = toml::from_str(old).map_err(|e| broken(agent.file, e.message()))?;
        return match now.get("mcp_servers").and_then(|s| s.get("tanda")) {
            Some(server)
                if server.get("args").and_then(|a| a.as_array()).is_some_and(|a| a.iter().any(|a| a.as_str() == Some("--ide"))) =>
            {
                Ok(old.into())
            }
            Some(_) => Err(Fault::new("E_EXISTS", format!("{} has a server with the name tanda: add \"--ide\" to its args", agent.file))),
            None => {
                let gap = match old {
                    "" => "",
                    _ if old.ends_with('\n') => "\n",
                    _ => "\n\n",
                };
                // A text in JSON is one in TOML too.
                let (command, args) = (json!(command), "[\"mcp\", \"--ide\"]");
                Ok(format!("{old}{gap}[mcp_servers.tanda]\ncommand = {command}\nargs = {args}\ntool_timeout_sec = 120\n"))
            }
        };
    };
    let mut now: Json = match old.trim() {
        "" => json!({}),
        _ => serde_json::from_str(old).map_err(|e| broken(agent.file, e))?,
    };
    let missing = || broken(agent.file, "an object is missing");
    let all = now.as_object_mut().ok_or_else(missing)?.entry(servers).or_insert_with(|| json!({})).as_object_mut().ok_or_else(missing)?;
    let before = all.get("tanda").cloned();
    let mut server = before.clone().filter(Json::is_object).unwrap_or_else(|| {
        let mut new = Map::new();
        if agent.id == "vscode" {
            new.insert("type".into(), "stdio".into());
        }
        new.insert("command".into(), command.into());
        new.into()
    });
    server["args"] = with_ide(server.get("args"));
    if before.as_ref() == Some(&server) {
        return Ok(old.into());
    }
    all.insert("tanda".into(), server);
    let mut text = serde_json::to_string_pretty(&now).map_err(|e| broken(agent.file, e))? + "\n";
    if old.contains("\r\n") {
        text = text.replace('\n', "\r\n");
    }
    Ok(text)
}

/// The settings of an agent as they are: text, mark, version.
fn current(root: &Root, agent: &Agent) -> Result<(String, bool, Option<String>), Fault> {
    match files::read(root, agent.file) {
        Ok(file) => {
            let part = |name: &str| file[name].as_str().unwrap_or("").to_string();
            Ok((part("text"), file["mark"] == true, Some(part("version"))))
        }
        Err(e) if e.code == "E_NOT_FOUND" => Ok((String::new(), false, None)),
        Err(e) => Err(e),
    }
}

impl Agents {
    pub fn list(&self, root: &Root) -> Json {
        let one = |agent: &Agent| {
            // `tanda` has no part in whether it is ready.
            let ready =
                current(root, agent).is_ok_and(|(old, ..)| !old.is_empty() && settings(agent, &old, "tanda").is_ok_and(|new| new == old));
            json!({"id": agent.id, "name": agent.name, "path": agent.file, "ready": ready})
        };
        AGENTS.iter().map(one).collect()
    }

    pub fn show(&self, root: &Root, id: &str, tanda: Option<&Path>) -> Result<Json, Fault> {
        let agent = AGENTS.iter().find(|a| a.id == id).ok_or_else(|| Fault::new("E_INPUT", "agent is one of agents.list"))?;
        let (old, mark, version) = current(root, agent)?;
        let text = settings(agent, &old, &command(tanda))?;
        let names = (if version.is_some() { format!("a/{}", agent.file) } else { "/dev/null".into() }, format!("b/{}", agent.file));
        let diff = similar::TextDiff::from_lines(&old, &text).unified_diff().context_radius(3).header(&names.0, &names.1).to_string();
        let words = json!({
            "en": format!(
                "{} is changed. With it, {} can run Tanda programs that read and change the files of this folder. All agents that you set up like this can see what is open in the IDE: the file, the selected text, the errors, and the results of the last run and the last tests.",
                agent.file, agent.name
            ),
            "es": format!(
                "Se cambia {}. Con eso, {} puede correr programas de Tanda que leen y cambian los archivos de esta carpeta. Todos los agentes que configures así pueden ver lo que está abierto en el IDE: el archivo, el texto seleccionado, los errores y los resultados de la última corrida y de las últimas pruebas.",
                agent.file, agent.name
            ),
        });
        let token = self.0.give(Shown { path: agent.file, text, mark, version })?;
        Ok(json!({"agent": agent.id, "path": agent.file, "diff": diff, "words": words, "token": token}))
    }

    /// Writes exactly what was shown, when the file is still the one that it was made from.
    pub fn write(&self, root: &Root, token: &str) -> Result<(&'static str, PathBuf), Fault> {
        let shown = self.0.take(token)?;
        if shown.version.is_none() {
            drop(root.parent_made(shown.path)?);
        }
        let (place, _) = files::write(root, shown.path, &shown.text, shown.mark, shown.version.as_deref())?;
        Ok((shown.path, place))
    }

    pub fn forget(&self) {
        self.0.clear();
    }
}

// ---- What is open

/// Signs of a selected or printed text that an agent gets
const TEXT: usize = 20_000;
const ERRORS: usize = 200;

#[derive(Default)]
struct Now {
    folder: Option<String>,
    open: Json,
    errors: BTreeMap<String, Vec<Json>>,
    run: Json,
    tests: Json,
    share: bool,
    changed: bool,
    /// The file, and the lock that says that this window lives
    file: Option<(PathBuf, File)>,
}

pub struct View {
    home: PathBuf,
    now: Mutex<Now>,
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(TEXT) {
        Some((at, _)) => format!("{}\n... {} more bytes are not shown", &text[..at], text.len() - at),
        None => text.into(),
    }
}

fn path_of(address: &str) -> Option<String> {
    let mut bytes = vec![];
    let mut rest = address.strip_prefix("file:///")?.bytes();
    while let Some(b) = rest.next() {
        bytes.push(match b {
            b'%' => {
                let mut digit = || Some((rest.next()? as char).to_digit(16)? as u8);
                digit()? * 16 + digit()?
            }
            b => b,
        });
    }
    String::from_utf8(bytes).ok()
}

impl View {
    pub fn new(home: PathBuf) -> View {
        View { home, now: Mutex::default() }
    }

    fn change(&self, f: impl FnOnce(&mut Now)) {
        let mut now = lock(&self.now);
        f(&mut now);
        now.changed = true;
    }

    /// Everything else was about the folder before.
    pub fn folder(&self, place: Option<&str>) {
        self.change(|now| {
            let (share, file) = (now.share, now.file.take());
            *now = Now { folder: place.map(String::from), share, file, ..Now::default() };
        });
        self.save();
    }

    pub fn share(&self, share: bool) {
        self.change(|now| now.share = share);
        self.save();
    }

    pub fn look(&self, input: &Json) -> Result<(), Fault> {
        let wrong = |why: &str| Err(Fault::new("E_INPUT", why));
        let open = match &input["path"] {
            Json::Null => Json::Null,
            Json::String(path) => {
                crate::paths::parts(path)?;
                let (line, column) = (input["line"].as_u64().unwrap_or(1), input["column"].as_u64().unwrap_or(1));
                let selected = input["selected"].as_str().unwrap_or("");
                json!({"path": path, "line": line, "column": column, "selected": cut(selected), "unsaved": input["unsaved"] == true})
            }
            _ => return wrong("path is the open file, or null"),
        };
        self.change(|now| now.open = open);
        Ok(())
    }

    /// Looks for the errors in what the language server says.
    pub fn errors(&self, message: &Json) {
        if message["method"] != "textDocument/publishDiagnostics" {
            return;
        }
        let Some(path) = message["params"]["uri"].as_str().and_then(path_of) else { return };
        let list = message["params"]["diagnostics"].as_array();
        let one = |d: &Json| {
            let at = &d["range"]["start"];
            let place = |name: &str| at[name].as_u64().map(|n| n + 1);
            json!({"path": path, "line": place("line"), "column": place("character"), "code": d["code"], "message": d["message"]})
        };
        let all: Vec<Json> = list.into_iter().flatten().take(ERRORS).map(one).collect();
        self.change(|now| {
            if all.is_empty() {
                now.errors.remove(&path);
            } else {
                now.errors.insert(path, all);
            }
        });
    }

    pub fn ran(&self, how: How, path: &str, answer: &Json) {
        let mut out = json!({"path": path});
        if how == How::Test {
            out["tests"] = answer["tests"].clone();
            out["problems"] = answer["problems"].clone();
            for test in out["tests"].as_array_mut().into_iter().flatten() {
                test["printed"] = cut(test["printed"].as_str().unwrap_or("")).into();
            }
            return self.change(|now| now.tests = out);
        }
        out["plan"] = (how == How::Plan).into();
        for name in ["ok", "problems", "ran", "milliseconds"] {
            out[name] = answer[name].clone();
        }
        for name in ["value", "printed"] {
            out[name] = cut(answer[name].as_str().unwrap_or("")).into();
        }
        let short = |c: &Json| json!({"path": c["path"], "kind": c["kind"], "added": c["added"], "removed": c["removed"]});
        out["changes"] = answer["changes"].as_array().into_iter().flatten().map(short).collect();
        self.change(|now| now.run = out);
    }

    /// Writes it when something is new and the person allowed it. Otherwise there is no file.
    pub fn save(&self) {
        let mut now = lock(&self.now);
        if !now.changed {
            return;
        }
        now.changed = false;
        let Some(folder) = now.folder.clone().filter(|_| now.share) else {
            now.file.take().into_iter().for_each(clean);
            return;
        };
        if now.file.is_none() {
            now.file = window(&self.home);
        }
        let errors: Vec<&Json> = now.errors.values().flatten().take(ERRORS).collect();
        let all = json!({"folder": folder, "open": now.open, "errors": errors, "run": now.run, "tests": now.tests});
        if let Some((file, _)) = &now.file {
            if let Err(e) = write_whole(file, all.to_string().as_bytes(), false) {
                eprintln!("cannot write what agents may read: {e}");
            }
        }
    }

    pub fn end(&self) {
        let mut now = lock(&self.now);
        now.folder = None;
        now.file.take().into_iter().for_each(clean);
    }
}

fn clean((file, lock): (PathBuf, File)) {
    drop(lock);
    let _ = fs::remove_file(file.with_extension("lock"));
    let _ = fs::remove_file(file);
}

fn window(home: &Path) -> Option<(PathBuf, File)> {
    let folder = home.join("windows");
    private_folder(home).and_then(|()| private_folder(&folder)).ok()?;
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).ok()?;
    let file = folder.join(format!("{}-{:016x}.json", std::process::id(), u64::from_ne_bytes(bytes)));
    let lock = File::create_new(file.with_extension("lock")).ok()?;
    lock.try_lock().ok()?;
    Some((file, lock))
}

/// What the window with this folder shows, for `tanda mcp --ide`. The newest one when there are several. `home`: None is the usual place.
pub fn window_of(folder: &Path, own: Option<PathBuf>) -> Result<Json, String> {
    let none = || {
        "The Tanda IDE has no window with this folder, or it does not share what is open. The person can turn that on in its settings."
            .to_string()
    };
    let place = Root::new(folder).map_err(|e| e.message)?;
    let place = needs::plain(&place.real);
    let folder = own.or_else(home).ok_or_else(none)?.join("windows");
    let mut found = None;
    for entry in fs::read_dir(folder).map_err(|_| none())?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        // Whoever can take the lock knows that the window is gone.
        let lock = path.with_extension("lock");
        if File::open(&lock).is_ok_and(|f| f.try_lock_shared().is_ok()) {
            let _ = fs::remove_file(&lock);
            let _ = fs::remove_file(&path);
            continue;
        }
        let Some(json) = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Json>(&b).ok()) else { continue };
        let time = entry.metadata().and_then(|m| m.modified()).ok();
        if json["folder"] == *place && found.as_ref().is_none_or(|(then, _)| *then < time) {
            found = Some((time, json));
        }
    }
    found.map(|(_, json)| json).ok_or_else(none)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_agents_keep_what_is_there() {
        let of = |id: &str| AGENTS.iter().find(|a| a.id == id).unwrap();
        let new = settings(of("claude"), "", "tanda").unwrap();
        assert_eq!(
            serde_json::from_str::<Json>(&new).unwrap(),
            json!({"mcpServers": {"tanda": {"command": "tanda", "args": ["mcp", "--ide"]}}})
        );
        assert_eq!(settings(of("claude"), &new, "other").unwrap(), new);
        let old = r#"{"x": 1, "mcpServers": {"a": {}, "tanda": {"command": "/t", "args": ["mcp", "--allow-exec=git"], "env": {}}}}"#;
        let changed: Json = serde_json::from_str(&settings(of("claude"), old, "tanda").unwrap()).unwrap();
        assert_eq!(changed["mcpServers"]["tanda"], json!({"command": "/t", "args": ["mcp", "--allow-exec=git", "--ide"], "env": {}}));
        assert_eq!((&changed["x"], &changed["mcpServers"]["a"]), (&json!(1), &json!({})));
        for bad in ["// note\n{}", "[]", r#"{"mcpServers": 3}"#, "{"] {
            assert_eq!(settings(of("claude"), bad, "tanda").unwrap_err().code, "E_IO", "{bad}");
        }
        let toml = settings(of("codex"), "model = \"x\"", r"C:\a b\tanda.exe").unwrap();
        assert!(toml.starts_with("model = \"x\"\n\n[mcp_servers.tanda]\n"), "{toml}");
        let table: toml::Table = toml::from_str(&toml).unwrap();
        assert_eq!(table["mcp_servers"]["tanda"]["command"].as_str(), Some(r"C:\a b\tanda.exe"));
        assert_eq!(settings(of("codex"), &toml, "tanda").unwrap(), toml);
        assert_eq!(settings(of("codex"), "[mcp_servers.tanda]\ncommand = \"t\"", "tanda").unwrap_err().code, "E_EXISTS");
        assert_eq!(settings(of("codex"), "a = ", "tanda").unwrap_err().code, "E_IO");
    }

    #[test]
    fn addresses_become_paths() {
        assert_eq!(path_of("file:///src/a%C3%B1o%20b.tanda").as_deref(), Some("src/año b.tanda"));
        assert_eq!(path_of("file:///%"), None);
        assert_eq!(path_of("untitled:1"), None);
    }
}
