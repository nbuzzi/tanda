//! Functions of lists on their blocks: the builtins of the interpreter say what is right, and no item may become a value on the way.
use super::*;
use std::sync::Arc;
use tanda_core::types::{EnumType, Shape};
use tanda_layout::How;

fn tuple(items: Vec<Value>) -> Value {
    Value::Tuple(Arc::new(items))
}

/// Gives the result, and how many values were converted for it.
fn call(kit: &mut Kit, id: u64, args: &[Value]) -> (Result<Value, String>, usize) {
    let call = &kit.tables.calls[id as usize];
    let words: Vec<Vec<u64>> = call.args.iter().zip(args).map(|(ty, v)| kit.rt_ref().words_of(*ty, v).unwrap()).collect();
    let before = kit.rt_ref().converted.get();
    let status = kit.rt("call", &[id, 1], &words.concat()).a;
    let converted = kit.rt_ref().converted.get() - before;
    let run = kit.run.runtime();
    // What it gave has to live on without its arguments.
    call.args.iter().zip(&words).for_each(|(ty, words)| unsafe { run.release_words(run.parts(*ty), words) });
    if status == 1 {
        return (Err(kit.error().strip_suffix(" @3").expect("the place of the call").to_string()), converted);
    }
    let n = kit.rt_ref().width(call.result);
    let words = kit.area()[..n].to_vec();
    let run = kit.run.runtime();
    unsafe {
        let value = run.to_value(call.result, &words);
        run.release_words(run.parts(call.result), &words);
        (Ok(value), converted)
    }
}

/// Lists of each kind that is compared on its components
fn kinds() -> Vec<(&'static str, Vec<Value>)> {
    let nan = f64::NAN;
    let floats = [1.5, -0.0, nan, 0.0, f64::INFINITY, -nan, 1.5, f64::NEG_INFINITY, -7.25, 0.0, -0.0, nan];
    let texts = [
        "b",
        "",
        "a\0",
        "a",
        "same start and b",
        "same start and a",
        "ñ",
        "a",
        "日本",
        "same start",
        "b",
        "\u{ff}",
        "aaaaaaaa",
        "aaaaaaaab",
    ];
    let some = |v: Option<Value>| Value::option(v);
    let float = |x: f64| Value::Float(x);
    vec![
        ("Int", (0..40).map(|i| Value::Int(i * 7919 % 23 - 11)).chain([i64::MIN, i64::MAX, 0].map(Value::Int)).collect()),
        ("Float", floats.map(float).to_vec()),
        ("Bool", [true, false, true, true, false].map(Value::Bool).to_vec()),
        ("Str", texts.map(Value::str).to_vec()),
        ("Bytes", [&[1u8, 2][..], &[], &[255], &[1]].map(|b| Value::Bytes(Arc::new(b.to_vec()))).to_vec()),
        ("(Bool, Str)", (0..20).map(|i| tuple(vec![Value::Bool(i % 3 == 0), Value::str(texts[i % 7])])).collect()),
        ("(Float, Int)", (0..20).map(|i| tuple(vec![float(floats[i % 12]), Value::Int(i as i64 % 2)])).collect()),
        ("Option<Int>", (0..9).map(|i| some((i % 4 > 0).then(|| Value::Int(2 - i % 5)))).collect()),
        ("Option<Str>", (0..9).map(|i| some((i % 4 > 0).then(|| Value::str(texts[i % 5])))).collect()),
        ("Option<(Int, Str)>", (0..9).map(|i| some((i % 4 > 0).then(|| tuple(vec![Value::Int(1), Value::str(texts[i % 5])])))).collect()),
        ("Option<Option<Str>>", vec![Value::None, some(Some(Value::None)), some(Some(some(Some(Value::str("x"))))), Value::None]),
        ("((), Int)", vec![tuple(vec![Value::Unit, Value::Int(2)]), tuple(vec![Value::Unit, Value::Int(1)])]),
    ]
}

/// Those that are compared as values of the interpreter
fn others() -> Vec<(&'static str, Vec<Value>)> {
    let wide = |last: &str| tuple((0..16).map(|_| Value::Int(1)).chain([Value::str(last)]).collect());
    vec![
        ("[Int]", vec![ints(&[2, 1]), ints(&[]), ints(&[2]), ints(&[2, 1])]),
        ("(Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Str)", ["b", "a", "b"].map(wide).to_vec()),
    ]
}

fn same(name: &str, args: &[Value]) -> Result<String, String> {
    let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup(name) else { panic!("{name}") };
    run(args, &[]).map(|v| seen(&v)).map_err(|e| e.to_string())
}

#[test]
fn every_kind_as_in_the_interpreter() {
    for (direct, kinds) in [(true, kinds()), (false, others())] {
        for (ty, all) in kinds {
            let mut plan = Plan::new();
            let (list, lists) = (format!("[{ty}]"), format!("[[{ty}]]"));
            let (option, counted, zipped) = (format!("Option<{ty}>"), format!("[(Int, {ty})]"), format!("[({ty}, {ty})]"));
            let n = |n: i64| vec![Value::Int(n)];
            let nothing = vec![vec![]];
            let wanted: Vec<Vec<Value>> = all.iter().map(|v| vec![v.clone()]).collect();
            let sizes: Vec<Vec<Value>> = [0, 1, 3, 1000, -1].map(n).to_vec();
            let calls: Vec<(&str, u64, Vec<Vec<Value>>)> = [
                ("list.contains", vec![&*list, ty], "Bool", wanted.clone()),
                ("list.index_of", vec![&list, ty], "Option<Int>", wanted),
                ("list.min", vec![&list], &option, nothing.clone()),
                ("list.max", vec![&list], &option, nothing.clone()),
                ("list.sort", vec![&list], &list, nothing.clone()),
                ("list.unique", vec![&list], &list, nothing.clone()),
                ("list.rev", vec![&list], &list, nothing.clone()),
                ("list.take", vec![&list, "Int"], &list, sizes.clone()),
                ("list.skip", vec![&list, "Int"], &list, sizes.clone()),
                ("list.chunks", vec![&list, "Int"], &lists, sizes),
                ("list.enumerate", vec![&list], &counted, nothing),
                ("list.zip", vec![&list, &list], &zipped, vec![vec![Value::list(all[1..].to_vec())]]),
            ]
            .into_iter()
            .map(|(name, args, result, more)| (name, plan.builtin(name, &args, result), more))
            .collect();
            plan.test(Limits::default(), |kit| {
                for part in [&all[..], &all[..1], &[], &all[1..]] {
                    for (name, id, more) in &calls {
                        for more in more {
                            let args = [&[Value::list(part.to_vec())][..], more].concat();
                            let (got, converted) = call(kit, *id, &args);
                            assert_eq!(got.map(|v| seen(&v)), same(name, &args), "{name} {args:?}");
                            assert!(!direct || converted == 0, "{name} of {ty} converted {converted} values");
                        }
                    }
                }
            });
        }
    }
}

#[test]
fn enums_by_their_variants() {
    let ty = Arc::new(EnumType { name: "Level".into(), variants: ["Low", "Mid", "High"].map(|n| (n.into(), vec![])).to_vec() });
    let level = |variant| Value::Enum(Arc::new(tanda_core::value::EnumValue { of: ty.clone(), variant, args: vec![] }));
    let mut plan = Plan::new();
    let list = plan.tables.types.id(&Type::List(Box::new(Type::Enum(ty.clone()))));
    let what = What::Builtin(builtins::find("list.sort").unwrap().0, vec![]);
    plan.tables.calls.push(Call { what, args: vec![list], place: None, result: list });
    plan.test(Limits::default(), |kit| {
        let args = [Value::list([2, 0, 1, 2, 0].map(level).to_vec())];
        let (got, converted) = call(kit, 0, &args);
        assert_eq!((got.map(|v| seen(&v)), converted), (same("list.sort", &args), 0));
    });
}

#[test]
fn sums_and_texts() {
    let mut plan = Plan::new();
    let (int, float) = (plan.builtin("list.sum", &["[Int]"], "Int"), plan.builtin("list.sum", &["[Float]"], "Float"));
    let join = plan.builtin("list.join", &["[Str]", "Str"], "Str");
    let flatten = plan.builtin("list.flatten", &["[[Str]]"], "[Str]");
    let split = plan.builtin("str.split", &["Str", "Str"], "[Str]");
    let parts = ["str.lines", "str.words", "str.chars"].map(|name| (name, plan.builtin(name, &["Str"], "[Str]")));
    plan.test(Limits::default(), |kit| {
        let mut check = |name: &str, id: u64, args: &[Value]| {
            let (got, converted) = call(kit, id, args);
            assert_eq!(got.map(|v| seen(&v)), same(name, args), "{name} {args:?}");
            assert_eq!(converted, 0, "{name} {args:?}");
        };
        for all in [&[1, 2, 3][..], &[], &[i64::MAX, 1, -1], &[-1, i64::MAX, 1], &[i64::MIN, -1]] {
            check("list.sum", int, &[ints(all)]);
        }
        for all in [&[-0.0][..], &[0.1, 0.2, 0.3], &[f64::MAX, f64::MAX, f64::NEG_INFINITY], &[f64::NAN]] {
            check("list.sum", float, &[Value::list(all.iter().map(|x| Value::Float(*x)).collect())]);
        }
        for all in [&["a", "b", "ñ"][..], &["", ""], &["one"], &["", "x", ""], &["ab", "cd"]] {
            for between in ["", ",", "; ", "é"] {
                check("list.join", join, &[strs(all), Value::str(between)]);
            }
        }
        check("list.flatten", flatten, &[Value::list(vec![strs(&["a", "b c"]), strs(&[]), strs(&["d"])])]);
        check("list.flatten", flatten, &[Value::list(vec![])]);
        let ascii: String = (0..128u8).map(char::from).collect();
        let texts = [
            "",
            " ",
            "one",
            " two  words\t\u{b}and\u{c}more\r\n",
            "a\r\nb\n\nc\r",
            "\n",
            "é日 \u{85}x\u{2003}y\u{a0}",
            "a,b,,c,",
            ",",
            &ascii,
        ];
        for text in texts {
            for (name, id) in parts {
                check(name, id, &[Value::str(text)]);
            }
            for by in [",", " ", "", "\r\n", "é", "b"] {
                check("str.split", split, &[Value::str(text), Value::str(by)]);
            }
        }
        assert_eq!(call(kit, float, &[Value::list(vec![])]).0.map(|v| seen(&v)), Ok("0.0".into()));
        assert_eq!(call(kit, join, &[strs(&[]), Value::str(", ")]).0, Ok(Value::str("")));
    });
}

#[test]
fn what_they_cost_and_their_limits() {
    let mut plan = Plan::new();
    let sort = plan.builtin("list.sort", &["[Int]"], "[Int]");
    let contains = plan.builtin("list.contains", &["[Str]", "Str"], "Bool");
    let words = plan.builtin("str.words", &["Str"], "[Str]");
    let join = plan.builtin("list.join", &["[Str]", "Str"], "Str");
    let flatten = plan.builtin("list.flatten", &["[[Int]]"], "[Int]");
    let take = plan.builtin("list.take", &["[Int]", "Int"], "[Int]");
    plan.test(Limits { items: 100, bytes: 3000, steps: 20, ..Limits::default() }, |kit| {
        let numbers = ints(&(0..96).rev().collect::<Vec<_>>());
        call(kit, sort, std::slice::from_ref(&numbers)).0.unwrap();
        assert_eq!(kit.steps(), 6);
        call(kit, contains, &[strs(&["x"; 64]), Value::str("y".repeat(2048))]).0.unwrap();
        assert_eq!(kit.steps(), 10);
        call(kit, words, &[Value::str("a ".repeat(64))]).0.unwrap();
        assert_eq!(kit.steps(), 12);
        call(kit, take, &[numbers.clone(), Value::Int(32)]).0.unwrap();
        assert_eq!(kit.steps(), 16);
        let error = |text: &str| Err(format!("R009 {text}"));
        assert_eq!(call(kit, words, &[Value::str("a ".repeat(101))]).0, error("a list of more than 100 values"));
        let thousand = Value::str("x".repeat(1000));
        assert_eq!(call(kit, join, &[Value::list(vec![thousand; 3]), Value::str(",")]).0, error("a text of more than 3000 bytes"));
        assert_eq!(call(kit, flatten, &[Value::list(vec![numbers.clone(); 2])]).0, error("a list of more than 100 values"));
        assert_eq!(call(kit, take, &[numbers.clone(), Value::Int(-1)]).0, Err("R002 -1 is negative".into()));
        assert_eq!(kit.steps(), 16, "nothing is counted for an error");
        assert_eq!(call(kit, sort, &[numbers]).0, error("more than 20 steps"));
    });
}

/// One list that is long, looked at many times: the work may not grow with its length more than looking does.
#[test]
fn keys_are_not_converted() {
    let mut plan = Plan::new();
    let mut end = |how, key: &str, result: &str| plan.call(What::Combine(how), None, &["[(Str, Int)]", key], result);
    let sort = end(How::Sort, "[(Int, Str)]", "[(Str, Int)]");
    let best = end(How::Min, "[Float]", "Option<(Str, Int)>");
    let split = end(How::Partition, "[Bool]", "([(Str, Int)], [(Str, Int)])");
    let lists = end(How::Sort, "[[Int]]", "[(Str, Int)]");
    let group = end(How::Group, "[(Str, Bool)]", "{(Str, Bool): [(Str, Int)]}");
    plan.test(Limits::default(), |kit| {
        let item = |i: i64| tuple(vec![Value::str(format!("item {}", i % 10)), Value::Int(i)]);
        let all: Vec<Value> = (0..200).map(item).collect();
        let list = Value::list(all.clone());
        let keys = |key: &dyn Fn(i64) -> Value| Value::list((0..200).map(key).collect());
        let place = |i: i64| (i * 37 % 10, format!("{}", i % 3), i);
        let mut order: Vec<i64> = (0..200).collect();
        order.sort_by_key(|i| place(*i));
        let sorted = Value::list(order.iter().map(|i| all[*i as usize].clone()).collect());
        let by = keys(&|i| tuple(vec![Value::Int(place(i).0), Value::str(place(i).1)]));
        assert_eq!(call(kit, sort, &[list.clone(), by]), (Ok(sorted.clone()), 0));
        // A key that has to be converted gives the same.
        let by = keys(&|i| ints(&[place(i).0, i % 3]));
        assert_eq!(call(kit, lists, &[list.clone(), by]).0, Ok(sorted));
        let by = keys(&|i| Value::Float(if i == 7 { f64::NAN } else { -((i % 50) as f64) }));
        assert_eq!(call(kit, best, &[list.clone(), by]), (Ok(Value::some(all[49].clone())), 0));
        let by = keys(&|i| Value::Bool(i % 7 == 0));
        let (yes, no): (Vec<_>, Vec<_>) = all.iter().cloned().zip(0..).partition(|(_, i)| i % 7 == 0);
        let side = |side: Vec<(Value, i32)>| Value::list(side.into_iter().map(|(v, _)| v).collect());
        assert_eq!(call(kit, split, &[list.clone(), by]), (Ok(tuple(vec![side(yes), side(no)])), 0));
        let key = |i: i64| tuple(vec![Value::str(format!("k{}", i * 7 % 5)), Value::Bool(i % 2 == 0)]);
        let mut groups: tanda_core::value::Map<Vec<Value>> = Default::default();
        (0..200).for_each(|i| groups.entry(tanda_core::value::Key(key(i))).or_default().push(all[i as usize].clone()));
        let want: tanda_core::value::Map = groups.into_iter().map(|(k, v)| (k, Value::list(v))).collect();
        let (got, converted) = call(kit, group, &[list, keys(&key)]);
        assert_eq!(seen(&got.unwrap()), seen(&Value::Map(Arc::new(want))));
        // Each item and its two parts, each of the ten groups, and the map
        assert!(converted < 200 * 3 + 10 * 4 + 3, "{converted}");
    });
}

fn record(fields: &[(&str, &str)]) -> Type {
    let fields = fields.iter().map(|(name, ty)| ((*name).into(), parse(ty))).collect();
    Type::Record(Arc::new(Shape { name: Some("Row".into()), fields }))
}

#[test]
fn csv_goes_into_the_list() {
    let small = [("name", "Str"), ("size", "Int"), ("price", "Float"), ("good", "Bool"), ("note", "Option<Str>"), ("n", "Option<Int>")];
    let names: Vec<String> = (0..18).map(|i| format!("c{i}")).collect();
    let wide: Vec<(&str, &str)> = names.iter().map(|n| (&**n, "Str")).collect();
    let wide_text = format!("{}\n{}\n", names.join(","), ["a long enough text"; 18].join(","));
    let good = "size,name,x,good,price,n\n5,\"a \"\"b\"\"\",1,true,1.5,\n\n-7,ñandú,,False,2,8\r\n 9 ,,,TRUE,NaN,3";
    let texts = [
        good,
        "",
        "\u{feff}name,size,price,good\n",
        "name,size,price\na,1,2\n",
        "name,size,price,good\na,1,2,true\nb,x,2,true\nc,y,2,true\n",
        "name,size,price,good\na,1,2,true\nb,1,2\n",
        "name,size,price,good\na,1,2,maybe\n",
        "name,size,price,good\na,1,inf,true\nb,1,1e999,true\n",
        "name,size,size,good\na,1,2,true\n",
        "name,size,price,good,n\na,1,2,true,x\n",
        "name,size,price,good\n\"a,1,2,true\n",
    ];
    for (row, texts) in [(record(&small), &texts[..]), (record(&wide), &[&*wide_text][..]), (record(&[("a", "[Int]")]), &["a\n1"][..])] {
        let mut plan = Plan::new();
        let str_ = plan.ty("Str");
        let rows = plan.tables.types.id(&Type::List(Box::new(row.clone())));
        let what = What::Builtin(builtins::find("str.csv").unwrap().0, vec![row.clone()]);
        plan.tables.calls.push(Call { what, args: vec![str_], place: None, result: rows });
        let types = [row];
        let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup("str.csv") else { panic!() };
        plan.test(Limits::default(), |kit| {
            for text in texts {
                let args = [Value::str(text)];
                let want = run(&args, &types).map(|v| seen(&v)).map_err(|e| e.to_string());
                let (got, converted) = call(kit, 0, &args);
                assert_eq!(got.map(|v| seen(&v)), want, "{text}");
                assert!(converted <= 6, "only the options are converted: {converted}");
            }
        });
    }
}

/// A mistake in a later row comes before the limit.
#[test]
fn csv_and_the_limit() {
    let row = record(&[("a", "Str"), ("b", "Int")]);
    let mut plan = Plan::new();
    let str_ = plan.ty("Str");
    let rows = plan.tables.types.id(&Type::List(Box::new(row.clone())));
    let what = What::Builtin(builtins::find("str.csv").unwrap().0, vec![row]);
    plan.tables.calls.push(Call { what, args: vec![str_], place: None, result: rows });
    plan.test(Limits { items: 2, ..Limits::default() }, |kit| {
        let text = "a,b\nsome text,1\nsome text,2\n";
        assert!(call(kit, 0, &[Value::str(text)]).0.is_ok());
        let over = format!("{text}more text,3\n");
        assert_eq!(call(kit, 0, &[Value::str(&over)]).0, Err("R009 a list of more than 2 values".into()));
        let wrong = format!("{over}more text,x\n");
        assert_eq!(call(kit, 0, &[Value::str(wrong)]).0, Err("R004 [3].b: expected Int, found \"x\" (line 5)".into()));
    });
}

/// Nothing is left or freed twice, whichever request finds no memory.
#[test]
fn memory_ends_in_each_of_them() {
    let texts = strs(&["zebra one", "apple two", "melon three", "apple two"]);
    let text = Value::str("a,name\n1,some words of\n2,another text\n3,and one more\n4,last ones\n5,no more");
    let row = record(&[("a", "Option<Int>"), ("name", "Str")]);
    for which in 0..11 {
        for fail_at in 1.. {
            let mut plan = Plan::new();
            let one = |plan: &mut Plan, name: &str, result: &str| (plan.builtin(name, &["[Str]"], result), vec![texts.clone()]);
            let (id, args) = match which {
                0 => one(&mut plan, "list.sort", "[Str]"),
                1 => one(&mut plan, "list.unique", "[Str]"),
                2 => one(&mut plan, "list.rev", "[Str]"),
                3 => one(&mut plan, "list.enumerate", "[(Int, Str)]"),
                4 => one(&mut plan, "list.max", "Option<Str>"),
                5 => (plan.builtin("list.chunks", &["[Str]", "Int"], "[[Str]]"), vec![texts.clone(), Value::Int(1)]),
                6 => (plan.builtin("list.join", &["[Str]", "Str"], "Str"), vec![texts.clone(), Value::str(", ")]),
                7 => (plan.builtin("str.words", &["Str"], "[Str]"), vec![text.clone()]),
                8 => (plan.builtin("str.split", &["Str", "Str"], "[Str]"), vec![text.clone(), Value::str("\n")]),
                9 => (plan.call(What::Combine(How::Partition), None, &["[Str]", "[Bool]"], "([Str], [Str])"), {
                    vec![texts.clone(), Value::list([true, false, true, false].map(Value::Bool).to_vec())]
                }),
                _ => {
                    let str_ = plan.ty("Str");
                    let rows = plan.tables.types.id(&Type::List(Box::new(row.clone())));
                    let what = What::Builtin(builtins::find("str.csv").unwrap().0, vec![row.clone()]);
                    plan.tables.calls.push(Call { what, args: vec![str_], place: None, result: rows });
                    (0, vec![text.clone()])
                }
            };
            let ended = std::cell::Cell::new(false);
            plan.test_with(Limits::default(), Checks { keep: true, fail_at: Some(fail_at) }, |kit| {
                let call = &kit.tables.calls[id as usize];
                let mut given = vec![];
                for (ty, value) in call.args.iter().zip(&args) {
                    match kit.run.runtime().words_of(*ty, value) {
                        Ok(words) => given.push((*ty, words)),
                        Err(_) => break,
                    }
                }
                if given.len() == args.len() {
                    let words = given.iter().flat_map(|(_, w)| w.clone()).collect::<Vec<_>>();
                    if kit.rt("call", &[id, 1], &words).a == 0 {
                        ended.set(true);
                        let n = kit.rt_ref().width(call.result);
                        let made = kit.area()[..n].to_vec();
                        let run = kit.run.runtime();
                        unsafe { run.release_words(run.parts(call.result), &made) };
                    } else {
                        assert_eq!(kit.error(), "R009 there is no more memory @3");
                    }
                }
                let run = kit.run.runtime();
                given.iter().for_each(|(ty, words)| unsafe { run.release_words(run.parts(*ty), words) });
            });
            if ended.get() {
                break;
            }
            assert!(fail_at < 100, "{which} never ends");
        }
    }
}
