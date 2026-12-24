//! An engine that opens no folder and runs nothing: it knows only the texts. `hello` says so, and all other calls answer E_NOT_BUILT.
use crate::protocol::Fault;
use crate::session::{Call, Engine};
use serde_json::{json, Value as Json};

pub struct Basic;

/// The texts that belong to the engine, in a language of the IDE.
pub fn texts(language: &str) -> Result<Json, Fault> {
    let text = match language {
        "en" => include_str!("../texts/en.json"),
        "es" => include_str!("../texts/es.json"),
        other => return Err(Fault::new("E_INPUT", format!("the languages are en and es, not {other:?}"))),
    };
    serde_json::from_str(text).map_err(|e| Fault::new("E_INTERNAL", e.to_string()))
}

impl Engine for Basic {
    fn methods(&self) -> Vec<&'static str> {
        vec!["texts.get"]
    }
    fn folder_open(&self) -> bool {
        false
    }
    fn trusted(&self) -> bool {
        false
    }
    fn call(&self, method: &str, input: &Json, _: &Call) -> Result<Json, Fault> {
        match method {
            "texts.get" => {
                let language = input["language"].as_str().unwrap_or("");
                Ok(json!({"language": language, "texts": texts(language)?}))
            }
            _ => Err(Fault::new("E_NOT_BUILT", format!("{method} is not in this version"))),
        }
    }
    fn end(&self) {}
}
