#![allow(clippy::cloned_ref_to_slice_refs)]
use super::*;
use std::sync::Arc;
use std::time::Instant;
use tanda_core::builtins::{Run, ALL};
use tanda_core::types::{parse as ty, signature, EnumType, Shape};
use tanda_core::value::{EnumValue, Key, Record};

mod data;

fn s(text: &str) -> Value {
    Value::str(text)
}
fn i(x: i64) -> Value {
    Value::Int(x)
}
fn f(x: f64) -> Value {
    Value::Float(x)
}
fn l(items: impl IntoIterator<Item = Value>) -> Value {
    Value::list(items.into_iter().collect())
}
fn t(items: impl IntoIterator<Item = Value>) -> Value {
    Value::Tuple(Arc::new(items.into_iter().collect()))
}
fn m(items: impl IntoIterator<Item = (Value, Value)>) -> Value {
    Value::Map(Arc::new(items.into_iter().map(|(k, v)| (Key(k), v)).collect()))
}
fn some(v: Value) -> Value {
    Value::some(v)
}
fn call_as(name: &str, args: &[Value], types: &[Type]) -> Res {
    match lookup(name) {
        Some(Lib::Pure(f)) => f(args, types),
        _ => panic!("{name} is not a pure function"),
    }
}
fn call(name: &str, args: &[Value]) -> Value {
    call_as(name, args, &[]).unwrap_or_else(|e| panic!("{name}: {e}"))
}
fn error(name: &str, args: &[Value]) -> String {
    error_as(name, args, &[])
}
fn error_as(name: &str, args: &[Value], types: &[Type]) -> String {
    match call_as(name, args, types) {
        Ok(v) => panic!("{name} gave {v:?}"),
        Err(e) => {
            assert!(!e.msg.contains('\n'), "more than one line: {}", e.msg);
            e.to_string()
        }
    }
}
fn change(name: &str, place: &mut Value, args: &[Value]) -> Res {
    match lookup(name) {
        Some(Lib::Change(f)) => f(place, args),
        _ => panic!("{name} does not change anything"),
    }
}
/// Reads text as this type.
fn read(format: &str, text: &str, ty: &Type) -> Res {
    call_as(&format!("str.{format}"), &[s(text)], std::slice::from_ref(ty))
}

fn shape(name: Option<&str>, fields: &[(&str, Type)]) -> Type {
    let fields = fields.iter().map(|(n, t)| (Arc::from(*n), t.clone())).collect();
    Type::Record(Arc::new(Shape {
        name: name.map(Arc::from),
        args: vec![],
        fields,
        defaults: Default::default(),
        guard: Default::default(),
    }))
}
fn row() -> Type {
    shape(Some("Row"), &[("name", Type::Str), ("size", Type::Int), ("note", ty("Option<Str>"))])
}
fn record(of: &Type, fields: Vec<Value>) -> Value {
    let Type::Record(shape) = of else { panic!() };
    let names = shape.fields.iter().map(|(n, _)| n.clone()).collect();
    Value::Record(Arc::new(Record { name: shape.name.clone(), names, fields }))
}
fn figure() -> Arc<EnumType> {
    let variants =
        vec![(Arc::from("Point"), vec![]), (Arc::from("Circle"), vec![Type::Float]), (Arc::from("Rect"), vec![Type::Int, Type::Str])];
    Arc::new(EnumType { name: Arc::from("Shape"), args: vec![], interface: false, variants })
}
fn variant(of: &Arc<EnumType>, variant: u32, args: Vec<Value>) -> Value {
    Value::Enum(Arc::new(EnumValue { of: of.clone(), variant, args }))
}

#[test]
fn has_every_pure_builtin_and_nothing_else() {
    let mut names = std::collections::HashSet::new();
    for (name, lib) in tables() {
        assert!(names.insert(*name), "{name} is there twice");
        let (_, builtin) = tanda_core::builtins::find(name).unwrap_or_else(|| panic!("{name} is not a builtin"));
        assert_eq!(builtin.run, Run::Pure, "{name}");
        assert_eq!(matches!(lib, Lib::Change(_)), signature(builtin.sig).changes, "{name}");
    }
    for builtin in ALL.iter().filter(|b| b.run == Run::Pure) {
        assert!(names.contains(builtin.name), "{} is missing", builtin.name);
        assert!(lookup(builtin.name).is_some());
    }
    assert!(lookup("list.map").is_none() && lookup("read").is_none() && lookup("").is_none());
}

#[test]
fn wrong_arguments_never_panic() {
    let some_values = [
        Value::Unit,
        i(-1),
        i(i64::MIN),
        f(f64::NAN),
        s("ñ"),
        l([]),
        l([s("a"), i(1)]),
        m([]),
        Value::None,
        Value::Null,
        Value::Range(0, 3),
    ];
    for (_, lib) in tables() {
        for a in &some_values {
            for b in &some_values {
                for args in [vec![], vec![a.clone()], vec![a.clone(), b.clone()], vec![a.clone(), b.clone(), i(2)]] {
                    match lib {
                        Lib::Pure(f) => drop(f(&args, &[])),
                        Lib::Change(f) => drop(f(&mut l([i(1)]), &args).and_then(|_| f(&mut m([]), &args))),
                    }
                }
            }
        }
    }
}

#[test]
fn numbers() {
    assert_eq!(call("min", &[i(2), i(1)]), i(1));
    assert_eq!(call("max", &[s("a"), s("b")]), s("b"));
    assert_eq!(call("int.pow", &[i(2), i(62)]), i(1 << 62));
    assert_eq!(call("int.pow", &[i(0), i(0)]), i(1));
    assert_eq!(call("int.pow", &[i(-1), i(i64::MAX)]), i(-1));
    assert_eq!(call("int.pow", &[i(-2), i(63)]), i(i64::MIN));
    assert!(error("int.pow", &[i(2), i(63)]).starts_with("R001 2.pow(63) does not fit"));
    assert!(error("int.pow", &[i(3), i(i64::MAX)]).starts_with("R001"));
    assert!(error("int.pow", &[i(2), i(-1)]).starts_with("R001 the exponent -1 is negative"));
    assert!(error("int.abs", &[i(i64::MIN)]).starts_with("R001"));
    assert_eq!(call("float.round", &[f(-2.5)]), i(-3));
    // A large number is written short: not with its three hundred zeros.
    assert_eq!(error("float.round", &[f(1e300)]), "R001 1e300 does not fit in Int");
    assert_eq!(call("float.round", &[f(0.49999999999999994)]), i(0));
    assert_eq!(call("float.floor", &[f(-0.5)]), i(-1));
    assert_eq!(call("float.ceil", &[f(0.1)]), i(1));
    assert_eq!(call("float.floor", &[f(-9.223372036854776e18)]), i(i64::MIN));
    for x in [f64::NAN, f64::INFINITY, 9.223372036854776e18] {
        assert!(error("float.floor", &[f(x)]).starts_with("R001"));
    }
    // The exact bits are in `tests/floats.rs`. Here only that each name has its function, with the arguments in their order.
    assert_eq!(call("float.pow", &[f(2.0), f(-3.0)]), f(0.125));
    assert_eq!(call("float.sin", &[f(1.0)]), f(0.8414709848078965));
    assert_eq!(call("float.cos", &[f(1.0)]), f(0.5403023058681398));
    assert_eq!(call("float.atan2", &[f(1.0), f(-2.0)]), f(2.677945044588987));
    assert!(error("float.atan2", &[f(1.0), i(2)]).starts_with("R004 expected Float, found Int"));
    assert_eq!(call("float.fixed", &[f(1.005), i(1)]), s("1.0"));
    assert_eq!(call("float.fixed", &[f(2.0), i(0)]), s("2"));
    assert!(error("float.fixed", &[f(1.0), i(-1)]).starts_with("R001"));
    assert!(error("float.fixed", &[f(1.0), i(1 << 40)]).starts_with("R001"));
}

#[test]
fn dates() {
    let date = |x| call("date", &[i(x)]);
    assert_eq!(date(0), s("1970-01-01T00:00:00Z"));
    assert_eq!(date(1_769_853_600), s("2026-01-31T10:00:00Z"));
    assert_eq!(date(951_782_400), s("2000-02-29T00:00:00Z"));
    assert_eq!(date(4_107_542_399), s("2100-02-28T23:59:59Z"));
    assert_eq!(date(4_107_542_400), s("2100-03-01T00:00:00Z"));
    assert_eq!(date(-1), s("1969-12-31T23:59:59Z"));
    assert_eq!(date(253_402_300_799), s("9999-12-31T23:59:59Z"));
    assert_eq!(date(-62_167_219_200), s("0000-01-01T00:00:00Z"));
    assert!(error("date", &[i(i64::MAX)]).starts_with("R001"));
    // Every day of 800 years follows the one before.
    let month = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let (mut y, mut mo, mut d) = (1600, 1, 1);
    for day in -135_140..157_000i64 {
        assert_eq!(date(day * 86_400), s(&format!("{y:04}-{mo:02}-{d:02}T00:00:00Z")));
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        d += 1;
        if d > month[mo - 1] + i32::from(mo == 2 && leap) {
            (mo, d) = (mo + 1, 1);
        }
        if mo > 12 {
            (y, mo) = (y + 1, 1);
        }
    }
}

#[test]
fn text_counts_characters() {
    assert_eq!(call("str.len", &[s("ñandú")]), i(5));
    assert_eq!(call("str.find", &[s("ñandú"), s("ú")]), some(i(4)));
    assert_eq!(call("str.find", &[s("abc"), s("z")]), Value::None);
    assert_eq!(call("str.chars", &[s("añ")]), l([s("a"), s("ñ")]));
    assert_eq!(call("str.lines", &[s("a\r\nb\n\nc\n")]), l([s("a"), s("b"), s(""), s("c")]));
    assert_eq!(call("str.words", &[s("  a \t b\n")]), l([s("a"), s("b")]));
    assert_eq!(call("str.split", &[s("a,,b"), s(",")]), l([s("a"), s(""), s("b")]));
    assert!(error("str.split", &[s("ab"), s("")]).contains("chars()"));
    assert_eq!(call("str.split_once", &[s("k=v=w"), s("=")]), some(t([s("k"), s("v=w")])));
    assert_eq!(call("str.trim", &[s(" a ")]), s("a"));
    assert_eq!(call("str.trim_start", &[s(" a ")]), s("a "));
    assert_eq!(call("str.strip_prefix", &[s("abc"), s("a")]), some(s("bc")));
    assert_eq!(call("str.strip_suffix", &[s("abc"), s("a")]), Value::None);
    assert_eq!(call("str.upper", &[s("ñß")]), s("ÑSS"));
    assert_eq!(call("str.replace", &[s("aXbX"), s("X"), s("--")]), s("a--b--"));
    assert_eq!(call("str.replace", &[s("ab"), s(""), s("-")]), s("-a-b-"));
    assert_eq!(call("str.repeat", &[s("ab"), i(3)]), s("ababab"));
    assert_eq!(call("path_join", &[s("a/"), s("/b.txt")]), s("a/b.txt"));
    assert_eq!(call("path_join", &[s(""), s("b")]), s("b"));
    assert_eq!(call("path_join", &[s("/"), s("b")]), s("/b"));
}

/// Texts out of pieces that matter for cutting: every kind of white space, line ends, and characters of two, three and four bytes whose
/// bytes are close to the ones of white space.
fn mixed_texts(seed: u64, count: usize) -> Vec<String> {
    const PIECES: &[&str] = &[
        "a", "b", "word", " ", "  ", "\n", "\r", "\r\n", "\t", "\u{b}", "\u{c}", ",", "\u{85}", "\u{a0}", "\u{1680}", "\u{2003}",
        "\u{2028}", "\u{202f}", "\u{205f}", "\u{3000}", "ñ", "Â", "\u{2010}", "\u{200b}", "\u{feff}", "あ", "😀", "\u{1c}", "\u{1f}",
        "\u{0}", "!", "\u{7f}",
    ];
    let mut random = Random(seed);
    (0..count).map(|n| (0..random.next(n as u64 % 24 + 1)).map(|_| PIECES[random.next(PIECES.len() as u64) as usize]).collect()).collect()
}

#[test]
fn cutting_text_is_the_same_as_in_rust() {
    let texts = |parts: Vec<&str>| l(parts.into_iter().map(s));
    for text in mixed_texts(11, 4000).iter().map(String::as_str).chain(["", " ", "\n", "\r", "a", "ñ", "\u{a0}", "a\r", "\r\n", "\n\r"]) {
        assert_eq!(call("str.lines", &[s(text)]), texts(text.lines().collect()), "{text:?}");
        assert_eq!(call("str.words", &[s(text)]), texts(text.split_whitespace().collect()), "{text:?}");
        for between in [",", " ", "\n", "a", "\u{0}", "\u{7f}", "ñ", "\r\n", "  ", "あ"] {
            assert_eq!(call("str.split", &[s(text), s(between)]), texts(text.split(between).collect()), "{text:?} at {between:?}");
        }
    }
    // Long lists share the texts that repeat, and that changes nothing in them.
    for (seed, pieces) in [(5, 300), (6, 5000), (7, 40_000)] {
        let text = mixed_texts(seed, pieces).join(if seed == 6 { "," } else { " " });
        assert_eq!(call("str.lines", &[s(&text)]), texts(text.lines().collect()));
        assert_eq!(call("str.words", &[s(&text)]), texts(text.split_whitespace().collect()));
        assert_eq!(call("str.split", &[s(&text), s(",")]), texts(text.split(',').collect()));
        assert_eq!(call("str.split", &[s(&text), s(" ")]), texts(text.split(' ').collect()));
    }
    let numbers: Vec<String> = (0..30_000).map(|n| (n * 7919 % 100_003).to_string()).collect();
    assert_eq!(call("str.words", &[s(&numbers.join(" "))]), texts(numbers.iter().map(String::as_str).collect()));
    let Value::List(words) = call("str.words", &[s(&"one two three ".repeat(200))]) else { panic!() };
    let (Value::Str(first), Value::Str(again)) = (&words[0], &words[3]) else { panic!() };
    assert!(Arc::ptr_eq(first, again) && words.len() == 600);
    // Every length around the eight bytes that are looked at together, with the mark in every place.
    for length in 0..40 {
        for at in 0..length {
            for mark in ["\n", " ", "\t", "\r", "\u{b}", "\u{c}", ",", "\u{a0}", "\u{3000}"] {
                let text: String = (0..length).map(|i| if i == at || i == at + 9 { mark } else { "x" }).collect();
                assert_eq!(call("str.lines", &[s(&text)]), texts(text.lines().collect()), "{text:?}");
                assert_eq!(call("str.words", &[s(&text)]), texts(text.split_whitespace().collect()), "{text:?}");
                assert_eq!(call("str.split", &[s(&text), s(",")]), texts(text.split(',').collect()), "{text:?}");
            }
        }
    }
    // Every byte of ASCII is white space for `words` exactly when Rust says so, wherever it stands among eight.
    for byte in 0..128u8 {
        for at in 0..9 {
            let text: String = (0..9).map(|i| if i == at { char::from(byte) } else { 'x' }).collect();
            assert_eq!(call("str.words", &[s(&text)]), texts(text.split_whitespace().collect()), "{text:?}");
            let between = char::from(byte).to_string();
            assert_eq!(call("str.split", &[s(&text), s(&between)]), texts(text.split(&between).collect()), "{text:?}");
        }
    }
}

#[test]
fn characters_and_letters_are_the_same_as_in_rust() {
    let all_ascii: String = (0..128u8).map(char::from).collect();
    let long = mixed_texts(21, 3000).concat();
    let special = [
        "",
        "a",
        "A",
        "abc",
        "ABC",
        "aBc 1!",
        "ñ",
        "Ñandú",
        "ß",
        "İ",
        "ΌΣΟΣ",
        "ǅ",
        "ﬁ",
        &all_ascii,
        &long,
        &"aé".repeat(700),
        &"Z".repeat(1000),
    ];
    for text in mixed_texts(13, 2000).iter().map(String::as_str).chain(special) {
        assert_eq!(call("str.len", &[s(text)]), i(text.chars().count() as i64), "{text:?}");
        assert_eq!(call("str.chars", &[s(text)]), l(text.chars().map(|c| s(&c.to_string()))), "{text:?}");
        assert_eq!(call("str.upper", &[s(text)]), s(&text.to_uppercase()), "{text:?}");
        assert_eq!(call("str.lower", &[s(text)]), s(&text.to_lowercase()), "{text:?}");
        for part in ["a", "ñ", " ", "\u{3000}", "word", ""] {
            let place = text.find(part).map(|at| i(text[..at].chars().count() as i64));
            assert_eq!(call("str.find", &[s(text), s(part)]), Value::option(place), "{part:?} in {text:?}");
            assert_eq!(call("str.replace", &[s(text), s(part), s("é-")]), s(&text.replace(part, "é-")), "{part:?} in {text:?}");
        }
    }
    // Every length around the 255 bytes that are counted together.
    for length in (0..40).chain(250..260).chain(505..515) {
        for text in ["a".repeat(length), "é".repeat(length), format!("{}😀", "a".repeat(length))] {
            assert_eq!(call("str.len", &[s(&text)]), i(text.chars().count() as i64));
        }
    }
    // A text that stays as it is, is not made again.
    let same = |name: &str, text: &str, more: &[Value]| {
        let before = s(text);
        let (Value::Str(a), Value::Str(b)) = (&before, call(name, &[&[before.clone()], more].concat())) else { panic!() };
        Arc::ptr_eq(a, &b)
    };
    assert!(same("str.lower", "abc 1!", &[]) && same("str.upper", "ABC 1!", &[]) && same("str.lower", "", &[]));
    assert!(!same("str.lower", "abC", &[]) && !same("str.upper", "aBC", &[]));
    assert!(same("str.replace", "abc", &[s("x"), s("y")]) && !same("str.replace", "abc", &[s("b"), s("b")]));
}

#[test]
fn nothing_grows_without_limit() {
    // Exactly the limit is fine.
    assert_eq!(call("str.len", &[call("str.repeat", &[s("a"), i(MAX_BYTES as i64)])]), i(MAX_BYTES as i64));
    let big = s(&"x".repeat(MAX_BYTES / 4));
    assert!(error("str.repeat", &[s("abc"), i(i64::MAX)]).starts_with("R009"));
    assert!(error("str.repeat", &[big.clone(), i(5)]).starts_with("R009"));
    assert!(error("str.repeat", &[s("a"), i(-1)]).starts_with("R002"));
    assert!(error("str.replace", &[big.clone(), s("x"), s(&"y".repeat(300))]).starts_with("R009"));
    assert!(error("str.replace_re", &[big.clone(), s("x"), s(&"y".repeat(300))]).starts_with("R009"));
    assert!(error("list.join", &[l(vec![big.clone(); 5]), s("")]).starts_with("R009"));
    assert!(error("path_join", &[s(&"x".repeat(MAX_BYTES)), s("x")]).starts_with("R009"));
    assert!(error("to_json", &[Value::Range(0, i64::MAX)]).starts_with("R009"));
    assert!(error("to_json", &[l(vec![big.clone(); 5])]).starts_with("R009"));
    assert!(error("str", &[l(vec![big.clone(); 5])]).starts_with("R009"));
    assert!(text(&l(vec![big; 5])).ends_with("..."));
    assert!(format(&i(1), "99999999999999999999").unwrap_err().to_string().starts_with("R009"));
    // One part more than a list may have is refused before any part is made. The text decides how many there are, so `try` catches it.
    let many = s(&"a\n".repeat(MAX_ITEMS + 1));
    for name in ["str.lines", "str.words"] {
        assert_eq!(error(name, &[many.clone()]), format!("R004 a list of more than {MAX_ITEMS} values"));
    }
    assert_eq!(error("str.split", &[many, s("\n")]), format!("R004 a list of more than {MAX_ITEMS} values"));
    // Data whose parts are shared is small in memory and large as text.
    let shared = (0..60).fold(s("a"), |v, _| l([v.clone(), v]));
    let layered = |v| call_as("to_json", &[v], &[]).unwrap_err().code;
    assert_eq!(layered(shared.clone()), "R009");
    assert_eq!(to_data(shared.clone()).unwrap_err().code, "R009");
    assert_eq!(to_data(l([shared, Value::None])).unwrap_err().code, "R009");
    let deep = (0..300).fold(s("a"), |v, _| l([v]));
    // How deep it is may come from somebody else, so `try` catches it.
    assert_eq!(layered(deep.clone()), "R004");
    assert_eq!(to_data(deep.clone()).unwrap_err().to_string(), "R004 data nested deeper than 256 levels");
    assert!(text(&deep).ends_with("..."));
}

#[test]
fn text_to_numbers() {
    assert_eq!(call("str.int", &[s(" -12\n")]), i(-12));
    assert_eq!(call("str.int", &[s("9223372036854775807")]), i(i64::MAX));
    assert_eq!(error("str.int", &[s("12kb")]), r#"R004 "12kb" is not a whole number"#);
    assert_eq!(error("str.int", &[s("9223372036854775808")]), r#"R004 "9223372036854775808" is too large"#);
    assert!(error("str.int", &[s("")]).starts_with("R004"));
    assert!(error("str.int", &[s("1.0")]).starts_with("R004"));
    assert_eq!(call("str.float", &[s("1e3")]), f(1000.0));
    assert_eq!(call("str.float", &[s("-inf")]), f(f64::NEG_INFINITY));
    for text in ["nan", "infinity", "1e999", "x", ""] {
        assert!(error("str.float", &[s(text)]).starts_with("R004"), "{text}");
    }
    for x in [0.1, -0.0, 1e300, 5e-324, 1e16, f64::NAN, f64::NEG_INFINITY] {
        let Value::Float(back) = call("str.float", &[s(&text(&f(x)))]) else { panic!() };
        assert!(back.to_bits() == x.to_bits() || (x.is_nan() && back.is_nan()));
    }
}

#[test]
fn regular_expressions() {
    assert_eq!(call("str.matches", &[s("a12"), s(r"\d+")]), Value::Bool(true));
    assert_eq!(call("str.captures", &[s("k=v"), s(r"(\w)=(\w)(x)?")]), some(l([s("k=v"), s("k"), s("v"), s("")])));
    assert_eq!(call("str.captures", &[s("k"), s("z")]), Value::None);
    assert_eq!(call("str.find_all", &[s("a1b22"), s(r"\d+")]), l([s("1"), s("22")]));
    let replace = |text: &str, re: &str, new: &str| call("str.replace_re", &[s(text), s(re), s(new)]);
    assert_eq!(replace("a-b c-d", r"(\w)-(\w)", "$2_$1"), s("b_a d_c"));
    assert_eq!(replace("a-b", r"(?<x>\w)-(\w)", "${x}1 $x $$1 $ $0"), s("a1 a $1 $ a-b"));
    assert_eq!(replace("ñx", "x", "é"), s("ñé"));
    assert_eq!(replace("ab", "", "-"), s("-a-b-"));
    assert!(error("str.replace_re", &[s("a"), s("a"), s("$1")]).contains("has no group \"1\""));
    assert!(error("str.replace_re", &[s("a"), s("(a)"), s("$HOME")]).contains("has no group \"HOME\""));
    assert_eq!(error("str.matches", &[s("a"), s("ab(c")]), r#"R004 regex "ab(c": unclosed group at character 3"#);
    assert_eq!(error("str.matches", &[s("a"), s("^ñ*(c")]), r#"R004 regex "^ñ*(c": unclosed group at character 4"#);
    assert!(error("str.matches", &[s("a"), s("(?=a)")]).contains("look-ahead"));
    assert!(error("str.matches", &[s("a"), s("(a\nb")]).contains("unclosed group"));
    assert!(error("str.matches", &[s("a"), s(r"(\w{1000}){1000}")]).contains("too large"));
}

#[test]
fn compiled_patterns_are_kept_and_shared() {
    std::thread::scope(|scope| {
        for n in 0..8 {
            scope.spawn(move || {
                for k in 0..400 {
                    let text = s(&format!("a{}", (k + n) % 200));
                    assert_eq!(call("str.matches", &[text.clone(), s(&format!("^a{}$", (k + n) % 200))]), Value::Bool(true));
                }
            });
        }
    });
}

#[test]
fn bytes() {
    let b = |x: &[u8]| Value::Bytes(Arc::new(x.to_vec()));
    assert_eq!(call("str.sha256", &[s("abc")]), s("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    assert_eq!(call("bytes.sha256", &[b(b"abc")]), call("str.sha256", &[s("abc")]));
    assert_eq!(call("str.base64", &[s("ab?>")]), s("YWI/Pg=="));
    for text in ["YWI/Pg==", "YWI/Pg", "YWI_Pg==", "YWI/\nPg==\n"] {
        assert_eq!(call("str.unbase64", &[s(text)]), b(b"ab?>"));
    }
    for text in ["YWI/Pg=", "YWI/P", "a b*c", "=", "YW=I", "===="] {
        assert!(error("str.unbase64", &[s(text)]).starts_with("R004 not base64"), "{text}");
    }
    assert_eq!(call("str.unbase64", &[s("")]), b(b""));
    assert_eq!(call("str.url_encode", &[s("a b&c=/ñ%~\r\n")]), s("a%20b%26c%3D%2F%C3%B1%25~%0D%0A"));
    assert_eq!(call("bytes.text", &[b("ñ".as_bytes())]), s("ñ"));
    assert_eq!(error("bytes.text", &[b(b"ab\xff")]), "R004 not UTF-8 at byte 2");
    assert_eq!(call("bytes.hex", &[b(b"\x00\x7f\xff")]), s("007fff"));
    assert_eq!(call("bytes.hex", &[b(b"")]), s(""));
    assert_eq!(call("bytes.list", &[b(b"\x00\xff")]), l([Value::Int(0), Value::Int(255)]));
    assert_eq!(call("bytes.list", &[b(b"")]), l([]));
    assert_eq!(call("bytes.get", &[b(b"\x00\xff"), Value::Int(1)]), Value::Some(Arc::new(Value::Int(255))));
    for at in [2, -1, i64::MIN, i64::MAX] {
        assert_eq!(call("bytes.get", &[b(b"\x00\xff"), Value::Int(at)]), Value::None, "{at}");
    }
}

#[test]
fn numbers_out_of_bytes() {
    let data = Value::Bytes(Arc::new(vec![0x01, 0x02, 0x03, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]));
    let args = |at: i64, size: i64| [data.clone(), Value::Int(at), Value::Int(size)];
    assert_eq!(call("bytes.int_be", &args(0, 1)), Value::Int(1));
    assert_eq!(call("bytes.int_be", &args(0, 3)), Value::Int(0x01_02_03));
    assert_eq!(call("bytes.int_le", &args(0, 3)), Value::Int(0x03_02_01));
    assert_eq!(call("bytes.int_be", &args(3, 4)), Value::Int(0xffff_ffff));
    assert_eq!(call("bytes.int_le", &args(3, 8)), Value::Int(i64::MAX));
    // Without a sign, so 8 bytes can be more than an Int holds
    assert_eq!(error("bytes.int_be", &args(3, 8)), "R001 the number at byte 3 is too large for Int");
    for name in ["bytes.int_be", "bytes.int_le"] {
        for (at, size) in [(9, 3), (11, 1), (i64::MAX, 8)] {
            assert_eq!(error(name, &args(at, size)), format!("R002 {size} bytes at {at} are outside of 11 bytes"));
        }
        assert_eq!(error(name, &args(-1, 2)), "R002 -1 is negative");
        for size in [0, 9, -1, i64::MAX] {
            assert_eq!(error(name, &args(0, size)), format!("R004 a number has 1 to 8 bytes, not {size}"));
        }
    }
    assert_eq!(call("bytes.len", &[call("str.bytes", &[s("ñ")])]), i(2));
}

#[test]
fn bits() {
    let two = |name: &str, a: i64, b: i64| call(name, &[Value::Int(a), Value::Int(b)]);
    assert_eq!(two("int.bit_and", 0b1100, 0b1010), i(0b1000));
    assert_eq!(two("int.bit_or", 0b1100, 0b1010), i(0b1110));
    assert_eq!(two("int.bit_xor", 0b1100, 0b1010), i(0b0110));
    assert_eq!(two("int.bit_and", -1, i64::MIN), i(i64::MIN));
    assert_eq!(call("int.bit_not", &[i(0)]), i(-1));
    assert_eq!(call("int.bit_not", &[i(i64::MAX)]), i(i64::MIN));
    for (x, n, right) in [(1, 0, 1), (1, 62, 1 << 62), (3, 4, 48), (-1, 63, i64::MIN), (-3, 2, -12), (0, 63, 0), (i64::MIN, 0, i64::MIN)] {
        assert_eq!(two("int.shl", x, n), i(right), "{x} {n}");
    }
    // The sign stays, so it is a division that rounds down.
    for (x, n, right) in [(48, 4, 3), (-1, 1, -1), (-5, 1, -3), (i64::MIN, 63, -1), (i64::MAX, 63, 0), (i64::MAX, 0, i64::MAX)] {
        assert_eq!(two("int.shr", x, n), i(right), "{x} {n}");
    }
    let of = |name: &str, a: i64, b: i64| error(name, &[Value::Int(a), Value::Int(b)]);
    for (x, n) in [(1, 63), (2, 62), (i64::MAX, 1), (i64::MIN, 1), (-3, 63)] {
        assert!(of("int.shl", x, n).starts_with(&format!("R001 {x}.shl({n}) does not fit in Int")), "{x} {n}");
    }
    assert!(of("int.shl", i64::MAX, 1).ends_with("x.wrapping_mul(1.shl(n)) drops the upper bits"));
    for n in [-1, 64, i64::MIN, i64::MAX] {
        for name in ["int.shl", "int.shr"] {
            assert_eq!(of(name, 0, n), format!("R001 a shift goes 0 to 63 bits, not {n}"));
        }
    }
    assert_eq!(two("int.wrapping_add", i64::MAX, 1), i(i64::MIN));
    assert_eq!(two("int.wrapping_add", 2, -3), i(-1));
    assert_eq!(two("int.wrapping_mul", i64::MAX, 2), i(-2));
    assert_eq!(two("int.wrapping_mul", i64::MIN, -1), i(i64::MIN));
    // FNV-1a of "foobar", one of its published values
    let hash = b"foobar".iter().fold(i(0xCBF29CE484222325u64 as i64), |hash, b| {
        call("int.wrapping_mul", &[call("int.bit_xor", &[hash, i(i64::from(*b))]), i(0x100000001B3)])
    });
    assert_eq!(hash, i(0x85944171F73967E8u64 as i64));
}

#[test]
fn numbers_into_bytes() {
    let hex = |name: &str, n: Value, size: i64| call("bytes.hex", &[call(name, &[n, Value::Int(size)])]);
    assert_eq!(hex("int.bytes_be", i(0x010203), 3), s("010203"));
    assert_eq!(hex("int.bytes_le", i(0x010203), 4), s("03020100"));
    assert_eq!(hex("int.bytes_be", i(0), 1), s("00"));
    assert_eq!(hex("int.bytes_be", i(-2), 2), s("fffe"));
    assert_eq!(hex("int.bytes_le", i(-2), 8), s("feffffffffffffff"));
    assert_eq!(hex("int.bytes_be", i(i64::MIN), 8), s("8000000000000000"));
    // What fits with or without a sign, and nothing beyond it
    for size in 1..=7i64 {
        let (low, high) = (-(1i64 << (8 * size - 1)), (1i64 << (8 * size)) - 1);
        for (name, read) in [("int.bytes_be", "bytes.int_be"), ("int.bytes_le", "bytes.int_le")] {
            for n in [0, 1, high] {
                assert_eq!(call(read, &[call(name, &[i(n), i(size)]), i(0), i(size)]), i(n));
            }
            assert_eq!(call(read, &[call(name, &[i(low), i(size)]), i(0), i(size)]), i(1 << (8 * size - 1)));
            for n in [low - 1, high + 1, i64::MIN, i64::MAX] {
                let unit = if size == 1 { "byte" } else { "bytes" };
                assert_eq!(error(name, &[i(n), i(size)]), format!("R001 {n} does not fit in {size} {unit}"));
            }
        }
    }
    for size in [0, 9, -1, i64::MAX] {
        assert_eq!(error("int.bytes_le", &[i(1), i(size)]), format!("R004 a number has 1 to 8 bytes, not {size}"));
    }

    assert_eq!(hex("float.bytes_be", f(1.5), 4), s("3fc00000"));
    assert_eq!(hex("float.bytes_le", f(1.5), 4), s("0000c03f"));
    assert_eq!(hex("float.bytes_be", f(-0.1), 8), s("bfb999999999999a"));
    assert_eq!(hex("float.bytes_be", f(0.1), 4), s("3dcccccd"));
    assert_eq!(hex("float.bytes_be", f(-0.0), 4), s("80000000"));
    assert_eq!(hex("float.bytes_be", f(f64::NEG_INFINITY), 4), s("ff800000"));
    assert_eq!(hex("float.bytes_be", f(1e-60), 4), s("00000000"));
    // The largest that is rounded down, and the first that is rounded up to infinity
    assert_eq!(hex("float.bytes_be", f(f64::from_bits(0x47EFFFFFEFFFFFFF)), 4), s("7f7fffff"));
    assert!(error("float.bytes_be", &[f(-f64::from_bits(0x47EFFFFFF0000000)), i(4)]).ends_with("does not fit in 4 bytes"));
    // What is not a number has the same bits everywhere, whatever they were.
    for bits in [0x7FF8000000000000, 0xFFF8000000000001, 0x7FF0000000000001] {
        assert_eq!(hex("float.bytes_be", f(f64::from_bits(bits)), 8), s("7ff8000000000000"));
        assert_eq!(hex("float.bytes_be", f(f64::from_bits(bits)), 4), s("7fc00000"));
    }
    for size in [0, 2, 5, 16, -4] {
        assert_eq!(error("float.bytes_be", &[f(1.0), i(size)]), format!("R004 a Float has 4 or 8 bytes, not {size}"));
    }
}

#[test]
fn floats_out_of_bytes() {
    let b = |x: &[u8]| Value::Bytes(Arc::new(x.to_vec()));
    let data = b(&[0, 0x3F, 0xC0, 0, 0, 0, 0, 0, 0, 0]);
    let args = |at: i64, size: i64| [data.clone(), Value::Int(at), Value::Int(size)];
    assert_eq!(call("bytes.float_be", &args(1, 4)), f(1.5));
    assert_eq!(call("bytes.float_be", &args(1, 8)), f(0.125));
    for x in [0.0, -0.0, 0.1, f64::MAX, 5e-324, f64::INFINITY] {
        for (write, read) in [("float.bytes_be", "bytes.float_be"), ("float.bytes_le", "bytes.float_le")] {
            let Value::Float(back) = call(read, &[call(write, &[f(x), i(8)]), i(0), i(8)]) else { panic!() };
            assert_eq!(back.to_bits(), x.to_bits());
        }
    }
    let bits = |v: Value| if let Value::Float(x) = v { x.to_bits() } else { panic!("{v:?}") };
    assert_eq!(bits(call("bytes.float_le", &[b(&[1, 0, 0xA0, 0xFF]), i(0), i(4)])), 0x7FF8000000000000);
    assert_eq!(bits(call("bytes.float_be", &[b(&[0xFF; 8]), i(0), i(8)])), 0x7FF8000000000000);
    assert_eq!(error("bytes.float_be", &args(3, 8)), "R002 8 bytes at 3 are outside of 10 bytes");
    assert_eq!(error("bytes.float_le", &args(-1, 4)), "R002 -1 is negative");
    assert_eq!(error("bytes.float_le", &args(i64::MAX, 4)), format!("R002 4 bytes at {} are outside of 10 bytes", i64::MAX));
    for size in [0, 3, 7, 9, -8] {
        assert_eq!(error("bytes.float_le", &args(0, size)), format!("R004 a Float has 4 or 8 bytes, not {size}"));
    }
}

#[test]
fn bytes_from_a_list_and_from_hex() {
    let b = |x: &[u8]| Value::Bytes(Arc::new(x.to_vec()));
    assert_eq!(call("list.bytes", &[l([i(0), i(255), i(7)])]), b(&[0, 255, 7]));
    assert_eq!(call("list.bytes", &[l([])]), b(b""));
    for n in [256, -1, i64::MAX] {
        assert_eq!(error("list.bytes", &[l([i(1), i(n)])]), format!("R001 [1] is {n}, and a byte is 0 to 255"));
    }
    for text in ["00fF7a", "00 ff\n7A\n", " 00FF7a"] {
        assert_eq!(call("str.unhex", &[s(text)]), b(&[0, 255, 0x7A]), "{text}");
    }
    assert_eq!(call("str.unhex", &[s("")]), b(b""));
    assert_eq!(error("str.unhex", &[s("abc")]), "R004 not hex: the last byte has only one digit");
    assert_eq!(error("str.unhex", &[s("a b")]), "R004 not hex: a byte has two digits, found \"a \"");
    assert_eq!(error("str.unhex", &[s("a\nb")]), "R004 not hex: a byte has two digits, found \"a\\n\"");
    assert_eq!(error("str.unhex", &[s("0x12")]), "R004 not hex: a byte has two digits, found \"0x\"");
    assert_eq!(error("str.unhex", &[s("aañb")]), "R004 not hex: a byte has two digits, found \"ñb\"");
    assert_eq!(error("str.unhex", &[s("+1")]), "R004 not hex: a byte has two digits, found \"+1\"");
}

#[test]
fn logarithms_of_powers_are_whole() {
    let whole = |name: &str, x: f64, n: i32| assert_eq!(call(name, &[f(x)]), f(f64::from(n)), "{name} of {x:?}");
    (-1074..1024).for_each(|n| whole("float.log2", floats::pow(2.0, f64::from(n)), n));
    // Above 10^22 the power itself is no Float.
    (0..=22).for_each(|n| whole("float.log10", 10f64.powi(n), n));
    whole("float.ln", 1.0, 0);
    whole("float.exp", 0.0, 1);
}

#[test]
fn lists() {
    let abc = l([s("a"), s("b"), s("c")]);
    assert_eq!(call("list.get", &[abc.clone(), i(-1)]), some(s("c")));
    assert_eq!(call("list.get", &[abc.clone(), i(-4)]), Value::None);
    assert_eq!(call("list.get", &[abc.clone(), i(i64::MIN)]), Value::None);
    assert_eq!(call("list.first", &[l([])]), Value::None);
    assert_eq!(call("list.last", &[abc.clone()]), some(s("c")));
    assert_eq!(call("list.index_of", &[abc.clone(), s("b")]), some(i(1)));
    assert_eq!(call("list.contains", &[l([f(0.0)]), f(-0.0)]), Value::Bool(true));
    assert_eq!(call("list.take", &[abc.clone(), i(9)]), abc);
    assert_eq!(call("list.take", &[abc.clone(), i(1)]), l([s("a")]));
    assert_eq!(call("list.skip", &[abc.clone(), i(9)]), l([]));
    assert_eq!(call("list.skip", &[abc.clone(), i(2)]), l([s("c")]));
    for name in ["list.take", "list.skip"] {
        assert_eq!(error(name, &[abc.clone(), i(-1)]), "R002 -1 is negative");
    }
    assert_eq!(call("list.rev", &[abc.clone()]), l([s("c"), s("b"), s("a")]));
    assert_eq!(call("list.join", &[abc.clone(), s(", ")]), s("a, b, c"));
    assert_eq!(call("list.join", &[l([]), s(", ")]), s(""));
    assert_eq!(call("list.join", &[l([s("a")]), s(", ")]), s("a"));
    assert_eq!(call("list.join", &[l([s("")]), s(", ")]), s(""));
    assert!(error("list.join", &[l([i(1)]), s(", ")]).starts_with("R004 expected Str, found Int"));
    assert!(error("list.join", &[l([s("a"), i(1)]), s(", ")]).starts_with("R004 expected Str, found Int"));
    assert_eq!(call("list.flatten", &[l([l([i(1)]), l([]), l([i(2)])])]), l([i(1), i(2)]));
    assert_eq!(call("list.zip", &[abc.clone(), l([i(1)])]), l([t([s("a"), i(1)])]));
    assert_eq!(call("list.enumerate", &[l([s("a")])]), l([t([i(0), s("a")])]));
    assert_eq!(call("list.chunks", &[abc.clone(), i(2)]), l([l([s("a"), s("b")]), l([s("c")])]));
    assert!(error("list.chunks", &[abc, i(0)]).starts_with("R002"));
    assert_eq!(call("list.to_map", &[l([t([s("a"), i(1)]), t([s("b"), i(2)]), t([s("a"), i(3)])])]), m([(s("a"), i(3)), (s("b"), i(2))]));
}

#[test]
fn sorting_is_stable_and_total() {
    assert_eq!(call("list.sort", &[l([i(3), i(1), i(2)])]), l([i(1), i(2), i(3)]));
    assert_eq!(
        call("list.sort", &[l([t([i(1), s("b")]), t([i(0), s("z")]), t([i(1), s("a")])])]),
        l([t([i(0), s("z")]), t([i(1), s("a")]), t([i(1), s("b")])])
    );
    let Value::List(sorted) = call("list.sort", &[l([f(0.0), f(-0.0), f(f64::NAN), f(-1.0)])]) else { panic!() };
    assert_eq!(format!("{sorted:?}"), "[-1.0, -0.0, 0.0, NaN]");
    // Processors give NaN another sign. It counts for nothing, and equal ones keep their order.
    for (nan, other) in [(f64::NAN, -f64::NAN), (-f64::NAN, f64::NAN)] {
        let shown = |name: &str, items: &[Value]| format!("{:?}", call(name, &[l(items.iter().cloned())]));
        assert_eq!(shown("list.sort", &[f(nan), f(f64::INFINITY), i(3), f(other), f(-1.0)]), "[-1.0, 3, inf, NaN, NaN]");
        let pairs = [t([f(nan), i(2)]), t([f(1.0), i(9)]), t([f(other), i(1)])];
        assert_eq!(shown("list.sort", &pairs), "[(1.0, 9), (NaN, 1), (NaN, 2)]");
        assert_eq!(shown("list.min", &[f(nan), f(1.0), f(other)]), "Some(1.0)");
        assert_eq!(shown("list.max", &[f(1.0), f(nan), f(2.0)]), "Some(NaN)");
        // The first of several
        assert_eq!(shown("list.max", &[t([f(nan), s("a")]), t([f(other), s("a")]), t([f(other), s("b")])]), "Some((NaN, \"b\"))");
        for (a, b) in [(nan, 1.0), (1.0, nan)] {
            assert_eq!(call("min", &[f(a), f(b)]), f(1.0));
            assert!(matches!(call("max", &[f(a), f(b)]), Value::Float(x) if x.is_nan()));
        }
        assert_eq!(compare(&f(nan), &i(i64::MAX)), std::cmp::Ordering::Greater);
        assert_eq!(compare(&i(i64::MIN), &f(nan)), std::cmp::Ordering::Less);
        assert_eq!(compare(&f(nan), &f(other)), std::cmp::Ordering::Equal);
        // `unique` goes by `==`, where NaN is not even itself.
        assert_eq!(shown("list.unique", &[f(nan), f(other), f(nan)]), "[NaN, NaN, NaN]");
        assert_eq!(shown("list.unique", &[t([f(nan)]), t([f(nan)])]), "[(NaN), (NaN)]".replace("(NaN)", "(NaN,)"));
    }
    // Maps have no order, so they keep the one they came in.
    let maps = l((0..50).map(|n| m([(s("n"), i(n))])));
    assert_eq!(call("list.sort", &[maps.clone()]), maps);
    // Mixed data must not trip the sort, and its order is the same from any start.
    let mut random = Random(7);
    let mixed: Vec<Value> = (0..400).map(|_| random.value(&Type::Json, 2)).collect();
    let once = call("list.sort", &[l(mixed.clone())]);
    let Value::List(items) = &once else { panic!() };
    for (n, a) in items.iter().enumerate().step_by(7) {
        assert!(items[n..].iter().all(|b| compare(a, b).is_le() && compare(b, a).is_ge()));
    }
    // Whole numbers go another way when the list is long and they are close together. Every way gives the order of Rust.
    let mut random = Random(11);
    for (length, bits) in [(0, 1), (1, 1), (2, 64), (300, 20), (20_000, 1), (20_000, 2), (20_000, 11), (20_000, 12), (40_000, 22)]
        .into_iter()
        .chain([(40_000, 23), (40_000, 32), (20_000, 33), (20_000, 63), (20_000, 64), (16_383, 8), (16_384, 8), (16_385, 8)])
    {
        let top = u64::MAX >> (64 - bits);
        for least in [0, -5, i64::MIN, i64::MAX.wrapping_sub(top as i64)] {
            let mut ints: Vec<i64> = (0..length).map(|_| least.wrapping_add((random.next(u64::MAX) & top) as i64)).collect();
            ints.extend((length > 2).then_some(least.wrapping_add(top as i64)));
            for turn in 0..3 {
                let sorted = call("list.sort", &[l(ints.iter().copied().map(i))]);
                ints.sort();
                assert_eq!(sorted, l(ints.iter().copied().map(i)), "{length} numbers of {bits} bits from {least}");
                // Once more in order, and then from the largest.
                ints.iter_mut().filter(|_| turn == 1).for_each(|x| *x = !*x);
            }
        }
    }
    // A list in order is handed back as it is, whatever is in it.
    for same in [l((0..20_000).map(|n| i(n / 7))), l([]), l([s("a"), s("a"), s("b")]), l([f(-0.0), f(0.0), f(f64::INFINITY)])] {
        let (Value::List(before), Value::List(after)) = (&same, call("list.sort", &[same.clone()])) else { panic!() };
        assert!(Arc::ptr_eq(before, &after), "{same:?}");
    }
    assert_eq!(call("list.sort", &[l((0..20_000).map(|n| if n == 19_999 { s("a") } else { i(-n) }))]).to_owned(), {
        let mut mixed: Vec<Value> = (0..19_999).rev().map(|n| i(-n)).collect();
        mixed.push(s("a"));
        l(mixed)
    });
    assert_eq!(compare(&i(9007199254740993), &f(9007199254740992.0)), std::cmp::Ordering::Greater);
    assert_eq!(compare(&f(0.5), &i(0)), std::cmp::Ordering::Greater);
    assert_eq!(compare(&f(-0.5), &i(0)), std::cmp::Ordering::Less);
}

#[test]
fn sums_and_limits_of_lists() {
    assert_eq!(call("list.sum", &[l([i(1), i(2)])]), i(3));
    assert_eq!(call("list.sum", &[l([f(0.5), f(2.0)])]), f(2.5));
    assert_eq!(call_as("list.sum", &[l([])], &[Type::Float]), Ok(f(0.0)));
    assert_eq!(call_as("list.sum", &[l([])], &[Type::Int]), Ok(i(0)));
    assert!(error("list.sum", &[l([i(i64::MAX), i(1)])]).starts_with("R001"));
    assert!(error("list.sum", &[l([s("a")])]).starts_with("R004"));
    assert_eq!(call("list.min", &[l([])]), Value::None);
    assert_eq!(call("list.max", &[l([])]), Value::None);
    assert_eq!(call("list.min", &[l([i(2), i(1), i(3)])]), some(i(1)));
    assert_eq!(call("list.max", &[l([s("a"), s("c"), s("b")])]), some(s("c")));
}

#[test]
fn unique_keeps_the_first_of_each() {
    assert_eq!(call("list.unique", &[l([i(2), i(1), i(2)])]), l([i(2), i(1)]));
    assert_eq!(call("list.unique", &[l([f(0.0), f(-0.0), i(0), s("0")])]), l([f(0.0), s("0")]));
    // An Int equals a Float only when it is exactly the same number.
    let big = l([i(9007199254740993), f(9007199254740992.0), i(9007199254740992)]);
    assert_eq!(call("list.unique", &[big]), l([i(9007199254740993), f(9007199254740992.0)]));
    let (a, b) = (m([(s("a"), i(1)), (s("b"), i(2))]), m([(s("b"), i(2)), (s("a"), i(1))]));
    assert_eq!(call("list.unique", &[l([a.clone(), b, m([])])]), l([a, m([])]));
    let mut random = Random(3);
    for ty in ["Json", "(Bool, Int)", "Option<Bool>", "[Bool]", "Result<Bool, Bool>", "{Bool: Bool}"] {
        let items: Vec<Value> = (0..300).map(|_| random.value(&tanda_core::types::parse(ty), 1)).collect();
        let mut slow: Vec<Value> = vec![];
        for v in &items {
            if !slow.contains(v) {
                slow.push(v.clone());
            }
        }
        assert_eq!(call("list.unique", &[l(items)]), l(slow));
    }
}

#[test]
fn large_lists_are_fast() {
    let n = 200_000;
    let start = Instant::now();
    let texts = l((0..n).map(|x| s(&format!("name {}", x % (n / 2)))));
    let Value::List(few) = call("list.unique", &[texts.clone()]) else { panic!() };
    assert_eq!(few.len(), n / 2);
    call("list.unique", &[l((0..n).map(|x| f(if x % 2 == 0 { f64::NAN } else { x as f64 })))]);
    let Value::List(sorted) = call("list.sort", &[texts]) else { panic!() };
    assert_eq!(sorted.len(), n);
    let Value::Map(map) = call("list.to_map", &[l((0..n as i64).map(|x| t([i(x), i(x)])))]) else { panic!() };
    assert_eq!(map.len(), n);
    let mut list = l([]);
    (0..n as i64).for_each(|x| drop(change("list.push", &mut list, &[i(x)]).unwrap()));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn changing_lists() {
    let mut xs = l([i(1), i(2)]);
    let before = xs.clone();
    change("list.push", &mut xs, &[i(3)]).unwrap();
    assert_eq!(before, l([i(1), i(2)]));
    change("list.insert", &mut xs, &[i(0), i(0)]).unwrap();
    change("list.insert", &mut xs, &[i(4), i(4)]).unwrap();
    assert_eq!(xs, l((0..5).map(i)));
    assert_eq!(change("list.insert", &mut xs, &[i(6), i(0)]).unwrap_err().to_string(), "R002 no position 6 in a list of 5");
    assert_eq!(change("list.insert", &mut xs, &[i(-1), i(0)]).unwrap_err().code, "R002");
    assert_eq!(change("list.remove", &mut xs, &[i(-1)]), Ok(i(4)));
    assert_eq!(change("list.remove", &mut xs, &[i(0)]), Ok(i(0)));
    assert_eq!(change("list.remove", &mut xs, &[i(3)]).unwrap_err().code, "R002");
    let same = xs.clone();
    change("list.extend", &mut xs, &[same]).unwrap();
    assert_eq!(xs, l([1, 2, 3, 1, 2, 3].map(i)));
    assert_eq!(change("list.pop", &mut xs, &[]), Ok(some(i(3))));
    assert_eq!(change("list.pop", &mut l([]), &[]), Ok(Value::None));
}

#[test]
fn maps_and_json_fields() {
    let mut map = m([(s("a"), i(1)), (s("b"), i(2)), (s("c"), i(3))]);
    assert_eq!(call("map.get", &[map.clone(), s("b")]), some(i(2)));
    assert_eq!(call("map.get", &[map.clone(), s("z")]), Value::None);
    assert_eq!(call("map.has", &[map.clone(), s("a")]), Value::Bool(true));
    assert_eq!(call("map.len", &[map.clone()]), i(3));
    assert_eq!(change("map.remove", &mut map, &[s("a")]), Ok(some(i(1))));
    assert_eq!(change("map.remove", &mut map, &[s("a")]), Ok(Value::None));
    change("map.insert", &mut map, &[s("b"), i(9)]).unwrap();
    assert_eq!(call("map.keys", &[map.clone()]), l([s("b"), s("c")]));
    assert_eq!(call("map.values", &[map.clone()]), l([i(9), i(3)]));
    assert_eq!(call("map.pairs", &[map]), l([t([s("b"), i(9)]), t([s("c"), i(3)])]));

    let mut j = call("str.json", &[s(r#"{"a":1,"n":null,"s":"x","l":[1],"f":1.5}"#)]);
    let get = |name: &str| call("json.get", &[j.clone(), s(name)]);
    assert_eq!((get("a"), get("n"), get("z")), (some(i(1)), Value::None, Value::None));
    assert_eq!(call("json.has", &[j.clone(), s("n")]), Value::Bool(true));
    assert_eq!(call("json.keys", &[j.clone()]), l(["a", "n", "s", "l", "f"].map(s)));
    assert_eq!(call("json.float", &[i(2)]), f(2.0));
    assert_eq!(error("json.int", &[f(1.5)]), "R004 expected Int, found 1.5");
    assert_eq!(error("json.int", &[s("1")]), r#"R004 expected Int, found "1""#);
    assert_eq!(error("json.str", &[Value::Null]), "R004 expected Str, found null");
    assert_eq!(error("json.get", &[l([]), s("a")]), "R004 expected a map, found a list");
    assert_eq!(call("json.is_null", &[Value::Null]), Value::Bool(true));
    change("json.set", &mut j, &[s("new"), l([])]).unwrap();
    assert_eq!(change("json.remove", &mut j, &[s("a")]), Ok(Value::Bool(true)));
    assert_eq!(change("json.remove", &mut j, &[s("a")]), Ok(Value::Bool(false)));
    assert_eq!(call("to_json", &[j]), s(r#"{"n":null,"s":"x","l":[1],"f":1.5,"new":[]}"#));
}

#[test]
fn options_and_results() {
    let (ok, err) = (Value::Ok(Arc::new(i(1))), Value::Err(Arc::new(s("e"))));
    assert_eq!(call("option.or", &[Value::None, i(2)]), i(2));
    assert_eq!(call("option.or", &[some(i(1)), i(2)]), i(1));
    assert_eq!(call("option.expect", &[some(i(1)), s("no")]), i(1));
    assert_eq!(error("option.expect", &[Value::None, s("no user")]), "R008 no user");
    assert_eq!(call("option.ok_or", &[Value::None, s("e")]), err);
    assert_eq!(call("option.is_none", &[Value::None]), Value::Bool(true));
    assert_eq!(call("result.or", &[err.clone(), i(5)]), i(5));
    assert_eq!(call("result.ok", &[ok.clone()]), some(i(1)));
    assert_eq!(call("result.ok", &[err.clone()]), Value::None);
    assert_eq!(call("result.err", &[err.clone()]), some(s("e")));
    assert_eq!(call("result.is_ok", &[ok]), Value::Bool(true));
    assert_eq!(call("result.is_err", &[err]), Value::Bool(true));
}

#[test]
fn values_as_text() {
    let shapes = figure();
    let r = record(&row(), vec![s("a\"b"), i(1), Value::None]);
    for (value, expected) in [
        (s("a\nb"), "a\nb"),
        (some(some(s("x"))), "x"),
        (Value::None, "None"),
        (Value::Null, "null"),
        (Value::Unit, "()"),
        (f(1.0), "1.0"),
        (f(1e16), "1e+16"),
        (f(f64::NAN), "NaN"),
        (i(i64::MIN), "-9223372036854775808"),
        (Value::Range(0, 3), "0..3"),
        (r.clone(), r#"{"name":"a\"b","size":1,"note":null}"#),
        (l([s("a"), some(f(2.0))].to_vec()), r#"["a",2.0]"#),
        (l([f(f64::INFINITY), Value::Bytes(Arc::new(vec![1])), Value::Range(1, 2)]), r#"["inf","<1 bytes>","1..2"]"#),
        (m([(i(1), t([Value::Bool(true), Value::Unit])), (t([i(1), s("a")]), i(2))]), r#"{"1":[true,null],"[1,\"a\"]":2}"#),
        (variant(&shapes, 0, vec![]), "Point"),
        (l([variant(&shapes, 0, vec![])]), r#"["Point"]"#),
        (variant(&shapes, 1, vec![f(1.0)]), r#"{"Circle":1.0}"#),
        (variant(&shapes, 2, vec![i(1), s("b")]), r#"{"Rect":[1,"b"]}"#),
        (Value::Err(Arc::new(s("no"))), r#"{"Err":"no"}"#),
    ] {
        assert_eq!(text(&value), expected);
        assert_eq!(call("str", &[value]), s(expected));
    }
    assert_eq!(
        call("to_json_pretty", &[l([r, m([]), l([])])]),
        s("[\n  {\n    \"name\": \"a\\\"b\",\n    \"size\": 1,\n    \"note\": null\n  },\n  {},\n  []\n]")
    );
    assert!(error("to_json", &[f(f64::NAN)]).contains("NaN cannot be JSON"));
    assert!(error("to_json", &[l([Value::Bytes(Arc::new(vec![]))])]).contains("base64()"));
    assert_eq!(call("to_json", &[Value::Range(-1, 2)]), s("[-1,0,1]"));
    assert_eq!(call("to_json", &[Value::Range(5, 2)]), s("[]"));
}

#[test]
fn formats() {
    for (value, spec, expected) in [
        (s("ab"), "", "ab"),
        (s("ab"), "5", "ab   "),
        (s("ab"), ">5", "   ab"),
        (s("ñandú"), "*^9.3", "***ñan***"),
        (s("ab"), "1", "ab"),
        (i(5), "3", "  5"),
        (i(5), "<3", "5  "),
        (i(-5), "05", "-0005"),
        (i(5), "+", "+5"),
        (i(255), "x", "ff"),
        (i(255), "X", "FF"),
        (i(255), "#06x", "0x00ff"),
        (i(-1), "x", "ffffffffffffffff"),
        (i(5), "08b", "00000101"),
        (i(8), "#o", "0o10"),
        (i(1234567), ",", "1,234,567"),
        (i(-123456), ",", "-123,456"),
        (i(123), "8,", "     123"),
        (i(5), ".2", "5.00"),
        (i(i64::MIN), "", "-9223372036854775808"),
        (i(i64::MIN), ",", "-9,223,372,036,854,775,808"),
        (i(1500), "e", "1.5e3"),
        (f(1234.5), ",.2", "1,234.50"),
        (f(1234567.0), ",", "1,234,567.0"),
        (f(2.0), "", "2.0"),
        (f(3.24159), ".2", "3.24"),
        (f(3.24159), "08.2", "00003.24"),
        (f(-3.24159), "+.1", "-3.2"),
        (f(3.24159), ".2f", "3.24"),
        (f(0.00015), "e", "1.5e-4"),
        (f(1234.5), ".1E", "1.2E3"),
        (f(f64::NAN), "05", "  NaN"),
        (f(f64::NEG_INFINITY), "", "-inf"),
        (f(-0.0), "", "-0.0"),
        (s("a\"b"), "?", r#""a\"b""#),
        (some(i(1)), "?", "Some(1)"),
        (some(i(1)), "03", "001"),
        (Value::None, "6.2", "None  "),
        (Value::Bool(true), ">6", "  true"),
        (l([i(1)]), "5", "[1]  "),
        (i(7), ">>3", ">>7"),
        (i(7), "3d", "  7"),
        (s("a"), "s", "a"),
    ] {
        assert_eq!(format(&value, spec).as_deref(), Ok(expected), "{value:?} {spec}");
    }
    for (value, spec) in [
        (i(1), "z"),
        (i(1), "5q"),
        (i(1), "."),
        (i(1), "w$"),
        (i(1), "xx"),
        (s("a"), "x"),
        (s("a"), "+"),
        (s("a"), "05"),
        (s("a"), ","),
        (f(1.0), "x"),
        (f(1.0), "d"),
        (s("a"), "f"),
        (i(1), "s"),
        (i(1), ".2x"),
        (l([]), ".2"),
        (i(1), "09,"),
        (i(1), "#"),
        (f(1.0), ".9999"),
        (Value::Bool(true), ".1"),
        (i(1), "{w}"),
        (i(1), ",x"),
    ] {
        let e = format(&value, spec).unwrap_err();
        assert_eq!(e.code, "R004", "{value:?} {spec}");
        assert!(e.msg.contains("format"), "{}", e.msg);
    }
}

#[test]
fn json_is_read_strictly() {
    let json = |text: &str| call_as("str.json", &[s(text)], &[]);
    assert_eq!(
        json(" [1, -0.5e1, true, null, \"\\u00f1\\ud83d\\ude00\\n/\\/\"] "),
        Ok(l([i(1), f(-5.0), Value::Bool(true), Value::Null, s("ñ😀\n//")]))
    );
    assert_eq!(json("\u{feff}{}"), Ok(m([])));
    assert_eq!(json("9223372036854775807"), Ok(i(i64::MAX)));
    assert_eq!(json("-9223372036854775808"), Ok(i(i64::MIN)));
    assert!(json("9223372036854775808").unwrap_err().msg.contains("9223372036854775808 does not fit in Int"));
    assert_eq!(read("json", "9223372036854775808", &Type::Float), Ok(f(9223372036854775808.0)));
    assert!(json("1e999").unwrap_err().msg.contains("does not fit in Float"));
    for (text, expected) in [
        ("", "JSON 1:1: expected a value, found the end"),
        ("[1,\n 2", "JSON 2:3: expected , or ], found the end"),
        ("[1 2]", "JSON 1:4: expected , or ], found \"2\""),
        ("[1,]", "JSON 1:4: a comma before the end"),
        ("{\"a\":1,}", "JSON 1:8: a comma before the end"),
        ("{\"a\" 1}", "JSON 1:6: expected :, found \"1\""),
        ("{a:1}", "JSON 1:2: expected a name in double quotes, found \"a\""),
        ("['a']", "JSON 1:2: expected a value, found '; text stands in double quotes"),
        ("{} x", "JSON 1:4: text after the end of the value"),
        ("01", "JSON 1:1: this is not a number of JSON"),
        ("1.", "JSON 1:1: this is not a number of JSON"),
        ("-", "JSON 1:1: this is not a number of JSON"),
        ("NaN", "JSON 1:1: expected a value, found \"N\""),
        ("nul", "JSON 1:1: expected a value, found \"n\""),
        ("\"a", "JSON 1:1: this text has no end"),
        ("\"\\ud800\"", "JSON 1:2: \\u is half of a character"),
        ("\"\\u12\"", "JSON 1:2: \\u needs 4 hex digits"),
        ("\"\\x\"", "JSON 1:2: unknown \\ in a text"),
        ("[{\"a\":1,\"a\":2}]", "[0]: the key \"a\" is there twice"),
        ("{\"ñ\": [1, x]}", "JSON 1:11: expected a value, found \"x\""),
    ] {
        assert_eq!(json(text).unwrap_err().msg, expected, "{text}");
    }
    assert!(json("\"a\nb\"").unwrap_err().msg.contains("line break"));
    // Too deep is a mistake of the text like any other, so it has its place.
    assert_eq!(json(&"[".repeat(100_000)).unwrap_err().to_string(), "R004 JSON 1:257: data nested deeper than 256 levels");
    assert_eq!(json(&"{\"a\":\n".repeat(300)).unwrap_err().to_string(), "R004 JSON 257:1: data nested deeper than 256 levels");
    assert_eq!(error("str.jsonl", &[s(&format!("1\n{}", "[".repeat(257)))]), "R004 JSON 2:257: data nested deeper than 256 levels");
    assert!(json(&format!("{}{}", "[".repeat(256), "]".repeat(256))).is_ok());
    // What is around a field counts too, and what the type leaves out as well.
    let typed = shape(None, &[("data", Type::Json)]);
    for (name, levels, ok) in [("data", 255, true), ("data", 256, false), ("other", 256, false)] {
        let text = format!("{{\"{name}\": {}{}, \"data\": 1}}", "[".repeat(levels), "]".repeat(levels));
        let text = if name == "data" { text.replace(", \"data\": 1", "") } else { text };
        let end = read("json", &text, &typed).map(drop).map_err(|e| e.to_string());
        assert_eq!(end.is_ok(), ok, "{name} {levels}: {end:?}");
        assert!(ok || end == Err(format!("R004 JSON 1:{}: data nested deeper than 256 levels", name.len() + 5 + 256)), "{end:?}");
    }
}

#[test]
fn json_into_types() {
    let rows = Type::List(Box::new(row()));
    let good =
        read("json", r#"[{"size":1,"name":"a","more":[{"x":123456789012345678901234567890}]},{"name":"b","size":2,"note":"n"}]"#, &rows)
            .unwrap();
    assert_eq!(good, l([record(&row(), vec![s("a"), i(1), Value::None]), record(&row(), vec![s("b"), i(2), some(s("n"))])]));
    let Value::List(items) = &good else { panic!() };
    let (Value::Record(a), Value::Record(b)) = (&items[0], &items[1]) else { panic!() };
    assert!(Arc::ptr_eq(&a.names, &b.names));
    assert_eq!(a.name.as_deref(), Some("Row"));

    let shapes = Type::Enum(figure());
    for (text, ty, expected) in [
        (r#"[{"name":"a","size":1},{"name":"a","size":"12kb"}]"#, &rows, r#"[1].size: expected Int, found "12kb""#),
        (r#"[{"name":"a","sise":1}]"#, &rows, r#"[0]: no field "size" in {name, sise}"#),
        (r#"[{"name":"a","size":1.0}]"#, &rows, "[0].size: expected Int, found 1.0"),
        (r#"[{"name":null,"size":1}]"#, &rows, "[0].name: expected Str, found null"),
        (r#"[{"name":"a","size":1,"size":1}]"#, &rows, r#"[0]: the key "size" is there twice"#),
        (r#"[{"name":"a","size":1,"x":1,"x":1}]"#, &rows, r#"[0]: the key "x" is there twice"#),
        ("{}", &rows, "expected [Row], found a map"),
        ("[1]", &row(), "expected Row, found a list"),
        ("[1]", &tanda_core::types::parse("(Int, Str)"), "expected (Int, Str), found a list of 1"),
        ("[1,\"a\",3]", &tanda_core::types::parse("(Int, Str)"), "expected (Int, Str), found a list of 3"),
        ("[1,2]", &tanda_core::types::parse("(Int, Str)"), "[1]: expected Str, found 2"),
        (r#"{"a b":{"c":true}}"#, &tanda_core::types::parse("{Str: {Str: Int}}"), r#"["a b"].c: expected Int, found true"#),
        (r#"{"x":1}"#, &tanda_core::types::parse("{Int: Int}"), r#"expected a key Int, found "x""#),
        (r#"{"1":1,"1":2}"#, &tanda_core::types::parse("{Int: Int}"), r#"the key "1" is there twice"#),
        (r#""Pointy""#, &shapes, r#"expected Shape (Point, Circle, Rect), found "Pointy""#),
        (r#""Circle""#, &shapes, r#"Shape::Circle carries values: expected {"Circle": Float}"#),
        (r#"{"Point":1}"#, &shapes, r#"Shape::Point carries no value: expected "Point""#),
        (r#"{"Circle":"a"}"#, &shapes, r#"Circle: expected Float, found "a""#),
        (r#"{"Rect":[1]}"#, &shapes, "Rect: expected a list of 2 values, found a list of 1"),
        (r#"{"Rect":7}"#, &shapes, "Rect: expected a list of 2 values, found 7"),
    ] {
        assert_eq!(read("json", text, ty).unwrap_err().msg, expected, "{text}");
        // The same rules and the same words for data of other formats
        if !expected.contains("twice") {
            let data = call("str.json", &[s(text)]);
            assert_eq!(call_as("json.to", &[data], std::slice::from_ref(ty)).unwrap_err().msg, expected, "{text}");
        }
    }
    assert!(error_as("str.json", &[s("1")], &[Type::Bytes]).contains("unbase64()"));
    assert!(error_as("str.json", &[s("1")], &[Type::Range]).contains("[Int]"));
    // Many names that the type does not have
    let many: Vec<String> = (0..5000).map(|n| format!("\"k{n}\":0")).collect();
    let text = format!("{{\"name\":\"a\",\"size\":1,{}", many.join(","));
    assert!(read("json", &format!("{text}}}"), &row()).is_ok());
    assert!(read("json", &format!("{text},\"k77\":1}}"), &row()).unwrap_err().msg.contains("\"k77\" is there twice"));
}

#[test]
fn json_lines() {
    let lines = |text: &str, ty: Type| read("jsonl", text, &ty);
    assert_eq!(call("str.jsonl", &[s("{\"a\":1}\r\n\n[2]\n")]), l([m([(s("a"), i(1))]), l([i(2)])]));
    assert_eq!(lines("1\n2", Type::Int), Ok(l([i(1), i(2)])));
    assert_eq!(lines("", Type::Int), Ok(l([])));
    assert_eq!(lines("1\n\n\"x\"", Type::Int).unwrap_err().msg, "[1]: expected Int, found \"x\" (line 3)");
    assert_eq!(lines("1\n[2", Type::Json).unwrap_err().msg, "JSON 2:3: expected , or ], found the end");
}

#[test]
fn csv_is_read_as_written() {
    let csv = |text: &str| call_as("str.csv", &[s(text)], &[]);
    let pair = |a: &str, b: &str| m([(s("a"), s(a)), (s("b"), s(b))]);
    assert_eq!(csv("\u{feff}a,b\r\n00123,\"x, \"\"y\"\"\r\nz\"\r\n\r\n,\r\n"), Ok(l([pair("00123", "x, \"y\"\r\nz"), pair("", "")])));
    assert_eq!(csv("a,b\n1,2"), Ok(l([pair("1", "2")])));
    assert_eq!(csv("a,b\n\"\",\" 5\"\"\"\n"), Ok(l([pair("", " 5\"")])));
    assert_eq!(csv(""), Ok(l([])));
    assert_eq!(csv("a,b\n"), Ok(l([])));
    assert_eq!(csv("a;b\n1;2"), Ok(l([m([(s("a;b"), s("1;2"))])])));
    for (text, expected) in [
        ("a,b\n\"1\n\n\",2\n3\n", "CSV line 5: 1 fields, and the header has 2"),
        ("a,b\n1,2,3", "CSV line 2: 3 fields, and the header has 2"),
        ("a,b,a\n", "CSV: the column \"a\" is there twice"),
        ("a\n\"x", "CSV line 2: a quoted field has no end"),
        ("a\n\"x\"y", "CSV line 2: text after the closing quote of a field; a quote inside is written \"\""),
    ] {
        assert_eq!(csv(text).unwrap_err().msg, expected);
    }
}

#[test]
fn csv_into_types() {
    let shapes = Arc::new(EnumType {
        name: Arc::from("Color"),
        args: vec![],
        interface: false,
        variants: vec![(Arc::from("Red"), vec![]), (Arc::from("Blue"), vec![])],
    });
    let ty = shape(
        Some("Item"),
        &[
            ("id", Type::Str),
            ("n", Type::Int),
            ("x", tanda_core::types::parse("Option<Float>")),
            ("on", Type::Bool),
            ("c", Type::Enum(shapes.clone())),
        ],
    );
    let text = "n,other,on,id,c,x\n5,zzz,true,00123,Blue,\n-1,,False,,Red,2\n";
    let rows = l([
        record(&ty, vec![s("00123"), i(5), Value::None, Value::Bool(true), variant(&shapes, 1, vec![])]),
        record(&ty, vec![s(""), i(-1), some(f(2.0)), Value::Bool(false), variant(&shapes, 0, vec![])]),
    ]);
    assert_eq!(read("csv", text, &ty), Ok(rows.clone()));
    assert_eq!(read("csv", "name,size\na,1\nb,\"12kb\"\n", &row()).unwrap_err().msg, "[1].size: expected Int, found \"12kb\" (line 3)");
    assert_eq!(read("csv", "name,sise\na,1\n", &row()).unwrap_err().msg, "CSV has no column \"size\", only {name, sise}");
    assert!(read("csv", "name,size\na,1\n", &row()).is_ok(), "the column of an Option may be missing");
    assert_eq!(read("csv", "name,size\na,\n", &row()).unwrap_err().msg, "[0].size: expected Int, found \"\" (line 2)");
    let nested = shape(None, &[("a", tanda_core::types::parse("[Int]"))]);
    assert_eq!(read("csv", "a\n1\n", &nested).unwrap_err().msg, "a: a field of CSV cannot be [Int]");
    assert!(read("csv", "a\n1\n", &Type::Int).unwrap_err().msg.contains("a row of CSV is a record"));
    assert_eq!(read("csv", "a\n1\n", &tanda_core::types::parse("{Str: Int}")), Ok(l([m([(s("a"), i(1))])])));

    let Value::Str(out) = call("list.csv", &[rows.clone()]) else { panic!() };
    assert_eq!(&*out, "id,n,x,on,c\n00123,5,,true,Blue\n,-1,2.0,false,Red\n");
    assert_eq!(read("csv", &out, &ty), Ok(rows));
    let loose = l([m([(s("a"), i(1))]), m([(s("b"), s("x,\"y\""))])]);
    assert_eq!(call("list.csv", &[loose]), s("a,b\n1,\n,\"x,\"\"y\"\"\"\n"));
    assert_eq!(call("list.csv", &[l([m([(s("a"), s(""))])])]), s("a\n\"\"\n"));
    assert_eq!(call("list.csv", &[l([])]), s(""));
    assert!(error("list.csv", &[l([i(1)])]).contains("a record or a map"));
    assert_eq!(error("list.csv", &[l([m([(s("a"), l([]))])])]), "R004 row 1: a field of CSV cannot be a list; to_json() makes text of it");
}

#[test]
fn yaml_without_surprises() {
    let yaml = |text: &str| call_as("str.yaml", &[s(text)], &[]);
    let data = yaml("on: no\nzip: 01234\nn: 12\nx: 1.5\nday: 2026-01-31\nt: 12:30\nnil: ~\nyes: \"5\"\n8080: [a, 0x1f, 1e3]\nbig: 1_000\ntext: |\n  a\n   b\n").unwrap();
    let expected = m([
        (s("on"), s("no")),
        (s("zip"), s("01234")),
        (s("n"), i(12)),
        (s("x"), f(1.5)),
        (s("day"), s("2026-01-31")),
        (s("t"), s("12:30")),
        (s("nil"), Value::Null),
        (s("yes"), s("5")),
        (s("8080"), l([s("a"), i(31), f(1000.0)])),
        (s("big"), s("1_000")),
        (s("text"), s("a\n b\n")),
    ]);
    assert_eq!(data, expected);
    assert_eq!(yaml(""), Ok(Value::Null));
    assert_eq!(yaml("# only a comment\n"), Ok(Value::Null));
    assert_eq!(yaml("---\na: 1\n"), Ok(m([(s("a"), i(1))])));
    assert_eq!(yaml("base: &b {x: 1, y: 2}\nc:\n  <<: *b\n  y: 3\nd: *b"), yaml("base: {x: 1, y: 2}\nc: {y: 3, x: 1}\nd: {x: 1, y: 2}"));
    assert_eq!(yaml("- !!str 5\n- !!float 5\n- ! 5"), Ok(l([s("5"), f(5.0), s("5")])));
    assert_eq!(yaml("a: 1\nb: 2\na: 3").unwrap_err().msg, "YAML 3:1: the key \"a\" is there twice");
    assert!(yaml("a: 1\n---\nb: 2").unwrap_err().msg.contains("a second document"));
    assert!(yaml("a: !Ref b").unwrap_err().msg.contains("the tag !Ref is not supported"));
    assert!(yaml("a: 99999999999999999999").unwrap_err().msg.contains("does not fit in Int"));
    assert!(yaml("a: [1").unwrap_err().msg.starts_with("YAML "));
    assert!(yaml("[a]: 1").unwrap_err().msg.contains("a key has to be text"));
    assert!(yaml("a: &a [*a]").unwrap_err().msg.contains("anchor"));
    // Each anchor alone is not deep. A program would crash with what they make together.
    let deep = |levels: usize| {
        let (open, close) = ("[".repeat(levels), "]".repeat(levels));
        yaml(&format!("- &a [1]\n- &b {open}*a{close}\n- &c [[2], {open}*b{close}, 3]"))
    };
    assert!(deep(125).is_ok());
    assert!(deep(128).unwrap_err().to_string().ends_with(": data nested deeper than 256 levels"));
    let bomb: String = (1..12).map(|n| format!("a{n}: &a{n} [{}]\n", vec![format!("*a{}", n - 1); 10].join(","))).collect();
    assert_eq!(
        yaml(&format!("a0: &a0 [{}]\n{bomb}", ["x"; 10].join(","))).unwrap_err().to_string(),
        "R004 YAML 6:38: more than 1000000 values"
    );
    // The scanner has its own limit for brackets, one less than there is for data.
    let brackets = "R004 YAML 1:256: nested deeper than 255 levels in brackets";
    assert!(yaml(&format!("{}{}", "[".repeat(255), "]".repeat(255))).is_ok());
    assert!(yaml(&format!("- {}{}", "[".repeat(255), "]".repeat(255))).is_ok());
    assert_eq!(yaml(&format!("{}{}", "[".repeat(256), "]".repeat(256))).unwrap_err().to_string(), brackets);
    assert!(yaml(&"{a: ".repeat(5000)).unwrap_err().to_string().ends_with(": nested deeper than 255 levels in brackets"));
    assert!(yaml(&format!("{}1", "- ".repeat(256))).is_ok());
    assert_eq!(yaml(&format!("{}1", "- ".repeat(257))).unwrap_err().to_string(), "R004 YAML 1:513: data nested deeper than 256 levels");
    assert_eq!(
        read("yaml", "- name: a\n  size: 12kb\n", &Type::List(Box::new(row()))).unwrap_err().msg,
        "[0].size: expected Int, found \"12kb\""
    );
    let text = "a: 1\nb:\n  - x\n  - c: \"no\"\n    d: []\n  - - 1.0\n    - null\ne: |\n  l1\n  l2\n";
    assert_eq!(call("to_yaml", &[yaml(text).unwrap()]), s(text));
}

#[test]
fn toml_with_dates_as_text() {
    let toml = |text: &str| call_as("str.toml", &[s(text)], &[]);
    let data = toml("\u{feff}a = 1\nd = 2026-01-31T10:00:00Z\nday = 2026-01-31\n[t]\nx = [1.5, 2.0]\n[[r]]\nn = 'x'\n").unwrap();
    assert_eq!(call("to_json", &[data]), s(r#"{"a":1,"d":"2026-01-31T10:00:00Z","day":"2026-01-31","t":{"x":[1.5,2.0]},"r":[{"n":"x"}]}"#));
    assert!(error("str.toml", &[s("a = 1\na = 2")]).starts_with("R004 TOML 2:1: "));
    assert!(error("str.toml", &[s("a = 99999999999999999999")]).starts_with("R004 TOML 1:"));
    assert!(error("str.toml", &[s("a = ")]).starts_with("R004 TOML 1:"));
    assert_eq!(read("toml", "name = 'a'\nsize = true", &row()).unwrap_err().msg, "size: expected Int, found true");
    // The parser stops at 80 brackets and at 80 names in a key, which together make 6400 levels.
    let own = |line, column| format!("R004 TOML {line}:{column}: nested deeper than 80 levels in one value or one key");
    let all = |line, column| format!("R004 TOML {line}:{column}: data nested deeper than 256 levels");
    let lists = |n: usize| format!("a = {}{}", "[".repeat(n), "]".repeat(n));
    let names = |n: usize| vec!["a"; n].join(".");
    let key = |n: usize| format!("{} = 1", names(n));
    for text in [lists(80), key(80), format!("[{}]", names(80))] {
        assert!(toml(&text).is_ok(), "{text}");
    }
    // The place is the bracket or the name that is too much.
    for (text, line, column) in [
        (lists(81), 1, 85),
        (key(81), 1, 161),
        (key(82), 1, 161),
        (format!("[{}]", names(90)), 1, 162),
        ("a = [".repeat(5000), 1, 405),
        ("x = [\n".repeat(300), 81, 5),
        (format!("\u{feff}ñ = 1\n{}", lists(81)), 2, 85),
    ] {
        assert_eq!(error("str.toml", &[s(&text)]), own(line, column), "{text}");
    }
    // Ordinary text is no long key.
    assert!(error("str.toml", &[s(&"word\n".repeat(300))]).starts_with("R004 TOML 1:"));
    // Each `{` with its key of 50 names makes 50 levels, and a header comes on top.
    let tables = |n: usize, last: usize| format!("{}{}{}", format!("{} = {{", names(50)).repeat(n), key(last), "}".repeat(n));
    let below = |header: usize| format!("[{}]\n{}", names(header), tables(4, 1));
    assert!(toml(&tables(5, 6)).is_ok() && toml(&below(55)).is_ok());
    for (text, line, column) in
        [(tables(5, 7), 1, 528), (tables(79, 50), 1, 528), (format!("b = 1\n{0}\n{0}", tables(79, 50)), 2, 528), (below(56), 2, 412)]
    {
        assert_eq!(error("str.toml", &[s(&text)]), all(line, column));
    }
    // Dots in numbers, brackets in texts and comments, and what stands next to each other are no levels.
    let line = |i: i64| format!("k{i}.b = [1.5, 2.5, {{c.d = 1, c.e = 2.5}}, \"[[[\\\"\", '{{{{{{'] # [[[ a.b.c =\n");
    assert!(toml(&(0..300).map(line).collect::<String>()).is_ok());
}

/// The parts of one text or one Bytes are as many as whoever made it wants, so `try` catches it. What a program makes itself is a limit of
/// the run.
#[test]
fn too_many_parts_are_a_mistake_of_the_text() {
    type Args = dyn Fn(usize) -> Vec<Value>;
    let cases: [(&str, &Args); 7] = [
        ("str.lines", &|n| vec![s(&"\n".repeat(n))]),
        ("str.words", &|n| vec![s(&"ñ ".repeat(n))]),
        ("str.chars", &|n| vec![s(&"ñ".repeat(n))]),
        ("str.split", &|n| vec![s(&",".repeat(n - 1)), s(",")]),
        ("str.find_all", &|n| vec![s(&"a".repeat(n)), s("a")]),
        ("str.find_all", &|n| vec![s(&"a".repeat(n - 1)), s("")]),
        ("bytes.list", &|n| vec![Value::Bytes(Arc::new(vec![7; n]))]),
    ];
    for (name, args) in cases {
        for n in [MAX_ITEMS - 1, MAX_ITEMS] {
            assert!(matches!(call(name, &args(n)), Value::List(all) if all.len() == n), "{name}");
        }
        assert_eq!(error(name, &args(MAX_ITEMS + 1)), "R004 a list of more than 1000000 values", "{name}");
    }
    let full = l(vec![i(0); MAX_ITEMS]);
    assert_eq!(error("list.flatten", &[l(vec![full, l(vec![i(0)])])]), "R009 a list of more than 1000000 values");
}

/// Whoever wrote the text decides how many there are, so `try` catches it.
#[test]
fn too_many_values_in_a_text_are_a_mistake_of_the_text() {
    let numbers = |n: usize| format!("[\n0{}]", ",0".repeat(n - 1));
    let names = |n: usize| format!("{{{}}}", (0..n).map(|i| format!("\"{i}\":0")).collect::<Vec<_>>().join(",\n"));
    let lines = |n: usize| "0\n\n".repeat(n);
    let rows = |n: usize| format!("a\n{}", "0\n".repeat(n));
    let columns = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",") + "\n" + &"0,".repeat(n - 1) + "0";
    let list = "a list of more than 1000000 values";
    for (format, ty, text, want) in [
        ("json", Type::Json, &numbers as &dyn Fn(usize) -> String, format!("R004 JSON 2:2000001: {list}")),
        ("json", ty("[Int]"), &numbers, format!("R004 JSON 2:2000001: {list}")),
        ("json", Type::Json, &names, "R004 JSON 1000001:1: a map of more than 1000000 values".into()),
        ("json", ty("{Str: Int}"), &names, "R004 JSON 1000001:1: a map of more than 1000000 values".into()),
        ("jsonl", Type::Int, &lines, format!("R004 JSON 2000001:1: {list}")),
        ("csv", shape(None, &[("a", Type::Int)]), &rows, format!("R004 CSV line 1000002: {list}")),
        ("toml", Type::Json, &|n| format!("a = {}", numbers(n)), format!("R004 TOML: {list}")),
        ("csv", ty("{Str: Int}"), &|n| columns(n), "R004 CSV line 1: a map of more than 1000000 values".into()),
    ] {
        assert!(read(format, &text(MAX_ITEMS - 1), &ty).is_ok() && read(format, &text(MAX_ITEMS), &ty).is_ok(), "{format} {ty}");
        assert_eq!(read(format, &text(MAX_ITEMS + 1), &ty).unwrap_err().to_string(), want, "{format} {ty}");
    }
}

/// Small, and the same on every run
struct Random(u64);

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % below
    }

    fn text(&mut self) -> String {
        const PARTS: &[&str] = &[
            "a",
            "b",
            "no",
            "true",
            "null",
            "~",
            "1",
            "-1",
            "0x1f",
            "1.5",
            "1e5",
            " ",
            "  ",
            "\n",
            "\r",
            "\t",
            "\"",
            "'",
            "\\",
            ",",
            ":",
            ": ",
            " #",
            "#",
            "-",
            "- ",
            "ñ",
            "😀",
            "\u{1}",
            "\u{7f}",
            "\u{85}",
            "\u{2028}",
            "\u{feff}",
            "[",
            "{",
            "}",
            "&a",
            "*a",
            "!x",
            "|",
            ">",
            "%",
            "@",
            "`",
            "<<",
            "?",
            "2026-01-31",
            "end",
            "---",
            "...",
            "=",
        ];
        (0..self.next(6)).map(|_| PARTS[self.next(PARTS.len() as u64) as usize]).collect()
    }

    fn ty(&mut self, depth: u32) -> Type {
        let simple = [Type::Bool, Type::Int, Type::Float, Type::Str, Type::Json, Type::Unit];
        if depth == 0 {
            return simple[self.next(5) as usize].clone();
        }
        let inner = |r: &mut Self| Box::new(r.ty(depth - 1));
        match self.next(11) {
            0..=2 => simple[self.next(6) as usize].clone(),
            3 | 4 => Type::List(inner(self)),
            5 => {
                let keys = [Type::Str, Type::Int, Type::Bool, Type::Tuple(vec![Type::Int, Type::Str]), Type::Tuple(vec![Type::Bool])];
                Type::Map(Box::new(keys[self.next(5) as usize].clone()), inner(self))
            }
            // What is null in JSON cannot be told apart from None.
            6 => match self.ty(depth - 1) {
                t @ (Type::Option(_) | Type::Unit | Type::Json) => Type::List(Box::new(t)),
                t => Type::Option(Box::new(t)),
            },
            7 => Type::Result(inner(self), inner(self)),
            8 => Type::Tuple((0..1 + self.next(3)).map(|_| self.ty(depth - 1)).collect()),
            9 => {
                let names = ["name", "size", "a_b", "x"];
                let fields: Vec<_> = names[..self.next(5) as usize].iter().map(|n| (*n, self.ty(depth - 1))).collect();
                shape((self.next(2) == 0).then_some("Rec"), &fields)
            }
            _ => {
                let variants =
                    ["One", "Two", "Six"].iter().map(|n| (Arc::from(*n), (0..self.next(3)).map(|_| self.ty(depth - 1)).collect()));
                Type::Enum(Arc::new(EnumType { name: Arc::from("En"), args: vec![], interface: false, variants: variants.collect() }))
            }
        }
    }

    fn value(&mut self, ty: &Type, depth: u32) -> Value {
        match ty {
            Type::Unit => Value::Unit,
            Type::Bool => Value::Bool(self.next(2) == 0),
            Type::Int => i(match self.next(4) {
                0 => [i64::MIN, i64::MAX, 0, 9007199254740993][self.next(4) as usize],
                1 => self.next(u64::MAX) as i64,
                _ => self.next(20) as i64 - 10,
            }),
            Type::Float => loop {
                let x = match self.next(3) {
                    0 => f64::from_bits(self.next(u64::MAX)),
                    1 => [0.0, -0.0, 1e16, 1e-7, 5e-324, f64::MAX, 1.0, 1e15][self.next(8) as usize],
                    _ => self.next(1000) as f64 / 8.0,
                };
                if x.is_finite() {
                    break f(x);
                }
            },
            Type::Str => s(&self.text()),
            Type::Json => match self.next(if depth == 0 { 5 } else { 7 }) {
                0 => Value::Null,
                1 => self.value(&Type::Bool, 0),
                2 => self.value(&Type::Int, 0),
                3 => self.value(&Type::Float, 0),
                4 => self.value(&Type::Str, 0),
                5 => l((0..self.next(4)).map(|_| self.value(&Type::Json, depth - 1)).collect::<Vec<_>>()),
                _ => m((0..self.next(4)).map(|_| (s(&self.text()), self.value(&Type::Json, depth - 1))).collect::<Vec<_>>()),
            },
            Type::List(t) => l((0..self.next(4)).map(|_| self.value(t, 2)).collect::<Vec<_>>()),
            Type::Map(k, v) => m((0..self.next(4)).map(|_| (self.value(k, 0), self.value(v, 2))).collect::<Vec<_>>()),
            Type::Option(t) => {
                if self.next(2) == 0 {
                    Value::None
                } else {
                    some(self.value(t, 2))
                }
            }
            Type::Result(a, b) => {
                if self.next(2) == 0 {
                    Value::Ok(Arc::new(self.value(a, 2)))
                } else {
                    Value::Err(Arc::new(self.value(b, 2)))
                }
            }
            Type::Tuple(items) => t(items.iter().map(|x| self.value(x, 2)).collect::<Vec<_>>()),
            Type::Record(shape) => {
                let fields = shape.fields.iter().map(|(_, t)| self.value(t, 2)).collect();
                record(ty, fields)
            }
            Type::Enum(of) => {
                let n = self.next(of.variants.len() as u64) as u32;
                let args = of.variants[n as usize].1.iter().map(|t| self.value(t, 2)).collect();
                variant(of, n, args)
            }
            other => panic!("{other}"),
        }
    }
}

#[test]
fn what_is_written_reads_back_equal() {
    let mut random = Random(1);
    for round in 0..6000 {
        let ty = random.ty(3);
        let value = random.value(&ty, 3);
        let context = || format!("round {round}: {ty} {value:?}");
        for name in ["to_json", "to_json_pretty"] {
            let Value::Str(text) = call(name, &[value.clone()]) else { panic!() };
            let back = read("json", &text, &ty).unwrap_or_else(|e| panic!("{}: {e}\n{text}", context()));
            assert_eq!(back, value, "{}\n{text}", context());
            // Negative zero is equal to zero, so what is written again has to be the same as well.
            assert_eq!(call(name, &[back]), s(&text), "{}", context());
            if name == "to_json" {
                let tree = to_json(&value).unwrap();
                assert_eq!(serde_json::to_string(&tree).unwrap(), *text);
                assert_eq!(call("to_json", &[to_data(value.clone()).unwrap()]), s(&text));
            }
            // Reading without a type and then into it is the same.
            let data = call("str.json", &[s(&text)]);
            assert_eq!(data, to_data(value.clone()).unwrap());
            assert_eq!(call_as("json.to", &[data], std::slice::from_ref(&ty)).unwrap(), value);
        }
        let Value::Str(text) = call("to_yaml", &[value.clone()]) else { panic!() };
        let back = read("yaml", &text, &ty).unwrap_or_else(|e| panic!("{}: {e}\n{text}", context()));
        assert_eq!(back, value, "{}\n{text}", context());
    }
}

#[test]
fn both_ways_of_reading_agree() {
    let mut random = Random(2);
    let mut fits = 0;
    for _ in 0..20_000 {
        let (from, to) = (random.ty(2), random.ty(2));
        let Value::Str(text) = call("to_json", &[random.value(&from, 2)]) else { panic!() };
        let data = call("str.json", &[s(&text)]);
        let (direct, through) = (read("json", &text, &to), call_as("json.to", &[data], std::slice::from_ref(&to)));
        match (&direct, &through) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            (Err(_), Err(_)) => {}
            _ => panic!("{text} as {to}: {direct:?} {through:?}"),
        }
        fits += usize::from(direct.is_ok());
    }
    assert!(fits > 2000 && fits < 18_000, "{fits}");
}

#[test]
fn broken_text_is_an_error_and_not_a_panic() {
    let mut random = Random(5);
    for _ in 0..20_000 {
        let ty = random.ty(2);
        let value = random.value(&ty, 2);
        for (write, format) in [("to_json", "json"), ("to_yaml", "yaml")] {
            let Value::Str(text) = call(write, &[value.clone()]) else { panic!() };
            let mut chars: Vec<char> = text.chars().collect();
            for _ in 0..1 + random.next(3) {
                let at = random.next(chars.len() as u64 + 1) as usize;
                match random.next(3) {
                    0 => chars.truncate(at),
                    1 if at < chars.len() => drop(chars.remove(at)),
                    _ => chars.splice(at..at, random.text().chars()).for_each(drop),
                }
            }
            let text: String = chars.into_iter().collect();
            for ty in [&ty, &Type::Json] {
                if let Err(e) = read(format, &text, ty) {
                    assert!(e.code == "R004" && !e.msg.contains('\n'), "{e}");
                }
            }
            let _ = call_as("str.csv", &[s(&text)], &[]);
            let _ = call_as("str.toml", &[s(&text)], &[]);
        }
    }
}

#[test]
fn csv_reads_back_equal() {
    let mut random = Random(4);
    for _ in 0..3000 {
        let columns: Vec<Value> = (0..1 + random.next(4))
            .map(|n| s(&format!("{}{n}", random.text())))
            .filter(|c| !matches!(c, Value::Str(c) if c.starts_with('\u{feff}')))
            .collect();
        if columns.is_empty() {
            continue;
        }
        let rows = l((0..random.next(5))
            .map(|_| m(columns.iter().map(|c| (c.clone(), s(&random.text()))).collect::<Vec<_>>()))
            .collect::<Vec<_>>());
        let Value::Str(text) = call("list.csv", &[rows.clone()]) else { panic!() };
        assert_eq!(call("str.csv", &[s(&text)]), rows, "{text:?}");
    }
}

/// `cargo test -p tanda-std --release speed -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn speed() {
    let rows = Type::List(Box::new(row()));
    let text = format!(
        "[{}]",
        (0..500_000).map(|n| format!("{{\"name\":\"item number {n}\",\"size\":{n},\"note\":null}}")).collect::<Vec<_>>().join(",")
    );
    let mb = text.len() as f64 / 1e6;
    let time = |what: &str, mb: f64, f: &dyn Fn() -> Value| {
        let start = Instant::now();
        let value = f();
        let seconds = start.elapsed().as_secs_f64();
        println!("{what}: {:.0} ms, {:.0} MB/s", seconds * 1e3, mb / seconds);
        value
    };
    let input = s(&text);
    let typed = time("json into records", mb, &|| read("json", &text, &rows).unwrap());
    let data = time("json without a type", mb, &|| call("str.json", &[input.clone()]));
    time("serde_json without a type", mb, &|| {
        std::hint::black_box(serde_json::from_str::<serde_json::Value>(&text).unwrap());
        Value::Unit
    });
    time("to_json of records", mb, &|| call("to_json", &[typed.clone()]));
    time("to_json of data", mb, &|| call("to_json", &[data.clone()]));
    let Value::Str(csv) = call("list.csv", &[typed]) else { panic!() };
    time("csv into records", csv.len() as f64 / 1e6, &|| read("csv", &csv, &row()).unwrap());
    let texts = l((0..1_000_000).map(|n| s(&format!("name {}", n % 1000))));
    time("unique of 1 M texts", 9.0, &|| call("list.unique", &[texts.clone()]));
    time("sort of 1 M texts", 9.0, &|| call("list.sort", &[texts.clone()]));
}

#[test]
fn what_stays_open_is_shown_without_its_number() {
    struct Nobody;
    impl tanda_core::open::Thing for Nobody {}
    let table = tanda_core::open::Table::new(3);
    let (a, b) = (table.add("Tcp", Nobody).unwrap(), table.add("Tcp", Nobody).unwrap());
    assert_eq!(call("str", &[a.clone()]), s("<Tcp>"));
    assert_eq!(call("str", &[l([a.clone(), b.clone()])]), s("[\"<Tcp>\",\"<Tcp>\"]"));
    assert_eq!(call("list.unique", &[l([a.clone(), b.clone(), a.clone()])]), l([a.clone(), b]));
    assert!(error("to_json", &[a]).starts_with("R004 "));
}

#[test]
fn http_response_helpers() {
    let json = call("http_json", &[i(201), m([(s("name"), s("Ñandú"))])]);
    let Value::Record(rec) = json else { panic!() };
    assert_eq!(rec.name.as_deref(), Some("HttpResponse"));
    assert_eq!(rec.fields[0], i(201));
    assert_eq!(rec.fields[1], s("{\"name\":\"Ñandú\"}"));
    let Value::Map(headers) = &rec.fields[2] else { panic!() };
    assert_eq!(headers.get(&Key(s("Content-Type"))), Some(&s("application/json")));

    let text = call("http_text", &[i(200), s("hola")]);
    let Value::Record(rec) = text else { panic!() };
    assert_eq!((&rec.fields[0], &rec.fields[1]), (&i(200), &s("hola")));

    let custom = call("http_response", &[i(204), s(""), m([(s("X-Test"), s("1"))])]);
    let Value::Record(rec) = custom else { panic!() };
    assert_eq!(rec.fields[0], i(204));

    assert!(error("http_json", &[i(99), i(1)]).starts_with("R001 "));
    assert!(error("http_text", &[i(600), s("x")]).starts_with("R001 "));
    assert!(error("http_json", &[i(200), Value::Bytes(Arc::new(vec![1]))]).starts_with("R004 "));

    let html = call("http_html", &[i(200), s("<h1>Hola</h1>")]);
    let Value::Record(rec) = html else { panic!() };
    assert_eq!((&rec.fields[0], &rec.fields[1]), (&i(200), &s("<h1>Hola</h1>")));
    let Value::Map(headers) = &rec.fields[2] else { panic!() };
    assert_eq!(headers.get(&Key(s("Content-Type"))), Some(&s("text/html; charset=utf-8")));

    let pre = call("http_response", &[i(200), s("ok"), m([(s("X-Custom"), s("v")), (s("access-control-allow-origin"), s("old"))])]);
    let cors = call("http_cors", &[pre, s("https://example.com")]);
    let Value::Record(rec) = cors else { panic!() };
    let Value::Map(headers) = &rec.fields[2] else { panic!() };
    assert_eq!(headers.get(&Key(s("X-Custom"))), Some(&s("v")));
    assert_eq!(headers.get(&Key(s("access-control-allow-origin"))), None);
    assert_eq!(headers.get(&Key(s("Access-Control-Allow-Origin"))), Some(&s("https://example.com")));
    assert_eq!(headers.get(&Key(s("Access-Control-Allow-Methods"))), Some(&s("GET, POST, PUT, PATCH, DELETE, OPTIONS")));
    assert_eq!(headers.get(&Key(s("Access-Control-Allow-Headers"))), Some(&s("Content-Type, Authorization")));

    assert_eq!(call("mime_type", &[s("public/index.html")]), s("text/html; charset=utf-8"));
    assert_eq!(call("mime_type", &[s("assets\\style.CSS")]), s("text/css; charset=utf-8"));
    assert_eq!(call("mime_type", &[s("app.js")]), s("text/javascript; charset=utf-8"));
    assert_eq!(call("mime_type", &[s("data.json")]), s("application/json"));
    assert_eq!(call("mime_type", &[s("logo.png")]), s("image/png"));
    assert_eq!(call("mime_type", &[s("icon.svg")]), s("image/svg+xml"));
    assert_eq!(call("mime_type", &[s("mod.wasm")]), s("application/wasm"));
    assert_eq!(call("mime_type", &[s("notes.txt")]), s("text/plain; charset=utf-8"));
    assert_eq!(call("mime_type", &[s("file.bin")]), s("application/octet-stream"));
    assert_eq!(call("mime_type", &[s("noext")]), s("application/octet-stream"));
    assert_eq!(call("mime_type", &[s("dir.with.dots/README")]), s("application/octet-stream"));
}

#[test]
fn a_model_is_read_from_the_text_of_an_obj_file() {
    let triangles = |text: &str| {
        let shape = crate::obj::read(text).unwrap();
        (shape.points, shape.materials)
    };
    let square = "\u{feff}# a square\r\nmtllib a.mtl\r\no square\r\nv 0 0 0\r\nv 1 0 0 1.0\r\nv 1 1 0\r\nv 0 1 0\r\nvt 0 0\r\nvn 0 0 1\r\nusemtl red paint\r\ns off\r\nf 1/1/1 2//1 3/1 4 # four\r\n";
    let (points, materials) = triangles(square);
    assert_eq!(points, [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]]);
    assert_eq!(materials.iter().map(|m| &**m).collect::<Vec<_>>(), ["red paint", "red paint"]);
    // Negative numbers count back from the last point before the face.
    let (points, materials) = triangles("v 9 9 9\nv 1 0 0\nv 0 1.5 0\nv 0 0 -2e0\nf -3 -2 -1\nv 5 5 5\n");
    assert_eq!(points, [[1.0, 0.0, 0.0], [0.0, 1.5, 0.0], [0.0, 0.0, -2.0]]);
    assert_eq!(&*materials[0], "");
    assert_eq!(triangles(""), (vec![], vec![]));

    let wrong = |text: &str| error("str.obj", &[s(text)]);
    assert_eq!(wrong("v 1 2"), "R004 OBJ line 1: a point has 3 numbers");
    assert_eq!(wrong("\nv 1 x 3"), "R004 OBJ line 2: \"x\" is no number");
    assert_eq!(wrong("v 1 nan 3"), "R004 OBJ line 1: \"nan\" is no number");
    assert_eq!(wrong("v 0 0 0\nf 1 1"), "R004 OBJ line 2: a face has 3 corners or more, and not 2");
    for number in ["0", "2", "-2", "ñ"] {
        let wants = format!("R004 OBJ line 2: there is no point \"{number}\" among the 1 before this face");
        assert_eq!(wrong(&format!("v 0 0 0\nf 1 1 {number}")), wants);
    }
    assert!(wrong("{\"a\": 1}").contains("is not read here"));
    assert_eq!(wrong("curv 0 1 2"), "R004 OBJ line 1: \"curv\" is not read here: only points, faces and materials");
    assert!(wrong(&"q".repeat(50)).contains("\"qqqqqqqqqqqqqqqqqqqq...\""));

    let Value::Record(model) = call("str.obj", &[s("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3")]) else { panic!("a record") };
    assert_eq!(model.name.as_deref(), Some("Obj"));
    assert_eq!(model.names.iter().map(|n| &**n).collect::<Vec<_>>(), ["points", "materials", "uvs"]);
}

#[test]
fn an_obj_file_says_where_in_a_picture_its_corners_lie() {
    let uvs = |text: &str| crate::obj::read(text).unwrap().uvs;
    let corners = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0 0.5\nvt 1 1\nvt 0.25\n";
    // Cut into triangles as the points are, and a second number that is not there is 0
    let all = uvs(&format!("{corners}f 1/1 2/2 3/3 4/4"));
    assert_eq!(all, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.0], [1.0, 1.0], [0.25, 0.0]]);
    assert_eq!(uvs(&format!("{corners}f -4/-4/1 -3/-3 -2/-2")), [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]);
    // One corner without a place: there is a place for each point, or for none
    assert_eq!(uvs(&format!("{corners}f 1/1 2/2 3/3\nf 1//1 3 4")), [[0.0; 2]; 0]);
    assert_eq!(uvs("v 0 0 0\nf 1 1 1"), [[0.0; 2]; 0]);

    let wrong = |text: &str| error("str.obj", &[s(text)]);
    assert_eq!(wrong("vt"), "R004 OBJ line 1: a place in a picture has 1 number or more");
    assert_eq!(wrong("vt 0 x"), "R004 OBJ line 1: \"x\" is no number");
    assert_eq!(wrong("vt inf"), "R004 OBJ line 1: \"inf\" is no number");
    for number in ["0", "2", "-2", "a"] {
        let wants = format!("R004 OBJ line 3: there is no place in a picture \"{number}\" among the 1 before this face");
        assert_eq!(wrong(&format!("v 0 0 0\nvt 0 0\nf 1/1 1/1 1/{number}")), wants);
    }
}
