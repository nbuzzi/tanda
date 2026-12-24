//! Writing PNG: what is written comes back the same from our own reader. That an independent reader gets the same pixels is checked
//! by `tests/reference.rs` with `tests/vectors.py check`, outside of `cargo test`.
mod common;
use common::{bytes, lines, pictures, Random};
use tanda_image::flate::zlib;
use tanda_image::{png, Picture};

/// The color type of the file, and the filter of each row.
fn inside(file: &[u8]) -> (u8, Vec<u8>) {
    assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&file[12..16], b"IHDR");
    let (width, height) = (u32::from_be_bytes(file[16..20].try_into().unwrap()), u32::from_be_bytes(file[20..24].try_into().unwrap()));
    assert_eq!((file[24], &file[26..29]), (8, &[0, 0, 0][..]));
    let color = file[25];
    let step = if color == 2 { 3 } else { 4 };
    let length = u32::from_be_bytes(file[33..37].try_into().unwrap()) as usize;
    assert_eq!(&file[37..41], b"IDAT");
    // After the one IDAT comes IEND, with its CRC that never changes, and nothing else
    assert_eq!(&file[41 + length + 4..], [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
    let row = 1 + width as usize * step;
    let raw = zlib::decode(&file[41..41 + length], row * height as usize).unwrap();
    assert_eq!(raw.len(), row * height as usize);
    (color, raw.chunks(row).map(|row| row[0]).collect())
}

#[test]
fn what_is_written_comes_back() {
    let mut count = 0;
    for (name, picture) in pictures() {
        let file = png::encode(&picture);
        assert_eq!(png::decode(&file).as_ref(), Ok(&picture), "{name}");
        let (color, filters) = inside(&file);
        assert_eq!(color, if picture.is_opaque() { 2 } else { 6 }, "{name}");
        assert!(filters.iter().all(|filter| *filter < 5));
        count += 1;
    }
    assert!(count > 40);
}

#[test]
fn the_pictures_of_the_reader_come_back_too() {
    // Everything that the reader can read, written again and read again
    for line in lines("png/manifest.txt") {
        let Some(rest) = line.strip_prefix("ok ") else { continue };
        let picture = png::decode(&bytes(&format!("png/{}", rest.split_once(' ').unwrap().0))).unwrap();
        assert_eq!(png::decode(&png::encode(&picture)), Ok(picture), "{line}");
    }
}

#[test]
fn one_pixel_that_lets_something_through_makes_it_rgba() {
    let mut rgba = vec![255u8; 4 * 4 * 4];
    assert_eq!(inside(&png::encode(&Picture::new(4, 4, rgba.clone()).unwrap())).0, 2);
    rgba[63] = 254;
    let file = png::encode(&Picture::new(4, 4, rgba.clone()).unwrap());
    assert_eq!(inside(&file).0, 6);
    assert_eq!(png::decode(&file).unwrap().rgba(), rgba);
    // The color of a pixel that cannot be seen is kept
    let hidden = Picture::new(1, 1, vec![10, 20, 30, 0]).unwrap();
    assert_eq!(png::decode(&png::encode(&hidden)), Ok(hidden));
}

#[test]
fn each_row_gets_the_filter_that_fits_it() {
    let (width, height) = (64u32, 10u32);
    let mut random = Random(4);
    let noise: Vec<u8> = random.bytes(2 * width as usize);
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let value = match y {
                0 => 128,
                // Bytes close to zero under a bright row: nothing guesses them better than no filter
                1 => x % 2,
                2 => x * 3,
                // The same row again: the row above says it
                3 => x * 3,
                4 => 54 + x * 3,
                // 3 more than the pixel to the left and 4 less than the one above: their mean is exact, and nothing else is
                5 => 50 + x * 3,
                6 if x < 32 => u32::from(noise[x as usize]),
                6 => 77,
                // Half of it goes on as the row above and half as the pixel to the left: only Paeth follows both
                7 => u32::from(noise[x.min(31) as usize]),
                8 => u32::from(noise[(width + x) as usize]),
                // The same step from each pixel to the next under a row of noise: only the pixel to the left says it
                _ => 5 + x * 3,
            };
            rgba.extend_from_slice(&[value as u8, value as u8, value as u8, 255]);
        }
    }
    let picture = Picture::new(width, height, rgba).unwrap();
    let file = png::encode(&picture);
    let (_, filters) = inside(&file);
    assert_eq!((filters[1], filters[3], filters[5], filters[7], filters[9]), (0, 2, 3, 4, 1), "{filters:?}");
    assert_eq!(png::decode(&file), Ok(picture));
}

#[test]
fn a_picture_with_order_is_much_smaller_than_its_pixels() {
    for (name, picture) in pictures() {
        let (file, pixels) = (png::encode(&picture).len(), picture.rgba().len());
        match name.as_str() {
            "one color" | "stripes" | "checks" => assert!(file < pixels / 100, "{name}: {file} of {pixels}"),
            "slopes" | "a sprite sheet" => assert!(file < pixels / 8, "{name}: {file} of {pixels}"),
            // Noise cannot be packed: the file is the pixels as RGB, a byte for each row, and what is around them
            "opaque noise" => assert!(file > pixels * 3 / 4 && file < pixels * 3 / 4 + 600, "{name}: {file} of {pixels}"),
            _ => {}
        }
    }
}
