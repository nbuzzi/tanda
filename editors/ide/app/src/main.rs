//! The window of the Tanda IDE: the engine of `crates/ide` as a library, the screen of `editors/ide/ui`, and between them only what a page cannot
//! do by itself. `docs/ide-host.md` says what a window has to take care of: it is the one that says `hello`, that shows the dialog for folders,
//! that lets only the calls of the page through, and that ends the engine.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
mod family;
mod frame;
mod place;
mod places;

use frame::Frame;
use place::{inside, wanted, Wanted};
use places::Places;
use serde::Serialize;
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tanda_ide::{protocol, Fault, Local, Options, Session};
use tauri::ipc::Channel;
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Manager, RunEvent, State, Theme, WebviewUrl, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const WINDOW: &str = "main";
/// How long the page may take to say that it heard about the end. A page that hangs cannot keep the window open.
const PATIENCE: Duration = Duration::from_secs(3);
/// The engine ends within `endSeconds`. After that the process ends by force.
const LONGEST: Duration = Duration::from_secs(8);

/// What the window tells the page.
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum News {
    /// The person wants to close the window.
    Close,
    /// Show this file of the open folder.
    Open { file: String },
    /// Another folder waits: end this screen and call `place`.
    Enter,
}

struct Running {
    session: Session<Local>,
    engine: Local,
}

struct Window {
    places: Places,
    running: Mutex<Option<Arc<Running>>>,
    news: Mutex<Option<Channel<News>>>,
    wanted: Mutex<Option<Wanted>>,
    spanish: AtomicBool,
    /// How often the page heard that the window wants to close
    heard: AtomicU64,
    ending: AtomicBool,
    frame: Mutex<Option<Frame>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

impl Window {
    fn words<'a>(&self, english: &'a str, spanish: &'a str) -> &'a str {
        if self.spanish.load(SeqCst) {
            spanish
        } else {
            english
        }
    }
    fn running(&self) -> Option<Arc<Running>> {
        lock(&self.running).clone()
    }
}

/// A sentence in a box of the system, for what goes wrong outside of the page.
fn tell(app: &AppHandle, text: String) {
    let mut dialog = app.dialog().message(text).title("Tanda").kind(MessageDialogKind::Error);
    if let Some(window) = app.get_webview_window(WINDOW) {
        dialog = dialog.parent(&window);
    }
    dialog.show(|_| {});
}

fn open(app: &AppHandle, engine: &Local, folder: &Path) -> bool {
    if engine.current().as_deref() == Some(folder) {
        return true;
    }
    let fault = engine.open(folder).err();
    if let Some(fault) = &fault {
        let words = app.state::<Window>().words("This folder cannot be opened:", "No se puede abrir esta carpeta:").to_string();
        tell(app, format!("{words}\n{}\n\n{}", folder.display(), fault.message));
    }
    fault.is_none()
}

/// Opens what the window was asked to show, and gives the file for the screen.
fn show_wanted(app: &AppHandle, engine: &Local) -> Option<String> {
    let window = app.state::<Window>();
    let wanted = lock(&window.wanted).take()?;
    match wanted {
        Wanted::Folder(folder) => {
            open(app, engine, &folder);
            None
        }
        Wanted::File(file) => {
            let folder = engine.folder_of(&file).or_else(|| file.parent().map(PathBuf::from))?;
            open(app, engine, &folder).then(|| inside(&engine.current()?, &file)).flatten()
        }
        Wanted::Missing(path) => {
            tell(
                app,
                format!("{}\n{}", window.words("There is no such file or folder:", "No existe este archivo o carpeta:"), path.display()),
            );
            None
        }
    }
}

/// The program was started once more: this window shows what the other one was asked for.
fn started_again(app: &AppHandle, args: Vec<String>, cwd: String) {
    if let Some(view) = app.get_webview_window(WINDOW) {
        let _ = view.unminimize();
        let _ = view.show();
        let _ = view.set_focus();
    }
    let window = app.state::<Window>();
    let Some(new) = wanted(args.into_iter().skip(1).map(Into::into), Path::new(&cwd)) else { return };
    let same = match (&new, window.running()) {
        // The page is not there yet, and takes it when it begins.
        (_, None) => false,
        (Wanted::Folder(folder), Some(running)) => running.engine.current().as_ref() == Some(folder),
        (Wanted::File(file), Some(running)) => running.engine.current().is_some_and(|now| running.engine.folder_of(file) == Some(now)),
        (Wanted::Missing(_), Some(_)) => true,
    };
    *lock(&window.wanted) = Some(new);
    let Some(running) = window.running() else { return };
    let news = if same { show_wanted(app, &running.engine).map(|file| News::Open { file }) } else { Some(News::Enter) };
    let page = lock(&window.news).clone();
    if let (Some(news), Some(page)) = (news, page) {
        let _ = page.send(news);
    }
}

// ---- What the page may call

/// The first call of the page: makes the engine, says `hello` to it, and opens what the window was asked to show. A page that was loaded again
/// gets a new engine with the same folder.
#[tauri::command]
async fn connect(app: AppHandle, lines: Channel<String>, news: Channel<News>, spanish: bool) -> Result<Json, String> {
    let work = move || {
        let window = app.state::<Window>();
        window.spanish.store(spanish, SeqCst);
        let old = lock(&window.running).take();
        if let Some(old) = old {
            let folder = old.engine.current();
            old.session.end();
            let mut wanted = lock(&window.wanted);
            *wanted = wanted.take().or(folder.map(Wanted::Folder));
        }
        let options = Options { home: window.places.engine.clone(), tanda: window.places.tanda.clone() };
        let mut engine = None;
        let about = Arc::new(Mutex::new(None));
        let first = about.clone();
        let make = |events| engine.insert(Local::new(events, options)).clone();
        let session = Session::new(make, move |line| {
            let mut first = lock(&first);
            match &*first {
                // The answer to our own `hello`
                None => *first = Some(line),
                Some(_) => drop(lines.send(line)),
            }
        });
        session.take(json!({"id": 0, "method": "hello", "params": {"protocols": [protocol::version()]}}).to_string().as_bytes());
        let hello = lock(&about).clone().and_then(|line| serde_json::from_str::<Json>(&line).ok());
        let (Some(engine), Some(hello)) = (engine, hello.filter(|h| h["result"].is_object())) else {
            return Err("the engine does not answer".into());
        };
        let running = Arc::new(Running { session, engine });
        *lock(&window.running) = Some(running.clone());
        *lock(&window.news) = Some(news);
        if window.ending.load(SeqCst) {
            running.session.end();
        }
        let file = show_wanted(&app, &running.engine);
        Ok(json!({"about": hello["result"], "file": file}))
    };
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

/// What the page wrote is read, looked at, and written again. Only calls of the table go on, and not those that belong to the window.
fn checked(line: &str) -> Result<String, Json> {
    let message: Json = serde_json::from_str(line).unwrap_or_default();
    let method = message["method"].as_str().unwrap_or("");
    if method == "cancel" {
        return Ok(json!({"method": "cancel", "params": {"id": message["params"]["id"]}}).to_string());
    }
    if protocol::method(method).is_some_and(|m| !m.native) {
        return Ok(json!({"id": message["id"], "method": method, "params": message["params"]}).to_string());
    }
    let fault = Fault::new("E_METHOD", format!("the page may not call {method:?}"));
    Err(json!({"id": message["id"], "error": fault.json()}))
}

/// Messages of the page to the engine, in their order. The page sends the next ones after the answer.
#[tauri::command]
async fn send(window: State<'_, Window>, lines: Vec<String>) -> Result<Vec<String>, String> {
    let running = window.running().ok_or("there is no engine")?;
    let refused = lines.iter().filter_map(|line| match checked(line) {
        Ok(line) => {
            running.session.take(line.as_bytes());
            None
        }
        Err(answer) => Some(answer.to_string()),
    });
    Ok(refused.collect())
}

/// The dialog of the system for folders. The page never says which one to open.
#[tauri::command]
async fn choose(app: AppHandle, spanish: bool) -> Result<Json, Json> {
    let work = move || {
        let window = app.state::<Window>();
        window.spanish.store(spanish, SeqCst);
        let Some(running) = window.running() else { return Err(Fault::new("E_ENDED", "there is no engine")) };
        let mut dialog = app.dialog().file().set_title(window.words("Open a folder", "Abrir una carpeta"));
        if let Some(view) = app.get_webview_window(WINDOW) {
            dialog = dialog.set_parent(&view);
        }
        if let Some(above) = running.engine.current().as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(above);
        }
        match dialog.blocking_pick_folder().map(|folder| folder.into_path()) {
            None => Ok(json!({"folder": null})),
            Some(Ok(folder)) => running.engine.open(&folder),
            Some(Err(e)) => Err(Fault::new("E_PATH", e.to_string())),
        }
    };
    let ended = |e: tauri::Error| Fault::new("E_INTERNAL", e.to_string());
    tauri::async_runtime::spawn_blocking(work).await.map_err(ended).and_then(|done| done).map_err(|fault| fault.json())
}

/// After `News::Enter`: opens the other folder. The page has put its unsaved texts away before.
#[tauri::command]
async fn place(app: AppHandle) -> Option<String> {
    let work = move || show_wanted(&app, &app.state::<Window>().running()?.engine);
    tauri::async_runtime::spawn_blocking(work).await.ok().flatten()
}

/// The page has drawn itself. Before that nobody sees an empty window.
#[tauri::command]
fn ready(view: WebviewWindow) {
    if !view.is_visible().unwrap_or(false) {
        let _ = view.show();
        let _ = view.set_focus();
    }
}

/// Title, colors, opacity and backdrop blur of the frame around the page
#[tauri::command]
fn dress(view: WebviewWindow, folder: Option<String>, theme: String, opacity: Option<u64>, blur: Option<bool>) {
    let _ = view.set_title(&folder.map_or_else(|| "Tanda".into(), |name| format!("{name} - Tanda")));
    let _ = view.set_theme(match theme.as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    });
    let op = opacity.unwrap_or(100);
    let want_blur = blur.unwrap_or(false) && op < 100;
    #[cfg(windows)]
    {
        if want_blur {
            let _ = view.set_effects(EffectsBuilder::new().effect(Effect::Acrylic).build());
        } else {
            let _ = view.set_effects(None);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (want_blur, Effect::Acrylic, EffectsBuilder::new());
    }
    if op < 100 {
        let _ = view.set_background_color(Some((0, 0, 0, 0).into()));
    } else {
        let dark = matches!(theme.as_str(), "dark") || (theme == "auto" && view.theme().is_ok_and(|t| t == Theme::Dark));
        let _ = view.set_background_color(Some(if dark { (0x0d, 0x11, 0x17, 0xff) } else { (0xff, 0xff, 0xff, 0xff) }.into()));
    }
}

/// The page heard that the window wants to close, and asks the person if there is something to ask.
#[tauri::command]
fn asking(window: State<Window>) {
    window.heard.fetch_add(1, SeqCst);
}

/// The person agreed, and the page has put away what was not saved.
#[tauri::command]
fn leave(app: AppHandle) {
    end(&app);
}

// ---- The end

fn wants_to_close(app: &AppHandle) {
    let window = app.state::<Window>();
    let heard = window.heard.load(SeqCst);
    let told = lock(&window.news).as_ref().is_some_and(|page| page.send(News::Close).is_ok());
    if !told {
        return end(app);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        if app.state::<Window>().heard.load(SeqCst) == heard {
            end(&app);
        }
    });
}

/// Stops all that runs, and ends the program. It can be called twice.
fn end(app: &AppHandle) {
    let window = app.state::<Window>();
    if window.ending.swap(true, SeqCst) {
        return;
    }
    if let Some(frame) = *lock(&window.frame) {
        frame.write(&window.places.window);
    }
    if let Some(view) = app.get_webview_window(WINDOW) {
        let _ = view.hide();
    }
    std::thread::spawn(|| {
        std::thread::sleep(LONGEST);
        std::process::exit(1);
    });
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(running) = app.state::<Window>().running() {
            running.session.end();
        }
        app.exit(0);
    });
}

fn make_window(app: &AppHandle) -> tauri::Result<()> {
    let window = app.state::<Window>();
    let view = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::default())
        .title("Tanda")
        .inner_size(1200.0, 780.0)
        .min_inner_size(420.0, 320.0)
        .center()
        .visible(false)
        .transparent(true)
        .data_directory(window.places.webview.clone())
        // Otherwise text cannot be moved with the mouse on Windows. The page refuses files that are dropped on it.
        .disable_drag_drop_handler()
        // The window shows our page and nothing else, whatever is clicked or dropped.
        .on_navigation(|url| {
            matches!((url.scheme(), url.host_str()), ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")))
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .build()?;
    let dark = view.theme().is_ok_and(|theme| theme == Theme::Dark);
    // The paper of the screen, for the moment before it is drawn
    let _ = view.set_background_color(Some(if dark { (0x0d, 0x11, 0x17, 0xff) } else { (0xff, 0xff, 0xff, 0xff) }.into()));
    *lock(&window.frame) = Frame::now(&view, None);
    if let Some(frame) = Frame::read(&window.places.window) {
        frame.apply(&view);
    }
    // A page that never gets so far is shown too: then one sees that something is wrong, and can close it.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        ready(view);
    });
    Ok(())
}

fn main() {
    tanda_ide::keep_pipes();
    #[cfg(windows)]
    family::bind();
    let mut context = tauri::generate_context!();
    let places = Places::find();
    if places.portable {
        // Its settings are its own, so a window of the installed program does not answer for it.
        context.config_mut().identifier.push_str(".portable");
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let window = Window {
        places,
        running: Mutex::default(),
        news: Mutex::default(),
        wanted: Mutex::new(wanted(std::env::args_os().skip(1), &cwd)),
        spanish: AtomicBool::new(false),
        heard: AtomicU64::new(0),
        ending: AtomicBool::new(false),
        frame: Mutex::default(),
    };
    let app = tauri::Builder::default()
        // The first one, so that a second program ends before it does anything else.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let app = app.clone();
            std::thread::spawn(move || started_again(&app, args, cwd));
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(window)
        .invoke_handler(tauri::generate_handler![connect, send, choose, place, ready, dress, asking, leave])
        .setup(|app| Ok(make_window(app.handle())?))
        .on_window_event(|view, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                wants_to_close(view.app_handle());
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                let window = view.state::<Window>();
                if let Some(view) = view.app_handle().get_webview_window(WINDOW) {
                    let old = *lock(&window.frame);
                    let new = Frame::now(&view, old);
                    *lock(&window.frame) = new;
                }
            }
            _ => {}
        })
        .build(context)
        .expect("the window cannot be opened");
    #[cfg(unix)]
    {
        // The end of the session, or `kill`: programs that run are stopped, and their changes are taken back.
        let app = app.handle().clone();
        let _ = ctrlc::set_handler(move || end(&app));
    }
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Some(running) = app.state::<Window>().running() {
                running.session.end();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_calls_of_the_page_go_on() {
        let read = |line: &str| checked(line).map(|line| serde_json::from_str::<Json>(&line).unwrap());
        assert_eq!(
            read(r#"{"id":3,"method":"files.read","params":{"path":"a"},"more":1}"#).unwrap(),
            json!({"id": 3, "method": "files.read", "params": {"path": "a"}})
        );
        assert_eq!(read(r#"{"method":"cancel","params":{"id":3,"x":1}}"#).unwrap(), json!({"method": "cancel", "params": {"id": 3}}));
        // The last one counts for the engine too, because it gets what was read here.
        assert_eq!(
            checked(r#"{"id":1,"method":"files.list","method":"folder.open","params":{}}"#).unwrap_err()["error"]["code"],
            "E_METHOD"
        );
        for line in [
            "",
            "[]",
            "nonsense",
            r#"{"id":1}"#,
            r#"{"id":1,"method":"hello"}"#,
            r#"{"id":1,"method":"shutdown"}"#,
            r#"{"id":1,"method":"folder.open","params":{"path":"/"}}"#,
        ] {
            assert_eq!(checked(line).unwrap_err()["error"]["code"], "E_METHOD", "{line}");
        }
    }
}
