//! Deflate (RFC 1951) in both directions, the wrapper of zlib (RFC 1950), and the two checksums that go with them. It knows nothing
//! of pictures: gzip, zip and compressed HTTP can stand on it.
//!
//! - `inflate` unpacks. Every size of its output has a limit that the caller gives, so a small input cannot ask for much memory.
//! - `deflate` packs: LZ77 with a hash of three bytes and chains, one step of lazy matching, and for each block the cheapest of
//!   stored, fixed codes and codes of its own. It has one level. It is not as small or as fast as zlib.
//! - `zlib::decode` and `zlib::encode` add the two bytes in front and Adler-32 behind.
mod deflate;
mod inflate;
mod sums;
pub mod zlib;

pub use deflate::deflate;
pub use inflate::{inflate, inflate_part};
pub use sums::{adler32, adler32_more, crc32, crc32_more};
