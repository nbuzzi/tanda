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
        self.rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255)
    }

    /// The rectangle of `width` by `height` whose upper left corner is at `x` and `y`: one sprite of a sheet. It has to lie inside.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Picture, Error> {
        if width == 0 || height == 0 {
            return broken(format!("a picture of {width} by {height} has no pixels"));
        }
        if x > self.width || width > self.width - x || y > self.height || height > self.height - y {
            return broken(format!(
                "a rectangle of {width} by {height} at {x}, {y} is not inside of a picture of {} by {}",
                self.width, self.height
            ));
        }
        let (start, length) = (x as usize * 4, width as usize * 4);
        let rows = self.rows().skip(y as usize).take(height as usize);
        Ok(Picture { width, height, rgba: rows.flat_map(|row| &row[start..start + length]).copied().collect() })
    }

    /// The picture with left and right exchanged, as in a mirror: a figure that looks the other way.
    pub fn flip_horizontal(&self) -> Picture {
        let rgba = self.rows().flat_map(|row| row.as_chunks::<4>().0.iter().rev().flatten()).copied().collect();
        Picture { width: self.width, height: self.height, rgba }
    }

    /// The picture with top and bottom exchanged.
    pub fn flip_vertical(&self) -> Picture {
        Picture { width: self.width, height: self.height, rgba: self.rows().rev().flatten().copied().collect() }
    }

    /// The picture `times` as wide and as high: each pixel becomes a square of its own color, and nothing is smoothed. `times` is
    /// at least 1, and the result has to be within `MAX_SIDE` and `MAX_PIXELS`.
    pub fn scale(&self, times: u32) -> Result<Picture, Error> {
        if times == 0 {
            return broken("a picture cannot be scaled by 0: the smallest number is 1");
        }
        let (width, height) = (self.width.saturating_mul(times), self.height.saturating_mul(times));
        Limits::default().size(width, height)?;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for row in self.rows() {
            let start = rgba.len();
            for pixel in row.as_chunks::<4>().0 {
                for _ in 0..times {
                    rgba.extend_from_slice(pixel);
                }
            }
            for _ in 1..times {
                rgba.extend_from_within(start..start + width as usize * 4);
            }
        }
        Ok(Picture { width, height, rgba })
    }

    fn rows(&self) -> std::slice::ChunksExact<'_, u8> {
        self.rgba.chunks_exact(self.width as usize * 4)
    }
}
