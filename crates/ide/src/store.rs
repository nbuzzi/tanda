//! What is kept for the person, outside of every project: settings, the recent folders with their trust and permissions, unsaved texts, and
//! what was removed. Other windows may use it at the same time: whoever changes something holds a lock, reads, changes and writes whole.
use crate::disk;
use crate::needs::Grant;
use crate::protocol::{limit, Fault};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xxhash_rust::xxh3::xxh3_128;

const RECENT: usize = 20;
/// Folders that are remembered because of their trust or their permissions
const KNOWN: usize = 1000;
/// What was removed in a window that died is kept so long.
const OLD: Duration = Duration::from_secs(7 * 24 * 3600);

pub const UI_FONTS: &[&str] = &["Inter", "Geist", "Figtree", "System UI"];
pub const CODE_FONTS: &[&str] =
    &["JetBrains Mono", "Fira Code", "Geist Mono", "IBM Plex Mono", "Source Code Pro", "Roboto Mono", "Inconsolata", "System Mono"];
pub const AI_PROVIDERS: &[&str] = &["off", "ollama", "openai", "anthropic", "gemini"];

fn default_ui_font() -> String {
    "Inter".into()
}
fn default_code_font() -> String {
    "JetBrains Mono".into()
}
fn default_true() -> bool {
    true
}
fn default_opacity() -> u64 {
    100
}
fn default_ai_provider() -> String {
    "off".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub text_size: u64,
    /// The id of a shell that we found. "": the first one.
    pub shell: String,
    pub run_seconds: u64,
    /// Requests that a server of a run may answer at once, as `--workers`
    pub workers: u64,
    /// Run and test as `--native`, where Tanda can do that
    pub native: bool,
    /// May the agents of the person read what is open in the IDE?
    pub agents: bool,
    #[serde(default = "default_ui_font")]
    pub ui_font: String,
    #[serde(default = "default_code_font")]
    pub code_font: String,
    #[serde(default = "default_true")]
    pub ligatures: bool,
    #[serde(default = "default_opacity")]
    pub opacity: u64,
    pub blur: bool,
    #[serde(default = "default_true")]
    pub inline_suggestions: bool,
    #[serde(default = "default_ai_provider")]
    pub ai_provider: String,
    pub ai_model: String,
    pub ai_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "en".into(),
            theme: "dark".into(),
            text_size: 100,
            shell: String::new(),
            run_seconds: 60,
            workers: 1,
            native: false,
            agents: false,
            ui_font: default_ui_font(),
            code_font: default_code_font(),
            ligatures: true,
            opacity: 100,
            blur: false,
            inline_suggestions: true,
            ai_provider: default_ai_provider(),
            ai_model: String::new(),
            ai_url: String::new(),
        }
    }
}

impl Settings {
    pub fn valid(&self, shells: &[String]) -> bool {
        ["auto", "en", "es"].contains(&&*self.language)
            && ["auto", "light", "dark"].contains(&&*self.theme)
            && (80..=200).contains(&self.text_size)
            && (1..=3600).contains(&self.run_seconds)
            && (1..=64).contains(&self.workers)
            && shells.contains(&self.shell)
            && UI_FONTS.contains(&&*self.ui_font)
            && CODE_FONTS.contains(&&*self.code_font)
            && (50..=100).contains(&self.opacity)
            && AI_PROVIDERS.contains(&&*self.ai_provider)
            && self.ai_model.len() <= 200
            && self.ai_url.len() <= 500
            && (self.ai_url.is_empty() || self.ai_url.starts_with("http://") || self.ai_url.starts_with("https://"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Known {
    pub place: String,
    pub trusted: bool,
    pub granted: Vec<Grant>,
}

/// The file `state.json`. The folder that was opened last is the first one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub settings: Settings,
    pub folders: Vec<Known>,
}

impl State {
    pub fn folder(&self, place: &str) -> Option<&Known> {
        self.folders.iter().find(|f| f.place == place)
    }
    pub fn folder_mut(&mut self, place: &str) -> &mut Known {
        let at = self.folders.iter().position(|f| f.place == place).unwrap_or_else(|| {
            self.folders.insert(0, Known { place: place.into(), ..Known::default() });
            0
        });
        &mut self.folders[at]
    }
    pub fn opened(&mut self, place: &str) {
        self.folder_mut(place);
        if let Some(at) = self.folders.iter().position(|f| f.place == place) {
            let folder = self.folders.remove(at);
            self.folders.insert(0, folder);
        }
        let mut n = 0;
        self.folders.retain(|f| {
            n += 1;
            n <= RECENT || (n <= KNOWN && (f.trusted || !f.granted.is_empty()))
        });
    }
    pub fn recent(&self) -> impl Iterator<Item = &Known> {
        self.folders.iter().take(RECENT)
    }
}

/// Names a folder for the screen. It says nothing that `place` does not say too.
pub fn id_of(place: &str) -> String {
    format!("{:032x}", xxh3_128(place.as_bytes()))
}

pub struct Store {
    home: PathBuf,
}

/// The usual place for this system and this user.
pub fn home() -> Option<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let user = || variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    if cfg!(windows) {
        variable("APPDATA").or_else(|| Some(user()?.join("AppData\\Roaming"))).map(|p| p.join("Tanda\\ide"))
    } else if cfg!(target_os = "macos") {
        user().map(|p| p.join("Library/Application Support/Tanda/ide"))
    } else {
        variable("XDG_CONFIG_HOME").or_else(|| Some(user()?.join(".config"))).map(|p| p.join("tanda/ide"))
    }
}

/// Makes a folder that only this user can read. On Windows the one above it takes care of that.
pub fn private_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// The old file or the new one, whatever happens in between.
pub fn write_whole(path: &Path, bytes: &[u8], safe: bool) -> io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_extension(format!("{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Relaxed)));
    let write = || {
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        if safe {
            file.sync_all()?;
        }
        drop(file);
        rename(&temp, path)
    };
    write().inspect_err(|_| drop(fs::remove_file(&temp)))
}

/// On Windows another window that reads the file can be in the way for a moment.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..50 {
        match fs::rename(from, to) {
            Err(e) if cfg!(windows) && e.kind() == ErrorKind::PermissionDenied => std::thread::sleep(Duration::from_millis(5)),
            end => return end,
        }
    }
    fs::rename(from, to)
}

impl Store {
    pub fn new(home: PathBuf) -> Store {
        Store { home }
    }

    pub fn folder(&self, name: &str) -> io::Result<PathBuf> {
        private_folder(&self.home)?;
        let path = self.home.join(name);
        private_folder(&path)?;
        Ok(path)
    }

    fn lock(&self) -> io::Result<File> {
        private_folder(&self.home)?;
        File::options().create(true).truncate(false).write(true).open(self.home.join("state.lock"))
    }

    /// None: it cannot be read, or it makes no sense.
    fn load(&self) -> io::Result<Option<State>> {
        match fs::read(self.home.join("state.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Some(State::default())),
            Err(e) => Err(e),
        }
    }

    /// When it cannot be read, nothing is trusted and nothing is allowed.
    pub fn state(&self) -> State {
        let read = || {
            let lock = self.lock()?;
            lock.lock_shared()?;
            self.load()
        };
        read().ok().flatten().unwrap_or_default()
    }

    pub fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> Result<T, Fault> {
        let work = || {
            let lock = self.lock()?;
            lock.lock()?;
            let path = self.home.join("state.json");
            let old = self.load()?;
            if old.is_none() {
                // Somebody may want to look at it.
                fs::copy(&path, self.home.join("state.broken.json"))?;
            }
            let mut state = old.clone().unwrap_or_default();
            let out = f(&mut state);
            if old.as_ref() != Some(&state) {
                write_whole(&path, serde_json::to_string_pretty(&state)?.as_bytes(), true)?;
            }
            Ok(out)
        };
        work().map_err(|e: io::Error| disk::fault(&e))
    }

    /// Changes when somebody writes the state.
    pub fn stamp(&self) -> Option<(SystemTime, u64)> {
        let meta = fs::metadata(self.home.join("state.json")).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    // ---- Unsaved texts: one file for each, in a folder for each project

    fn drafts(&self, folder: &str) -> Result<PathBuf, Fault> {
        self.folder("drafts").and_then(|_| self.folder(&format!("drafts/{folder}"))).map_err(|e| disk::fault(&e))
    }

    pub fn draft_save(&self, folder: &str, path: &str, draft: &Json) -> Result<(), Fault> {
        let place = self.drafts(folder)?;
        let own = place.join(format!("{}.json", id_of(path)));
        let bytes = draft.to_string().into_bytes();
        let others = fs::read_dir(&place).map_err(|e| disk::fault(&e))?.flatten().filter(|e| e.path() != own);
        let sum: u64 = others.filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        if sum + bytes.len() as u64 > limit("draftBytes") as u64 {
            return Err(crate::files::large("draftBytes"));
        }
        write_whole(&own, &bytes, true).map_err(|e| disk::fault(&e))
    }

    pub fn draft_list(&self, folder: &str) -> Result<Vec<Json>, Fault> {
        let place = self.drafts(folder)?;
        let all =
            fs::read_dir(&place).map_err(|e| disk::fault(&e))?.flatten().filter(|e| e.path().extension().is_some_and(|e| e == "json"));
        // One that is broken is left where it is.
        let mut all: Vec<Json> = all
            .filter_map(|e| serde_json::from_slice::<Json>(&fs::read(e.path()).ok()?).ok())
            .filter(|d| d["path"].is_string() && d["text"].is_string())
            .map(|d| json!({"path": d["path"], "text": d["text"], "mark": d["mark"] == true, "version": d["version"]}))
            .collect();
        all.sort_by_key(|d| d["path"].as_str().unwrap_or("").to_string());
        Ok(all)
    }

    pub fn draft_drop(&self, folder: &str, path: &str) -> Result<(), Fault> {
        match fs::remove_file(self.drafts(folder)?.join(format!("{}.json", id_of(path)))) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(disk::fault(&e)),
            _ => Ok(()),
        }
    }

    // ---- Optional AI API key, kept user-only (never logged, never sent back in plain text)

    fn ai_key_path(&self) -> PathBuf {
        self.home.join("ai-key.json")
    }

    pub fn ai_key_read(&self) -> Option<String> {
        let bytes = fs::read(self.ai_key_path()).ok()?;
        let data: Json = serde_json::from_slice(&bytes).ok()?;
        data["key"].as_str().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string)
    }

    pub fn ai_key_save(&self, key: &str) -> Result<bool, Fault> {
        let trimmed = key.trim();
        let path = self.ai_key_path();
        if trimmed.is_empty() {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(disk::fault(&e)),
                _ => Ok(false),
            };
        }
        if trimmed.len() > 4096 {
            return Err(Fault::new("E_INPUT", "the key is too long"));
        }
        let work = || {
            private_folder(&self.home)?;
            let payload = serde_json::to_vec(&json!({ "key": trimmed }))?;
            write_whole(&path, &payload, true)
        };
        work().map_err(|e: io::Error| disk::fault(&e))?;
        Ok(true)
    }

    // ---- What was removed

    /// A new folder for what this window removes, and the end of old ones that nobody took away.
    pub fn removed(&self) -> Result<PathBuf, Fault> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let work = || {
            let all = self.folder("removed")?;
            for old in fs::read_dir(&all)?.flatten() {
                let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                if age.is_some_and(|age| age > OLD) {
                    let _ = disk::delete(&old.path());
                }
            }
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            self.folder(&format!("removed/{now}-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)))
        };
        work().map_err(|e: io::Error| disk::fault(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_backwards_compat_and_validation() {
        let shells = vec!["pwsh".to_string()];
        let old: Settings =
            serde_json::from_str(r#"{"language":"es","theme":"light","textSize":110,"shell":"pwsh","runSeconds":30,"agents":false}"#)
                .unwrap();
        assert_eq!(old.ui_font, "Inter");
        assert_eq!(old.code_font, "JetBrains Mono");
        assert!(old.ligatures);
        assert_eq!(old.opacity, 100);
        assert!(!old.blur);
        assert!(old.inline_suggestions);
        assert_eq!(old.ai_provider, "off");
        assert!(old.valid(&shells));

        let mut bad = old.clone();
        bad.ui_font = "Comic Sans".into();
        assert!(!bad.valid(&shells));

        let mut bad = old.clone();
        bad.opacity = 49;
        assert!(!bad.valid(&shells));

        let mut bad = old.clone();
        bad.ai_provider = "unknown".into();
        assert!(!bad.valid(&shells));

        let mut bad = old.clone();
        bad.ai_url = "ftp://example.com".into();
        assert!(!bad.valid(&shells));

        let mut ok_url = old;
        ok_url.ai_url = "http://127.0.0.1:11434".into();
        assert!(ok_url.valid(&shells));
    }
}
