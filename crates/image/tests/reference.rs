//! The other direction: what this crate writes, for an independent reader. With the variable `TANDA_IMAGE_REFERENCE` set to a
//! folder, this test writes files there, and `python3 tests/vectors.py check FOLDER` reads them with the real zlib and compares.
//! Without the variable the test does nothing, so that check is not a part of `cargo test`: somebody has to run it.
mod common;
use common::{bytes, hex, like_a_picture, lines, pictures, Random};
use std::path::Path;
use tanda_image::flate::{deflate, zlib};
use tanda_image::{png, Picture};

/// The same bytes as zlib data, as deflate data and plain.
fn packed(folder: &Path, name: &str, plain: &[u8]) {
    std::fs::write(folder.join(format!("{name}.plain")), plain).unwrap();
    std::fs::write(folder.join(format!("{name}.zlib")), zlib::encode(plain)).unwrap();
    std::fs::write(folder.join(format!("{name}-raw.plain")), plain).unwrap();
    std::fs::write(folder.join(format!("{name}-raw.deflate")), deflate(plain)).unwrap();
}

/// The pixels as this crate has them: the width and the height as four bytes each, the lowest first, and then the RGBA.
fn pixels(folder: &Path, name: &str, picture: &Picture) {
    let mut plain = [picture.width().to_le_bytes(), picture.height().to_le_bytes()].concat();
    plain.extend_from_slice(picture.rgba());
    std::fs::write(folder.join(format!("{name}.rgba")), plain).unwrap();
}

#[test]
fn writes_files_for_the_reference() {
    let Some(folder) = std::env::var_os("TANDA_IMAGE_REFERENCE") else { return };
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder).unwrap();
    for line in lines("flate/inputs.txt") {
        let (name, data) = line.split_once(' ').unwrap();
        packed(folder, name, &hex(data));
    }
    let mut random = Random(21);
    packed(folder, "random-70000", &random.bytes(70_000));
    packed(folder, "zeros-100000", &vec![0; 100_000]);
    packed(folder, "picture-300000", &like_a_picture(300_000, 5));
    packed(folder, "text-200000", &hex(lines("flate/inputs.txt")[2].split_once(' ').unwrap().1).repeat(200)[..200_000]);
    for round in 0..200 {
        let letters = 1 + round % 4;
        let n = random.below(2000);
        let plain: Vec<u8> = (0..n).map(|_| b'a' + random.below(letters) as u8).collect();
        packed(folder, &format!("letters-{round}"), &plain);
    }
    // Counts like Fibonacci numbers, for codes at the limit of their length
    let mut plain = Vec::new();
    let (mut a, mut b) = (1usize, 1usize);
    for byte in 0..24u8 {
        plain.extend(std::iter::repeat_n(byte, a));
        (a, b) = (b, a + b);
    }
    for i in (1..plain.len()).rev() {
        plain.swap(i, random.below(i + 1));
    }
    packed(folder, "fibonacci", &plain[..30_000.min(plain.len())]);
    packed(folder, "fibonacci-all", &plain);
    // Pictures: those of the other tests, and every picture that the reader has read from the files of the reference
    let mut all = pictures();
    for line in lines("png/manifest.txt") {
        if let Some((file, _)) = line.strip_prefix("ok ").and_then(|rest| rest.split_once(' ')) {
            all.push((file.to_string(), png::decode(&bytes(&format!("png/{file}"))).unwrap()));
        }
    }
    for (number, (name, picture)) in all.iter().enumerate() {
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let name = format!("picture-{number:03}-{name}");
        pixels(folder, &name, picture);
        std::fs::write(folder.join(format!("{name}.png")), png::encode(picture)).unwrap();
    }
}
