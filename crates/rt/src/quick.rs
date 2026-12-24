//! Builtins that work on values as they lie in memory. The rules and the words stay in `crates/std`: a function here gives false when
//! something is not as usual, before it has written a result, and then `builtins` asks std, which finds the error.
//!
//! All that cost nothing in steps have to be here, or `xs.get(i)` would convert the whole list while the count says that it is free.
use crate::border::{self, make};
use crate::builtins::share;
use crate::context::{Call, Context};
use crate::errors::Fault;
use crate::json::{self, Name};
use crate::layout::{Field, Kind, Ty, Types};
use crate::lists::{self, best, gather, item_of, sort};
use crate::object::*;
use crate::text::{append, characters, new_bytes, new_str};
use crate::values::{hash, same, sorted};
use crate::words::{error, too_large};
use crate::{maps, memory};
use std::cmp::Ordering;
use tanda_core::Value;

/// Call, arguments, room for the result. False: not done, nothing was written.
pub type Quick = unsafe fn(&mut Context, &Call, At, At) -> Result<bool, Fault>;
/// Call, type of the place, place, the other arguments, room for the result.
pub type Change = unsafe fn(&mut Context, &Call, Ty, At, At, At) -> Result<(), Fault>;

type Done = Result<bool, Fault>;

/// The most values that std puts in one list, and the most bytes that it puts in a text
const MAX_ITEMS: usize = 10_000_000;
const MAX_BYTES: usize = 256 << 20;

pub const ALL: &[(&str, Quick)] = &[
    ("min", |c, call, a, to| unsafe { pick(c, call, a, to, Ordering::Less) }),
    ("max", |c, call, a, to| unsafe { pick(c, call, a, to, Ordering::Greater) }),
    ("int.float", |_, _, a, to| unsafe { float(to, get(a, 0) as i64 as f64) }),
    ("float.abs", |_, _, a, to| unsafe { float(to, f64::from_bits(get(a, 0)).abs()) }),
    ("float.sqrt", |_, _, a, to| unsafe { float(to, f64::from_bits(get(a, 0)).sqrt()) }),
    ("float.floor", |_, _, a, to| unsafe { whole(to, f64::from_bits(get(a, 0)).floor()) }),
    ("float.ceil", |_, _, a, to| unsafe { whole(to, f64::from_bits(get(a, 0)).ceil()) }),
    ("float.round", |_, _, a, to| unsafe { whole(to, f64::from_bits(get(a, 0)).round()) }),
    // Text. It lies at the beginning of the arguments, and a second one 8 bytes behind it.
    ("str.len", |_, _, a, to| unsafe { int(to, characters(pointer(a, 0)) as i64) }),
    ("str.is_empty", |_, _, a, to| unsafe { boolean(to, len(pointer(a, 0)) == 0) }),
    ("bytes.len", |_, _, a, to| unsafe { int(to, len(pointer(a, 0)) as i64) }),
    ("str.contains", |_, _, a, to| unsafe { boolean(to, one(a).contains(two(a))) }),
    ("str.starts_with", |_, _, a, to| unsafe { boolean(to, one(a).starts_with(two(a))) }),
    ("str.ends_with", |_, _, a, to| unsafe { boolean(to, one(a).ends_with(two(a))) }),
    ("str.trim", |c, _, a, to| unsafe { part(c, a, to, str::trim) }),
    ("str.trim_start", |c, _, a, to| unsafe { part(c, a, to, str::trim_start) }),
    ("str.trim_end", |c, _, a, to| unsafe { part(c, a, to, str::trim_end) }),
    ("str.strip_prefix", |c, call, a, to| unsafe { some_text(c, call, to, one(a).strip_prefix(two(a))) }),
    ("str.strip_suffix", |c, call, a, to| unsafe { some_text(c, call, to, one(a).strip_suffix(two(a))) }),
    ("str.lines", |c, call, a, to| unsafe { texts(c, call, to, one(a).lines()) }),
    ("str.words", |c, call, a, to| unsafe { texts(c, call, to, one(a).split_whitespace()) }),
    ("str.chars", |c, call, a, to| unsafe {
        let text = one(a);
        let ends = text.char_indices().map(|(i, x)| &text[i..i + x.len_utf8()]);
        texts(c, call, to, ends)
    }),
    ("str.split", |c, call, a, to| unsafe {
        if two(a).is_empty() {
            return Ok(false);
        }
        texts(c, call, to, one(a).split(two(a)))
    }),
    ("str.split_once", |c, call, a, to| unsafe {
        if two(a).is_empty() {
            return Ok(false);
        }
        let types = &c.tables.types;
        let (ty, at) = make(c, call.result, to)?;
        if let Some((x, y)) = one(a).split_once(two(a)) {
            let x = new_str(c, x)?;
            let y = new_str(c, y).inspect_err(|_| crate::text::release(c, x))?;
            let pair = border::some(types, ty, at);
            put_pointer(pair, 0, x);
            put_pointer(pair, 8, y);
        }
        Ok(true)
    }),
    ("str.find", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let (ty, at) = make(c, call.result, to)?;
        if let Some(found) = one(a).find(two(a)) {
            put(border::some(types, ty, at), 0, one(a)[..found].chars().count() as u64);
        }
        Ok(true)
    }),
    ("str.upper", |c, _, a, to| unsafe { new_text(c, to, &one(a).to_uppercase()) }),
    ("str.lower", |c, _, a, to| unsafe { new_text(c, to, &one(a).to_lowercase()) }),
    ("str.replace", |c, _, a, to| unsafe {
        let (text, old, new) = (one(a), two(a), crate::object::text(pointer(a, 16)));
        if text.len().saturating_mul(new.len() + 1) > MAX_BYTES {
            return Ok(false);
        }
        new_text(c, to, &text.replace(old, new))
    }),
    ("str.bytes", |c, _, a, to| unsafe {
        put_pointer(to, 0, new_bytes(c, one(a).as_bytes())?);
        Ok(true)
    }),
    ("str.int", |_, _, a, to| unsafe { one(a).trim().parse().map_or(Ok(false), |x| int(to, x)) }),
    ("str.float", |_, _, a, to| unsafe {
        // The special values and what is too large are left to std.
        one(a).trim().parse::<f64>().ok().filter(|x| x.is_finite()).map_or(Ok(false), |x| float(to, x))
    }),
    // Lists
    ("list.len", |_, _, a, to| unsafe { int(to, len(pointer(a, 0)) as i64) }),
    ("list.is_empty", |_, _, a, to| unsafe { boolean(to, len(pointer(a, 0)) == 0) }),
    ("list.first", |c, call, a, to| unsafe { item(c, call, a, to, |n| (n > 0).then_some(0)) }),
    ("list.last", |c, call, a, to| unsafe { item(c, call, a, to, |n| n.checked_sub(1)) }),
    ("list.get", |c, call, a, to| unsafe {
        let at = get(a, 8) as i64;
        item(c, call, a, to, |n| lists::position(at, n).ok())
    }),
    ("list.contains", |c, call, a, to| unsafe {
        let found = index_of(c, call, a)?.is_some();
        boolean(to, found)
    }),
    ("list.index_of", |c, call, a, to| unsafe {
        let found = index_of(c, call, a)?;
        let types = &c.tables.types;
        let (ty, at) = make(c, call.result, to)?;
        if let Some(i) = found {
            put(border::some(types, ty, at), 0, i as u64);
        }
        Ok(true)
    }),
    ("list.take", |c, call, a, to| unsafe { cut(c, call, a, to, |len, n| (0, n.min(len))) }),
    ("list.skip", |c, call, a, to| unsafe { cut(c, call, a, to, |len, n| (n.min(len), len)) }),
    ("list.rev", |c, call, a, to| unsafe {
        let (item, list) = list(&c.tables.types, call, a, 0)?;
        let size = c.tables.types.get(item).size as usize;
        let n = len(list);
        build(c, call, to, n, |c, ty, at, i| {
            share(&c.tables.types, ty, body(list).add((n - 1 - i) * size), at);
            Ok(())
        })
    }),
    ("list.sort", |c, call, a, to| unsafe {
        let (item, list) = list(&c.tables.types, call, a, 0)?;
        if let Kind::Int = c.tables.types.get(item).kind {
            let new = lists::with_room(c, item, len(list))?;
            copy(body(list), body(new), len(list) * 8);
            std::slice::from_raw_parts_mut(body(new).cast::<i64>(), len(list)).sort_unstable();
            set_len(new, len(list));
            put_pointer(to, 0, new);
            return Ok(true);
        }
        let order = sort(&c.tables.types, item, body(list), len(list))?;
        put_pointer(to, 0, gather(c, list, item, &order)?);
        Ok(true)
    }),
    ("list.unique", unique),
    ("list.flatten", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let (inner, lists) = list(types, call, a, 0)?;
        let item = item_of(types, inner)?;
        let all = (0..len(lists)).map(|i| pointer(body(lists), i as i32 * 8));
        let count = all.clone().map(|list| len(list)).sum();
        if count > MAX_ITEMS || len(lists) > MAX_ITEMS {
            return Ok(false);
        }
        c.fits_items(count)?;
        let new = lists::with_room(c, item, count)?;
        all.for_each(|list| lists::extend(types, new, item, body(list), len(list)));
        put_pointer(to, 0, new);
        Ok(true)
    }),
    ("list.join", join),
    ("list.sum", sum),
    ("list.min", |c, call, a, to| unsafe { extreme(c, call, a, to, Ordering::Less) }),
    ("list.max", |c, call, a, to| unsafe { extreme(c, call, a, to, Ordering::Greater) }),
    ("list.zip", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let ((x, xs), (y, ys)) = (list(types, call, a, 0)?, list(types, call, a, 1)?);
        let (x_size, y_size) = (types.get(x).size as usize, types.get(y).size as usize);
        build(c, call, to, len(xs).min(len(ys)), |c, ty, at, i| {
            pair(c, ty, at, |types, first, second, at| {
                share(types, x, body(xs).add(i * x_size), at.add(first.at as usize));
                share(types, y, body(ys).add(i * y_size), at.add(second.at as usize));
            })
        })
    }),
    ("list.enumerate", |c, call, a, to| unsafe {
        let (x, xs) = list(&c.tables.types, call, a, 0)?;
        let size = c.tables.types.get(x).size as usize;
        build(c, call, to, len(xs), |c, ty, at, i| {
            pair(c, ty, at, |types, first, second, at| {
                put(at, first.at as i32, i as u64);
                share(types, x, body(xs).add(i * size), at.add(second.at as usize));
            })
        })
    }),
    ("list.chunks", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let (item, list) = list(types, call, a, 0)?;
        let (size, step) = (types.get(item).size as usize, get(a, 8) as i64);
        if step < 1 {
            return Ok(false);
        }
        let step = step as usize;
        build(c, call, to, len(list).div_ceil(step), |c, _, at, i| {
            let from = i * step;
            let count = step.min(len(list) - from);
            let new = lists::with_room(c, item, count)?;
            lists::extend(&c.tables.types, new, item, body(list).add(from * size), count);
            put_pointer(at, 0, new);
            Ok(())
        })
    }),
    ("list.to_map", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let (item, list) = list(types, call, a, 0)?;
        let size = types.get(item).size as usize;
        // The pairs are in boxes when they are large.
        let row = if let Kind::Boxed(row) = types.get(item).kind { row } else { item };
        let Kind::Fields(f) = &types.get(row).kind else { return Ok(false) };
        put_pointer(to, 0, maps::with_room(c, maps::entry_of(types, call.result)?, len(list))?);
        for i in 0..len(list) {
            let (_, at) = open(types, item, body(list).add(i * size));
            let (key, value) = (at.add(f[0].at as usize), at.add(f[1].at as usize));
            if let Err(error) = insert(c, to, call.result, (f[0].ty, key), (f[1].ty, value)) {
                border::release(c, call.result, to);
                return Err(error);
            }
        }
        Ok(true)
    }),
    // Maps
    ("map.len", |_, _, a, to| unsafe { int(to, len(pointer(a, 0)) as i64) }),
    ("map.is_empty", |_, _, a, to| unsafe { boolean(to, len(pointer(a, 0)) == 0) }),
    ("map.get", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let found = entry(c, call, a)?;
        let (ty, at) = make(c, call.result, to)?;
        if let Some((value, from)) = found {
            share(types, value, from, border::some(types, ty, at));
        }
        Ok(true)
    }),
    ("map.has", |c, call, a, to| unsafe {
        let found = entry(c, call, a)?.is_some();
        boolean(to, found)
    }),
    ("map.keys", |c, call, a, to| unsafe { column(c, call, a, to, |key, _| key) }),
    ("map.values", |c, call, a, to| unsafe { column(c, call, a, to, |_, value| value) }),
    ("map.pairs", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let (map, of) = (pointer(a, 0), maps::entry_of(types, arg(types, call, a, 0).0)?);
        let ((key, value), size) = (maps::fields(types, of), types.get(of).size as usize);
        build(c, call, to, len(map), |c, ty, at, i| {
            let from = maps::entries(map).add(i * size);
            pair(c, ty, at, |types, first, second, at| {
                share(types, key.ty, from.add(key.at as usize), at.add(first.at as usize));
                share(types, value.ty, from.add(value.at as usize), at.add(second.at as usize));
            })
        })
    }),
    // Json
    ("json.get", |c, call, a, to| unsafe {
        let Value::Map(map) = &*json::value(pointer(a, 0)) else { return Ok(false) };
        let found = map.get(&Name(two(a))).filter(|v| !matches!(v, Value::Null)).cloned();
        let types = &c.tables.types;
        let (ty, at) = make(c, call.result, to)?;
        if let Some(found) = found {
            let found = json::new_json(c, found)?;
            put_pointer(border::some(types, ty, at), 0, found);
        }
        Ok(true)
    }),
    ("json.has", |_, _, a, to| unsafe {
        let Value::Map(map) = &*json::value(pointer(a, 0)) else { return Ok(false) };
        boolean(to, map.contains_key(&Name(two(a))))
    }),
    ("json.is_null", |_, _, a, to| unsafe { boolean(to, matches!(&*json::value(pointer(a, 0)), Value::Null)) }),
    ("json.int", |_, _, a, to| unsafe {
        let Value::Int(x) = &*json::value(pointer(a, 0)) else { return Ok(false) };
        int(to, *x)
    }),
    ("json.float", |_, _, a, to| unsafe {
        match &*json::value(pointer(a, 0)) {
            Value::Float(x) => float(to, *x),
            Value::Int(x) => float(to, *x as f64),
            _ => Ok(false),
        }
    }),
    ("json.bool", |_, _, a, to| unsafe {
        let Value::Bool(x) = &*json::value(pointer(a, 0)) else { return Ok(false) };
        boolean(to, *x)
    }),
    ("json.str", |c, _, a, to| unsafe {
        let Value::Str(x) = &*json::value(pointer(a, 0)) else { return Ok(false) };
        new_text(c, to, x)
    }),
    // Option and Result
    ("option.is_some", |c, call, a, to| unsafe {
        let there = held(c, call, a).1.is_some();
        boolean(to, there)
    }),
    ("option.is_none", |c, call, a, to| unsafe {
        let there = held(c, call, a).1.is_some();
        boolean(to, !there)
    }),
    ("option.or", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let from = held(c, call, a).1.unwrap_or(arg(types, call, a, 1).1);
        share(types, call.result, from, to);
        Ok(true)
    }),
    ("option.expect", |c, call, a, to| unsafe {
        let Some(from) = held(c, call, a).1 else { return Ok(false) };
        share(&c.tables.types, call.result, from, to);
        Ok(true)
    }),
    ("option.ok_or", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        match held(c, call, a) {
            (ty, Some(from)) => side(c, call, to, 0, ty, from),
            (_, None) => {
                let (ty, from) = arg(types, call, a, 1);
                side(c, call, to, 1, ty, from)
            }
        }
    }),
    ("result.is_ok", |c, call, a, to| unsafe {
        let good = result(c, call, a).0 == 0;
        boolean(to, good)
    }),
    ("result.is_err", |c, call, a, to| unsafe {
        let good = result(c, call, a).0 == 0;
        boolean(to, !good)
    }),
    ("result.or", |c, call, a, to| unsafe {
        let types = &c.tables.types;
        let (variant, _, from) = result(c, call, a);
        share(types, call.result, if variant == 0 { from } else { arg(types, call, a, 1).1 }, to);
        Ok(true)
    }),
    ("result.ok", |c, call, a, to| unsafe { half(c, call, a, to, 0) }),
    ("result.err", |c, call, a, to| unsafe { half(c, call, a, to, 1) }),
];

pub const CHANGES: &[(&str, Change)] = &[
    ("list.push", |c, call, ty, place, a, _| unsafe {
        let types = &c.tables.types;
        let (item, from) = arg(types, call, a, 0);
        let list = lists::own(c, place, ty, 1)?;
        lists::extend(types, list, item, from, 1);
        Ok(())
    }),
    ("list.pop", |c, call, ty, place, _, to| unsafe {
        let types = &c.tables.types;
        let (option, at) = make(c, call.result, to)?;
        let n = len(pointer(place, 0));
        if n > 0 {
            let list = lists::own(c, place, ty, 0).inspect_err(|_| memory::release_value(&mut c.heap, types, call.result, to))?;
            let size = types.get(item_of(types, ty)?).size as usize;
            copy(body(list).add((n - 1) * size), border::some(types, option, at), size);
            set_len(list, n - 1);
        }
        Ok(())
    }),
    ("list.insert", |c, call, ty, place, a, _| unsafe {
        let types = &c.tables.types;
        let ((_, at), (item, from)) = (arg(types, call, a, 0), arg(types, call, a, 1));
        let (at, n, size) = (get(at, 0) as i64, len(pointer(place, 0)), types.get(item).size as usize);
        if n >= MAX_ITEMS {
            return Err(too_large(MAX_ITEMS));
        }
        let i = usize::try_from(at).ok().filter(|i| *i <= n).ok_or_else(|| no_position(at, n))?;
        let list = lists::own(c, place, ty, 1)?;
        let there = body(list).add(i * size);
        std::ptr::copy(there, there.add(size), (n - i) * size);
        share(types, item, from, there);
        set_len(list, n + 1);
        Ok(())
    }),
    ("list.remove", |c, call, ty, place, a, to| unsafe {
        let types = &c.tables.types;
        let (at, n) = (get(arg(types, call, a, 0).1, 0) as i64, len(pointer(place, 0)));
        let i = lists::position(at, n).map_err(|_| no_position(at, n))?;
        let list = lists::own(c, place, ty, 0)?;
        let size = types.get(item_of(types, ty)?).size as usize;
        let there = body(list).add(i * size);
        copy(there, to, size);
        std::ptr::copy(there.add(size), there, (n - i - 1) * size);
        set_len(list, n - 1);
        Ok(())
    }),
    ("list.extend", |c, call, ty, place, a, _| unsafe {
        let types = &c.tables.types;
        let more = pointer(arg(types, call, a, 0).1, 0);
        let count = len(more);
        if len(pointer(place, 0)) + count > MAX_ITEMS {
            return Err(too_large(MAX_ITEMS));
        }
        let list = lists::own(c, place, ty, count)?;
        lists::extend(types, list, item_of(types, ty)?, body(more), count);
        Ok(())
    }),
    ("map.insert", |c, call, ty, place, a, _| unsafe {
        let types = &c.tables.types;
        let (key, value) = (arg(types, call, a, 0), arg(types, call, a, 1));
        insert(c, place, ty, key, value)?;
        if len(pointer(place, 0)) > MAX_ITEMS {
            return Err(too_large(MAX_ITEMS));
        }
        Ok(())
    }),
    ("map.remove", |c, call, ty, place, a, to| unsafe {
        let types = &c.tables.types;
        let entry = maps::entry_of(types, ty)?;
        let (option, at) = make(c, call.result, to)?;
        if let Some(i) = maps::find(types, c.seeds, pointer(place, 0), entry, arg(types, call, a, 0).1) {
            let map = maps::own(c, place, ty).inspect_err(|_| memory::release_value(&mut c.heap, types, call.result, to))?;
            let mut room = ROOM;
            let out = room.as_mut_ptr().cast::<u8>();
            maps::take(c, map, entry, i, out);
            let (key, value) = maps::fields(types, entry);
            copy(out.add(value.at as usize), border::some(types, option, at), types.get(value.ty).size as usize);
            memory::release_value(&mut c.heap, types, key.ty, out.add(key.at as usize));
        }
        Ok(())
    }),
];

/// Room for an entry of a map: two values of at most 16 parts, each of at most 8 bytes
const ROOM: [u64; 2 * crate::layout::MAX_PARTS] = [0; 2 * crate::layout::MAX_PARTS];

fn no_position(at: i64, len: usize) -> Fault {
    error("R002", format!("no position {at} in a list of {len}"))
}

/// Type and address of an argument.
#[inline(always)]
unsafe fn arg(types: &Types, call: &Call, args: At, i: usize) -> (Ty, At) {
    match &types.get(call.args).kind {
        Kind::Fields(fields) => (fields[i].ty, unsafe { args.add(fields[i].at as usize) }),
        _ => unreachable!("arguments are fields"),
    }
}

/// An argument that is a list: the type of its items, and the list.
unsafe fn list(types: &Types, call: &Call, args: At, i: usize) -> Result<(Ty, At), Fault> {
    let (ty, at) = unsafe { arg(types, call, args, i) };
    Ok((item_of(types, ty)?, unsafe { pointer(at, 0) }))
}

unsafe fn one<'a>(args: At) -> &'a str {
    unsafe { text(pointer(args, 0)) }
}
unsafe fn two<'a>(args: At) -> &'a str {
    unsafe { text(pointer(args, 8)) }
}

unsafe fn int(to: At, x: i64) -> Done {
    unsafe { put(to, 0, x as u64) };
    Ok(true)
}
unsafe fn float(to: At, x: f64) -> Done {
    unsafe { put(to, 0, x.to_bits()) };
    Ok(true)
}
unsafe fn boolean(to: At, x: bool) -> Done {
    unsafe { to.write(x as u8) };
    Ok(true)
}

unsafe fn whole(to: At, x: f64) -> Done {
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if !(-LIMIT..LIMIT).contains(&x) {
        return Ok(false);
    }
    unsafe { int(to, x as i64) }
}

unsafe fn new_text(c: &mut Context, to: At, text: &str) -> Done {
    unsafe { put_pointer(to, 0, new_str(c, text)?) };
    Ok(true)
}

/// The text itself when the function changes nothing.
unsafe fn part(c: &mut Context, args: At, to: At, cut: fn(&str) -> &str) -> Done {
    unsafe {
        let whole = pointer(args, 0);
        let part = cut(text(whole));
        if part.len() == len(whole) {
            retain(whole);
            put_pointer(to, 0, whole);
            return Ok(true);
        }
        new_text(c, to, part)
    }
}

unsafe fn some_text(c: &mut Context, call: &Call, to: At, text: Option<&str>) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (ty, at) = make(c, call.result, to)?;
        if let Some(text) = text {
            let text = new_str(c, text)?;
            put_pointer(border::some(types, ty, at), 0, text);
        }
    }
    Ok(true)
}

/// A list of texts, whose number is not known before.
unsafe fn texts<'a>(c: &mut Context, call: &Call, to: At, parts: impl Iterator<Item = &'a str>) -> Done {
    let item = item_of(&c.tables.types, call.result)?;
    unsafe {
        put_pointer(to, 0, lists::with_room(c, item, parts.size_hint().0.min(MAX_ITEMS))?);
        for (i, part) in parts.enumerate() {
            let mut add = || -> Result<(), Fault> {
                if i >= MAX_ITEMS {
                    return Err(too_large(MAX_ITEMS));
                }
                let list = lists::own(c, to, call.result, 1)?;
                put_pointer(body(list), i as i32 * 8, new_str(c, part)?);
                set_len(list, i + 1);
                Ok(())
            };
            if let Err(error) = add() {
                border::release(c, call.result, to);
                return Err(error);
            }
        }
    }
    Ok(true)
}

/// The result is a list of `count` items. Each one is made by `each` in room that is all zeros.
unsafe fn build(
    c: &mut Context,
    call: &Call,
    to: At,
    count: usize,
    mut each: impl FnMut(&mut Context, Ty, At, usize) -> Result<(), Fault>,
) -> Done {
    let types = &c.tables.types;
    let item = item_of(types, call.result)?;
    let size = types.get(item).size as usize;
    let list = lists::with_room(c, item, count)?;
    unsafe {
        for i in 0..count {
            let at = body(list).add(i * size);
            at.write_bytes(0, size);
            let done = each(c, item, at, i);
            set_len(list, i + 1);
            if let Err(error) = done {
                memory::release(&mut c.heap, types, list, call.result);
                return Err(error);
            }
        }
        put_pointer(to, 0, list);
    }
    Ok(true)
}

/// A tuple of two, which can be in a box. `fill` writes both.
unsafe fn pair(c: &mut Context, ty: Ty, at: At, fill: impl FnOnce(&Types, Field, Field, At)) -> Result<(), Fault> {
    let types = &c.tables.types;
    let (row, at) = unsafe { make(c, ty, at)? };
    let Kind::Fields(f) = &types.get(row).kind else { return Err(crate::words::fault("a pair")) };
    fill(types, f[0], f[1], at);
    Ok(())
}

/// `min(a, b)` and `max(a, b)`: the first one when they are equal
unsafe fn pick(c: &mut Context, call: &Call, args: At, to: At, wanted: Ordering) -> Done {
    let types = &c.tables.types;
    unsafe {
        let ((ty, a), (_, b)) = (arg(types, call, args, 0), arg(types, call, args, 1));
        share(types, ty, if sorted(types, ty, b, a) == wanted { b } else { a }, to);
    }
    Ok(true)
}

/// Some of the item at a position, or None
unsafe fn item(c: &mut Context, call: &Call, args: At, to: At, at: impl FnOnce(usize) -> Option<usize>) -> Done {
    unsafe {
        let (item, list) = list(&c.tables.types, call, args, 0)?;
        lists::write_item(c, list, item, at(len(list)), call.result, to)?;
    }
    Ok(true)
}

unsafe fn index_of(c: &mut Context, call: &Call, args: At) -> Result<Option<usize>, Fault> {
    let types = &c.tables.types;
    unsafe {
        let ((item, list), (_, wanted)) = (list(types, call, args, 0)?, arg(types, call, args, 1));
        let size = types.get(item).size as usize;
        Ok((0..len(list)).find(|i| same(types, c.seeds, item, body(list).add(i * size), wanted)))
    }
}

/// A part from and up to a position. The whole list is not copied.
unsafe fn cut(c: &mut Context, call: &Call, args: At, to: At, cut: fn(usize, usize) -> (usize, usize)) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (item, list) = list(types, call, args, 0)?;
        let Ok(n) = usize::try_from(get(args, 8) as i64) else { return Ok(false) };
        let (from, until) = cut(len(list), n);
        if until - from == len(list) {
            retain(list);
            put_pointer(to, 0, list);
            return Ok(true);
        }
        let new = lists::with_room(c, item, until - from)?;
        lists::extend(types, new, item, body(list).add(from * types.get(item).size as usize), until - from);
        put_pointer(to, 0, new);
    }
    Ok(true)
}

/// Keeps the first of each. What has no hash here goes to std.
unsafe fn unique(c: &mut Context, call: &Call, args: At, to: At) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (item, list) = list(types, call, args, 0)?;
        let (n, size) = (len(list), types.get(item).size as usize);
        if n > u32::MAX as usize / 2 {
            return Ok(false);
        }
        let bits = (n * 2).next_power_of_two().ilog2().max(4) as u64;
        let mut table = vec![0u64; 1 << bits];
        let words = table.as_mut_ptr();
        let mut kept: Vec<u32> = vec![];
        for i in 0..n {
            let at = body(list).add(i * size);
            let Some(h) = hash(types, c.seeds, c.seeds[0], item, at) else { return Ok(false) };
            // What is not equal to itself, because a part is not a number, is not equal to anything that comes later either.
            if same(types, c.seeds, item, at, at) {
                let (place, found) =
                    maps::probe(words.cast(), bits, h >> 32, |k| same(types, c.seeds, item, at, body(list).add(kept[k] as usize * size)));
                if found.is_some() {
                    continue;
                }
                words.add(place).write(h >> 32 << 32 | (kept.len() as u64 + 1));
            }
            kept.push(i as u32);
        }
        put_pointer(to, 0, gather(c, list, item, &kept)?);
    }
    Ok(true)
}

unsafe fn join(c: &mut Context, _: &Call, args: At, to: At) -> Done {
    unsafe {
        let (list, between) = (pointer(args, 0), pointer(args, 8));
        let part = |i: usize| pointer(body(list), i as i32 * 8);
        let all = (0..len(list)).fold(len(between).saturating_mul(len(list).saturating_sub(1)), |all, i| all.saturating_add(len(part(i))));
        if all > MAX_BYTES || len(list) > MAX_ITEMS {
            return Ok(false);
        }
        c.fits_bytes(all)?;
        let mut out = memory::object(&mut c.heap, all)?;
        set_cap(out, c.heap.room(out) - HEAD);
        for i in 0..len(list) {
            if i > 0 {
                out = append(c, out, bytes(between), info(between))?;
            }
            out = append(c, out, bytes(part(i)), info(part(i)))?;
        }
        put_pointer(to, 0, out);
    }
    Ok(true)
}

unsafe fn sum(c: &mut Context, call: &Call, args: At, to: At) -> Done {
    unsafe {
        let (item, list) = list(&c.tables.types, call, args, 0)?;
        match c.tables.types.get(item).kind {
            Kind::Int => {
                let items = std::slice::from_raw_parts(body(list).cast::<i64>(), len(list));
                items.iter().try_fold(0i64, |sum, x| sum.checked_add(*x)).map_or(Ok(false), |sum| int(to, sum))
            }
            Kind::Float => {
                let items = std::slice::from_raw_parts(body(list).cast::<f64>(), len(list));
                float(to, items.iter().fold(0.0, |sum, x| sum + x))
            }
            _ => Ok(false),
        }
    }
}

unsafe fn extreme(c: &mut Context, call: &Call, args: At, to: At, wanted: Ordering) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (item, list) = list(types, call, args, 0)?;
        lists::write_item(c, list, item, best(types, item, body(list), len(list), wanted), call.result, to)?;
    }
    Ok(true)
}

/// Copies a key and a value into the map at this place.
unsafe fn insert(c: &mut Context, place: At, ty: Ty, key: (Ty, At), value: (Ty, At)) -> Result<(), Fault> {
    let types = &c.tables.types;
    let (mut k, mut v) = (ROOM, ROOM);
    unsafe {
        share(types, key.0, key.1, k.as_mut_ptr().cast());
        share(types, value.0, value.1, v.as_mut_ptr().cast());
        maps::set(c, place, ty, k.as_mut_ptr().cast(), v.as_mut_ptr().cast())
    }
}

/// Type and address of the value of a key
unsafe fn entry(c: &mut Context, call: &Call, args: At) -> Result<Option<(Ty, At)>, Fault> {
    let types = &c.tables.types;
    unsafe {
        let ((ty, map), (_, key)) = (arg(types, call, args, 0), arg(types, call, args, 1));
        let (map, entry) = (pointer(map, 0), maps::entry_of(types, ty)?);
        let value = maps::fields(types, entry).1;
        let found = maps::find(types, c.seeds, map, entry, key);
        Ok(found.map(|i| (value.ty, maps::entries(map).add(i * types.get(entry).size as usize + value.at as usize))))
    }
}

/// All keys or all values of a map
unsafe fn column(c: &mut Context, call: &Call, args: At, to: At, which: fn(Field, Field) -> Field) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (map, of) = (pointer(args, 0), maps::entry_of(types, arg(types, call, args, 0).0)?);
        let (key, value) = maps::fields(types, of);
        let (field, size) = (which(key, value), types.get(of).size as usize);
        build(c, call, to, len(map), |c, ty, at, i| {
            share(&c.tables.types, ty, maps::entries(map).add(i * size + field.at as usize), at);
            Ok(())
        })
    }
}

/// What the first argument, an Option, holds: its type, and the address when it is there
unsafe fn held(c: &Context, call: &Call, args: At) -> (Ty, Option<At>) {
    let types = &c.tables.types;
    unsafe {
        let (ty, at) = arg(types, call, args, 0);
        let (ty, at) = open(types, ty, at);
        match &types.get(ty).kind {
            Kind::Option { item, .. } => (item.ty, border::option(types, ty, at)),
            _ => (ty, None),
        }
    }
}

/// What the first argument, a Result, is: 0 for Ok and 1 for Err, and type and address of what it holds
unsafe fn result(c: &Context, call: &Call, args: At) -> (u32, Ty, At) {
    let types = &c.tables.types;
    unsafe {
        let (ty, at) = arg(types, call, args, 0);
        let (ty, at) = open(types, ty, at);
        let Kind::Variants(variants) = &types.get(ty).kind else { unreachable!("the argument is a Result") };
        let variant = at.cast::<u32>().read();
        let field = variants[variant as usize][0];
        (variant, field.ty, at.add(field.at as usize))
    }
}

/// `result.ok` and `result.err`
unsafe fn half(c: &mut Context, call: &Call, args: At, to: At, wanted: u32) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (variant, ty, from) = result(c, call, args);
        let (option, at) = make(c, call.result, to)?;
        if variant == wanted {
            share(types, ty, from, border::some(types, option, at));
        }
    }
    Ok(true)
}

/// Makes a Result with a copy of this value.
unsafe fn side(c: &mut Context, call: &Call, to: At, variant: u32, ty: Ty, from: At) -> Done {
    let types = &c.tables.types;
    unsafe {
        let (row, at) = make(c, call.result, to)?;
        let Kind::Variants(variants) = &types.get(row).kind else { return Err(crate::words::fault("a Result")) };
        at.cast::<u32>().write(variant);
        share(types, ty, from, at.add(variants[variant as usize][0].at as usize));
    }
    Ok(true)
}
