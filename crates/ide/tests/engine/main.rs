//! The real engine with real folders, programs and terminals, driven as a window does it.
mod agents;
mod attacks;
mod files;
mod runs;
mod terminals;
mod trust;

use serde_json::{json, Value as Json};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use tanda_ide::{Local, Options, Session};
use tempfile::TempDir;

/// A window with an engine, a folder and a place for its settings.
pub struct Window {
    pub session: Session<Local>,
    lines: Receiver<Json>,
    next: Cell<u64>,
    /// What came while something else was waited for
    events: RefCell<Vec<Json>>,
    answers: RefCell<Vec<Json>>,
}

pub(crate) struct Place {
    pub home: TempDir,
    pub folder: TempDir,
}

impl Place {
    pub(crate) fn new() -> Place {
        Place { home: tempfile::tempdir().unwrap(), folder: tempfile::tempdir().unwrap() }
    }
    pub fn with(files: &[(&str, &str)]) -> Place {
        let place = Place::new();
        files.iter().for_each(|(name, text)| place.put(name, text));
        place
    }
    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }
    pub fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    pub fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }
    pub fn window(&self) -> Window {
        let window = Window::new(self.home.path());
        window.open(self.folder.path());
        window
    }
    pub fn trusted(&self) -> Window {
        let window = self.window();
        window.trust();
        window
    }
}

/// The code of an error and its data.
pub type Fault = (String, Json);

impl Window {
    pub fn new(home: &Path) -> Window {
        Window::with(home, None)
    }

    /// An engine that was told where the command `tanda` is.
    pub fn with(home: &Path, tanda: Option<PathBuf>) -> Window {
        let (send, lines) = channel();
        let options = Options { home: Some(home.into()), tanda };
        let out = move |line: String| drop(send.send(serde_json::from_str(&line).unwrap()));
        let session = Session::new(move |events| Local::new(events, options), out);
        let window = Window { session, lines, next: Cell::new(1), events: RefCell::default(), answers: RefCell::default() };
        window.session.take(br#"{"id":0,"method":"hello","params":{"protocols":[1]}}"#);
        assert_eq!(window.answer(0).unwrap()["protocol"], 1);
        window
    }

    pub fn open(&self, folder: &Path) -> Json {
        self.ok("folder.open", json!({"path": folder}))["folder"].clone()
    }

    pub fn trust(&self) {
        let token = self.ok("trust.ask", json!({}))["token"].clone();
        assert_eq!(self.ok("trust.answer", json!({"token": token, "trust": true}))["folder"]["trusted"], true);
    }

    /// Sends it and does not wait.
    pub fn send(&self, method: &str, params: Json) -> u64 {
        let id = self.next.get();
        self.next.set(id + 1);
        self.session.take(json!({"id": id, "method": method, "params": params}).to_string().as_bytes());
        id
    }

    pub fn cancel(&self, id: u64) {
        self.session.take(json!({"method": "cancel", "params": {"id": id}}).to_string().as_bytes());
    }

    fn pull(&self, until: Instant) -> bool {
        match self.lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(line) if line.get("event").is_some() => self.events.borrow_mut().push(line),
            Ok(line) => self.answers.borrow_mut().push(line),
            Err(_) => return false,
        }
        true
    }

    pub fn answer(&self, id: u64) -> Result<Json, Fault> {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let at = self.answers.borrow().iter().position(|a| a["id"] == id);
            if let Some(at) = at {
                let answer = self.answers.borrow_mut().remove(at);
                return match answer.get("error") {
                    Some(error) => Err((error["code"].as_str().unwrap().into(), error["data"].clone())),
                    None => Ok(answer["result"].clone()),
                };
            }
            assert!(self.pull(until), "no answer to {id}");
        }
    }

    pub fn ask(&self, method: &str, params: Json) -> Result<Json, Fault> {
        self.answer(self.send(method, params))
    }
    pub fn ok(&self, method: &str, params: Json) -> Json {
        self.ask(method, params).unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }
    /// The code of the error that has to come.
    pub fn no(&self, method: &str, params: Json) -> String {
        self.ask(method, params).map_or_else(|e| e.0, |ok| panic!("{method} worked: {ok}"))
    }

    /// The first event of this name that fits and was not taken yet.
    pub fn event_that(&self, name: &str, seconds: f64, fits: impl Fn(&Json) -> bool) -> Option<Json> {
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        loop {
            let at = self.events.borrow().iter().position(|e| e["event"] == name && fits(&e["data"]));
            if let Some(at) = at {
                return Some(self.events.borrow_mut().remove(at)["data"].clone());
            }
            if !self.pull(until) {
                return None;
            }
        }
    }
    pub fn event(&self, name: &str) -> Json {
        self.event_that(name, 30.0, |_| true).unwrap_or_else(|| panic!("no event {name}: {:?}", self.events.borrow()))
    }
    /// All events of this name that are there already.
    pub fn events(&self, name: &str) -> Vec<Json> {
        std::iter::from_fn(|| self.event_that(name, 0.0, |_| true)).collect()
    }
}

/// Is something going on until it is true? For what other processes do.
pub fn soon(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < until, "still not: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn every_call_of_the_table_is_there() {
    let place = Place::new();
    let window = place.trusted();
    // With nothing in the input each one answers something that makes sense, and none breaks.
    for name in tanda_ide::protocol::methods() {
        if ["trust.forget", "folder.close"].contains(&name) {
            continue;
        }
        if let Err((code, _)) = window.ask(name, json!({})) {
            assert!(["E_INPUT", "E_NOT_FOUND", "E_ENDED"].contains(&&*code), "{name}: {code}");
        }
        if let Err((code, _)) =
            window.ask(name, json!({"path": 1, "text": [], "tag": {}, "token": 3, "settings": 1, "terminal": null, "id": {}}))
        {
            assert!(["E_INPUT", "E_NOT_FOUND"].contains(&&*code), "{name}: {code}");
        }
    }
}
