//! What a signature cannot say about its types, such as "these can be put in order". Checked when every type is known.
use crate::Cx;
use std::sync::Arc;
use tanda_core::Type;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Want {
    /// Int or Float
    Number,
    /// What `+=` works on: Int, Float, Str, Bytes or a list
    Adds,
    Ordered,
    Key,
    /// Compared with `==`
    Same,
    /// Shown as text
    Show,
    /// JSON can hold it
    Data,
    /// Read from JSON, YAML or TOML
    Read,
    /// A row to write as CSV
    Row,
    /// A row to read from CSV
    ReadRow,
    /// A field of such a row
    Cell,
    /// Shown with this after `:` in an f-string. Only asked of a type parameter: the other types are looked at by themselves.
    Format(Arc<str>),
}

/// What type parameters have to fulfil, by their names
pub type Letters = Vec<(Want, Arc<str>)>;

impl Want {
    /// `an order for T`, and `Enemy has none`
    pub fn words(&self, letter: &str, ty: &Type) -> (String, String) {
        match self {
            Want::Number | Want::Adds => (format!("a number for {letter}"), format!("{ty} is none")),
            Want::Ordered => (format!("an order for {letter}"), format!("{ty} has none")),
            Want::Key => (format!("a key of a map for {letter}"), format!("{ty} cannot be one")),
            Want::Same => (format!("a {letter} that can be compared"), format!("{ty} cannot: functions are never equal")),
            Want::Show => (format!("a {letter} that can be shown as text"), format!("{ty} cannot")),
            Want::Data => (format!("a {letter} that fits in JSON"), format!("{ty} does not")),
            Want::Read => (format!("a {letter} that can be read from text"), format!("{ty} cannot")),
            Want::Row | Want::ReadRow => (format!("a row of CSV for {letter}"), format!("{ty} is none")),
            Want::Cell => (format!("a field of CSV for {letter}"), format!("{ty} cannot be one")),
            Want::Format(spec) => {
                let why = tanda_std::check_format(spec, ty).err().map_or(String::new(), |e| e.msg);
                (format!("a {letter} that goes with {{:{spec}}}"), format!("{ty} does not: {why}"))
            }
        }
    }
}

impl Cx<'_> {
    /// At the end of a function: every type is as known as it will be.
    pub fn check_wants(&mut self) {
        for (want, ty, span) in std::mem::take(&mut self.f.wants) {
            let ty = self.full(&ty);
            if matches!(want, Want::Number | Want::Adds) {
                if let Type::Var(_) = ty {
                    self.unify(&ty, &Type::Int);
                    continue;
                }
            }
            let mut letters = vec![];
            let fine = want.holds(&ty, &mut letters);
            letters.into_iter().for_each(|(want, letter)| self.needs(want, letter, span));
            if fine {
                continue;
            }
            let (code, msg) = match want {
                Want::Number if crate::operators::is_own(&ty) => {
                    ("C023", format!("{ty} cannot be added up: only Int and Float can, use .fold(zero, |a, b| a + b) with an add of {ty}"))
                }
                Want::Number => ("C023", format!("{ty} cannot be added up: only Int and Float can, use .map(|x| ...) first")),
                Want::Adds if crate::operators::is_own(&ty) => {
                    ("C024", format!("that this is a {ty} is found out only later, and += needs it here: write it, as in |x: {ty}|"))
                }
                Want::Adds => ("C023", format!("+= does not work on {ty}")),
                Want::Ordered => {
                    let hint = match &ty {
                        Type::Json => ": take the value out, as in j.a.int() or j.a.str()",
                        Type::Record(_) => ": compare a field, as in .sort_by(|r| r.name)",
                        Type::Option(_) => ": take the value out with .or(...)",
                        _ => ": only Int, Float, Str, Bool, and tuples and lists of these have one",
                    };
                    ("C023", format!("{ty} has no order{hint}"))
                }
                Want::Key => ("C023", format!("{ty} cannot be a key of a map: keys are Bool, Int, Str or tuples of these")),
                Want::Same => ("C023", format!("{ty} cannot be compared: functions are never equal")),
                Want::Show => ("C023", format!("{ty} cannot be shown as text")),
                Want::Data => {
                    let hint =
                        if has(&ty, &mut |t| *t == Type::Bytes) { ": turn the bytes into text with .text() or .base64()" } else { "" };
                    ("C023", format!("{ty} does not fit in JSON{hint}"))
                }
                Want::Read => {
                    ("C023", format!("{ty} cannot be read from text: use Str for bytes, [Int] for a range, and no Ptr or functions"))
                }
                Want::Row => ("C023", format!("a row of CSV is a record with simple fields or a map from Str, found {ty}")),
                Want::ReadRow => ("C023", format!("a row of CSV is read as a record with simple fields or as {{Str: Str}}, not as {ty}")),
                Want::Cell | Want::Format(_) => ("C023", format!("{ty} does not fit here")),
            };
            // The same type is often written in several places.
            if !self.errors.iter().any(|d| d.msg == msg) {
                self.error(code, span, msg);
            }
        }
    }
}

/// Whether no part of the type is one of these. The parts that are type parameters are asked for `want`.
fn free(want: &Want, ty: &Type, test: &dyn Fn(&Type) -> bool, letters: &mut Letters) -> bool {
    !has(ty, &mut |t| {
        if let Type::Letter(letter) = t {
            letters.push((want.clone(), letter.clone()));
        }
        test(t)
    })
}

fn has(ty: &Type, test: &mut dyn FnMut(&Type) -> bool) -> bool {
    test(ty)
        || match ty {
            Type::List(t) | Type::Option(t) => has(t, test),
            Type::Map(a, b) | Type::Result(a, b) => has(a, test) || has(b, test),
            Type::Tuple(items) => items.iter().any(|t| has(t, test)),
            Type::Record(s) => s.fields.iter().any(|(_, t)| has(t, test)),
            Type::Enum(e) => e.variants.iter().any(|(_, args)| args.iter().any(|t| has(t, test))),
            _ => false,
        }
}

fn simple(ty: &Type) -> bool {
    matches!(ty, Type::Int | Type::Float | Type::Str | Type::Bool | Type::Var(_) | Type::Never)
}

impl Want {
    /// `letters` gets what this asks of the type parameters in the type, which are taken to fulfil it.
    pub fn holds(&self, ty: &Type, letters: &mut Letters) -> bool {
        match (self, ty) {
            (_, Type::Var(_) | Type::Never) => return true,
            (_, Type::Letter(letter)) => {
                // `+` on a type parameter is for numbers.
                let want = if *self == Want::Adds { Want::Number } else { self.clone() };
                letters.push((want, letter.clone()));
                return true;
            }
            _ => {}
        }
        match self {
            Want::Number => matches!(ty, Type::Int | Type::Float),
            Want::Adds => matches!(ty, Type::Int | Type::Float | Type::Str | Type::Bytes | Type::List(_)),
            Want::Ordered => match ty {
                Type::List(t) => self.holds(t, letters),
                Type::Tuple(items) => items.iter().all(|t| self.holds(t, letters)),
                _ => simple(ty),
            },
            Want::Key => match ty {
                Type::Tuple(items) => items.iter().all(|t| self.holds(t, letters)),
                _ => matches!(ty, Type::Int | Type::Str | Type::Bool),
            },
            Want::Same | Want::Show => free(self, ty, &|t| matches!(t, Type::Fn(..)), letters),
            Want::Data => free(self, ty, &|t| matches!(t, Type::Fn(..) | Type::Bytes | Type::Ptr), letters),
            Want::Read => free(self, ty, &|t| matches!(t, Type::Fn(..) | Type::Bytes | Type::Range | Type::Ptr), letters),
            Want::Row | Want::ReadRow => match ty {
                Type::Record(s) => s.fields.iter().all(|(_, t)| Want::Cell.holds(t, letters)),
                Type::Map(k, v) => **k == Type::Str && Want::Cell.holds(v, letters),
                _ => *self == Want::ReadRow && *ty == Type::Json,
            },
            Want::Cell => match ty {
                // An empty field is None, and Some(None) would be one too.
                Type::Option(t) => !matches!(**t, Type::Option(_) | Type::Letter(_)) && self.holds(t, letters),
                Type::Enum(e) => e.variants.iter().all(|(_, args)| args.is_empty()),
                _ => *ty == Type::Json || simple(ty),
            },
            Want::Format(spec) => tanda_std::check_format(spec, ty).is_ok(),
        }
    }
}
