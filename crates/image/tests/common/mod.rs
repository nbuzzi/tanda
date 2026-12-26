//! What the tests share: the files of `tests/data`, and a generator of numbers that is the same in every run.
#![allow(dead_code)]
use std::path::PathBuf;

pub fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

pub fn text(name: &str) -> String {
    std::fs::read_to_string(data(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(data(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Bytes from hex, in which line ends and spaces do not count. `-` is no bytes.
pub fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(|b| b.is_ascii_hexdigit()).collect();
    assert!(digits.len().is_multiple_of(2));
    let value = |d: u8| (d as char).to_digit(16).unwrap() as u8;
    digits.chunks(2).map(|pair| value(pair[0]) << 4 | value(pair[1])).collect()
}

/// The lines of a manifest that are not comments.
pub fn lines(name: &str) -> Vec<String> {
    text(name).lines().filter(|line| !line.starts_with('#') && !line.is_empty()).map(str::to_string).collect()
}

/// Xorshift: small, and the same numbers on every machine.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.below(256) as u8).collect()
    }
}

/// Writes bits as deflate packs them, for streams that no compressor would make.
#[derive(Default)]
pub struct BitWriter {
    pub out: Vec<u8>,
    used: u32,
}

impl BitWriter {
    /// A number: the lowest bit first.
    pub fn number(&mut self, value: u32, bits: u32) -> &mut Self {
        for i in 0..bits {
            self.bit(value >> i & 1);
        }
        self
    }

    /// A Huffman code: the highest bit first.
    pub fn code(&mut self, value: u32, bits: u32) -> &mut Self {
        for i in (0..bits).rev() {
            self.bit(value >> i & 1);
        }
        self
    }

    fn bit(&mut self, bit: u32) {
        if self.used.is_multiple_of(8) {
            self.out.push(0);
        }
        *self.out.last_mut().unwrap() |= (bit as u8) << (self.used % 8);
        self.used += 1;
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.used = self.used.div_ceil(8) * 8;
        self.out.extend_from_slice(bytes);
        self.used += 8 * bytes.len() as u32;
        self
    }
}

/// Bytes like the rows of a picture: slopes, flat parts and a little noise.
pub fn like_a_picture(n: usize, seed: u64) -> Vec<u8> {
    let mut random = Random(seed);
    (0..n).map(|i| if random.below(9) == 0 { random.below(256) as u8 } else { ((i / 4) % 64 + (i % 4) * 40) as u8 }).collect()
}

/// Pictures to write and read: every small size, and bigger ones with and without order, opaque and not.
pub fn pictures() -> Vec<(String, tanda_image::Picture)> {
    let mut random = Random(77);
    let mut all = Vec::new();
    let mut add = |name: &str, width: u32, height: u32, pixel: &mut dyn FnMut(u32, u32) -> [u8; 4]| {
        let rgba: Vec<u8> = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect();
        all.push((name.to_string(), tanda_image::Picture::new(width, height, rgba).unwrap()));
    };
    for (width, height) in [(1, 1), (1, 2), (2, 1), (3, 3), (1, 300), (300, 1), (17, 5)] {
        add(&format!("{width} by {height}, opaque"), width, height, &mut |x, y| [(x * 7) as u8, (y * 9) as u8, (x + y) as u8, 255]);
        add(&format!("{width} by {height}, with alpha"), width, height, &mut |x, y| [(x * 7) as u8, (y * 9) as u8, 3, (x * 31 + y) as u8]);
        add(&format!("{width} by {height}, noise"), width, height, &mut |_, _| random.next().to_le_bytes()[..4].try_into().unwrap());
    }
    for alpha in 0..=255u8 {
        // Every value of alpha alone, with colors that are not multiplied by it
        if alpha.is_multiple_of(15) || !(3..=252).contains(&alpha) {
            add(&format!("alpha {alpha}"), 3, 2, &mut |x, y| [255, (x * 100) as u8, (y * 200) as u8, alpha]);
        }
    }
    add("one color", 200, 150, &mut |_, _| [30, 60, 90, 255]);
    add("stripes", 256, 100, &mut |x, _| if x / 8 % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] });
    add("checks", 128, 128, &mut |x, y| if (x / 16 + y / 16) % 2 == 0 { [200, 30, 30, 255] } else { [0, 0, 0, 0] });
    add("slopes", 320, 200, &mut |x, y| [(x * 255 / 319) as u8, (y * 255 / 199) as u8, ((x + y) / 3) as u8, 255]);
    // Tiles of 16 by 16 with flat shapes on nothing, as the sheets of a game are
    add("a sprite sheet", 256, 128, &mut |x, y| {
        let (tile, u, v) = (x / 16 + 16 * (y / 16), x % 16, y % 16);
        let inside = (u as i32 - 8).pow(2) + (v as i32 - 8).pow(2) < (3 + tile as i32 % 5).pow(2);
        if inside {
            [(tile * 37) as u8, (tile * 91) as u8, (255 - v * 8) as u8, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    add("opaque noise", 200, 100, &mut |_, _| {
        let bytes = random.next().to_le_bytes();
        [bytes[0], bytes[1], bytes[2], 255]
    });
    add("noise with alpha", 100, 100, &mut |_, _| random.next().to_le_bytes()[..4].try_into().unwrap());
    all
}
