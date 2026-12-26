//! Adler-32, which zlib puts behind its data, and CRC-32, which PNG, gzip and zip use.

/// Adler-32 of `data`, as RFC 1950 defines it.
pub fn adler32(data: &[u8]) -> u32 {
    adler32_more(1, data)
}

/// Goes on with a sum: `adler32_more(adler32(a), b)` is the sum of `a` followed by `b`.
pub fn adler32_more(sum: u32, data: &[u8]) -> u32 {
    const MODULUS: u32 = 65_521;
    // The most bytes for which the sums still fit in 32 bits before the remainder is taken
    const ROUND: usize = 5552;
    let (mut a, mut b) = (sum & 0xFFFF, sum >> 16);
    for part in data.chunks(ROUND) {
        for byte in part {
            a += u32::from(*byte);
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    b << 16 | a
}

const fn table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

const TABLE: [u32; 256] = table();

/// CRC-32 of `data`, with the polynomial of PNG, gzip and zip.
pub fn crc32(data: &[u8]) -> u32 {
    crc32_more(0, data)
}

/// Goes on with a sum: `crc32_more(crc32(a), b)` is the sum of `a` followed by `b`.
pub fn crc32_more(sum: u32, data: &[u8]) -> u32 {
    let mut c = !sum;
    for byte in data {
        c = TABLE[((c ^ u32::from(*byte)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}
