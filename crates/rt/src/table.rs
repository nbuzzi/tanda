//! The functions of `tanda_ir::abi::TABLE`, in its order. docs/ir.md says how they are called.
//!
//! What stands in the table for compiled code is one small function for each position, `at::<I>`. It looks up the work at that position,
//! and takes care of everything that is the same for all: errors, panics and leaving.
use crate::heap::{bytes, len, retain, text, write};
use crate::map::{Text, Whole};
use crate::run::{Context, Rt};
use crate::value::{self, error, no_int, no_item, show, Fault};
use std::cmp::Ordering;
use std::panic::{catch_unwind, AssertUnwindSafe};
use tanda_core::ast::BinOp;
use tanda_core::{Type, Value};
use tanda_ir::abi::{Function, Pair, TABLE};
use tanda_ir::{ITEMS, LEN};

type Res = Result<Pair, Fault>;

struct Work {
    name: &'static str,
    /// Which argument is the place for its errors
    site: Option<usize>,
    run: fn(&Rt, [u64; 5]) -> Res,
}

const fn work(name: &'static str, run: fn(&Rt, [u64; 5]) -> Res) -> Work {
    Work { name, site: None, run }
}
const fn sited(name: &'static str, site: usize, run: fn(&Rt, [u64; 5]) -> Res) -> Work {
    Work { name, site: Some(site), run }
}

// SAFETY of all that follows: an argument that the table calls a pointer is a block of that kind, and the words of a value fit its type.
// Who calls the table promises it: `lower`, and the verifier of the IR as far as it can.

const WORK: [Work; TABLE.len()] = [
    // Blocks
    work("free", |rt, [p, ..]| {
        unsafe { rt.run.heap.free(ptr(p)) };
        Ok(NOTHING)
    }),
    work("block_new", |rt, [kind, ..]| rt.run.heap.new_box(kind as u32).map(one)),
    work("block_own", |rt, [p, ..]| {
        rt.copies_map(ptr(p));
        unsafe { rt.run.heap.own_box(ptr(p)) }.map(one)
    }),
    work("constant", |rt, [id, ..]| {
        let words = rt.run.constant(id as u32)?;
        unsafe { crate::convert::retain_words(rt.run.parts(rt.run.tables.constants[id as usize].1), words) };
        rt.put(0, words);
        Ok(NOTHING)
    }),
    // Limits
    sited("look", 1, |rt, [n, ..]| rt.look_after(n).map(|()| NOTHING)),
    sited("too_deep", 0, |rt, _| Err(error("R009", format!("more than {} calls inside of each other", rt.run.limits.depth)))),
    // Errors
    sited("fail_int", 3, |_, [op, a, b, ..]| {
        let op = [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div, BinOp::Rem][op as usize];
        Err(no_int(op, a as i64, b as i64))
    }),
    sited("fail_text", 1, |_, [message, ..]| Err(error("R008", unsafe { text(ptr(message)) }))),
    sited("fail_none", 0, |_, _| Err(error("R008", "there is no value here, it is None"))),
    sited("fail_err", 1, |rt, [ty, ..]| {
        let [value] = values(rt, ty, 0);
        Err(error("R008", tanda_std::text(&value)))
    }),
    sited("fail_index", 2, |_, [at, n, ..]| Err(no_item(at as i64, n as usize))),
    sited("fail_check", 1, fail_check),
    // try
    work("savepoint", |rt, _| Ok(Pair { a: rt.run.host.savepoint() as u64, b: 0 })),
    work("catch", catch),
    // Lists
    work("list_new", |rt, [kind, room, ..]| rt.run.heap.new_list(kind as u32, room as usize).map(one)),
    work("list_own", |rt, [list, ..]| {
        let (list, copied) = unsafe { rt.run.heap.own_list(ptr(list), 0) }?;
        rt.hurry(copied / 32);
        Ok(one(list))
    }),
    sited("list_room", 2, |rt, [list, more, ..]| {
        let list = taken(rt, list, |list| unsafe { rt.few_enough(len(list).saturating_add(more as usize)) })?;
        let (list, copied) = unsafe { rt.run.heap.own_list(list, more as usize) }?;
        rt.hurry(copied / 32);
        Ok(good(list))
    }),
    sited("list_extend", 2, |rt, [list, other, ..]| unsafe {
        let n = len(ptr(other));
        let list = taken(rt, list, |list| rt.few_enough(len(list) + n))?;
        let (list, copied) = rt.run.heap.own_list(list, n)?;
        rt.run.heap.extend(list, ptr(other));
        rt.hurry(copied / 32);
        Ok(good(list))
    }),
    sited("list_range", 3, |rt, [kind, from, to, _, costs]| {
        let (from, to) = (from as i64, to as i64);
        let n = to.saturating_sub(from).max(0) as usize;
        rt.few_enough(n)?;
        rt.hurry(n / 32);
        if costs != 0 {
            rt.pay(n / 32)?;
        }
        let list = rt.run.heap.new_list(kind as u32, n)?;
        unsafe {
            let items = list.add(ITEMS as usize).cast::<i64>();
            (0..n).for_each(|i| items.add(i).write(from + i as i64));
            write(list, LEN, n as u64);
        }
        Ok(good(list))
    }),
    // Texts
    sited("text_add", 2, |rt, [text, other, ..]| unsafe {
        let n = len(ptr(other));
        let text = taken(rt, text, |text| rt.short_enough(len(text) + n))?;
        let (text, copied) = rt.run.heap.add(text, ptr(other))?;
        rt.hurry(copied / 1024);
        Ok(good(text))
    }),
    sited("text_join", 2, |rt, [n, costs, ..]| unsafe { crate::text::build(rt, n, 0, costs) }.map(good)),
    work("text_equal", |_, [a, b, ..]| Ok(truth(unsafe { bytes(ptr(a)) == bytes(ptr(b)) }))),
    work("next_char", |rt, [p, at, ..]| {
        let (bytes, start) = unsafe { (bytes(ptr(p)), at as usize) };
        let Some(first) = bytes.get(start) else { return Ok(Pair { a: 0, b: at }) };
        let size = match first {
            0..0x80 => 1,
            0x80..0xe0 => 2,
            0xe0..0xf0 => 3,
            _ => 4,
        };
        let new = rt.run.heap.new_text(&bytes[start..start + size])?;
        Ok(Pair { a: new as u64, b: at + size as u64 })
    }),
    // Any type
    sited("equal", 1, |rt, [ty, ..]| {
        if let Some((a, b, cost)) = two_texts(rt, ty) {
            rt.pay(cost)?;
            return Ok(Pair { a: 0, b: u64::from(a == b) });
        }
        let [a, b] = words(rt, ty);
        let (equal, cost) = unsafe { (rt.run.equal(ty as u32, &a, &b), lighter(rt, ty, &a, &b)) };
        rt.pay(cost)?;
        Ok(Pair { a: 0, b: u64::from(equal) })
    }),
    sited("order", 1, |rt, [ty, ..]| {
        let (order, cost) = if let Some((a, b, cost)) = two_texts(rt, ty) {
            (Some(a.cmp(b)), cost)
        } else {
            let [a, b] = words(rt, ty);
            unsafe { (rt.run.order(ty as u32, &a, &b), lighter(rt, ty, &a, &b)) }
        };
        rt.hurry(0);
        rt.pay(cost)?;
        let b = match order {
            Some(Ordering::Less) => 0,
            Some(Ordering::Equal) => 1,
            Some(Ordering::Greater) => 2,
            None => 3,
        };
        Ok(Pair { a: 0, b })
    }),
    work("same", |rt, [ty, ..]| {
        let [a, b] = words(rt, ty);
        Ok(truth(unsafe { rt.run.equal(ty as u32, &a, &b) }))
    }),
    work("show", |rt, [ty, ..]| shown(rt, ty).map(one)),
    sited("format", 2, |rt, [ty, format, ..]| {
        let [value] = values(rt, ty, 0);
        let shown = tanda_std::format(&value, unsafe { text(ptr(format)) })?;
        rt.hurry(shown.len() / 1024);
        rt.run.heap.new_text(shown.as_bytes()).map(good)
    }),
    sited("print", 1, |rt, [ty, ..]| {
        let [value] = words(rt, ty);
        let line = shown(rt, ty)?;
        unsafe {
            rt.run.host.print(text(line));
            rt.run.heap.release(line);
            rt.pay(rt.run.weight(ty as u32, &value))?;
        }
        Ok(NOTHING)
    }),
    work("float_rem", |_, [a, b, ..]| Ok(Pair { a: (f64::from_bits(a) % f64::from_bits(b)).to_bits(), b: 0 })),
    // Everything else
    sited("call", 1, |rt, [id, ..]| {
        if let Some(words) = rt.quick(id)? {
            rt.put(0, &words);
            return Ok(NOTHING);
        }
        rt.put(0, &rt.call(id)?);
        Ok(NOTHING)
    }),
    sited("change", 1, |rt, [id, site, ..]| {
        let call = rt.call_of(id);
        let (place, result) = rt.change(id);
        rt.put(0, &place);
        match result {
            Ok(words) => {
                rt.put(place.len(), &words);
                Ok(NOTHING)
            }
            Err(error) => {
                rt.put(place.len(), &vec![0; rt.run.width(call.result)]);
                rt.record(error, Some(site));
                Ok(FAILED)
            }
        }
    }),
    sited("text_build", 3, |rt, [n, marks, costs, ..]| unsafe { crate::text::build(rt, n, marks, costs) }.map(good)),
    sited("text_grow", 4, |rt, [text, n, marks, inside, _]| {
        let inside = (inside as i64 >= 0).then_some(inside);
        unsafe { crate::text::grow(rt, ptr(text), n, marks, inside) }.map(good)
    }),
    // Maps
    work("map_new", |rt, [kind, entries, ..]| rt.run.heap.new_map(kind as u32, entries as usize).map(one)),
    work("map_int", |rt, [map, key, ..]| Ok(place(unsafe { rt.run.heap.map_get(ptr(map), &Whole(key)) }))),
    work("map_text", |rt, [map, key, ..]| {
        rt.long_key(ptr(key));
        Ok(place(unsafe { rt.run.heap.map_get(ptr(map), &Text(ptr(key))) }))
    }),
    work("map_find", |rt, [map, ..]| Ok(place(unsafe { rt.run.heap.map_get(ptr(map), &rt.key_in_area(ptr(map))) }))),
    sited("map_put_int", 3, |rt, [map, key, most, ..]| unsafe {
        rt.run.heap.map_put(ptr(map), &Whole(key), rt.entries_at_most(most)).map(good)
    }),
    sited("map_put_text", 3, |rt, [map, key, most, ..]| {
        rt.long_key(ptr(key));
        unsafe { rt.run.heap.map_put(ptr(map), &Text(ptr(key)), rt.entries_at_most(most)).map(good) }
    }),
    sited("map_put", 2, |rt, [map, most, ..]| unsafe {
        rt.run.heap.map_put(ptr(map), &rt.key_in_area(ptr(map)), rt.entries_at_most(most)).map(good)
    }),
    sited("fail_key", 2, |rt, [ty, map, ..]| Err(rt.no_key(ty as u32, ptr(map)))),
];

const NOTHING: Pair = Pair { a: 0, b: 0 };
const FAILED: Pair = Pair { a: 1, b: 0 };

fn ptr(word: u64) -> *mut u8 {
    word as *mut u8
}
/// The only result
fn one(p: *mut u8) -> Pair {
    Pair { a: p as u64, b: 0 }
}
/// The result after a status
fn good(p: *mut u8) -> Pair {
    Pair { a: 0, b: p as u64 }
}
fn truth(yes: bool) -> Pair {
    Pair { a: u64::from(yes), b: 0 }
}

/// Whether there is a place, and which
fn place(value: Option<*mut u8>) -> Pair {
    Pair { a: u64::from(value.is_some()), b: value.map_or(0, |p| p as u64) }
}

/// A block that is handed over. When the condition does not hold, it is released.
fn taken(rt: &Rt, p: u64, fine: impl FnOnce(*mut u8) -> Result<(), Fault>) -> Result<*mut u8, Fault> {
    let p = ptr(p);
    match fine(p) {
        Ok(()) => Ok(p),
        Err(error) => {
            unsafe { rt.run.heap.release(p) };
            Err(error)
        }
    }
}

/// Values of this type that stand in the area
fn words<const N: usize>(rt: &Rt, ty: u64) -> [Vec<u64>; N] {
    let n = rt.run.width(ty as u32);
    std::array::from_fn(|i| rt.area(n * N)[i * n..(i + 1) * n].to_vec())
}

/// The same in the form of the interpreter, from this word on
fn values<const N: usize>(rt: &Rt, ty: u64, from: usize) -> [Value; N] {
    let n = rt.run.width(ty as u32);
    std::array::from_fn(|i| unsafe { rt.run.to_value(ty as u32, &rt.area(from + n * N)[from + i * n..from + (i + 1) * n]) })
}

/// The bytes of two texts in the area, and what comparing them costs. None for values of another type.
fn two_texts<'a>(rt: &'a Rt, ty: u64) -> Option<(&'a [u8], &'a [u8], usize)> {
    if !matches!(rt.run.entry(ty as u32).ty, Type::Str | Type::Bytes) {
        return None;
    }
    let both = rt.area(2);
    let (a, b) = unsafe { (bytes(ptr(both[0])), bytes(ptr(both[1]))) };
    Some((a, b, a.len().min(b.len()) / 1024))
}

unsafe fn lighter(rt: &Rt, ty: u64, a: &[u64], b: &[u64]) -> usize {
    rt.run.weight(ty as u32, a).min(rt.run.weight(ty as u32, b))
}

/// The text of the value in the area, as an f-string shows it
fn shown(rt: &Rt, ty: u64) -> Result<*mut u8, Fault> {
    if rt.run.entry(ty as u32).ty == Type::Str {
        let p = ptr(rt.area(1)[0]);
        unsafe { retain(p) };
        return Ok(p);
    }
    if let Some(new) = unsafe { crate::text::shown(rt, &rt.run.entry(ty as u32).ty) } {
        return new;
    }
    let [value] = values(rt, ty, 0);
    let shown = tanda_std::text(&value);
    rt.hurry(shown.len() / 1024);
    rt.run.heap.new_text(shown.as_bytes())
}

fn fail_check(rt: &Rt, [id, ..]: [u64; 5]) -> Res {
    let check = &rt.run.tables.checks[id as usize];
    let mut msg = if check.code == "R005" { format!("assert {}", check.text) } else { check.text.to_string() };
    let mut at = 0;
    if let Some(ty) = check.sides {
        let [a, b] = values(rt, u64::from(ty), 0);
        msg.push_str(&format!(": left is {}, right is {}", show(&a), show(&b)));
        at = 2 * rt.run.width(ty);
    }
    if check.message {
        msg = format!("{} ({msg})", unsafe { text(ptr(rt.area(at + 1)[at])) });
    }
    Err(error(check.code, msg))
}

/// Takes back the files, and gives the message. An error that `try` does not catch, or a worse one, stays.
fn catch(rt: &Rt, [savepoint, ..]: [u64; 5]) -> Res {
    let Some(error) = rt.take_error() else { return Err(value::fault("an error")) };
    if error.code == "R009" {
        return Err(error);
    }
    if let Err(mut worse) = rt.run.host.rollback(savepoint as usize) {
        worse.span = worse.span.or(error.span);
        return Err(worse.into());
    }
    rt.run.heap.new_text(error.msg.as_bytes()).map(good)
}

// How compiled code gets there

/// The addresses, in the order of the table
pub static FUNCTIONS: [Function; TABLE.len()] = functions();

macro_rules! positions {
    ($($i:literal)*) => { [$(at::<$i>),*] };
}

const fn functions() -> [Function; TABLE.len()] {
    positions!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41)
}

#[cfg(target_arch = "x86_64")]
unsafe extern "sysv64-unwind" fn at<const I: usize>(context: *mut u8, a: u64, b: u64, c: u64, d: u64, e: u64) -> Pair {
    run(I, &WORK[I], context, [a, b, c, d, e])
}
#[cfg(not(target_arch = "x86_64"))]
unsafe extern "C-unwind" fn at<const I: usize>(context: *mut u8, a: u64, b: u64, c: u64, d: u64, e: u64) -> Pair {
    run(I, &WORK[I], context, [a, b, c, d, e])
}

#[inline(always)]
unsafe fn run(i: usize, work: &Work, context: *mut u8, args: [u64; 5]) -> Pair {
    let rt = Rt::of(context);
    match catch_unwind(AssertUnwindSafe(|| (work.run)(&rt, args))) {
        Ok(Ok(pair)) => pair,
        Ok(Err(fault)) => failed(&rt, i, args, fault, work.site.map(|at| args[at])),
        Err(panic) => {
            let what = match panic.downcast_ref::<String>() {
                Some(text) => text.clone(),
                None => panic.downcast_ref::<&str>().unwrap_or(&"unknown").to_string(),
            };
            // It must not end a second time, now outside of what catches it.
            std::mem::forget(panic);
            // The words of the command for its own mistakes, which have no place in the program.
            failed(&rt, i, args, error("R009", format!("error inside of tanda: {what}")), None)
        }
    }
}

#[cold]
fn failed(rt: &Rt, i: usize, args: [u64; 5], fault: Fault, site: Option<u64>) -> Pair {
    rt.record(fault, site);
    if !TABLE[i].fails {
        rt.leave();
    }
    if TABLE[i].more_results {
        // Nothing here may panic: what the number says may be the mistake.
        let Some(call) = rt.run.tables.calls.get(args[0] as usize) else { return FAILED };
        rt.put(0, &vec![0; call.place.iter().chain([&call.result]).map(|ty| rt.run.width(*ty)).sum()]);
    }
    FAILED
}

const _: () = {
    // Only what can fail has a place for its errors. A test compares the names.
    let mut i = 0;
    while i < TABLE.len() {
        assert!((TABLE[i].fails || WORK[i].site.is_none()) && !WORK[i].name.is_empty());
        i += 1;
    }
    assert!(size_of::<Context>() == tanda_ir::abi::AREA as usize);
};

/// To compare them with those of the table
#[cfg(test)]
pub fn names() -> impl Iterator<Item = &'static str> {
    WORK.iter().map(|w| w.name)
}
