//! PNG files to pictures and back.
//!
//! Reading takes every kind of PNG: gray, gray with alpha, RGB, RGBA and a palette, with 1, 2, 4, 8 and 16 bits, `tRNS`, all five
//! filters, Adam7, and `IDAT` in any number of pieces. The CRC of every chunk is checked, and so are the order of the chunks and
//! every size. A sample of 16 bits keeps its upper byte, and one of 1, 2 or 4 bits is spread over 0 to 255.
//!
//! It does not do these: `gAMA`, `sRGB`, `iCCP`, `cHRM` and all text are skipped, so the numbers of the file come out as they are,
//! and a file that is not in sRGB looks too dark or too bright. Of an animation (APNG) only the first picture is read. Bytes after
//! `IEND` are an error, and so is a pixel that names a color that its palette does not have.
mod read;

pub use read::{decode, decode_with};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
