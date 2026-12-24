//! The names and numbers of the contract. They come from `protocol.json`, which the screen reads too.
use serde_json::{json, Map, Value as Json};
use std::sync::OnceLock;

/// What is wrong with a call: a code of `protocol.json`, a line in English for a log, and data that belongs to the code.
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    pub code: &'static str,
    pub message: String,
    pub data: Json,
}

impl Fault {
    pub fn new(code: &'static str, message: impl Into<String>) -> Fault {
        Fault { code, message: message.into(), data: Json::Null }
    }
    pub fn data(mut self, data: Json) -> Fault {
        self.data = data;
        self
    }
    pub fn json(&self) -> Json {
        let mut out = json!({"code": self.code, "message": self.message});
        if !self.data.is_null() {
            out["data"] = self.data.clone();
        }
        out
    }
}

/// What has to be true before a call reaches the engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Method {
    /// A folder is open
    pub folder: bool,
    /// The user trusts it
    pub trust: bool,
    /// Only for the program around the screen, never for a page
    pub native: bool,
}

fn all() -> &'static Json {
    static ALL: OnceLock<Json> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../protocol.json")).expect("protocol.json is JSON"))
}

pub fn version() -> u64 {
    all()["version"].as_u64().unwrap_or(0)
}

pub fn limits() -> &'static Json {
    &all()["limits"]
}

/// Panics for a name that is not in `protocol.json`.
pub fn limit(name: &str) -> usize {
    limits()[name].as_u64().unwrap_or_else(|| panic!("no limit {name}")) as usize
}

pub fn method(name: &str) -> Option<Method> {
    let found = all()["methods"].get(name)?;
    let is = |what: &str| found[what] == true;
    Some(Method { folder: is("folder"), trust: is("trust"), native: is("native") })
}

pub fn methods() -> impl Iterator<Item = &'static str> {
    all()["methods"].as_object().into_iter().flat_map(Map::keys).map(String::as_str)
}

pub fn events() -> impl Iterator<Item = &'static str> {
    names("events")
}

pub fn errors() -> impl Iterator<Item = &'static str> {
    names("errors")
}

fn names(what: &str) -> impl Iterator<Item = &'static str> {
    all()[what].as_array().into_iter().flatten().filter_map(Json::as_str)
}
