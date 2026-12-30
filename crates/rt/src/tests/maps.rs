//! Maps against those of the interpreter, whose order and whose answers are right by definition
use super::*;
use std::sync::Arc;
use tanda_core::value::{Key, Map};

/// Numbers that look random, and are the same every time
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % n
    }
}

/// A map of compiled code: its type, its block, and the one of its functions that its keys need
struct Native {
    ty: &'static str,
    key: &'static str,
    block: u64,
}

impl Kit<'_> {
    fn new_map(&mut self, ty: &'static str, key: &'static str, room: u64) -> Native {
        let id = self.ty(ty);
        let kind = self.tables.types.list[id as usize].block.unwrap();
        Native { ty, key, block: self.rt("map_new", &[kind.into(), room], &[]).a }
    }
    /// The address of the value, if the key is there
    fn find_key(&mut self, map: &Native, key: &Value) -> Option<u64> {
        let words = self.give(map.key, key.clone());
        let found = match map.key {
            "Int" => self.rt("map_int", &[map.block, words[0]], &[]),
            "Str" => self.rt("map_text", &[map.block, words[0]], &[]),
            _ => self.rt("map_find", &[map.block], &words),
        };
        self.take(map.key, &words);
        (found.a != 0).then_some(found.b)
    }
    fn put_key(&mut self, map: &Native, key: &Value, most: u64) -> Pair {
        let words = self.give(map.key, key.clone());
        let done = match map.key {
            "Int" => self.rt("map_put_int", &[map.block, words[0], most, 1], &[]),
            "Str" => self.rt("map_put_text", &[map.block, words[0], most, 1], &[]),
            _ => self.rt("map_put", &[map.block, most, 1], &words),
        };
        self.take(map.key, &words);
        done
    }
    /// The same map as a value, which has its own copy
    fn value(&mut self, map: &Native) -> Value {
        self.keep(map.block);
        self.take(map.ty, &[map.block])
    }
}

fn number(at: u64) -> i64 {
    unsafe { heap::read(at as *const u8, 0) }
}

/// Each kind of key, with more of them than fit without a table
type KeySpec = (&'static str, &'static str, fn(u64) -> Value);
fn keys() -> Vec<KeySpec> {
    vec![
        ("{Int: Int}", "Int", |n| Value::Int(n as i64 * 1024 - 7)),
        ("{Str: Int}", "Str", |n| Value::str(format!("{}é{n}", "x".repeat(n as usize % 40)))),
        ("{Bool: Int}", "Bool", |n| Value::Bool(n % 2 == 0)),
        ("{(Str, Bool, Int): Int}", "(Str, Bool, Int)", |n| {
            Value::Tuple(Arc::new(vec![Value::str(format!("k{}", n % 7)), Value::Bool(n % 2 == 0), Value::Int(n as i64 / 14)]))
        }),
        (
            "{(Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Str): Int}",
            "(Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Str)",
            |n| {
                let mut items = vec![Value::Int(n as i64 % 5); 17];
                items.push(Value::str(format!("k{n}")));
                Value::Tuple(Arc::new(items))
            },
        ),
    ]
}

#[test]
fn the_same_as_in_the_interpreter() {
    for (ty, key_type, key_at) in keys() {
        let mut plan = Plan::new();
        plan.ty(ty);
        let remove = What::Change(builtins::find("map.remove").unwrap().0, vec![], vec![]);
        let remove = plan.call(remove, Some(ty), &[key_type], "Option<Int>");
        plan.test(Limits::default(), |kit| {
            let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
            for size in [6, 9, 60, 700] {
                let mut map = kit.new_map(ty, key_type, 0);
                let mut want = Map::default();
                for turn in 0..size * 6 {
                    let key = key_at(dice.below(size));
                    // First it grows more often than not, and then it shrinks.
                    let remove_it = dice.below(10) < if turn < size * 3 { 2 } else { 7 };
                    if remove_it {
                        let words = kit.give(key_type, key.clone());
                        let status = kit.rt("change", &[remove, 1, 1], &[&[map.block], &words[..]].concat()).a;
                        assert_eq!(status, 0);
                        map.block = kit.area()[0];
                        let got = kit.area()[1..3].to_vec();
                        kit.take(key_type, &words);
                        let got = kit.take("Option<Int>", &got);
                        assert_eq!(got, Value::option(want.shift_remove(&Key(key))));
                    } else {
                        let place = kit.put_key(&map, &key, u64::MAX);
                        assert_eq!(place.a, 0);
                        let before = want.insert(Key(key), Value::Int(turn as i64));
                        assert_eq!(Value::Int(number(place.b)), before.unwrap_or(Value::Int(0)));
                        unsafe { heap::write(place.b as *mut u8, 0, turn as i64) };
                    }
                    assert_eq!(len_of(map.block), want.len());
                    let other = key_at(dice.below(size));
                    let found = kit.find_key(&map, &other).map(number);
                    assert_eq!(found.map(Value::Int), want.get(&Key(other)).cloned());
                }
                assert_eq!(seen(&kit.value(&map)), seen(&Value::Map(Arc::new(want))), "{ty}");
                kit.free(map.block);
            }
        });
    }
}

#[test]
fn a_copy_has_everything_of_its_own() {
    let mut plan = Plan::new();
    plan.ty("{Str: [Str]}");
    plan.test(Limits::default(), |kit| {
        for n in [0, 3, 8, 9, 200] {
            let all = (0..n).map(|i| (Key(Value::str(format!("key {i}"))), strs(&["a", "b"])));
            let all = Value::Map(Arc::new(all.collect::<Map>()));
            let block = kit.one("{Str: [Str]}", all.clone());
            kit.keep(block);
            let copy = kit.rt("block_own", &[block], &[]).a;
            assert_ne!(copy, block);
            let copy = Native { ty: "{Str: [Str]}", key: "Str", block: copy };
            assert_eq!(kit.put_key(&copy, &Value::str("new"), u64::MAX).a, 0);
            let list = kit.one("[Str]", strs(&["c"]));
            let place = kit.find_key(&copy, &Value::str("new")).unwrap();
            unsafe { heap::write(place as *mut u8, 0, list) };
            assert_eq!(seen(&kit.take("{Str: [Str]}", &[block])), seen(&all));
            for i in 0..n {
                assert!(kit.find_key(&copy, &Value::str(format!("key {i}"))).is_some());
            }
            assert_eq!(len_of(copy.block), n + 1);
            kit.free(copy.block);
        }
    });
}

#[test]
fn a_key_is_kept_once_and_only_when_it_is_new() {
    let mut plan = Plan::new();
    plan.ty("{Str: Int}");
    plan.test(Limits::default(), |kit| {
        let map = kit.new_map("{Str: Int}", "Str", 0);
        let (one, two) = (kit.text("the same words"), kit.text("the same words"));
        for (key, count) in [(one, 2), (one, 2), (two, 1)] {
            assert_eq!(kit.rt("map_put_text", &[map.block, key, 9, 1], &[]).a, 0);
            assert_eq!(count_of(key), count);
        }
        assert_eq!(len_of(map.block), 1);
        kit.free(map.block);
        assert_eq!(count_of(one), 1);
        [one, two].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn limits_and_missing_keys() {
    let mut plan = Plan::new();
    let ty = plan.ty("{Str: Int}");
    let pairs = plan.ty("{(Int, Bool): Int}");
    plan.test(Limits { items: 30, ..Limits::default() }, |kit| {
        let map = kit.new_map("{Str: Int}", "Str", 0);
        let x = kit.text("xx");
        kit.fails("fail_key", &[ty.into(), map.block, 1], &[x], "R002 no key \"xx\" in {}");
        for i in 0..22 {
            assert_eq!(kit.put_key(&map, &Value::str(format!("k{i}")), u64::MAX).a, 0);
        }
        let names: Vec<String> = (0..20).map(|i| format!("k{i}")).collect();
        let error = format!("R002 no key \"xx\" in {{{}, ... 2 more}}", names.join(", "));
        kit.fails("fail_key", &[ty.into(), map.block, 1], &[x], &error);
        kit.fails("map_put_text", &[map.block, x, 22, 1], &[], "R009 a list of more than 22 values");
        assert_eq!(kit.put_key(&map, &Value::str("k3"), 22).a, 0);
        // Also a key that was found just now is refused when the map has more entries than this place allows.
        let k = kit.text("k3");
        kit.fails("map_put_text", &[map.block, k, 21, 1], &[], "R009 a list of more than 21 values");
        kit.free(k);
        for i in 22..30 {
            assert_eq!(kit.put_key(&map, &Value::str(format!("k{i}")), u64::MAX).a, 0);
        }
        kit.fails("map_put_text", &[map.block, x, 100, 1], &[], "R009 a list of more than 30 values");
        assert_eq!((len_of(map.block), count_of(x)), (30, 1));
        [map.block, x].into_iter().for_each(|b| kit.free(b));
        let map = kit.new_map("{(Int, Bool): Int}", "(Int, Bool)", 1);
        kit.put_key(&map, &Value::Tuple(Arc::new(vec![Value::Int(4), Value::Bool(false)])), u64::MAX);
        kit.fails("fail_key", &[pairs.into(), map.block, 1], &[5, 1], "R002 no key (5, true) in {(4, false)}");
        kit.free(map.block);
        assert_eq!(kit.steps(), 0);
    });
}

#[test]
fn equal_in_any_order() {
    let mut plan = Plan::new();
    let ty = plan.ty("{Int: Float}");
    plan.test(Limits::default(), |kit| {
        let make = |pairs: &[(i64, f64)]| {
            Value::Map(Arc::new(pairs.iter().map(|(k, x)| (Key(Value::Int(*k)), Value::Float(*x))).collect::<Map>()))
        };
        let first = make(&[(1, 0.0), (2, 2.0)]);
        for other in [
            make(&[(2, 2.0), (1, -0.0)]),
            make(&[(1, 0.0)]),
            make(&[(1, 0.0), (3, 2.0)]),
            make(&[(1, 0.0), (2, 3.0)]),
            make(&[(1, f64::NAN), (2, 2.0)]),
        ] {
            let words = [kit.one("{Int: Float}", first.clone()), kit.one("{Int: Float}", other.clone())];
            let run = kit.rt_ref();
            assert_eq!(unsafe { run.equal(ty, &words[..1], &words[1..]) }, first == other, "{other:?}");
            words.into_iter().for_each(|b| kit.free(b));
        }
    });
}

/// Builtins that go through a whole map, against those of the interpreter, with their steps
#[test]
fn whole_maps() {
    let wide = "(Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Str)";
    let mut plan = Plan::new();
    let mut calls = vec![];
    for (key, value) in [("Int", "Str"), ("Str", "(Bool, Int)"), ("Int", wide)] {
        let map: &str = Box::leak(format!("{{{key}: {value}}}").into_boxed_str());
        let pairs: &str = Box::leak(format!("[({key}, {value})]").into_boxed_str());
        let lists = [("map.keys", format!("[{key}]")), ("map.values", format!("[{value}]")), ("map.pairs", pairs.to_string())];
        for (name, result) in lists {
            calls.push((name, plan.builtin(name, &[map], &result), key, value));
        }
        calls.push(("list.to_map", plan.builtin("list.to_map", &[pairs], map), key, value));
    }
    plan.test(Limits::default(), |kit| {
        for n in [0, 5, 100] {
            for (name, id, key, value) in &calls {
                let make = |i: i64| {
                    let key = if *key == "Int" { Value::Int(i % 70) } else { Value::str(format!("key {}", i % 70)) };
                    let mut wide = vec![Value::Int(i); 15];
                    wide.push(Value::str("end"));
                    let value = match *value {
                        "Str" => Value::str(format!("value {i}")),
                        "(Bool, Int)" => Value::Tuple(Arc::new(vec![Value::Bool(i % 3 == 0), Value::Int(i)])),
                        _ => Value::Tuple(Arc::new(wide)),
                    };
                    (key, value)
                };
                let arg = if *name == "list.to_map" {
                    Value::list((0..n).map(make).map(|(k, v)| Value::Tuple(Arc::new(vec![k, v]))).collect())
                } else {
                    Value::Map(Arc::new((0..n).map(make).map(|(k, v)| (Key(k), v)).collect::<Map>()))
                };
                let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup(name) else { panic!() };
                let want = run(std::slice::from_ref(&arg), &[]).unwrap();
                let steps = kit.steps();
                assert_eq!(seen(&kit.call(*id, std::slice::from_ref(&arg)).unwrap()), seen(&want), "{name} of {n}");
                let weight = |v: &Value| crate::value::weight(v) as u64;
                assert_eq!(kit.steps() - steps, weight(&arg) + weight(&want), "{name} of {n}");
            }
        }
    });
}

/// Without memory at any request, a map stays as it was and nothing is left behind.
#[test]
fn memory_ends_at_every_request_of_a_map() {
    fn busy(run: &crate::run::Runtime, text: u32, map: u32) -> Result<(), crate::value::Fault> {
        use crate::map::Text;
        let heap = &run.heap;
        let kind = run.entry(map).block.unwrap();
        let p = heap.new_map(kind, 0)?;
        let fill = || {
            for i in 0..50 {
                let key = run.words_of(text, &Value::str(format!("key {i}")))?[0] as *mut u8;
                let before = unsafe { len(p) };
                let done = unsafe { heap.map_put(p, &Text(key), 100) };
                unsafe { heap.release(key) };
                if done.is_err() {
                    assert_eq!(unsafe { len(p) }, before);
                }
                done?;
            }
            unsafe { heap.release(heap.copy_map(p)?) };
            Ok(())
        };
        let done = fill();
        unsafe { heap.release(p) };
        done
    }
    for fail_at in 1.. {
        let mut plan = Plan::new();
        let (text, map) = (plan.ty("Str"), plan.ty("{Str: Int}"));
        let ended = std::cell::Cell::new(false);
        plan.test_with(Limits::default(), Checks { keep: true, fail_at: Some(fail_at) }, |kit| {
            let done = busy(kit.rt_ref(), text, map);
            ended.set(done.is_ok());
            assert!(done.is_ok() || fail_at < 200, "it never ends");
        });
        if ended.get() {
            assert!(fail_at > 55, "{fail_at} requests");
            return;
        }
    }
}

#[test]
fn a_key_is_found_again_where_it_was_found_last() {
    let mut plan = Plan::new();
    plan.ty("{Str: Int}");
    let remove = What::Change(builtins::find("map.remove").unwrap().0, vec![], vec![]);
    let remove = plan.call(remove, Some("{Str: Int}"), &["Str"], "Option<Int>");
    plan.test(Limits::default(), |kit| {
        let key = |n: usize| Value::str(format!("key {n}"));
        let (mut one, two) = (kit.new_map("{Str: Int}", "Str", 0), kit.new_map("{Str: Int}", "Str", 0));
        for n in 0..20 {
            unsafe { heap::write(kit.put_key(&one, &key(n), u64::MAX).b as *mut u8, 0, n as i64) };
            unsafe { heap::write(kit.put_key(&two, &key(19 - n), u64::MAX).b as *mut u8, 0, 100 + 19 - n as i64) };
        }
        let value = |kit: &mut Kit, map: &Native, n: usize| number(kit.put_key(map, &key(n), u64::MAX).b);
        for n in 0..20 {
            // What was found last is this key, another one of this map, and one of another map, at this position or not.
            assert_eq!(kit.find_key(&one, &key(n)).map(number), Some(n as i64));
            assert_eq!(value(kit, &one, n), n as i64);
            assert_eq!(value(kit, &one, (n + 7) % 20), (n as i64 + 7) % 20);
            kit.find_key(&two, &key(n));
            assert_eq!(value(kit, &one, n), n as i64);
        }
        // The last one is found, and then it moves up.
        kit.find_key(&one, &key(19));
        let words = kit.give("Str", key(3));
        assert_eq!(kit.rt("change", &[remove, 1, 1], &[&[one.block], &words[..]].concat()).a, 0);
        one.block = kit.area()[0];
        kit.take("Str", &words);
        assert_eq!((value(kit, &one, 19), value(kit, &one, 4), value(kit, &one, 3)), (19, 4, 0));
        assert_eq!(len_of(one.block), 20);
        [one.block, two.block].into_iter().for_each(|block| kit.free(block));
    });
}

#[test]
fn texts_of_any_length_are_told_apart_by_any_byte() {
    let mut plan = Plan::new();
    plan.ty("{Str: Int}");
    plan.test(Limits::default(), |kit| {
        for length in 0..40 {
            let map = kit.new_map("{Str: Int}", "Str", 0);
            // The text of all 'a', and each one that has a 'b' in one place
            let keys: Vec<Value> =
                (0..=length).map(|at| Value::str((0..length).map(|i| if i == at { 'b' } else { 'a' }).collect::<String>())).collect();
            for (n, key) in keys.iter().enumerate() {
                let place = kit.put_key(&map, key, u64::MAX);
                assert_eq!(number(place.b), 0, "{key:?} was taken for another one");
                unsafe { heap::write(place.b as *mut u8, 0, n as i64 + 1) };
            }
            for (n, key) in keys.iter().enumerate() {
                assert_eq!(kit.find_key(&map, key).map(number), Some(n as i64 + 1), "{key:?}");
            }
            assert_eq!(len_of(map.block), length + 1);
            kit.free(map.block);
        }
    });
}
