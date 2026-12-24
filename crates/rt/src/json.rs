//! Json, the one value whose shape is only known when it runs. The object holds a `Value` for now, whose lists and maps are not counted by
//! the heap. Nothing outside of this file and of `memory::bury` knows that.
use crate::context::Context;
use crate::errors::{guard, Fault};
use crate::layout::Ty;
use crate::object::*;
use crate::words::{error, fault, kind, names, nested, no_key, show};
use crate::{border, lists, memory};
use indexmap::Equivalent;
use std::hash::{Hash, Hasher};
use std::mem::{replace, size_of};
use std::sync::Arc;
use tanda_core::value::Key;
use tanda_core::{Type, Value};

/// The `Value` in an object of the kind Json.
///
/// # Safety
/// It is one. A reference that is made of it ends before the object changes.
#[inline(always)]
pub unsafe fn value(json: At) -> *mut Value {
    unsafe { body(json).cast() }
}

pub fn new_json(c: &mut Context, new: Value) -> Result<At, Fault> {
    // An object is at a multiple of 8, and so is a `Value`.
    const { assert!(std::mem::align_of::<Value>() <= 8) };
    let json = match memory::object(&mut c.heap, size_of::<Value>()) {
        Ok(json) => json,
        Err(error) => {
            memory::scatter(new);
            return Err(error);
        }
    };
    // SAFETY: there is room for it.
    unsafe { value(json).write(new) };
    Ok(json)
}

/// The data at this place, to change it, in an object with one owner.
///
/// # Safety
/// There is a Json, and nobody else uses it while it changes.
pub unsafe fn own<'a>(c: &mut Context, place: At) -> Result<&'a mut Value, Fault> {
    unsafe {
        let json = pointer(place, 0);
        if owners(json) == 1 {
            return Ok(&mut *value(json));
        }
        let new = new_json(c, (*value(json)).clone())?;
        // It was shared, and is not gone.
        set_owners(json, owners(json) - 1);
        put_pointer(place, 0, new);
        Ok(&mut *value(new))
    }
}

/// A name as a key, without making a `Value` of it. It has the hash of `Key`.
pub struct Name<'a>(pub &'a str);

impl Hash for Name<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (2u8, self.0).hash(state);
    }
}
impl Equivalent<Key> for Name<'_> {
    fn equivalent(&self, key: &Key) -> bool {
        matches!(&key.0, Value::Str(s) if **s == *self.0)
    }
}

/// Whether a value of this type has the form of Json data already.
fn is_json(ty: &Type) -> bool {
    match ty {
        Type::Json | Type::Int | Type::Str | Type::Bool => true,
        Type::List(item) => is_json(item),
        Type::Map(k, v) => **k == Type::Str && is_json(v),
        _ => false,
    }
}

/// See `abi::ALL`, like every `extern` function here.
///
/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_of(c: *mut Context, from: u64, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let (at, ty, tables) = (from as At, ty as Ty, c.tables);
            let mut data = border::read(c, ty, at);
            c.let_go();
            border::release(c, ty, at);
            if !is_json(&tables.types.get(ty).ty) {
                data = tanda_std::to_data(data)?;
            }
            nested(&data)?;
            new_json(c, data).map(|json| json as u64)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_field(c: *mut Context, json: u64, name: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let name = text(name as At);
            let lacks = |what: String| error("R003", format!("no field {} in {what}", show(&Value::str(name))));
            let found = match &*value(json as At) {
                Value::Map(map) => map.get(&Name(name)).cloned().ok_or_else(|| lacks(names(map)))?,
                other => return Err(lacks(kind(other))),
            };
            new_json(c, found).map(|json| json as u64)
        })
    }
}

fn index(from: &Value, at: Value) -> Result<Value, Fault> {
    match (from, at) {
        (Value::List(items), Value::Int(i)) => Ok(items[lists::position(i, items.len())?].clone()),
        (Value::Map(map), key) => {
            let key = Key(key);
            map.get(&key).cloned().ok_or_else(|| no_key(&key.0, names(map)))
        }
        (from, at) => Err(error("R002", format!("{} cannot be read at {}", kind(from), show(&at)))),
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_index(c: *mut Context, json: u64, key: u64, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let key = border::read(c, ty as Ty, key as At);
            let found = index(&*value(json as At), key)?;
            new_json(c, found).map(|json| json as u64)
        })
    }
}

/// So many keys that lie side by side
unsafe fn keys(at: u64, count: u64) -> Vec<Value> {
    (0..count as usize).map(|i| unsafe { (*value(pointer((at as At).add(i * 8), 0))).clone() }).collect()
}

fn by_position() -> Fault {
    error("R002", "a list is read by position")
}

fn no_parts(value: &Value) -> Fault {
    error("R002", format!("{} has no parts that can change", kind(value)))
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_walk(c: *mut Context, json: u64, at: u64, count: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let mut found = &*value(json as At);
            for key in keys(at, count) {
                found = match (found, key) {
                    (Value::List(items), Value::Int(i)) => &items[lists::position(i, items.len())?],
                    (Value::List(_), _) => return Err(by_position()),
                    (Value::Map(map), key) => {
                        let key = Key(key);
                        map.get(&key).ok_or_else(|| no_key(&key.0, names(map)))?
                    }
                    (other, _) => return Err(no_parts(other)),
                };
            }
            new_json(c, found.clone()).map(|json| json as u64)
        })
    }
}

/// The place that these keys lead to. Lists and maps on the way are copied when they are shared, and `cost` gets their weight.
fn walk<'v>(root: &'v mut Value, path: &[Value], cost: &mut usize) -> Result<&'v mut Value, Fault> {
    let mut at = root;
    for key in path {
        at = match at {
            Value::List(items) => {
                let Value::Int(i) = key else { return Err(by_position()) };
                let i = lists::position(*i, items.len())?;
                *cost += if Arc::strong_count(items) > 1 { items.len() / 32 } else { 0 };
                &mut Arc::make_mut(items)[i]
            }
            Value::Map(map) => {
                let key = Key(key.clone());
                if !map.contains_key(&key) {
                    return Err(no_key(&key.0, names(map)));
                }
                *cost += if Arc::strong_count(map) > 1 { map.len() / 16 } else { 0 };
                Arc::make_mut(map).get_mut(&key).ok_or_else(|| fault("a key"))?
            }
            other => return Err(no_parts(other)),
        };
    }
    Ok(at)
}

/// `root[a][b] = new`. The last key may be a new one of a map.
fn set(root: &mut Value, path: &[Value], new: Value, cost: &mut usize) -> Result<(), Fault> {
    if let Some((last, first)) = path.split_last() {
        if let Value::Map(map) = walk(root, first, cost)? {
            *cost += if Arc::strong_count(map) > 1 { map.len() / 16 } else { 0 };
            if let Some(old) = Arc::make_mut(map).insert(Key(last.clone()), new) {
                memory::scatter(old);
            }
            return Ok(());
        }
    }
    let place = walk(root, path, cost)?;
    memory::scatter(replace(place, new));
    Ok(())
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_set(c: *mut Context, place: u64, at: u64, count: u64, new: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let new = new as At;
            // Alone it is moved, so that what was built from it can go on without a copy.
            let data = if owners(new) == 1 { replace(&mut *value(new), Value::Null) } else { (*value(new)).clone() };
            release(c, new);
            let path = keys(at, count);
            let root = own(c, place as At)?;
            let mut cost = 0;
            let done = set(root, &path, data, &mut cost).and_then(|()| nested(root));
            crate::limits::hurry(c, cost as u64);
            done.map(|()| 0)
        })
    }
}

/// One owner less.
unsafe fn release(c: &mut Context, json: At) {
    unsafe {
        set_owners(json, owners(json) - 1);
        if owners(json) == 0 {
            memory::scatter(value(json).read());
            c.heap.free(json);
        }
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_items(c: *mut Context, json: u64, ty: u64) -> u64 {
    unsafe {
        guard(c, |c| {
            let Value::List(items) = &*value(json as At) else {
                return Err(error("R004", format!("expected a list, found {}", show(&*value(json as At)))));
            };
            let mut out = 0u64;
            border::write(c, ty as Ty, &Value::List(items.clone()), std::ptr::from_mut(&mut out).cast())?;
            Ok(out)
        })
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_between(_: *mut Context, json: u64, from: u64, to: u64) -> u64 {
    let there = |x: i64| from as i64 <= x && x <= to as i64;
    unsafe { matches!(&*value(json as At), Value::Int(x) if there(*x)) as u64 }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn json_weight(_: *mut Context, json: u64) -> u64 {
    weight(unsafe { &*value(json as At) }) as u64
}

/// The weight of a value, as in SPEC.md, section 7: what it costs in steps to do something with all of it.
pub fn weight(value: &Value) -> usize {
    match value {
        Value::Str(s) => s.len() / 1024,
        Value::Bytes(b) => b.len() / 1024,
        Value::List(items) => items.len() / 32,
        Value::Map(map) => map.len() / 16,
        _ => 0,
    }
}
