//! SHA-1 (RFC 3174) and base64 (RFC 4648), which the handshake of WebSocket needs. Not for secrets: SHA-1 is not safe for those.

/// The 20 bytes of the SHA-1 of `data` (RFC 3174, 6.1).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    // RFC 3174, 4: the message, a bit 1, zeros, and the length in bits as 64 bits, in blocks of 64 bytes
    let mut tail = data[data.len() - data.len() % 64..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&(data.len() as u64).wrapping_mul(8).to_be_bytes());
    let whole = &data[..data.len() - data.len() % 64];
    for block in whole.as_chunks::<64>().0.iter().chain(tail.as_chunks::<64>().0) {
        let mut w = [0u32; 80];
        for (t, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[t] = u32::from_be_bytes(*word);
        }
        for t in 16..80 {
            w[t] = (w[t - 3] ^ w[t - 8] ^ w[t - 14] ^ w[t - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (t, word) in w.iter().enumerate() {
            let (f, k) = match t {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(*word).wrapping_add(k);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (sum, add) in h.iter_mut().zip([a, b, c, d, e]) {
            *sum = sum.wrapping_add(add);
        }
    }
    let mut out = [0u8; 20];
    for (place, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        place.copy_from_slice(&word.to_be_bytes());
    }
    out
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 with the usual letters and with `=` at the end (RFC 4648, 4).
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for group in data.chunks(3) {
        let bits = u32::from(group[0]) << 16 | u32::from(*group.get(1).unwrap_or(&0)) << 8 | u32::from(*group.get(2).unwrap_or(&0));
        for place in 0..4 {
            if place <= group.len() {
                out.push(LETTERS[(bits >> (18 - 6 * place) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes of a base64 text, or `None` when it is not exactly what `base64_encode` would write: no spaces, no missing `=`,
/// and no bits that are left over (RFC 4648, 3.5).
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (at, group) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let last = at + 1 == bytes.len() / 4;
        let filled = if last && group[2] == b'=' && group[3] == b'=' {
            2
        } else if last && group[3] == b'=' {
            3
        } else {
            4
        };
        let mut bits = 0u32;
        for &letter in &group[..filled] {
            bits = bits << 6 | LETTERS.iter().position(|&l| l == letter)? as u32;
        }
        bits <<= 6 * (4 - filled);
        let count = filled - 1;
        if bits.to_be_bytes()[1 + count..].iter().any(|&b| b != 0) {
            return None;
        }
        out.extend_from_slice(&bits.to_be_bytes()[1..1 + count]);
    }
    Some(out)
}
