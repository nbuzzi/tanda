//! Constants. What has no Map and no Json in it becomes data of the image, with a count of owners that never ends, and costs nothing when
//! it is used. The rest is made each time, because the runtime alone knows how it lies in memory.
use crate::func::{Fun, V};
use crate::program::Lower;
use tanda_core::{Span, Type, Value};
use tanda_ir::object::{BODY, FOREVER};
use tanda_ir::{Data, Item, Mem, Op};
use tanda_rt::layout::{Field, Kind, Ty};

/// The items of a composite value and the variant that it is, as `layout` divides them
fn pieces(value: &Value) -> (u32, Vec<Value>) {
    match value {
        Value::Tuple(items) => (0, items.to_vec()),
        Value::Record(r) => (0, r.fields.clone()),
        Value::Enum(e) => (e.variant, e.args.clone()),
        Value::None => (0, vec![]),
        Value::Some(v) | Value::Err(v) => (1, vec![(**v).clone()]),
        Value::Ok(v) => (0, vec![(**v).clone()]),
        _ => (0, vec![]),
    }
}

impl Lower<'_> {
    /// The fields that these pieces go to
    fn homes(&self, ty: Ty, variant: u32) -> Vec<Field> {
        match &self.tables.types.get(ty).kind {
            Kind::Fields(fields) => fields.clone(),
            Kind::Option { item, .. } if variant == 1 => vec![*item],
            Kind::Variants(variants) => variants.get(variant as usize).cloned().unwrap_or_default(),
            _ => vec![],
        }
    }

    pub fn data(&mut self, items: Vec<Item>) -> u32 {
        let name = format!("d{}", self.module.data.len());
        self.module.data.push(Data { name, items });
        self.module.data.len() as u32 - 1
    }

    /// An object without anything around it: the head and the contents
    fn image(&mut self, length: i64, info: i64, body: Vec<Item>) -> u32 {
        let head = [FOREVER, length, length, info].map(Item::I64);
        self.data(head.into_iter().chain(body).collect())
    }

    pub fn text(&mut self, text: &str) -> u32 {
        if let Some(data) = self.texts.get(text) {
            return *data;
        }
        let data = self.image(text.len() as i64, text.chars().count() as i64, vec![Item::Bytes(text.as_bytes().to_vec())]);
        self.texts.insert(text.to_string(), data);
        data
    }

    /// The object that a part of this type leads to
    fn still(&mut self, value: &Value, ty: Ty) -> Option<(u32, i64)> {
        Some(match (value, self.tables.types.get(ty).kind.clone()) {
            (Value::Str(text), Kind::Str) => (self.text(text), text.len() as i64),
            (Value::Bytes(bytes), Kind::Bytes) => (self.image(bytes.len() as i64, 0, vec![Item::Bytes(bytes.to_vec())]), bytes.len() as i64),
            (Value::List(items), Kind::List(item)) => {
                let (size, mut out) = (self.tables.types.get(item).size, vec![]);
                for (i, value) in items.iter().enumerate() {
                    self.lay(value, item, size * i as u32, &mut out)?;
                }
                let body = dense(out, size * items.len() as u32);
                (self.image(items.len() as i64, 0, body), items.len() as i64)
            }
            (value, Kind::Boxed(inner)) => {
                let mut out = vec![];
                self.lay(value, inner, 0, &mut out)?;
                let body = dense(out, self.tables.types.get(inner).size);
                (self.image(0, 0, body), 0)
            }
            _ => return None,
        })
    }

    /// Writes a value at this offset. None when it cannot be data.
    fn lay(&mut self, value: &Value, ty: Ty, at: u32, out: &mut Vec<(u32, Item)>) -> Option<()> {
        match (value, self.tables.types.get(ty).kind.clone()) {
            (Value::Unit, _) | (_, Kind::Nothing) => {}
            (Value::Bool(b), Kind::Bool) => out.push((at, Item::Bytes(vec![*b as u8]))),
            (Value::Int(x), Kind::Int) => out.push((at, Item::I64(*x))),
            (Value::Float(x), Kind::Float) => out.push((at, Item::F64(x.to_bits()))),
            (Value::Range(a, b), Kind::Range) => out.extend([(at, Item::I64(*a)), (at + 8, Item::I64(*b))]),
            (_, Kind::Str | Kind::Bytes | Kind::List(_) | Kind::Boxed(_)) => out.push((at, Item::Data(self.still(value, ty)?.0))),
            (_, kind @ (Kind::Fields(_) | Kind::Option { .. } | Kind::Variants(_))) => {
                let (variant, pieces) = pieces(value);
                if matches!(kind, Kind::Option { null: None, .. } | Kind::Variants(_)) {
                    out.push((at, Item::Bytes(variant.to_le_bytes().to_vec())));
                }
                for (field, piece) in self.homes(ty, variant).into_iter().zip(&pieces) {
                    self.lay(piece, field.ty, at + field.at, out)?;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// Puts zeros where nothing is.
fn dense(mut items: Vec<(u32, Item)>, size: u32) -> Vec<Item> {
    items.sort_by_key(|(at, _)| *at);
    let (mut out, mut end) = (vec![], 0);
    for (at, item) in items {
        if at > end {
            out.push(Item::Bytes(vec![0; (at - end) as usize]));
        }
        end = at + item.size() as u32;
        out.push(item);
    }
    if size > end {
        out.push(Item::Bytes(vec![0; (size - end) as usize]));
    }
    out
}

/// The type under which a value of Json data is handed to `json_of`: one level, and Json inside.
fn json_type(value: &Value) -> Type {
    match value {
        Value::Bool(_) => Type::Bool,
        Value::Int(_) => Type::Int,
        Value::Float(_) => Type::Float,
        Value::Str(_) => Type::Str,
        Value::List(_) => Type::List(Box::new(Type::Json)),
        Value::Map(_) => Type::Map(Box::new(Type::Str), Box::new(Type::Json)),
        _ => Type::Unit,
    }
}

impl Fun<'_, '_> {
    pub fn text(&mut self, text: &str) -> V {
        let data = self.up.text(text);
        let object = self.s.data(data, text.len() as i64);
        V { ty: self.ty(&Type::Str), parts: vec![object], temp: false }
    }

    /// An empty text or list, for a place whose value is on its way
    pub fn empty(&mut self, ty: Ty) -> tanda_ir::Val {
        let value = if matches!(self.kind(ty), Kind::Str) { Value::str("") } else { Value::list(vec![]) };
        match self.up.still(&value, ty) {
            Some((data, length)) => self.s.data(data, length),
            None => self.s.op(Op::Null),
        }
    }

    pub fn constant(&mut self, value: &Value, ty: Ty, span: Span) -> V {
        let parts = match (value, self.kind(ty)) {
            (_, Kind::Nothing) => vec![],
            (Value::Bool(b), Kind::Bool) => vec![self.s.op(Op::Bool(*b))],
            (Value::Int(x), Kind::Int) => vec![self.s.int(*x)],
            (Value::Float(x), Kind::Float) => vec![self.s.op(Op::Float(x.to_bits()))],
            (Value::Range(a, b), Kind::Range) => vec![self.s.int(*a), self.s.int(*b)],
            (_, Kind::Json) => return self.json(value, span),
            (Value::Map(map), Kind::Map(entry)) => {
                let Kind::Fields(fields) = self.kind(entry) else { return self.undef(ty) };
                let mark = self.mark();
                let number = self.number(ty);
                let object = self.call("map_new", &[number], span);
                let out = self.owner(ty, &[object]);
                for (key, value) in map.iter() {
                    let key = self.constant(&key.0, fields[0].ty, span);
                    let key = self.keep(key);
                    self.hold(&V { ty: fields[0].ty, parts: key.clone(), temp: true });
                    let value = self.constant(value, fields[1].ty, span);
                    let value = self.keep(value);
                    self.owned.truncate(mark + 1);
                    self.insert(out, 0, ty, (fields[0].ty, &key), (fields[1].ty, &value), span);
                }
                let parts = self.take(out, 0, 1);
                self.forget(mark);
                return V { ty, parts, temp: true };
            }
            (_, Kind::Str | Kind::Bytes | Kind::List(_) | Kind::Boxed(_)) => match self.up.still(value, ty) {
                Some((data, length)) => vec![self.s.data(data, length)],
                None => return self.built(value, ty, span),
            },
            (_, kind @ (Kind::Fields(_) | Kind::Option { .. } | Kind::Variants(_))) => {
                let (variant, pieces) = pieces(value);
                let mark = self.mark();
                let homes = self.up.homes(ty, variant);
                let mut args = vec![];
                for (field, piece) in homes.iter().zip(&pieces) {
                    let v = self.constant(piece, field.ty, span);
                    let v = V { ty: v.ty, parts: self.keep(v), temp: true };
                    self.hold(&v);
                    args.push(v.parts);
                }
                self.forget(mark);
                if matches!(kind, Kind::Fields(_)) {
                    return V { ty, parts: args.concat(), temp: true };
                }
                return self.variant(ty, variant, &args, span);
            }
            _ => {
                self.up.refuse("a constant of this type", span);
                return self.undef(ty);
            }
        };
        V { ty, parts, temp: false }
    }

    /// A list or a box with something in it that cannot be data
    fn built(&mut self, value: &Value, ty: Ty, span: Span) -> V {
        match (value, self.kind(ty)) {
            (Value::List(items), Kind::List(item)) => {
                let mark = self.mark();
                let mut parts = vec![];
                for value in items.iter() {
                    let v = self.constant(value, item, span);
                    let v = V { ty: item, parts: self.keep(v), temp: true };
                    self.hold(&v);
                    parts.push(v.parts);
                }
                let list = self.list(ty, item, &parts, span);
                self.forget(mark);
                self.object(ty, list)
            }
            (_, Kind::Boxed(inner)) => {
                let v = self.constant(value, inner, span);
                let parts = self.keep(v);
                self.closed(ty, parts, span)
            }
            _ => {
                self.up.refuse("a constant of this type", span);
                self.undef(ty)
            }
        }
    }

    /// A new list with these items. The caller still holds them until this has gone well.
    pub fn list(&mut self, ty: Ty, item: Ty, items: &[Vec<tanda_ir::Val>], span: Span) -> tanda_ir::Val {
        let (number, room) = (self.number(ty), self.s.int(items.len() as i64));
        let list = self.call("list_new", &[number, room], span);
        let size = self.size(item);
        for (i, parts) in items.iter().enumerate() {
            self.put(list, BODY + size as i32 * i as i32, item, parts);
        }
        self.s.store(Mem::I64, list, tanda_ir::object::LEN, room);
        list
    }

    /// Json data that is written in the program
    pub fn json(&mut self, value: &Value, span: Span) -> V {
        let ty = self.ty(&json_type(value));
        let v = self.constant(value, ty, span);
        let parts = self.keep(v);
        self.to_json(ty, &parts, span)
    }

    /// Any value as Json. It takes the owners.
    pub fn to_json(&mut self, ty: Ty, parts: &[tanda_ir::Val], span: Span) -> V {
        let (slot, at) = self.spill(ty, parts);
        let number = self.number(ty);
        let object = self.call("json_of", &[at, number], span);
        self.give_back(slot);
        let json = self.ty(&Type::Json);
        self.object(json, object)
    }
}
