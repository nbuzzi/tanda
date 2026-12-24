//! Unpacks deflate data (RFC 1951): stored blocks, fixed codes and codes that a block brings. A bad stream is an error, whatever it
//! is, and the output never grows beyond the limit of the caller.
use crate::{broken, count, Error};

/// Unpacks `data`, which has to be one whole deflate stream and nothing after it. More than `limit` bytes of output is `Error::Limit`.
pub fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let (out, used) = inflate_part(data, limit)?;
    if used != data.len() {
        return broken(format!("the deflate data has {} after its end", count(data.len() - used, "byte")));
    }
    Ok(out)
}

/// Unpacks the deflate stream at the start of `data`, and says how many bytes of `data` it had. What follows is for the caller: zlib
/// has a checksum there, and gzip and zip have their own.
pub fn inflate_part(data: &[u8], limit: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut bits = Bits { data, at: 0, hold: 0, count: 0 };
    // A first guess for the memory, which is no promise in either direction
    let mut out = Vec::with_capacity(limit.min(data.len().saturating_mul(2)));
    let mut fixed = None;
    loop {
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => stored(&mut bits, &mut out, limit)?,
            1 => {
                let (lengths, distances) = fixed.get_or_insert_with(fixed_codes);
                block(&mut bits, &mut out, limit, lengths, distances)?;
            }
            2 => {
                let (lengths, distances) = own_codes(&mut bits)?;
                block(&mut bits, &mut out, limit, &lengths, &distances)?;
            }
            _ => return broken("the deflate data has a block of type 3, which does not exist"),
        }
        if last {
            return Ok((out, bits.used()));
        }
    }
}

fn early<T>() -> Result<T, Error> {
    broken("the deflate data ends too early")
}

fn too_long<T>(limit: usize) -> Result<T, Error> {
    Err(Error::Limit(format!("the data is longer than {limit} bytes when it is unpacked")))
}

/// Reads bits from the lowest of each byte upwards, as deflate packs them.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u64,
    count: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 56 && self.at < self.data.len() {
            self.hold |= u64::from(self.data[self.at]) << self.count;
            self.at += 1;
            self.count += 8;
        }
    }

    /// The next `n` bits, at most 16.
    fn take(&mut self, n: u32) -> Result<u32, Error> {
        let value = self.peek() & ((1 << n) - 1);
        self.skip(n)?;
        Ok(value)
    }

    /// At least the next 16 bits without taking them. Past the end of the data they are zeros, and `skip` refuses to take those.
    fn peek(&mut self) -> u32 {
        if self.count < 16 {
            self.fill();
        }
        self.hold as u32
    }

    fn skip(&mut self, n: u32) -> Result<(), Error> {
        if n > self.count {
            return early();
        }
        self.hold >>= n;
        self.count -= n;
        Ok(())
    }

    /// Drops the rest of a byte that is begun, and gives back the bytes that were read ahead, so that `at` is the next byte.
    fn align(&mut self) {
        self.at -= (self.count / 8) as usize;
        self.hold = 0;
        self.count = 0;
    }

    /// How many bytes were needed so far: a byte that is begun counts.
    fn used(&self) -> usize {
        self.at - (self.count / 8) as usize
    }
}

fn stored(bits: &mut Bits, out: &mut Vec<u8>, limit: usize) -> Result<(), Error> {
    bits.align();
    let Some(head) = bits.data.get(bits.at..bits.at + 4) else { return early() };
    let (length, check) = (u16::from_le_bytes([head[0], head[1]]), u16::from_le_bytes([head[2], head[3]]));
    if length != !check {
        return broken("the deflate data has a stored block whose two lengths do not agree");
    }
    let from = bits.at + 4;
    let Some(bytes) = bits.data.get(from..from + usize::from(length)) else { return early() };
    if bytes.len() > limit - out.len() {
        return too_long(limit);
    }
    out.extend_from_slice(bytes);
    bits.at = from + bytes.len();
    Ok(())
}

/// Codes up to this length are found with one look in a table.
const FAST: u32 = 9;
const LONGEST: usize = 15;

/// A Huffman code in the canonical form of deflate: the lengths of the codes say everything.
struct Code {
    /// For every possible next `FAST` bits: the symbol and, from bit 9 on, its length. 0 when the code is longer or does not exist
    fast: Vec<u16>,
    /// How many codes have each length
    count: [u16; LONGEST + 1],
    /// The symbols in the order of their codes
    symbols: Vec<u16>,
}

/// What a set of lengths is as a code
#[derive(PartialEq)]
enum Shape {
    Complete,
    /// Some patterns of bits mean nothing. `longest` is the longest length in it
    Open {
        longest: usize,
    },
}

impl Code {
    /// None when the lengths ask for more codes than there are.
    fn new(lengths: &[u8]) -> Option<(Code, Shape)> {
        let mut count = [0u16; LONGEST + 1];
        for length in lengths {
            count[usize::from(*length)] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        for n in count.iter().skip(1) {
            left = (left << 1) - i32::from(*n);
            if left < 0 {
                return None;
            }
        }
        // Where the symbols of each length begin, in `symbols` and as codes
        let mut place = [0u16; LONGEST + 2];
        let mut first = [0u32; LONGEST + 2];
        for length in 1..=LONGEST {
            place[length + 1] = place[length] + count[length];
            first[length + 1] = (first[length] + u32::from(count[length])) << 1;
        }
        let mut symbols = vec![0u16; usize::from(place[LONGEST + 1])];
        let mut fast = vec![0u16; 1 << FAST];
        for (symbol, length) in lengths.iter().enumerate() {
            let length = usize::from(*length);
            if length == 0 {
                continue;
            }
            symbols[usize::from(place[length])] = symbol as u16;
            place[length] += 1;
            let code = first[length];
            first[length] += 1;
            if length as u32 <= FAST {
                // The first bit of a code is read first, so in the table it is the lowest
                let mut at = (code.reverse_bits() >> (32 - length)) as usize;
                while at < fast.len() {
                    fast[at] = symbol as u16 | (length as u16) << 9;
                    at += 1 << length;
                }
            }
        }
        let longest = (1..=LONGEST).rev().find(|n| count[*n] > 0).unwrap_or(0);
        let shape = if left == 0 { Shape::Complete } else { Shape::Open { longest } };
        Some((Code { fast, count, symbols }, shape))
    }

    fn next(&self, bits: &mut Bits) -> Result<u16, Error> {
        let mut look = bits.peek();
        let entry = self.fast[(look & ((1 << FAST) - 1)) as usize];
        if entry != 0 {
            bits.skip(u32::from(entry >> 9))?;
            return Ok(entry & 0x1FF);
        }
        // Bit by bit: `first` is the first code of this length, and `index` its place in `symbols`
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for length in 1..=LONGEST {
            code |= (look & 1) as i32;
            look >>= 1;
            let count = i32::from(self.count[length]);
            if code - count < first {
                bits.skip(length as u32)?;
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        if bits.count < LONGEST as u32 {
            return early();
        }
        broken("the deflate data uses a code that its block does not have")
    }
}

fn fixed_codes() -> (Code, Code) {
    let mut lengths = [8u8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    let both = (Code::new(&lengths), Code::new(&[5; 30]));
    match both {
        (Some((lengths, _)), Some((distances, _))) => (lengths, distances),
        // These two sets of lengths are constants of the format, and they are codes
        _ => unreachable!(),
    }
}

/// The order in which a block gives the lengths of the code for code lengths.
pub(super) const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Reads the two codes that a block of type 2 brings.
fn own_codes(bits: &mut Bits) -> Result<(Code, Code), Error> {
    let bad = || broken("the deflate data has a block whose code lengths are not a Huffman code");
    let lengths = bits.take(5)? as usize + 257;
    let distances = bits.take(5)? as usize + 1;
    let count = bits.take(4)? as usize + 4;
    if lengths > 286 || distances > 30 {
        return broken(format!(
            "the deflate data has a block with {lengths} codes for lengths and {distances} for distances: more than 286 and 30"
        ));
    }
    let mut first = [0u8; 19];
    for place in &ORDER[..count] {
        first[*place] = bits.take(3)? as u8;
    }
    let Some((first, Shape::Complete)) = Code::new(&first) else { return bad() };
    let mut all = [0u8; 286 + 30];
    let mut at = 0;
    while at < lengths + distances {
        let (value, times) = match first.next(bits)? {
            symbol @ 0..=15 => (symbol as u8, 1),
            16 if at == 0 => return broken("the deflate data repeats a code length, and none is before it"),
            16 => (all[at - 1], 3 + bits.take(2)? as usize),
            17 => (0, 3 + bits.take(3)? as usize),
            _ => (0, 11 + bits.take(7)? as usize),
        };
        if at + times > lengths + distances {
            return broken("the deflate data gives more code lengths than its block has codes");
        }
        all[at..at + times].fill(value);
        at += times;
    }
    if all[256] == 0 {
        return broken("the deflate data has a block with no code for its end");
    }
    // A code with gaps is allowed only as zlib allows it: one single code of one bit, or no distances at all
    let Some((length_code, shape)) = Code::new(&all[..lengths]) else { return bad() };
    if !matches!(shape, Shape::Complete | Shape::Open { longest: 1 }) {
        return bad();
    }
    let Some((distance_code, shape)) = Code::new(&all[lengths..lengths + distances]) else { return bad() };
    if !matches!(shape, Shape::Complete | Shape::Open { longest: 0 | 1 }) {
        return bad();
    }
    Ok((length_code, distance_code))
}

/// Where the lengths of each symbol from 257 begin, and how many more bits say the rest.
pub(super) const LENGTH_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
pub(super) const LENGTH_MORE: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
pub(super) const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385,
    24577,
];
pub(super) const DISTANCE_MORE: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// The data of one block with codes: bytes, and copies of what came before.
fn block(bits: &mut Bits, out: &mut Vec<u8>, limit: usize, lengths: &Code, distances: &Code) -> Result<(), Error> {
    let no_code = || broken("the deflate data uses a code that its block does not have");
    loop {
        let symbol = usize::from(lengths.next(bits)?);
        if symbol < 256 {
            if out.len() >= limit {
                return too_long(limit);
            }
            out.push(symbol as u8);
            continue;
        }
        if symbol == 256 {
            return Ok(());
        }
        let Some(base) = LENGTH_BASE.get(symbol - 257) else { return no_code() };
        let length = usize::from(*base) + bits.take(u32::from(LENGTH_MORE[symbol - 257]))? as usize;
        let symbol = usize::from(distances.next(bits)?);
        let Some(base) = DISTANCE_BASE.get(symbol) else { return no_code() };
        let distance = usize::from(*base) + bits.take(u32::from(DISTANCE_MORE[symbol]))? as usize;
        if distance > out.len() {
            return broken(format!("the deflate data refers back {distance} bytes, and only {} are there", out.len()));
        }
        if length > limit - out.len() {
            return too_long(limit);
        }
        let from = out.len() - distance;
        if distance >= length {
            out.extend_from_within(from..from + length);
        } else {
            // The copy reads what it has just written: that is how a run of one byte is packed
            for i in from..from + length {
                out.push(out[i]);
            }
        }
    }
}
