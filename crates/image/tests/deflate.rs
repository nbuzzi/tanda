//! Deflate of our own: what it packs comes back the same, and it is smaller where the data repeats. That the real zlib reads it too
//! is checked by `tests/reference.rs` with `tests/vectors.py check`, outside of `cargo test`.
mod common;
use common::{hex, like_a_picture, lines, Random};
use tanda_image::flate::{deflate, inflate, zlib};

fn there_and_back(plain: &[u8]) -> usize {
    let packed = deflate(plain);
    assert!(inflate(&packed, plain.len()).as_deref() == Ok(plain), "{} bytes do not come back", plain.len());
    let wrapped = zlib::encode(plain);
    assert_eq!(&wrapped[..2], [0x78, 0x9C]);
    assert_eq!(wrapped[2..wrapped.len() - 4], packed);
    assert!(zlib::decode(&wrapped, plain.len()).as_deref() == Ok(plain));
    packed.len()
}

#[test]
fn small_inputs() {
    assert_eq!(deflate(&[]), [0x03, 0x00]);
    assert_eq!(there_and_back(&[]), 2);
    for line in lines("flate/inputs.txt") {
        let (name, data) = line.split_once(' ').unwrap();
        let plain = hex(data);
        let size = there_and_back(&plain);
        match name {
            "zeros" => assert!(size < 30, "{size}"),
            "runs" => assert!(size < plain.len() / 20, "{size}"),
            "text" => assert!(size < plain.len() / 2, "{size} of {}", plain.len()),
            // What cannot be packed is stored, with 5 bytes around it
            "random" => assert_eq!(size, plain.len() + 5),
            _ => {}
        }
    }
    for n in 1..70 {
        there_and_back(&vec![7; n]);
        there_and_back(&(0..n).map(|i| (i * 37) as u8).collect::<Vec<_>>());
        there_and_back(&b"abcabcabdabcabcabd".repeat(n)[..n * 3 + n % 3]);
    }
}

#[test]
fn sizes_around_the_edges_of_blocks_and_of_the_window() {
    let mut random = Random(3);
    // Random bytes cannot be packed. They are stored, and each block of at most 32768 bytes costs 5 bytes more
    for n in [32_767, 32_768, 32_769, 65_534, 65_535, 65_536, 65_537, 131_071] {
        let plain = random.bytes(n);
        let size = there_and_back(&plain);
        assert!(size > n && size <= n + 5 * (n / 32_768 + 2), "{n}: {size}");
    }
    // A copy from exactly as far back as the window reaches, and from one byte further, which is no copy any more
    for gap in [32_767 - 300, 32_768 - 300, 32_769 - 300, 40_000] {
        let piece = random.bytes(300);
        let mut plain = piece.clone();
        plain.extend(random.bytes(gap));
        plain.extend_from_slice(&piece);
        let size = there_and_back(&plain);
        assert_eq!(size < 300 + gap + 100, gap <= 32_768 - 300, "{gap}: {size}");
    }
    // Runs as long as the longest copy, and a little more and less
    for n in [257, 258, 259, 260, 261, 516, 517, 518, 100_000] {
        assert!(there_and_back(&vec![0xAA; n]) < 20 + n / 500, "{n}");
    }
    // More bytes and copies than one block takes
    let plain = like_a_picture(300_000, 5);
    let size = there_and_back(&plain);
    assert!(size < plain.len() / 2, "{size}");
}

#[test]
fn many_small_texts_of_few_letters() {
    // Few letters make many copies that overlap and compete, which is where a compressor goes wrong
    let mut random = Random(11);
    for round in 0..3000 {
        let letters = 1 + round % 4;
        let n = random.below(700);
        let plain: Vec<u8> = (0..n).map(|_| b'a' + random.below(letters) as u8).collect();
        there_and_back(&plain);
    }
}

#[test]
fn every_code_length_is_within_its_limit() {
    // Counts like Fibonacci numbers make the deepest Huffman tree: without a limit, codes would be longer than 15 bits
    let mut plain = Vec::new();
    let (mut a, mut b) = (1usize, 1usize);
    for byte in 0..40u8 {
        plain.extend(std::iter::repeat_n(byte, a.min(200_000)));
        (a, b) = (b, a + b);
        if plain.len() > 400_000 {
            break;
        }
    }
    // Mixed up, so that there are few copies and the bytes go through the codes
    let mut random = Random(9);
    for i in (1..plain.len()).rev() {
        plain.swap(i, random.below(i + 1));
    }
    let size = there_and_back(&plain);
    assert!(size < plain.len() / 2, "{size}");
}
