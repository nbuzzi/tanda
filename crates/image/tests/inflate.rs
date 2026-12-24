//! Inflate and the wrapper of zlib, against streams that the real zlib made. `tests/vectors.py make` wrote them into
//! `tests/data/flate/`: every level and every strategy of zlib, for text, zeros, runs and random bytes.
mod common;
use common::{hex, lines, BitWriter};
use std::collections::HashMap;
use tanda_image::flate::{adler32, adler32_more, crc32, crc32_more, inflate, inflate_part, zlib};
use tanda_image::Error;

fn inputs() -> HashMap<String, Vec<u8>> {
    lines("flate/inputs.txt").iter().map(|line| line.split_once(' ').unwrap()).map(|(name, data)| (name.to_string(), hex(data))).collect()
}

#[test]
fn unpacks_what_zlib_packed() {
    let inputs = inputs();
    let mut count = 0;
    for line in lines("flate/manifest.txt") {
        let [kind, name, input, stream] = line.split(' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let (plain, stream) = (&inputs[input], hex(stream));
        let limit = plain.len();
        match kind {
            "zlib" => {
                assert_eq!(zlib::decode(&stream, limit).as_ref(), Ok(plain), "{name}");
                if limit > 0 {
                    assert!(matches!(zlib::decode(&stream, limit - 1), Err(Error::Limit(_))), "{name}");
                }
                // The same data without its wrapper is a deflate stream, and its length is found
                assert_eq!(inflate_part(&stream[2..], limit), Ok((plain.clone(), stream.len() - 6)), "{name}");
            }
            "raw" => {
                assert_eq!(inflate(&stream, limit).as_ref(), Ok(plain), "{name}");
                if limit > 0 {
                    assert!(matches!(inflate(&stream, limit - 1), Err(Error::Limit(_))), "{name}");
                }
                let mut longer = stream.clone();
                longer.push(0);
                assert_eq!(inflate(&longer, limit), Err(Error::Broken("1 bytes follow the end of the deflate data".into())), "{name}");
            }
            "dictionary" => assert!(matches!(zlib::decode(&stream, limit), Err(Error::Unsupported(text)) if text.contains("dictionary"))),
            _ => panic!("{line}"),
        }
        // Cut off anywhere, it is refused and nothing more
        for end in 0..stream.len() {
            let cut = if kind == "raw" { inflate(&stream[..end], limit) } else { zlib::decode(&stream[..end], limit) };
            assert!(matches!(cut, Err(Error::Broken(_) | Error::Unsupported(_))), "{name} cut at {end}: {cut:?}");
        }
        count += 1;
    }
    assert!(count > 300);
}

#[test]
fn checksums() {
    assert_eq!(adler32(b""), 1);
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    let long: Vec<u8> = (0..100_000u32).map(|i| ((i * 31) >> 3) as u8).collect();
    for cut in [0, 1, 5551, 5552, 5553, 99_999, 100_000] {
        assert_eq!(adler32_more(adler32(&long[..cut]), &long[cut..]), adler32(&long));
        assert_eq!(crc32_more(crc32(&long[..cut]), &long[cut..]), crc32(&long));
    }
    // The worst case for the sums of Adler-32: they may not run over
    assert_eq!(adler32(&vec![255; 1 << 20]), adler_slow(&vec![255; 1 << 20]));
}

fn adler_slow(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u64, 0u64);
    for byte in data {
        a = (a + u64::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16 | a) as u32
}

fn message(result: Result<Vec<u8>, Error>) -> String {
    match result {
        Err(Error::Broken(text)) => text,
        other => panic!("{other:?}"),
    }
}

/// The start of a block with fixed codes that is the last one.
fn fixed() -> BitWriter {
    let mut w = BitWriter::default();
    w.number(1, 1).number(1, 2);
    w
}

#[test]
fn a_copy_may_reach_back_a_whole_window() {
    // zlib never looks back the full 32768 bytes, so this stream is made by hand: a stored block, then one copy of 258 bytes
    let plain: Vec<u8> = (0..32_768u32).map(|i| (i * 31 + (i >> 7)) as u8).collect();
    let mut w = BitWriter::default();
    w.number(0, 1).number(0, 2).bytes(&[0x00, 0x80, 0xFF, 0x7F]).bytes(&plain);
    w.number(1, 1).number(1, 2).code(0b1100_0101, 8).code(29, 5).number(8191, 13).code(0, 7);
    let mut want = plain.clone();
    want.extend_from_slice(&plain[..258]);
    assert_eq!(inflate(&w.out, 40_000), Ok(want));
    // One byte further back than there is
    let mut w = BitWriter::default();
    w.number(0, 1).number(0, 2).bytes(&[0xFF, 0x7F, 0x00, 0x80]).bytes(&plain[1..]);
    w.number(1, 1).number(1, 2).code(0b1100_0101, 8).code(29, 5).number(8191, 13).code(0, 7);
    assert_eq!(message(inflate(&w.out, 40_000)), "the deflate data refers back 32768 bytes, and only 32767 are there");
}

#[test]
fn a_copy_may_overlap_itself() {
    // "ab", then 9 bytes from 2 back
    let mut w = fixed();
    w.code(0x30 + 97, 8).code(0x30 + 98, 8).code(7, 7).code(1, 5).code(0, 7);
    assert_eq!(inflate(&w.out, 11), Ok(b"abababababa".to_vec()));
    assert!(matches!(inflate(&w.out, 10), Err(Error::Limit(text)) if text == "the data is longer than 10 bytes when it is unpacked"));
}

#[test]
fn bad_streams_are_refused() {
    let w = |build: &dyn Fn(&mut BitWriter)| {
        let mut w = BitWriter::default();
        build(&mut w);
        message(inflate(&w.out, 1000))
    };
    assert_eq!(message(inflate(&[], 10)), "the deflate data ends too early");
    assert_eq!(
        w(&|w| {
            w.number(1, 1).number(3, 2);
        }),
        "the deflate data has a block of type 3, which does not exist"
    );
    // Stored: lengths that do not agree, and fewer bytes than promised
    assert!(w(&|w| {
        w.number(1, 1).number(0, 2).bytes(&[1, 0, 1, 0, 65]);
    })
    .contains("two lengths do not agree"));
    assert_eq!(
        w(&|w| {
            w.number(1, 1).number(0, 2).bytes(&[2, 0, 0xFD, 0xFF, 65]);
        }),
        "the deflate data ends too early"
    );
    assert_eq!(
        w(&|w| {
            w.number(1, 1).number(0, 2).bytes(&[2, 0]);
        }),
        "the deflate data ends too early"
    );
    // Fixed codes: a copy with nothing before it, the two lengths and the two distances that have codes and no meaning
    assert!(w(&|w| {
        w.number(1, 1).number(1, 2).code(1, 7).code(0, 5);
    })
    .contains("refers back 1 bytes, and only 0 are there"));
    for length in [0b1100_0110, 0b1100_0111] {
        assert!(w(&|w| {
            w.number(1, 1).number(1, 2).code(length, 8);
        })
        .contains("a code that its block does not have"));
    }
    for distance in [30, 31] {
        let text = w(&|w| {
            w.number(1, 1).number(1, 2).code(0x30, 8).code(1, 7).code(distance, 5).number(0, 16);
        });
        assert!(text.contains("a code that its block does not have"), "{text}");
    }
    // No end of the block
    assert_eq!(
        w(&|w| {
            w.number(1, 1).number(1, 2).code(0x30, 8);
        }),
        "the deflate data ends too early"
    );
    // Codes of the block itself: too many of them
    assert!(w(&|w| {
        w.number(1, 1).number(2, 2).number(30, 5).number(0, 5).number(0, 4).number(0, 12);
    })
    .contains("287 codes"));
    assert!(w(&|w| {
        w.number(1, 1).number(2, 2).number(0, 5).number(30, 5).number(0, 4).number(0, 12);
    })
    .contains("31 for distances"));
    // The code for code lengths: none at all, too many, and with a gap
    let head = |w: &mut BitWriter, first: &[u32]| {
        w.number(1, 1).number(2, 2).number(0, 5).number(0, 5).number(first.len() as u32 - 4, 4);
        for length in first {
            w.number(*length, 3);
        }
    };
    let not_a_code = "the deflate data has a block whose code lengths are not a Huffman code";
    assert_eq!(w(&|w| head(w, &[0, 0, 0, 0])), not_a_code);
    assert_eq!(w(&|w| head(w, &[1, 1, 1, 0])), not_a_code);
    assert_eq!(w(&|w| head(w, &[1, 0, 0, 0])), not_a_code);
    // In the order 16, 17, 18, 0: a length of 0 is the code 0, and 16, which repeats, is the code 1. Nothing is before it
    assert!(w(&|w| {
        head(w, &[1, 0, 0, 1]);
        w.code(1, 1).number(0, 2);
    })
    .contains("none is before it"));
    // A length of 1 is the code 0, and 18, many zeros, is the code 1. 138 zeros twice is more than the 258 lengths of this block
    let with_18 = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    assert!(w(&|w| {
        head(w, &with_18);
        w.code(1, 1).number(127, 7).code(1, 1).number(127, 7);
    })
    .contains("more code lengths"));
    // All 258 lengths are 0: there is no code for the end
    assert!(w(&|w| {
        head(w, &with_18);
        w.code(1, 1).number(127, 7).code(1, 1).number(120 - 11, 7);
    })
    .contains("no code for its end"));
    // Lengths of 1 for four symbols are more codes than one bit has
    assert_eq!(
        w(&|w| {
            head(w, &with_18);
            w.code(0, 1).code(0, 1).code(0, 1).code(1, 1).number(127, 7).code(1, 1).number(253 - 138 - 11, 7).code(0, 1).code(0, 1);
        }),
        not_a_code
    );
}

#[test]
fn a_block_with_one_code_of_its_own() {
    // zlib takes a block whose only code is the one for the end, with one bit, and so does this. 256 zeros, then a length of 1 for
    // the end, and a length of 1 for the only distance
    let block = |last: u32| {
        let mut w = BitWriter::default();
        w.number(1, 1).number(2, 2).number(0, 5).number(0, 5).number(14, 4);
        for length in [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1] {
            w.number(length, 3);
        }
        w.code(1, 1).number(127, 7).code(1, 1).number(256 - 138 - 11, 7).code(0, 1).code(0, 1);
        w.code(last, 1).number(0, 16);
        w.out
    };
    assert_eq!(inflate_part(&block(0), 10), Ok((vec![], 12)));
    // The other code of one bit means nothing
    assert_eq!(message(inflate(&block(1), 10)), "the deflate data uses a code that its block does not have");
}

#[test]
fn zlib_headers() {
    let good = hex("789c030000000001");
    assert_eq!(zlib::decode(&good, 0), Ok(vec![]));
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut data = good.clone();
        change(&mut data);
        message(zlib::decode(&data, 10))
    };
    assert_eq!(message(zlib::decode(&[], 10)), "the zlib data is too short to have a header");
    assert_eq!(message(zlib::decode(&[0x78], 10)), "the zlib data is too short to have a header");
    assert_eq!(with(&|d| d[1] = 0x9d), "the zlib data has a header whose check does not agree");
    assert_eq!(with(&|d| d[..2].copy_from_slice(&[0x77, 0x09])), "the zlib data has the compression method 7, and only 8 exists");
    assert_eq!(with(&|d| d[..2].copy_from_slice(&[0x88, 0x1c])), "the zlib data has a window of 2^16 bytes, and at most 2^15 are possible");
    assert_eq!(with(&|d| d[7] = 2), "the zlib data has a wrong Adler-32 checksum: it is damaged");
    assert_eq!(with(&|d| d.truncate(7)), "the zlib data ends too early: its checksum is missing");
    assert_eq!(with(&|d| d.truncate(4)), "the zlib data ends too early: its checksum is missing");
    assert_eq!(with(&|d| d.push(0)), "1 bytes follow the end of the zlib data");
    // A window of 256 bytes in the header is good
    assert_eq!(zlib::decode(&hex("081d030000000001"), 0), Ok(vec![]));
}

#[test]
fn a_small_stream_cannot_ask_for_much() {
    // 10 million zeros in less than 10,000 bytes: the IDAT of tests/data/png/bomb.png
    let file = common::bytes("png/bomb.png");
    let stream = &file[8 + 25 + 8..file.len() - 12 - 4];
    assert!(stream.len() < 10_000);
    assert_eq!(zlib::decode(stream, 4096), Err(Error::Limit("the data is longer than 4096 bytes when it is unpacked".into())));
    assert_eq!(zlib::decode(stream, 10_000_000).map(|out| out.len()), Ok(10_000_000));
}
