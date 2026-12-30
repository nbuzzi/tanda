//! What a signature cannot say about its types, such as "these can be put in order". Checked when every type is known.
use crate::generics::own_holds;
use crate::Cx;
use tanda_core::types::Guard;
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
    /// Leaves the program as data: what it ends in, and the body of `http_json`. Only private fields keep a type from that.
    Told,
    /// What `shared` keeps. A function in it could hold the place that it is in, and the memory would never be free again.
    Kept,
    /// Read from JSON, YAML or TOML
    Read,
    /// What goes over the network: Str or Bytes
    Sent,
    /// A row to write as CSV
    Row,
    /// A row to read from CSV
    ReadRow,
    /// Its fields fit into a form
    Fields,
    /// The parameters of a statement of SQL
    Params,
    /// The same, or a list of them
    ManyParams,
    /// A row of a database
    DbRow,
    /// The results of several statements
    DbRows,
    /// Stands between the tags of a view
    Content,
    /// Stands beside other text in an attribute
    Inline,
    /// Is an attribute, or decides that it is not there
    Attribute,
}

impl Cx<'_> {
    /// At the end of a function: every type is as known as it will be.
    pub fn check_wants(&mut self) {
        let found = std::cell::RefCell::new(vec![]);
        for (want, ty, span) in std::mem::take(&mut self.f.wants) {
            let ty = self.full(&ty);
            if let (Want::Same | Want::Show | Want::Told, Some(index), true) = (want, self.index, ty.is_generic()) {
                let plain = self.plain.entry(index).or_default();
                ty.any(&|t| {
                    if let Type::Own(own) = t {
                        found.borrow_mut().push((own.name.clone(), want));
                    }
                    false
                });
                for one in found.take() {
                    if !plain.contains(&one) {
                        plain.push(one);
                    }
                }
            }
            if matches!(want, Want::Number | Want::Adds) {
                if let Type::Var(_) = ty {
                    self.unify(&ty, &Type::Int);
                    continue;
                }
            }
            if holds(want, &ty) {
                continue;
            }
            let (code, msg) = match want {
                _ if class_in(want, &ty).is_some() => {
                    let (class, private) = class_in(want, &ty).unwrap_or_default();
                    let msg = match private {
                        true if want == Want::Show => {
                            format!(
                                "{class} has private fields, so it is not shown as text: write a method that gives the text, and show that"
                            )
                        }
                        true => not_written(&class),
                        false => {
                            format!("{class} is a class, which only its constructor makes: read a struct, and make the {class} from it")
                        }
                    };
                    ("C023", msg)
                }
                Want::Number => ("C023", format!("{ty} cannot be added up: only Int and Float can, use .map(|x| ...) first")),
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
                // Only a class with private fields is refused here, which is said above.
                Want::Told => continue,
                Want::Show => ("C023", format!("{ty} cannot be shown as text")),
                Want::Data => {
                    let hint = if has(&ty, &|t| *t == Type::Bytes) { ": turn the bytes into text with .text() or .base64()" } else { "" };
                    ("C023", format!("{ty} does not fit in JSON{hint}"))
                }
                Want::Kept => {
                    let what = if has(&ty, &|t| matches!(t, Type::Shared(_))) { "another Shared" } else { "a function" };
                    ("C023", format!("{ty} cannot be shared, because there is {what} in it: only data can"))
                }
                Want::Read if has(&ty, &|t| matches!(t, Type::Open(_) | Type::Shared(_))) => {
                    ("C023", format!("{ty} cannot be read from text: only a builtin opens something"))
                }
                Want::Read if has(&ty, &is_node) => ("C023", format!("{ty} cannot be read from text: markup is only made by a program")),
                Want::Read if has(&ty, &|t| matches!(t, Type::Enum(e) if e.interface)) => {
                    ("C023", format!("{ty} cannot be read from text: nothing says there which type stands for the interface"))
                }
                Want::Read => {
                    ("C023", format!("{ty} cannot be read from text: use Str for bytes, [Int] for a range, and no Ptr or functions"))
                }
                Want::Sent => {
                    let hint = match &ty {
                        t if holds(Want::Data, t) => ": make a text of it, as in .to_json() or str(...)",
                        _ => "",
                    };
                    ("C023", format!("{ty} cannot be sent, only Str and Bytes can{hint}"))
                }
                Want::Row => ("C023", format!("a row of CSV is a record with simple fields or a map from Str, found {ty}")),
                Want::Fields => {
                    ("C023", format!("a form has a text for each field, so it is made from a record with simple fields, not from {ty}"))
                }
                Want::Params | Want::ManyParams => (
                    "C023",
                    format!(
                        "{ty} cannot be the parameters of SQL: they are a record such as {{id: 7}}, a map from Str, or one simple value"
                    ),
                ),
                Want::DbRow => {
                    ("C023", format!("a row of a database is a struct, a tuple or one value, and its fields are data, and not {ty}"))
                }
                Want::DbRows => (
                    "C023",
                    format!("this gives a tuple with a list or an Option for each statement, as in ([User], Option<Order>), and not {ty}"),
                ),
                Want::Content | Want::Inline | Want::Attribute => {
                    let hint = match &ty {
                        Type::Bool => ": use @if, or str(...) for the word",
                        Type::Json => ": take the value out, as in j.a.str() or j.a.int()",
                        Type::Enum(_) => ": say with @match what each case shows",
                        Type::List(_) | Type::Map(..) | Type::Range => ": go through it with @for",
                        t if is_node(t) => ": markup stands between tags",
                        Type::Record(_) => ": show its fields",
                        Type::Option(_) => ": use @if let Some(x) = ...",
                        _ => "",
                    };
                    let place = if want == Want::Content { "in a page" } else { "in an attribute" };
                    ("C023", format!("{ty} cannot be shown {place}{hint}"))
                }
                Want::ReadRow => ("C023", format!("a row of CSV is read as a record with simple fields or as {{Str: Str}}, not as {ty}")),
            };
            // The same type is often written in several places.
            if ty.is_generic() {
                if let Some(diag) = self.lacks(want, &ty, span) {
                    if !self.errors.iter().any(|d| d.msg == diag.msg) {
                        self.errors.push(diag);
                    }
                    continue;
                }
            }
            if !self.errors.iter().any(|d| d.msg == msg) {
                self.error(code, span, msg);
            }
        }
        self.check_asked();
        self.check_faces();
    }
}

fn not_written(class: &str) -> String {
    format!("{class} has private fields, so it is not written as data: write a method that gives back what others may see")
}

/// What to say when a value of this type would be written out with the private fields of a class in it
pub(crate) fn told(ty: &Type) -> Option<String> {
    class_in(Want::Told, ty).map(|(class, _)| not_written(&class))
}

/// The class in `ty` that keeps it from being read or written as data, and whether its private fields are why
fn class_in(want: Want, ty: &Type) -> Option<(String, bool)> {
    let least = match want {
        Want::Read | Want::ReadRow | Want::DbRow | Want::DbRows | Want::Fields => Guard::Class,
        Want::Data | Want::Told | Want::Row | Want::Params | Want::ManyParams | Want::Show => Guard::Hidden,
        _ => return None,
    };
    let found = std::cell::RefCell::new(None);
    has(ty, &|t| match t {
        Type::Record(s) if s.guard == Guard::Hidden || s.guard == Guard::Class && least == Guard::Class => {
            *found.borrow_mut() = Some((s.name.as_deref().unwrap_or("").to_string(), s.guard == Guard::Hidden && least == Guard::Hidden));
            true
        }
        _ => false,
    });
    found.into_inner()
}

fn has(ty: &Type, test: &dyn Fn(&Type) -> bool) -> bool {
    test(ty)
        || match ty {
            Type::List(t) | Type::Option(t) | Type::Shared(t) => has(t, test),
            Type::Map(a, b) | Type::Result(a, b) => has(a, test) || has(b, test),
            Type::Tuple(items) => items.iter().any(|t| has(t, test)),
            Type::Record(s) => s.fields.iter().any(|(_, t)| has(t, test)),
            Type::Enum(e) => e.variants.iter().any(|(_, args)| args.iter().any(|t| has(t, test))),
            _ => false,
        }
}

/// Markup of a page. Its text is sent as it stands, so it is never read from what comes from outside.
fn is_node(ty: &Type) -> bool {
    matches!(ty, Type::Record(shape) if shape.name.as_deref() == Some("HtmlNode"))
}

fn simple(ty: &Type) -> bool {
    matches!(ty, Type::Int | Type::Float | Type::Str | Type::Bool | Type::Var(_) | Type::Never)
}

pub(crate) fn holds(want: Want, ty: &Type) -> bool {
    if matches!(ty, Type::Var(_) | Type::Never) {
        return true;
    }
    if let Type::Own(own) = ty {
        return own_holds(want, own);
    }
    if class_in(want, ty).is_some() {
        return false;
    }
    let own = |t: &Type, want| matches!(t, Type::Own(own) if !own_holds(want, own));
    let no_function = |ty| !has(ty, &|t| matches!(t, Type::Fn(..)));
    match want {
        Want::Number => matches!(ty, Type::Int | Type::Float),
        Want::Adds => matches!(ty, Type::Int | Type::Float | Type::Str | Type::Bytes | Type::List(_)),
        Want::Ordered => match ty {
            Type::List(t) => holds(want, t),
            Type::Tuple(items) => items.iter().all(|t| holds(want, t)),
            _ => simple(ty),
        },
        Want::Key => match ty {
            Type::Tuple(items) => items.iter().all(|t| holds(want, t)),
            _ => matches!(ty, Type::Int | Type::Str | Type::Bool),
        },
        Want::Told => true,
        Want::Same | Want::Show => no_function(ty),
        Want::Kept => !has(ty, &|t| matches!(t, Type::Fn(..) | Type::Shared(_)) || own(t, want)),
        Want::Data => !has(ty, &|t| matches!(t, Type::Fn(..) | Type::Bytes | Type::Ptr | Type::Open(_) | Type::Shared(_)) || own(t, want)),
        Want::Read => !has(ty, &|t| {
            matches!(t, Type::Fn(..) | Type::Bytes | Type::Range | Type::Ptr | Type::Open(_) | Type::Shared(_))
                || is_node(t)
                || own(t, want)
                || matches!(t, Type::Enum(e) if e.interface)
        }),
        Want::Fields => matches!(ty, Type::Record(s) if s.fields.iter().all(|(_, t)| cell(t))),
        Want::Content => match ty {
            Type::Option(t) => !matches!(**t, Type::Option(_)) && holds(want, t),
            Type::List(t) => is_node(t),
            _ => is_node(ty) || holds(Want::Inline, ty),
        },
        Want::Inline => match ty {
            Type::Option(t) => !matches!(**t, Type::Option(_)) && holds(want, t),
            _ => matches!(ty, Type::Str | Type::Int | Type::Float),
        },
        Want::Attribute => match ty {
            Type::Option(t) => !matches!(**t, Type::Option(_)) && holds(want, t),
            Type::List(t) => **t == Type::Str,
            _ => *ty == Type::Bool || holds(Want::Inline, ty),
        },
        Want::Sent => matches!(ty, Type::Str | Type::Bytes),
        Want::Row => match ty {
            Type::Record(s) => s.fields.iter().all(|(_, t)| cell(t)),
            Type::Map(k, v) => **k == Type::Str && cell(v),
            _ => false,
        },
        Want::Params => match ty {
            Type::Unit => true,
            Type::Record(s) => s.fields.iter().all(|(_, t)| column(t)),
            Type::Map(k, v) => **k == Type::Str && column(v),
            _ => column(ty) && *ty != Type::Json,
        },
        Want::ManyParams => match ty {
            Type::List(t) if matches!(**t, Type::Record(_) | Type::Map(..)) => holds(Want::Params, t),
            _ => holds(Want::Params, ty),
        },
        Want::DbRow => match ty {
            Type::Record(s) => s.fields.iter().all(|(_, t)| column(t)),
            Type::Tuple(items) => items.iter().all(column),
            _ => column(ty),
        },
        Want::DbRows => match ty {
            Type::Tuple(items) => items.iter().all(|t| match t {
                Type::List(t) | Type::Option(t) => holds(Want::DbRow, t),
                Type::Var(_) => true,
                _ => false,
            }),
            _ => false,
        },
        Want::ReadRow => match ty {
            Type::Record(s) => s.fields.iter().all(|(_, t)| cell(t)),
            Type::Map(k, v) => **k == Type::Str && cell(v),
            _ => *ty == Type::Json,
        },
    }
}

fn cell(ty: &Type) -> bool {
    match ty {
        Type::Option(t) => cell(t) && !matches!(**t, Type::Option(_)),
        Type::Enum(e) => e.variants.iter().all(|(_, args)| args.is_empty()),
        Type::Own(_) => crate::generics::is_number(ty),
        _ => *ty == Type::Json || simple(ty),
    }
}

/// What a column of a database can hold: one simple value, or data as JSON.
fn column(ty: &Type) -> bool {
    match ty {
        Type::Option(t) => column(t) && !matches!(**t, Type::Option(_)),
        Type::Bytes => true,
        Type::Unit => false,
        _ => holds(Want::Read, ty),
    }
}
