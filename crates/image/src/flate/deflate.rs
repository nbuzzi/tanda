//! Packs data as deflate (RFC 1951). It looks for bytes that came before with a hash of three bytes and chains of earlier places,
//! looks one byte further before it takes a copy, and cuts the result into blocks. Each block is written in the cheapest of the
//! three ways: stored, with the fixed codes, or with Huffman codes of its own. There is one level, and no way to set it.
use super::inflate::{DISTANCE_BASE, DISTANCE_MORE, LENGTH_BASE, LENGTH_MORE, ORDER};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// How far back a copy may reach.
const WINDOW: usize = 32_768;
/// The shortest and the longest copy.
const SHORTEST: usize = 3;
const LONGEST: usize = 258;
const HASH_BITS: u32 = 15;
/// How many earlier places with the same hash are tried.
const CHAIN: usize = 96;
/// A copy of this length is taken without a look at what the next byte would give.
const GOOD: usize = 32;
/// A copy of three bytes from further back than this costs more bits than the three bytes.
const FAR: usize = 4096;
/// The most bytes and copies in one block.
const BLOCK: usize = 1 << 15;
/// The most bytes of one stored block.
const STORED: usize = 65_535;
const NONE: usize = usize::MAX;

/// Packs `data` as one deflate stream. `inflate` gives the same bytes back, and so does any other reader of deflate.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut out = Writer::default();
    let mut finder = Finder { data, at: 0, ahead: None, head: vec![NONE; 1 << HASH_BITS], before: vec![NONE; WINDOW] };
    let mut tokens = Vec::with_capacity(BLOCK.min(data.len()));
    loop {
        let start = finder.at;
        tokens.clear();
        finder.fill(&mut tokens);
        let last = finder.at == data.len();
        block(&mut out, &tokens, &data[start..finder.at], last);
        if last {
            out.align();
            return out.bytes;
        }
    }
}

#[derive(Clone, Copy)]
enum Token {
    Byte(u8),
    /// `back` is the distance less one, so that the longest one fits
    Copy {
        length: u16,
        back: u16,
    },
}

/// Finds copies in the data.
struct Finder<'a> {
    data: &'a [u8],
    /// Everything before this place is in tokens
    at: usize,
    /// What was found at `at` already, when the last look ahead was the better one
    ahead: Option<(usize, usize)>,
    /// For each hash, the last place that had it
    head: Vec<usize>,
    /// For each place in the window, the place before it with the same hash
    before: Vec<usize>,
}

impl Finder<'_> {
    fn hash(&self, at: usize) -> usize {
        let three = u32::from(self.data[at]) << 16 | u32::from(self.data[at + 1]) << 8 | u32::from(self.data[at + 2]);
        (three.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    }

    /// Remembers this place for later ones.
    fn insert(&mut self, at: usize) {
        if at + SHORTEST <= self.data.len() {
            let hash = self.hash(at);
            self.before[at % WINDOW] = self.head[hash];
            self.head[hash] = at;
        }
    }

    /// The longest copy for the bytes at `at`, as length and distance. A length of 0 is none.
    fn find(&self, at: usize) -> (usize, usize) {
        let data = self.data;
        let most = LONGEST.min(data.len() - at);
        if most < SHORTEST {
            return (0, 0);
        }
        let mut best = (SHORTEST - 1, 0);
        let mut from = self.head[self.hash(at)];
        for _ in 0..CHAIN {
            if from == NONE || at - from > WINDOW {
                break;
            }
            // A longer copy must be right at the byte where the best one so far ends
            if data[from + best.0] == data[at + best.0] {
                let length = data[from..].iter().zip(&data[at..at + most]).take_while(|(a, b)| a == b).count();
                if length > best.0 {
                    best = (length, at - from);
                    if length == most {
                        break;
                    }
                }
            }
            let earlier = self.before[from % WINDOW];
            if earlier == NONE || earlier >= from {
                break;
            }
            from = earlier;
        }
        if best.0 < SHORTEST || (best.0 == SHORTEST && best.1 > FAR) {
            return (0, 0);
        }
        best
    }

    /// Adds tokens until the block is full or the data ends.
    fn fill(&mut self, tokens: &mut Vec<Token>) {
        let data = self.data;
        while self.at < data.len() && tokens.len() < BLOCK {
            let at = self.at;
            let (length, distance) = match self.ahead.take() {
                Some(found) => found,
                None => {
                    let found = self.find(at);
                    self.insert(at);
                    found
                }
            };
            if length < SHORTEST {
                tokens.push(Token::Byte(data[at]));
                self.at += 1;
                continue;
            }
            let mut known = at + 1;
            if length < GOOD && at + 1 < data.len() {
                // One byte now and a longer copy after it is better than this copy
                let next = self.find(at + 1);
                self.insert(at + 1);
                known = at + 2;
                if next.0 > length {
                    tokens.push(Token::Byte(data[at]));
                    self.at += 1;
                    self.ahead = Some(next);
                    continue;
                }
            }
            tokens.push(Token::Copy { length: length as u16, back: (distance - 1) as u16 });
            for place in known..at + length {
                self.insert(place);
            }
            self.at += length;
        }
    }
}

/// Writes bits from the lowest of each byte upwards.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    hold: u64,
    count: u32,
}

impl Writer {
    /// At most 32 bits at a time.
    fn put(&mut self, value: u32, bits: u32) {
        self.hold |= u64::from(value) << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.bytes.push(self.hold as u8);
            self.hold >>= 8;
            self.count -= 8;
        }
    }

    /// Fills the byte that is begun with zeros.
    fn align(&mut self) {
        if self.count > 0 {
            self.bytes.push(self.hold as u8);
            self.hold = 0;
            self.count = 0;
        }
    }
}

/// The symbol of a length from 3 to 258, counted from 257.
fn length_symbol(length: u16) -> usize {
    LENGTH_BASE.partition_point(|base| *base <= length) - 1
}

/// The symbol of a distance from 1 to 32768.
fn distance_symbol(distance: usize) -> usize {
    DISTANCE_BASE.partition_point(|base| usize::from(*base) <= distance) - 1
}

/// A Huffman code to write with: for each symbol its length, and its bits in the order in which they are written.
struct Code {
    lengths: Vec<u8>,
    bits: Vec<u16>,
}

impl Code {
    fn new(lengths: Vec<u8>) -> Code {
        let mut next = [0u16; 17];
        let mut count = [0u16; 17];
        for length in &lengths {
            count[usize::from(*length)] += 1;
        }
        count[0] = 0;
        for length in 1..16 {
            next[length + 1] = (next[length] + count[length]) << 1;
        }
        let mut bits = vec![0u16; lengths.len()];
        for (symbol, length) in lengths.iter().enumerate() {
            if *length > 0 {
                bits[symbol] = next[usize::from(*length)].reverse_bits() >> (16 - length);
                next[usize::from(*length)] += 1;
            }
        }
        Code { lengths, bits }
    }

    fn put(&self, out: &mut Writer, symbol: usize) {
        out.put(u32::from(self.bits[symbol]), u32::from(self.lengths[symbol]));
    }

    /// The bits that these symbols take, each as often as `counts` says.
    fn cost(&self, counts: &[u32]) -> u64 {
        counts.iter().zip(&self.lengths).map(|(count, length)| u64::from(*count) * u64::from(*length)).sum()
    }
}

/// The lengths of a Huffman code for symbols that come this often, none longer than `limit`. The code is always complete: with fewer
/// than two symbols in use, the first ones get a code that nothing uses, because some readers refuse a code with gaps.
fn code_lengths(counts: &[u32], limit: usize) -> Vec<u8> {
    let mut lengths = vec![0u8; counts.len()];
    let mut used: Vec<usize> = (0..counts.len()).filter(|symbol| counts[*symbol] > 0).collect();
    for spare in 0..2 {
        if used.len() < 2 && !used.contains(&spare) {
            used.push(spare);
        }
    }
    // The tree: the two lightest nodes get a parent, until one is left. `parent` is by number of the node, leaves first
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> =
        used.iter().enumerate().map(|(node, symbol)| Reverse((u64::from(counts[*symbol]), node))).collect();
    let mut parent = vec![NONE; used.len()];
    while let (Some(Reverse(a)), Some(Reverse(b))) = (heap.pop(), heap.pop()) {
        let node = parent.len();
        parent[a.1] = node;
        parent[b.1] = node;
        parent.push(NONE);
        heap.push(Reverse((a.0 + b.0, node)));
    }
    // A parent has a higher number than its children, so one walk from the root down gives every depth
    let mut depth = vec![0usize; parent.len()];
    for node in (0..parent.len() - 1).rev() {
        depth[node] = depth[parent[node]] + 1;
    }
    // How many codes of each length. Those that are too long become the longest, and then some shorter ones give room
    let mut codes = vec![0u32; limit + 1];
    for leaf in 0..used.len() {
        codes[depth[leaf].min(limit)] += 1;
    }
    let mut room: u64 = (1..=limit).map(|length| u64::from(codes[length]) << (limit - length)).sum();
    while room > 1 << limit {
        codes[limit] -= 1;
        if let Some(length) = (1..limit).rev().find(|length| codes[*length] > 0) {
            codes[length] -= 1;
            codes[length + 1] += 2;
        }
        room -= 1;
    }
    // The rarest symbols get the longest codes
    used.sort_by_key(|symbol| (counts[*symbol], Reverse(*symbol)));
    let mut rarest = used.into_iter();
    for length in (1..=limit).rev() {
        for symbol in rarest.by_ref().take(codes[length] as usize) {
            lengths[symbol] = length as u8;
        }
    }
    lengths
}

/// The lengths of the two codes of a block, as the block says them: with a third code, for lengths and their repeats.
struct Head {
    /// Each a symbol of the third code and, for 16, 17 and 18, the number that follows it
    said: Vec<(u8, u8)>,
    third: Code,
    /// How many lengths of the third code are written, in the order of the format
    count: usize,
    lengths: usize,
    distances: usize,
}

impl Head {
    fn new(lengths: &[u8], distances: &[u8]) -> Head {
        let used = |all: &[u8], least: usize| all.iter().rposition(|length| *length > 0).map_or(least, |last| (last + 1).max(least));
        let (lengths, distances) = (&lengths[..used(lengths, 257)], &distances[..used(distances, 1)]);
        let all = [lengths, distances].concat();
        let mut said = Vec::new();
        let mut at = 0;
        while at < all.len() {
            let value = all[at];
            let run = all[at..].iter().take_while(|length| **length == value).count();
            let mut left = run;
            if value == 0 {
                while left >= 11 {
                    let times = left.min(138);
                    said.push((18, (times - 11) as u8));
                    left -= times;
                }
                if left >= 3 {
                    said.push((17, (left - 3) as u8));
                    left = 0;
                }
            } else {
                said.push((value, 0));
                left -= 1;
                while left >= 3 {
                    let times = left.min(6);
                    said.push((16, (times - 3) as u8));
                    left -= times;
                }
            }
            said.extend(std::iter::repeat_n((value, 0), left));
            at += run;
        }
        let mut counts = [0u32; 19];
        for (symbol, _) in &said {
            counts[usize::from(*symbol)] += 1;
        }
        let third = Code::new(code_lengths(&counts, 7));
        let count = ORDER.iter().rposition(|symbol| third.lengths[*symbol] > 0).map_or(4, |last| (last + 1).max(4));
        Head { said, third, count, lengths: lengths.len(), distances: distances.len() }
    }

    fn more(symbol: u8) -> u32 {
        match symbol {
            16 => 2,
            17 => 3,
            18 => 7,
            _ => 0,
        }
    }

    fn cost(&self) -> u64 {
        let said: u64 =
            self.said.iter().map(|(symbol, _)| u64::from(self.third.lengths[usize::from(*symbol)]) + u64::from(Head::more(*symbol))).sum();
        14 + 3 * self.count as u64 + said
    }

    fn put(&self, out: &mut Writer) {
        out.put(self.lengths as u32 - 257, 5);
        out.put(self.distances as u32 - 1, 5);
        out.put(self.count as u32 - 4, 4);
        for symbol in &ORDER[..self.count] {
            out.put(u32::from(self.third.lengths[*symbol]), 3);
        }
        for (symbol, number) in &self.said {
            self.third.put(out, usize::from(*symbol));
            out.put(u32::from(*number), Head::more(*symbol));
        }
    }
}

/// Writes one block, in the way that takes the fewest bits. `plain` are the bytes that the tokens stand for.
fn block(out: &mut Writer, tokens: &[Token], plain: &[u8], last: bool) {
    let mut lengths = [0u32; 286];
    let mut distances = [0u32; 30];
    // The bits after the codes, which say the rest of a length or a distance
    let mut more = 0u64;
    lengths[256] = 1;
    for token in tokens {
        match *token {
            Token::Byte(byte) => lengths[usize::from(byte)] += 1,
            Token::Copy { length, back } => {
                let (length, distance) = (length_symbol(length), distance_symbol(usize::from(back) + 1));
                lengths[257 + length] += 1;
                distances[distance] += 1;
                more += u64::from(LENGTH_MORE[length]) + u64::from(DISTANCE_MORE[distance]);
            }
        }
    }
    let own = (Code::new(code_lengths(&lengths, 15)), Code::new(code_lengths(&distances, 15)));
    let head = Head::new(&own.0.lengths, &own.1.lengths);
    let mut fixed = vec![8u8; 288];
    fixed[144..256].fill(9);
    fixed[256..280].fill(7);
    let fixed = (Code::new(fixed), Code::new(vec![5; 30]));
    let own_cost = head.cost() + own.0.cost(&lengths) + own.1.cost(&distances) + more;
    let fixed_cost = fixed.0.cost(&lengths) + fixed.1.cost(&distances) + more;
    // Each stored block has 3 bits, up to 7 to fill a byte, and two lengths
    let stored_cost = plain.len().div_ceil(STORED).max(1) as u64 * 42 + plain.len() as u64 * 8;
    if stored_cost < own_cost.min(fixed_cost) {
        let mut pieces = plain.chunks(STORED).peekable();
        while let Some(piece) = pieces.next() {
            out.put(u32::from(last && pieces.peek().is_none()), 1);
            out.put(0, 2);
            out.align();
            out.put(piece.len() as u32, 16);
            out.put(!piece.len() as u32 & 0xFFFF, 16);
            out.bytes.extend_from_slice(piece);
        }
        return;
    }
    out.put(u32::from(last), 1);
    let codes = if own_cost < fixed_cost {
        out.put(2, 2);
        head.put(out);
        own
    } else {
        out.put(1, 2);
        fixed
    };
    for token in tokens {
        match *token {
            Token::Byte(byte) => codes.0.put(out, usize::from(byte)),
            Token::Copy { length, back } => {
                let symbol = length_symbol(length);
                codes.0.put(out, 257 + symbol);
                out.put(u32::from(length - LENGTH_BASE[symbol]), u32::from(LENGTH_MORE[symbol]));
                let distance = usize::from(back) + 1;
                let symbol = distance_symbol(distance);
                codes.1.put(out, symbol);
                out.put((distance - usize::from(DISTANCE_BASE[symbol])) as u32, u32::from(DISTANCE_MORE[symbol]));
            }
        }
    }
    codes.0.put(out, 256);
}

#[cfg(test)]
mod tests {
    use super::code_lengths;

    /// Whether the lengths are a code without gaps, and none is longer than the limit.
    fn complete(lengths: &[u8], limit: usize) -> bool {
        let room: u64 = lengths.iter().filter(|length| **length > 0).map(|length| 1u64 << (limit - usize::from(*length))).sum();
        lengths.iter().all(|length| usize::from(*length) <= limit) && room == 1 << limit
    }

    #[test]
    fn codes_are_complete_and_within_the_limit() {
        // Counts like Fibonacci numbers make the deepest tree there is: 30 symbols would get codes of up to 29 bits
        let mut counts = vec![1u32, 1];
        for i in 2..30 {
            counts.push(counts[i - 1] + counts[i - 2]);
        }
        for limit in [7, 15] {
            for n in 2..=counts.len().min(if limit == 7 { 19 } else { 30 }) {
                let lengths = code_lengths(&counts[..n], limit);
                assert!(complete(&lengths, limit), "{n} symbols within {limit}: {lengths:?}");
                // A symbol that comes more often never has a longer code
                assert!(lengths.windows(2).all(|pair| pair[0] >= pair[1]), "{lengths:?}");
            }
        }
        assert_eq!(code_lengths(&counts[..30], 15).iter().max(), Some(&15));
        // Without a limit in the way, the lengths are those of Huffman
        assert_eq!(code_lengths(&[5, 1, 1, 2], 15), [1, 3, 3, 2]);
        assert_eq!(code_lengths(&[1, 1, 1, 1], 15), [2, 2, 2, 2]);
        // Fewer than two symbols in use still give a code without gaps
        assert_eq!(code_lengths(&[0, 0, 0, 0], 15), [1, 1, 0, 0]);
        assert_eq!(code_lengths(&[9, 0, 0, 0], 15), [1, 1, 0, 0]);
        assert_eq!(code_lengths(&[0, 0, 9, 0], 15), [1, 0, 1, 0]);
        // Any counts at all
        let mut state = 12345u64;
        for round in 0..2000 {
            let counts: Vec<u32> = (0..2 + round % 285)
                .map(|_| {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let value = (state >> 40) as u32;
                    if value.is_multiple_of(3) {
                        0
                    } else {
                        value >> (value % 23)
                    }
                })
                .collect();
            for limit in [7, 15] {
                if limit == 7 && counts.len() > 19 {
                    continue;
                }
                let lengths = code_lengths(&counts, limit);
                assert!(complete(&lengths, limit), "{counts:?} within {limit}: {lengths:?}");
                assert!(counts.iter().zip(&lengths).all(|(count, length)| *count == 0 || *length > 0));
            }
        }
    }
}
