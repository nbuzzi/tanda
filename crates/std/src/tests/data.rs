//! The quick ways of reading and writing data give what the plain ways give.
use super::*;
use crate::scan;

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
