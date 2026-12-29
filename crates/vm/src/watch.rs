//! With `tanda --watch`, the pages of a server follow what is saved: each has one script more, which asks here for news. Nobody else has
//! these addresses.
use crate::bind;
use std::sync::Arc;
use tanda_core::value::{Key, Map};
use tanda_core::{Host, Value, Watched};
use tanda_web::request::{Method, Request};
use tanda_web::response::Response;

/// Addresses that begin with this belong to `--watch`.
pub const HERE: &str = "/.tanda/";
const SCRIPT: &str = "<script src=\"/.tanda/watch.js\"></script>";
/// Of more files nobody looks at the changes.
const MOST_FILES: usize = 200;

fn answer(kind: &str, body: String) -> Response {
    let mut response = Response::new(200);
    let _ = response.set("Content-Type", kind);
    let _ = response.set("Cache-Control", "no-store");
    response.body = body.into_bytes();
    response
}

/// `http_file` sent this file for this address.
pub fn sent(watched: &Watched, address: &str, path: &str) {
    let mut files = watched.sent.lock().unwrap_or_else(|e| e.into_inner());
    if files.len() < MOST_FILES {
        files.insert(address.into(), path.into());
    }
}

pub fn news(watched: &Watched, request: &Request, host: &dyn Host) -> Response {
    match request.path.strip_prefix(HERE) {
        Some("watch.js") => answer("text/javascript; charset=utf-8", include_str!("watch.js").into()),
        Some("news") => {
            let tag = |path: &String| match host.call("read_bytes", &[Value::str(path)], &[]) {
                Ok(Value::Bytes(bytes)) => crate::web::tag_of(&bytes),
                _ => String::new(),
            };
            let files = watched.sent.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let files = files.iter().map(|(address, path)| (Key(Value::str(address)), Value::str(tag(path))));
            let files = Value::Map(Arc::new(files.collect()));
            let wrong = Value::str(watched.wrong.lock().unwrap_or_else(|e| e.into_inner()).clone());
            let all = [("run", Value::str(&watched.run)), ("wrong", wrong), ("files", files)];
            let all: Map = all.into_iter().map(|(name, value)| (Key(Value::str(name)), value)).collect();
            let text = bind::call("to_json", &[Value::Map(Arc::new(all))], &[]).map(|text| tanda_std::text(&text));
            answer("application/json", text.unwrap_or_default())
        }
        _ => bind::refusal(404, "there is nothing here", ""),
    }
}

/// A whole page gets the script, and a part of one does not.
pub fn with_script(mut response: Response, request: &Request) -> Response {
    let html = response.header("content-type").is_some_and(|kind| kind.starts_with("text/html"));
    if html && request.method == Method::Get {
        let end = response.body.windows(7).rposition(|part| part.eq_ignore_ascii_case(b"</body>"));
        if let Some(end) = end {
            response.body.splice(end..end, SCRIPT.bytes());
        }
    }
    response
}

/// Who writes the program sees in the page what went wrong. Otherwise it is only in the output, because a visitor should not read it.
pub fn mistake(msg: &str, request: &Request) -> Response {
    if !request.headers.get("accept").is_some_and(|kinds| kinds.contains("text/html")) {
        return bind::refusal(500, msg, "");
    }
    let text = tanda_std::ssr::escaped(msg);
    let page = format!("<!DOCTYPE html><html><head><title>500</title></head><body><h1>500</h1><pre>{text}</pre></body></html>");
    let mut response = answer("text/html; charset=utf-8", page);
    response.status = 500;
    response
}
