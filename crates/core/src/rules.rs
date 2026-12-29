//! What the annotations before the fields of a struct ask of its values: `struct Signup { @min(1) @max(8) seats: Int }`.
use std::fmt;
use std::sync::Arc;

/// All rules of one struct
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    /// The name of the struct
    pub of: Arc<str>,
    /// Only the fields that have some, in the order in which they are written
    pub fields: Vec<(Arc<str>, Vec<Rule>)>,
    /// The functions of `@check`, which look at the whole value: `fn(T) -> {Str: Str}`
    pub checks: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub asks: Demand,
    /// What to say in the place of the usual words: `@min(1, "Who comes?")`
    pub says: Option<Arc<str>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Demand {
    /// The value of a number, or how many characters or items there are
    Min(Number),
    Max(Number),
    Pattern(Arc<str>),
    /// Something other than spaces
    Filled,
    Email,
    Url,
}

/// The names of these annotations
pub const NAMES: &[&str] = &["min", "max", "pattern", "filled", "email", "url"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Int(i64),
    Float(f64),
}

impl Number {
    pub fn read(text: &str) -> Option<Number> {
        let float = || text.parse().ok().filter(|n: &f64| n.is_finite()).map(Number::Float);
        text.parse().ok().map(Number::Int).or_else(float)
    }

    pub fn float(self) -> f64 {
        match self {
            Number::Int(n) => n as f64,
            Number::Float(n) => n,
        }
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Number::Int(n) => write!(f, "{n}"),
            Number::Float(n) => write!(f, "{n}"),
        }
    }
}
