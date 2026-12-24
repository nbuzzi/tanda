//! A value as its components, as `crates/layout` lays them out.
use crate::Lower;
use std::sync::Arc;
use tanda_core::value::{Key, Map};
use tanda_core::{Type, Value};
use tanda_ir::{BlockKind, Cmp, Kind, Mem, One, Op, Val, HEAD};
use tanda_layout::{Form, Part, What};

impl<'e> Lower<'e> {
    pub fn id(&mut self, ty: &Type) -> u32 {
        self.tables.types.id(ty)
    }

    /// The kinds of the components of a type
    pub fn kinds(&mut self, ty: &Type) -> Vec<Kind> {
        let id = self.id(ty);
        self.tables.types.parts(id).iter().map(|p| p.mem.kind()).collect()
    }

    pub fn type_of(&self, id: u32) -> Type {
        self.tables.types.list[id as usize].ty.clone()
    }

    fn form(&self, id: u32) -> Form {
        self.tables.types.list[id as usize].form.clone()
    }

    /// The block of a text, list, map, Json or box
    pub fn block_of(&mut self, id: u32) -> u32 {
        self.tables.types.list[id as usize].block.unwrap_or_else(|| {
            self.broken::<()>("a value without a block");
            0
        })
    }

    /// The layout of what a block has inside
    pub fn block_layout(&self, block: u32) -> u32 {
        match self.tables.types.blocks[block as usize] {
            BlockKind::List(l) | BlockKind::Box(l) | BlockKind::Func(l) => l,
            BlockKind::Text | BlockKind::Value | BlockKind::Map(..) => 0,
        }
    }

    /// One component from memory that begins `more` bytes after `from`
    pub fn load_part(&mut self, layout: u32, part: usize, from: Val, more: u32) -> Val {
        let part = self.tables.types.layouts[layout as usize].parts[part];
        self.b.load(part.mem, from, more + part.at)
    }

    pub fn store_part(&mut self, layout: u32, part: usize, to: Val, more: u32, v: Val) {
        let part = self.tables.types.layouts[layout as usize].parts[part];
        self.b.store(part.mem, to, more + part.at, v);
    }

    /// The layout of the box, when a value of this type is one
    pub fn boxed(&mut self, id: u32) -> Option<u32> {
        self.tables.types.list[id as usize].boxed.as_ref()?;
        let block = self.block_of(id);
        Some(self.block_layout(block))
    }

    /// So many of the components that the form speaks of, from one on. They still belong to who has the value.
    pub fn inside(&mut self, id: u32, vals: &[Val], from: usize, n: usize) -> Vec<Val> {
        match self.boxed(id) {
            Some(layout) => (from..from + n).map(|i| self.load_part(layout, i, vals[0], HEAD)).collect(),
            None => vals[from..from + n].to_vec(),
        }
    }

    /// The value with these components, which it takes.
    pub fn whole(&mut self, id: u32, inside: Vec<Val>) -> Vec<Val> {
        let Some(layout) = self.boxed(id) else { return inside };
        let block = self.block_of(id);
        let block = self.b.int(block as i64);
        let new = self.rt("block_new", vec![block], &[])[0];
        for (i, v) in inside.into_iter().enumerate() {
            self.store_part(layout, i, new, HEAD, v);
        }
        vec![new]
    }

    fn zeros(&mut self, parts: &[Part]) -> Vec<Val> {
        parts.iter().map(|p| self.b.zero(p.mem.kind())).collect()
    }

    /// A field of a record or tuple: where its components begin, how many it has, and its type
    pub fn field(&mut self, id: u32, i: usize) -> (usize, usize, u32) {
        let Form::Group(fields) = self.form(id) else {
            self.broken::<()>("a field of something without fields");
            return (0, 0, 0);
        };
        let from = fields[..i].iter().map(|f| self.tables.types.parts(*f).len()).sum();
        (from, self.tables.types.parts(fields[i]).len(), fields[i])
    }

    // Option, Result and enums

    /// Takes the components of its fields.
    pub fn variant(&mut self, id: u32, variant: u32, fields: Vec<Val>) -> Vec<Val> {
        let parts = self.tables.types.list[id as usize].inside().to_vec();
        match self.form(id) {
            Form::Plain { .. } if variant == 0 => self.zeros(&parts),
            Form::Plain { .. } => fields,
            Form::Tagged(variants) => {
                let mut all = vec![None; parts.len()];
                all[0] = Some(self.b.int(variant as i64));
                for (place, v) in variants[variant as usize].places.iter().zip(fields) {
                    all[*place as usize] = Some(v);
                }
                // What is not used is zero.
                let all = all.into_iter().zip(&parts).map(|(v, p)| v.unwrap_or_else(|| self.b.zero(p.mem.kind()))).collect();
                self.whole(id, all)
            }
            _ => {
                self.broken::<()>("a variant of something without variants");
                vec![]
            }
        }
    }

    pub fn is_variant(&mut self, id: u32, vals: &[Val], variant: u32) -> Val {
        if let Form::Plain { sign, .. } = self.form(id) {
            let null = self.b.zero(Kind::Ptr);
            return self.b.cmp(if variant == 0 { Cmp::Eq } else { Cmp::Ne }, vals[sign as usize], null);
        }
        let tag = self.inside(id, vals, 0, 1)[0];
        let want = self.b.int(variant as i64);
        self.b.cmp(Cmp::Eq, tag, want)
    }

    /// The type and the components of a field of a variant, which it has to be. They still belong to who has the value.
    pub fn payload(&mut self, id: u32, vals: &[Val], variant: u32, i: usize) -> (u32, Vec<Val>) {
        match self.form(id) {
            Form::Plain { inside, .. } => (inside, vals.to_vec()),
            Form::Tagged(variants) => {
                let variant = &variants[variant as usize];
                let from: usize = variant.fields[..i].iter().map(|f| self.tables.types.parts(*f).len()).sum();
                let n = self.tables.types.parts(variant.fields[i]).len();
                let places = &variant.places[from..from + n];
                (variant.fields[i], places.iter().map(|p| self.inside(id, vals, *p as usize, 1)[0]).collect())
            }
            _ => {
                self.broken::<()>("a variant of something without variants");
                (0, vec![])
            }
        }
    }

    // Constants

    pub fn constant(&mut self, value: &Value, ty: &Type) -> Vec<Val> {
        let id = self.id(ty);
        if self.boxed(id).is_none() {
            match (value, ty) {
                (_, Type::Unit) => return vec![],
                (Value::Bool(b), Type::Bool) => return vec![self.b.bool(*b)],
                (Value::Int(i), Type::Int) => return vec![self.b.int(*i)],
                (Value::Float(x), Type::Float) => return vec![self.b.one(Op::Float(x.to_bits()), Kind::Float)],
                (Value::Range(a, b), Type::Range) => return vec![self.b.int(*a), self.b.int(*b)],
                (Value::Str(text), Type::Str) => return vec![self.text(text)],
                (Value::List(items), Type::List(_)) if items.is_empty() => {
                    let room = self.b.int(0);
                    return vec![self.new_list(id, room)];
                }
                (Value::Tuple(items), Type::Tuple(types)) => {
                    return items.iter().zip(types).flat_map(|(v, ty)| self.constant(v, ty)).collect();
                }
                (Value::Record(r), Type::Record(shape)) => {
                    return r.fields.iter().zip(&shape.fields).flat_map(|(v, (_, ty))| self.constant(v, ty)).collect();
                }
                (Value::None, Type::Option(_)) => return self.variant(id, 0, vec![]),
                (Value::Some(v), Type::Option(ty)) => return self.constant_variant(id, 1, &[(v, ty)]),
                (Value::Ok(v), Type::Result(ty, _)) => return self.constant_variant(id, 0, &[(v, ty)]),
                (Value::Err(v), Type::Result(_, ty)) => return self.constant_variant(id, 1, &[(v, ty)]),
                (Value::Enum(e), Type::Enum(of)) => {
                    let types = &of.variants[e.variant as usize].1;
                    return self.constant_variant(id, e.variant, &e.args.iter().zip(types).collect::<Vec<_>>());
                }
                _ => {}
            }
        }
        self.tables.constants.push((value.clone(), id));
        let at = self.b.int(self.tables.constants.len() as i64 - 1);
        self.result_of(id, |me, kinds| me.rt("constant", vec![at], kinds))
    }

    fn constant_variant(&mut self, id: u32, variant: u32, fields: &[(&Value, &Type)]) -> Vec<Val> {
        let fields = fields.iter().flat_map(|(v, ty)| self.constant(v, ty)).collect();
        self.variant(id, variant, fields)
    }

    // To and from the runtime

    /// Floats go as their bits.
    pub fn words(&mut self, vals: &[Val]) -> Vec<Val> {
        let word = |v: &Val| if self.b.kind(*v) == Kind::Float { self.b.one(Op::One(One::Bits, *v), Kind::Int) } else { *v };
        vals.iter().map(word).collect()
    }

    /// The components of a value that comes at the end of what `call` gives, when it is told the kinds of them.
    pub fn result_of(&mut self, id: u32, call: impl FnOnce(&mut Self, &[Kind]) -> Vec<Val>) -> Vec<Val> {
        let parts = self.tables.types.parts(id).to_vec();
        let kinds: Vec<Kind> = parts.iter().map(|p| if p.mem == Mem::Float { Kind::Int } else { p.mem.kind() }).collect();
        let mut out = call(self, &kinds);
        let first = out.len() - parts.len();
        self.floats(&parts, &mut out[first..]);
        out.split_off(first)
    }

    fn floats(&mut self, parts: &[Part], vals: &mut [Val]) {
        for (v, part) in vals.iter_mut().zip(parts) {
            if part.mem == Mem::Float {
                *v = self.b.one(Op::One(One::Unbits, *v), Kind::Float);
            }
        }
    }

    /// Whether a value of this type has no reference in it, and equal values have equal components.
    pub fn flat(&mut self, id: u32) -> bool {
        self.tables.types.parts(id).iter().all(|p| p.mem != Mem::Ptr)
    }

    /// A constant that becomes Json, in that form, as `tanda_std::to_data` does it. None when it cannot be done here, or fails.
    pub fn data(value: &Value) -> Option<Value> {
        let all = |items: &[Value]| items.iter().map(Self::data).collect::<Option<Vec<_>>>().map(Value::list);
        let tagged = |name: &Arc<str>, v| Some(Value::Map(Arc::new(Map::from_iter([(Key(Value::Str(name.clone())), v)]))));
        Some(match value {
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_) => value.clone(),
            Value::Float(x) if x.is_finite() => value.clone(),
            Value::Unit | Value::None => Value::Null,
            Value::Some(v) => Self::data(v)?,
            Value::Ok(v) => tagged(&"Ok".into(), Self::data(v)?)?,
            Value::Err(v) => tagged(&"Err".into(), Self::data(v)?)?,
            Value::List(items) | Value::Tuple(items) => all(items)?,
            Value::Record(r) => {
                let pairs = r.names.iter().zip(&r.fields).map(|(n, v)| Some((Key(Value::Str(n.clone())), Self::data(v)?)));
                Value::Map(Arc::new(pairs.collect::<Option<_>>()?))
            }
            Value::Map(map) => {
                let pairs = map.iter().map(|(k, v)| match k.0 {
                    Value::Str(_) => Some((k.clone(), Self::data(v)?)),
                    _ => None,
                });
                Value::Map(Arc::new(pairs.collect::<Option<_>>()?))
            }
            Value::Enum(e) => {
                let name = &e.of.variants[e.variant as usize].0;
                match &e.args[..] {
                    [] => Value::Str(name.clone()),
                    [one] => tagged(name, Self::data(one)?)?,
                    many => tagged(name, all(many)?)?,
                }
            }
            _ => return None,
        })
    }

    /// Calls the runtime for something that works on whole values. The arguments are their types and components, which it only reads.
    pub fn call(&mut self, what: What, args: &[(u32, Vec<Val>)], result: u32) -> Vec<Val> {
        let types = args.iter().map(|(id, _)| *id).collect();
        self.tables.calls.push(tanda_layout::Call { what, args: types, place: None, result });
        let call = self.b.int(self.tables.calls.len() as i64 - 1);
        let mut all = vec![call, self.site()];
        for (_, vals) in args {
            all.extend(self.words(vals));
        }
        let mut status = 0;
        let mut out = self.result_of(result, |me, kinds| {
            let out = me.rt("call", all, kinds);
            status = out[0];
            out
        });
        // Its bits became a Float before the status was looked at, which does no harm: they are 0 with an error.
        self.ok(status);
        out.shrink_to_fit();
        out
    }
}
