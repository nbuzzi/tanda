//! The quick ways of reading and writing data give what the plain ways give.
use super::*;
use crate::scan;
use tanda_core::value::MAX_LEVELS;

/// Bytes with many of those that end a text of JSON or a field of CSV, and some that are part of longer characters.
fn bytes(random: &mut Random) -> Vec<u8> {
    const SOME: &[u8] = b"ab ,\"\\\n\r\t\x00\x1f\x20\x7f\x80\xc3\xb1\xef\xbb\xbf\xff";
    (0..random.next(40)).map(|_| SOME[random.next(SOME.len() as u64) as usize]).collect()
}

#[test]
fn the_next_byte_is_found_as_one_by_one() {
    let mut random = Random(11);
    for _ in 0..20_000 {
        let bytes = bytes(&mut random);
        for at in 0..bytes.len() + 2 {
            let plain = |ends: &dyn Fn(u8) -> bool| (at..bytes.len()).find(|i| ends(bytes[*i])).unwrap_or(bytes.len().max(at));
            let in_json = plain(&|b| b == b'"' || b == b'\\' || b < 0x20);
            assert_eq!(scan::in_json(&bytes, at), in_json, "{bytes:?} from {at}");
            assert_eq!(scan::in_csv(&bytes, at), plain(&|b| b == b',' || b == b'\n' || b == b'\r'), "{bytes:?} from {at}");
        }
    }
}

#[test]
fn short_numbers_are_read_as_long_ones() {
    let mut random = Random(12);
    let same = |text: &str| {
        assert_eq!(scan::int(text), crate::strings::parse_int(text), "{text:?}");
        let (quick, plain) = (scan::float(text), crate::strings::parse_float(text));
        assert_eq!(quick.map(f64::to_bits), plain.map(f64::to_bits), "{text:?}");
    };
    for text in [
        "",
        "-",
        "+",
        ".",
        "-.",
        "0",
        "-0",
        "-0.0",
        "0.0",
        "00",
        "007",
        "1.",
        ".5",
        "-.5",
        "+5",
        "+1.5",
        "1..2",
        "1.2.3",
        "1e5",
        "1E-3",
        "inf",
        "-inf",
        "NaN",
        "nan",
        " 1",
        "1 ",
        "\t-7\n",
        "1_000",
        "１２",
        "0x1f",
        "--1",
        "1-",
        "9223372036854775807",
        "-9223372036854775808",
        "9223372036854775808",
        "999999999999999999",
        "-999999999999999999",
        "1000000000000000000",
        "123456789012345",
        "1234567890123456",
        "0.123456789012345",
        "0.1234567890123456",
        "9007199254740993",
        "999999999999999.9",
        "99999999999999.99",
        "0.000000000000001",
        "4.35",
        "0.1",
        "0.3",
        "2.675",
        "1.005",
        "73.68",
        "225801.25",
        "1e22",
        "1e23",
        "179769313486231570000000000000000000000",
    ] {
        same(text);
    }
    for _ in 0..200_000 {
        // Digits with a point, a sign or something else at any place
        const PARTS: &[&str] = &["0", "1", "2", "5", "7", "9", "9", "0", "3", "8", ".", "-", "+", "e", " ", "00000", "99999"];
        let text: String = (0..1 + random.next(9)).map(|_| PARTS[random.next(PARTS.len() as u64) as usize]).collect();
        same(&text);
        // Decimal numbers of every length around the one where the quick way ends
        let (whole, part) =
            (random.next(u64::MAX) % 10u64.pow(random.next(19) as u32), random.next(u64::MAX) % 10u64.pow(random.next(19) as u32));
        let sign = ["", "-"][random.next(2) as usize];
        same(&format!("{sign}{whole}"));
        same(&format!("{sign}{whole}.{part:0width$}", width = 1 + random.next(18) as usize));
    }
}

#[test]
fn text_of_json_with_anything_at_any_place() {
    let mut random = Random(13);
    for round in 0..20_000 {
        let text: String = if round % 2 == 0 {
            random.text().repeat(1 + random.next(4) as usize)
        } else {
            // One byte that has to be written with `\` after plain text of every length
            let special = ['"', '\\', '\n', '\u{1}', '\u{1f}', 'ñ', ' '][random.next(7) as usize];
            format!("{}{special}{}", "a".repeat(random.next(20) as usize), "é".repeat(random.next(12) as usize))
        };
        let Value::Str(written) = call("to_json", &[s(&text)]) else { panic!() };
        assert_eq!(*written, serde_json::to_string(&text).unwrap());
        assert_eq!(call("str.json", &[Value::Str(written.clone())]), s(&text));
        // The same text as a key, and after other keys of every length
        let inside = format!("{{{}:1,{written}:[{written}]}}", serde_json::to_string(&"k".repeat(1 + random.next(9) as usize)).unwrap());
        let Value::Map(map) = call("str.json", &[s(&inside)]) else { panic!() };
        assert_eq!(map.get(&Key(s(&text))), Some(&l([s(&text)])), "{inside}");
    }
    // A control character as it is, at every place of a text, is refused at that place.
    for before in 0..40 {
        for bad in ["\n", "\u{0}", "\u{1f}", "\t"] {
            let text = format!("[\"{}{bad}{}\"]", "x".repeat(before), "y".repeat(before % 7));
            let e = call_as("str.json", &[s(&text)], &[]).unwrap_err();
            assert!(e.msg.starts_with(&format!("JSON 1:{}: a line break or other control character", before + 3)), "{before}: {}", e.msg);
        }
        let text = format!("[\"{}", "x".repeat(before));
        assert_eq!(call_as("str.json", &[s(&text)], &[]).unwrap_err().msg, "JSON 1:2: this text has no end");
    }
}

#[test]
fn numbers_of_json_stay_what_they_are() {
    let json = |text: &str| call_as("str.json", &[s(text)], &[]);
    assert_eq!(
        json("[1, 1.0, 1.25, -0, -0.0, 1e2, 1E2, 10, 0.5]").map(|v| text(&v)),
        Ok("[1,1.0,1.25,0,-0.0,100.0,100.0,10,0.5]".to_string())
    );
    let Ok(Value::List(items)) = json("[1, 1.0, -0.0, 123456789012345678, 0.1234567890123456789, 1e2, 12345678901234567890.0]") else {
        panic!()
    };
    assert!(matches!(items[0], Value::Int(1)) && matches!(items[3], Value::Int(123456789012345678)));
    for (item, bits) in [(1, 1.0f64), (2, -0.0), (4, 0.123_456_789_012_345_68), (5, 100.0), (6, 12345678901234567890.0)] {
        assert!(matches!(items[item], Value::Float(x) if x.to_bits() == bits.to_bits()), "{item}: {:?}", items[item]);
    }
    assert!(json("123456789012345678901").unwrap_err().msg.contains("does not fit in Int"));
    assert_eq!(read("json", "123456789012345678901", &Type::Float), Ok(f(123456789012345678901.0)));
    assert_eq!(read("json", "[7, -7, 0.5]", &ty("[Float]")), Ok(l([f(7.0), f(-7.0), f(0.5)])));
    let mut random = Random(14);
    for _ in 0..100_000 {
        let digits = |random: &mut Random, most: u64| -> String {
            (0..1 + random.next(most)).map(|_| char::from(b'0' + random.next(10) as u8)).collect()
        };
        let whole = digits(&mut random, 20).trim_start_matches('0').to_string();
        let mut number = format!("{}{}", ["", "-"][random.next(2) as usize], if whole.is_empty() { "0" } else { &whole });
        let is_whole = random.next(2) == 0;
        if !is_whole {
            number.push('.');
            number.push_str(&digits(&mut random, 18));
            if random.next(4) == 0 {
                number.push_str(&format!("e{}", random.next(40) as i64 - 20));
            }
        }
        match (json(&number), is_whole) {
            (Ok(Value::Int(x)), true) => assert_eq!(Ok(x), number.parse::<i64>(), "{number}"),
            (Err(e), true) => assert!(number.parse::<i64>().is_err() && e.msg.contains("does not fit in Int"), "{number}: {e}"),
            (Ok(Value::Float(x)), false) => assert_eq!(x.to_bits(), number.parse::<f64>().unwrap().to_bits(), "{number}"),
            (other, _) => panic!("{number}: {other:?}"),
        }
    }
}

/// An object of JSON as text, and what it is. `None` when a key is there twice.
fn object(random: &mut Random, keys: &[&str], depth: u32) -> (String, Option<Value>) {
    let space = |random: &mut Random| ["", "", "", " ", "\n", "\t ", "\r\n  "][random.next(7) as usize];
    let (mut out, mut pairs, mut twice) = (String::from("{"), vec![], false);
    for (n, key) in keys.iter().enumerate() {
        let (written, value) = match random.next(if depth == 0 { 5 } else { 7 }) {
            0 => ("null".to_string(), Value::Null),
            1 => (format!("{n}"), i(n as i64)),
            2 => ("0.5".to_string(), f(0.5)),
            3 => (serde_json::to_string(key).unwrap(), s(key)),
            4 => ("[1,[],{}]".to_string(), l([i(1), l([]), m([])])),
            5 => {
                // A list of objects that are alike, inside of this one
                let (texts, values) = objects(random, depth - 1);
                (format!("[{}]", texts.join(",")), values.map_or(Value::Null, l))
            }
            _ => {
                let (written, value) = object(random, &keys[..n], depth - 1);
                (written, value.unwrap_or(Value::Null))
            }
        };
        twice |= pairs.iter().any(|(k, _)| k == &s(key)) || (matches!(value, Value::Null) && written.len() > 4);
        out.push_str(&format!(
            "{}{}{}{}:{}{written}",
            if n > 0 { "," } else { "" },
            space(random),
            serde_json::to_string(key).unwrap(),
            space(random),
            space(random)
        ));
        pairs.push((s(key), value));
    }
    out.push_str(space(random));
    out.push('}');
    (out, (!twice).then(|| m(pairs)))
}

/// Objects with nearly the same keys, as most lists of data have them: the same ones, one less, one more, two that changed places, one
/// twice, and now and then other ones.
fn objects(random: &mut Random, depth: u32) -> (Vec<String>, Option<Vec<Value>>) {
    const KEYS: &[&str] = &[
        "id",
        "name",
        "a",
        "b",
        "",
        "ñandú",
        "with \"quotes\"",
        "back\\slash",
        "line\nbreak",
        "a key that is longer than thirty-two bytes",
        "thirteen_long",
        "fourteen_longs",
    ];
    let pick = |random: &mut Random| KEYS[random.next(KEYS.len() as u64) as usize];
    let mut keys: Vec<&str> = vec![];
    for _ in 0..random.next(8) {
        let key = pick(random);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let (mut texts, mut values) = (vec![], Some(vec![]));
    for _ in 0..random.next(9) {
        let mut these = keys.clone();
        let place = |random: &mut Random, len: usize| random.next(len as u64 + 1) as usize;
        match random.next(16) {
            0 if !these.is_empty() => drop(these.remove(place(random, these.len() - 1))),
            1 => these.insert(place(random, these.len()), pick(random)),
            2 if these.len() > 1 => {
                let other = place(random, these.len() - 1);
                these.swap(0, other);
            }
            3 if !these.is_empty() => these.push(these[place(random, these.len() - 1)]),
            4 => these.truncate(place(random, these.len())),
            5 => keys = these.clone(),
            6 => these = vec![pick(random), pick(random)],
            _ => {}
        }
        let (written, value) = object(random, &these, depth);
        texts.push(written);
        match (&mut values, value) {
            (Some(values), Some(value)) => values.push(value),
            _ => values = None,
        }
    }
    (texts, values)
}

/// The order of the keys too, which `==` does not look at.
fn same_data(found: &Value, expected: &Value, context: &str) {
    assert_eq!(found, expected, "{context}");
    assert_eq!(expected, found, "{context}");
    assert_eq!(call("to_json", &[found.clone()]), call("to_json", &[expected.clone()]), "{context}");
}

#[test]
fn objects_that_are_alike_and_that_are_not() {
    let mut random = Random(15);
    let (mut good, mut refused) = (0, 0);
    for _ in 0..4000 {
        let (texts, values) = objects(&mut random, 2);
        let whole = format!("[{}]", texts.join(","));
        let lines = texts.iter().map(|t| t.replace(['\n', '\r'], " ")).collect::<Vec<_>>().join("\n");
        let untyped = [("str.json", &whole), ("str.jsonl", &lines)].map(|(name, text)| (text, call_as(name, &[s(text)], &[])));
        let typed = read("json", &whole, &ty("[{Str: Json}]"));
        for (text, found) in untyped.into_iter().chain([(&whole, typed)]) {
            match (&values, found) {
                (Some(values), Ok(found)) => same_data(&found, &l(values.clone()), text),
                (None, Err(e)) => assert!(e.msg.contains("is there twice"), "{e}\n{text}"),
                (expected, found) => panic!("{expected:?}\n{found:?}\n{text}"),
            }
        }
        good += usize::from(values.is_some());
        refused += usize::from(values.is_none());
    }
    assert!(good > 1300 && refused > 400, "{good} {refused}");
}

#[test]
fn objects_keep_what_one_key_at_a_time_gives() {
    // Every key is found, also one that the object before had at another place or not at all.
    let text = r#"[{"a":1,"b":2,"c":3},{"a":4,"b":5,"c":6},{"a":7,"b":8,"c":9},{"c":1,"a":2},{"a":1,"b":2,"c":3,"d":4},{"b":1}]"#;
    let Value::List(items) = call("str.json", &[s(text)]) else { panic!() };
    let keys = |v: &Value| -> String {
        let Value::Map(map) = v else { panic!() };
        map.keys().map(|k| crate::text(&k.0)).collect()
    };
    assert_eq!(items.iter().map(keys).collect::<Vec<_>>(), ["abc", "abc", "abc", "ca", "abcd", "b"]);
    for item in items.iter() {
        let Value::Map(map) = item else { panic!() };
        for (place, key) in keys(item).chars().enumerate() {
            assert_eq!(map.get_index_of(&Key(s(&key.to_string()))), Some(place));
        }
        assert_eq!(map.get(&Key(s("x"))), None);
    }
    // The keys of all objects are one text, and the room for more keys is what a map has that grew by itself.
    let (Value::Map(first), Value::Map(third)) = (&items[0], &items[2]) else { panic!() };
    let (Value::Str(a), Value::Str(b)) = (&first.get_index(0).unwrap().0 .0, &third.get_index(0).unwrap().0 .0) else { panic!() };
    assert!(Arc::ptr_eq(a, b));
    let grown: tanda_core::value::Map = (0..3).map(|n| (Key(i(n)), Value::Null)).collect();
    assert_eq!((first.capacity(), third.capacity()), (grown.capacity(), grown.capacity()));
    // What is wrong is said for the first thing that is wrong, as before.
    for (text, expected) in [
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"a":2}]"#, r#"[2]: the key "a" is there twice"#),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"b":2,"a":3}]"#, r#"[2]: the key "a" is there twice"#),
        (r#"[{"a":1,"b":2},{"b":1,"b":2}]"#, r#"[1]: the key "b" is there twice"#),
        (r#"[{"a":1,"b":2},{"a":1,"a":2,"b":]"#, r#"[1]: the key "a" is there twice"#),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"b" 2}]"#, "JSON 1:41: expected :, found \"2\""),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"b":}]"#, "JSON 1:41: expected a value, found \"}\""),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"b":2,}]"#, "JSON 1:43: a comma before the end"),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1 "b":2}]"#, "JSON 1:37: expected , or }, found \"\\\"\""),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,b:2}]"#, "JSON 1:37: expected a name in double quotes, found \"b\""),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"b"#, "JSON 1:37: this text has no end"),
        (r#"[{"a":1,"b":2},{"a":1,"b":2},{"a":1,"bc":2,"b":[}]"#, "JSON 1:49: expected a value, found \"}\""),
        (r#"[{"a":{"x":1}},{"a":{"x":1}},{"a":{"x":1,"x":2}}]"#, r#"[2].a: the key "x" is there twice"#),
        (r#"[{"a":{"x":1}},{"a":{"x":1}},{"a":{"x":true}}]"#, "[2].a.x: expected Int, found true"),
    ] {
        let ty = if expected.contains("Int") { ty("[{Str: {Str: Int}}]") } else { Type::Json };
        assert_eq!(read("json", text, &ty).unwrap_err().msg, expected, "{text}");
    }
    // Nested as deep as it may be, with the same keys at every depth
    let deep = |levels: usize| format!("{}1{}", "{\"a\":[".repeat(levels), "]}".repeat(levels));
    assert!(call_as("str.json", &[s(&deep(MAX_LEVELS / 2))], &[]).is_ok());
    assert_eq!(call_as("str.json", &[s(&deep(MAX_LEVELS / 2 + 1))], &[]).unwrap_err().code, "R004");
}

#[test]
fn lists_of_json_of_every_length() {
    // Each list gets room from the one before it at its depth, which may have been longer, shorter or empty.
    let mut random = Random(16);
    for _ in 0..2000 {
        let lengths: Vec<usize> = (0..random.next(8)).map(|_| [0, 1, 2, 3, 4, 5, 9, 33, 64, 65, 200][random.next(11) as usize]).collect();
        let lists: Vec<Value> = lengths.iter().map(|n| l((0..*n as i64).map(i))).collect();
        let Value::Str(text) = call("to_json", &[l(lists.clone())]) else { panic!() };
        let found = call("str.json", &[Value::Str(text)]);
        assert_eq!(found, l(lists));
        let Value::List(found) = found else { panic!() };
        for (list, n) in found.iter().zip(&lengths) {
            let Value::List(list) = list else { panic!() };
            assert!(list.capacity() <= (2 * n + 4).max(n.next_power_of_two()), "{} for {n}", list.capacity());
        }
    }
}

#[test]
fn records_of_json_with_other_names() {
    let rows = Type::List(Box::new(row()));
    // Names that the type does not have, in each record and in records inside of records
    let inner = shape(None, &[("in", row()), ("n", Type::Int)]);
    let text =
        r#"[{"x":1,"in":{"y":[1],"name":"a","z":{},"size":1},"w":null,"n":2},{"in":{"name":"b","size":2,"note":"n","q":0},"n":3,"x":0}]"#;
    let found = read("json", text, &Type::List(Box::new(inner.clone()))).unwrap();
    let expected = l([
        record(&inner, vec![record(&row(), vec![s("a"), i(1), Value::None]), i(2)]),
        record(&inner, vec![record(&row(), vec![s("b"), i(2), some(s("n"))]), i(3)]),
    ]);
    assert_eq!(found, expected);
    for (text, expected) in [
        (r#"[{"name":"a","size":1,"x":1},{"name":"a","x":1,"y":2,"x":3,"size":1}]"#, r#"[1]: the key "x" is there twice"#),
        (r#"[{"name":"a","x":1,"y":1},{"name":"a","y":1}]"#, r#"[0]: no field "size" in {name, x, y}"#),
        (r#"[{"name":"a","size":1,"x":1},{"name":"a","y":1}]"#, r#"[1]: no field "size" in {name, y}"#),
    ] {
        assert_eq!(read("json", text, &rows).unwrap_err().msg, expected, "{text}");
    }
    let nested = r#"{"in":{"name":"a","p":1,"q":2},"r":3}"#;
    assert_eq!(read("json", nested, &inner).unwrap_err().msg, r#"in: no field "size" in {name, p, q}"#);
    let outer = r#"{"in":{"name":"a","size":1,"p":1},"r":3}"#;
    assert_eq!(read("json", outer, &inner).unwrap_err().msg, r#"no field "n" in {in, r}"#);
}

/// The same CSV with every field in quotes, which is read field by field.
fn in_quotes(text: &str) -> String {
    let lines = text.split_inclusive(['\n', '\r']).map(|line| {
        let (fields, end) = line.split_at(line.trim_end_matches(['\n', '\r']).len());
        let quoted: Vec<String> = fields.split(',').map(|field| format!("\"{field}\"")).collect();
        if fields.is_empty() {
            end.to_string()
        } else {
            quoted.join(",") + end
        }
    });
    lines.collect()
}

#[test]
fn plain_rows_of_csv_are_read_as_rows_in_quotes() {
    let colors = Arc::new(EnumType {
        name: Arc::from("Color"),
        args: vec![],
        interface: false,
        variants: vec![(Arc::from("Red"), vec![]), (Arc::from("Blue"), vec![])],
    });
    let kinds = [Type::Str, Type::Int, Type::Float, Type::Bool, ty("Option<Int>"), ty("Option<Str>"), Type::Enum(colors), Type::Json];
    const CELLS: &[&str] = &[
        "",
        "1",
        "-7",
        "007",
        "1.5",
        "-0.0",
        "0.1",
        "12kb",
        " 5",
        "5 ",
        "+3",
        "1e3",
        "inf",
        "NaN",
        "true",
        "False",
        "TRUE",
        "yes",
        "Red",
        "Blue",
        "red",
        "north",
        "south",
        "ñandú",
        "9223372036854775807",
        "9223372036854775808",
        "123456789012345.5",
        "1.",
        ".5",
        "a b",
        "'",
        "x;y",
    ];
    let mut random = Random(17);
    let (mut good, mut refused) = (0, 0);
    for _ in 0..10_000 {
        let names = ["a", "b", "c", "d", "e"];
        let columns = 1 + random.next(5) as usize;
        let mut fields: Vec<(&str, Type)> = vec![];
        for name in &names[..columns] {
            // The type has not every column, and now and then one that the text does not have.
            if random.next(4) > 0 {
                fields.push((name, kinds[random.next(kinds.len() as u64) as usize].clone()));
            }
        }
        if random.next(20) == 0 {
            fields.push(("z", kinds[random.next(kinds.len() as u64) as usize].clone()));
        }
        let ty = shape(Some("Line"), &fields);
        let end = ["\n", "\r\n", "\r"][random.next(3) as usize];
        let mut text = names[..columns].join(",") + end;
        for _ in 0..random.next(6) {
            // Now and then a field too few or too many, an empty line, or a last line without its end
            let count = match random.next(30) {
                0 => columns - 1,
                1 => columns + 1,
                _ => columns,
            };
            let cells: Vec<&str> = (0..count).map(|_| CELLS[random.next(CELLS.len() as u64) as usize]).collect();
            text.push_str(&cells.join(","));
            text.push_str([end, end, end, "\n\n", "\r\n\r\n", ""][random.next(6) as usize]);
        }
        for ty in [&ty, &super::ty("{Str: Str}"), &super::ty("{Str: Option<Float>}")] {
            let (plain, quoted) = (read("csv", &text, ty), read("csv", &in_quotes(&text), ty));
            match (&plain, &quoted) {
                // Not a number is not equal to itself, and is shown the same.
                (Ok(a), Ok(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "{text:?}"),
                (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string(), "{text:?}"),
                _ => panic!("{text:?} as {ty}: {plain:?} {quoted:?}"),
            }
            good += usize::from(plain.is_ok());
            refused += usize::from(plain.is_err());
        }
    }
    assert!(good > 5000 && refused > 5000, "{good} {refused}");
}

#[test]
fn csv_shares_the_texts_of_a_column() {
    let sale = shape(Some("Sale"), &[("region", Type::Str), ("id", Type::Str), ("units", Type::Int)]);
    let rows: Vec<String> = (0..2000).map(|n| format!("id-{n},{},{}", ["north", "south", "", "ñ"][n % 4], n % 7)).collect();
    let text = format!("id,region,units\n{}\n", rows.join("\n"));
    let expected = (0..2000).map(|n| record(&sale, vec![s(["north", "south", "", "ñ"][n % 4]), s(&format!("id-{n}")), i(n as i64 % 7)]));
    let found = read("csv", &text, &sale).unwrap();
    assert_eq!(found, l(expected));
    let Value::List(found) = found else { panic!() };
    let region = |n: usize| -> Arc<str> {
        let Value::Record(r) = &found[n] else { panic!() };
        let Value::Str(text) = &r.fields[0] else { panic!() };
        text.clone()
    };
    assert!(Arc::ptr_eq(&region(0), &region(1996)) && Arc::ptr_eq(&region(3), &region(7)) && !Arc::ptr_eq(&region(0), &region(1)));
    // Without a type the rows are maps with the columns in the order of the header, and long texts are read as any other.
    let long = "x".repeat(40);
    let text = format!("b,a\n1,{long}\n\"2\",{long}\n3,\n");
    let pair = |b: &str, a: &str| m([(s("b"), s(b)), (s("a"), s(a))]);
    same_data(&call("str.csv", &[s(&text)]), &l([pair("1", &long), pair("2", &long), pair("3", "")]), &text);
    let Value::List(rows) = call("str.csv", &[s(&text)]) else { panic!() };
    let Value::Map(map) = &rows[1] else { panic!() };
    assert_eq!((map.get_index_of(&Key(s("b"))), map.get_index_of(&Key(s("a"))), map.get(&Key(s("c")))), (Some(0), Some(1), None));
    assert_eq!(map.capacity(), 2, "a row has room for its columns and no more");
}

#[test]
fn csv_is_written_as_before() {
    let colors =
        Arc::new(EnumType { name: Arc::from("Color"), args: vec![], interface: false, variants: vec![(Arc::from("Red, dark"), vec![])] });
    let cells = [
        (i(0), "0"),
        (i(-1), "-1"),
        (i(i64::MIN), "-9223372036854775808"),
        (i(i64::MAX), "9223372036854775807"),
        (Value::Bool(true), "true"),
        (Value::Bool(false), "false"),
        (f(-0.0), "-0.0"),
        (f(1e16), "1e+16"),
        (Value::None, ""),
        (some(i(5)), "5"),
        (Value::Null, ""),
        (s("plain ñ"), "plain ñ"),
        (s("a,b"), "\"a,b\""),
        (s("\""), "\"\"\"\""),
        (s("say \"hi\" twice \"\""), "\"say \"\"hi\"\" twice \"\"\"\"\""),
        (s("two\nlines"), "\"two\nlines\""),
        (s("\r"), "\"\r\""),
        (s("\u{feff}mark"), "\"\u{feff}mark\""),
        (s("ï is not the mark"), "ï is not the mark"),
        (variant(&colors, 0, vec![]), "\"Red, dark\""),
    ];
    for (value, written) in cells {
        let rows = l([m([(s("a"), value.clone()), (s("b"), i(1))])]);
        assert_eq!(call("list.csv", &[rows]), s(&format!("a,b\n{written},1\n")), "{value:?}");
    }
    let mut random = Random(18);
    for _ in 0..5000 {
        let text = random.text();
        let Value::Str(written) = call("list.csv", &[l([m([(s("a"), s(&text)), (s("b"), s("x"))])])]) else { panic!() };
        let quotes = text.contains([',', '"', '\n', '\r', '\u{feff}']);
        let expected = if quotes { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.clone() };
        assert_eq!(*written, format!("a,b\n{expected},x\n"));
    }
}

#[test]
fn objects_whose_keys_keep_changing() {
    // 300 objects with keys of their own, which are soon read without a look at the one before, and then 400 that are alike.
    let keys =
        |n: usize| if n < 300 { [format!("k{n}"), "id".to_string(), format!("u{n}")] } else { ["same", "id", "z"].map(String::from) };
    let object = |n: usize| {
        let [a, b, c] = keys(n);
        (
            format!("{{\"{a}\":{n},\"{b}\":\"{n}\",\"{c}\":null}}"),
            m([(s(&a), i(n as i64)), (s(&b), s(&n.to_string())), (s(&c), Value::Null)]),
        )
    };
    let (texts, values): (Vec<String>, Vec<Value>) = (0..700).map(object).unzip();
    for (name, text) in [("str.json", format!("[{}]", texts.join(","))), ("str.jsonl", texts.join("\n"))] {
        let found = call(name, &[s(&text)]);
        same_data(&found, &l(values.clone()), name);
        let Value::List(found) = found else { panic!() };
        for (n, item) in found.iter().enumerate() {
            let Value::Map(map) = item else { panic!() };
            assert_eq!(keys(n).map(|key| map.get_index_of(&Key(s(&key)))), [Some(0), Some(1), Some(2)], "{n}");
        }
    }
    // A key twice is found at every place of such a text.
    for twice in [0, 5, 100, 290, 299, 300, 301, 310, 600, 699] {
        let mut texts = texts.clone();
        let key = keys(twice)[twice % 3].clone();
        texts[twice] = format!("{},\"{key}\":1}}", texts[twice].trim_end_matches('}'));
        let e = call_as("str.json", &[s(&format!("[{}]", texts.join(",")))], &[]).unwrap_err();
        assert_eq!(e.msg, format!("[{twice}]: the key \"{key}\" is there twice"));
    }
}

#[test]
fn a_key_is_found_again_only_as_what_it_is() {
    let found = |name: &str, data: &str| call_as(name, &[s(data)], &[]).map(|v| text(&v)).map_err(|e| e.msg);
    let (good, bad) = (|text: &str| Ok(text.to_string()), |text: &str| Err(text.to_string()));
    let control = "a line break or other control character inside a text has to be written with \\";
    // A key that the object before had is looked for as its bytes between quotes, which is right only for a key that is written as it
    // is: after a key with `\"`, `\\` or `\t`, the same bytes without the `\` are something else. Each text is read as it is, and with
    // one object per line.
    for (data, whole, lines) in [
        (r#"[{"q\"x":1},{"q\"x":2},{"q"x":3}]"#, bad(r#"JSON 1:28: expected :, found "x""#), bad(r#"JSON 3:5: expected :, found "x""#)),
        (
            r#"[{"a\\b":1},{"a\\b":2},{"a\b":3}]"#,
            good(r#"[{"a\\b":1},{"a\\b":2},{"a\b":3}]"#),
            good(r#"[{"a\\b":1},{"a\\b":2},{"a\b":3}]"#),
        ),
        ("[{\"a\\tb\":1},{\"a\\tb\":2},{\"a\tb\":3}]", bad(&format!("JSON 1:27: {control}")), bad(&format!("JSON 3:4: {control}"))),
        // A key with a `\` that it does not need is the key without it.
        (
            r#"[{"\u0061b":1},{"ab":2},{"a\u0062":3},{"ab":4},{"a\/b":5},{"a/b":6},{"a\/b":7}]"#,
            good(r#"[{"ab":1},{"ab":2},{"ab":3},{"ab":4},{"a/b":5},{"a/b":6},{"a/b":7}]"#),
            good(r#"[{"ab":1},{"ab":2},{"ab":3},{"ab":4},{"a/b":5},{"a/b":6},{"a/b":7}]"#),
        ),
        // After an object with the keys in another order, the keys that are remembered are those of two objects, and one of them is
        // there twice. The next object is not compared with them as if they were the keys of one.
        (
            r#"[{"a":1,"b":2},{"b":1,"a":2},{"b":1,"b":2}]"#,
            bad(r#"[2]: the key "b" is there twice"#),
            bad(r#"[2]: the key "b" is there twice (line 3)"#),
        ),
        (
            r#"[{"a":1,"b":2,"c":3},{"c":1,"a":2,"b":3},{"c":1,"b":2,"c":3}]"#,
            bad(r#"[2]: the key "c" is there twice"#),
            bad(r#"[2]: the key "c" is there twice (line 3)"#),
        ),
        (
            r#"[{"a":1,"b":2},{"b":1,"a":2},{"b":1,"a":2},{"b":1,"a":2,"b":3}]"#,
            bad(r#"[3]: the key "b" is there twice"#),
            bad(r#"[3]: the key "b" is there twice (line 4)"#),
        ),
    ] {
        assert_eq!(found("str.json", data), whole, "{data}");
        let one_per_line = data[1..data.len() - 1].replace("},{", "}\n{");
        assert_eq!(found("str.jsonl", &one_per_line), lines, "{one_per_line}");
    }
}
