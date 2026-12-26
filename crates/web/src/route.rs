//! Routes: a table of patterns such as `GET /users/{id}`, built once and checked then, that finds the one for a request.
//!
//! A pattern is a method, one space, and a path. A piece of the path between two slashes is a word, or `{name}` for exactly one
//! piece that is not empty, or `{name...}` at the end for everything that is left, which is not empty either.
//! The path of a request is the decoded one, so a `%2F` of the address parts pieces like any slash.
use crate::request::Method;
use crate::response::Response;
use std::fmt;

/// The most patterns of one table.
pub const MAX_ROUTES: usize = 1000;

/// Why a table was not built. The numbers say which entries, counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteError {
    /// The entry is not `METHOD /path`.
    Shape(usize, String),
    /// The method is not one that this crate knows.
    Method(usize, String),
    /// A parameter is not written as `{name}` or as `{name...}` at the end, or its name is there twice.
    Parameter(usize, String),
    /// No request can ever match the pattern, because of how a path is read.
    Never(usize, String),
    /// Two entries match exactly the same requests, so one of them would never be used.
    Same(usize, usize),
    /// More entries than `MAX_ROUTES`.
    TooMany,
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            RouteError::Shape(at, why) => write!(f, "route {at} is not a method, one space and a path: {why}"),
            RouteError::Method(at, name) => write!(f, "route {at} has the method {name:?}, which is not known: write GET, POST and so on"),
            RouteError::Parameter(at, why) => write!(f, "route {at} has a bad parameter: {why}"),
            RouteError::Never(at, why) => write!(f, "route {at} can never match: {why}"),
            RouteError::Same(first, second) => write!(f, "routes {first} and {second} match the same requests"),
            RouteError::TooMany => write!(f, "there are more than {MAX_ROUTES} routes"),
        }
    }
}

/// One piece of a pattern. Their order is which one wins: a word, then a parameter, then the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Word(String),
    One(String),
    Rest(String),
}

impl Piece {
    fn rank(&self) -> u8 {
        match self {
            Piece::Word(_) => 0,
            Piece::One(_) => 1,
            Piece::Rest(_) => 2,
        }
    }

    /// Whether the two match the same texts at their place.
    fn same(&self, other: &Piece) -> bool {
        match (self, other) {
            (Piece::Word(a), Piece::Word(b)) => a == b,
            _ => self.rank() == other.rank(),
        }
    }
}

#[derive(Clone, Debug)]
struct Route<T> {
    method: Method,
    pieces: Vec<Piece>,
    value: T,
}

/// A table of routes. `T` is whatever the caller wants to get back for a match: a number, a name, a function.
#[derive(Clone, Debug)]
pub struct Routes<T> {
    routes: Vec<Route<T>>,
}

/// What the table found for a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Found<'a, T> {
    /// The value of the pattern that won, and its parameters by name, in the order of the pattern.
    Match { value: &'a T, params: Vec<(String, String)> },
    /// No pattern has this path: 404.
    NotFound,
    /// The path is there for other methods: 405, and `allow` is the value of the header `Allow` (RFC 9110, 15.5.6).
    WrongMethod { allow: String },
}

impl<T> Found<'_, T> {
    /// The answer when nothing matched: 404, or 405 with `Allow`. `None` for a match.
    pub fn response(&self) -> Option<Response> {
        match self {
            Found::Match { .. } => None,
            Found::NotFound => Some(Response::text(404, "Not Found\n")),
            Found::WrongMethod { allow } => {
                Some(Response::text(405, "Method Not Allowed\n").with("Allow", allow).expect("names of methods are good in a header"))
            }
        }
    }
}

fn pieces(at: usize, path: &str) -> Result<Vec<Piece>, RouteError> {
    let parameter = |why: &str| RouteError::Parameter(at, why.to_string());
    let mut out: Vec<Piece> = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    for text in path[1..].split('/') {
        if matches!(out.last(), Some(Piece::Rest(_))) {
            return Err(parameter("a parameter with ... takes the rest, so it has to be the last piece"));
        }
        // A path is read with its dots resolved and without NUL, so these never come
        if text == "." || text.split('\\').any(|part| part == "..") || text.contains('\0') {
            return Err(RouteError::Never(at, "the path of a request never has a piece that is . or .., nor a NUL".to_string()));
        }
        if !text.contains(['{', '}']) {
            out.push(Piece::Word(text.to_string()));
            continue;
        }
        let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
            return Err(parameter("a piece is a word or a parameter in braces, and not both"));
        };
        let (name, rest) = match inner.strip_suffix("...") {
            Some(name) => (name, true),
            None => (inner, false),
        };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(parameter("the name of a parameter is letters, digits and _"));
        }
        if names.contains(&name) {
            return Err(parameter("two parameters have the same name"));
        }
        names.push(name);
        out.push(if rest { Piece::Rest(name.to_string()) } else { Piece::One(name.to_string()) });
    }
    Ok(out)
}

impl<T> Routes<T> {
    /// Builds the table from patterns and their values. Every mistake is found here, and not when a request comes.
    pub fn build(entries: Vec<(&str, T)>) -> Result<Routes<T>, RouteError> {
        if entries.len() > MAX_ROUTES {
            return Err(RouteError::TooMany);
        }
        let mut routes: Vec<Route<T>> = Vec::with_capacity(entries.len());
        for (at, (pattern, value)) in entries.into_iter().enumerate() {
            let shape = |why: &str| RouteError::Shape(at, why.to_string());
            let Some((method, path)) = pattern.split_once(' ') else { return Err(shape("there is no space")) };
            if !path.starts_with('/') {
                return Err(shape("the path does not begin with /"));
            }
            if path.contains(['?', '#', ' ']) {
                return Err(shape("the path has a ?, a # or a space: the query is not a part of the path"));
            }
            let Some(method) = Method::from_name(method) else { return Err(RouteError::Method(at, method.to_string())) };
            let pieces = pieces(at, path)?;
            let same = |other: &Route<T>| {
                other.method == method && other.pieces.len() == pieces.len() && other.pieces.iter().zip(&pieces).all(|(a, b)| a.same(b))
            };
            if let Some(first) = routes.iter().position(same) {
                return Err(RouteError::Same(first, at));
            }
            routes.push(Route { method, pieces, value });
        }
        Ok(Routes { routes })
    }

    pub fn len(&self) -> usize {
        self.routes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    /// Finds the pattern for this method and this decoded path, such as `Request::path`.
    ///
    /// When several patterns match, the first piece in which they differ decides: a word wins over a parameter, and a
    /// parameter over a rest. The order of the table does not count. HEAD goes to the pattern of GET when it has none
    /// of its own (RFC 9110, 9.3.2).
    pub fn find(&self, method: Method, path: &str) -> Found<'_, T> {
        let Some(path) = path.strip_prefix('/') else { return Found::NotFound };
        let parts: Vec<&str> = path.split('/').collect();
        let matching: Vec<&Route<T>> = self.routes.iter().filter(|route| fits(&route.pieces, &parts)).collect();
        let best = |method: Method| {
            let of_method = matching.iter().filter(|route| route.method == method);
            of_method.min_by(|a, b| a.pieces.iter().map(Piece::rank).cmp(b.pieces.iter().map(Piece::rank)))
        };
        let route = best(method).or_else(|| if method == Method::Head { best(Method::Get) } else { None });
        let Some(route) = route else {
            if matching.is_empty() {
                return Found::NotFound;
            }
            let has = |m: &Method| matching.iter().any(|r| r.method == *m || (*m == Method::Head && r.method == Method::Get));
            let allow: Vec<&str> = Method::ALL.iter().filter(|m| has(m)).map(|m| m.as_str()).collect();
            return Found::WrongMethod { allow: allow.join(", ") };
        };
        let mut params = Vec::new();
        for (at, piece) in route.pieces.iter().enumerate() {
            match piece {
                Piece::Word(_) => {}
                Piece::One(name) => params.push((name.clone(), parts[at].to_string())),
                Piece::Rest(name) => params.push((name.clone(), parts[at..].join("/"))),
            }
        }
        Found::Match { value: &route.value, params }
    }
}

/// Whether the pieces of a pattern match the parts of a path.
fn fits(pieces: &[Piece], parts: &[&str]) -> bool {
    for (at, piece) in pieces.iter().enumerate() {
        match (piece, parts.get(at)) {
            (Piece::Word(word), Some(part)) if word == part => {}
            (Piece::One(_), Some(part)) if !part.is_empty() => {}
            // The rest is all that is left, and it is not empty: one part that is not empty, or more than one part
            (Piece::Rest(_), Some(part)) => return !part.is_empty() || parts.len() > at + 1,
            _ => return false,
        }
    }
    pieces.len() == parts.len()
}
