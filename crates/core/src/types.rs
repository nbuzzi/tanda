//! Types as the checker sees them, and the small parser for the signatures in `builtins`.
use crate::open::Kind;
use crate::Value;
use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    Unit,
    Bool,
    Int,
    Float,
    Str,
    Bytes,
    /// Data whose shape is only known when it runs. A field that is not there is an error, never an empty value.
    Json,
    /// An address that a library gave, or null. It can be kept, compared with `==` and given back, and nothing else.
    Ptr,
    /// Something that the host keeps open, such as a connection. One type for each of `open::KINDS`.
    Open(Kind),
    /// `0..n`. Accepted wherever `[Int]` is.
    Range,
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Option(Box<Type>),
    /// A place whose value is read and changed by all who have it. The only thing in the language that is not a value of its own.
    Shared(Box<Type>),
    Result(Box<Type>, Box<Type>),
    Tuple(Vec<Type>),
    /// Without a name when it was written `{a: Int}`.
    Record(Arc<Shape>),
    Enum(Arc<EnumType>),
    Fn(Vec<Type>, Box<Type>),
    /// `return`, `break`, `fail()`. Fits everywhere.
    Never,
    /// Open while checking. Never leaves the checker.
    Var(u32),
    /// `T` in a signature. Never leaves the checker.
    Param(char),
    /// A type parameter of the program, inside of the function that has it: `T` of `fn f<T>(x: T)`. It is only in `hir::Program::generics`.
    Own(Arc<Own>),
}

/// A type parameter. It fits only itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Own {
    pub name: Arc<str>,
    /// What is known about the type, such as `Ordered`
    pub bounds: Vec<Bound>,
    /// Interfaces that the type has, such as `Store<Int>`
    pub faces: Vec<Face>,
}

/// An interface with what stands for its type parameters
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Face {
    pub name: Arc<str>,
    pub args: Vec<Type>,
}

/// What a type parameter has to be able to do: `fn largest<T: Ordered>`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bound {
    Ordered,
    Number,
    Key,
    Data,
    Row,
}

impl Bound {
    pub const ALL: [Bound; 5] = [Bound::Ordered, Bound::Number, Bound::Key, Bound::Data, Bound::Row];

    pub fn word(self) -> &'static str {
        match self {
            Bound::Ordered => "Ordered",
            Bound::Number => "Number",
            Bound::Key => "Key",
            Bound::Data => "Data",
            Bound::Row => "Row",
        }
    }

    /// For people: which types have it
    pub fn help(self) -> &'static str {
        match self {
            Bound::Ordered => "Int, Float, Str, Bool, and tuples and lists of these",
            Bound::Number => "Int and Float",
            Bound::Key => "Bool, Int, Str, and tuples of these",
            Bound::Data => "what JSON can hold and give back",
            Bound::Row => "records with simple fields, for CSV and databases",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shape {
    pub name: Option<Arc<str>>,
    /// The types of a generic struct: `Int` of `Page<Int>`. They are filled in in `fields` too.
    pub args: Vec<Type>,
    pub fields: Vec<(Arc<str>, Type)>,
    pub defaults: Defaults,
    pub guard: Guard,
}

/// What may be done with a struct besides writing it down
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Guard {
    #[default]
    Open,
    /// A class: only its constructor makes one, so it is not read from data and no other record stands for it.
    Class,
    /// A class with private fields: it is not written as data either.
    Hidden,
}

/// The values of the fields of a struct that may be left out, one for each field, or nothing at all. The name of a struct says which they
/// are, so they make no difference between two types.
#[derive(Debug, Clone, Default)]
pub struct Defaults(pub Vec<Option<Value>>);

impl Defaults {
    pub fn of(&self, field: usize) -> Option<&Value> {
        self.0.get(field)?.as_ref()
    }
}

impl PartialEq for Defaults {
    fn eq(&self, _: &Defaults) -> bool {
        true
    }
}

impl Eq for Defaults {}

impl std::hash::Hash for Defaults {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

/// Enums may not contain themselves.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumType {
    pub name: Arc<str>,
    /// As in `Shape`
    pub args: Vec<Type>,
    pub variants: Vec<(Arc<str>, Vec<Type>)>,
    /// The type of an interface: one variant for each type that has it, with a value of this type and its name. Nobody sees the variant:
    /// as text and as JSON it is only the value.
    pub interface: bool,
}

impl Type {
    /// The types that this one is made of
    pub fn parts(&self) -> Vec<&Type> {
        match self {
            Type::List(t) | Type::Option(t) | Type::Shared(t) => vec![t],
            Type::Map(a, b) | Type::Result(a, b) => vec![a, b],
            Type::Tuple(items) => items.iter().collect(),
            Type::Fn(params, result) => params.iter().chain([&**result]).collect(),
            Type::Record(s) => s.args.iter().chain(s.fields.iter().map(|(_, t)| t)).collect(),
            Type::Enum(e) => e.args.iter().chain(e.variants.iter().flat_map(|(_, types)| types)).collect(),
            _ => vec![],
        }
    }

    pub fn any(&self, test: &dyn Fn(&Type) -> bool) -> bool {
        test(self) || self.parts().into_iter().any(|t| t.any(test))
    }

    /// Is there a type parameter in it?
    pub fn is_generic(&self) -> bool {
        match self {
            // What is in a struct or enum of the program is made from its types.
            Type::Record(s) if s.name.is_some() => s.args.iter().any(Type::is_generic),
            Type::Enum(e) => e.args.iter().any(Type::is_generic),
            Type::Own(_) => true,
            _ => self.parts().into_iter().any(Type::is_generic),
        }
    }

    /// The same type with every part that `f` knows in the place of the old one
    pub fn replace(&self, f: &mut dyn FnMut(&Type) -> Option<Type>) -> Type {
        if let Some(new) = f(self) {
            return new;
        }
        let mut all = |items: &[Type]| -> Vec<Type> { items.iter().map(|t| t.replace(f)).collect() };
        match self {
            Type::Record(s) => {
                let args = all(&s.args);
                let fields = s.fields.iter().map(|(n, t)| (n.clone(), t.replace(f))).collect();
                Type::Record(Arc::new(Shape { name: s.name.clone(), args, fields, defaults: s.defaults.clone(), guard: s.guard }))
            }
            Type::Enum(e) => {
                let args = all(&e.args);
                let variants = e.variants.iter().map(|(n, types)| (n.clone(), all(types))).collect();
                Type::Enum(Arc::new(EnumType { name: e.name.clone(), args, variants, interface: e.interface }))
            }
            Type::List(t) => Type::List(Box::new(t.replace(f))),
            Type::Option(t) => Type::Option(Box::new(t.replace(f))),
            Type::Shared(t) => Type::Shared(Box::new(t.replace(f))),
            Type::Map(a, b) => Type::Map(Box::new(a.replace(f)), Box::new(b.replace(f))),
            Type::Result(a, b) => Type::Result(Box::new(a.replace(f)), Box::new(b.replace(f))),
            Type::Tuple(items) => Type::Tuple(all(items)),
            Type::Fn(params, result) => Type::Fn(all(params), Box::new(result.replace(f))),
            other => other.clone(),
        }
    }

    /// With types in the place of type parameters
    pub fn with(&self, params: &[Arc<Own>], types: &[Type]) -> Type {
        if !self.is_generic() {
            return self.clone();
        }
        self.replace(&mut |t| match t {
            Type::Own(own) => params.iter().position(|p| p.name == own.name).map(|i| types[i].clone()),
            t if !t.is_generic() => Some(t.clone()),
            _ => None,
        })
    }
}

impl fmt::Display for Face {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        named(f, &self.name, &self.args)
    }
}

/// `Page<Int>`
fn named(f: &mut fmt::Formatter<'_>, name: &str, args: &[Type]) -> fmt::Result {
    // The type of a class and all that extend it is written as the class.
    write!(f, "{}", name.strip_suffix('!').unwrap_or(name))?;
    if args.is_empty() {
        return Ok(());
    }
    write!(f, "<")?;
    list(f, args)?;
    write!(f, ">")
}

fn list(f: &mut fmt::Formatter<'_>, items: &[Type]) -> fmt::Result {
    for (i, item) in items.iter().enumerate() {
        write!(f, "{}{item}", if i > 0 { ", " } else { "" })?;
    }
    Ok(())
}

impl Shape {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|(n, _)| &**n == name)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Unit => write!(f, "()"),
            Type::Bool => write!(f, "Bool"),
            Type::Int => write!(f, "Int"),
            Type::Float => write!(f, "Float"),
            Type::Str => write!(f, "Str"),
            Type::Bytes => write!(f, "Bytes"),
            Type::Json => write!(f, "Json"),
            Type::Ptr => write!(f, "Ptr"),
            Type::Open(kind) => write!(f, "{}", kind.name()),
            Type::Range => write!(f, "Range"),
            Type::List(t) => write!(f, "[{t}]"),
            Type::Map(k, v) => write!(f, "{{{k}: {v}}}"),
            Type::Option(t) => write!(f, "Option<{t}>"),
            Type::Shared(t) => write!(f, "Shared<{t}>"),
            Type::Result(t, e) => write!(f, "Result<{t}, {e}>"),
            Type::Tuple(items) => {
                write!(f, "(")?;
                list(f, items)?;
                write!(f, "{}", if items.len() == 1 { ",)" } else { ")" })
            }
            Type::Record(shape) => match &shape.name {
                Some(name) => named(f, name, &shape.args),
                None => {
                    write!(f, "{{")?;
                    for (i, (name, ty)) in shape.fields.iter().enumerate() {
                        write!(f, "{}{name}: {ty}", if i > 0 { ", " } else { "" })?;
                    }
                    write!(f, "}}")
                }
            },
            Type::Enum(e) => named(f, &e.name, &e.args),
            Type::Fn(params, result) => {
                write!(f, "fn(")?;
                list(f, params)?;
                write!(f, ") -> {result}")
            }
            Type::Never => write!(f, "!"),
            Type::Var(_) => write!(f, "_"),
            Type::Param(c) => write!(f, "{c}"),
            Type::Own(own) => write!(f, "{}", own.name),
        }
    }
}

/// Is this the same type, also when one of two equal records was written without its name?
pub fn alike(a: &Type, b: &Type) -> bool {
    match (a, b) {
        (Type::Record(x), Type::Record(y)) => {
            (x.name.is_none() || y.name.is_none() || x.name == y.name)
                && x.fields.len() == y.fields.len()
                && x.fields.iter().zip(&y.fields).all(|((n, a), (m, b))| n == m && alike(a, b))
        }
        (Type::Map(k1, v1), Type::Map(k2, v2)) => alike(k1, k2) && alike(v1, v2),
        _ => a == b,
    }
}

impl Type {
    /// Is this the builtin record of a file that a visitor sends?
    pub fn is_upload(&self) -> bool {
        matches!(self, Type::Record(shape) if shape.name.as_deref() == Some("Upload")) && record("Upload").is_some_and(|ours| *self == ours)
    }

    /// `Upload`, `Option<Upload>` or `[Upload]`: what one field of a form that takes files can be.
    pub fn is_upload_field(&self) -> bool {
        match self {
            Type::Option(inner) | Type::List(inner) => inner.is_upload(),
            ty => ty.is_upload(),
        }
    }

    /// Is this a body that only `multipart/form-data` can give: files, or a struct with a field that takes them, also as `Result<T, Form>`?
    pub fn takes_uploads(&self) -> bool {
        match self {
            Type::Result(inner, form) if matches!(&**form, Type::Record(s) if s.name.as_deref() == Some("Form")) => inner.takes_uploads(),
            ty if ty.is_upload_field() => true,
            Type::Record(shape) => shape.fields.iter().any(|(_, ty)| ty.is_upload_field()),
            _ => false,
        }
    }
}

/// The records that builtins give back, as (name, fields).
pub const RECORDS: &[(&str, &str)] = &[
    ("File", "path: Str, name: Str, ext: Str, size: Int, modified: Int, dir: Bool"),
    ("Hit", "path: Str, line: Int, text: Str"),
    ("Out", "code: Int, out: Str, err: Str"),
    ("Resp", "status: Int, body: Str, headers: {Str: Str}"),
    ("Gamepad", "left: (Float, Float), right: (Float, Float), triggers: (Float, Float), held: [Str], pressed: [Str]"),
    ("HttpRequest", "method: Str, path: Str, body: Str, query: {Str: Str}, headers: {Str: Str}, params: {Str: Str}"),
    ("HttpResponse", "status: Int, body: Str, headers: {Str: Str}"),
    ("HttpError", "status: Int, code: Str, message: Str"),
    ("HtmlNode", "node: Json"),
    ("Obj", "points: [(Float, Float, Float)], materials: [Str], uvs: [(Float, Float)]"),
    ("Form", "values: {Str: Str}, errors: {Str: Str}"),
    ("Upload", "name: Str, type: Str, data: Bytes"),
];

/// The type of a builtin record such as `File`.
pub fn record(name: &str) -> Option<Type> {
    let (name, fields) = RECORDS.iter().find(|(n, _)| *n == name)?;
    let fields = split(fields).into_iter().map(|field| {
        let (field, ty) = field.split_once(':').expect("field: type");
        (Arc::from(field.trim()), parse(ty))
    });
    Some(Type::Record(Arc::new(Shape {
        name: Some(Arc::from(*name)),
        args: vec![],
        fields: fields.collect(),
        defaults: Defaults::default(),
        guard: Guard::Open,
    })))
}

/// A signature such as `(mut [T], fn(T) -> Bool) -> [T]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub params: Vec<Type>,
    pub result: Type,
    /// The first argument has to be a variable that can change, and it is changed.
    pub changes: bool,
}

/// Reads a signature. It only gets text from this crate, so it panics on a mistake, and a test reads them all.
pub fn signature(text: &str) -> Signature {
    let text = text.trim();
    let end = close(text, 0);
    let result = text[end + 1..].trim().strip_prefix("->").map_or(Type::Unit, parse);
    let inner = text[1..end].trim();
    let changes = inner.starts_with("mut ");
    let params = split(inner.strip_prefix("mut ").unwrap_or(inner)).into_iter().map(parse).collect();
    Signature { params, result, changes }
}

/// Reads one type of a signature.
pub fn parse(text: &str) -> Type {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("fn") {
        let s = signature(rest);
        return Type::Fn(s.params, Box::new(s.result));
    }
    let boxed = |t: &str| Box::new(parse(t));
    let inner = |from: usize| &text[from..text.len() - 1];
    match text {
        "()" => return Type::Unit,
        "!" => return Type::Never,
        "Bool" => return Type::Bool,
        "Int" => return Type::Int,
        "Float" => return Type::Float,
        "Str" => return Type::Str,
        "Bytes" => return Type::Bytes,
        "Json" => return Type::Json,
        "Ptr" => return Type::Ptr,
        "Range" => return Type::Range,
        _ => {}
    }
    if text.starts_with('[') {
        return Type::List(boxed(inner(1)));
    }
    if text.starts_with('{') {
        let (k, v) = inner(1).split_once(':').expect("{K: V}");
        return Type::Map(boxed(k), boxed(v));
    }
    if text.starts_with('(') {
        return Type::Tuple(split(inner(1)).into_iter().map(parse).collect());
    }
    if text.starts_with("Option<") {
        return Type::Option(boxed(inner(7)));
    }
    if text.starts_with("Shared<") {
        return Type::Shared(boxed(inner(7)));
    }
    if text.starts_with("Result<") {
        let parts = split(inner(7));
        return Type::Result(boxed(parts[0]), boxed(parts[1]));
    }
    if let Some(kind) = Kind::of(text) {
        return Type::Open(kind);
    }
    let mut letters = text.chars();
    if let (Some(c @ 'A'..='Z'), None) = (letters.next(), letters.next()) {
        return Type::Param(c);
    }
    record(text).unwrap_or_else(|| panic!("unknown type in a signature: {text}"))
}

/// Where the bracket that opens at `from` closes. The `>` of `->` is not a bracket.
fn close(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0;
    for i in from..bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if i > 0 && bytes[i - 1] == b'-' => {}
            b')' | b']' | b'}' | b'>' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    panic!("a bracket is not closed: {text}")
}

/// Splits at the commas that are not inside brackets.
fn split(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut parts, mut depth, mut start) = (vec![], 0, 0);
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if i > 0 && bytes[i - 1] == b'-' => {}
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !text[start..].trim().is_empty() {
        parts.push(&text[start..]);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_signatures() {
        let s = signature("(mut {K: V}, fn(K, V) -> Bool, Option<(T, Int)>) -> [Result<T, Str>]");
        assert!(s.changes);
        assert_eq!(s.params.len(), 3);
        assert_eq!(s.params[1].to_string(), "fn(K, V) -> Bool");
        assert_eq!(s.params[2].to_string(), "Option<(T, Int)>");
        assert_eq!(s.result.to_string(), "[Result<T, Str>]");
        assert_eq!(signature("()").result, Type::Unit);
    }

    #[test]
    fn knows_builtin_records() {
        let Some(Type::Record(file)) = record("File") else { panic!() };
        assert_eq!(file.index("size"), Some(3));
        for (name, _) in RECORDS {
            assert!(record(name).is_some());
        }
    }
}
