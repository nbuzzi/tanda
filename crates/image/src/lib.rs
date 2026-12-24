//! Pictures from the bytes of a PNG file, and back. A picture is a width, a height and RGBA: four bytes for each pixel (red, green, blue,
//! alpha), 8 bits each, not premultiplied, rows from the top. That is what `tanda-window` takes for an image.
//!
//! ```
//! use tanda_image::{png, Picture};
//! let red = Picture::new(2, 1, vec![255, 0, 0, 255, 255, 0, 0, 255])?;
//! let file = png::encode(&red);
//! assert_eq!(png::decode(&file)?, red);
//! # Ok::<(), tanda_image::Error>(())
//! ```
//!
//! `flate.rs` is inflate and deflate with the wrapper of zlib, and knows nothing of pictures. `png.rs` reads and writes
//! files. `picture.rs` cuts, flips and scales. Nothing here knows the language, a window or the disk: bytes come in and bytes go out.
//! Whatever comes in may be refused, with one line that says why, but never makes a panic or asks for more memory than the limits
//! allow. docs/decisions/021-pictures.md has the reasons.
#![deny(unsafe_code)]

pub mod flate;
mod picture;
pub mod png;

pub use picture::Picture;

/// The longest side of a picture, in pixels. The same as for a canvas of `tanda-window`.
pub const MAX_SIDE: u32 = 16_384;
/// The most pixels of a picture. The same as for a canvas of `tanda-window`. As RGBA they are 144 million bytes.
pub const MAX_PIXELS: u64 = 36_000_000;
/// The most bytes of a file that is read.
pub const MAX_FILE_BYTES: usize = 1 << 28;

/// What a caller allows. Each number counts only as far as it is below the constant of the same name: a caller can lower a limit, and
/// cannot raise it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The longest side, in pixels
    pub side: u32,
    /// The most pixels
    pub pixels: u64,
    /// The most bytes of a file
    pub file_bytes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { side: MAX_SIDE, pixels: MAX_PIXELS, file_bytes: MAX_FILE_BYTES }
    }
}

impl Limits {
    /// Refuses a size that has no pixels, or more than are allowed.
    pub(crate) fn size(&self, width: u32, height: u32) -> Result<(), Error> {
        let (side, pixels) = (self.side.min(MAX_SIDE), self.pixels.min(MAX_PIXELS));
        if width == 0 || height == 0 {
            return broken(format!("a picture of {width} by {height} has no pixels"));
        }
        if width > side || height > side || u64::from(width) * u64::from(height) > pixels {
            return Err(Error::Limit(format!(
                "a picture of {width} by {height} is too big: at most {side} on a side and {pixels} pixels together"
            )));
        }
        Ok(())
    }

    /// Refuses a file that is longer than allowed. `kind` is the kind of file, for the message.
    pub(crate) fn file(&self, kind: &str, bytes: usize) -> Result<(), Error> {
        let most = self.file_bytes.min(MAX_FILE_BYTES);
        if bytes > most {
            return Err(Error::Limit(format!("the {kind} file has {bytes} bytes, and at most {most} are possible")));
        }
        Ok(())
    }
}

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

/// "1 byte", "2 bytes"
pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
