//! Lists, texts, and what works on any type
use super::*;
use tanda_ir::{ASCII, ROOM};

fn marked(block: u64) -> bool {
    unsafe { heap::read::<u32>(block as *const u8, 12) & ASCII != 0 }
}
fn room_of(block: u64) -> u64 {
    unsafe { heap::read(block as *const u8, ROOM) }
}

#[test]
fn boxes() {
    let mut plan = Plan::new();
    let wide = plan.ty("(Str, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int)");
    let block = plan.tables.types.list[wide as usize].block.unwrap();
    plan.test(Limits::default(), |kit| {
        let new = kit.rt("block_new", &[block.into()], &[]).a;
        assert_eq!((count_of(new), unsafe { heap::read::<u64>(new as *const u8, 16) }), (1, 0));
        let text = kit.text("inside of it");
        unsafe { heap::write(new as *mut u8, 16, text) };
        assert_eq!(kit.rt("block_own", &[new], &[]).a, new);
        kit.keep(new);
        let copy = kit.rt("block_own", &[new], &[]).a;
        assert_ne!(copy, new);
        assert_eq!((count_of(new), count_of(copy), count_of(text)), (1, 1, 2));
        kit.free(new);
        // As compiled code does it when the count became 0
        unsafe { heap::write(copy as *mut u8, 0, 0i64) };
        kit.rt("free", &[copy], &[]);
        assert_eq!(kit.run.in_use(), (0, 0));
    });
}

#[test]
fn lists() {
    let mut plan = Plan::new();
    let list = plan.ty("[Str]");
    let kind = plan.tables.types.list[list as usize].block.unwrap() as u64;
    let limits = Limits { items: 40, ..Limits::default() };
    plan.test(limits, |kit| {
        let new = kit.rt("list_new", &[kind, 3], &[]).a;
        assert_eq!((len_of(new), room_of(new), count_of(new)), (0, 3, 1));
        let more = kit.rt("list_room", &[new, 2, 1], &[]);
        assert_eq!(more, Pair { a: 0, b: new });
        // Growing doubles.
        let grown = kit.rt("list_room", &[new, 4, 1], &[]).b;
        assert_eq!(room_of(grown), 6);
        let words = kit.one("[Str]", strs(&["one", "two", "three"]));
        let both = kit.rt("list_extend", &[grown, words, 1], &[]).b;
        let both = kit.rt("list_extend", &[both, words, 1], &[]).b;
        kit.keep(both);
        let own = kit.rt("list_own", &[both], &[]).a;
        assert_ne!(own, both);
        assert_eq!(count_of(both), 1);
        assert_eq!(kit.take("[Str]", &[own]), strs(&["one", "two", "three", "one", "two", "three"]));
        kit.fails("list_room", &[both, 35, 1], &[], "R009 a list of more than 40 values");
        // Never more room than items are allowed: compiled code only asks for room when there is none.
        let new = kit.rt("list_new", &[kind, 25], &[]).a;
        let new = kit.rt("list_room", &[new, 26, 1], &[]).b;
        assert_eq!(room_of(new), 40);
        kit.free(new);
        // To itself, when somebody else has it too
        kit.keep(words);
        let twice = kit.rt("list_extend", &[words, words, 1], &[]).b;
        assert_eq!(kit.take("[Str]", &[twice]), strs(&["one", "two", "three", "one", "two", "three"]));
        kit.free(words);
        assert_eq!(kit.steps(), 0);
    });
}

#[test]
fn ranges_cost_when_asked() {
    let mut plan = Plan::new();
    let list = plan.ty("[Int]");
    let kind = plan.tables.types.list[list as usize].block.unwrap() as u64;
    plan.test(Limits { items: 1000, ..Limits::default() }, |kit| {
        let range = |a: i64, b: i64, costs| [kind, a as u64, b as u64, 1, costs];
        let free = kit.rt("list_range", &range(-3, 97, 0), &[]).b;
        assert_eq!((kit.steps(), len_of(free)), (0, 100));
        assert_eq!(kit.take("[Int]", &[free]), ints(&(-3..97).collect::<Vec<_>>()));
        let paid = kit.rt("list_range", &range(0, 100, 1), &[]).b;
        assert_eq!(kit.steps(), 3);
        kit.free(paid);
        let empty = kit.rt("list_range", &range(5, 0, 1), &[]).b;
        assert_eq!(kit.take("[Int]", &[empty]), ints(&[]));
        kit.fails("list_range", &range(i64::MIN, i64::MAX, 1), &[], "R009 a list of more than 1000 values");
    });
}

#[test]
fn items_without_size() {
    let mut plan = Plan::new();
    let list = plan.ty("[()]");
    let kind = plan.tables.types.list[list as usize].block.unwrap() as u64;
    plan.test(Limits::default(), |kit| {
        let new = kit.rt("list_new", &[kind, 1 << 40], &[]).a;
        let new = kit.rt("list_room", &[new, 1000, 1], &[]).b;
        kit.free(new);
    });
}

#[test]
fn texts_grow() {
    Plan::new().test(Limits { bytes: 5000, ..Limits::default() }, |kit| {
        let (abc, accent) = (kit.text("abc"), kit.text("é"));
        assert!(marked(abc) && !marked(accent));
        let mut text = kit.text("");
        assert!(count_of(text) < 0, "there is one empty text");
        text = kit.rt("text_add", &[text, abc, 1], &[]).b;
        assert_eq!(text, abc);
        text = kit.rt("text_add", &[text, abc, 1], &[]).b;
        assert!(text != abc && marked(text));
        let mut moves = 0;
        for _ in 0..500 {
            let new = kit.rt("text_add", &[text, abc, 1], &[]).b;
            moves += usize::from(new != text);
            text = new;
        }
        assert!(moves < 12, "{moves} copies");
        text = kit.rt("text_add", &[text, accent, 1], &[]).b;
        assert!(!marked(text));
        assert_eq!(kit.rt("text_equal", &[text, text], &[]).a, 1);
        assert_eq!(kit.rt("text_equal", &[text, abc], &[]).a, 0);
        kit.keep(text);
        let twice = kit.rt("text_add", &[text, text, 1], &[]).b;
        assert_eq!(kit.steps(), 0, "compiled code counts it");
        assert_eq!((len_of(twice), len_of(text)), (3016, 1508));
        kit.fails("text_add", &[twice, twice, 1], &[], "R009 a text of more than 5000 bytes");
        [text, abc, accent].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn joins_count_their_parts() {
    let limits = Limits { bytes: 10_000, ..Limits::default() };
    Plan::new().test(limits, |kit| {
        let big = "x".repeat(2047);
        let (a, b, c) = (kit.text(&big), kit.text("é"), kit.text(&big));
        for (costs, steps) in [(0, 1), (1, 1 + 4), (2, 1 + 4 + 2), (3, 1 + 4 + 2)] {
            let joined = kit.rt("text_join", &[3, costs, 1], &[a, b, c]).b;
            assert_eq!(kit.take("Str", &[joined]), Value::str(format!("{big}é{big}")));
            assert_eq!(kit.steps(), steps);
        }
        let empty = kit.text("");
        assert_eq!(kit.rt("text_join", &[3, 0, 1], &[empty, b, empty]).b, b);
        kit.free(b);
        assert_eq!(kit.rt("text_join", &[0, 0, 1], &[]).b, empty);
        kit.fails("text_join", &[5, 0, 1], &[a, a, a, a, a], "R009 a text of more than 10000 bytes");
        [a, b, c].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn characters() {
    Plan::new().test(Limits::default(), |kit| {
        let text = kit.text("aé日😀");
        let (mut at, mut seen) = (0, vec![]);
        loop {
            let next = kit.rt("next_char", &[text, at], &[]);
            if next.a == 0 {
                break;
            }
            at = next.b;
            seen.push(kit.take("Str", &[next.a]));
        }
        assert_eq!(Value::list(seen), strs(&["a", "é", "日", "😀"]));
        kit.free(text);
    });
}

#[test]
fn any_type() {
    let mut plan = Plan::new();
    let (row, floats) = (plan.ty("(Int, [Float])"), plan.ty("[Float]"));
    let (json, float) = (plan.ty("Json"), plan.ty("Float"));
    let (int, text) = (plan.ty("Int"), plan.ty("Str"));
    plan.test(Limits::default(), |kit| {
        let list = |items: &[f64]| Value::list(items.iter().map(|x| Value::Float(*x)).collect());
        let (a, b) = (kit.one("[Float]", list(&[1.0; 100])), kit.one("[Float]", list(&[1.0; 64])));
        let two = |a: u64, b: u64| [1, a, 1, b];
        // The weight of a record is 0.
        assert_eq!(kit.rt("equal", &[row.into(), 1], &two(a, a)), Pair { a: 0, b: 1 });
        assert_eq!((kit.rt("equal", &[row.into(), 1], &two(a, b)), kit.steps()), (Pair { a: 0, b: 0 }, 0));
        assert_eq!((kit.rt("equal", &[floats.into(), 1], &[a, b]).b, kit.steps()), (0, 2));
        assert_eq!((kit.rt("order", &[floats.into(), 1], &[a, b]).b, kit.steps()), (2, 4));
        assert_eq!((kit.rt("same", &[floats.into()], &[a, a]).a, kit.steps()), (1, 4));
        let nan = f64::NAN.to_bits();
        assert_eq!(kit.rt("order", &[float.into(), 1], &[nan, nan]).b, 3);
        assert_eq!(kit.rt("equal", &[float.into(), 1], &[nan, nan]).b, 0);
        assert_eq!(kit.rt("equal", &[float.into(), 1], &[0, (-0.0f64).to_bits()]).b, 1);
        let j = kit.one("Json", ints(&(0..64).collect::<Vec<_>>()));
        assert_eq!((kit.rt("equal", &[json.into(), 1], &[j, j]).b, kit.steps()), (1, 6));

        assert_eq!((kit.rt("print", &[json.into(), 1], &[j]).a, kit.steps()), (0, 8));
        assert_eq!(kit.rt("print", &[int.into(), 1], &[7]).a, 0);
        assert_eq!(kit.said()[1], "7");
        let shape = kit.text(">5");
        let shown = kit.rt("format", &[int.into(), shape, 1], &[42]).b;
        assert_eq!(kit.take("Str", &[shown]), Value::str("   42"));
        let word = kit.text("word");
        let refused = kit.text("+");
        let error = "R004 format \"+\" is for numbers, this is Str";
        kit.fails("format", &[text.into(), refused, 1], &[word], error);
        assert_eq!(kit.rt("show", &[text.into()], &[word]).a, word);
        kit.free(word);
        [a, b, j, shape, word, refused].into_iter().for_each(|t| kit.free(t));
        let rest = kit.rt("float_rem", &[(-7.5f64).to_bits(), 2f64.to_bits()], &[]).a;
        assert_eq!(f64::from_bits(rest), -1.5);
    });
}

/// Whole numbers around every length, and the ends
fn numbers() -> Vec<i64> {
    let powers = (0..19).map(|n| 10i64.pow(n));
    let near = powers.flat_map(|p| [p - 1, p, p + 1, 5 * (p / 10), p / 3]);
    let both: Vec<i64> = near.chain([i64::MAX, i64::MAX - 1, 42, 100, 1010, 99_999]).flat_map(|x| [x, -x]).collect();
    both.into_iter().chain([i64::MIN, i64::MIN + 1]).collect()
}

fn floats() -> Vec<f64> {
    let mut all = vec![0.0, -0.0, 1.0, 1.5, -2.25, 1e16, 1e-7, 123456789.125, f64::MAX, f64::MIN_POSITIVE, 5e-324, 1.0 / 3.0];
    all.extend([f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY]);
    all
}

#[test]
fn numbers_become_the_text_of_the_interpreter() {
    let mut plan = Plan::new();
    let (int, float, bool) = (plan.ty("Int"), plan.ty("Float"), plan.ty("Bool"));
    plan.test(Limits::default(), |kit| {
        let ints = numbers().into_iter().map(|x| (int, x as u64, Value::Int(x)));
        let floats = floats().into_iter().map(|x| (float, x.to_bits(), Value::Float(x)));
        let bools = [false, true].map(|x| (bool, u64::from(x), Value::Bool(x)));
        for (ty, word, value) in ints.chain(floats).chain(bools) {
            let shown = kit.rt("show", &[ty.into()], &[word]).a;
            assert!(marked(shown));
            assert_eq!(kit.take("Str", &[shown]), Value::str(tanda_std::text(&value)));
        }
        // One digit needs no block.
        let digit = kit.rt("show", &[int.into()], &[7]).a;
        assert!(count_of(digit) < 0);
        assert_eq!((kit.run.in_use(), kit.steps()), ((0, 0), 0));
    });
}

#[test]
fn numbers_in_a_text_need_no_block() {
    Plan::new().test(Limits { bytes: 5000, ..Limits::default() }, |kit| {
        let (key, accent, empty) = (kit.text("key "), kit.text(" é "), kit.text(""));
        let (blocks, _) = kit.run.in_use();
        // text, Int, Bool, Float, text, Float
        let marks = 1 << 2 | 2 << 4 | 3 << 6 | 3 << 10;
        for x in numbers() {
            let parts = [key, x as u64, 1, 1.5f64.to_bits(), accent, f64::NAN.to_bits()];
            let made = kit.rt("text_build", &[6, marks, 1, 1], &parts).b;
            assert_eq!((kit.run.in_use().0, marked(made)), (blocks + 1, false));
            assert_eq!(kit.take("Str", &[made]), Value::str(format!("key {x}true1.5 é NaN")));
        }
        // Short ones without a Float are written in one go: texts of every length next to numbers
        let line = "0123456789abcdefghijklmnopqrstuvwxyz".repeat(3);
        for (x, n) in numbers().into_iter().flat_map(|x| [(x, x as usize % 100), (x, x as usize % 18)]) {
            let (word, yes) = (kit.text(&line[..n]), x & 1);
            let parts = [word, x as u64, yes as u64, word];
            let want = Value::str(format!("{0}{x}{1}{0}", &line[..n], yes == 1));
            let made = kit.rt("text_build", &[4, 1 << 2 | 2 << 4, 0, 1], &parts).b;
            assert!(marked(made));
            assert_eq!(kit.take("Str", &[made]), want);
            let grown = kit.rt("text_grow", &[empty, 4, 1 << 2 | 2 << 4, 0, 1], &parts).b;
            assert!(marked(grown));
            assert_eq!(kit.take("Str", &[grown]), want);
            kit.free(word);
        }
        for (part, ascii) in [(key, true), (accent, false)] {
            let made = kit.rt("text_build", &[2, 1, 1, 1], &[8, part]).b;
            assert_eq!(marked(made), ascii);
            kit.free(made);
        }
        let digit = kit.rt("text_build", &[3, 1 << 2, 1, 1], &[empty, 3, empty]).b;
        assert!(count_of(digit) < 0);
        assert_eq!(kit.take("Str", &[digit]), Value::str("3"));
        let made = kit.rt("text_build", &[2, 2 << 2, 0, 1], &[key, 0]).b;
        assert_eq!(kit.take("Str", &[made]), Value::str("key false"));
        // 40 parts: those behind the 32nd are texts.
        let mut parts = [7; 40];
        parts[32..].fill(key);
        let all = (0..32).fold(0, |marks, i| marks | 1 << (2 * i));
        let made = kit.rt("text_build", &[40, all, 1, 1], &parts).b;
        assert_eq!(kit.take("Str", &[made]), Value::str("7".repeat(32) + &"key ".repeat(8)));
        [key, accent].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn a_text_grows_by_parts() {
    let limits = Limits { bytes: 10_000, ..Limits::default() };
    Plan::new().test(limits, |kit| {
        let (key, big) = (kit.text("key"), kit.text(&"é".repeat(1024)));
        let none = -1i64 as u64;
        let mut text = kit.text("begin");
        let mut moves = 0;
        for i in 0..500 {
            let new = kit.rt("text_grow", &[text, 2, 1 << 2, none, 1], &[key, i]).b;
            moves += usize::from(new != text);
            text = new;
        }
        assert!(moves < 14, "{moves} copies");
        assert!(marked(text));
        let want = (0..500).fold("begin".to_string(), |s, i| format!("{s}key{i}"));
        // Somebody else has it too, also as one of the parts.
        kit.keep(text);
        let twice = kit.rt("text_grow", &[text, 2, 1 << 2, none, 1], &[text, 5]).b;
        assert_eq!(kit.steps(), 2);
        assert_eq!(kit.take("Str", &[twice]), Value::str(format!("{want}{want}5")));
        assert_eq!(kit.take("Str", &[text]), Value::str(want));
        // As an f-string it counts twice, and without one each part counts.
        for (inside, parts, steps) in [(0, [big, big], 8), (none, [big, big], 4), (0, [key, big], 4), (none, [key, big], 2)] {
            let (before, text) = (kit.steps(), kit.text("a"));
            let new = kit.rt("text_grow", &[text, 2, 0, inside, 1], &parts).b;
            assert_eq!(kit.steps() - before, steps);
            assert!(!marked(new));
            kit.free(new);
        }
        // Nothing to add, and only one part to add to nothing
        let (text, empty) = (kit.text("some"), kit.text(""));
        assert_eq!(kit.rt("text_grow", &[text, 2, 0, 0, 1], &[empty, empty]).b, text);
        let new = kit.rt("text_grow", &[empty, 2, 0, 0, 1], &[key, empty]).b;
        assert_eq!((kit.take("Str", &[new]), len_of(empty)), (Value::str("key"), 0));
        assert_eq!(kit.rt("text_grow", &[empty, 1, 0, 0, 1], &[big]).b, big);
        kit.free(big);
        // The text is gone after an error, which has the place of the f-string when that alone is too long.
        assert_eq!(kit.rt("text_grow", &[text, 5, 0, 0, 1], &[big; 5]).a, 1);
        assert_eq!(kit.error(), "R009 a text of more than 10000 bytes @0");
        let text = kit.text(&"x".repeat(9000));
        kit.fails("text_grow", &[text, 1, 0, 0, 1], &[big], "R009 a text of more than 10000 bytes");
        [key, big].into_iter().for_each(|t| kit.free(t));
    });
}

/// Every builtin with code of its own gives what `crates/std` gives, as value or error, and counts the weights.
#[test]
fn builtins_without_values() {
    let mut plan = Plan::new();
    let mut one =
        |name: &'static str, args: &'static [&'static str], result: &'static str| (name, args, result, plan.builtin(name, args, result));
    let two: &[&str] = &["Str", "Str"];
    let mut calls = vec![];
    for name in ["str.trim", "str.trim_start", "str.trim_end", "str.upper", "str.lower"] {
        calls.push(one(name, &["Str"], "Str"));
    }
    for name in ["str.lines", "str.words", "str.chars"] {
        calls.push(one(name, &["Str"], "[Str]"));
    }
    calls.extend([one("str.int", &["Str"], "Int"), one("str.float", &["Str"], "Float"), one("str.split", two, "[Str]")]);
    calls.extend(["str.contains", "str.starts_with", "str.ends_with"].map(|name| one(name, two, "Bool")));
    calls.extend(["str.strip_prefix", "str.strip_suffix"].map(|name| one(name, two, "Option<Str>")));
    calls.push(one("str.find", two, "Option<Int>"));
    calls.push(one("str.replace", &["Str", "Str", "Str"], "Str"));
    let (long, spaces) = (format!("  {} é\n", "ab c\r\n".repeat(900)), " \t ".repeat(900));
    let texts =
        ["", "a", "é", "ab", " a b ", "a\r\nb\n\n", "aXbX", "éXé", " -12 ", "1.5", "NaN", "9223372036854775808", "ÀßX", &long, &spaces];
    let small = Limits { bytes: 1500, items: 3, ..Limits::default() };
    for limits in [Limits::default(), small] {
        let mut plan = Plan::new();
        for (name, args, result, id) in &calls {
            assert_eq!(plan.builtin(name, args, result), *id);
        }
        plan.test(limits.clone(), |kit| {
            for (name, args, result, id) in &calls {
                let Some(tanda_std::Lib::Pure(run)) = tanda_std::lookup(name) else { panic!() };
                let others: &[&str] = if args.len() == 1 { &[""] } else { &["", "a", "X", "é", "b\r\n", "aXbX", " "] };
                for (text, other, new) in texts.iter().flat_map(|t| others.iter().flat_map(move |o| ["", "-", "éé"].map(|n| (*t, *o, n))))
                {
                    let values: Vec<Value> = [text, other, new][..args.len()].iter().map(Value::str).collect();
                    let words: Vec<u64> = values.iter().map(|v| kit.one("Str", v.clone())).collect();
                    let before = kit.steps();
                    let failed = kit.rt("call", &[*id, 1], &words).a == 1;
                    let steps = kit.steps() - before;
                    let show = || format!("{name}{values:?}");
                    let want = run(&values, &[]).map_err(|e| e.to_string());
                    let weight = |v: &Value| crate::value::weight(v) as u64;
                    let larger = match &want {
                        Ok(Value::Str(s)) if s.len() > limits.bytes => Some(format!("R009 a text of more than {} bytes", limits.bytes)),
                        Ok(Value::List(l)) if l.len() > limits.items => Some(format!("R009 a list of more than {} values", limits.items)),
                        _ => None,
                    };
                    match larger.map_or(want, Err) {
                        Err(error) => {
                            assert!(failed, "{}", show());
                            assert_eq!(kit.error(), format!("{error} @3"), "{}", show());
                            assert_eq!(steps, 0, "{}", show());
                        }
                        Ok(want) => {
                            assert!(!failed, "{}: {}", show(), kit.error());
                            assert_eq!(steps, values.iter().map(weight).sum::<u64>() + weight(&want), "{}", show());
                            let width = kit.tables.types.parts(kit.ty(result)).len();
                            let out = kit.area()[..width].to_vec();
                            assert_eq!(seen(&kit.take(result, &out)), seen(&want), "{}", show());
                        }
                    }
                    words.into_iter().for_each(|t| kit.free(t));
                }
            }
        });
    }
}

#[test]
fn joins_a_list() {
    let mut plan = Plan::new();
    let join = plan.builtin("list.join", &["[Str]", "Str"], "Str");
    plan.test(Limits { bytes: 40_000, ..Limits::default() }, |kit| {
        let many = vec!["é1234567"; 1000];
        for items in [&[][..], &["a"], &["", ""], &["", "b", ""], &["ab", "é"], &["ab", "cd"], &many] {
            for between in ["", ",", ", ", "é"] {
                let words = [kit.one("[Str]", strs(items)), kit.text(between)];
                let (before, blocks) = (kit.steps(), kit.run.in_use().0);
                assert_eq!(kit.rt("call", &[join, 1], &words).a, 0);
                let made = kit.area()[0];
                let want = items.join(between);
                assert_eq!(kit.steps() - before, (items.len() / 32 + want.len() / 1024) as u64);
                assert!(kit.run.in_use().0 <= blocks + 1);
                assert_eq!(marked(made), want.is_ascii());
                assert_eq!(kit.take("Str", &[made]), Value::str(&want));
                words.into_iter().for_each(|w| kit.free(w));
            }
        }
        let words = [kit.one("[Str]", strs(&["12345678"; 5001])), kit.text("")];
        kit.fails("call", &[join, 1], &words, "R009 a text of more than 40000 bytes");
        words.into_iter().for_each(|w| kit.free(w));
    });
}
