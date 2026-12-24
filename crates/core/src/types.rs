//! Types as the checker sees them, and the small parser for the signatures in `builtins`.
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
    /// `0..n`. Accepted wherever `[Int]` is.
    Range,
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Option(Box<Type>),
    Result(Box<Type>, Box<Type>),
    Tuple(Vec<Type>),
    /// Without a name when it was written `{a: Int}`.
    Record(Arc<Shape>),
    Enum(Arc<EnumType>),
    /// A struct or an enum of the program. What is in it stands once, in `Types`, so that it can contain itself. A finished program has
    /// only this for them, and `Record` with a name is a record of the builtins.
    Own(Own),
    Fn(Vec<Type>, Box<Type>),
    /// `return`, `break`, `fail()`. Fits everywhere.
    Never,
    /// Open while checking. Never leaves the checker.
    Var(u32),
    /// `T` in a signature. Never leaves the checker.
    Param(char),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shape {
    pub name: Option<Arc<str>>,
    pub fields: Vec<(Arc<str>, Type)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumType {
    pub name: Arc<str>,
    pub variants: Vec<(Arc<str>, Vec<Type>)>,
}

/// Names a declaration of the program without saying what is in it. A name is there once in a program, so two of them are the same type
/// when their names are. The number is not compared: a host may give a value of one program to another one with the same types.
#[derive(Debug, Clone)]
pub struct Own {
    /// Its place in `Types`
    pub id: u32,
    pub name: Arc<str>,
}

impl PartialEq for Own {
    fn eq(&self, other: &Own) -> bool {
        Arc::ptr_eq(&self.name, &other.name) || self.name == other.name
    }
}

impl Eq for Own {}

impl std::hash::Hash for Own {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Def {
    Struct(Arc<Shape>),
    Enum(Arc<EnumType>),
}

impl Def {
    /// The type with what is in it. Inside, the types of the program are `Own` again, so this has an end.
    pub fn open(&self) -> Type {
        match self {
            Def::Struct(shape) => Type::Record(shape.clone()),
            Def::Enum(of) => Type::Enum(of.clone()),
        }
    }

    /// The types of its fields, or of the values of its cases
    pub fn parts(&self) -> impl Iterator<Item = &Type> {
        let (fields, variants) = match self {
            Def::Struct(shape) => (&shape.fields[..], &[][..]),
            Def::Enum(of) => (&[][..], &of.variants[..]),
        };
        fields.iter().map(|(_, ty)| ty).chain(variants.iter().flat_map(|(_, args)| args))
    }
}

/// The structs and enums of a program.
#[derive(Debug, Clone, Default)]
pub struct Types {
    defs: Vec<Def>,
    circle: Vec<bool>,
}

impl Types {
    pub fn new(defs: Vec<Def>) -> Types {
        let circle = circles(&defs);
        Types { defs, circle }
    }

    pub fn all(&self) -> &[Def] {
        &self.defs
    }

    /// `own` has to come from the same program.
    pub fn get(&self, own: &Own) -> &Def {
        &self.defs[own.id as usize]
    }

    /// The type with what is in it, one level deep. Every other type stays as it is.
    pub fn open(&self, ty: &Type) -> Type {
        match ty {
            Type::Own(own) => self.get(own).open(),
            ty => ty.clone(),
        }
    }

    /// Is there any that can contain itself?
    pub fn circles(&self) -> bool {
        self.circle.contains(&true)
    }

    /// Can a value of this struct or enum have another one of the same type inside? It is found out for all of them together, so it does
    /// not depend on where one begins. Functions do not count: what they capture is not part of their type.
    pub fn on_circle(&self, own: &Own) -> bool {
        self.circle[own.id as usize]
    }
}

/// Calls `f` for the structs and enums that a type names. The types of functions are left out.
pub fn owns(ty: &Type, f: &mut impl FnMut(&Own)) {
    match ty {
        Type::Own(own) => f(own),
        Type::List(t) | Type::Option(t) => owns(t, f),
        Type::Map(a, b) | Type::Result(a, b) => {
            owns(a, f);
            owns(b, f);
        }
        Type::Tuple(items) => items.iter().for_each(|t| owns(t, f)),
        Type::Record(shape) => shape.fields.iter().for_each(|(_, t)| owns(t, f)),
        Type::Enum(of) => of.variants.iter().flat_map(|(_, args)| args).for_each(|t| owns(t, f)),
        _ => {}
    }
}

/// Which ones can reach themselves: the strongly connected parts of the graph, found with a loop because a chain of types may be long.
fn circles(defs: &[Def]) -> Vec<bool> {
    const NEW: usize = usize::MAX;
    let next = defs.iter().map(|def| {
        let mut to = vec![];
        def.parts().for_each(|ty| owns(ty, &mut |own| to.push(own.id as usize)));
        to
    });
    let next: Vec<Vec<usize>> = next.collect();
    let (mut order, mut low, mut open) = (vec![NEW; defs.len()], vec![0; defs.len()], vec![false; defs.len()]);
    let (mut circle, mut part, mut count) = (vec![false; defs.len()], vec![], 0);
    for root in 0..defs.len() {
        let mut path = vec![(root, 0)];
        while let Some((at, edge)) = path.pop() {
            if edge == 0 {
                if order[at] != NEW {
                    continue;
                }
                (order[at], low[at], open[at]) = (count, count, true);
                count += 1;
                part.push(at);
            } else {
                // Back from the one before, which counts while its part is not finished
                let to = next[at][edge - 1];
                if open[to] {
                    low[at] = low[at].min(low[to]);
                }
            }
            if let Some(&to) = next[at].get(edge) {
                path.push((at, edge + 1));
                if order[to] == NEW {
                    path.push((to, 0));
                }
                continue;
            }
            if low[at] == order[at] {
                let from = part.iter().rposition(|n| *n == at).unwrap_or(0);
                let several = part.len() - from > 1 || next[at].contains(&at);
                for n in part.drain(from..) {
                    (open[n], circle[n]) = (false, several);
                }
            }
        }
    }
    circle
}

impl Shape {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|(n, _)| &**n == name)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |f: &mut fmt::Formatter<'_>, items: &[Type]| -> fmt::Result {
            for (i, item) in items.iter().enumerate() {
                write!(f, "{}{item}", if i > 0 { ", " } else { "" })?;
            }
            Ok(())
        };
        match self {
            Type::Unit => write!(f, "()"),
            Type::Bool => write!(f, "Bool"),
            Type::Int => write!(f, "Int"),
            Type::Float => write!(f, "Float"),
            Type::Str => write!(f, "Str"),
            Type::Bytes => write!(f, "Bytes"),
            Type::Json => write!(f, "Json"),
            Type::Ptr => write!(f, "Ptr"),
            Type::Range => write!(f, "Range"),
            Type::List(t) => write!(f, "[{t}]"),
            Type::Map(k, v) => write!(f, "{{{k}: {v}}}"),
            Type::Option(t) => write!(f, "Option<{t}>"),
            Type::Result(t, e) => write!(f, "Result<{t}, {e}>"),
            Type::Tuple(items) => {
                write!(f, "(")?;
                list(f, items)?;
                write!(f, "{}", if items.len() == 1 { ",)" } else { ")" })
            }
            Type::Record(shape) => match &shape.name {
                Some(name) => write!(f, "{name}"),
                None => {
                    write!(f, "{{")?;
                    for (i, (name, ty)) in shape.fields.iter().enumerate() {
                        write!(f, "{}{name}: {ty}", if i > 0 { ", " } else { "" })?;
                    }
                    write!(f, "}}")
                }
            },
            Type::Enum(e) => write!(f, "{}", e.name),
            Type::Own(own) => write!(f, "{}", own.name),
            Type::Fn(params, result) => {
                write!(f, "fn(")?;
                list(f, params)?;
                write!(f, ") -> {result}")
            }
            Type::Never => write!(f, "!"),
            Type::Var(_) => write!(f, "_"),
            Type::Param(c) => write!(f, "{c}"),
        }
    }
}

/// The records that builtins give back, as (name, fields).
pub const RECORDS: &[(&str, &str)] = &[
    ("File", "path: Str, name: Str, ext: Str, size: Int, modified: Int, dir: Bool"),
    ("Hit", "path: Str, line: Int, text: Str"),
    ("Out", "code: Int, out: Str, err: Str"),
    ("Resp", "status: Int, body: Str, headers: {Str: Str}"),
];

/// The type of a builtin record such as `File`.
pub fn record(name: &str) -> Option<Type> {
    let (name, fields) = RECORDS.iter().find(|(n, _)| *n == name)?;
    let fields = split(fields).into_iter().map(|field| {
        let (field, ty) = field.split_once(':').expect("field: type");
        (Arc::from(field.trim()), parse(ty))
    });
    Some(Type::Record(Arc::new(Shape { name: Some(Arc::from(*name)), fields: fields.collect() })))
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
    if text.starts_with("Result<") {
        let parts = split(inner(7));
        return Type::Result(boxed(parts[0]), boxed(parts[1]));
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

    fn own(id: u32) -> Type {
        Type::Own(Own { id, name: Arc::from(format!("T{id}")) })
    }
    /// A struct for each list, with a field for each type in it
    fn table(all: &[Vec<Type>]) -> Types {
        let def = |parts: &Vec<Type>| {
            let fields = parts.iter().enumerate().map(|(i, ty)| (Arc::from(format!("f{i}")), ty.clone())).collect();
            Def::Struct(Arc::new(Shape { name: Some("T".into()), fields }))
        };
        Types::new(all.iter().map(def).collect())
    }
    fn circle(types: &Types) -> Vec<bool> {
        (0..types.all().len() as u32).map(|id| types.on_circle(&Own { id, name: "T".into() })).collect()
    }

    #[test]
    fn circles_do_not_depend_on_the_order() {
        let list = |ty| Type::List(Box::new(ty));
        let option = |ty| Type::Option(Box::new(ty));
        assert_eq!(circle(&table(&[])), []);
        assert_eq!(circle(&table(&[vec![Type::Int], vec![own(0)]])), [false, false]);
        assert_eq!(circle(&table(&[vec![list(own(0))], vec![own(0)]])), [true, false]);
        // 0 leads to the circle of 1, 2 and 3, and 4 comes after it.
        let around = [vec![own(1)], vec![list(own(2))], vec![option(own(3)), own(4)], vec![own(1), own(4)], vec![Type::Str]];
        assert_eq!(circle(&table(&around)), [false, true, true, true, false]);
        // Two circles that share one type, from every place where one can begin
        for turn in 0..3 {
            let at = |n: u32| (n + turn) % 3;
            let mut all = vec![vec![]; 3];
            all[at(0) as usize] = vec![list(own(at(1))), list(own(at(2)))];
            all[at(1) as usize] = vec![own(at(0))];
            all[at(2) as usize] = vec![own(at(0))];
            assert_eq!(circle(&table(&all)), [true; 3]);
        }
        // What a function takes and gives back is not in it.
        assert_eq!(circle(&table(&[vec![Type::Fn(vec![own(0)], Box::new(own(0)))]])), [false]);
        let inside = Type::Record(Arc::new(Shape { name: None, fields: vec![("a".into(), Type::Tuple(vec![Type::Int, own(0)]))] }));
        assert_eq!(circle(&table(&[vec![inside]])), [true]);
    }

    #[test]
    fn a_long_chain_of_types_needs_no_stack() {
        let count = 200_000;
        let mut all: Vec<Vec<Type>> = (1..count).map(|id| vec![own(id)]).collect();
        all.push(vec![]);
        assert!(circle(&table(&all)).iter().all(|on| !on));
        all.pop();
        all.push(vec![own(0)]);
        assert!(circle(&table(&all)).iter().all(|on| *on));
    }
}
