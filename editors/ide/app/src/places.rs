//! Where this window keeps its things, and where the command `tanda` is.
use std::path::{Path, PathBuf};

pub struct Places {
    /// A folder `data` beside the program keeps everything there, so that the program can be carried around.
    pub portable: bool,
    /// Of the engine: settings, trust, drafts. None: the usual place, which `docs/ide-host.md` names
    pub engine: Option<PathBuf>,
    /// Size and place of the window
    pub window: PathBuf,
    /// What the browser inside of the window needs. Nothing of the person is in it.
    pub webview: PathBuf,
    /// The command `tanda` that came with this program: the language server, and the server for agents
    pub tanda: Option<PathBuf>,
}

impl Places {
    pub fn find() -> Places {
        let program = std::env::current_exe().and_then(dunce::canonicalize).unwrap_or_default();
        let beside = program.parent().unwrap_or(Path::new(""));
        let data = beside.join("data");
        let portable = data.is_dir();
        let own = if portable { data.clone() } else { own() };
        Places { portable, engine: portable.then(|| data.join("ide")), webview: own.join("webview"), window: own, tanda: tanda(beside) }
    }
}

/// Not the folder of the engine, which has only what is worth keeping.
fn own() -> PathBuf {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let place = if cfg!(windows) {
        variable("LOCALAPPDATA").map(|p| p.join("Tanda").join("window"))
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|p| p.join("Library/Application Support/Tanda/window"))
    } else {
        variable("XDG_DATA_HOME").or_else(|| Some(variable("HOME")?.join(".local/share"))).map(|p| p.join("tanda/window"))
    };
    place.unwrap_or_else(|| std::env::temp_dir().join("tanda-window"))
}

fn tanda(beside: &Path) -> Option<PathBuf> {
    let there = Some(beside.join(if cfg!(windows) { "tanda.exe" } else { "tanda" })).filter(|p| p.is_file())?;
    // An AppImage is at another place each time. The settings of an agent need one that stays.
    match std::env::var_os("APPIMAGE") {
        Some(_) => Some(copy(&there, &own().join("bin")).unwrap_or(there)),
        None => Some(there),
    }
}

fn copy(from: &Path, folder: &Path) -> std::io::Result<PathBuf> {
    let to = folder.join("tanda");
    let new = std::fs::read(from)?;
    if std::fs::read(&to).is_ok_and(|old| old == new) {
        return Ok(to);
    }
    std::fs::create_dir_all(folder)?;
    // An old one may be running: it stays whole until it ends.
    let part = folder.join(format!("tanda.{}", std::process::id()));
    std::fs::copy(from, &part)?;
    std::fs::rename(&part, &to)?;
    Ok(to)
}
