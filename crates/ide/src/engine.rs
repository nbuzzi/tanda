//! The engine: one window with at most one open folder, and all calls of `protocol.json`.
use crate::agents::{Agents, View};
use crate::debug::{Command as DebugCommand, Debugger};
use crate::disk::{fault, Root};
use crate::files::{self, Kept};
use crate::language::{Language, Said};
use crate::needs;
use crate::protocol::{self, Fault};
use crate::runs::{tag, How, Job, Question};
use crate::search::Search;
use crate::session::{Call, Engine, Events};
use crate::store::{id_of, Known, Settings, Store};
use crate::terminal::{shells, Shell, Terminals};
use crate::watch::Watch;
use crate::{basic, disk, lock, store, Tokens};
use serde_json::{json, Value as Json};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// How often it looks whether another window changed the settings
const LOOK: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Options {
    /// Where settings, trust and drafts are kept. None: the usual place of this user.
    pub home: Option<PathBuf>,
    /// The program `tanda`, which is started with `lsp` as the language server and for runs of native code. None: the server runs on a
    /// thread of this process, and programs run in the interpreter.
    pub tanda: Option<PathBuf>,
}

/// The open folder and all that runs in it.
pub struct Open {
    pub id: String,
    pub root: Arc<Root>,
    /// The same place, in the form that other programs understand
    pub work: PathBuf,
    pub place: String,
    closed: AtomicBool,
    pub program: Mutex<Option<Arc<Job>>>,
    pub debugger: Debugger,
    pub questions: Tokens<Question>,
    trust: Tokens<()>,
    agents: Agents,
    terminals: Terminals,
    language: Language,
    pub watch: Watch,
    /// What was removed, and the folder outside of this one that has it
    kept: Mutex<Vec<(String, Kept)>>,
    keep: Mutex<Option<PathBuf>>,
}

impl Open {
    pub fn closed(&self) -> bool {
        self.closed.load(SeqCst)
    }

    /// Programs, questions and terminals: what needs trust.
    fn stop(&self) {
        let job = lock(&self.program).clone();
        if let Some(Err(error)) = job.map(|job| job.stop()) {
            eprintln!("{}", error.msg);
        }
        self.debugger.command(DebugCommand::Stop);
        self.questions.clear();
        self.agents.forget();
        self.terminals.stop();
    }

    fn close(&self) {
        self.closed.store(true, SeqCst);
        self.stop();
        self.trust.clear();
        self.language.stop();
        self.watch.stop();
        lock(&self.kept).clear();
        if let Some(keep) = lock(&self.keep).take() {
            let _ = disk::delete(&keep);
        }
    }

    /// A free place for something that is removed.
    fn place_for(&self, store: &Store) -> Result<(String, PathBuf), Fault> {
        let mut keep = lock(&self.keep);
        let folder = match &*keep {
            Some(folder) => folder.clone(),
            None => keep.insert(store.removed()?).clone(),
        };
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|e| Fault::new("E_IO", e.to_string()))?;
        let id = format!("{:016x}", u64::from_ne_bytes(bytes));
        let place = folder.join(&id);
        Ok((id, place))
    }
}

/// A call that is being done, and the folder that it began with.
pub struct Going<'a> {
    pub call: &'a Call,
    pub open: &'a Open,
}

impl Going<'_> {
    pub fn stopped(&self) -> bool {
        self.call.cancelled() || self.open.closed()
    }
}

pub struct Inner {
    pub store: Store,
    home: PathBuf,
    tanda: Option<PathBuf>,
    events: Events,
    open: Mutex<Option<Arc<Open>>>,
    /// Held while a folder is opened or closed
    changing: Mutex<()>,
    shells: Vec<Shell>,
    settings: Mutex<Settings>,
    /// The folder that the window knows, and whether it is trusted
    told: Mutex<Option<(String, bool)>>,
    pub view: View,
    ended: AtomicBool,
}

/// One engine. Copies are the same one.
#[derive(Clone)]
pub struct Local(Arc<Inner>);

impl Deref for Local {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn text<'a>(input: &'a Json, name: &str) -> Result<&'a str, Fault> {
    input[name].as_str().ok_or_else(|| Fault::new("E_INPUT", format!("{name} has to be a text")))
}

fn yes(input: &Json, name: &str) -> Result<bool, Fault> {
    match &input[name] {
        Json::Null => Ok(false),
        Json::Bool(yes) => Ok(*yes),
        _ => Err(Fault::new("E_INPUT", format!("{name} is true or false"))),
    }
}

fn version(input: &Json) -> Result<Option<&str>, Fault> {
    match input.get("version") {
        Some(Json::Null) => Ok(None),
        Some(Json::String(version)) => Ok(Some(version)),
        _ => Err(Fault::new("E_INPUT", "version is the one of files.read, or null")),
    }
}

impl Local {
    pub fn new(events: Events, options: Options) -> Local {
        // Without any place nothing can be kept, and so nothing is trusted. No system can make a folder with this name.
        let home = options.home.or_else(store::home).unwrap_or_else(|| PathBuf::from("\0"));
        let store = Store::new(home.clone());
        let shells = shells();
        let settings = Mutex::new(usable(store.state().settings, &shells));
        let inner = Inner {
            view: View::new(home.clone()),
            store,
            home,
            tanda: options.tanda,
            events,
            open: Mutex::default(),
            changing: Mutex::default(),
            shells,
            settings,
            told: Mutex::default(),
            ended: AtomicBool::new(false),
        };
        let local = Local(Arc::new(inner));
        let weak = Arc::downgrade(&local.0);
        let _ = std::thread::Builder::new().name("look".into()).spawn(move || look(weak));
        local
    }

    pub(crate) fn tanda(&self) -> Option<&Path> {
        self.tanda.as_deref()
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    fn now(&self) -> Option<Arc<Open>> {
        lock(&self.open).clone()
    }

    /// For a window that is asked to show a file: the folder that has it, as far as this user has opened one. The open folder comes first, then
    /// the closest one of the recent ones.
    pub fn folder_of(&self, file: &Path) -> Option<PathBuf> {
        let has = |place: &String| file.starts_with(place);
        let open = self.now().map(|open| open.place.clone()).filter(has);
        let recent = || {
            let state = self.store.state();
            let all = state.recent().map(|f| f.place.clone()).filter(has);
            all.max_by_key(|place| place.len()).filter(|place| Path::new(place).is_dir())
        };
        open.or_else(recent).map(PathBuf::from)
    }

    /// The open folder, as [`Local::open`] names its `place`
    pub fn current(&self) -> Option<PathBuf> {
        self.now().map(|open| PathBuf::from(&open.place))
    }

    fn need(&self) -> Result<Arc<Open>, Fault> {
        self.now().ok_or_else(|| Fault::new("E_NO_FOLDER", "no folder is open"))
    }

    /// What is remembered about a folder, as it is on the disk now.
    pub fn known(&self, open: &Open) -> Known {
        self.store.state().folder(&open.place).cloned().unwrap_or_default()
    }

    fn folder(&self, open: &Open) -> Json {
        folder(&open.place, self.known(open).trusted)
    }

    fn tell_folder(&self) -> Json {
        let folder = self.now().map(|open| self.folder(&open));
        *lock(&self.told) = folder.as_ref().map(|f| (f["id"].as_str().unwrap_or("").into(), f["trusted"] == true));
        self.events.send("folder.changed", json!({"folder": folder}));
        json!({"folder": folder})
    }

    pub fn open(&self, path: &Path) -> Result<Json, Fault> {
        let _changing = lock(&self.changing);
        if !path.is_absolute() {
            return Err(Fault::new("E_INPUT", "a folder is opened by its whole path"));
        }
        let root = Arc::new(Root::new(path)?);
        if root.real.to_str().is_none() {
            return Err(Fault::new("E_PATH", "the name of this folder is not valid text"));
        }
        let work = dunce::canonicalize(&root.real).map_err(|e| fault(&e))?;
        let place = needs::plain(&root.real);
        self.close();
        if self.ended.load(SeqCst) {
            return Err(Fault::new("E_ENDED", "the engine is ending"));
        }
        let open = Open {
            id: id_of(&place),
            watch: Watch::new(root.clone(), self.events.clone()),
            root,
            work,
            place,
            closed: AtomicBool::new(false),
            program: Mutex::default(),
            debugger: Debugger::default(),
            questions: Tokens::default(),
            trust: Tokens::default(),
            agents: Agents::default(),
            terminals: Terminals::default(),
            language: Language::default(),
            kept: Mutex::default(),
            keep: Mutex::default(),
        };
        // When this cannot be written the folder opens all the same. It will not be in the list, and nothing can be trusted.
        if let Err(error) = self.store.change(|state| state.opened(&open.place)) {
            eprintln!("cannot write the settings: {}", error.message);
        }
        self.view.folder(Some(&open.place));
        *lock(&self.open) = Some(Arc::new(open));
        Ok(self.tell_folder())
    }

    fn close(&self) {
        let old = lock(&self.open).take();
        if let Some(open) = old {
            open.close();
            self.view.folder(None);
        }
    }

    /// Remembers what a program did, for the agents of the person, and gives it back.
    pub fn seen(&self, open: &Open, how: How, path: &str, answer: Json) -> Json {
        if !open.closed() {
            self.view.ran(how, path, &answer);
        }
        answer
    }

    fn language(&self, open: &Arc<Open>) -> Result<Json, Fault> {
        let weak = Arc::downgrade(&self.0);
        let events = self.events.clone();
        let tell = move |said| match said {
            Said::Message(message) => {
                if let Some(inner) = weak.upgrade() {
                    inner.view.errors(&message);
                }
                events.send("language.message", json!({"message": message}));
            }
            Said::Ended => events.send("language.ended", json!({})),
        };
        let place = if self.home.is_dir() { self.home.clone() } else { std::env::temp_dir() };
        open.language.start(self.tanda.as_deref(), &place, tell)?;
        if open.closed() {
            open.language.stop();
        }
        Ok(json!({}))
    }

    fn terminal(&self, open: &Open, input: &Json) -> Result<Json, Fault> {
        // Held open until the shell has it.
        let dir = open.root.dir(input["path"].as_str().unwrap_or(""))?;
        let wanted = self.settings().shell;
        let shell = self.shells.iter().find(|s| s.id == wanted).ok_or_else(|| Fault::new("E_IO", "there is no shell on this computer"))?;
        let answer = open.terminals.open(shell, &dir.real, input, &self.events)?;
        if open.closed() || !self.known(open).trusted {
            open.terminals.stop();
            return Err(Fault::new("E_TRUST", "this folder is not trusted any more"));
        }
        Ok(answer)
    }

    fn set(&self, input: &Json) -> Result<Json, Fault> {
        let wrong = |why: String| Fault::new("E_INPUT", why);
        let some = input["settings"].as_object().ok_or_else(|| wrong("settings has the ones to change".into()))?;
        let mut new = json!(self.settings());
        for (name, value) in some {
            if new.get(name).is_none() {
                return Err(wrong(format!("there is no setting {name:?}")));
            }
            new[name] = value.clone();
        }
        let ids: Vec<String> = self.shells.iter().map(|s| s.id.clone()).collect();
        let new = serde_json::from_value::<Settings>(new).ok().filter(|s| s.valid(&ids));
        let new = new.ok_or_else(|| wrong("a setting has a value that it cannot have".into()))?;
        self.store.change(|state| state.settings = new.clone())?;
        self.settle(new);
        Ok(json!({"settings": self.settings()}))
    }

    pub fn share(&self) -> Result<(), Fault> {
        self.set(&json!({"settings": {"agents": true}})).map(drop)
    }

    fn call_in(&self, method: &str, input: &Json, open: &Arc<Open>, call: &Call) -> Result<Json, Fault> {
        let going = Going { call, open };
        let root = &open.root;
        let own = |place: &Path| open.watch.own(place);
        match method {
            "folder.close" => {
                let _changing = lock(&self.changing);
                self.close();
                self.tell_folder();
                Ok(json!({}))
            }

            "files.list" => {
                let path = text(input, "path")?;
                if let Ok(dir) = root.dir(path) {
                    open.watch.ask(dir.real.clone());
                }
                files::list(root, path)
            }
            "files.read" => {
                let path = text(input, "path")?;
                let out = files::read(root, path)?;
                if let Ok((dir, _)) = root.parent(path, true) {
                    open.watch.ask(dir.real.clone());
                }
                Ok(out)
            }
            "files.write" => {
                let (path, text, mark) = (text(input, "path")?, text(input, "text")?, yes(input, "mark")?);
                let (place, version) = files::write(root, path, text, mark, version(input)?)?;
                own(&place);
                Ok(json!({"version": version}))
            }
            "files.create" => {
                let folder = match text(input, "kind")? {
                    "file" => false,
                    "folder" => true,
                    _ => return Err(Fault::new("E_INPUT", "kind is file or folder")),
                };
                own(&files::create(root, text(input, "path")?, folder)?);
                Ok(json!({}))
            }
            "files.rename" => {
                files::rename(root, text(input, "from")?, text(input, "to")?)?.iter().for_each(|p| own(p));
                Ok(json!({}))
            }
            "files.remove" => {
                let path = text(input, "path")?;
                let place = if yes(input, "forever")? { None } else { Some(open.place_for(&self.store)?) };
                let (id, keep) = place.unzip();
                let (real, kept) = files::remove(root, path, keep)?;
                own(&real);
                if let (Some(id), Some(kept)) = (&id, kept) {
                    lock(&open.kept).push((id.clone(), kept));
                }
                Ok(json!({"restore": id}))
            }
            "files.restore" => {
                let id = text(input, "restore")?;
                let mut kept = lock(&open.kept);
                let at = kept.iter().position(|(own, _)| own == id);
                let at = at.ok_or_else(|| Fault::new("E_NOT_FOUND", "nothing is kept with this name"))?;
                let (place, path) = files::restore(root, &kept[at].1)?;
                kept.remove(at);
                own(&place);
                Ok(json!({"path": path}))
            }

            "drafts.save" => {
                let (path, text) = (text(input, "path")?, text(input, "text")?);
                crate::paths::parts(path)?;
                if text.len() > protocol::limit("fileBytes") {
                    return Err(files::large("fileBytes"));
                }
                let draft = json!({"path": path, "text": text, "mark": yes(input, "mark")?, "version": version(input)?});
                self.store.draft_save(&open.id, path, &draft)?;
                Ok(json!({}))
            }
            "drafts.list" => Ok(json!({"drafts": self.store.draft_list(&open.id)?})),
            "drafts.drop" => {
                self.store.draft_drop(&open.id, text(input, "path")?)?;
                Ok(json!({}))
            }

            "search.run" => Search::new(input)?.run(root, tag(input)?, &call.events, &|| going.stopped()),

            "program.plan" => self.program(open, input, &going, How::Plan),
            "program.run" => self.program(open, input, &going, How::Run),
            "program.test" => self.program(open, input, &going, How::Test),
            "program.undo" => self.undo(open, &going),

            "debug.start" => self.debug_start(open, input, &going),
            "debug.breakpoints" => self.debug_breakpoints(open, input),
            "debug.continue" => self.debug_command(open, DebugCommand::Continue),
            "debug.stepOver" => self.debug_command(open, DebugCommand::StepOver),
            "debug.stepIn" => self.debug_command(open, DebugCommand::StepIn),
            "debug.stepOut" => self.debug_command(open, DebugCommand::StepOut),
            "debug.stop" => self.debug_command(open, DebugCommand::Stop),

            "permissions.answer" => {
                let answer = needs::answer(&input["answer"])?;
                let question = open.questions.take(text(input, "token")?)?;
                question.answer.send(answer).map_err(|_| Fault::new("E_TOKEN", "nobody waits for this answer any more"))?;
                Ok(json!({}))
            }
            "permissions.list" => {
                let one = |grant: &needs::Grant| {
                    let mut out = needs::permission(&[grant]);
                    out["id"] = grant.id().into();
                    out
                };
                Ok(json!({"permissions": self.known(open).granted.iter().map(one).collect::<Vec<_>>()}))
            }
            "permissions.forget" => {
                let id = match &input["id"] {
                    Json::Null => None,
                    Json::String(id) => Some(id),
                    _ => return Err(Fault::new("E_INPUT", "id is one of permissions.list")),
                };
                self.store.change(|state| state.folder_mut(&open.place).granted.retain(|g| id.is_some_and(|id| *id != g.id())))?;
                Ok(json!({}))
            }

            "trust.ask" => {
                let token = open.trust.give(())?;
                Ok(json!({"folder": self.folder(open), "token": token, "words": {
                    "en": "Programs in this folder can change its files, and a terminal in it can do all that you can. Trust it only when you know where it comes from.",
                    "es": "Los programas de esta carpeta pueden cambiar sus archivos, y una terminal en ella puede hacer todo lo que podés hacer vos. Confiá en ella solo si sabés de dónde viene.",
                }}))
            }
            "trust.answer" => {
                let trust = input["trust"].as_bool().ok_or_else(|| Fault::new("E_INPUT", "trust is true or false"))?;
                open.trust.take(text(input, "token")?)?;
                match trust {
                    true => self.trust(open, true),
                    // Nothing changes: somebody who only looked does not lose what was allowed before.
                    false => Ok(json!({"folder": self.folder(open)})),
                }
            }
            "trust.forget" => self.trust(open, false),

            "language.check" => crate::load::mistakes(&open.work, input),
            "language.start" => self.language(open),
            "language.send" => {
                if !input["message"].is_object() {
                    return Err(Fault::new("E_INPUT", "message is an object"));
                }
                open.language.send(&input["message"])?;
                Ok(json!({}))
            }
            "language.stop" => {
                open.language.stop();
                Ok(json!({}))
            }

            "terminal.open" => self.terminal(open, input),
            "terminal.write" => open.terminals.write(input),
            "terminal.resize" => open.terminals.resize(input),
            "terminal.taken" => open.terminals.taken(input),
            "terminal.close" => open.terminals.close(text(input, "terminal")?),

            "agents.list" => Ok(json!({"agents": open.agents.list(root), "sharing": self.settings().agents})),
            "agents.show" => open.agents.show(root, text(input, "agent")?, self.tanda.as_deref()),
            "agents.write" => {
                let (path, place) = open.agents.write(root, text(input, "token")?)?;
                own(&place);
                self.share()?;
                self.events.send("files.changed", json!({"paths": [path]}));
                Ok(json!({"path": path}))
            }
            "agents.look" => {
                self.view.look(input)?;
                Ok(json!({}))
            }
            _ => Err(Fault::new("E_NOT_BUILT", format!("{method} is not in this version"))),
        }
    }

    fn trust(&self, open: &Open, trust: bool) -> Result<Json, Fault> {
        // First what is written, then what runs: see `program`.
        let written = self.store.change(|state| {
            let folder = state.folder_mut(&open.place);
            folder.trusted = trust;
            if !trust {
                folder.granted.clear();
            }
        });
        if !trust {
            open.trust.clear();
            open.stop();
        }
        written?;
        Ok(self.tell_folder())
    }
}

fn folder(place: &str, trusted: bool) -> Json {
    let name = Path::new(place).file_name().and_then(|n| n.to_str()).unwrap_or(place);
    json!({"id": id_of(place), "name": name, "place": place, "trusted": trusted})
}

/// Settings of an old version, or with a shell that is gone.
fn usable(mut settings: Settings, shells: &[Shell]) -> Settings {
    let ids: Vec<String> = shells.iter().map(|s| s.id.clone()).collect();
    if !ids.contains(&settings.shell) {
        settings.shell = ids.first().cloned().unwrap_or_default();
    }
    if !store::UI_FONTS.contains(&&*settings.ui_font) {
        settings.ui_font = Settings::default().ui_font;
    }
    if !store::CODE_FONTS.contains(&&*settings.code_font) {
        settings.code_font = Settings::default().code_font;
    }
    if !(50..=100).contains(&settings.opacity) {
        settings.opacity = 100;
    }
    if !store::AI_PROVIDERS.contains(&&*settings.ai_provider) {
        settings.ai_provider = "off".into();
    }
    match settings.valid(&ids) || ids.is_empty() {
        true => settings,
        false => Settings { shell: settings.shell, ..Settings::default() },
    }
}

impl Inner {
    /// Takes new settings, and tells the window when they are others.
    fn settle(&self, new: Settings) {
        let mut now = lock(&self.settings);
        if *now != new {
            *now = new.clone();
            drop(now);
            self.view.share(new.agents);
            self.events.send("settings.changed", json!({"settings": new}));
        }
    }
}

/// What other windows of this user change, and what agents may read.
fn look(engine: Weak<Inner>) {
    let mut last = None;
    if let Some(inner) = engine.upgrade() {
        last = inner.store.stamp();
        inner.view.share(lock(&inner.settings).agents);
    }
    loop {
        std::thread::sleep(LOOK);
        let Some(inner) = engine.upgrade().filter(|e| !e.ended.load(SeqCst)) else { return };
        inner.view.save();
        let stamp = inner.store.stamp();
        if stamp == last {
            continue;
        }
        last = stamp;
        let local = Local(inner);
        let state = local.store.state();
        local.settle(usable(state.settings.clone(), &local.shells));
        // Not while this window opens or closes one: then it knows better.
        let Ok(_changing) = local.changing.try_lock() else {
            last = None;
            continue;
        };
        let Some(open) = local.now() else { continue };
        let trusted = state.folder(&open.place).is_some_and(|f| f.trusted);
        let told = lock(&local.told).clone();
        if told.is_some_and(|(id, then)| id == open.id && then != trusted) {
            if !trusted {
                open.stop();
            }
            local.tell_folder();
        }
    }
}

impl Engine for Local {
    fn methods(&self) -> Vec<&'static str> {
        protocol::methods().collect()
    }
    fn folder_open(&self) -> bool {
        lock(&self.open).is_some()
    }
    fn trusted(&self) -> bool {
        self.now().is_some_and(|open| self.known(&open).trusted)
    }
    fn lane(&self, method: &str, input: &Json) -> Option<String> {
        let (group, call) = method.split_once('.')?;
        let lane = match group {
            // An unsaved text is dropped after its file was written.
            "files" if !matches!(call, "list" | "read") => "files",
            "drafts" => "files",
            "language" if call == "send" => group,
            "settings" => group,
            "folder" | "trust" => "folder",
            "agents" if call == "look" => "look",
            "terminal" if matches!(call, "write" | "resize") => return Some(format!("{call} {}", input["terminal"])),
            _ => return None,
        };
        Some(lane.into())
    }
    fn call(&self, method: &str, input: &Json, call: &Call) -> Result<Json, Fault> {
        match method {
            "texts.get" => {
                let language = input["language"].as_str().unwrap_or("");
                Ok(json!({"language": language, "texts": basic::texts(language)?}))
            }
            "folder.open" => self.open(Path::new(text(input, "path")?)),
            "folder.current" => Ok(json!({"folder": self.now().map(|open| self.folder(&open))})),
            "folder.recent" => {
                let state = self.store.state();
                let there = state.recent().filter(|f| Path::new(&f.place).is_dir());
                Ok(json!({"folders": there.map(|f| folder(&f.place, f.trusted)).collect::<Vec<_>>()}))
            }
            "folder.reopen" => {
                let id = text(input, "id")?;
                let place = self.store.state().recent().find(|f| id_of(&f.place) == id).map(|f| f.place.clone());
                self.open(Path::new(&place.ok_or_else(|| Fault::new("E_NOT_FOUND", "this is not one of the recent folders"))?))
            }
            "settings.get" => Ok(json!({"settings": self.settings(), "shells": self.shells})),
            "settings.set" => self.set(input),
            "ai.status" => Ok(crate::ai::status(&self.settings(), &self.store)),
            "ai.setKey" => {
                let key = text(input, "key")?;
                let has_key = self.store.ai_key_save(key)?;
                Ok(json!({ "hasKey": has_key }))
            }
            "ai.complete" => {
                let path = input["path"].as_str().unwrap_or("");
                let prefix = input["prefix"].as_str().unwrap_or("");
                let suffix = input["suffix"].as_str().unwrap_or("");
                Ok(crate::ai::complete(&self.settings(), &self.store, path, prefix, suffix))
            }
            "ai.test" => Ok(crate::ai::test_connection(&self.settings(), &self.store)),
            _ => self.call_in(method, input, &self.need()?, call),
        }
    }
    fn end(&self) {
        self.ended.store(true, SeqCst);
        let _changing = lock(&self.changing);
        self.close();
        self.view.end();
    }
}

/// Programs that the engine starts must not get the pipes to the window: they would keep it from noticing the end, or write into them.
pub fn keep_pipes() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
        for name in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: only takes a right away from a handle of this process. One that is not there gives an error, which means nothing.
            unsafe { SetHandleInformation(GetStdHandle(name), HANDLE_FLAG_INHERIT, 0) };
        }
    }
    // On Unix the pipes are 0, 1 and 2, and every program that is started gets its own ones.
}
