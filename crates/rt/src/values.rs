//! What works on any two values of one type: equal, less, the order of sorting, the hash.
//!
//! The rules are those of `tanda_core::Value` and of `tanda_std::compare`, and the tests hold them against these.
use crate::context::Context;
use crate::layout::{Field, Kind, Ty, Types};
use crate::object::*;
use crate::{json, maps};
use std::cmp::Ordering;
use tanda_core::{Type, Value};
use tanda_ir::Mem;

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn equal(c: *mut Context, a: u64, b: u64, ty: u64) -> u64 {
    // SAFETY: the first argument is the context, and nobody else uses it during the call.
    let c = unsafe { &mut *c };
    unsafe { same(&c.tables.types, c.seeds, ty as Ty, a as At, b as At) as u64 }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn compare(c: *mut Context, a: u64, b: u64, ty: u64) -> u64 {
    // SAFETY: as in `equal`.
    let c = unsafe { &mut *c };
    match unsafe { less(&c.tables.types, ty as Ty, a as At, b as At) } {
        Some(order) => order as i64 as u64,
        None => 2,
    }
}

/// # Safety
/// It is called as `abi` says.
pub unsafe extern "C" fn float_rem(_: *mut Context, a: u64, b: u64) -> u64 {
    (f64::from_bits(a) % f64::from_bits(b)).to_bits()
}

/// `==`. The parts of a variant that is not there are the same in both, so parts are all that is compared.
///
/// # Safety
/// There are two values of this type.
pub unsafe fn same(types: &Types, seeds: [u64; 2], ty: Ty, a: At, b: At) -> bool {
    types.get(ty).parts.iter().all(|p| unsafe {
        let (a, b) = (a.add(p.at as usize), b.add(p.at as usize));
        match p.mem {
            Mem::I64 => get(a, 0) == get(b, 0),
            Mem::F64 => f64::from_bits(get(a, 0)) == f64::from_bits(get(b, 0)),
            Mem::Bool | Mem::U8 => a.read() == b.read(),
            Mem::U32 => a.cast::<u32>().read() == b.cast::<u32>().read(),
            Mem::Ptr => {
                let (a, b) = (pointer(a, 0), pointer(b, 0));
                match p.object {
                    Some(ty) if !a.is_null() && !b.is_null() => same_object(types, seeds, ty, a, b),
                    _ => a == b,
                }
            }
        }
    })
}

unsafe fn same_object(types: &Types, seeds: [u64; 2], ty: Ty, a: At, b: At) -> bool {
    unsafe {
        match &types.get(ty).kind {
            Kind::Str | Kind::Bytes => a == b || bytes(a) == bytes(b),
            Kind::List(item) => {
                let (n, layout) = (len(a), types.get(*item));
                let size = layout.size as usize;
                let (x, y) = (body(a), body(b));
                n == len(b)
                    && match layout.kind {
                        Kind::Int | Kind::Bool => std::slice::from_raw_parts(x, n * size) == std::slice::from_raw_parts(y, n * size),
                        _ => (0..n).all(|i| same(types, seeds, *item, x.add(i * size), y.add(i * size))),
                    }
            }
            Kind::Map(entry) => {
                let (key, value) = maps::fields(types, *entry);
                let (size, at) = (types.get(*entry).size as usize, value.at as usize);
                len(a) == len(b)
                    && (0..len(a)).all(|i| {
                        let x = maps::entries(a).add(i * size);
                        match maps::find(types, seeds, b, *entry, x.add(key.at as usize)) {
                            Some(j) => same(types, seeds, value.ty, x.add(at), maps::entries(b).add(j * size + at)),
                            None => false,
                        }
                    })
            }
            Kind::Json => *json::value(a) == *json::value(b),
            Kind::Boxed(inner) => same(types, seeds, *inner, body(a), body(b)),
            _ => false,
        }
    }
}

/// `<` and the like. A Float that is not a number has no order, and that is None.
///
/// # Safety
/// There are two values of this type.
pub unsafe fn less(types: &Types, ty: Ty, a: At, b: At) -> Option<Ordering> {
    let layout = types.get(ty);
    unsafe {
        match &layout.kind {
            Kind::Float => f64::from_bits(get(a, 0)).partial_cmp(&f64::from_bits(get(b, 0))),
            Kind::List(item) => {
                let (a, b) = (pointer(a, 0), pointer(b, 0));
                let size = types.get(*item).size as usize;
                for i in 0..len(a).min(len(b)) {
                    let order = less(types, *item, body(a).add(i * size), body(b).add(i * size));
                    if order != Some(Ordering::Equal) {
                        return order;
                    }
                }
                Some(len(a).cmp(&len(b)))
            }
            Kind::Fields(fields) if matches!(layout.ty, Type::Tuple(_)) => {
                for f in fields {
                    let order = less(types, f.ty, a.add(f.at as usize), b.add(f.at as usize));
                    if order != Some(Ordering::Equal) {
                        return order;
                    }
                }
                Some(Ordering::Equal)
            }
            Kind::Boxed(inner) => less(types, *inner, body(pointer(a, 0)), body(pointer(b, 0))),
            _ => Some(order(types, ty, a, b, &Value::order)),
        }
    }
}

/// The order of `sort`, where everything has a place. `data` compares Json.
///
/// # Safety
/// There are two values of this type.
pub unsafe fn order(types: &Types, ty: Ty, a: At, b: At, data: &dyn Fn(&Value, &Value) -> Ordering) -> Ordering {
    let layout = types.get(ty);
    unsafe {
        let all = |fields: &[Field]| {
            let each = fields.iter().map(|f| order(types, f.ty, a.add(f.at as usize), b.add(f.at as usize), data));
            each.into_iter().find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
        };
        match &layout.kind {
            Kind::Bool => a.read().cmp(&b.read()),
            Kind::Int => (get(a, 0) as i64).cmp(&(get(b, 0) as i64)),
            Kind::Float => f64::from_bits(get(a, 0)).total_cmp(&f64::from_bits(get(b, 0))),
            Kind::Str | Kind::Bytes => bytes(pointer(a, 0)).cmp(bytes(pointer(b, 0))),
            Kind::Json => data(&*json::value(pointer(a, 0)), &*json::value(pointer(b, 0))),
            Kind::List(item) => {
                let (a, b) = (pointer(a, 0), pointer(b, 0));
                let size = types.get(*item).size as usize;
                (0..len(a).min(len(b)))
                    .map(|i| order(types, *item, body(a).add(i * size), body(b).add(i * size), data))
                    .find(|o| o.is_ne())
                    .unwrap_or_else(|| len(a).cmp(&len(b)))
            }
            Kind::Fields(fields) => all(fields),
            Kind::Option { item, .. } => match (crate::border::option(types, ty, a), crate::border::option(types, ty, b)) {
                (Some(a), Some(b)) => order(types, item.ty, a, b, data),
                (a, b) => a.is_some().cmp(&b.is_some()),
            },
            Kind::Variants(variants) if matches!(layout.ty, Type::Enum(_)) => {
                let (x, y) = (a.cast::<u32>().read(), b.cast::<u32>().read());
                x.cmp(&y).then_with(|| all(&variants[x as usize]))
            }
            Kind::Boxed(inner) => order(types, *inner, body(pointer(a, 0)), body(pointer(b, 0)), data),
            // These have no order among each other: `()`, ranges, maps, functions, and the two sides of a Result.
            Kind::Nothing | Kind::Range | Kind::Map(_) | Kind::Func | Kind::Variants(_) => Ordering::Equal,
        }
    }
}

/// The order of `sort`, as `tanda_std::compare` has it.
///
/// # Safety
/// There are two values of this type.
pub unsafe fn sorted(types: &Types, ty: Ty, a: At, b: At) -> Ordering {
    unsafe { order(types, ty, a, b, &tanda_std::compare) }
}

/// Both halves of a product with 128 bits, one over the other. Every bit of the result depends on every bit of both numbers.
#[inline(always)]
pub fn fold(a: u64, b: u64) -> u64 {
    let product = a as u128 * b as u128;
    product as u64 ^ (product >> 64) as u64
}

/// The hash of some bytes. Without the seeds nobody can choose bytes that fall together.
#[inline]
pub fn hash_bytes(seeds: [u64; 2], h: u64, bytes: &[u8]) -> u64 {
    // SAFETY: each use below is inside of the bytes, as the arms of the match say.
    let eight = |at: usize| u64::from_le(unsafe { bytes.as_ptr().add(at).cast::<u64>().read_unaligned() });
    let four = |at: usize| u32::from_le(unsafe { bytes.as_ptr().add(at).cast::<u32>().read_unaligned() }) as u64;
    let n = bytes.len();
    let mut h = h.wrapping_add((n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let (a, b) = match n {
        0 => (0, 0),
        1..=3 => (bytes[0] as u64 | (bytes[n / 2] as u64) << 8 | (bytes[n - 1] as u64) << 16, 0),
        4..=7 => (four(0), four(n - 4)),
        8..=16 => (eight(0), eight(n - 8)),
        _ => {
            let mut at = 0;
            while at + 16 < n {
                h = fold(h ^ eight(at), seeds[1] ^ eight(at + 8));
                at += 16;
            }
            (eight(n - 16), eight(n - 8))
        }
    };
    fold(h ^ a, seeds[1] ^ b)
}

/// Equal values have the same hash. None for a type with something inside that has none: Json, maps and functions.
///
/// # Safety
/// There is a value of this type.
pub unsafe fn hash(types: &Types, seeds: [u64; 2], h: u64, ty: Ty, at: At) -> Option<u64> {
    let mut h = h;
    for p in &types.get(ty).parts {
        unsafe {
            let at = at.add(p.at as usize);
            h = match p.mem {
                Mem::I64 => fold(h ^ get(at, 0), seeds[1]),
                Mem::F64 => {
                    // -0.0 is 0.0.
                    let x = f64::from_bits(get(at, 0));
                    fold(h ^ if x == 0.0 { 0 } else { x.to_bits() }, seeds[1])
                }
                Mem::Bool | Mem::U8 => fold(h ^ at.read() as u64, seeds[1]),
                Mem::U32 => fold(h ^ at.cast::<u32>().read() as u64, seeds[1]),
                Mem::Ptr => {
                    let object = pointer(at, 0);
                    if object.is_null() {
                        fold(h ^ 1, seeds[1])
                    } else {
                        hash_object(types, seeds, h, p.object?, object)?
                    }
                }
            };
        }
    }
    Some(h)
}

unsafe fn hash_object(types: &Types, seeds: [u64; 2], h: u64, ty: Ty, object: At) -> Option<u64> {
    unsafe {
        match &types.get(ty).kind {
            Kind::Str | Kind::Bytes => Some(hash_bytes(seeds, h, bytes(object))),
            Kind::List(item) => {
                let size = types.get(*item).size as usize;
                let mut h = fold(h ^ len(object) as u64, seeds[1]);
                for i in 0..len(object) {
                    h = hash(types, seeds, h, *item, body(object).add(i * size))?;
                }
                Some(h)
            }
            Kind::Boxed(inner) => hash(types, seeds, h, *inner, body(object)),
            _ => None,
        }
    }
}
