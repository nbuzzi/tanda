//! Reading PNG, against files that `tests/vectors.py make` wrote into `tests/data/png/`. That script packs them by hand and
//! compresses with the real zlib, and it writes beside them the pixels that a reader has to give, which it works out from its own
//! numbers and not by reading the file. So nothing of this crate made what this crate is measured with.
mod common;
use common::{bytes, hex, lines, text};
use tanda_image::{png, Error, Limits, Picture, MAX_FILE_BYTES, MAX_PIXELS, MAX_SIDE};

/// The width, the height and the RGBA of a file of expected pixels.
fn pixels(name: &str) -> Picture {
    let all = text(&format!("png/{name}.txt"));
    let (size, data) = all.split_once('\n').unwrap();
    let (width, height) = size.split_once(' ').unwrap();
    Picture::new(width.parse().unwrap(), height.parse().unwrap(), hex(data)).unwrap()
}

#[test]
fn reads_every_kind_of_png() {
    let mut count = 0;
    for line in lines("png/manifest.txt") {
        let Some(rest) = line.strip_prefix("ok ") else { continue };
        let (file, expected) = rest.split_once(' ').unwrap();
        let want = pixels(expected);
        match png::decode(&bytes(&format!("png/{file}"))) {
            Ok(got) if got == want => {}
            Ok(got) => {
                let at = got.rgba().iter().zip(want.rgba()).position(|(a, b)| a != b);
                panic!("{file}: {got:?} and not {want:?}, the first other byte is {at:?}")
            }
            Err(e) => panic!("{file}: {e}"),
        }
        count += 1;
    }
    assert!(count > 250, "{count}");
}

#[test]
fn refuses_every_broken_png() {
    let mut count = 0;
    for line in lines("png/manifest.txt") {
        let Some(rest) = line.strip_prefix("bad ") else { continue };
        let [file, kind, words] = rest.splitn(3, ' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let (found, message) = match png::decode(&bytes(&format!("png/{file}"))) {
            Ok(picture) => panic!("{file} was read: {picture:?}"),
            Err(Error::Broken(text)) => ("broken", text),
            Err(Error::Limit(text)) => ("limit", text),
            Err(Error::Unsupported(text)) => ("unsupported", text),
        };
        assert_eq!(found, kind, "{file}: {message}");
        assert!(words.split('|').all(|word| message.contains(word)), "{file}: {message:?} has not all of {words:?}");
        assert!(!message.contains('\n') && message.len() < 200, "{file}: {message:?}");
        count += 1;
    }
    assert!(count > 80, "{count}");
}

#[test]
fn messages_say_what_and_where() {
    let message = |name: &str| png::decode(&bytes(&format!("png/{name}.png"))).unwrap_err().to_string();
    assert_eq!(message("crc-idat"), "the chunk IDAT of the PNG file has a wrong CRC: the file is damaged");
    assert_eq!(message("cut-in-idat"), "the PNG file is cut off in the chunk IDAT: it says 50 bytes and a CRC, and 7 are left");
    assert_eq!(message("cut-before-iend"), "the PNG file is cut off after the chunk IDAT: IEND is missing");
    assert_eq!(message("size-side-beyond"), "a picture of 16385 by 1 is too big: at most 16384 on a side and 36000000 pixels together");
    assert_eq!(message("ihdr-gray-depth3"), "IHDR: a bit depth of 3 is not possible for color type 0");
    assert_eq!(message("critical-unknown"), "the chunk ABCD is needed to show the picture, and it is not known here");
    assert_eq!(message("data-too-short"), "IDAT has 38 bytes of data, and a picture of 4 by 3 needs 39");
    assert_eq!(message("data-filter-5"), "IDAT: row 1 has the filter 5, and only 0 to 4 exist");
    assert_eq!(message("data-adler"), "IDAT: the zlib data has a wrong Adler-32 checksum: it is damaged");
    assert_eq!(message("plte-index-beyond"), "IDAT: a pixel uses color 3 of a palette with 2 colors");
    assert_eq!(message("bomb"), "IDAT has more data than the 2 bytes that a picture of 1 by 1 needs");
    assert_eq!(message("order-bytes-after-iend"), "the PNG file has 1 byte after IEND, where it has to end");
}

#[test]
fn a_caller_can_lower_the_limits_and_not_raise_them() {
    let big = bytes("png/big-level9.png");
    assert!(png::decode_with(&big, &Limits::default()).is_ok());
    let limit = |limits: Limits, file: &[u8]| match png::decode_with(file, &limits) {
        Err(Error::Limit(text)) => text,
        other => panic!("{other:?}"),
    };
    // 67 by 41
    assert!(png::decode_with(&big, &Limits { side: 67, pixels: 67 * 41, file_bytes: big.len() }).is_ok());
    assert_eq!(
        limit(Limits { side: 66, ..Limits::default() }, &big),
        "a picture of 67 by 41 is too big: at most 66 on a side and 36000000 pixels together"
    );
    assert_eq!(
        limit(Limits { pixels: 67 * 41 - 1, ..Limits::default() }, &big),
        "a picture of 67 by 41 is too big: at most 16384 on a side and 2746 pixels together"
    );
    assert_eq!(
        limit(Limits { file_bytes: big.len() - 1, ..Limits::default() }, &big),
        format!("the PNG file has {} bytes, and at most {} are possible", big.len(), big.len() - 1)
    );
    // Higher numbers than the constants change nothing
    let wide = Limits { side: u32::MAX, pixels: u64::MAX, file_bytes: usize::MAX };
    assert_eq!(limit(wide, &bytes("png/size-side-beyond.png")), limit(Limits::default(), &bytes("png/size-side-beyond.png")));
    assert!(limit(wide, &bytes("png/size-pixels-beyond.png")).contains(&MAX_PIXELS.to_string()));
    assert_eq!(Limits::default(), Limits { side: MAX_SIDE, pixels: MAX_PIXELS, file_bytes: MAX_FILE_BYTES });
}

#[test]
fn sixteen_bits_keep_the_upper_byte() {
    // One pixel of gray with the sample 0x80FF, by hand: the upper byte is 0x80, and rounding would give 0x81
    let mut file = bytes("png/tiny.png")[..8].to_vec();
    let mut chunk = |name: &[u8], body: &[u8]| {
        file.extend_from_slice(&(body.len() as u32).to_be_bytes());
        file.extend_from_slice(name);
        file.extend_from_slice(body);
        file.extend_from_slice(&tanda_image::flate::crc32(&[name, body].concat()).to_be_bytes());
    };
    chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 16, 0, 0, 0, 0]);
    // A stored block with the three bytes: filter 0, 0x80, 0xFF
    let raw = [0, 0x80, 0xFF];
    let mut data = vec![0x78, 0x01, 1, 3, 0, 0xFC, 0xFF, 0, 0x80, 0xFF];
    data.extend_from_slice(&tanda_image::flate::adler32(&raw).to_be_bytes());
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    assert_eq!(png::decode(&file).unwrap().rgba(), [0x80, 0x80, 0x80, 255]);
}
