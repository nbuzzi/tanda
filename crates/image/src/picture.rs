//! A picture in memory: its size and its pixels as RGBA.
use crate::{broken, Error, Limits};

/// Width, height, and four bytes for each pixel: red, green, blue and alpha, 8 bits each, not premultiplied, rows from the top.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    /// Without the pixels, which would fill pages.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Picture({} by {}, {} bytes)", self.width, self.height, self.rgba.len())
    }
}

impl Picture {
    /// A picture from its pixels. It has at least one pixel and at most `MAX_SIDE` on a side and `MAX_PIXELS` together, and `rgba` has
    /// exactly four bytes for each.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Picture, Error> {
        Limits::default().size(width, height)?;
        let need = width as usize * height as usize * 4;
        if rgba.len() != need {
            return broken(format!("a picture of {width} by {height} needs {need} bytes, and there are {}", rgba.len()));
        }
        Ok(Picture { width, height, rgba })
    }

    /// For the readers of this crate, which have checked the size already.
    pub(crate) fn checked(width: u32, height: u32, rgba: Vec<u8>) -> Picture {
        debug_assert_eq!(rgba.len(), width as usize * height as usize * 4);
        Picture { width, height, rgba }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixels: four bytes each, rows from the top.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The pixels, without a copy.
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// Whether no pixel lets anything through.
    pub fn is_opaque(&self) -> bool {
        self.rgba.chunks_exact(4).all(|pixel| pixel[3] == 255)
    }
}
