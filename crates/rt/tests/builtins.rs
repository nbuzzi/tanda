//! Every builtin that the runtime calls, with random types and values, next to what `tanda_std` gives for the same arguments: the value or
//! the error, the steps, the place that changes, and no memory left. Each goes the way of `quick` when there is one, and over the border.
mod common;
use common::*;
use std::sync::Arc;
use tanda_core::builtins::{cost, Builtin, Cost, Run, ALL};
use tanda_core::types::{parse, signature};
use tanda_core::{Error, Type, Value};
use tanda_rt::Context;
use tanda_std::Lib;

fn weight(value: &Value) -> usize {
    match value {
        Value::Str(s) => s.len() / 1024,
        Value::Bytes(b) => b.len() / 1024,
        Value::List(items) => items.len() / 32,
        Value::Map(map) => map.len() / 16,
        _ => 0,
    }
}

fn put_letters(ty: &Type, letters: &[(char, Type)]) -> Type {
    let go = |t: &Type| put_letters(t, letters);
    match ty {
        Type::Param(c) => letters.iter().find(|(l, _)| l == c).unwrap().1.clone(),
        Type::List(t) => Type::List(Box::new(go(t))),
        Type::Option(t) => Type::Option(Box::new(go(t))),
        Type::Map(k, v) => Type::Map(Box::new(go(k)), Box::new(go(v))),
        Type::Result(k, v) => Type::Result(Box::new(go(k)), Box::new(go(v))),
        Type::Tuple(items) => Type::Tuple(items.iter().map(go).collect()),
        other => other.clone(),
    }
}

fn letter(r: &mut Random, name: &str, letter: char) -> Type {
    let some = |r: &mut Random, of: &[&str]| parse(of[r.below(of.len())]);
    match (name, letter) {
        ("list.sum", _) => some(r, &["Int", "Float"]),
        ("min" | "max" | "list.min" | "list.max" | "list.sort", _) => {
            some(r, &["Int", "Float", "Str", "Bool", "(Int, Str)", "[Float]", "Json", "Option<Float>", "Result<Int, Str>", "File", "Range"])
        }
        (_, 'K') => r.one(&keys()).clone(),
        ("list.csv" | "str.csv", _) => {
            if r.below(2) == 0 {
                record(Some("Row"), &[("name", "Str"), ("size", "Int"), ("rate", "Option<Float>")])
            } else {
                parse("{Str: Str}")
            }
        }
        ("str.json" | "str.jsonl" | "str.yaml" | "str.toml" | "json.to" | "to_json" | "to_json_pretty" | "to_yaml", _) => loop {
            let ty = r.one(&types()).clone();
            let text = ty.to_string();
            if !["Bytes", "Range", "File"].iter().any(|no| text.contains(no)) {
                return ty;
            }
        },
        _ => r.one(&types()).clone(),
    }
}

/// Text that the readers can mostly read
fn source(r: &mut Random, name: &str, ty: &Type) -> Option<Value> {
    let value = r.value(ty);
    let write = |name: &str, value: &Value| {
        let Some(Lib::Pure(run)) = tanda_std::lookup(name) else { panic!() };
        run(&[value.clone()], &[]).ok()
    };
    match name {
        "str.json" => write("to_json", &value),
        "str.jsonl" => write("to_json", &value).map(|line| Value::str(format!("{0}\n{0}\n", tanda_std::text(&line)))),
        "str.yaml" => write("to_yaml", &value),
        "str.csv" => write("list.csv", &Value::list(vec![value.clone(), value])),
        "json.to" => tanda_std::to_data(value).ok(),
        _ => None,
    }
}

struct Case {
    letters: Vec<Type>,
    types: Vec<Type>,
    result: Type,
    args: Vec<Value>,
}

fn case(r: &mut Random, b: &Builtin) -> Case {
    let sig = signature(b.sig);
    let mut letters = vec![];
    for c in b.sig.chars().filter(|c| c.is_ascii_uppercase()) {
        let alone = |t: &Type| t.to_string().split(|x: char| !x.is_ascii_alphanumeric()).any(|w| w.len() == 1 && w.starts_with(c));
        if sig.params.iter().chain([&sig.result]).any(alone) && !letters.iter().any(|(l, _)| *l == c) {
            letters.push((c, letter(r, b.name, c)));
        }
    }
    let types: Vec<Type> = sig.params.iter().map(|t| put_letters(t, &letters)).collect();
    let mut args: Vec<Value> = types.iter().map(|t| r.value(t)).collect();
    if let (Some((_, ty)), true) = (letters.first(), r.below(8) > 0) {
        if let Some(text) = source(r, b.name, ty) {
            args[0] = text;
        }
    }
    // What is looked for is often there.
    if let (Value::List(items), true) = (&args[0], ["list.contains", "list.index_of"].contains(&b.name) && r.below(2) == 0) {
        if !items.is_empty() {
            args[1] = r.one(items).clone();
        }
    }
    if let (Value::Map(map), true) = (&args[0], b.name.starts_with("map.") && args.len() > 1 && r.below(2) == 0) {
        if !map.is_empty() {
            args[1] = map.get_index(r.below(map.len())).unwrap().0 .0.clone();
        }
    }
    if let (Value::Str(text), "str.int" | "str.float") = (&args[0], b.name) {
        if text.len() < 1000 && r.below(4) > 0 {
            let (int, float) = (r.int(), r.float());
            args[0] = Value::str(if r.below(2) == 0 { format!(" {int}") } else { format!("{float}\n") });
        }
    }
    Case { result: put_letters(&sig.result, &letters), letters: letters.into_iter().map(|(_, t)| t).collect(), types, args }
}

#[test]
fn pure_ones_give_what_std_gives() {
    let turns: u64 = std::env::var("TURNS").map_or(150, |t| t.parse().unwrap());
    let mut errors = 0;
    for (i, b) in ALL.iter().enumerate().filter(|(_, b)| b.run == Run::Pure && !signature(b.sig).changes) {
        // The clock can go on between the two.
        if b.name == "now" {
            continue;
        }
        let Some(Lib::Pure(run)) = tanda_std::lookup(b.name) else { panic!("{}", b.name) };
        for turn in 0..turns {
            let mut r = Random(turn * 1000 + i as u64);
            let case = case(&mut r, b);
            let want = run(&case.args, &case.letters);
            let tables = one_call(b.name, &case.letters, &case.types, None, &case.result);
            let (limits, host) = (limits(), Memory::default());
            let mut c = Context::new(&limits, &tables, &host);
            c.heap.watch();
            let (args_ty, result_ty) = (tables.calls[0].args, tables.calls[0].result);
            let args = Value::Tuple(Arc::new(case.args.clone()));
            let (mut from, mut to) = (put(&mut c, args_ty, &args), room());
            let got = call(&mut c, "builtin", &[0, at(&mut from), at(&mut to)]).map(|_| take(&mut c, result_ty, &mut to));
            let about = || format!("{} turn {turn} {:?}: {want:?}, not {got:?}", b.name, case.types);
            let steps = match (&want, &got) {
                (Ok(want), Ok(got)) => {
                    assert!(same(want, got), "{}", about());
                    let all = case.args.iter().map(weight).sum::<usize>() + weight(want);
                    if cost(b.name) == Cost::Free {
                        0
                    } else {
                        all
                    }
                }
                (Err(want), Err(got)) => {
                    assert_eq!(want, got, "{}", about());
                    errors += 1;
                    0
                }
                _ => panic!("{}", about()),
            };
            assert_eq!(c.used(), steps as u64, "{}", about());
            assert!(same(&take(&mut c, args_ty, &mut from), &args), "{} changed its arguments", b.name);
            c.check_memory().unwrap_or_else(|e| panic!("{e}: {}", about()));
        }
    }
    assert!(errors > 100, "only {errors} errors were compared");
}

#[test]
fn changes_give_what_std_gives() {
    let turns: u64 = std::env::var("TURNS").map_or(400, |t| t.parse().unwrap());
    for (i, b) in ALL.iter().enumerate().filter(|(_, b)| signature(b.sig).changes) {
        let Some(Lib::Change(run)) = tanda_std::lookup(b.name) else { panic!("{}", b.name) };
        for turn in 0..turns {
            let mut r = Random(turn * 1000 + i as u64);
            let case = case(&mut r, b);
            let (mut want_place, more) = (case.args[0].clone(), &case.args[1..]);
            let want = run(&mut want_place, more);
            let tables = one_call(b.name, &case.letters, &case.types[1..], Some(&case.types[0]), &case.result);
            let (limits, host) = (limits(), Memory::default());
            let mut c = Context::new(&limits, &tables, &host);
            c.heap.watch();
            let (args_ty, result_ty, place_ty) = (tables.calls[0].args, tables.calls[0].result, tables.calls[0].place.unwrap());
            let args = Value::Tuple(Arc::new(more.to_vec()));
            let (mut from, mut to) = (put(&mut c, args_ty, &args), room());
            let mut place = put(&mut c, place_ty, &case.args[0]);
            // Sometimes another variable has it too, and must not see the change.
            let mut other = (r.below(2) == 0).then(|| {
                let other = place.clone();
                unsafe { tanda_rt::object::retain_value(&tables.types, place_ty, other.as_ptr() as *mut u8) };
                other
            });
            let got =
                call(&mut c, "builtin_change", &[0, at(&mut place), at(&mut from), at(&mut to)]).map(|_| take(&mut c, result_ty, &mut to));
            let about = || format!("{} turn {turn} {:?} {:?}: {want:?}, not {got:?}", b.name, case.types, case.args);
            let steps = match (&want, &got) {
                (Ok(want), Ok(got)) => {
                    assert!(same(want, got), "{}", about());
                    let all = more.iter().map(weight).sum::<usize>() + weight(want);
                    match cost(b.name) {
                        Cost::Free => 0,
                        Cost::Data => all,
                        Cost::Place => all + weight(&case.args[0]),
                    }
                }
                (Err(want), Err(got)) => {
                    assert_eq!(want, got, "{}", about());
                    0
                }
                _ => panic!("{}", about()),
            };
            assert_eq!(c.used(), steps as u64, "{}", about());
            assert!(same(&take(&mut c, place_ty, &mut place), &want_place), "{}", about());
            if let Some(other) = &mut other {
                assert!(same(&take(&mut c, place_ty, other), &case.args[0]), "{} changed another variable", about());
            }
            take(&mut c, args_ty, &mut from);
            c.check_memory().unwrap_or_else(|e| panic!("{e}: {}", about()));
        }
    }
}

#[test]
fn limits_are_kept() {
    let str_int = [Type::Str, Type::Int];
    let tables = one_call("str.repeat", &[], &str_int, None, &Type::Str);
    let host = Memory::default();
    let run = |limits: tanda_rt::Limits, text: &str, times: i64| -> Result<u64, Error> {
        let mut c = Context::new(&limits, &tables, &host);
        c.heap.watch();
        let args = Value::Tuple(Arc::new(vec![Value::str(text), Value::Int(times)]));
        let (mut from, mut to) = (put(&mut c, tables.calls[0].args, &args), room());
        let done = call(&mut c, "builtin", &[0, at(&mut from), at(&mut to)]).map(|_| take(&mut c, tables.calls[0].result, &mut to));
        take(&mut c, tables.calls[0].args, &mut from);
        c.check_memory().unwrap();
        done.map(|_| c.used())
    };
    let limited = |bytes, steps| tanda_rt::Limits { bytes, steps, ..limits() };
    assert_eq!(run(limited(5000, 4), "ab", 2048), Ok(4));
    assert_eq!(run(limited(5000, 3), "ab", 2048), Err(Error::new("R009", "more than 3 steps")));
    assert_eq!(run(limited(4095, 4), "ab", 2048), Err(Error::new("R009", "a text of more than 4095 bytes")));
    assert_eq!(run(limited(5000, 4), "ab", -1), Err(Error::new("R002", "-1 is negative")));
}

#[test]
fn the_host_is_behind_a_wall() {
    let tables = one_call("read", &[], &[Type::Str], None, &Type::Str);
    let long = "x".repeat(2100);
    for (mood, want, steps) in [
        ("", Ok(Value::str(&long)), 4),
        ("fail", Err(Error::new("R010", "no read")), 0),
        ("panic", Err(Error::new("R009", "a mistake of tanda itself: the host fell over in read")), 0),
        ("wrong", Err(Error::new("R009", "a mistake of tanda itself: expected Str, found ()")), 0),
    ] {
        let (limits, host) = (limits(), Memory { mood, ..Memory::default() });
        let mut c = Context::new(&limits, &tables, &host);
        c.heap.watch();
        let args = Value::Tuple(Arc::new(vec![Value::str(&long)]));
        let (mut from, mut to) = (put(&mut c, tables.calls[0].args, &args), room());
        let got = call(&mut c, "builtin", &[0, at(&mut from), at(&mut to)]).map(|_| take(&mut c, tables.calls[0].result, &mut to));
        assert_eq!(got, want);
        assert_eq!(c.used(), steps);
        take(&mut c, tables.calls[0].args, &mut from);
        c.check_memory().unwrap();
    }
}
