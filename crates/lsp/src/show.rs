//! Types, signatures and declarations as text for a person.
use crate::names::{Def, Kind};
use tanda_core::ast::*;
use tanda_core::builtins::Builtin;
use tanda_core::types::{signature, Signature};
use tanda_core::{Effect, Type};

/// A written type in its plain form: `Vec<i64>` is `[Int]`.
pub fn type_text(t: &TypeExpr) -> String {
    let list = |items: &[TypeExpr]| items.iter().map(type_text).collect::<Vec<_>>().join(", ");
    match &t.kind {
        TypeKind::Infer => "_".into(),
        TypeKind::Name(name, args) => {
            let plain = match name.as_str() {
                "int" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "usize" | "isize" => "Int",
                "float" | "f32" | "f64" => "Float",
                "String" | "str" | "string" => "Str",
                "bool" => "Bool",
                other => other,
            };
            match (plain, &args[..]) {
                (_, []) => plain.into(),
                ("Vec" | "List" | "list", [item]) => format!("[{}]", type_text(item)),
                ("HashMap" | "BTreeMap" | "Map" | "dict", [k, v]) => format!("{{{}: {}}}", type_text(k), type_text(v)),
                ("Result", [t]) => format!("Result<{}, Str>", type_text(t)),
                _ => format!("{plain}<{}>", list(args)),
            }
        }
        TypeKind::List(t) => format!("[{}]", type_text(t)),
        TypeKind::Map(k, v) => format!("{{{}: {}}}", type_text(k), type_text(v)),
        TypeKind::Record(fields) => {
            let fields: Vec<String> = fields.iter().map(|(n, t)| format!("{}: {}", n.text, type_text(t))).collect();
            format!("{{{}}}", fields.join(", "))
        }
        TypeKind::Tuple(items) if items.len() == 1 => format!("({},)", type_text(&items[0])),
        TypeKind::Tuple(items) => format!("({})", list(items)),
        TypeKind::Fn(params, result) => format!("fn({}) -> {}", list(params), type_text(result)),
    }
}

/// `big(rows: [Row], min: Int) -> [Row]`, and where each parameter stands in it, in bytes
pub fn call_text(name: &str, params: &[String], result: &str) -> (String, Vec<(usize, usize)>) {
    let mut out = format!("{name}(");
    let mut places = vec![];
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        places.push((out.len(), out.len() + p.len()));
        out.push_str(p);
    }
    out.push(')');
    if result != "()" {
        out.push_str(" -> ");
        out.push_str(result);
    }
    (out, places)
}

pub fn func_parts(f: &FnDecl) -> (Vec<String>, String) {
    let needed = f.params.len() - f.defaults.len();
    let own = f.owner.as_ref().map(|o| o.receiver);
    let param = |(i, (n, t)): (usize, &(Name, TypeExpr))| {
        match own {
            Some(Receiver::Read) if i == 0 => return "self".into(),
            Some(Receiver::Change) if i == 0 => return "mut self".into(),
            _ => {}
        }
        let value = i.checked_sub(needed).map(|i| format!(" = {}", default_text(&f.defaults[i])));
        format!("{}: {}{}", n.text, type_text(t), value.unwrap_or_default())
    };
    let params = f.params.iter().enumerate().map(param).collect();
    (params, f.result.as_ref().map_or("()".into(), type_text))
}

/// With the types of C, as it was declared
pub fn extern_parts(f: &ExternDecl) -> (Vec<String>, String) {
    let params = f.params.iter().map(|(n, t)| format!("{}: {}", n.text, t.word())).collect();
    (params, f.result.map_or("()", |t| t.word()).into())
}

pub fn func_text(f: &FnDecl) -> String {
    let (params, result) = func_parts(f);
    // The type parameters of its type belong to that one.
    let own = f.owner.as_ref().map_or(0, |o| o.generics);
    call_text(&with_params(&f.name.text, &f.generics[own..]), &params, &result).0
}

/// `largest<T: Ordered>`
pub fn with_params(name: &str, params: &[TypeParam]) -> String {
    let one = |p: &TypeParam| {
        let bounds: Vec<String> = p.bounds.iter().map(type_text).collect();
        if bounds.is_empty() {
            p.name.text.clone()
        } else {
            format!("{}: {}", p.name.text, bounds.join(" + "))
        }
    };
    let params: Vec<String> = params.iter().map(one).collect();
    if params.is_empty() {
        name.to_string()
    } else {
        format!("{name}<{}>", params.join(", "))
    }
}

/// Can a value of this type stand where the type is written, for some types in the place of the type parameters?
pub fn may_take(t: &TypeExpr, ty: &Type, params: &[TypeParam]) -> bool {
    let go = |t: &TypeExpr, ty: &Type| may_take(t, ty, params);
    match (&t.kind, ty) {
        (TypeKind::Name(name, _), _) if params.iter().any(|p| p.name.text == *name) => true,
        (TypeKind::List(t), Type::List(ty)) => go(t, ty),
        (TypeKind::List(t), Type::Range) => go(t, &Type::Int),
        (TypeKind::Map(a, b), Type::Map(c, d)) => go(a, c) && go(b, d),
        (TypeKind::Tuple(items), Type::Tuple(types)) => items.len() == types.len() && items.iter().zip(types).all(|(t, ty)| go(t, ty)),
        (TypeKind::Name(name, args), Type::Option(ty)) => name == "Option" && args.iter().all(|t| go(t, ty)),
        (TypeKind::Name(name, args), Type::Record(s)) => {
            s.name.as_deref() == Some(name) && args.iter().zip(&s.args).all(|(t, ty)| go(t, ty))
        }
        (TypeKind::Name(name, args), Type::Enum(e)) => *e.name == **name && args.iter().zip(&e.args).all(|(t, ty)| go(t, ty)),
        _ => type_text(t) == ty.to_string(),
    }
}

/// The signature of a builtin with the letters filled in that the type of its first argument decides: `[Row]` makes `T` a `Row`.
pub fn filled(b: &Builtin, first: Option<&Type>) -> Signature {
    let mut sig = signature(b.sig);
    let mut known: Vec<(char, Type)> = vec![];
    if let (Some(want), Some(have)) = (sig.params.first(), first) {
        learn(want, have, &mut known);
    }
    if !known.is_empty() {
        sig.params.iter_mut().for_each(|t| *t = fill(t, &known));
        sig.result = fill(&sig.result, &known);
    }
    sig
}

fn learn(want: &Type, have: &Type, known: &mut Vec<(char, Type)>) {
    match (want, have) {
        (Type::Param(c), t) => known.push((*c, t.clone())),
        (Type::List(a), Type::Range) => learn(a, &Type::Int, known),
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) | (Type::Shared(a), Type::Shared(b)) => learn(a, b, known),
        (Type::Map(a, b), Type::Map(c, d)) | (Type::Result(a, b), Type::Result(c, d)) => {
            learn(a, c, known);
            learn(b, d, known);
        }
        (Type::Tuple(a), Type::Tuple(b)) => a.iter().zip(b).for_each(|(a, b)| learn(a, b, known)),
        _ => {}
    }
}

fn fill(ty: &Type, known: &[(char, Type)]) -> Type {
    let go = |t: &Type| fill(t, known);
    let boxed = |t: &Type| Box::new(fill(t, known));
    match ty {
        Type::Param(c) => known.iter().find(|(k, _)| k == c).map_or(ty.clone(), |(_, t)| t.clone()),
        Type::List(t) => Type::List(boxed(t)),
        Type::Option(t) => Type::Option(boxed(t)),
        Type::Shared(t) => Type::Shared(boxed(t)),
        Type::Map(a, b) => Type::Map(boxed(a), boxed(b)),
        Type::Result(a, b) => Type::Result(boxed(a), boxed(b)),
        Type::Tuple(items) => Type::Tuple(items.iter().map(go).collect()),
        Type::Fn(params, r) => Type::Fn(params.iter().map(go).collect(), boxed(r)),
        other => other.clone(),
    }
}

/// `method`: the first argument stands before the dot and is not shown.
pub fn builtin_text(b: &Builtin, first: Option<&Type>, method: bool) -> (String, Vec<(usize, usize)>) {
    let sig = filled(b, first);
    let name = b.name.rsplit('.').next().unwrap_or(b.name);
    let params: Vec<String> = sig.params.iter().skip(usize::from(method)).map(Type::to_string).collect();
    call_text(name, &params, &sig.result.to_string())
}

/// What a builtin does, and what a program has to declare for it
pub fn builtin_help(b: &Builtin) -> String {
    let mut out = b.about.to_string();
    let mut say = |text: &str| {
        if !out.is_empty() {
            out.push_str(". ");
        }
        out.push_str(text);
    };
    if signature(b.sig).changes {
        say("Changes its receiver, which has to be a `let mut`");
    }
    match b.effect {
        Effect::None => {}
        // Who has something open was allowed to open it.
        Effect::Read if b.name.contains('.') => {}
        Effect::Read => say("Touches files: outside of the project it takes `needs read(...)`"),
        Effect::Write => say("Takes `needs write(...)`"),
        Effect::Exec => say("Takes `needs exec(...)`"),
        Effect::Net => say("Takes `needs net(...)`"),
        Effect::Listen => say("Takes `needs listen(...)`"),
        Effect::Env => say("Takes `needs env(...)`"),
        Effect::Lib => say("Takes `needs lib(...)`"),
        Effect::Window => say("Takes `needs window`"),
        Effect::Sound => say("Takes `needs sound`"),
    }
    out
}

/// One line about a declaration
pub fn def_text(p: &Program, def: &Def, ty: Option<&Type>) -> String {
    let short = |text: String| if text.chars().count() > 400 { text.chars().take(400).chain("...".chars()).collect() } else { text };
    let ty = |or: &str| ty.map_or(or.to_string(), Type::to_string);
    short(match def.kind {
        Kind::Local { mutable } => format!("let {}{}: {}", if mutable { "mut " } else { "" }, def.name, ty("_")),
        Kind::Param => {
            let written = p.funcs.iter().flat_map(|f| &f.params).find(|(n, _)| n.span == def.span);
            format!("{}: {}", def.name, written.map_or("_".into(), |(_, t)| type_text(t)))
        }
        Kind::Func(i) => {
            let of = def.owner.as_ref().map_or(String::new(), |o| format!("{o}::"));
            format!("fn {of}{}", p.funcs.get(i).map_or(String::new(), func_text))
        }
        Kind::Alias(i) => {
            let a = p.aliases.get(i);
            let name = with_params(&def.name, a.map_or(&[], |a| &a.generics));
            format!("type {name} = {}", a.map_or("_".into(), |a| type_text(&a.ty)))
        }
        Kind::Interface(i) => {
            let of = |f: &&FnDecl| f.owner.as_ref().is_some_and(|o| o.name.text == def.name);
            let heads = p.funcs.iter().filter(of).map(|f| format!("fn {}", func_text(f))).collect();
            braces("interface", &with_params(&def.name, p.interfaces.get(i).map_or(&[], |i| &i.generics)), heads)
        }
        Kind::Extern(i) => p.externs.get(i).map_or(def.name.clone(), |f| {
            let (params, result) = extern_parts(f);
            format!("extern {:?} fn {}", f.lib.0, call_text(&f.name.text, &params, &result).0)
        }),
        Kind::Const(i) => {
            let c = p.consts.get(i);
            let written = c.and_then(|c| c.ty.as_ref()).map(|t| format!(": {}", type_text(t))).unwrap_or_default();
            let value = c.and_then(|c| literal(&c.value)).map(|v| format!(" = {v}")).unwrap_or_default();
            format!("const {}{written}{value}", def.name)
        }
        Kind::Struct(i) => {
            let fields = p.structs.get(i).map_or(vec![], |s| {
                let value = |e: &Option<Expr>| e.as_ref().map_or(String::new(), |e| format!(" = {}", default_text(e)));
                let fields = s.fields.iter().zip(&s.defaults);
                fields.map(|((n, t), e)| format!("{}: {}{}", n.text, type_text(t), value(e))).collect()
            });
            braces("struct", &with_params(&def.name, p.structs.get(i).map_or(&[], |s| &s.generics)), fields)
        }
        Kind::Enum(i) => {
            let list = p.enums.get(i).map_or(vec![], |e| e.variants.iter().map(|v| variant(&v.0.text, &v.1)).collect());
            braces("enum", &with_params(&def.name, p.enums.get(i).map_or(&[], |e| &e.generics)), list)
        }
        Kind::Class(i) => p.classes.get(i).map_or(def.name.clone(), class_head),
        Kind::Variant(i, j) => {
            let e = p.enums.get(i);
            let text = e.and_then(|e| e.variants.get(j)).map_or(def.name.clone(), |v| variant(&v.0.text, &v.1));
            format!("{}::{text}", e.map_or("", |e| &e.name.text))
        }
        Kind::Field(i, j) => {
            let (of, ty) = match p.structs.get(i) {
                Some(s) => (Some(&s.name), s.fields.get(j).map(|f| &f.1)),
                None => {
                    let c = i.checked_sub(p.structs.len()).and_then(|i| p.classes.get(i));
                    (c.map(|c| &c.name), c.and_then(|c| c.params.iter().chain(&c.fields).nth(j)).map(|f| &f.ty))
                }
            };
            format!("{}.{}: {}", of.map_or("", |n| &n.text), def.name, ty.map_or("_".into(), type_text))
        }
    })
}

/// `class Discounted(name: Str, percent: Int): Product`
pub fn class_head(c: &ClassDecl) -> String {
    let value = |e: &Option<Expr>| e.as_ref().map_or(String::new(), |e| format!(" = {}", default_text(e)));
    let param = |f: &ClassField| {
        let private = if f.private { "private " } else { "" };
        format!("{private}{}: {}{}", f.name.text, type_text(&f.ty), value(&f.value))
    };
    let params: Vec<String> = c.params.iter().map(param).collect();
    let supers: Vec<String> = c.supers.iter().map(|s| type_text(&s.0)).collect();
    let after = if supers.is_empty() { String::new() } else { format!(": {}", supers.join(", ")) };
    let head = if c.is_abstract { "abstract class" } else { "class" };
    format!("{head} {}({}){after}", with_params(&c.name.text, &c.generics), params.join(", "))
}

fn variant(name: &str, types: &[TypeExpr]) -> String {
    if types.is_empty() {
        return name.into();
    }
    format!("{name}({})", types.iter().map(type_text).collect::<Vec<_>>().join(", "))
}

fn braces(word: &str, name: &str, items: Vec<String>) -> String {
    let line = format!("{word} {name} {{ {} }}", items.join(", "));
    if line.len() <= 80 {
        return line;
    }
    format!("{word} {name} {{\n{}}}", items.iter().map(|i| format!("  {i},\n")).collect::<String>())
}

/// The value of a parameter that may be left out
fn default_text(e: &Expr) -> String {
    literal(e).unwrap_or_else(|| match &e.kind {
        ExprKind::Name(name) => name.clone(),
        ExprKind::Path(of, name) => format!("{}::{}", of.text, name.text),
        ExprKind::List(items) if items.is_empty() => "[]".into(),
        _ => "...".into(),
    })
}

fn literal(e: &Expr) -> Option<String> {
    Some(match &e.kind {
        ExprKind::Int(i) => i.to_string(),
        ExprKind::Float(x) => format!("{x:?}"),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Str(s) if s.chars().count() < 80 => format!("{s:?}"),
        _ => return None,
    })
}

/// The annotations that the checker knows: the name, what an editor writes, and what it does.
pub const ANNOTATIONS: &[(&str, &str, &str)] = &[
    (
        "get",
        "get(\"${1:/path}\")$0",
        "A route: the function below answers GET requests for this path. `:id` in the path is the parameter `id`.",
    ),
    ("post", "post(\"${1:/path}\")$0", "A route for POST requests. A struct among the parameters is the body, as JSON or as a form."),
    ("put", "put(\"${1:/path}\")$0", "A route for PUT requests."),
    ("patch", "patch(\"${1:/path}\")$0", "A route for PATCH requests."),
    ("delete", "delete(\"${1:/path}\")$0", "A route for DELETE requests."),
    ("head", "head(\"${1:/path}\")$0", "A route for HEAD requests."),
    ("options", "options(\"${1:/path}\")$0", "A route for OPTIONS requests."),
    ("ws", "ws(\"${1:/path}\")$0", "A WebSocket: the function below takes a `WebSocket`."),
    ("page", "page(\"${1:/path}\", \"${2:Title}\")$0", "A page: a GET route that gives an `HtmlNode`. The title may be left out."),
    ("action", "action(\"${1:/path}\")$0", "A POST route that a form of a page calls. It gives an `HtmlNode` or a response."),
    (
        "guard",
        "guard(\"${1:signed_in}\")$0",
        "Asks a function before the handler. None goes on, and a response is sent instead. More texts are given to the function.",
    ),
    ("middleware", "middleware(\"${1:log}\")$0", "A function that runs around the handler and calls what is further inside."),
    ("interceptor", "interceptor(\"${1:envelope}\")$0", "A function that changes what the handler gave."),
    ("filter", "filter(\"${1:problem}\")$0", "A function that makes the answer for an error."),
    ("limit", "limit(\"${1:body}\", \"${2:5 MB}\")$0", "The most bytes of a `body`, or the `time` for a request, such as \"2 s\"."),
    ("status", "status(${1:201})$0", "The status of the answer, when the handler gives data."),
    (
        "controller",
        "controller(\"${1:/api}\")$0",
        "A prefix of paths. On a struct, its guards, filters and limits hold for every path below.",
    ),
    ("singleton", "singleton", "A service that is made once: whoever has a parameter of its type gets it."),
    ("scoped", "scoped", "A service that is made once for each request."),
    ("every", "every(\"${1:30 s}\")", "A job: a server runs the function again and again, this long apart."),
    (
        "check",
        "check(\"${1:rules}\")$0",
        "On a struct: a function that looks at the whole value of a body, after the rules of its fields, and says what is wrong.",
    ),
    ("component", "component", "A part of a page: the checker insists that the function gives an `HtmlNode`."),
    ("api", "api", "A mark for readers and tools. It changes nothing."),
    ("service", "service(\"${1:Name}\")$0", "A mark with a name. It takes one text."),
];

/// Those that stand before a field of a struct, and say what fits it in the body of a request
pub const RULES: &[(&str, &str, &str)] = &[
    ("min", "min(${1:1})$0", "The least value of a number, or the fewest characters or items. A last text is the message."),
    ("max", "max(${1:100})$0", "The most, as `@min` is the least."),
    ("pattern", "pattern(\"${1:[A-Z]+}\")$0", "A regex that all of the text fits."),
    ("filled", "filled", "A text with something other than spaces."),
    ("email", "email", "The form of an e-mail address."),
    ("url", "url", "An address with `http://` or `https://`."),
];

/// The snippet of an annotation as it is read: `@get("/path")`.
pub fn annotation_text(written: &str) -> String {
    let mut out = String::from("@");
    let mut rest = written.strip_suffix("$0").unwrap_or(written);
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let inside = &rest[at + 2..];
        let end = inside.find('}').unwrap_or(inside.len());
        out.push_str(inside[..end].split_once(':').map_or("", |(_, label)| label));
        rest = inside.get(end + 1..).unwrap_or("");
    }
    out + rest
}

/// What a word of the language does, in one line
pub fn word_help(word: &str) -> Option<&'static str> {
    Some(match word {
        "needs" => "What the program touches outside of itself, such as `needs write(\"reports\"), exec(\"git\")`. Shown before it runs.",
        "const" => "A value that never changes. Functions see it too.",
        "struct" => "A record with a name.",
        "enum" => "A value that is one of several cases.",
        "type" => "Another name for a type: `type Point = (Float, Float);`.",
        "interface" => "The methods that a type says it has: `struct Memory: Store`. It is a bound, `<S: Store>`, and a type, `[Store]`.",
        "impl" => "Methods of a type, outside of it: `impl Store for Memory { }`. They can stand in the type as well.",
        "fn" => "A function. Its types are written, and its last parameters may have a value: `n: Int = 2`. It sees constants and other functions, and no variable of the top level.",
        "extern" => {
            "Functions of a library of the system, with the types of C: `extern \"user32\" { fn GetSystemMetrics(index: i32) -> i32; }`."
        }
        "use" => "Brings functions, structs, enums, constants and externs from another file: `use \"lib/vec.tanda\";`.",
        "test" => "Runs with `tanda test`. What it changes in files is taken back.",
        "let" => "A name for a value. With `mut` it can change.",
        "mut" => "This variable can change.",
        "if" | "else" => "Has a value when there is an `else`.",
        "match" => "Chooses by the form of a value. Every case has to be there.",
        "while" | "loop" | "for" | "in" => {
            "Repeats. `for x in xs` goes over a list, a range, a map, a Json list or the characters of a Str."
        }
        "break" => "Leaves the loop, or with a label the one that has it: `break 'out`. A `loop` has the value that stands after it.",
        "continue" => "Goes on with the next pass of the loop, or with a label of the one that has it.",
        "return" => "Leaves the function with this value.",
        "try" => "Gives a `Result`: the value, or the message of the error. What the block changed in files is taken back.",
        "assert" => "Stops the program when this is false. After `==` it shows both sides.",
        "requires" => "Has to be true when the function is entered. Checked while it runs.",
        "ensures" => "Has to be true when the function gives back its `result`. Checked while it runs.",
        "true" | "false" => "A Bool.",
        _ => return None,
    })
}

pub fn effect_help(word: &str) -> Option<&'static str> {
    Some(match word {
        "read" => "Files that the program reads: paths or folders. Inside of the project it needs no word.",
        "write" => "Files that the program changes: paths or folders.",
        "exec" => "Programs that it starts, by name, such as \"git\".",
        "net" => "Hosts that it talks to, such as \"api.github.com\" or \"localhost:5432\".",
        "listen" => "Where it waits for others: \"8080\" for this computer only, \"0.0.0.0:8080\" for all who reach it.",
        "env" => "Variables of the environment, by name.",
        "lib" => "Libraries of the system whose functions it calls, such as \"user32\". A library can do everything that the user can.",
        "window" => "Windows on the screen, with what is typed into them. It takes no name.",
        "sound" => "Playing sound. It takes no name.",
        _ => return None,
    })
}

pub fn type_help(name: &str) -> Option<String> {
    if let Some(kind) = tanda_core::open::KINDS.iter().find(|k| k.name == name) {
        if kind.data {
            return Some(kind.about.into());
        }
        return Some(format!("{} It stays open until `close()` or the end of the program.", kind.about));
    }
    let help = match name {
        "Int" => "A whole number of 64 bits, with sign.",
        "Float" => "A number with a fraction, of 64 bits.",
        "Ptr" => "An address that a library gave, or `Ptr::NULL`. It can be kept, compared with `==` and given back.",
        "Str" => "Text. Positions count characters.",
        "Bool" => "`true` or `false`.",
        "Bytes" => "Raw bytes, as from `read_bytes`.",
        "Json" => "Data whose form is only known when the program runs. `j.to::<Row>()` gives it a type.",
        "Range" => "`0..n`. Fits wherever a list of Int does.",
        "Option" => "`Some(value)` or `None`: what may be missing.",
        "Result" => "`Ok(value)` or `Err(error)`.",
        "Some" => "`Some(value)`: an Option that is there.",
        "None" => "An Option that is empty.",
        "Ok" => "`Ok(value)`: a Result that went well.",
        "Err" => "`Err(error)`: a Result that failed.",
        _ => {
            let (_, fields) = tanda_core::types::RECORDS.iter().find(|(n, _)| *n == name)?;
            return Some(format!("```tanda\nstruct {name} {{ {fields} }}\n```\nA record that builtins give back."));
        }
    };
    Some(help.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanda_core::builtins;

    #[test]
    fn fills_in_the_letters() {
        let text = |name: &str, first: Type| builtin_text(builtins::find(name).unwrap().1, Some(&first), true).0;
        let strs = Type::List(Box::new(Type::Str));
        assert_eq!(text("list.filter", strs.clone()), "filter(fn(Str) -> Bool) -> [Str]");
        assert_eq!(text("list.fold", Type::Range), "fold(U, fn(U, Int) -> U) -> U");
        assert_eq!(text("list.push", strs), "push(Str)");
        for b in builtins::ALL {
            let (label, places) = builtin_text(b, None, false);
            assert!(places.iter().all(|(a, b)| label.get(*a..*b).is_some()));
        }
    }

    #[test]
    fn functions_of_libraries() {
        let source =
            "needs lib(\"a\")\nextern \"a\" { fn size(of: cstr, to: out bytes) -> i32; }\nlet mut b = \"\".bytes();\nsize(\"x\", b)";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let at = source.rfind("size").unwrap();
        let shown = crate::help::hover(&doc, at).unwrap().to_string();
        assert!(shown.contains("fn size(of: cstr, to: out bytes) -> i32"), "{shown}");
        let help = crate::help::signature(&doc, at + 5).unwrap().to_string();
        assert!(help.contains("to: out bytes"), "{help}");
        assert_eq!(doc.uses_at(at).len(), 1);
        assert_eq!(doc.rename(at, "len").unwrap().len(), 2);
        assert!(crate::complete::complete(&doc, at + 2, None, false).to_string().contains("\"size\""));
        assert!(doc.symbols().to_string().contains("\"size\""));
    }

    #[test]
    fn what_stays_open() {
        let source = "fn f(s: Tcp) { s.close() }\n1";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let hover = |word: &str| crate::help::hover(&doc, source.find(word).unwrap()).unwrap().to_string();
        assert!(hover("Tcp").contains("stays open"));
        assert!(hover("close").contains("closes it") && !hover("close").contains("needs"), "{}", hover("close"));
        let at = source.find("close").unwrap() + 2;
        assert!(crate::complete::complete(&doc, at, None, false).to_string().contains("\"close\""));
        assert!(crate::complete::complete(&doc, source.find("Tcp").unwrap() + 1, None, false).to_string().contains("\"Listener\""));
    }
    #[test]
    fn parameters_with_a_value() {
        let source = "const WIDE = 6;\nfn pad(t: Str, n: Int = WIDE, with: Str = \"-\") -> Str { t + with.repeat(n) }\npad(\"a\")";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let at = source.rfind("pad").unwrap();
        let shown = crate::help::hover(&doc, at).unwrap().to_string();
        assert!(shown.contains(r#"fn pad(t: Str, n: Int = WIDE, with: Str = \"-\") -> Str"#), "{shown}");
        assert!(crate::help::signature(&doc, at + 4).unwrap().to_string().contains("n: Int = WIDE"));
        // The constant is used there, so it can be found and renamed.
        assert_eq!(doc.rename(source.find("WIDE").unwrap(), "SIZE").unwrap().len(), 2);
        // Only what has no value gets a place in a new call.
        let half = crate::doc::Doc::new(source.replace("\npad(\"a\")", "\npa"), 1.into());
        let items = crate::complete::complete(&half, at + 2, None, true).to_string();
        assert!(items.contains("pad($1)$0"), "{items}");
        // A mistake in the value leaves the rest of the program known.
        let doc = crate::doc::Doc::new(source.replace("= WIDE,", "= NOPE,"), 1.into());
        assert_eq!(doc.errors().len(), 1, "{:?}", doc.errors());
        assert!(crate::help::hover(&doc, at).unwrap().to_string().contains("fn pad("));
    }

    #[test]
    fn loops_with_labels() {
        let source = "let mut n = 0;\n'out: loop { for name in [\"a\"] { let size = name.len(); n += size; if n > 2 { break 'out; } } }\nn";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let hover = |what: &str| crate::help::hover(&doc, source.find(what).unwrap()).map(|h| h.to_string()).unwrap_or_default();
        assert!(hover("size").contains("let size: Int") && hover("name").contains("let name: Str"));
        assert!(hover("break").contains("loop"), "{}", hover("break"));
        assert_eq!(doc.rename(source.find("size").unwrap(), "len").unwrap().len(), 2);
        // A name in a value of `break`, and after a label that is still wrong
        let source = "let v = 'a: loop { let total = 1; break 'a total; };\nv";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(crate::help::hover(&doc, source.rfind('v').unwrap()).unwrap().to_string().contains("let v: Int"));
        assert_eq!(doc.rename(source.find("total").unwrap(), "sum").unwrap().len(), 2);
        let wrong = crate::doc::Doc::new(source.replace("break 'a", "break 'b"), 1.into());
        assert_eq!(wrong.errors().len(), 1);
        assert!(crate::help::hover(&wrong, source.find("total").unwrap()).unwrap().to_string().contains("let total: Int"));
    }

    #[test]
    fn methods_and_interfaces() {
        let source = "interface Store { fn find(self, id: Int) -> Str; fn has(self, id: Int) -> Bool { self.find(id) != \"\" } }\n\
            // Keeps all of it\n\
            struct Memory: Store { rows: {Int: Str}\n  fn find(self, id: Int) -> Str { self.rows.get(id).or(\"\") }\n  \
            fn add(mut self, id: Int, text: Str = \"-\") { self.rows[id] = text; }\n  fn open() -> Memory { Memory { rows: {:} } }\n}\n\
            struct Empty: Store { n: Int }\nimpl Empty { fn find(self, id: Int) -> Str { \"\" } }\n\
            fn first<S: Store>(s: S) -> Str { s.find(1) }\n\
            let mut m = Memory::open();\nm.add(1);\nlet all: [Store] = [m, Empty { n: 1 }];\nall[0].find(1) + first(m) + str(m.has(2))";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let hover = |at: usize| crate::help::hover(&doc, at).map(|h| h.to_string()).unwrap_or_default();
        let last = |what: &str| source.rfind(what).unwrap();
        assert!(hover(last("Store]")).contains("interface Store {"), "{}", hover(last("Store]")));
        assert!(
            hover(last("m.add") + 2).contains(r#"fn Memory::add(mut self, id: Int, text: Str = \"-\")"#),
            "{}",
            hover(last("m.add") + 2)
        );
        assert!(hover(last("has(2)")).contains("fn Store::has(self, id: Int) -> Bool"), "{}", hover(last("has(2)")));
        assert!(hover(last("open()")).contains("fn Memory::open() -> Memory"), "{}", hover(last("open()")));
        assert!(hover(source.find("self.rows").unwrap()).contains("self: Memory"));
        // The method of the interface, the two of the types, and three calls
        let renamed = doc.rename(last("find(1)"), "seek").unwrap();
        assert_eq!(renamed.len(), 6, "{renamed:?}");
        assert_eq!(doc.rename(source.find("find").unwrap(), "seek").unwrap(), renamed);
        assert_eq!(doc.rename(source.find("Store").unwrap(), "Shop").unwrap().len(), 5);
        assert!(doc.rename(source.find("self").unwrap(), "me").is_err());
        let help = |at: usize| crate::help::signature(&doc, at).unwrap().to_string();
        assert!(help(last("m.add(1") + 6).contains("add(id: Int, text: Str"));
        assert!(help(last("find(1") + 5).contains("find(id: Int) -> Str"));
        let symbols = doc.symbols();
        assert_eq!(symbols[1]["children"].as_array().map(Vec::len), Some(4), "{symbols}");
        let items = |text: &str, after: &str| {
            let doc = crate::doc::Doc::new(source.replace("m.add(1);", text), 1.into());
            let at = doc.text.rfind(after).unwrap() + after.len();
            crate::complete::complete(&doc, at, None, true).to_string()
        };
        let own = items("m.", "\nm.");
        assert!(["\"add\"", "\"find\"", "\"has\"", "\"rows\""].iter().all(|n| own.contains(n)) && !own.contains("\"open\""), "{own}");
        assert!(items("Memory::", "\nMemory::").contains("open()"));
        assert!(items("struct X: St { n: Int }", "struct X: St").contains("\"Store\""));
        assert!(items("fn g<T: St>(t: T) { }", "<T: St").contains("\"Store\""));
        assert!(!items("", "= Memory::open();\n").contains("\"find\""));
    }

    #[test]
    fn shorter_ways() {
        let source = "type Rows<T> = [T];\nenum State { Open, Waiting(Str) }\nstruct Job { name: Str, times: Int = 3\n\
            fn run(self, speed: Int = 1) -> Int => self.times * speed; }\n\
            fn show(state: State, size: Int = 2) -> Str => match state { Open => \"-\", Waiting(who) => who.repeat(size) };\n\
            let jobs: Rows<Job> = [Job { name: \"a\" }];\n\
            let last: Int? = jobs.map(j => j.run(speed: 4)).last();\n\
            show(size: last ?? 1, state: Open) + show(State.Waiting(\"b\"), size: 3)";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let hover = |at: usize| crate::help::hover(&doc, at).map(|h| h.to_string()).unwrap_or_default();
        let (first, last) = (|what: &str| source.find(what).unwrap(), |what: &str| source.rfind(what).unwrap());
        assert!(hover(last("Rows<Job")).contains("type Rows<T> = [T]"), "{}", hover(last("Rows<Job")));
        assert!(hover(last("Job {")).contains("times: Int = 3"), "{}", hover(last("Job {")));
        assert!(hover(last("size: 3")).contains("size: Int"), "{}", hover(last("size: 3")));
        assert!(hover(last("j.run")).contains("j: Job"), "{}", hover(last("j.run")));
        // Where it is declared, in the body and before two arguments
        let renamed = doc.rename(last("size: 3"), "count").unwrap();
        assert_eq!(renamed.len(), 4, "{renamed:?}");
        assert_eq!(doc.rename(first("size: Int"), "count").unwrap(), renamed);
        assert_eq!(doc.rename(first("speed"), "pace").unwrap().len(), 3);
        // Where it is declared, in the pattern, alone and after the dot
        assert_eq!(doc.rename(first("Open"), "Free").unwrap().len(), 3);
        assert_eq!(doc.rename(first("Waiting"), "Busy").unwrap().len(), 3);
        assert_eq!(doc.rename(first("Rows"), "All").unwrap().len(), 2);
        assert!(doc.symbols().to_string().contains("Rows"));
        let items = |text: &str| {
            let doc = crate::doc::Doc::new(format!("{source};\n{text}"), 1.into());
            crate::complete::complete(&doc, doc.text.len(), None, true).to_string()
        };
        assert!(items("let x: Ro").contains("\"Rows\""));
        let case = items("State.");
        assert!(case.contains("Waiting"), "{case}");
        let named = items("show(st");
        assert!(named.contains("\"state:\""), "{named}");
    }

    #[test]
    fn places_that_change() {
        // What stands before the dot has a type there too.
        let source = "struct A { rows: [Int], at: Int }\nlet mut all = [A { rows: [], at: 1 }];\nall[0].at = 2;\nall[0].at += 1;\nall[0].rows.push(1);\nall[0].rows.len() + all[0].at";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert_eq!(doc.rename(source.find("at:").unwrap(), "size").unwrap().len(), 5);
        assert_eq!(doc.rename(source.find("rows").unwrap(), "size").unwrap().len(), 4);
        let hover = crate::help::hover(&doc, source.find("at +=").unwrap()).unwrap().to_string();
        assert!(hover.contains("A.at: Int"), "{hover}");
    }

    #[test]
    fn a_sound_is_data() {
        let source = "fn f(s: Sound) { s.play(1); }\nneeds sound\n1";
        let doc = crate::doc::Doc::new(source.into(), 1.into());
        assert!(doc.errors().is_empty(), "{:?}", doc.errors());
        let hover = |word: &str| crate::help::hover(&doc, source.find(word).unwrap()).unwrap().to_string();
        assert!(hover("Sound").contains("in memory") && !hover("Sound").contains("close()"), "{}", hover("Sound"));
        assert!(hover("play").contains("needs sound"), "{}", hover("play"));
        let names = crate::complete::complete(&doc, source.find("play").unwrap() + 2, None, false).to_string();
        assert!(names.contains("\"play_loop\"") && !names.contains("\"close\""), "{names}");
    }
}
