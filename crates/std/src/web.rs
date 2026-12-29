//! Pure HTTP helpers: `http_json`, `http_text`, `http_html`, `http_response`, `http_cors`, `http_cookies`, `http_bearer`, `http_set_cookie`, `mime_type`.
use crate::{arg, string, wrong, Lib, Table};
use std::sync::{Arc, OnceLock};
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("http_json", Lib::Pure(|a, _| http_json(int_status(arg(a, 0)?)?, arg(a, 1)?))),
    ("http_text", Lib::Pure(|a, _| http_text(int_status(arg(a, 0)?)?, string(a, 1)?))),
    ("http_html", Lib::Pure(|a, _| http_html(int_status(arg(a, 0)?)?, string(a, 1)?))),
    ("http_response", Lib::Pure(|a, _| http_response(int_status(arg(a, 0)?)?, string(a, 1)?, map(arg(a, 2)?)?))),
    ("http_cors", Lib::Pure(|a, _| http_cors(arg(a, 0)?, string(a, 1)?))),
    ("http_cookies", Lib::Pure(|a, _| http_cookies(arg(a, 0)?))),
    ("http_bearer", Lib::Pure(|a, _| http_bearer(arg(a, 0)?))),
    ("http_set_cookie", Lib::Pure(|a, _| http_set_cookie(arg(a, 0)?, string(a, 1)?, string(a, 2)?, arg(a, 3)?))),
    ("mime_type", Lib::Pure(|a, _| Ok(Value::str(mime_type(string(a, 0)?))))),
];

pub(crate) fn int_status(value: &Value) -> Result<i64, Error> {
    let Value::Int(status) = *value else { return Err(wrong("Int", Some(value))) };
    if !(100..=599).contains(&status) {
        return Err(Error::new("R001", format!("HTTP status {status} must be between 100 and 599")));
    }
    Ok(status)
}

fn map(value: &Value) -> Result<Arc<Map>, Error> {
    match value {
        Value::Map(m) => Ok(m.clone()),
        other => Err(wrong("a map of headers", Some(other))),
    }
}

pub fn response_record(status: i64, body: String, headers: Arc<Map>) -> Value {
    type Shape = (Arc<str>, Arc<[Arc<str>]>);
    static NAMES: OnceLock<Shape> = OnceLock::new();
    let (label, names) = NAMES
        .get_or_init(|| {
            let names: Arc<[Arc<str>]> = match tanda_core::types::record("HttpResponse") {
                Some(tanda_core::Type::Record(shape)) => shape.fields.iter().map(|(n, _)| n.clone()).collect(),
                _ => Arc::from([]),
            };
            (Arc::from("HttpResponse"), names)
        })
        .clone();
    Value::Record(Arc::new(Record { name: Some(label), names, fields: vec![Value::Int(status), Value::str(body), Value::Map(headers)] }))
}

pub(crate) fn content_type(value: &'static str) -> Arc<Map> {
    let mut headers = Map::default();
    headers.insert(Key(Value::str("Content-Type")), Value::str(value));
    Arc::new(headers)
}

fn http_json(status: i64, value: &Value) -> Result<Value, Error> {
    let body = crate::show::written(value, false)?;
    Ok(response_record(status, body, content_type("application/json")))
}

fn http_text(status: i64, body: &str) -> Result<Value, Error> {
    Ok(response_record(status, body.to_string(), content_type("text/plain; charset=utf-8")))
}

fn http_html(status: i64, body: &str) -> Result<Value, Error> {
    Ok(response_record(status, body.to_string(), content_type("text/html; charset=utf-8")))
}

fn http_response(status: i64, body: &str, headers: Arc<Map>) -> Result<Value, Error> {
    Ok(response_record(status, body.to_string(), headers))
}

fn http_cors(res: &Value, origin: &str) -> Result<Value, Error> {
    let Value::Record(rec) = res else { return Err(wrong("HttpResponse", Some(res))) };
    let (Some(Value::Int(status)), Some(Value::Str(body)), Some(Value::Map(existing))) =
        (rec.fields.first(), rec.fields.get(1), rec.fields.get(2))
    else {
        return Err(wrong("HttpResponse", Some(res)));
    };
    let mut headers = Map::default();
    for (k, v) in existing.iter() {
        let replace = matches!(&k.0, Value::Str(name) if matches!(
            name.to_ascii_lowercase().as_str(),
            "access-control-allow-origin" | "access-control-allow-methods" | "access-control-allow-headers"
        ));
        if !replace {
            headers.insert(k.clone(), v.clone());
        }
    }
    headers.insert(Key(Value::str("Access-Control-Allow-Origin")), Value::str(origin));
    headers.insert(Key(Value::str("Access-Control-Allow-Methods")), Value::str("GET, POST, PUT, PATCH, DELETE, OPTIONS"));
    headers.insert(Key(Value::str("Access-Control-Allow-Headers")), Value::str("Content-Type, Authorization"));
    Ok(response_record(*status, body.to_string(), Arc::new(headers)))
}

/// The headers of an `HttpRequest`
fn sent(req: &Value) -> Result<&Map, Error> {
    let headers = match req {
        Value::Record(rec) => rec.names.iter().position(|name| &**name == "headers").and_then(|at| rec.fields.get(at)),
        _ => None,
    };
    let Some(Value::Map(headers)) = headers else { return Err(wrong("HttpRequest", Some(req))) };
    Ok(headers)
}

/// RFC 6750, 2.1. A header of another form has no token.
fn http_bearer(req: &Value) -> Result<Value, Error> {
    let Some(Value::Str(header)) = sent(req)?.get(&Key(Value::str("authorization"))) else { return Ok(Value::None) };
    let token =
        header.split_once(' ').filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map(|(_, token)| token.trim_matches(' '));
    let known = |b: u8| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b);
    let token = token.filter(|token| !token.is_empty() && token.bytes().all(known));
    Ok(token.map_or(Value::None, |token| Value::some(Value::str(token))))
}

fn http_cookies(req: &Value) -> Result<Value, Error> {
    let headers = sent(req)?;
    let mut all = Map::default();
    if let Some(Value::Str(sent)) = headers.get(&Key(Value::str("cookie"))) {
        for (name, value) in tanda_web::cookie::parse_cookies(sent) {
            // The browser sends the closest path first (RFC 6265, 5.4).
            let key = Key(Value::str(name));
            if !all.contains_key(&key) {
                all.insert(key, Value::str(value));
            }
        }
    }
    Ok(Value::Map(Arc::new(all)))
}

fn http_set_cookie(res: &Value, name: &str, value: &str, seconds: &Value) -> Result<Value, Error> {
    let Value::Int(seconds) = *seconds else { return Err(wrong("Int", Some(seconds))) };
    if seconds < 0 {
        return Err(Error::new("R001", format!("a cookie cannot last {seconds} seconds: 0 takes it away")));
    }
    let line = tanda_web::cookie::guarded(name, value, seconds).to_header().map_err(|e| Error::new("R001", e.to_string()))?;
    let Value::Record(rec) = res else { return Err(wrong("HttpResponse", Some(res))) };
    let (Some(Value::Int(status)), Some(Value::Str(body)), Some(Value::Map(headers))) =
        (rec.fields.first(), rec.fields.get(1), rec.fields.get(2))
    else {
        return Err(wrong("HttpResponse", Some(res)));
    };
    let mut headers = (**headers).clone();
    headers.insert(Key(Value::str(format!("{}{name}", tanda_web::cookie::SET_COOKIE))), Value::str(line));
    Ok(response_record(*status, body.to_string(), Arc::new(headers)))
}

pub fn mime_type(path: &str) -> &'static str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let ext = match name.rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => return "application/octet-stream",
    };
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "xml" => "application/xml",
        "csv" => "text/csv; charset=utf-8",
        "pdf" => "application/pdf",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
