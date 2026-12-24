//! The structs and enums of a program: what is in them, and whether a value of each can exist.
use crate::Cx;
use std::sync::Arc;
use tanda_core::ast::{self, Name, TypeExpr};
use tanda_core::types::{owns, Def, EnumType, Own, Shape, Types};
use tanda_core::{Span, Type};

impl<'a> Cx<'a> {
    /// Their names are known from here on, so that they can name each other in any order. Structs come first.
    pub fn own_names(&mut self, p: &'a ast::Program) {
        let names = p.structs.iter().map(|s| &s.name).chain(p.enums.iter().map(|e| &e.name));
        for (id, name) in names.enumerate() {
            self.types.insert(&name.text, Own { id: id as u32, name: Arc::from(&*name.text) });
        }
    }

    pub fn own_types(&mut self, p: &'a ast::Program) {
        let mut defs = Vec::with_capacity(p.structs.len() + p.enums.len());
        for decl in &p.structs {
            self.once(decl.fields.iter().map(|(field, _)| field), &decl.name.text);
            let fields = decl.fields.iter().map(|(field, ty)| (Arc::from(&*field.text), self.type_of(ty, false))).collect();
            defs.push(Def::Struct(Arc::new(Shape { name: Some(Arc::from(&*decl.name.text)), fields })));
        }
        for decl in &p.enums {
            self.once(decl.variants.iter().map(|(variant, _)| variant), &decl.name.text);
            let args = |cx: &mut Self, args: &[TypeExpr]| args.iter().map(|t| cx.type_of(t, false)).collect();
            let variants = decl.variants.iter().map(|(variant, types)| (Arc::from(&*variant.text), args(self, types))).collect();
            defs.push(Def::Enum(Arc::new(EnumType { name: Arc::from(&*decl.name.text), variants })));
        }
        self.defs = Types::new(defs);
        self.endless(p);
    }

    fn once<'n>(&mut self, names: impl Iterator<Item = &'n Name>, of: &str) {
        let mut seen = std::collections::HashSet::new();
        for name in names {
            if !seen.insert(&*name.text) {
                self.error("C011", name.span, format!("{} is there twice in {of}", name.text));
            }
        }
    }

    /// A list, a map and an Option can be empty, so a type may contain itself through them. What is left is a type whose first value
    /// needs another one before it. `made` has the types that can be made, found by going on until nothing new comes.
    fn endless(&mut self, p: &ast::Program) {
        let defs = std::mem::take(&mut self.defs);
        let all = defs.all();
        let mut users: Vec<Vec<usize>> = vec![vec![]; all.len()];
        for (id, def) in all.iter().enumerate() {
            def.parts().for_each(|ty| owns(ty, &mut |own| users[own.id as usize].push(id)));
        }
        let mut made = vec![false; all.len()];
        let mut look: Vec<usize> = (0..all.len()).rev().collect();
        let mut from = 0;
        loop {
            while let Some(id) = look.pop() {
                if !made[id] && blocker(&all[id], &made).is_none() {
                    made[id] = true;
                    look.extend(&users[id]);
                }
            }
            while from < all.len() && made[from] {
                from += 1;
            }
            if from == all.len() || self.errors.len() >= crate::MOST {
                break;
            }
            // Every type that cannot be made waits for another one, so this path comes to a circle. One message is enough for it.
            let (mut path, mut at) = (vec![], from);
            let circle = loop {
                if let Some(first) = path.iter().position(|id| *id == at) {
                    break &path[first..];
                }
                path.push(at);
                at = blocker(&all[at], &made).map_or(at, |(_, _, next)| next);
            };
            let id = circle.iter().copied().min().unwrap_or(from);
            if let Some((case, part, next)) = blocker(&all[id], &made) {
                self.no_value(p, id, (case, part), (next != id).then_some(next));
            }
            made[id] = true;
            look.extend(&users[id]);
        }
        self.defs = defs;
    }

    /// `through`: the next type of the circle, when it is another one
    fn no_value(&mut self, p: &ast::Program, id: usize, (case, part): (usize, usize), through: Option<usize>) {
        let name = |id: usize| p.structs.get(id).map_or_else(|| &p.enums[id - p.structs.len()].name.text, |s| &s.name.text);
        let around = through.map_or(String::new(), |next| format!(" through {}", name(next)));
        let (of, next) = (name(id), name(through.unwrap_or(id)));
        let (span, msg): (Span, String) = match p.structs.get(id) {
            Some(decl) => {
                let msg = format!("{of} contains itself{around}, so no value of it can be made: write Option<{next}> or [{next}]");
                (decl.fields[part].1.span, msg)
            }
            None => {
                let msg = format!("every case of {of} contains {of} again{around}, so no value of it can be made: add a case without it");
                (p.enums[id - p.structs.len()].variants[case].1[part].span, msg)
            }
        };
        self.error("C023", span, msg);
    }
}

/// Why no value of this type can be made yet: the case and the place of the first part that has none, and the type that it waits for.
fn blocker(def: &Def, made: &[bool]) -> Option<(usize, usize, usize)> {
    match def {
        Def::Struct(shape) => shape.fields.iter().enumerate().find_map(|(i, (_, ty))| Some((0, i, waits(ty, made)?))),
        Def::Enum(of) => {
            let mut first = None;
            for (case, (_, args)) in of.variants.iter().enumerate() {
                let found = args.iter().enumerate().find_map(|(i, ty)| Some((case, i, waits(ty, made)?)));
                first = first.or(Some(found?));
            }
            first
        }
    }
}

fn waits(ty: &Type, made: &[bool]) -> Option<usize> {
    match ty {
        Type::Own(own) => (!made[own.id as usize]).then_some(own.id as usize),
        Type::Tuple(items) => items.iter().find_map(|t| waits(t, made)),
        Type::Record(shape) => shape.fields.iter().find_map(|(_, t)| waits(t, made)),
        Type::Result(t, e) => waits(t, made).filter(|_| waits(e, made).is_some()),
        _ => None,
    }
}
