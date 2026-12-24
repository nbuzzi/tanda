//! `call`, `change` and `next_pair`
use super::*;
use std::sync::Arc;
use tanda_core::ast::BinOp;
use tanda_core::value::{Key, Map};
use tanda_layout::{How, Step};

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(Arc::new(entries.iter().map(|(k, v)| (Key(Value::str(k)), v.clone())).collect::<Map>()))
}
fn pair(a: Value, b: Value) -> Value {
    Value::Tuple(Arc::new(vec![a, b]))
}

impl Kit<'_> {
    /// Calls with these values. Gives the result, or the error with its place.
    fn call(&mut self, id: u64, args: &[Value]) -> Result<Value, String> {
        let call = &self.tables.calls[id as usize];
        let words: Vec<Vec<u64>> = call.args.iter().zip(args).map(|(ty, v)| self.run.runtime().words_of(*ty, v).unwrap()).collect();
        let status = self.rt("call", &[id, 1], &words.concat()).a;
        self.after(id, status, &words, 0)
    }
    fn after(&mut self, id: u64, status: u64, words: &[Vec<u64>], from: usize) -> Result<Value, String> {
        let call = &self.tables.calls[id as usize];
        let run = self.run.runtime();
        call.args.iter().zip(words).for_each(|(ty, words)| unsafe { run.release_words(run.parts(*ty), words) });
        let n = run.width(call.result);
        let words = self.area()[from..from + n].to_vec();
        if status == 1 {
            assert!(words.iter().all(|w| *w == 0));
            return Err(self.error().strip_suffix(" @3").expect("the place of the call").to_string());
        }
        let run = self.run.runtime();
        unsafe {
            let value = run.to_value(call.result, &words);
            run.release_words(run.parts(call.result), &words);
            Ok(value)
        }
    }
    /// Changes a place that somebody else has too, so that a change in the wrong place is seen. Gives the place after it too.
    fn change(&mut self, id: u64, place: &Value, args: &[Value]) -> (Value, Result<Value, String>) {
        let call = &self.tables.calls[id as usize];
        let ty = call.place.unwrap();
        let run = self.run.runtime();
        let before = run.words_of(ty, place).unwrap();
        let mut last = None;
        // Alone, and then shared
        for shared in [false, true] {
            let run = self.run.runtime();
            let given = if shared { before.clone() } else { run.words_of(ty, place).unwrap() };
            if shared {
                unsafe { crate::convert::retain_words(run.parts(ty), &given) };
            }
            let args: Vec<Vec<u64>> = call.args.iter().zip(args).map(|(ty, v)| run.words_of(*ty, v).unwrap()).collect();
            let n = given.len();
            let status = self.rt("change", &[id, 1, n as u64], &[given, args.concat()].concat()).a;
            let after = self.area()[..n].to_vec();
            let result = self.after(id, status, &args, n);
            let run = self.run.runtime();
            let now = unsafe {
                let now = run.to_value(ty, &after);
                run.release_words(run.parts(ty), &after);
                now
            };
            let all = (now, result);
            assert!(last.is_none_or(|old| seen_all(&old) == seen_all(&all)), "shared or not makes a difference");
            last = Some(all);
        }
        let run = self.run.runtime();
        unsafe {
            assert_eq!(seen(&run.to_value(ty, &before)), seen(place), "the other owner sees the change");
            run.release_words(run.parts(ty), &before);
        }
        last.unwrap()
    }
}

fn seen_all((place, result): &(Value, Result<Value, String>)) -> String {
    format!("{place:?} {result:?}")
}

#[test]
fn builtins_and_what_they_cost() {
    let mut plan = Plan::new();
    let sum = plan.builtin("list.sum", &["[Int]"], "Int");
    let get = plan.builtin("list.get", &["[Str]", "Int"], "Option<Str>");
    let first = plan.builtin("list.first", &["[Int]"], "Option<Int>");
    let int = plan.builtin("str.int", &["Str"], "Int");
    let len = plan.builtin("str.len", &["Str"], "Int");
    let read = plan.builtin("read", &["Str"], "Str");
    let lines = plan.builtin("str.lines", &["Str"], "[Str]");
    plan.test(Limits { bytes: 5000, ..Limits::default() }, |kit| {
        assert_eq!(kit.call(sum, &[ints(&(0..64).collect::<Vec<_>>())]), Ok(Value::Int(2016)));
        assert_eq!(kit.steps(), 2);
        assert_eq!(kit.call(sum, &[ints(&[i64::MAX, 1])]), Err("R001 the sum does not fit in Int".into()));
        assert_eq!(kit.call(get, &[strs(&["a", "b"]), Value::Int(-1)]), Ok(Value::some(Value::str("b"))));
        assert_eq!(kit.call(get, &[strs(&["a", "b"]), Value::Int(2)]), Ok(Value::None));
        assert_eq!(kit.call(first, &[ints(&[])]), Ok(Value::None));
        assert_eq!(kit.call(first, &[ints(&[0; 100])]), Ok(Value::some(Value::Int(0))));
        assert!(kit.call(int, &[Value::str("12kb")]).unwrap_err().starts_with("R004 "));
        assert_eq!(kit.steps(), 2, "nothing is counted for an error, or for one place");
        assert_eq!(kit.call(len, &[Value::str("é".repeat(1024))]), Ok(Value::Int(1024)));
        assert_eq!(kit.steps(), 4);
        assert_eq!(kit.call(lines, &[Value::str("a\nb")]), Ok(strs(&["a", "b"])));
        assert_eq!(kit.call(read, &[Value::str("missing")]), Err("R010 missing is not there".into()));
        assert_eq!(kit.call(read, &[Value::str("x".repeat(2048))]), Ok(Value::str("x".repeat(2048))));
        assert_eq!(kit.steps(), 8);
        let long = kit.call(read, &[Value::str("x".repeat(5001))]);
        assert_eq!(long, Err("R009 a text of more than 5000 bytes".into()));
    });
}

#[test]
fn bytes_without_a_copy() {
    let mut plan = Plan::new();
    let args = ["Bytes", "Int", "Int"];
    let calls = ["bytes.int_be", "bytes.int_le"].map(|name| (name, plan.builtin(name, &args, "Int")));
    let get = plan.builtin("bytes.get", &args[..2], "Option<Int>");
    plan.test(Limits::default(), |kit| {
        let data = Value::Bytes(Arc::new(vec![255, 254, 3, 4, 5, 6, 7, 8, 9]));
        // The builtin of the interpreter says what is right.
        for (name, id) in calls {
            let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup(name) else { panic!() };
            for (at, size) in [(0, 1), (0, 8), (1, 8), (2, 8), (2, 3), (-1, 2), (0, 9), (0, 0), (i64::MAX, 8), (8, 2), (1, -1)] {
                let args = [data.clone(), Value::Int(at), Value::Int(size)];
                assert_eq!(kit.call(id, &args), run(&args, &[]).map_err(|e| e.to_string()), "{name} {at} {size}");
            }
        }
        for (at, want) in [(0, Some(255)), (8, Some(9)), (9, None), (-1, None)] {
            assert_eq!(kit.call(get, &[data.clone(), Value::Int(at)]), Ok(Value::option(want.map(Value::Int))));
        }
        assert_eq!(kit.steps(), 0);
    });
}

/// Every form of a component, with and without a tag, against the builtins of the interpreter
#[test]
fn options_and_results() {
    let (int, text) = (Value::Int(5), Value::str("some text"));
    let kinds =
        [("Int", int, Value::Int(9)), ("Str", text, Value::str("another")), ("Option<Str>", Value::None, Value::some(Value::str("x")))];
    for (ty, value, other) in kinds {
        let (option, result) = (format!("Option<{ty}>"), format!("Result<{ty}, Str>"));
        let bad = Value::Err(Arc::new(Value::str("why")));
        let list = [
            ("option.is_some", vec![&*option], "Bool", vec![]),
            ("option.is_none", vec![&option], "Bool", vec![]),
            ("option.or", vec![&option, ty], ty, vec![other.clone()]),
            ("option.expect", vec![&option, "Str"], ty, vec![Value::str("it is missing")]),
            ("option.ok_or", vec![&option, "Str"], &result, vec![Value::str("why")]),
            ("result.is_ok", vec![&result], "Bool", vec![]),
            ("result.is_err", vec![&result], "Bool", vec![]),
            ("result.or", vec![&result, ty], ty, vec![other.clone()]),
            ("result.ok", vec![&result], &option, vec![]),
            ("result.err", vec![&result], "Option<Str>", vec![]),
        ];
        let mut plan = Plan::new();
        let ids: Vec<u64> = list.iter().map(|(name, args, result, _)| plan.builtin(name, args, result)).collect();
        plan.test(Limits::default(), |kit| {
            for ((name, _, _, more), id) in list.iter().zip(&ids) {
                let both = if name.starts_with("option") {
                    [Value::None, Value::some(value.clone())]
                } else {
                    [bad.clone(), Value::Ok(Arc::new(value.clone()))]
                };
                for first in both {
                    let args = [&[first][..], &more[..]].concat();
                    let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup(name) else { panic!() };
                    assert_eq!(kit.call(*id, &args), run(&args, &[]).map_err(|e| e.to_string()), "{name} {args:?}");
                }
            }
            assert_eq!(kit.steps(), 0);
        });
    }
}

#[test]
fn slices() {
    let mut plan = Plan::new();
    let ids = [
        (plan.call(What::Slice, None, &["[Str]", "Range"], "[Str]"), strs(&["a", "b", "c"]), "a list"),
        (plan.call(What::Slice, None, &["Str", "Range"], "Str"), Value::str("abc"), "a text"),
        (plan.call(What::Slice, None, &["Str", "Range"], "Str"), Value::str("é日c"), "a text"),
        (plan.call(What::Slice, None, &["Bytes", "Range"], "Bytes"), Value::Bytes(Arc::new(vec![1, 2, 3])), "data"),
    ];
    plan.test(Limits::default(), |kit| {
        let mut cut = |id: u64, value: &Value, a, b| kit.call(id, &[value.clone(), Value::Range(a, b)]).map(|v| seen(&v));
        for (id, value, what) in &ids {
            assert_eq!(cut(*id, value, 0, 3).unwrap(), seen(value));
            let error = |text: &str| Err(format!("R002 {text}"));
            assert_eq!(cut(*id, value, 1, 4), error(&format!("1..4 is outside of {what} of 3")));
            assert_eq!(cut(*id, value, -1, 3), error(&format!("-1..3 is outside of {what} of 3: begin it at x.len() - 1")));
            assert_eq!(cut(*id, value, 0, -2), error(&format!("0..-2 is outside of {what} of 3: end it at x.len() - 2")));
            assert_eq!(cut(*id, value, 2, 1), error(&format!("2..1 is outside of {what} of 3")));
        }
        assert_eq!(cut(ids[0].0, &ids[0].1, 1, 2).unwrap(), "[\"b\"]");
        assert_eq!(cut(ids[1].0, &ids[1].1, 1, 3).unwrap(), "\"bc\"");
        assert_eq!(cut(ids[2].0, &ids[2].1, 1, 3).unwrap(), "\"日c\"");
        assert_eq!(cut(ids[2].0, &ids[2].1, 3, 3).unwrap(), "\"\"");
        assert_eq!(kit.steps(), 0);
        assert_eq!(kit.call(ids[1].0, &[Value::str("x".repeat(5000)), Value::Range(1, 2100)]).unwrap(), Value::str("x".repeat(2099)));
        assert_eq!(kit.steps(), 2);
    });
}

#[test]
fn maps_and_json() {
    let mut plan = Plan::new();
    let new = plan.call(What::NewMap, None, &[], "{Str: Int}");
    let entry = plan.call(What::Entry, Some("{Str: Int}"), &["Str", "Int"], "()");
    let index = plan.call(What::Index, None, &["{Str: Int}", "Str"], "Int");
    let at = plan.call(What::Index, None, &["Json", "Int"], "Json");
    let field = plan.call(What::JsonField("size".into()), None, &["Json"], "Json");
    let items = plan.call(What::JsonItems, None, &["Json"], "[Json]");
    let wrap = plan.call(What::ToJson, None, &["[(Int, Option<Str>)]"], "Json");
    let wrap_list = plan.call(What::ToJson, None, &["[Json]"], "Json");
    let pairs = plan.call(What::NextPair, None, &["{Str: Int}"], "(Str, Int)");
    plan.test(Limits { items: 3, ..Limits::default() }, |kit| {
        let empty = kit.call(new, &[]).unwrap();
        let (one, done) = kit.change(entry, &empty, &[Value::str("a"), Value::Int(1)]);
        assert_eq!((&one, done), (&map(&[("a", Value::Int(1))]), Ok(Value::Unit)));
        let full = map(&[("a", Value::Int(1)), ("b", Value::Int(2)), ("c", Value::Int(3))]);
        assert_eq!(kit.change(entry, &full, &[Value::str("a"), Value::Int(9)]).1, Ok(Value::Unit));
        let error = kit.change(entry, &full, &[Value::str("d"), Value::Int(9)]).1;
        assert_eq!(error, Err("R009 a list of more than 3 values".into()));
        assert_eq!(kit.call(index, &[full.clone(), Value::str("b")]), Ok(Value::Int(2)));
        assert_eq!(kit.call(index, &[full.clone(), Value::str("x")]), Err("R002 no key \"x\" in {a, b, c}".into()));
        let json = Value::list(vec![full.clone(), Value::Null]);
        assert_eq!(kit.call(at, &[json.clone(), Value::Int(-1)]), Ok(Value::Null));
        assert_eq!(kit.call(at, &[json.clone(), Value::Int(2)]), Err("R002 no item 2 in a list of 2".into()));
        assert_eq!(kit.call(at, &[full.clone(), Value::Int(2)]), Err("R002 no key 2 in {a, b, c}".into()));
        assert_eq!(kit.call(field, &[map(&[("size", Value::Int(7))])]), Ok(Value::Int(7)));
        assert_eq!(kit.call(field, std::slice::from_ref(&full)), Err("R003 no field \"size\" in {a, b, c}".into()));
        assert_eq!(kit.call(field, std::slice::from_ref(&json)), Err("R003 no field \"size\" in a list of 2".into()));
        assert_eq!(kit.call(items, std::slice::from_ref(&json)), Ok(json.clone()));
        assert_eq!(kit.call(items, &[Value::Int(5)]), Err("R004 expected a list, found 5".into()));
        let rows = Value::list(vec![pair(Value::Int(1), Value::None), pair(Value::Int(2), Value::some(Value::str("x")))]);
        let data = Value::list(vec![Value::list(vec![Value::Int(1), Value::Null]), Value::list(vec![Value::Int(2), Value::str("x")])]);
        assert_eq!(kit.call(wrap, &[rows]), Ok(data));
        let deep = |n: usize| (0..n).fold(Value::Null, |v, _| Value::list(vec![v]));
        assert!(kit.call(wrap_list, &[deep(256)]).is_ok());
        assert_eq!(kit.call(wrap_list, &[deep(257)]).unwrap_err(), "R009 data nested more than 256 levels");
        assert_eq!(kit.steps(), 0);

        let block = kit.one("{Str: Int}", full.clone());
        let mut seen = vec![];
        for i in 0.. {
            if kit.rt("next_pair", &[pairs, block, i], &[]).a == 0 {
                break;
            }
            let words = kit.area()[..2].to_vec();
            seen.push(kit.take("(Str, Int)", &words));
        }
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[2], pair(Value::str("c"), Value::Int(3)));
        kit.free(block);
    });
}

#[test]
fn builtins_that_change_a_list() {
    let mut plan = Plan::new();
    let mut calls = vec![];
    // Alone, in a record with a wide neighbour that makes it a box, in a list, and in a map
    let wide = "(Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, [Str])";
    type Around = fn(Value) -> Value;
    let places: [(&str, Vec<Step>, Around); 4] = [
        ("[Str]", vec![], |v| v),
        (wide, vec![Step::Field(17)], |v| {
            let mut items = vec![Value::Int(3); 17];
            items.push(v);
            Value::Tuple(Arc::new(items))
        }),
        ("[[Str]]", vec![Step::Index], |v| Value::list(vec![v, strs(&["other"])])),
        ("{Int: [Str]}", vec![Step::Index], |v| Value::Map(Arc::new(Map::from_iter([(Key(Value::Int(0)), v)])))),
    ];
    let long: Vec<String> = (0..40).map(|i| format!("item {i}")).collect();
    let long = Value::list(long.iter().map(Value::str).collect());
    let new = Value::str("new one");
    let ops: Vec<(&str, Vec<&str>, &str, Vec<Value>)> = vec![
        ("list.push", vec!["Str"], "()", vec![new.clone()]),
        ("list.pop", vec![], "Option<Str>", vec![]),
        ("list.insert", vec!["Int", "Str"], "()", vec![Value::Int(1), new.clone()]),
        ("list.insert", vec!["Int", "Str"], "()", vec![Value::Int(-1), new.clone()]),
        ("list.remove", vec!["Int"], "Str", vec![Value::Int(-1)]),
        ("list.remove", vec!["Int"], "Str", vec![Value::Int(50)]),
        ("list.extend", vec!["[Str]"], "()", vec![long.clone()]),
    ];
    for (name, args, result, values) in &ops {
        for (place, path, around) in &places {
            let indexes = path.iter().filter(|s| matches!(s, Step::Index)).count();
            let types = [&vec!["Int"; indexes][..], &args[..]].concat();
            let id = plan.call(What::Change(builtins::find(name).unwrap().0, vec![], path.clone()), Some(place), &types, result);
            let values = [&vec![Value::Int(0); indexes][..], &values[..]].concat();
            calls.push((*name, id, *around, indexes, values));
        }
    }
    plan.test(Limits::default(), |kit| {
        for list in [strs(&[]), strs(&["one", "two"]), long.clone()] {
            for (name, id, around, indexes, values) in &calls {
                let Some(tanda_std::Lib::Change(run)) = tanda_std::lookup(name) else { panic!() };
                let mut want = list.clone();
                let result = run(&mut want, &values[*indexes..]).map_err(|e| e.to_string());
                let steps = kit.steps();
                let got = kit.change(*id, &around(list.clone()), values);
                assert_eq!(seen_all(&got), seen_all(&(around(want), result.clone())), "{name} {values:?} of {list:?}");
                let weight = |v: &Value| crate::value::weight(v) as u64;
                let costs = match (*name, result) {
                    ("list.push" | "list.pop", _) | (_, Err(_)) => 0,
                    ("list.extend", _) => 1,
                    _ => weight(&list),
                };
                assert_eq!(kit.steps() - steps, 2 * costs, "{name} of {list:?}");
            }
        }
    });
}

#[test]
fn setting_places() {
    let mut plan = Plan::new();
    let state = "(Int, {Str: [Int]}, Json, [Str])";
    let (field, at) = (Step::Field, Step::Index);
    let add = Some(BinOp::Add);
    let mut set = |path: Vec<Step>, op, args: &[&str]| plan.call(What::Set(path, op), Some(state), args, "()");
    let key = set(vec![field(1), at], None, &["Str", "[Int]"]);
    let item = set(vec![field(1), at, at], add, &["Str", "Int", "Int"]);
    let list = set(vec![field(1), at], add, &["Str", "[Int]"]);
    let json = set(vec![field(2), at, at], None, &["Str", "Int", "Json"]);
    let text = set(vec![field(3), at], add, &["Int", "Str"]);
    let number = set(vec![field(0)], Some(BinOp::Div), &["Int"]);
    let set_field = What::Change(builtins::find("json.set").unwrap().0, vec![], vec![field(2)]);
    let set_field = plan.call(set_field, Some(state), &["Str", "Json"], "()");
    let gone = What::Change(builtins::find("map.remove").unwrap().0, vec![], vec![field(1)]);
    let gone = plan.call(gone, Some(state), &["Str"], "Option<[Int]>");
    plan.test(Limits::default(), |kit| {
        let make =
            |n: i64, m: &[(&str, Value)], j: Value, texts: &[&str]| Value::Tuple(Arc::new(vec![Value::Int(n), map(m), j, strs(texts)]));
        let data = |j: Value| map(&[("a", Value::list(vec![j, Value::Null]))]);
        let start = make(7, &[("k", ints(&[1, 2]))], data(Value::Int(1)), &["x", "y"]);
        let s = Value::str;
        let mut good = |id, args: &[Value], want: Value| {
            let (after, result) = kit.change(id, &start, args);
            assert_eq!(result, Ok(Value::Unit));
            assert_eq!(seen(&after), seen(&want));
        };
        let same = || data(Value::Int(1));
        good(key, &[s("n"), ints(&[5])], make(7, &[("k", ints(&[1, 2])), ("n", ints(&[5]))], same(), &["x", "y"]));
        good(item, &[s("k"), Value::Int(-1), Value::Int(40)], make(7, &[("k", ints(&[1, 42]))], same(), &["x", "y"]));
        good(list, &[s("k"), ints(&[3])], make(7, &[("k", ints(&[1, 2, 3]))], same(), &["x", "y"]));
        good(json, &[s("a"), Value::Int(0), s("t")], make(7, &[("k", ints(&[1, 2]))], data(s("t")), &["x", "y"]));
        good(text, &[Value::Int(1), s("ou")], make(7, &[("k", ints(&[1, 2]))], same(), &["x", "you"]));
        good(number, &[Value::Int(2)], make(3, &[("k", ints(&[1, 2]))], same(), &["x", "y"]));
        let mut bad = |id, args: &[Value], error: &str| {
            let (after, result) = kit.change(id, &start, args);
            assert_eq!(result, Err(error.into()));
            assert_eq!(seen(&after), seen(&start));
        };
        bad(item, &[s("no"), Value::Int(0), Value::Int(1)], "R002 no key \"no\" in {k}");
        bad(item, &[s("k"), Value::Int(2), Value::Int(1)], "R002 no item 2 in a list of 2");
        bad(item, &[s("k"), Value::Int(0), Value::Int(i64::MAX)], "R001 1 + 9223372036854775807 does not fit in Int");
        bad(text, &[Value::Int(2), s("ou")], "R002 no item 2 in a list of 2");
        bad(number, &[Value::Int(0)], "R001 7 / 0: division by zero");
        let deep = (0..255).fold(Value::Null, |v, _| Value::list(vec![v]));
        let error = kit.change(json, &start, &[s("a"), Value::Int(0), deep.clone()]).1;
        assert_eq!(error, Err("R009 data nested more than 256 levels".into()));
        assert_eq!(kit.change(set_field, &start, &[s("a"), deep]).1, Ok(Value::Unit));
        assert_eq!(kit.steps(), 0);
        let (after, was) = kit.change(gone, &start, &[s("k")]);
        assert_eq!((was, seen(&after)), (Ok(Value::some(ints(&[1, 2]))), seen(&make(7, &[], same(), &["x", "y"]))));
    });
}

#[test]
fn ends_of_loops() {
    let mut plan = Plan::new();
    let mut end = |how, key: &str, result: &str| plan.call(What::Combine(how), None, &["[Str]", key], result);
    let sort = end(How::Sort, "[Int]", "[Str]");
    let by_text = end(How::Sort, "[(Float, Str)]", "[Str]");
    let (min, max) = (end(How::Min, "[Int]", "Option<Str>"), end(How::Max, "[Int]", "Option<Str>"));
    let group = end(How::Group, "[Int]", "{Int: [Str]}");
    let split = end(How::Partition, "[Bool]", "([Str], [Str])");
    plan.test(Limits::default(), |kit| {
        let list = strs(&["one", "two", "three", "four"]);
        let keys = ints(&[2, 1, 2, 1]);
        let args = [list.clone(), keys];
        assert_eq!(kit.call(sort, &args), Ok(strs(&["two", "four", "one", "three"])));
        let some = |text: &str| Ok(Value::some(Value::str(text)));
        assert_eq!((kit.call(min, &args), kit.call(max, &args)), (some("two"), some("one")));
        assert_eq!(kit.call(min, &[strs(&[]), ints(&[])]), Ok(Value::None));
        let groups = [(Key(Value::Int(2)), strs(&["one", "three"])), (Key(Value::Int(1)), strs(&["two", "four"]))];
        assert_eq!(seen(&kit.call(group, &args).unwrap()), seen(&Value::Map(Arc::new(Map::from_iter(groups)))));
        let yes = Value::list([true, false, false, true].map(Value::Bool).to_vec());
        assert_eq!(kit.call(split, &[list.clone(), yes]), Ok(pair(strs(&["one", "four"]), strs(&["two", "three"]))));
        let keys = [(1.0, "b"), (f64::NAN, ""), (1.0, "a"), (-f64::NAN, "")].map(|(x, s)| pair(Value::Float(x), Value::str(s)));
        assert_eq!(kit.call(by_text, &[list, Value::list(keys.to_vec())]), Ok(strs(&["four", "three", "one", "two"])));
        assert_eq!(kit.steps(), 0);
        let many: Vec<i64> = (0..100).collect();
        let texts = Value::list(many.iter().map(|_| Value::str("x")).collect());
        kit.call(sort, &[texts, ints(&many)]).unwrap();
        assert_eq!(kit.steps(), 3);
    });
}
