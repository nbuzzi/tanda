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
