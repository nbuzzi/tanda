//! Between the values of `tanda_core` and values in memory: arguments and results of builtins, what a program gives back, and what a host
//! hands to a function. Slow by its nature, and used by everything that has no way of its own.
//!
//! A function value crosses as a `Value::Func` with a number, and the object waits in `Context::held`, so that `[f, g].rev()` works. The
//! number is worth something until `let_go`, in the same run. Later it is only what is shown as `<fn>`, and `write` refuses it.
use crate::context::Context;
use crate::errors::Fault;
use crate::layout::{Field, Kind, Ty, Types};
use crate::object::*;
use crate::words::error;
use crate::{lists, maps, memory, text};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{Type, Value};
use tanda_ir::object::BODY;

/// Functions that are `Value`s at the moment. Each one has an owner here.
#[derive(Default)]
pub struct Held {
    /// Another one for each time between two `let_go`, in the whole process. 0 while nothing is held.
    scope: u64,
    objects: Vec<(At, Ty)>,
}

struct Function {
    scope: u64,
    index: usize,
}

impl Context<'_> {
    /// Gives up the functions that crossed the border. Their `Value`s mean nothing to `write` from then on.
    pub fn let_go(&mut self) {
        self.held.scope = 0;
        while let Some((object, ty)) = self.held.objects.pop() {
            // SAFETY: `read` took an owner for it.
            unsafe { memory::release(&mut self.heap, &self.tables.types, object, ty) };
        }
    }

    fn names_of(&mut self, ty: Ty) -> Arc<[Arc<str>]> {
        if self.names.len() <= ty as usize {
            self.names.resize(ty as usize + 1, None);
        }
        let tables = self.tables;
        let names = self.names[ty as usize].get_or_insert_with(|| match &tables.types.get(ty).ty {
            Type::Record(shape) => shape.fields.iter().map(|(name, _)| name.clone()).collect(),
            _ => Arc::from([]),
        });
        names.clone()
    }
}

/// The value at this address. What is there still belongs to who had it.
///
/// # Safety
/// There is a value of this type at the address.
pub unsafe fn read(c: &mut Context, ty: Ty, at: *const u8) -> Value {
    let at = at as At;
    let types = &c.tables.types;
    let layout = types.get(ty);
    // SAFETY: `layout` says what lies there, and everything below follows it.
    unsafe {
        match &layout.kind {
            Kind::Nothing => Value::Unit,
            Kind::Bool => Value::Bool(at.read() != 0),
            Kind::Int => Value::Int(get(at, 0) as i64),
            Kind::Float => Value::Float(f64::from_bits(get(at, 0))),
            Kind::Str => Value::str(text(pointer(at, 0))),
            Kind::Bytes => Value::Bytes(Arc::new(bytes(pointer(at, 0)).to_vec())),
            Kind::Json => (*crate::json::value(pointer(at, 0))).clone(),
            Kind::Range => Value::Range(get(at, 0) as i64, get(at, 8) as i64),
            Kind::List(item) => {
                let (list, size) = (pointer(at, 0), types.get(*item).size as usize);
                Value::list((0..len(list)).map(|i| read(c, *item, body(list).add(i * size))).collect())
            }
            Kind::Map(entry) => {
                let (map, size) = (pointer(at, 0), types.get(*entry).size as usize);
                let (key, value) = maps::fields(types, *entry);
                let mut out = Map::with_capacity_and_hasher(len(map), Default::default());
                for i in 0..len(map) {
                    let entry = maps::entries(map).add(i * size);
                    let k = read(c, key.ty, entry.add(key.at as usize));
                    out.insert(Key(k), read(c, value.ty, entry.add(value.at as usize)));
                }
                Value::Map(Arc::new(out))
            }
            Kind::Fields(fields) => {
                let values = read_fields(c, fields, at);
                match &layout.ty {
                    Type::Record(shape) => {
                        Value::Record(Arc::new(Record { name: shape.name.clone(), names: c.names_of(ty), fields: values }))
                    }
                    _ => Value::Tuple(Arc::new(values)),
                }
            }
            Kind::Option { item, .. } => match option(types, ty, at) {
                Some(inner) => Value::some(read(c, item.ty, inner)),
                None => Value::None,
            },
            Kind::Variants(variants) => {
                let variant = at.cast::<u32>().read();
                let mut values = read_fields(c, &variants[variant as usize], at);
                match &layout.ty {
                    Type::Enum(of) => Value::Enum(Arc::new(EnumValue { of: of.clone(), variant, args: values })),
                    _ => {
                        let value = Arc::new(values.pop().unwrap_or(Value::Unit));
                        if variant == 0 {
                            Value::Ok(value)
                        } else {
                            Value::Err(value)
                        }
                    }
                }
            }
            Kind::Boxed(inner) => read(c, *inner, body(pointer(at, 0))),
            Kind::Func => {
                static SCOPES: AtomicU64 = AtomicU64::new(1);
                if c.held.scope == 0 {
                    c.held.scope = SCOPES.fetch_add(1, Ordering::Relaxed);
                }
                let object = pointer(at, 0);
                retain(object);
                c.held.objects.push((object, ty));
                Value::Func(Arc::new(Function { scope: c.held.scope, index: c.held.objects.len() - 1 }))
            }
        }
    }
}

/// # Safety
/// These fields lie there.
pub unsafe fn read_fields(c: &mut Context, fields: &[Field], at: At) -> Vec<Value> {
    fields.iter().map(|f| unsafe { read(c, f.ty, at.add(f.at as usize)) }).collect()
}

/// What an Option holds.
///
/// # Safety
/// There is a value of this type, an Option that is not in a box.
pub unsafe fn option(types: &Types, ty: Ty, at: At) -> Option<At> {
    let layout = types.get(ty);
    let Kind::Option { item, null } = &layout.kind else { return None };
    let some = match null {
        Some(part) => unsafe { !pointer(at.add(layout.parts[*part as usize].at as usize), 0).is_null() },
        None => unsafe { at.cast::<u32>().read() != 0 },
    };
    some.then(|| unsafe { at.add(item.at as usize) })
}

/// Makes room for a value, in a box when its type wants one, and fills it with zeros: the first variant without anything. So whatever
/// goes wrong afterwards, `release` can take it apart. Gives the type without the box and the address to write to.
///
/// # Safety
/// There is room for a value of this type.
pub unsafe fn make(c: &mut Context, ty: Ty, to: At) -> Result<(Ty, At), Fault> {
    let types = &c.tables.types;
    let layout = types.get(ty);
    unsafe {
        to.write_bytes(0, layout.size as usize);
        let Kind::Boxed(inner) = layout.kind else { return Ok((ty, to)) };
        let size = types.get(inner).size as usize;
        let object = memory::object(&mut c.heap, size)?;
        body(object).write_bytes(0, size);
        put_pointer(to, 0, object);
        Ok((inner, body(object)))
    }
}

/// Makes `Some`, and says where what it holds belongs. The room was made by `make`.
///
/// # Safety
/// It is an Option as `make` leaves it.
pub unsafe fn some(types: &Types, ty: Ty, at: At) -> At {
    let Kind::Option { item, null } = &types.get(ty).kind else { return at };
    if null.is_none() {
        unsafe { at.cast::<u32>().write(1) };
    }
    unsafe { at.add(item.at as usize) }
}

#[cold]
fn other(ty: &Type, value: &Value) -> Fault {
    error("R009", format!("a mistake of tanda itself: expected {ty}, found {}", crate::words::show(value)))
}

/// Writes a value to memory, which owns it from then on. Fails with R009 when there is no memory or when the value is of another type, and
/// then nothing is owned.
///
/// # Safety
/// There is room for a value of this type at the address.
pub unsafe fn write(c: &mut Context, ty: Ty, value: &Value, to: *mut u8) -> Result<(), Fault> {
    let types = &c.tables.types;
    unsafe {
        let done = match make(c, ty, to) {
            Ok((inner, at)) => fill(c, inner, value, at),
            Err(error) => Err(error),
        };
        if done.is_err() {
            memory::release_value(&mut c.heap, types, ty, to);
            // What this value is a part of is released next, and must not find it again.
            to.write_bytes(0, types.get(ty).size as usize);
        }
        done
    }
}

/// Into room full of zeros. After an error the caller releases it.
unsafe fn fill(c: &mut Context, ty: Ty, value: &Value, at: At) -> Result<(), Fault> {
    let types = &c.tables.types;
    let layout = types.get(ty);
    // SAFETY: as in `read`. A part is only written when it is whole.
    unsafe {
        match (&layout.kind, value) {
            (Kind::Nothing, Value::Unit) => {}
            (Kind::Bool, Value::Bool(x)) => at.write(u8::from(*x)),
            (Kind::Int, Value::Int(x)) => put(at, 0, *x as u64),
            (Kind::Float, Value::Float(x)) => put(at, 0, x.to_bits()),
            (Kind::Str, Value::Str(x)) => put_pointer(at, 0, text::new_str(c, x)?),
            (Kind::Bytes, Value::Bytes(x)) => put_pointer(at, 0, text::new_bytes(c, x)?),
            (Kind::Json, _) if !matches!(value, Value::Func(_)) => put_pointer(at, 0, crate::json::new_json(c, value.clone())?),
            (Kind::Range, Value::Range(a, b)) => {
                put(at, 0, *a as u64);
                put(at, 8, *b as u64);
            }
            (Kind::List(item), Value::List(items)) => {
                let list = lists::with_room(c, *item, items.len())?;
                put_pointer(at, 0, list);
                let size = types.get(*item).size as usize;
                for (i, value) in items.iter().enumerate() {
                    write(c, *item, value, body(list).add(i * size))?;
                    set_len(list, i + 1);
                }
            }
            (Kind::Map(entry), Value::Map(items)) => {
                put_pointer(at, 0, maps::with_room(c, *entry, items.len())?);
                let (key, value) = maps::fields(types, *entry);
                for (k, v) in items.iter() {
                    let place = maps::write_key(c, at, ty, &k.0, key)?;
                    // The entry is there already, with a value that is all zeros.
                    write(c, value.ty, v, place.add(value.at as usize))?;
                }
            }
            (Kind::Fields(fields), Value::Tuple(values)) if matches!(layout.ty, Type::Tuple(_)) => {
                write_fields(c, &layout.ty, fields, values, value, at)?
            }
            (Kind::Fields(fields), Value::Record(r)) => {
                let Type::Record(shape) = &layout.ty else { return Err(other(&layout.ty, value)) };
                let names = c.names_of(ty);
                if shape.name != r.name && r.name.is_some() && shape.name.is_some() || !Arc::ptr_eq(&names, &r.names) && names != r.names {
                    return Err(other(&layout.ty, value));
                }
                write_fields(c, &layout.ty, fields, &r.fields, value, at)?
            }
            (Kind::Option { .. }, Value::None) => {}
            (Kind::Option { item, .. }, Value::Some(inner)) => {
                write(c, item.ty, inner, at.add(item.at as usize))?;
                some(types, ty, at);
            }
            (Kind::Variants(variants), _) => {
                let (variant, values) = match (&layout.ty, value) {
                    (Type::Result(..), Value::Ok(v)) => (0, std::slice::from_ref(&**v)),
                    (Type::Result(..), Value::Err(v)) => (1, std::slice::from_ref(&**v)),
                    (Type::Enum(of), Value::Enum(e)) if of.name == e.of.name && (e.variant as usize) < variants.len() => {
                        (e.variant, &e.args[..])
                    }
                    _ => return Err(other(&layout.ty, value)),
                };
                at.cast::<u32>().write(variant);
                write_fields(c, &layout.ty, &variants[variant as usize], values, value, at)?;
            }
            (Kind::Func, Value::Func(f)) => {
                let held = f.downcast_ref::<Function>().filter(|f| c.held.scope != 0 && f.scope == c.held.scope);
                match held.and_then(|f| c.held.objects.get(f.index)) {
                    Some((object, there)) if *there == ty => {
                        retain(*object);
                        put_pointer(at, 0, *object);
                    }
                    _ => return Err(error("R009", "a function cannot come from another run")),
                }
            }
            _ => return Err(other(&layout.ty, value)),
        }
    }
    Ok(())
}

unsafe fn write_fields(c: &mut Context, ty: &Type, fields: &[Field], values: &[Value], whole: &Value, at: At) -> Result<(), Fault> {
    if fields.len() != values.len() {
        return Err(other(ty, whole));
    }
    for (f, value) in fields.iter().zip(values) {
        unsafe { write(c, f.ty, value, at.add(f.at as usize))? };
    }
    Ok(())
}

/// Releases everything that a value in memory owns.
///
/// # Safety
/// There is a value of this type at the address, and nobody uses it afterwards.
pub unsafe fn release(c: &mut Context, ty: Ty, at: *mut u8) {
    unsafe { memory::release_value(&mut c.heap, &c.tables.types, ty, at) };
}

/// Where the body of an object of the kind Json has its value
pub const JSON: i32 = BODY;
