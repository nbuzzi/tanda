//! Writes a PNG file: 8 bits, RGB when every pixel is opaque and RGBA otherwise, not interlaced, one `IDAT`.
use super::read::paeth;
use super::SIGNATURE;
use crate::flate::{crc32, zlib};
use crate::Picture;

/// The picture as a PNG file. Reading it gives the same pixels back.
///
/// Each row gets the one of the five filters whose result has the smallest sum, with each byte counted by its distance from zero.
/// That is the rule that the PNG specification suggests. Nothing but `IHDR`, `IDAT` and `IEND` is written: no gamma, no profile.
pub fn encode(picture: &Picture) -> Vec<u8> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let step = if picture.is_opaque() { 3 } else { 4 };
    let mut data = Vec::with_capacity(height * (1 + width * step));
    let mut row = vec![0u8; width * step];
    let mut above = vec![0u8; width * step];
    let mut tries: [Vec<u8>; 5] = std::array::from_fn(|_| vec![0u8; width * step]);
    for pixels in picture.rgba().chunks_exact(width * 4) {
        for (to, from) in row.chunks_exact_mut(step).zip(pixels.as_chunks::<4>().0) {
            to.copy_from_slice(&from[..step]);
        }
        for (kind, out) in tries.iter_mut().enumerate() {
            filter(kind, &row, &above, step, out);
        }
        // A byte counts as its distance from zero: 255 is as small as 1
        let weight = |bytes: &Vec<u8>| bytes.iter().map(|byte| u64::from((*byte as i8).unsigned_abs())).sum::<u64>();
        let best = (0..5).min_by_key(|kind| weight(&tries[*kind])).unwrap_or(0);
        data.push(best as u8);
        data.extend_from_slice(&tries[best]);
        std::mem::swap(&mut row, &mut above);
    }
    let mut head = Vec::with_capacity(13);
    head.extend_from_slice(&picture.width().to_be_bytes());
    head.extend_from_slice(&picture.height().to_be_bytes());
    // 8 bits, color type 2 (RGB) or 6 (RGBA), and the only methods there are
    head.extend_from_slice(&[8, if step == 3 { 2 } else { 6 }, 0, 0, 0]);
    let data = zlib::encode(&data);
    let mut file = Vec::with_capacity(data.len() + 57);
    file.extend_from_slice(&SIGNATURE);
    chunk(&mut file, b"IHDR", &head);
    chunk(&mut file, b"IDAT", &data);
    chunk(&mut file, b"IEND", &[]);
    file
}

fn chunk(file: &mut Vec<u8>, name: &[u8; 4], body: &[u8]) {
    file.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = file.len();
    file.extend_from_slice(name);
    file.extend_from_slice(body);
    let sum = crc32(&file[start..]);
    file.extend_from_slice(&sum.to_be_bytes());
}

/// One row with one filter: each byte less what the filter guesses from the bytes to the left, above, and between them.
fn filter(kind: usize, row: &[u8], above: &[u8], step: usize, out: &mut [u8]) {
    for i in 0..row.len() {
        let (left, corner) = if i >= step { (row[i - step], above[i - step]) } else { (0, 0) };
        let guess = match kind {
            0 => 0,
            1 => left,
            2 => above[i],
            3 => ((u16::from(left) + u16::from(above[i])) / 2) as u8,
            _ => paeth(left, above[i], corner),
        };
        out[i] = row[i].wrapping_sub(guess);
    }
}
