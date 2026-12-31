//! Between a request and a route handler: its arguments come from the path, the query and the body, and what it gives becomes the answer.
use crate::code::CompiledRoute;
use crate::web::extract_http_response;
use std::sync::Arc;
use tanda_core::hir::{RouteFrom, RouteGives, RouteWrap};
use tanda_core::rules::Rules;
use tanda_core::types::Shape;
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Type, Value};
use tanda_std::{rules, Lib};
use tanda_web::form::parse_form;
use tanda_web::multipart;
use tanda_web::request::Request;
use tanda_web::response::Response;

/// What a visitor did wrong, with its status
pub(crate) type Refused = (u16, String);

/// Why a handler is not called
pub(crate) enum No {
    Says(u16, String),
    /// Its struct could be read, and its values do not fit the rules: a `Form`
    Rules(Value),
}

impl From<Refused> for No {
    fn from((status, why): Refused) -> No {
        No::Says(status, why)
    }
}

pub(crate) fn call(name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
    match tanda_std::lookup(name) {
        Some(Lib::Pure(run)) => run(args, types),
        _ => Err(Error::new("R004", format!("there is no {name}"))),
    }
}

/// The fields of a `multipart/form-data` body, in their order: a text, or an `Upload`. Empty for a route that takes no files.
pub(crate) type Sent = Vec<(String, Value)>;

/// Reads the body of a route that takes files. It is all read before anything else looks at it, so what is wrong with it is 400, or 413
/// over a limit, also for a handler that takes a `Form`.
pub(crate) fn sent(route: &CompiledRoute, request: &Request, limits: &multipart::Limits) -> Result<Sent, Refused> {
    if !route.params.iter().any(|param| param.takes_uploads()) {
        return Ok(vec![]);
    }
    let kind = kind(request);
    if kind != MULTIPART {
        let kind = if kind.is_empty() { "of no kind".to_string() } else { kind };
        let why = format!("the body is {kind}, and has to be {MULTIPART}: give the form enctype=\"{MULTIPART}\"");
        return Err((415, why));
    }
    let refused = |no: tanda_web::request::Refusal| (no.status, no.reason);
    let boundary = multipart::boundary(request.headers.get("content-type").unwrap_or("")).map_err(refused)?;
    let parts = multipart::parse(&request.body, &boundary, limits).map_err(refused)?;
    parts
        .into_iter()
        .map(|part| {
            let value = match part.file {
                Some(file) => {
                    let fields = vec![Value::str(file.name), Value::str(file.kind), Value::Bytes(Arc::new(part.data.to_vec()))];
                    crate::way::record("Upload", fields)
                }
                None => {
                    let text = std::str::from_utf8(part.data).map_err(|_| (400, format!("{:?} is not UTF-8", part.name)))?;
                    Value::str(text)
                }
            };
            Ok((part.name, value))
        })
        .collect()
}

const MULTIPART: &str = "multipart/form-data";

fn is_file(value: &Value) -> bool {
    !matches!(value, Value::Str(_))
}

/// One field that takes files, from what was sent under its name.
fn upload(sent: &[Value], ty: &Type) -> Result<Value, String> {
    if sent.iter().any(|value| !is_file(value)) {
        return Err("it is a text, and has to be a file".into());
    }
    match (ty, sent) {
        (Type::List(_), all) => Ok(Value::list(all.to_vec())),
        (_, [_, _, ..]) => Err("there is more than one file".into()),
        (Type::Option(_), [one]) => Ok(Value::some(one.clone())),
        (Type::Option(_), []) => Ok(Value::None),
        (_, [one]) => Ok(one.clone()),
        (_, []) => Err("it is missing".into()),
    }
}

/// The arguments of the handler, in the order of its parameters. `services` are those that it asks for, in the same order.
pub(crate) fn arguments(
    route: &CompiledRoute,
    request: &Request,
    sent: &Sent,
    path: &[(String, String)],
    services: &[Value],
    rules: &[Rules],
    whole: impl Fn() -> Value,
) -> Result<Vec<Value>, No> {
    let mut out = Vec::with_capacity(route.params.len());
    let mut services = services.iter();
    for param in &route.params {
        let bad = |why: String| (400, format!("{}: {why}", param.name));
        out.push(match param.from {
            RouteFrom::Request => whole(),
            RouteFrom::Service(_) => services.next().cloned().unwrap_or(Value::Unit),
            RouteFrom::Path => {
                let text = path.iter().find(|(name, _)| *name == param.name).map_or("", |(_, text)| text);
                read(text, &param.ty).map_err(bad)?
            }
            RouteFrom::Query => {
                let found = request.query.iter().rev().find(|(name, _)| *name == param.name).map(|(_, text)| Value::str(text));
                match (found, &param.default) {
                    (None, Some(value)) => value.clone(),
                    (None, None) if !matches!(param.ty, Type::Option(_)) => {
                        return Err(bad(format!("the address has to say it, as in ?{}=value", param.name)).into())
                    }
                    (found, _) => field(found.as_slice(), &param.ty).map_err(bad)?,
                }
            }
            RouteFrom::Body => match of_form(&param.ty) {
                Some(inner) => checked(route, request, sent, inner, rules)?,
                None => {
                    let value = match &param.ty {
                        // As it was sent, of whatever kind.
                        Type::Bytes => Value::Bytes(Arc::new(request.body.clone())),
                        ty if ty.is_upload_field() => {
                            let found: Vec<Value> = sent.iter().filter(|(n, _)| *n == *param.name).map(|(_, v)| v.clone()).collect();
                            upload(&found, ty).map_err(bad)?
                        }
                        ty if ty.takes_uploads() => fields(sent, ty).map_err(|why| (400, why))?,
                        ty => body(route, request, ty)?,
                    };
                    let errors = rules::mistakes(rules, &value).map_err(|e| (500, e.msg))?;
                    if !errors.is_empty() {
                        return Err(No::Rules(form(route, request, sent, &param.ty, errors)));
                    }
                    value
                }
            },
        });
    }
    Ok(out)
}

/// The struct in `Result<T, Form>`
pub(crate) fn of_form(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Result(inner, form) if matches!(&**form, Type::Record(s) if s.name.as_deref() == Some("Form")) => Some(inner),
        _ => None,
    }
}

/// The body as this type. JSON is read as strictly as everywhere. The fields of a form, and what a click on a page sends, are all texts,
/// so there `"3"` is an Int where an Int is expected.
fn body(route: &CompiledRoute, request: &Request, ty: &Type) -> Result<Value, Refused> {
    let kind = kind(request);
    if kind == "application/x-www-form-urlencoded" {
        let pairs = parse_form(&request.body).map_err(|e| (400, e.to_string()))?;
        return fields(&pairs.into_iter().map(|(name, text)| (name, Value::str(text))).collect::<Vec<_>>(), ty).map_err(|why| (400, why));
    }
    // A page of another site can send other kinds without asking first.
    if !(kind.is_empty() || kind == "application/json" || kind.ends_with("+json")) {
        return Err((415, format!("the body is {kind}, and has to be application/json or a form")));
    }
    let text = std::str::from_utf8(&request.body).map_err(|_| (400, "the body is not UTF-8".to_string()))?;
    if text.trim().is_empty() && route.wrap != RouteWrap::Action {
        return Err((400, "the body is empty, and has to be JSON".into()));
    }
    if route.wrap == RouteWrap::Action {
        let text = if text.trim().is_empty() { "{}" } else { text };
        if let Value::Map(map) = call("str.json", &[Value::str(text)], &[Type::Json]).map_err(|e| (400, e.msg))? {
            let pairs: Vec<(String, Value)> = map.iter().map(|(name, value)| (tanda_std::text(&name.0), value.clone())).collect();
            return fields(&pairs, ty).map_err(|why| (400, why));
        }
    }
    call("str.json", &[Value::str(text)], std::slice::from_ref(ty)).map_err(|e| (400, e.msg))
}

/// The body for a handler that looks at mistakes itself: the value, or the form with what was typed and what is wrong with each field.
fn checked(route: &CompiledRoute, request: &Request, files: &Sent, ty: &Type, rules: &[Rules]) -> Result<Value, Refused> {
    let Type::Record(shape) = ty else { return Err((500, "a form needs a struct".into())) };
    let multipart = route.params.iter().any(|param| param.takes_uploads());
    let pairs = if multipart { files.clone() } else { pairs(route, request)? };
    let texts = multipart || is_form(request) || route.wrap == RouteWrap::Action;
    let (mut fields, mut errors) = (vec![], Map::default());
    for (i, (name, ty)) in shape.fields.iter().enumerate() {
        let sent: Vec<Value> = pairs.iter().filter(|(n, _)| **n == **name).map(|(_, value)| value.clone()).collect();
        let found = match (texts, sent.last()) {
            _ if ty.is_upload_field() => upload(&sent, ty),
            (false, Some(value)) => call("json.to", std::slice::from_ref(value), std::slice::from_ref(ty)).map_err(|e| e.msg),
            (_, None) if default(shape, i, texts).is_some() => Ok(default(shape, i, texts).unwrap_or(Value::None)),
            // A form leaves out an empty list and a box without a tick; JSON says them.
            (false, None) if !matches!(ty, Type::Option(_)) => Err("it is missing".into()),
            _ => field(&sent, ty),
        };
        match found {
            Ok(value) => {
                rules::one(rules, shape.name.as_deref(), name, &value, &mut errors).map_err(|e| (500, e.msg))?;
                fields.push(value);
            }
            Err(why) => drop(errors.insert(Key(Value::Str(name.clone())), Value::str(why))),
        }
    }
    if errors.is_empty() {
        let names: Arc<[Arc<str>]> = shape.fields.iter().map(|(name, _)| name.clone()).collect();
        return Ok(Value::Ok(Arc::new(Value::Record(Arc::new(Record { name: shape.name.clone(), names, fields })))));
    }
    Ok(Value::Err(Arc::new(form(route, request, files, ty, errors))))
}

/// What was sent for each field
fn pairs(route: &CompiledRoute, request: &Request) -> Result<Vec<(String, Value)>, Refused> {
    if is_form(request) {
        let sent = parse_form(&request.body).map_err(|e| (400, e.to_string()))?;
        return Ok(sent.into_iter().map(|(name, text)| (name, Value::str(text))).collect());
    }
    // Another kind of body is refused there, and JSON that is none too.
    match body(route, request, &Type::Json)? {
        Value::Map(map) => Ok(map.iter().map(|(name, value)| (tanda_std::text(&name.0), value.clone())).collect()),
        _ => Err((400, "the body has to be an object with the fields".into())),
    }
}

/// A `Form` with what was sent for the fields of this type, and these mistakes
pub(crate) fn form(route: &CompiledRoute, request: &Request, sent: &Sent, ty: &Type, errors: Map) -> Value {
    let mut values = Map::default();
    if let Type::Record(shape) = ty {
        let multipart = route.params.iter().any(|param| param.takes_uploads());
        let pairs = if multipart { sent.clone() } else { pairs(route, request).unwrap_or_default() };
        for (name, value) in pairs {
            // A file is not a value that a page can put back into its field.
            if !matches!(value, Value::Null) && !(multipart && is_file(&value)) && shape.fields.iter().any(|(n, _)| **n == *name) {
                values.insert(Key(Value::str(name)), Value::str(tanda_std::text(&value)));
            }
        }
    }
    tanda_std::view::form_record(values, errors)
}

/// The answer for a body that does not fit the rules: all mistakes as one text, and each under its field
pub(crate) fn invalid(form: &Value) -> (String, Response) {
    let errors = match form {
        Value::Record(record) => record.fields.get(1).cloned().unwrap_or(Value::Unit),
        _ => Value::Unit,
    };
    let mut lines = vec![];
    if let Value::Map(all) = &errors {
        lines.extend(all.iter().map(|(name, why)| match (tanda_std::text(&name.0), tanda_std::text(why)) {
            // It is about the whole value.
            (name, why) if name.is_empty() => why,
            (name, why) => format!("{name}: {why}"),
        }));
    }
    let message = lines.join("; ");
    let map: Map =
        [("error", Value::str(&message)), ("errors", errors)].into_iter().map(|(name, value)| (Key(Value::str(name)), value)).collect();
    (message, json(422, map))
}

fn json(status: u16, map: Map) -> Response {
    let text = match call("to_json", &[Value::Map(Arc::new(map))], &[]) {
        Ok(Value::Str(text)) => text.as_bytes().to_vec(),
        _ => b"{}".to_vec(),
    };
    Response::json(status, text)
}

fn is_form(request: &Request) -> bool {
    kind(request) == "application/x-www-form-urlencoded"
}

/// The `Content-Type` without what follows it, in small letters
pub(crate) fn kind(request: &Request) -> String {
    let kind = request.headers.get("content-type").unwrap_or("");
    kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

fn read(text: &str, ty: &Type) -> Result<Value, String> {
    let number = |name| call(name, &[Value::str(text)], &[]).map_err(|e| e.msg);
    match ty {
        Type::Int => number("str.int"),
        Type::Float => number("str.float"),
        // A checkbox sends "on".
        Type::Bool => match text {
            "true" | "on" | "1" => Ok(Value::Bool(true)),
            "false" | "off" | "0" => Ok(Value::Bool(false)),
            _ => Err(format!("{text:?} is not true or false")),
        },
        _ => Ok(Value::str(text)),
    }
}

/// One field from what was sent under its name.
fn field(sent: &[Value], ty: &Type) -> Result<Value, String> {
    let last = sent.last();
    match (ty, last) {
        // An empty field of a form is a number that nobody wrote.
        (Type::Option(inner), Some(Value::Str(text))) if text.trim().is_empty() && **inner != Type::Str => Ok(Value::None),
        (Type::Option(_), None | Some(Value::Null)) => Ok(Value::None),
        (Type::Option(inner), _) => field(sent, inner).map(Value::some),
        (Type::List(inner), _) if !matches!(last, Some(Value::List(_))) => {
            let all: Result<Vec<Value>, String> = sent.iter().map(|value| field(std::slice::from_ref(value), inner)).collect();
            all.map(Value::list)
        }
        // A checkbox that is not marked sends nothing.
        (Type::Bool, None) => Ok(Value::Bool(false)),
        (_, None) => Err("it is missing".into()),
        // Only a form with files has values that are records.
        (_, Some(Value::Record(_))) => Err("it is a file, and has to be a text".into()),
        (Type::Str | Type::Int | Type::Float | Type::Bool, Some(Value::Str(text))) => read(text, ty),
        (_, Some(value)) => call("json.to", std::slice::from_ref(value), std::slice::from_ref(ty)).map_err(|e| e.msg),
    }
}

/// The value of a field that was not sent. A form leaves out a box without a tick and an empty list, so there it says those.
fn default(shape: &Shape, i: usize, form: bool) -> Option<Value> {
    let said = form && matches!(shape.fields[i].1, Type::Bool | Type::List(_));
    shape.defaults.of(i).filter(|_| !said).cloned()
}

fn fields(pairs: &[(String, Value)], ty: &Type) -> Result<Value, String> {
    let Type::Record(shape) = ty else {
        let mut map = Map::default();
        for (name, value) in pairs {
            map.insert(Key(Value::str(name)), value.clone());
        }
        let all = Value::Map(Arc::new(map));
        return call("json.to", &[all], std::slice::from_ref(ty)).map_err(|e| e.msg);
    };
    let Shape { name, fields, .. } = &**shape;
    let mut values = Vec::with_capacity(fields.len());
    for (i, (name, ty)) in fields.iter().enumerate() {
        let sent: Vec<Value> = pairs.iter().filter(|(n, _)| **n == **name).map(|(_, value)| value.clone()).collect();
        values.push(match default(shape, i, true) {
            Some(value) if sent.is_empty() => value,
            _ if ty.is_upload_field() => upload(&sent, ty).map_err(|why| format!("{name}: {why}"))?,
            _ => field(&sent, ty).map_err(|why| format!("{name}: {why}"))?,
        });
    }
    let names: Arc<[Arc<str>]> = fields.iter().map(|(name, _)| name.clone()).collect();
    Ok(Value::Record(Arc::new(Record { name: name.clone(), names, fields: values })))
}

/// What the handler gave, as an answer.
/// `refused` says that the handler got a form with mistakes.
pub(crate) fn answer(route: &CompiledRoute, request: &Request, value: &Value, refused: bool) -> Result<Response, String> {
    let status = |usual| if refused { 422 } else { route.status.unwrap_or(usual) };
    match route.gives {
        RouteGives::Response => extract_http_response(value),
        RouteGives::Nothing => Ok(Response::new(status(204))),
        RouteGives::Data => match value {
            Value::None => Ok(refusal(404, "not found", "")),
            value => {
                let Value::Str(text) = call("to_json", std::slice::from_ref(value), &[]).map_err(|e| e.msg)? else {
                    return Err("to_json gave no text".into());
                };
                Ok(Response::json(status(200), text.as_bytes().to_vec()))
            }
        },
        RouteGives::Html => {
            let uploads = route.params.iter().any(|param| param.takes_uploads());
            let posted = |kind: String| kind == "application/x-www-form-urlencoded" || uploads && kind == MULTIPART;
            let plain_form = !from_script(request) && posted(kind(request));
            // A form without JavaScript that is wrong is shown again, as a page of its own.
            let html = if route.wrap == RouteWrap::Page || tanda_std::ssr::is_page(value) || plain_form && refused {
                let title = match (&route.title, route.path.trim_matches('/')) {
                    (Some(title), _) => title,
                    (None, "") => "Tanda App",
                    (None, path) => path,
                };
                tanda_std::ssr::render_page_html(title, value)
            } else if !plain_form {
                tanda_std::ssr::render_node(value)
            } else {
                // A form without JavaScript: the browser loads the page again, which shows what has changed.
                return Response::new(303).with("Location", &back(request)).map_err(|e| e.to_string());
            };
            let mut response = Response::new(status(200)).with("Content-Type", "text/html; charset=utf-8").map_err(|e| e.to_string())?;
            response.body = html.map_err(|e| e.msg)?.into_bytes();
            if route.wrap == RouteWrap::Page {
                let policy = tanda_std::ssr::page_policy(value).map_err(|e| e.msg)?;
                response.set(tanda_std::ssr::POLICY, &policy).map_err(|e| e.to_string())?;
            }
            Ok(response)
        }
    }
}

/// `{"error": "..."}`, and the code when there is one
pub(crate) fn refusal(status: u16, why: &str, code: &str) -> Response {
    let mut map = Map::default();
    map.insert(Key(Value::str("error")), Value::str(why));
    if !code.is_empty() {
        map.insert(Key(Value::str("code")), Value::str(code));
    }
    json(status, map)
}

/// Did the script of `http_page` send it?
fn from_script(request: &Request) -> bool {
    request.headers.get("x-tanda-action").is_some()
}

/// The page that a form was on, when it is one of this server. Never the address of another site.
fn back(request: &Request) -> String {
    let page = request.headers.get("referer").and_then(|from| {
        let (host, path) = from.split_once("://")?.1.split_once('/')?;
        (Some(host) == request.headers.get("host")).then(|| format!("/{}", path.split('#').next().unwrap_or("").trim_start_matches('/')))
    });
    page.unwrap_or_else(|| "/".into())
}
