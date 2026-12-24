//! Pictures from the bytes of a file, and back. A picture is a width, a height and RGBA: four bytes for each pixel (red, green, blue,
//! alpha), 8 bits each, not premultiplied, rows from the top. That is what `tanda-window` takes for an image.
//!
//! `flate.rs` is inflate and deflate with the wrapper of zlib, and knows nothing of pictures. `png.rs` and `bmp.rs` read and write
//! files. `picture.rs` cuts, flips and scales. Nothing here knows the language, a window or the disk: bytes come in and bytes go out.
//! Whatever comes in may be refused, with one line that says why, but never makes a panic or asks for more memory than the limits
//! allow. docs/decisions/021-pictures.md has the reasons.
#![deny(unsafe_code)]

pub mod flate;

/// The longest side of a picture, in pixels. The same as for a canvas of `tanda-window`.
pub const MAX_SIDE: u32 = 16_384;
/// The most pixels of a picture. The same as for a canvas of `tanda-window`. As RGBA they are 144 million bytes.
pub const MAX_PIXELS: u64 = 36_000_000;
/// The most bytes of a file that is read.
pub const MAX_FILE_BYTES: usize = 1 << 28;

/// Why something did not work. The text is one line for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The bytes are not what they claim to be: damaged, cut off, or never a file of this kind
    Broken(String),
    /// A size is beyond a limit
    Limit(String),
    /// A file that may be good, of a kind that is not read here
    Unsupported(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (Error::Broken(text) | Error::Limit(text) | Error::Unsupported(text)) = self;
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

pub(crate) fn broken<T>(text: impl Into<String>) -> Result<T, Error> {
    Err(Error::Broken(text.into()))
}
