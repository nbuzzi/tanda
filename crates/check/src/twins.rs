//! A type of the program may have the name of one that builtins give, such as `Input`, and goes first. Where the two meet, a message has to
//! say which one is which. All of this is only for a program that has an error.
use crate::calls::{dotted, prefix};
use crate::{typing, Cx, Named};
use tanda_core::{Span, Type};

struct Twin {
    name: String,
    /// Is it the one that builtins give, or the one of the program?
    of_builtins: bool,
}

impl Cx<'_> {
    /// None when there is only one type with this name.
    fn twin(&self, ty: &Type) -> Option<Twin> {
        let name = match ty {
            Type::Open(kind) => kind.name(),
            Type::Record(shape) => shape.name.as_deref()?,
            Type::Enum(of) => &of.name,
            _ => return None,
        };
        let of_builtins = self.types.contains_key(name).then(|| of_builtins(name)).flatten()? == *ty;
        Some(Twin { name: name.to_string(), of_builtins })
    }

    /// The twins that a type names. What is inside of a named one is not looked at.
    fn twins(&self, ty: &Type, out: &mut Vec<Twin>) {
        match ty {
            Type::List(t) | Type::Option(t) => self.twins(t, out),
            Type::Map(a, b) | Type::Result(a, b) => [a, b].iter().for_each(|t| self.twins(t, out)),
            Type::Tuple(items) => items.iter().for_each(|t| self.twins(t, out)),
            Type::Record(shape) if shape.name.is_none() => shape.fields.iter().for_each(|(_, t)| self.twins(t, out)),
            Type::Fn(params, result) => params.iter().chain([&**result]).for_each(|t| self.twins(t, out)),
            _ => out.extend(self.twin(ty)),
        }
    }

    /// Why `have` does not fit, when it has a type of the builtins where `want` has the one of the program, or the other way round.
    pub fn twins_meet(&self, have: &Type, want: &Type, at: Span) -> Option<String> {
        let (mut has, mut wants) = (vec![], vec![]);
        self.twins(have, &mut has);
        self.twins(want, &mut wants);
        let found = has.iter().find(|a| wants.iter().any(|b| a.name == b.name && a.of_builtins != b.of_builtins))?;
        Some(self.which(found, at))
    }

    /// Why this type has no such field or method, when the other type of the same name has it.
    pub fn twin_has(&self, ty: &Type, word: &str, at: Span) -> Option<String> {
        let twin = self.twin(ty)?;
        let other = match (twin.of_builtins, self.types.get(&*twin.name)) {
            (true, Some(Named::Done(own))) => own.clone(),
            (true, _) => return None,
            (false, _) => of_builtins(&twin.name)?,
        };
        let field = matches!(&other, Type::Record(shape) if shape.index(word).is_some());
        let method = || dotted(prefix(&other), word).is_some();
        (field || method()).then(|| self.which(&twin, at))
    }

    fn which(&self, twin: &Twin, at: Span) -> String {
        let (name, place) = (&twin.name, self.place_of_type(&twin.name, at));
        match twin.of_builtins {
            true => format!("this {name} comes from a builtin, and the program has its own type {name}{place}"),
            false => format!("this {name} is the program's own type{place}, and not the one of the builtins"),
        }
    }

    /// ` in line 3 of lib/a.tanda`, without the file when it is the one of the error
    fn place_of_type(&self, name: &str, at: Span) -> String {
        let Some(p) = self.program else { return String::new() };
        let mut names = p.structs.iter().map(|s| &s.name).chain(p.enums.iter().map(|e| &e.name));
        let Some(found) = names.find(|n| n.text == name) else { return String::new() };
        let line = self.files.place(found.span).0;
        match self.files.other(found.span) {
            _ if self.files.same_file(found.span, at) => format!(" in line {line}"),
            Some(file) => format!(" in line {line} of {file}"),
            None => format!(" in line {line} of the main file"),
        }
    }
}

fn of_builtins(name: &str) -> Option<Type> {
    typing::plain_type(name).or_else(|| tanda_core::types::record(name))
}
