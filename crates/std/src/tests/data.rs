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
