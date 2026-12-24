//! Every function of the table, called with the words that generated code hands over, next to a model made of `tanda_core::Value`: random
//! operations on lists, maps and texts that share their parts, and the words of errors from programs that the interpreter runs.
//! Freed memory is watched, and at the end nothing may be left.
mod common;
use common::*;
use std::cmp::Ordering;
use std::sync::Arc;
use tanda_core::types::parse;
use tanda_core::value::{Key, Map};
use tanda_core::{Error, Type, Value};
use tanda_ir::object::{BODY, LEN};
use tanda_rt::layout::{Kind, Ty};
use tanda_rt::object::{self, At};
use tanda_rt::{maps, Check, Context, Limits, Tables};

fn turns(usual: u64) -> u64 {
    usual * std::env::var("TURNS").map_or(1, |t| t.parse().unwrap())
}

#[track_caller]
/// Runs with new tables, then looks whether memory is left.
fn with<T>(tables: &Tables, limits: Limits, run: impl FnOnce(&mut Context) -> T) -> T {
    let host = Memory::default();
    let mut c = Context::new(&limits, tables, &host);
    c.heap.watch();
    let out = run(&mut c);
    c.check_memory().unwrap();
    out
}

fn tables(types: &[&Type]) -> (Tables, Vec<Ty>) {
    let mut tables = Tables::default();
    let ids = types.iter().map(|t| tables.types.add(t)).collect();
    (tables, ids)
}

/// An object as the value that it is
fn of_object(c: &mut Context, ty: Ty, object: u64) -> Value {
    unsafe { tanda_rt::border::read(c, ty, (&raw const object).cast()) }
}

fn retain(object: u64) {
    unsafe { object::retain(object as At) }
}

/// An owner to give away. When the same object is lent in the same call, the variable needs one of its own.
fn given(object: u64, lent: bool) -> u64 {
    if lent {
        retain(object);
    }
    object
}

fn check_same(got: &Value, want: &Value, about: &str) {
    assert!(same(got, want), "{about}: {got:?}, not {want:?}");
}

#[test]
fn values_come_back() {
    for (i, ty) in types().iter().enumerate() {
        let (tables, ids) = tables(&[ty]);
        for turn in 0..turns(60) {
            let want = Random(turn * 100 + i as u64).value(ty);
            with(&tables, limits(), |c| {
                let mut at = put(c, ids[0], &want);
                check_same(&look(c, ids[0], &mut at), &want, "read");
                check_same(&take(c, ids[0], &mut at), &want, "read again");
            });
        }
    }
}

/// `<` as the interpreter has it: a Float that is not a number has no order in lists and tuples.
fn order(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
            let first = a.iter().zip(b.iter()).map(|(a, b)| order(a, b)).find(|o| *o != Some(Ordering::Equal));
            first.unwrap_or(Some(a.len().cmp(&b.len())))
        }
        _ => Some(a.order(b)),
    }
}

#[test]
fn values_compare_as_in_the_interpreter() {
    let mut seen = [0; 4];
    for (i, ty) in types().iter().enumerate() {
        let (tables, ids) = tables(&[ty]);
        for turn in 0..turns(150) {
            let mut r = Random(turn * 100 + i as u64);
            let a = r.value(ty);
            let b = if r.below(3) == 0 { a.clone() } else { r.value(ty) };
            with(&tables, limits(), |c| {
                let (mut x, mut y) = (put(c, ids[0], &a), put(c, ids[0], &b));
                let args = [at(&mut x), at(&mut y), ids[0] as u64];
                assert_eq!(call(c, "equal", &args), Ok((a == b) as u64), "{a:?} {b:?}");
                let want = order(&a, &b).map_or(2, |o| o as i64 as u64);
                assert_eq!(call(c, "compare", &args), Ok(want), "{ty}: {a:?} {b:?}");
                seen[want.wrapping_add(1) as usize] += 1;
                if let Type::Str = ty {
                    let args = [x[0], y[0]];
                    assert_eq!(call(c, "str_equal", &args), Ok((a == b) as u64));
                    assert_eq!(call(c, "str_compare", &args), Ok(want));
                }
                take(c, ids[0], &mut x);
                take(c, ids[0], &mut y);
            });
        }
    }
    assert!(seen.iter().all(|n| *n > 20), "{seen:?}");
}

#[test]
fn numbers() {
    let tables = Tables::default();
    with(&tables, limits(), |c| {
        for (a, b) in [(7.5, 2.0), (-7.5, 2.0), (1.0, 0.0), (f64::INFINITY, 2.0), (5.0, f64::INFINITY)] {
            let want: f64 = a % b;
            assert_eq!(call(c, "float_rem", &[f64::to_bits(a), f64::to_bits(b)]).unwrap() << 1, want.to_bits() << 1);
        }
        for x in [0, 1, -1, 9, 10, 99, 100, i64::MAX, i64::MIN, 1234567890] {
            let text = [call(c, "str_int", &[x as u64]).unwrap()];
            assert_eq!(unsafe { object::text(text[0] as At) }, x.to_string());
            assert_eq!(call(c, "str_len", &text), Ok(x.to_string().len() as u64));
            unsafe { tanda_rt::text::release(c, text[0] as At) };
        }
    });
}

/// Some variables that hold lists, and what is in them.
#[test]
fn lists_do_what_vectors_do() {
    for (i, item) in types().iter().enumerate() {
        let list = Type::List(Box::new(item.clone()));
        let (tables, ids) = tables(&[&list, item]);
        let (ty, item_ty, t) = (ids[0], ids[1], ids[0] as u64);
        let size = tables.types.get(item_ty).size as usize;
        for turn in 0..turns(6) {
            let mut r = Random(turn * 100 + i as u64);
            with(&tables, Limits { items: 120, ..limits() }, |c| {
                let mut lists: [u64; 4] = std::array::from_fn(|_| call(c, "list_new", &[t, 0]).unwrap());
                let mut models: [Vec<Value>; 4] = Default::default();
                let too_large = *tanda_rt::words::too_large(120);
                for _ in 0..250 {
                    let (a, b) = (r.below(4), r.below(4));
                    let place = &raw mut lists[a] as u64;
                    let pos = r.below(models[a].len() + 2) as i64 - (r.below(2) * (models[a].len() + 1)) as i64;
                    let real = if pos < 0 { pos + models[a].len() as i64 } else { pos } as usize;
                    let missing = Error::new("R002", tanda_rt::words::no_item(pos, models[a].len()).msg);
                    match r.below(12) {
                        0..=2 => {
                            let value = r.value(item);
                            let mut from = put(c, item_ty, &value);
                            let done = call(c, "list_push", &[place, t, at(&mut from)]);
                            if models[a].len() == 120 {
                                assert_eq!(done, Err(too_large.clone()));
                            } else {
                                done.unwrap();
                                models[a].push(value);
                            }
                        }
                        // The quick way of generated code
                        3 if models[a].len() < 120 => {
                            let value = r.value(item);
                            let from = put(c, item_ty, &value);
                            unsafe {
                                if object::owners(lists[a] as At) != 1 || object::len(lists[a] as At) >= object::cap(lists[a] as At) {
                                    lists[a] = call(c, "list_room", &[lists[a], t, 1]).unwrap();
                                }
                                let list = lists[a] as At;
                                assert!(object::cap(list) <= 120);
                                object::copy(from.as_ptr() as At, list.add(BODY as usize + models[a].len() * size), size);
                                object::set_len(list, models[a].len() + 1);
                            }
                            models[a].push(value);
                        }
                        4 => match call(c, "list_at", &[lists[a], t, pos as u64]) {
                            Ok(at) => {
                                let got = unsafe { tanda_rt::border::read(c, item_ty, at as At) };
                                check_same(&got, &models[a][real], "list_at");
                            }
                            Err(error) => assert_eq!((error, models[a].get(real)), (missing, None)),
                        },
                        5 => match call(c, "list_change", &[place, t, pos as u64]) {
                            Ok(at) => {
                                let value = r.value(item);
                                let from = put(c, item_ty, &value);
                                unsafe {
                                    assert_eq!(object::owners(lists[a] as At), 1);
                                    tanda_rt::border::release(c, item_ty, at as At);
                                    object::copy(from.as_ptr() as At, at as At, size);
                                }
                                models[a][real] = value;
                            }
                            Err(error) => assert_eq!((error, models[a].get(real)), (missing, None)),
                        },
                        6 => {
                            retain(lists[b]);
                            release(c, ty, lists[a]);
                            lists[a] = lists[b];
                            models[a] = models[b].clone();
                        }
                        // `a` is given away and `b` stays, also when both are one variable.
                        7 | 8 => match call(c, "list_concat", &[given(lists[a], a == b), lists[b], t]) {
                            Ok(new) => {
                                if a == b {
                                    release(c, ty, lists[a]);
                                }
                                lists[a] = new;
                                let more = models[b].clone();
                                models[a].extend(more);
                                assert!(models[a].len() <= 120);
                            }
                            Err(error) => {
                                assert_eq!(error, too_large);
                                assert!(models[a].len() + models[b].len() > 120);
                                if a == b {
                                    release(c, ty, lists[a]);
                                }
                                lists[a] = call(c, "list_new", &[t, 0]).unwrap();
                                models[a].clear();
                            }
                        },
                        9 | 10 => {
                            let n = models[b].len();
                            let (from, to) = (r.below(n + 2) as i64 - 1, r.below(n + 2) as i64);
                            match call(c, "slice", &[lists[b], t, from as u64, to as u64]) {
                                Ok(new) => {
                                    release(c, ty, lists[a]);
                                    lists[a] = new;
                                    models[a] = models[b][from as usize..to as usize].to_vec();
                                }
                                Err(error) => {
                                    assert!(from < 0 || from > to || to > n as i64);
                                    assert_eq!(error, *tanda_rt::words::outside(from, to, "a list", n));
                                }
                            }
                        }
                        _ => {
                            let room = r.below(140);
                            match call(c, "list_new", &[t, room as u64]) {
                                Ok(new) => {
                                    release(c, ty, lists[a]);
                                    lists[a] = new;
                                    models[a].clear();
                                    assert!(room <= 120 && unsafe { object::cap(new as At) } >= room);
                                }
                                Err(error) => assert_eq!((error, room > 120), (too_large.clone(), true)),
                            }
                        }
                    }
                    for (list, model) in lists.iter().zip(&models) {
                        assert_eq!(unsafe { object::len(*list as At) }, model.len());
                    }
                    check_same(&of_object(c, ty, lists[a]), &Value::list(models[a].clone()), "list");
                }
                for (list, model) in lists.iter().zip(&models) {
                    check_same(&of_object(c, ty, *list), &Value::list(model.clone()), "list at the end");
                    release(c, ty, *list);
                }
            });
        }
    }
}

/// What generated code does when an owner goes: count, and call `drop` for the last one.
fn release(c: &mut Context, ty: Ty, object: u64) {
    unsafe {
        let left = object::owners(object as At) - 1;
        object::set_owners(object as At, left);
        if left == 0 {
            call(c, "drop", &[object, ty as u64]).unwrap();
        }
    }
}

#[test]
fn maps_do_what_maps_do() {
    let mut values = types();
    values.truncate(24);
    for (i, key) in keys().iter().enumerate() {
        for turn in 0..turns(30) {
            let mut r = Random(turn * 100 + i as u64);
            let (small, big) = (r.below(2) == 0, r.below(4) == 0);
            // The limit is also one for the values, and a list in a map of at most 12 would be too long.
            let value = if small { parse(r.one::<&str>(&["Int", "Str", "Option<Str>", "(Str, Bool)"])) } else { r.one(&values).clone() };
            let (tables, ids) = tables(&[&Type::Map(Box::new(key.clone()), Box::new(value.clone())), key, &value]);
            let (ty, key_ty, value_ty, t) = (ids[0], ids[1], ids[2], ids[0] as u64);
            let Kind::Map(entry) = tables.types.get(ty).kind else { panic!() };
            let value_at = maps::fields(&tables.types, entry).1.at as usize;
            let limit = if small { 12 } else { 10_000 };
            // Few keys, so that they come again, or many, so that the table grows.
            let many = if big { 700 } else { 14 };
            let all: Vec<Value> = (0..many)
                .map(|n| match key {
                    Type::Int if big => Value::Int(n * 1024),
                    Type::Str if big => Value::str(format!("key {n}")),
                    _ => r.value(key),
                })
                .collect();
            with(&tables, Limits { items: limit, ..limits() }, |c| {
                let mut maps: [u64; 3] = std::array::from_fn(|_| call(c, "map_new", &[t]).unwrap());
                let mut models: [Map; 3] = Default::default();
                for step in 0..if big { 2500 } else { 300 } {
                    let (a, b) = if big { (0, 0) } else { (r.below(3), r.below(3)) };
                    let key = r.one(&all).clone();
                    let mut k = put(c, key_ty, &key);
                    let place = &raw mut maps[a] as u64;
                    let missing = |model: &Map| tanda_rt::words::no_key(&key, tanda_rt::words::names(model));
                    match r.below(10) {
                        0..=3 => {
                            let new = r.value(&value);
                            let mut v = put(c, value_ty, &new);
                            let done = call(c, "map_put", &[place, t, at(&mut k), at(&mut v)]);
                            if models[a].len() == limit && !models[a].contains_key(&Key(key.clone())) {
                                assert_eq!(done, Err(*tanda_rt::words::too_large(limit)));
                            } else {
                                done.unwrap();
                                models[a].insert(Key(key.clone()), new);
                            }
                            // It was taken.
                            k = put(c, key_ty, &key);
                        }
                        4 | 5 => {
                            let want = models[a].get_index_of(&Key(key.clone())).map_or(-1, |i| i as i64);
                            assert_eq!(call(c, "map_find", &[maps[a], t, at(&mut k)]), Ok(want as u64));
                            match call(c, "map_at", &[maps[a], t, at(&mut k)]) {
                                Ok(at) => {
                                    let got = unsafe { tanda_rt::border::read(c, value_ty, (at as At).add(value_at)) };
                                    check_same(&got, &models[a][want as usize], "map_at");
                                }
                                Err(error) => assert_eq!((error, want), (*missing(&models[a]), -1)),
                            }
                        }
                        6 => match call(c, "map_change", &[place, t, at(&mut k)]) {
                            Ok(at) => {
                                let new = r.value(&value);
                                let from = put(c, value_ty, &new);
                                unsafe {
                                    let at = (at as At).add(value_at);
                                    tanda_rt::border::release(c, value_ty, at);
                                    object::copy(from.as_ptr() as At, at, tables.types.get(value_ty).size as usize);
                                }
                                *models[a].get_mut(&Key(key.clone())).unwrap() = new;
                            }
                            Err(error) => {
                                assert_eq!(error, *missing(&models[a]));
                                assert!(!models[a].contains_key(&Key(key.clone())));
                            }
                        },
                        7 if !big => {
                            retain(maps[b]);
                            release(c, ty, maps[a]);
                            maps[a] = maps[b];
                            models[a] = models[b].clone();
                        }
                        8 => unsafe {
                            if let Some(i) = maps::find(&tables.types, c.seeds, maps[a] as At, entry, at(&mut k) as At) {
                                let map = maps::own(c, place as At, ty).unwrap();
                                let mut out = room();
                                maps::take(c, map, entry, i, at(&mut out) as At);
                                tanda_rt::border::release(c, entry, at(&mut out) as At);
                                assert_eq!(models[a].shift_remove_full(&Key(key.clone())).unwrap().0, i);
                            } else {
                                assert!(!models[a].contains_key(&Key(key.clone())));
                            }
                        },
                        _ => {
                            let args = [&raw const maps[a] as u64, &raw const maps[b] as u64, t];
                            let want = Value::Map(Arc::new(models[a].clone())) == Value::Map(Arc::new(models[b].clone()));
                            assert_eq!(call(c, "equal", &args), Ok(want as u64));
                        }
                    }
                    take(c, key_ty, &mut k);
                    assert!(unsafe { maps::sound(&tables.types, c.seeds, maps[a] as At, entry) });
                    if !big || step % 100 == 0 {
                        check_same(&of_object(c, ty, maps[a]), &Value::Map(Arc::new(models[a].clone())), "map");
                    }
                }
                for (map, model) in maps.iter().zip(&models) {
                    check_same(&of_object(c, ty, *map), &Value::Map(Arc::new(model.clone())), "map at the end");
                    release(c, ty, *map);
                }
            });
        }
    }
}

#[test]
fn texts_do_what_strings_do() {
    let (tables, ids) = tables(&[&Type::Str, &Type::Bytes]);
    let (ty, t) = (ids[0], ids[0] as u64);
    for turn in 0..turns(150) {
        let mut r = Random(turn);
        with(&tables, Limits { bytes: 9000, ..limits() }, |c| {
            let mut texts: [u64; 4] = std::array::from_fn(|_| call(c, "str_join", &[0, 0]).unwrap());
            let mut models: [String; 4] = Default::default();
            let too_long = *tanda_rt::words::too_long(9000);
            for _ in 0..200 {
                let (a, b) = (r.below(4), r.below(4));
                match r.below(9) {
                    0 | 1 => {
                        release(c, ty, texts[a]);
                        models[a] = r.text();
                        texts[a] = put(c, ty, &Value::str(&models[a]))[0];
                    }
                    2 | 3 => match call(c, "str_concat", &[given(texts[a], a == b), texts[b]]) {
                        Ok(new) => {
                            if a == b {
                                release(c, ty, texts[a]);
                            }
                            texts[a] = new;
                            let more = models[b].clone();
                            models[a].push_str(&more);
                            assert!(models[a].len() <= 9000);
                        }
                        Err(error) => {
                            assert_eq!((error, models[a].len() + models[b].len() > 9000), (too_long.clone(), true));
                            if a == b {
                                release(c, ty, texts[a]);
                            }
                            models[a].clear();
                            texts[a] = call(c, "str_join", &[0, 0]).unwrap();
                        }
                    },
                    4 => {
                        let n = r.below(5);
                        let all: String = models[..n].concat();
                        match call(c, "str_join", &[texts.as_ptr() as u64, n as u64]) {
                            Ok(new) => {
                                release(c, ty, texts[a]);
                                texts[a] = new;
                                models[a] = all;
                            }
                            Err(error) => assert_eq!((error, all.len() > 9000), (too_long.clone(), true)),
                        }
                    }
                    5 | 6 => {
                        let n = models[b].chars().count();
                        let (from, to) = (r.below(n + 3) as i64 - 1, r.below(n + 2) as i64);
                        match call(c, "slice", &[texts[b], t, from as u64, to as u64]) {
                            Ok(new) => {
                                release(c, ty, texts[a]);
                                texts[a] = new;
                                models[a] = models[b].chars().skip(from as usize).take((to - from) as usize).collect();
                            }
                            Err(error) => {
                                assert!(from < 0 || from > to || to > n as i64);
                                assert_eq!(error, *tanda_rt::words::outside(from, to, "a text", n));
                            }
                        }
                    }
                    7 => {
                        retain(texts[b]);
                        release(c, ty, texts[a]);
                        texts[a] = texts[b];
                        models[a] = models[b].clone();
                    }
                    _ => {
                        // Over all characters, as `for` goes
                        let (mut at, mut chars) = (0, String::new());
                        while at < models[a].len() {
                            let one = call(c, "str_char", &[texts[a], at as u64]).unwrap();
                            chars.push_str(unsafe { object::text(one as At) });
                            at += unsafe { object::get(one as At, LEN) } as usize;
                            release(c, ty, one);
                        }
                        assert_eq!(chars, models[a]);
                    }
                }
                assert_eq!(unsafe { object::text(texts[a] as At) }, models[a]);
                assert_eq!(call(c, "str_len", &[texts[a]]), Ok(models[a].chars().count() as u64));
                assert_eq!(unsafe { object::text(texts[b] as At) }, models[b]);
            }
            texts.iter().for_each(|text| release(c, ty, *text));
            // Bytes
            let data = r.text().into_bytes();
            let mut value = put(c, ids[1], &Value::Bytes(Arc::new(data.clone())));
            let (from, to) = (r.below(data.len() + 1), r.below(data.len() + 2));
            match call(c, "slice", &[value[0], ids[1] as u64, from as u64, to as u64]) {
                Ok(new) => {
                    check_same(&of_object(c, ids[1], new), &Value::Bytes(Arc::new(data[from..to].to_vec())), "bytes");
                    release(c, ids[1], new);
                }
                Err(error) => assert_eq!(error, *tanda_rt::words::outside(from as i64, to as i64, "data", data.len())),
            }
            take(c, ids[1], &mut value);
        });
    }
}

#[test]
fn values_as_text() {
    for (i, ty) in types().iter().enumerate() {
        let (tables, ids) = tables(&[ty, &Type::Str]);
        for turn in 0..turns(40) {
            let mut r = Random(turn * 100 + i as u64);
            let value = r.value(ty);
            with(&tables, limits(), |c| {
                let mut from = put(c, ids[0], &value);
                let shown = call(c, "str_of", &[at(&mut from), ids[0] as u64]).unwrap();
                assert_eq!(unsafe { object::text(shown as At) }, tanda_std::text(&value));
                release(c, ids[1], shown);
                for format in ["", ">8", "05", ".2", "x", ",", "<3", "*^9", "nonsense"] {
                    let mut f = put(c, ids[1], &Value::str(format));
                    let want = tanda_std::format(&value, format).map_err(|e| *Box::<Error>::from(e));
                    let got = call(c, "str_format", &[at(&mut from), ids[0] as u64, f[0]]).map(|text| {
                        let shown = unsafe { object::text(text as At) }.to_string();
                        release(c, ids[1], text);
                        shown
                    });
                    assert_eq!(got, want, "{value:?} {format}");
                    take(c, ids[1], &mut f);
                }
                take(c, ids[0], &mut from);
            });
        }
    }
}

#[test]
fn ranges() {
    let (tables, ids) = tables(&[&parse("[Int]")]);
    with(&tables, Limits { items: 1000, ..limits() }, |c| {
        for (from, to) in [(0, 0), (3, 1), (-2, 5), (0, 1000), (i64::MIN, i64::MIN + 3), (i64::MAX, i64::MIN)] {
            let list = call(c, "list_range", &[from as u64, to as u64]).unwrap();
            check_same(&of_object(c, ids[0], list), &Value::list((from..to).map(Value::Int).collect()), "range");
            release(c, ids[0], list);
        }
        for (from, to) in [(0, 1001), (i64::MIN, i64::MAX)] {
            let error = call(c, "list_range", &[from as u64, to as u64]).unwrap_err();
            assert_eq!(error, Error::new("R009", "a list of more than 1000 values"));
        }
    });
}

fn combined(how: u64, items: &[Value], keys: &[Value]) -> Value {
    let compare = |a: usize, b: usize| tanda_std::compare(&keys[a], &keys[b]);
    match how {
        0 => {
            let mut order: Vec<usize> = (0..keys.len()).collect();
            order.sort_by(|a, b| compare(*a, *b));
            Value::list(order.into_iter().map(|i| items[i].clone()).collect())
        }
        1 | 2 => {
            let better = if how == 1 { Ordering::Less } else { Ordering::Greater };
            let best = (0..keys.len()).reduce(|a, b| if compare(b, a) == better { b } else { a });
            Value::option(best.map(|i| items[i].clone()))
        }
        3 => {
            let mut groups: Map<Vec<Value>> = Map::default();
            keys.iter().zip(items).for_each(|(k, v)| groups.entry(Key(k.clone())).or_default().push(v.clone()));
            Value::Map(Arc::new(groups.into_iter().map(|(k, v)| (k, Value::list(v))).collect()))
        }
        _ => {
            let side = |want: bool| {
                let of = keys.iter().zip(items).filter(|(k, _)| **k == Value::Bool(want));
                Value::list(of.map(|(_, v)| v.clone()).collect())
            };
            Value::Tuple(Arc::new(vec![side(true), side(false)]))
        }
    }
}

const HOW: [&str; 5] = ["list.sort_by", "list.min_by", "list.max_by", "list.group_by", "list.partition"];

/// Types and values for `combine`, and the tables with its call
fn combine_case(r: &mut Random, how: usize) -> (Tables, Value, Value) {
    let item = r.one(&types()).clone();
    let key = match how {
        3 => r.one(&keys()).clone(),
        4 => Type::Bool,
        _ => parse(r.one::<&str>(&["Int", "Str", "Float", "(Int, Str)", "[Int]", "Bool", "Json", "Option<Str>"])),
    };
    let list = |t: &Type| Type::List(Box::new(t.clone()));
    let result = match how {
        0 => list(&item),
        1 | 2 => Type::Option(Box::new(item.clone())),
        3 => Type::Map(Box::new(key.clone()), Box::new(list(&item))),
        _ => Type::Tuple(vec![list(&item), list(&item)]),
    };
    let n = if r.below(8) == 0 { 200 } else { r.below(12) };
    let items = Value::list((0..n).map(|_| r.value(&item)).collect());
    let few: Vec<Value> = (0..5).map(|_| r.value(&key)).collect();
    let keys = Value::list((0..n).map(|_| if r.below(2) == 0 { r.one(&few).clone() } else { r.value(&key) }).collect());
    (one_call(HOW[how], &[item.clone(), key.clone()], &[list(&item), list(&key)], None, &result), items, keys)
}

#[test]
fn combine_ends_a_loop() {
    for how in 0..5 {
        for turn in 0..turns(300) {
            let (tables, items, keys) = combine_case(&mut Random(turn), how);
            let (Value::List(a), Value::List(b)) = (&items, &keys) else { panic!() };
            let want = combined(how as u64, a, b);
            with(&tables, limits(), |c| {
                let both = Value::Tuple(Arc::new(vec![items.clone(), keys.clone()]));
                let (mut args, mut to) = (put(c, tables.calls[0].args, &both), room());
                call(c, "combine", &[how as u64, args[0], args[1], 0, at(&mut to)]).unwrap();
                assert_eq!(c.used(), 0);
                check_same(&take(c, tables.calls[0].result, &mut to), &want, HOW[how]);
                take(c, tables.calls[0].args, &mut args);
            });
        }
    }
}

/// A text of the language
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out + "\""
}

fn json_text(value: &Value) -> String {
    let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup("to_json") else { panic!() };
    tanda_std::text(&run(std::slice::from_ref(value), &[]).unwrap())
}

/// Reading and changing Json at random paths, next to programs in the interpreter
#[test]
fn json_as_in_the_interpreter() {
    let (tables, ids) = tables(&[&Type::Json, &Type::Str, &Type::Int]);
    let (json, text, int) = (ids[0], ids[1], ids[2]);
    let (mut good, mut bad) = (0, 0);
    for turn in 0..turns(1500) {
        let mut r = Random(turn);
        let data = r.data(3);
        let start = format!("let mut j = {}.json::<Json>()\n", quoted(&json_text(&data)));
        // What the text says, where 2.0 is a Float still.
        let data = vm(&format!("{start}j")).unwrap();
        with(&tables, limits(), |c| {
            let mut place = put(c, json, &data);
            let mut other = (r.below(2) == 0).then(|| {
                retain(place[0]);
                place.clone()
            });
            let mut compare = |source: String, got: Result<Value, Error>| {
                let want = vm(&source);
                match (&want, &got) {
                    (Ok(want), Ok(got)) if same(want, got) => good += 1,
                    (Err(want), Err(got)) if want == got => bad += 1,
                    _ => panic!("{source}\n{want:?}, not {got:?}"),
                }
            };
            let read = |c: &mut Context, done: Result<u64, Error>| {
                done.map(|object| {
                    let value = of_object(c, json, object);
                    release(c, json, object);
                    value
                })
            };
            let name = *r.one(&["a", "b", "zz"]);
            let mut words = put(c, text, &Value::str(name));
            let got = call(c, "json_field", &[place[0], words[0]]);
            compare(format!("{start}j.{name}"), read(c, got));
            let got = call(c, "json_index", &[place[0], at(&mut words), text as u64]);
            compare(format!("{start}j[\"{name}\"]"), read(c, got));
            let i = r.below(8) as i64 - 4;
            let got = call(c, "json_index", &[place[0], &raw const i as u64, int as u64]);
            compare(format!("{start}j[{i}]"), read(c, got));
            take(c, text, &mut words);

            // A path that is often there
            let (mut path, mut at_value) = (vec![], Some(data.clone()));
            for _ in 0..1 + r.below(3) {
                let key = match &at_value {
                    Some(Value::List(items)) if !items.is_empty() && r.below(6) > 0 => Value::Int(r.below(items.len()) as i64),
                    Some(Value::Map(map)) if !map.is_empty() && r.below(6) > 0 => map.get_index(r.below(map.len())).unwrap().0 .0.clone(),
                    _ if r.below(2) == 0 => Value::Int(r.below(4) as i64 - 1),
                    _ => Value::str(*r.one(&["a", "new"])),
                };
                at_value = match (at_value, &key) {
                    (Some(Value::List(items)), Value::Int(i)) => items.get(*i as usize).cloned(),
                    (Some(Value::Map(map)), key) => map.get(&Key(key.clone())).cloned(),
                    _ => None,
                };
                path.push(key);
            }
            let shown: String = path.iter().map(|k| if let Value::Str(s) = k { format!("[{}]", quoted(s)) } else { format!("[{k:?}]").replace("Int(", "").replace(')', "") }).collect();
            let keys: Vec<u64> = path.iter().map(|k| put(c, json, k)[0]).collect();
            let args = [keys.as_ptr() as u64, keys.len() as u64];
            let new = r.data(1);
            let new = vm(&format!("{}.json::<Json>()", quoted(&json_text(&new)))).unwrap();
            let value = put(c, json, &new)[0];
            let done = call(c, "json_set", &[at(&mut place), args[0], args[1], value]).map(|_| look(c, json, &mut place));
            compare(format!("{start}j{shown} = {}.json::<Json>()\nj", quoted(&json_text(&new))), done);
            if let Some(other) = &mut other {
                check_same(&take(c, json, other), &data, "the other variable");
            }
            // `json_walk` has the words of a place that changes. For a path that is there it reads.
            let now = look(c, json, &mut place);
            let mut want = Some(&now);
            for key in &path {
                want = match (want, key) {
                    (Some(Value::List(items)), Value::Int(i)) => items.get(if *i < 0 { i + items.len() as i64 } else { *i } as usize),
                    (Some(Value::Map(map)), key) => map.get(&Key(key.clone())),
                    _ => None,
                };
            }
            let got = call(c, "json_walk", &[place[0], args[0], args[1]]);
            match (read(c, got), want) {
                (Ok(got), Some(want)) => check_same(&got, want, "json_walk"),
                (Err(error), None) => assert_eq!(error.code, "R002"),
                other => panic!("{path:?} {other:?}"),
            }
            let weight = match &now {
                Value::Str(text) => text.len() / 1024,
                _ => 0,
            };
            assert_eq!(call(c, "json_weight", &[place[0]]).unwrap(), weight as u64);
            keys.iter().for_each(|k| release(c, json, *k));
            take(c, json, &mut place);
        });
    }
    assert!(good > 500 && bad > 500, "{good} {bad}");
}

#[test]
fn words_of_places_that_change() {
    let (tables, ids) = tables(&[&Type::Json]);
    let start = "let mut j = \"{\\\"a\\\": [1, {\\\"b\\\": 2}], \\\"c\\\": 5}\".json::<Json>()\n";
    let data = vm(&format!("{start}j")).unwrap();
    let (s, n) = (Value::str, Value::Int);
    let paths = [
        ("[\"a\"][\"x\"]", vec![s("a"), s("x")]),
        ("[\"a\"][7]", vec![s("a"), n(7)]),
        ("[\"a\"][-3]", vec![s("a"), n(-3)]),
        ("[\"q\"][0]", vec![s("q"), n(0)]),
        ("[\"c\"][0]", vec![s("c"), n(0)]),
        ("[\"a\"][1][\"z\"][0]", vec![s("a"), n(1), s("z"), n(0)]),
    ];
    for (shown, path) in paths {
        let want = vm(&format!("{start}j{shown}[0] = 1\nj")).unwrap_err();
        with(&tables, limits(), |c| {
            let mut from = put(c, ids[0], &data);
            let keys: Vec<u64> = path.iter().map(|k| put(c, ids[0], k)[0]).collect();
            assert_eq!(call(c, "json_walk", &[from[0], keys.as_ptr() as u64, keys.len() as u64]), Err(want));
            keys.iter().for_each(|k| release(c, ids[0], *k));
            take(c, ids[0], &mut from);
        });
    }
}

#[test]
fn values_become_json() {
    for (i, ty) in types().iter().enumerate() {
        let (tables, ids) = tables(&[ty, &Type::Json]);
        for turn in 0..turns(40) {
            let value = Random(turn * 100 + i as u64).value(ty);
            with(&tables, limits(), |c| {
                let mut from = put(c, ids[0], &value);
                match (call(c, "json_of", &[at(&mut from), ids[0] as u64]), tanda_std::to_data(value.clone())) {
                    (Ok(json), Ok(want)) => {
                        check_same(&of_object(c, ids[1], json), &want, "json_of");
                        release(c, ids[1], json);
                    }
                    (Err(got), Err(want)) => assert_eq!(got, *Box::<Error>::from(want)),
                    other => panic!("{value:?}: {other:?}"),
                }
            });
        }
    }
}

/// Each error next to a program that ends with it
#[test]
fn errors_have_the_words_of_the_interpreter() {
    let mut tables = Tables::default();
    let (int, text, list) = (tables.types.add(&Type::Int), tables.types.add(&Type::Str), tables.types.add(&parse("[Str]")));
    let check = |code, text: &str, sides| Check { code, text: text.into(), sides };
    tables.checks = vec![check("R005", "a == b", Some(int)), check("R005", "a > 5", Some(int)), check("R006", "f requires x > 0", None)];
    with(&tables, Limits { depth: 1000, ..limits() }, |c| {
        let fails = |c: &mut Context, name: &str, args: &[u64], source: &str| {
            let word = call(c, name, args).unwrap();
            assert_eq!(word, 0);
            assert_eq!(c.take_error(), vm(source).unwrap_err(), "{source}");
        };
        let max = i64::MAX as u64;
        for (op, sign) in ["+", "-", "*", "/", "%"].iter().enumerate() {
            let (a, b) = [(i64::MAX, 1), (i64::MIN + 1, 9), (i64::MAX, -2), (7, 0), (-7, 0)][op];
            fails(c, "fail_int", &[op as u64, a as u64, b as u64], &format!("let a = {a}\nlet b = {b}\na {sign} b"));
        }
        let least = "let a = -9223372036854775807 - 1\nlet b = -1\n";
        fails(c, "fail_int", &[3, i64::MIN as u64, -1i64 as u64], &format!("{least}a / b"));
        fails(c, "fail_int", &[2, i64::MIN as u64, -1i64 as u64], &format!("{least}a * b"));
        for i in [3i64, 2, -3, 100] {
            fails(c, "fail_index", &[i as u64, 2], &format!("let xs = [1, 2]\nxs[{i}]"));
        }
        fails(c, "fail_index", &[0, 0], "let xs: [Int] = []\nxs[0]");
        fails(c, "fail_deep", &[], "fn f(x: Int) -> Int { f(x + 1) + 1 }\nf(1)");
        fails(c, "fail_none", &[], "let x: Option<Int> = None\nx?");
        let mut words = put(c, text, &Value::str("it \"ñ\" is"));
        fails(c, "fail_text", &[words[0]], "fail(\"it \\\"ñ\\\" is\")\n1");
        let mut bad = put(c, list, &Value::list(vec![Value::str("a"), Value::str("b")]));
        fails(c, "fail_err", &[at(&mut bad), list as u64], "let x: Result<Int, [Str]> = Err([\"a\", \"b\"])\nx?");
        let (left, right, five) = (3u64, max, 5u64);
        let sides = [0, &raw const left as u64, &raw const right as u64, 0];
        fails(c, "fail_check", &sides, &format!("let a = 3\nlet b = {max}\nassert a == b"));
        let sides = [1, &raw const left as u64, &raw const five as u64, words[0]];
        fails(c, "fail_check", &sides, "let a = 3\nlet s = \"it \\\"ñ\\\" is\"\nassert a > 5, s");
        // Which words a contract has is written by the lowering, which this test does not know.
        call(c, "fail_check", &[2, 0, 0, 0]).unwrap();
        assert_eq!(c.take_error(), Error::new("R006", "f requires x > 0"));
        take(c, text, &mut words);
        take(c, list, &mut bad);
    });
}

#[test]
fn try_takes_back() {
    let tables = Tables::default();
    let fail = |c: &mut Context, error: Error| c.raise(error);
    for (mood, code) in [("", "R002"), ("", "R009"), ("fail", "R002"), ("panic", "R002")] {
        let (limits, host) = (limits(), Memory { mood, ..Memory::default() });
        let mut c = Context::new(&limits, &tables, &host);
        c.heap.watch();
        let point = call(&mut c, "try_begin", &[]).unwrap();
        fail(&mut c, Error::new(code, "the first"));
        let got = call(&mut c, "try_caught", &[point]);
        match (mood, code) {
            ("", "R002") => {
                let text = got.unwrap() as At;
                assert_eq!(unsafe { object::text(text) }, "the first");
                unsafe { tanda_rt::text::release(&mut c, text) };
                assert_eq!(*host.rolled.lock().unwrap(), [7]);
            }
            ("", _) => {
                assert_eq!(got, Err(Error::new("R009", "the first")));
                assert!(host.rolled.lock().unwrap().is_empty());
            }
            ("fail", _) => assert_eq!(got, Err(Error::new("R010", "cannot take it back"))),
            _ => assert_eq!(got, Err(Error::new("R009", "a mistake of tanda itself: no savepoint"))),
        }
        assert!(c.error.is_none());
        c.check_memory().unwrap();
    }
}

#[test]
fn steps_and_printing() {
    let (tables, ids) = tables(&[&Type::Str, &parse("[Int]")]);
    let (limits, host) = (Limits { steps: 10, ..limits() }, Memory::default());
    let mut c = Context::new(&limits, &tables, &host);
    let mut long = put(&mut c, ids[0], &Value::str("x".repeat(3000)));
    let mut list = put(&mut c, ids[1], &Value::list((0..70).map(Value::Int).collect()));
    call(&mut c, "more", &[3]).unwrap();
    call(&mut c, "print", &[at(&mut long), ids[0] as u64]).unwrap();
    assert_eq!(c.used(), 5);
    call(&mut c, "print", &[at(&mut list), ids[1] as u64]).unwrap();
    assert_eq!(c.used(), 7);
    assert_eq!(call(&mut c, "more", &[4]), Err(Error::new("R009", "more than 10 steps")));
    assert_eq!(c.used(), 10);
    assert_eq!(host.printed.lock().unwrap()[0].len(), 3000);
    assert_eq!(host.printed.lock().unwrap()[1], tanda_std::text(&look(&mut c, ids[1], &mut list)));
    take(&mut c, ids[0], &mut long);
    take(&mut c, ids[1], &mut list);
    c.check_memory().unwrap();
}

/// A chain of functions, each of which holds the next one, is as deep as a program can make it, and a list as long.
#[test]
fn deep_and_long_values_are_released() {
    let function = parse("fn() -> Int");
    let mut tables = Tables::default();
    let list = tables.types.add(&parse("[Str]"));
    let json = tables.types.add(&Type::Json);
    let func = tables.types.add(&function);
    let captured = tables.types.add_fields(&[function]);
    let host = Memory::default();
    let limits = limits();
    // Little stack, so that a release that needs it is seen.
    std::thread::scope(|scope| {
        let run = || {
            let mut c = Context::new(&limits, &tables, &host);
            let c = &mut c;
            let mut last = 0u64;
            for _ in 0..1_000_000 {
                let new = call(c, "new", &[16]).unwrap();
                unsafe {
                    object::set_info(new as At, captured as i64);
                    object::put(new as At, tanda_rt::layout::objects::CODE, 0);
                    object::put(new as At, tanda_rt::layout::objects::CAPTURED, last);
                }
                last = new;
            }
            assert_eq!(c.heap.blocks, 1_000_000);
            release(c, func, last);
            assert_eq!(c.heap.blocks, 0);

            let mut long = call(c, "list_new", &[list as u64, 0]).unwrap();
            for i in 0..1_000_000 {
                let mut text = call(c, "str_int", &[i + 1000]).unwrap();
                call(c, "list_push", &[&raw mut long as u64, list as u64, &raw mut text as u64]).unwrap();
            }
            release(c, list, long);

            let mut deep = Value::Int(1);
            for _ in 0..200_000 {
                deep = Value::list(vec![deep]);
            }
            let object = tanda_rt::json::new_json(c, deep).unwrap();
            release(c, json, object as u64);
            c.check_memory().unwrap();
        };
        std::thread::Builder::new().stack_size(1 << 20).spawn_scoped(scope, run).unwrap().join().unwrap();
    });
}

/// Everything that asks for memory, with the first request that fails, then the second and so on. It is an error, nothing is lost and
/// nothing is freed twice, and the places that would have changed still hold something.
#[test]
fn memory_runs_out() {
    let no_memory = tanda_rt::memory::no_memory();
    // Runs again and again until nothing fails any more. Gives how often it failed.
    let each = |c: &mut Context, run: &mut dyn FnMut(&mut Context, u64) -> Result<(), Error>| {
        for n in 0.. {
            assert!(n < 5000, "it never ends");
            let done = run(c, n);
            c.heap.fail_after = u64::MAX;
            match done {
                Ok(()) => return n,
                Err(error) => assert_eq!(error, *no_memory),
            }
        }
        0
    };
    let mut failed = 0;
    for (i, ty) in types().iter().enumerate() {
        let list = Type::List(Box::new(ty.clone()));
        let map = Type::Map(Box::new(Type::Str), Box::new(ty.clone()));
        let (tables, ids) = tables(&[&list, &map, &Type::Str, ty, &Type::Json]);
        for turn in 0..turns(4) {
            let mut r = Random(turn * 100 + i as u64);
            let value = r.value(ty);
            let (one, pair) = (Value::list(vec![value.clone(); 3]), [(Key(Value::str("a")), value.clone())]);
            let map = Value::Map(Arc::new(pair.into_iter().collect()));
            with(&tables, limits(), |c| {
                for (id, value) in [(ids[0], &one), (ids[1], &map), (ids[3], &value)] {
                    failed += each(c, &mut |c, n| {
                        let mut to = room();
                        c.heap.fail_after = n;
                        let done = unsafe { tanda_rt::border::write(c, id, value, at(&mut to) as At) };
                        c.heap.fail_after = u64::MAX;
                        done.map_err(|e| *e)?;
                        take(c, id, &mut to);
                        Ok(())
                    });
                }
                failed += each(c, &mut |c, n| {
                    let (mut a, mut b) = (put(c, ids[0], &one), put(c, ids[0], &one));
                    c.heap.fail_after = n;
                    let done = call(c, "list_concat", &[a[0], b[0], ids[0] as u64]);
                    take(c, ids[0], &mut b);
                    a[0] = done?;
                    take(c, ids[0], &mut a);
                    Ok(())
                });
                for shared in [false, true] {
                    failed += each(c, &mut |c, n| {
                        let mut place = put(c, ids[0], &one);
                        let mut other = shared.then(|| {
                            retain(place[0]);
                            place.clone()
                        });
                        let mut done = Ok(0);
                        for _ in 0..20 {
                            let mut item = put(c, ids[3], &value);
                            c.heap.fail_after = n;
                            done = call(c, "list_push", &[at(&mut place), ids[0] as u64, at(&mut item)]);
                            c.heap.fail_after = u64::MAX;
                            if done.is_err() {
                                break;
                            }
                        }
                        take(c, ids[0], &mut place);
                        other.as_mut().map(|other| take(c, ids[0], other));
                        done.map(|_| ())
                    });
                    failed += each(c, &mut |c, n| {
                        let mut place = put(c, ids[1], &map);
                        let mut other = shared.then(|| {
                            retain(place[0]);
                            place.clone()
                        });
                        let mut done = Ok(0);
                        for i in 0..40 {
                            let (mut k, mut v) = (put(c, ids[2], &Value::str(format!("key {i}"))), put(c, ids[3], &value));
                            c.heap.fail_after = n;
                            done = call(c, "map_put", &[at(&mut place), ids[1] as u64, at(&mut k), at(&mut v)]);
                            c.heap.fail_after = u64::MAX;
                            if done.is_err() {
                                break;
                            }
                        }
                        take(c, ids[1], &mut place);
                        other.as_mut().map(|other| take(c, ids[1], other));
                        done.map(|_| ())
                    });
                }
            });
        }
    }
    for how in 0..5 {
        for turn in 0..turns(20) {
            let (tables, items, keys) = combine_case(&mut Random(turn), how);
            with(&tables, limits(), |c| {
                let both = Value::Tuple(Arc::new(vec![items.clone(), keys.clone()]));
                failed += each(c, &mut |c, n| {
                    let (mut args, mut to) = (put(c, tables.calls[0].args, &both), room());
                    c.heap.fail_after = n;
                    let done = call(c, "combine", &[how as u64, args[0], args[1], 0, at(&mut to)]);
                    c.heap.fail_after = u64::MAX;
                    take(c, tables.calls[0].args, &mut args);
                    done.map(|_| drop(take(c, tables.calls[0].result, &mut to)))
                });
            });
        }
    }
    let (tables, ids) = tables(&[&Type::Str, &Type::Json]);
    let (text, json) = (ids[0], ids[1]);
    with(&tables, limits(), |c| {
        for shared in [false, true] {
            failed += each(c, &mut |c, n| {
                let (mut a, mut b) = (put(c, text, &Value::str("some words")), put(c, text, &Value::str("more".repeat(20))));
                let mut other = shared.then(|| {
                    retain(a[0]);
                    a.clone()
                });
                c.heap.fail_after = n;
                let done = call(c, "str_concat", &[a[0], b[0]]);
                take(c, text, &mut b);
                other.as_mut().map(|other| take(c, text, other));
                a[0] = done?;
                take(c, text, &mut a);
                Ok(())
            });
            failed += each(c, &mut |c, n| {
                let data = Value::list(vec![Value::Int(1), Value::Int(2)]);
                let (mut place, mut new, mut key) = (put(c, json, &data), put(c, json, &data), put(c, json, &Value::Int(1)));
                let mut other = shared.then(|| {
                    retain(place[0]);
                    place.clone()
                });
                c.heap.fail_after = n;
                let done = call(c, "json_set", &[at(&mut place), at(&mut key), 1, new[0]]);
                new[0] = 0;
                take(c, json, &mut place);
                take(c, json, &mut key);
                other.as_mut().map(|other| take(c, json, other));
                done.map(|_| ())
            });
        }
        let mut words = put(c, text, &Value::str("añb"));
        for (name, args) in [
            ("str_int", vec![1234]),
            ("str_of", vec![at(&mut words), text as u64]),
            ("str_format", vec![at(&mut words), text as u64, words[0]]),
            ("str_join", vec![at(&mut words), 1]),
            ("str_char", vec![words[0], 1]),
            ("slice", vec![words[0], text as u64, 0, 2]),
        ] {
            failed += each(c, &mut |c, n| {
                c.heap.fail_after = n;
                match call(c, name, &args) {
                    Ok(new) => release(c, text, new),
                    // The format is wrong, which is another error.
                    Err(error) if error != *no_memory => assert_eq!(name, "str_format"),
                    Err(error) => return Err(error),
                }
                Ok(())
            });
        }
        take(c, text, &mut words);
    });
    assert!(failed > 3000, "only {failed} requests failed");
}
