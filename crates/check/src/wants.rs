//! What a signature cannot say about its types, such as "these can be put in order". Checked when every type is known.
use crate::Cx;
use std::collections::HashSet;
use tanda_core::types::{Own, Types};
use tanda_core::Type;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
            if holds(want, &ty, &self.defs) {
                continue;
            }
            let (code, msg) = match want {
                Want::Number => ("C023", format!("{ty} cannot be added up: only Int and Float can, use .map(|x| ...) first")),
                Want::Adds => ("C023", format!("+= does not work on {ty}")),
                Want::Ordered => {
                    let hint = match &self.shallow(&ty) {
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
                    let hint = if has(&ty, &self.defs, &|t| *t == Type::Bytes) {
                        ": turn the bytes into text with .text() or .base64()"
                    } else {
                        ""
                    };
                    ("C023", format!("{ty} does not fit in JSON{hint}"))
                }
                Want::Read => {
                    ("C023", format!("{ty} cannot be read from text: use Str for bytes, [Int] for a range, and no Ptr or functions"))
                }
                Want::Row => ("C023", format!("a row of CSV is a record with simple fields or a map from Str, found {ty}")),
                Want::ReadRow => ("C023", format!("a row of CSV is read as a record with simple fields or as {{Str: Str}}, not as {ty}")),
            };
            // The same type is often written in several places.
            if !self.errors.iter().any(|d| d.msg == msg) {
                self.error(code, span, msg);
            }
        }
    }
}

/// Is there such a type anywhere in it? Structs and enums may lead back to themselves, and each is looked at once.
fn has(ty: &Type, defs: &Types, test: &dyn Fn(&Type) -> bool) -> bool {
    fn go<'a>(ty: &'a Type, own: &mut Vec<&'a Own>, test: &dyn Fn(&Type) -> bool) -> bool {
        test(ty)
            || match ty {
                Type::List(t) | Type::Option(t) => go(t, own, test),
                Type::Map(a, b) | Type::Result(a, b) => go(a, own, test) || go(b, own, test),
                Type::Tuple(items) => items.iter().any(|t| go(t, own, test)),
                Type::Record(s) => s.fields.iter().any(|(_, t)| go(t, own, test)),
                Type::Enum(e) => e.variants.iter().any(|(_, args)| args.iter().any(|t| go(t, own, test))),
                Type::Own(name) => {
                    own.push(name);
                    false
                }
                _ => false,
            }
    }
    let (mut own, mut seen) = (vec![], HashSet::new());
    if go(ty, &mut own, test) {
        return true;
    }
    while let Some(next) = own.pop() {
        if seen.insert(next.id) && defs.get(next).parts().any(|t| go(t, &mut own, test)) {
            return true;
        }
    }
    false
}

fn simple(ty: &Type) -> bool {
    matches!(ty, Type::Int | Type::Float | Type::Str | Type::Bool | Type::Var(_) | Type::Never)
}

fn holds(want: Want, ty: &Type, defs: &Types) -> bool {
    let ty = &defs.open(ty);
    if matches!(ty, Type::Var(_) | Type::Never) {
        return true;
    }
    let no_function = |ty| !has(ty, defs, &|t| matches!(t, Type::Fn(..)));
    match want {
        Want::Number => matches!(ty, Type::Int | Type::Float),
        Want::Adds => matches!(ty, Type::Int | Type::Float | Type::Str | Type::Bytes | Type::List(_)),
        Want::Ordered => match ty {
            Type::List(t) => holds(want, t, defs),
            Type::Tuple(items) => items.iter().all(|t| holds(want, t, defs)),
            _ => simple(ty),
        },
        Want::Key => match ty {
            Type::Tuple(items) => items.iter().all(|t| holds(want, t, defs)),
            _ => matches!(ty, Type::Int | Type::Str | Type::Bool),
        },
        Want::Same | Want::Show => no_function(ty),
        Want::Data => !has(ty, defs, &|t| matches!(t, Type::Fn(..) | Type::Bytes | Type::Ptr)),
        Want::Read => !has(ty, defs, &|t| matches!(t, Type::Fn(..) | Type::Bytes | Type::Range | Type::Ptr)),
        Want::Row => match ty {
            Type::Record(s) => s.fields.iter().all(|(_, t)| cell(t, defs)),
            Type::Map(k, v) => **k == Type::Str && cell(v, defs),
            _ => false,
        },
        Want::ReadRow => match ty {
            Type::Record(s) => s.fields.iter().all(|(_, t)| cell(t, defs)),
            Type::Map(k, v) => **k == Type::Str && cell(v, defs),
            _ => *ty == Type::Json,
        },
    }
}

fn cell(ty: &Type, defs: &Types) -> bool {
    let ty = &defs.open(ty);
    match ty {
        Type::Option(t) => cell(t, defs) && !matches!(**t, Type::Option(_)),
        Type::Enum(e) => e.variants.iter().all(|(_, args)| args.is_empty()),
        _ => *ty == Type::Json || simple(ty),
    }
}
