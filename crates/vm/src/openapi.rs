//! `openapi(title, version)`: the routes of a program as OpenAPI 3.1, made from what the checker knows about them. Nothing is written twice,
//! so it cannot say something else than the handlers do.
use crate::web::route_pattern_of;
use std::collections::BTreeMap;
use std::sync::Arc;
use tanda_core::hir::{Program, Route, RouteFails, RouteFrom, RouteGives};
use tanda_core::rules::{Demand, Number, Rule};
use tanda_core::types::Shape;
use tanda_core::value::{Key, Map};
use tanda_core::{Type, Value};

/// An object of JSON. Fields without a value are left out.
struct Obj(Map);

impl Obj {
    fn new() -> Obj {
        Obj(Map::default())
    }
    fn with(mut self, name: &str, value: impl Into<Json>) -> Obj {
        self.0.insert(Key(Value::str(name)), value.into().0);
        self
    }
    fn maybe(self, name: &str, value: Option<impl Into<Json>>) -> Obj {
        match value {
            Some(value) => self.with(name, value),
            None => self,
        }
    }
}

struct Json(Value);

impl From<Obj> for Json {
    fn from(obj: Obj) -> Json {
        Json(Value::Map(Arc::new(obj.0)))
    }
}
impl From<&str> for Json {
    fn from(text: &str) -> Json {
        Json(Value::str(text))
    }
}
impl From<bool> for Json {
    fn from(is: bool) -> Json {
        Json(Value::Bool(is))
    }
}
impl From<Vec<Json>> for Json {
    fn from(items: Vec<Json>) -> Json {
        Json(Value::list(items.into_iter().map(|item| item.0).collect()))
    }
}
impl From<Number> for Json {
    fn from(n: Number) -> Json {
        Json(match n {
            Number::Int(n) => Value::Int(n),
            Number::Float(n) => Value::Float(n),
        })
    }
}

struct Making<'p> {
    program: &'p Program,
    /// The structs and enums with a name that the routes use
    parts: BTreeMap<String, Value>,
    /// Under which name each one stands
    names: Vec<(Type, String)>,
}

/// Everything but `info`
pub fn describe(program: &Program) -> Arc<Map> {
    let mut making = Making { program, parts: BTreeMap::new(), names: vec![] };
    let mut paths = Map::default();
    let routes = || program.routes.iter().filter(|route| route.method != "WS");
    // The names of the program come first, so that those of the server itself step aside.
    for route in routes() {
        making.route(route);
    }
    making.parts.clear();
    let named = making.names.iter().map(|(ty, name)| (ty.clone(), name.clone())).collect::<Vec<_>>();
    for (ty, name) in named {
        let made = making.simple(&ty, &[]);
        making.parts.insert(name, Json::from(made).0);
    }
    for route in routes() {
        let of = making.route(route);
        let path = Key(Value::str(plain(&route.path)));
        let mut all = match paths.get(&path) {
            Some(Value::Map(all)) => (**all).clone(),
            _ => Map::default(),
        };
        all.insert(Key(Value::str(route.method.to_ascii_lowercase())), Json::from(of).0);
        paths.insert(path, Value::Map(Arc::new(all)));
    }
    let schemas: Map = making.parts.into_iter().map(|(name, value)| (Key(Value::str(name)), value)).collect();
    let mut out = Obj::new().with("paths", Json(Value::Map(Arc::new(paths))));
    if !schemas.is_empty() {
        out = out.with("components", Obj::new().with("schemas", Json(Value::Map(Arc::new(schemas)))));
    }
    Arc::new(out.0)
}

/// The whole document
pub fn document(rest: &Map, title: &Value, version: &Value) -> Value {
    let info = Obj::new().with("title", Json(title.clone())).with("version", Json(version.clone()));
    let mut out = Obj::new().with("openapi", "3.1.0").with("info", info).0;
    out.extend(rest.iter().map(|(name, value)| (name.clone(), value.clone())));
    Value::Map(Arc::new(out))
}

/// `/files/{rest...}` as OpenAPI writes it
fn plain(path: &str) -> String {
    route_pattern_of(path).replace("...}", "}")
}

/// Can the fields of a page send it? They are texts, so nothing with something inside.
fn fits_a_form(ty: &Type) -> bool {
    let plain = |ty: &Type| matches!(ty, Type::Str | Type::Int | Type::Float | Type::Bool);
    match ty {
        Type::Record(shape) => shape.fields.iter().all(|(_, ty)| plain(ty) || matches!(ty, Type::Option(inner) if plain(inner))),
        _ => false,
    }
}

/// A name for a schema: letters, digits, `.`, `-` and `_`
fn part_name(ty: &Type) -> String {
    let text = ty.to_string();
    let safe: String = text.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    safe.split('_').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("_")
}

impl Making<'_> {
    fn route(&mut self, route: &Route) -> Obj {
        let func = &self.program.funcs[route.func as usize];
        let mut about = route.about.splitn(2, '\n').map(str::trim).filter(|text| !text.is_empty());
        let (first, rest) = (about.next(), about.next());
        let mut params = vec![];
        let mut body = None;
        for param in &route.params {
            let place = match param.from {
                RouteFrom::Path => "path",
                RouteFrom::Query => "query",
                RouteFrom::Body => {
                    let ty = crate::bind::of_form(&param.ty).unwrap_or(&param.ty);
                    if param.takes_uploads() {
                        // A file alone stands in the form under the name of the parameter.
                        let schema = match ty.is_upload_field() {
                            true => {
                                let field = Obj::new().with(&param.name, Json(self.schema(ty, &[])));
                                let needed: Vec<Json> =
                                    if matches!(ty, Type::Option(_) | Type::List(_)) { vec![] } else { vec![(&*param.name).into()] };
                                Json::from(
                                    Obj::new()
                                        .with("type", "object")
                                        .with("properties", field)
                                        .maybe("required", Some(needed).filter(|n| !n.is_empty())),
                                )
                                .0
                            }
                            false => self.schema(ty, &[]),
                        };
                        let content = Obj::new().with("multipart/form-data", Obj::new().with("schema", Json(schema)));
                        body = Some((Obj::new().with("required", true).with("content", content), self.has_rules(ty)));
                        continue;
                    }
                    let schema = self.schema(ty, &[]);
                    let mut content = json(schema.clone());
                    if fits_a_form(ty) {
                        content = content.with("application/x-www-form-urlencoded", Obj::new().with("schema", Json(schema)));
                    }
                    body = Some((Obj::new().with("required", true).with("content", content), self.has_rules(ty)));
                    continue;
                }
                RouteFrom::Request | RouteFrom::Service(_) => continue,
            };
            let needed = place == "path" || param.default.is_none() && !matches!(param.ty, Type::Option(_) | Type::Bool);
            let inner = if let Type::Option(inner) = &param.ty { inner } else { &param.ty };
            let mut schema = self.simple(inner, &[]);
            if let Some(default) = param.default.as_ref().filter(|value| !matches!(value, Value::None)) {
                let value = if let Value::Some(inner) = default { inner } else { default };
                schema = schema.with("default", Json(value.clone()));
            }
            params.push(Obj::new().with("name", &*param.name).with("in", place).with("required", needed).with("schema", schema).into());
        }
        // A handler that takes the whole request says nothing about its path.
        for name in plain(&route.path).split(['{', '}']).skip(1).step_by(2) {
            if !route.params.iter().any(|p| p.from == RouteFrom::Path && p.name == name) {
                let schema = Obj::new().with("type", "string");
                params.push(Obj::new().with("name", name).with("in", "path").with("required", true).with("schema", schema).into());
            }
        }
        let answers = self.answers(route, &func.result, body.as_ref().map(|(_, rules)| *rules));
        Obj::new()
            .with("operationId", &*func.name)
            .maybe("summary", first)
            .maybe("description", rest)
            .maybe("parameters", Some(params).filter(|all: &Vec<Json>| !all.is_empty()))
            .maybe("requestBody", body.map(|(body, _)| body))
            .with("responses", answers)
    }

    fn answers(&mut self, route: &Route, result: &Type, body: Option<bool>) -> Obj {
        let text = |about: &str| Obj::new().with("description", about);
        let error = |cx: &mut Self, about: &str| text(about).with("content", json(cx.error(false)));
        let given = if let (Type::Result(good, _), true) = (result, route.fails != RouteFails::Never) { good } else { result };
        let status = |usual: u16| route.status.unwrap_or(usual).to_string();
        let mut out = Obj::new();
        match route.gives {
            RouteGives::Nothing => out = out.with(&status(204), text("Done")),
            RouteGives::Html => {
                let html = Obj::new().with("text/html", Obj::new().with("schema", Obj::new().with("type", "string")));
                out = out.with(&status(200), text("A page").with("content", html));
            }
            RouteGives::Response => out = out.with("default", text("What the handler gives")),
            RouteGives::Data => {
                let ty = if let Type::Option(inner) = given { inner } else { given };
                let schema = self.schema(ty, &[]);
                out = out.with(&status(200), text("The value").with("content", json(schema)));
                if matches!(given, Type::Option(_)) {
                    out = out.with("404", error(self, "Not found"));
                }
            }
        }
        let read = |from: RouteFrom| matches!(from, RouteFrom::Path | RouteFrom::Query | RouteFrom::Body);
        if route.params.iter().any(|param| read(param.from)) {
            out = out.with("400", error(self, "It cannot be read"));
        }
        if body == Some(true) {
            let schema = self.error(true);
            out = out.with("422", text("It does not fit the rules").with("content", json(schema)));
        }
        if route.fails != RouteFails::Never && route.gives != RouteGives::Response {
            out = out.with("default", text("Why not"));
        }
        out
    }

    /// `{"error": "..."}`, as the server answers when no filter does
    fn error(&mut self, rules: bool) -> Value {
        let name = if rules { "Invalid" } else { "Error" };
        let mut name = name.to_string();
        while self.names.iter().any(|(_, taken)| *taken == name) {
            name.push_str("Answer");
        }
        let string = || Obj::new().with("type", "string");
        let mut fields = Obj::new().with("error", string());
        let mut needed = vec!["error".into()];
        if rules {
            fields = fields.with("errors", Obj::new().with("type", "object").with("additionalProperties", string()));
            needed.push("errors".into());
        } else {
            fields = fields.with("code", string());
        }
        let made = Obj::new().with("type", "object").with("properties", fields).with("required", needed);
        self.parts.insert(name.clone(), Json::from(made).0);
        refer(&name)
    }

    fn has_rules(&self, ty: &Type) -> bool {
        ty.any(&|t| matches!(t, Type::Record(s) if self.program.rules.iter().any(|r| Some(&r.of) == s.name.as_ref())))
    }

    /// The schema of a type, or where it stands
    fn schema(&mut self, ty: &Type, rules: &[Rule]) -> Value {
        // A file of a form is its bytes there, and not a struct.
        if ty.is_upload() {
            return Json::from(Obj::new().with("type", "string").with("format", "binary")).0;
        }
        let named = match ty {
            Type::Record(shape) => shape.name.is_some(),
            Type::Enum(_) => true,
            _ => false,
        };
        if !named {
            return Json::from(self.simple(ty, rules)).0;
        }
        let there = self.names.iter().find(|(known, _)| known == ty).map(|(_, name)| name.clone());
        let name = there.unwrap_or_else(|| {
            let mut name = part_name(ty);
            while self.names.iter().any(|(_, taken)| *taken == name) {
                name.push('_');
            }
            self.names.push((ty.clone(), name.clone()));
            self.simple(ty, &[]);
            name
        });
        refer(&name)
    }

    fn simple(&mut self, ty: &Type, rules: &[Rule]) -> Obj {
        let of = |name: &str| Obj::new().with("type", name);
        let made = match ty {
            Type::Int => of("integer").with("format", "int64"),
            Type::Float => of("number"),
            Type::Bool => of("boolean"),
            Type::Str => of("string"),
            Type::Unit => of("null"),
            Type::List(item) => of("array").with("items", Json(self.schema(item, &[]))),
            Type::Range => of("array").with("items", of("integer")),
            Type::Map(_, value) => of("object").with("additionalProperties", Json(self.schema(value, &[]))),
            Type::Option(inner) => {
                let schema = Json(self.schema(inner, rules));
                return Obj::new().with("anyOf", vec![schema, of("null").into()]);
            }
            Type::Tuple(items) => {
                let all: Vec<Json> = items.iter().map(|item| Json(self.schema(item, &[]))).collect();
                let many = Number::Int(all.len() as i64);
                of("array").with("prefixItems", all).with("minItems", many).with("maxItems", many)
            }
            Type::Record(shape) => self.record(shape),
            Type::Enum(face) if face.interface => {
                let all: Vec<Json> =
                    face.variants.iter().filter_map(|(_, args)| args.first()).map(|ty| Json(self.schema(ty, &[]))).collect();
                // What extends a class has all of its fields, so an answer may fit several of the schemas of a family.
                let word = if face.name.ends_with('!') { "anyOf" } else { "oneOf" };
                Obj::new().maybe(word, Some(all).filter(|all| !all.is_empty()))
            }
            Type::Enum(of_type) => {
                let bare = of_type.variants.iter().filter(|(_, args)| args.is_empty());
                let names: Vec<Json> = bare.map(|(name, _)| (&**name).into()).collect();
                let words = (!names.is_empty()).then(|| of("string").with("enum", names));
                if of_type.variants.iter().all(|(_, args)| args.is_empty()) {
                    return words.unwrap_or_else(Obj::new);
                }
                let mut all: Vec<Json> = words.into_iter().map(Json::from).collect();
                for (name, args) in of_type.variants.iter().filter(|(_, args)| !args.is_empty()) {
                    let inside = match args.as_slice() {
                        [one] => self.schema(one, &[]),
                        many => Json::from(self.simple(&Type::Tuple(many.to_vec()), &[])).0,
                    };
                    let fields = Obj::new().with(name, Json(inside));
                    all.push(of("object").with("properties", fields).with("required", vec![(&**name).into()]).into());
                }
                Obj::new().with("oneOf", all)
            }
            // Any JSON
            _ => Obj::new(),
        };
        rules.iter().fold(made, |made, rule| ruled(made, ty, &rule.asks))
    }

    fn record(&mut self, shape: &Shape) -> Obj {
        let program = self.program;
        let rules = program.rules.iter().find(|rules| Some(&rules.of) == shape.name.as_ref());
        let mut fields = Map::default();
        let mut needed: Vec<Json> = vec![];
        for (i, (name, ty)) in shape.fields.iter().enumerate() {
            let own = rules.and_then(|rules| rules.fields.iter().find(|(n, _)| n == name)).map_or(&[][..], |(_, all)| all);
            let default = shape.defaults.of(i).filter(|value| !matches!(value, Value::None));
            let mut schema = self.schema(ty, own);
            if let (Some(default), Value::Map(map)) = (default, &mut schema) {
                // As JSON has it: a struct is an object there.
                let json = crate::bind::call("to_json", std::slice::from_ref(default), &[]);
                if let Ok(value) = json.and_then(|text| crate::bind::call("str.json", &[text], &[Type::Json])) {
                    Arc::make_mut(map).insert(Key(Value::str("default")), value);
                }
            }
            fields.insert(Key(Value::Str(name.clone())), schema);
            if default.is_none() && !matches!(ty, Type::Option(_)) {
                needed.push((&**name).into());
            }
        }
        let made = Obj::new().with("type", "object").with("properties", Json(Value::Map(Arc::new(fields))));
        made.maybe("required", Some(needed).filter(|all| !all.is_empty()))
    }
}

/// The rule in the words of JSON Schema
fn ruled(made: Obj, ty: &Type, asks: &Demand) -> Obj {
    let words = match ty {
        Type::Str => ["minLength", "maxLength"],
        Type::List(_) => ["minItems", "maxItems"],
        Type::Map(..) => ["minProperties", "maxProperties"],
        _ => ["minimum", "maximum"],
    };
    match asks {
        Demand::Min(n) => made.with(words[0], *n),
        Demand::Max(n) => made.with(words[1], *n),
        Demand::Pattern(pattern) => made.with("pattern", &*format!("^(?:{pattern})$")),
        Demand::Filled => made.with("pattern", "\\S"),
        Demand::Email => made.with("format", "email"),
        Demand::Url => made.with("format", "uri"),
    }
}

fn json(schema: Value) -> Obj {
    Obj::new().with("application/json", Obj::new().with("schema", Json(schema)))
}

fn refer(name: &str) -> Value {
    Json::from(Obj::new().with("$ref", &*format!("#/components/schemas/{name}"))).0
}
