//! Reads a PNG file: the chunks and their order, then the pixels from the data of all `IDAT`.
use super::SIGNATURE;
use crate::flate::{crc32, zlib};
use crate::{broken, count, Error, Limits, Picture};

/// The picture of a PNG file, within the limits of this crate.
pub fn decode(file: &[u8]) -> Result<Picture, Error> {
    decode_with(file, &Limits::default())
}

/// The picture of a PNG file, within limits that the caller has lowered.
pub fn decode_with(file: &[u8], limits: &Limits) -> Result<Picture, Error> {
    limits.file("PNG", file.len())?;
    if !file.starts_with(&SIGNATURE) {
        return broken("this is not a PNG file: its first 8 bytes are not the signature of PNG");
    }
    let mut chunks = Chunks { file, at: SIGNATURE.len(), last: None };
    let mut head: Option<Head> = None;
    let mut palette: Option<&[u8]> = None;
    let mut alpha: Option<&[u8]> = None;
    let mut data: Vec<&[u8]> = Vec::new();
    let mut stage = Stage::Before;
    loop {
        let (name, body) = chunks.next()?;
        let Some(head) = &head else {
            if name != "IHDR" {
                return broken(format!("the PNG file begins with the chunk {name}, not with IHDR"));
            }
            head = Some(Head::new(body, limits)?);
            continue;
        };
        if stage == Stage::Inside && name != "IDAT" {
            stage = Stage::After;
        }
        match name {
            "IHDR" => return broken("the chunk IHDR is there twice"),
            "PLTE" => {
                if palette.is_some() {
                    return broken("the chunk PLTE is there twice");
                }
                if stage != Stage::Before {
                    return broken("PLTE comes after IDAT");
                }
                if alpha.is_some() {
                    return broken("tRNS comes before PLTE");
                }
                if matches!(head.color, Color::Gray | Color::GrayAlpha) {
                    return broken("PLTE may not be in a picture of gray");
                }
                if body.is_empty() || body.len() % 3 != 0 || body.len() > 3 * 256 {
                    return broken(format!(
                        "PLTE has {}, and a palette has 3 bytes for each of 1 to 256 colors",
                        count(body.len(), "byte")
                    ));
                }
                if head.color == Color::Palette && body.len() / 3 > 1 << head.depth {
                    return broken(format!(
                        "PLTE has {} colors, and a bit depth of {} can name only {}",
                        body.len() / 3,
                        head.depth,
                        1 << head.depth
                    ));
                }
                palette = Some(body);
            }
            "tRNS" => {
                if alpha.is_some() {
                    return broken("the chunk tRNS is there twice");
                }
                if stage != Stage::Before {
                    return broken("tRNS comes after IDAT");
                }
                let need = match head.color {
                    Color::GrayAlpha | Color::Rgba => return broken("tRNS may not be in a picture that has alpha"),
                    Color::Gray => 2,
                    Color::Rgb => 6,
                    Color::Palette => {
                        let Some(palette) = palette else { return broken("tRNS comes before PLTE") };
                        if body.len() > palette.len() / 3 {
                            return broken(format!(
                                "tRNS has {} entries, and the palette has only {} colors",
                                body.len(),
                                palette.len() / 3
                            ));
                        }
                        body.len()
                    }
                };
                if body.len() != need {
                    return broken(format!("tRNS has {}, not {need}", count(body.len(), "byte")));
                }
                alpha = Some(body);
            }
            "IDAT" => {
                if stage == Stage::After {
                    return broken("IDAT comes again after other chunks: all IDAT must be together");
                }
                if head.color == Color::Palette && palette.is_none() {
                    return broken("a picture with a palette has no PLTE before IDAT");
                }
                stage = Stage::Inside;
                data.push(body);
            }
            "IEND" => {
                if !body.is_empty() {
                    return broken(format!("the chunk IEND has {}, not 0", count(body.len(), "byte")));
                }
                if stage == Stage::Before {
                    return broken("the PNG file has no IDAT");
                }
                if chunks.at != file.len() {
                    return broken(format!("the PNG file has {} after IEND, where it has to end", count(file.len() - chunks.at, "byte")));
                }
                break;
            }
            // A capital first letter says that a reader cannot show the picture without this chunk
            _ if name.as_bytes()[0].is_ascii_uppercase() => {
                return Err(Error::Unsupported(format!("the chunk {name} is needed to show the picture, and it is not known here")));
            }
            // gAMA, sRGB, iCCP, text, the time, the chunks of an animation, and those of one program alone
            _ => {}
        }
    }
    let Some(head) = head else { return broken("the PNG file has no IHDR") };
    let joined;
    let data = match data[..] {
        [one] => one,
        _ => {
            joined = data.concat();
            &joined[..]
        }
    };
    let rgba = head.pixels(palette.unwrap_or(&[]), alpha, data)?;
    Ok(Picture::checked(head.width, head.height, rgba))
}

#[derive(PartialEq)]
enum Stage {
    Before,
    Inside,
    After,
}

/// Walks over the chunks: four bytes of length, four letters, the data, and the CRC of letters and data.
struct Chunks<'a> {
    file: &'a [u8],
    at: usize,
    /// The chunk before, for a message about a file that is cut off
    last: Option<&'a str>,
}

impl<'a> Chunks<'a> {
    fn next(&mut self) -> Result<(&'a str, &'a [u8]), Error> {
        let after = self.last.map_or("the signature".to_string(), |name| format!("the chunk {name}"));
        let left = &self.file[self.at..];
        if left.is_empty() {
            return broken(format!("the PNG file is cut off after {after}: IEND is missing"));
        }
        let Some((start, rest)) = left.split_first_chunk::<8>() else {
            return broken(format!("the PNG file is cut off after {after}, in the first bytes of the next chunk"));
        };
        let length = u32::from_be_bytes([start[0], start[1], start[2], start[3]]) as usize;
        let name = match std::str::from_utf8(&left[4..8]) {
            Ok(name) if name.bytes().all(|b| b.is_ascii_alphabetic()) => name,
            _ => return broken(format!("a chunk of the PNG file, after {after}, has a name that is not four letters")),
        };
        if length > i32::MAX as usize {
            return broken(format!("the chunk {name} says {length} bytes, and at most {} are possible", i32::MAX));
        }
        if rest.len() < length || rest.len() - length < 4 {
            return broken(format!(
                "the PNG file is cut off in the chunk {name}: it says {} and a CRC, and {} are left",
                count(length, "byte"),
                rest.len()
            ));
        }
        let (body, sum) = (&rest[..length], &rest[length..length + 4]);
        if u32::from_be_bytes([sum[0], sum[1], sum[2], sum[3]]) != crc32(&left[4..8 + length]) {
            return broken(format!("the chunk {name} of the PNG file has a wrong CRC: the file is damaged"));
        }
        self.at += 12 + length;
        self.last = Some(name);
        Ok((name, body))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Color {
    Gray,
    Rgb,
    Palette,
    GrayAlpha,
    Rgba,
}

/// What `IHDR` says.
struct Head {
    width: u32,
    height: u32,
    depth: u8,
    color: Color,
    interlaced: bool,
}

/// Adam7: the first column and row of each pass, and the steps between its pixels.
const PASSES: [(u32, u32, u32, u32); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// One part of the data: a small picture of its own, whose pixels lie `dx` and `dy` apart in the whole one.
struct Pass {
    number: usize,
    x0: u32,
    y0: u32,
    dx: u32,
    dy: u32,
    width: u32,
    height: u32,
}

impl Head {
    fn new(body: &[u8], limits: &Limits) -> Result<Head, Error> {
        let &[w0, w1, w2, w3, h0, h1, h2, h3, depth, color, compression, filter, interlace] = body else {
            return broken(format!("the chunk IHDR has {}, not 13", count(body.len(), "byte")));
        };
        let (width, height) = (u32::from_be_bytes([w0, w1, w2, w3]), u32::from_be_bytes([h0, h1, h2, h3]));
        limits.size(width, height)?;
        let (kind, depths): (_, &[u8]) = match color {
            0 => (Color::Gray, &[1, 2, 4, 8, 16]),
            2 => (Color::Rgb, &[8, 16]),
            3 => (Color::Palette, &[1, 2, 4, 8]),
            4 => (Color::GrayAlpha, &[8, 16]),
            6 => (Color::Rgba, &[8, 16]),
            _ => return broken(format!("IHDR: color type {color} does not exist")),
        };
        if !depths.contains(&depth) {
            return broken(format!("IHDR: a bit depth of {depth} is not possible for color type {color}"));
        }
        for (what, value, most) in [("compression", compression, 0), ("filter", filter, 0), ("interlace", interlace, 1)] {
            if value > most {
                return broken(format!("IHDR: {what} method {value} does not exist"));
            }
        }
        Ok(Head { width, height, depth, color: kind, interlaced: interlace == 1 })
    }

    fn channels(&self) -> usize {
        match self.color {
            Color::Gray | Color::Palette => 1,
            Color::GrayAlpha => 2,
            Color::Rgb => 3,
            Color::Rgba => 4,
        }
    }

    /// The bytes of one row of `width` pixels, without the byte of its filter.
    fn row_bytes(&self, width: u32) -> usize {
        (width as usize * self.channels() * usize::from(self.depth)).div_ceil(8)
    }

    fn passes(&self) -> Vec<Pass> {
        if !self.interlaced {
            return vec![Pass { number: 0, x0: 0, y0: 0, dx: 1, dy: 1, width: self.width, height: self.height }];
        }
        let passes = PASSES.iter().enumerate().map(|(i, &(x0, y0, dx, dy))| {
            let (width, height) = (self.width.saturating_sub(x0).div_ceil(dx), self.height.saturating_sub(y0).div_ceil(dy));
            Pass { number: i + 1, x0, y0, dx, dy, width, height }
        });
        // A pass without pixels has no bytes at all in the data
        passes.filter(|pass| pass.width > 0 && pass.height > 0).collect()
    }

    /// Unpacks the data, takes the filters away and gives RGBA.
    fn pixels(&self, palette: &[u8], alpha: Option<&[u8]>, data: &[u8]) -> Result<Vec<u8>, Error> {
        let passes = self.passes();
        // The sizes are within the limits, so this is far from the end of usize: at most 8 bytes for a pixel and one for a row
        let need: usize = passes.iter().map(|pass| pass.height as usize * (1 + self.row_bytes(pass.width))).sum();
        let size = format!("a picture of {} by {}", self.width, self.height);
        let mut raw = match zlib::decode(data, need) {
            Ok(raw) => raw,
            Err(Error::Limit(_)) => return broken(format!("IDAT has more data than the {need} bytes that {size} needs")),
            Err(Error::Broken(text) | Error::Unsupported(text)) => return broken(format!("IDAT: {text}")),
        };
        if raw.len() != need {
            return broken(format!("IDAT has {} of data, and {size} needs {need}", count(raw.len(), "byte")));
        }
        let mut out = vec![0u8; self.width as usize * self.height as usize * 4];
        // For the filters, the pixel to the left is this many bytes back
        let step = (self.channels() * usize::from(self.depth) / 8).max(1);
        let mut at = 0;
        for pass in &passes {
            let length = self.row_bytes(pass.width);
            for y in 0..pass.height {
                let (before, rest) = raw.split_at_mut(at);
                let (filter, row) = (rest[0], &mut rest[1..1 + length]);
                let above = (y > 0).then(|| &before[at - length..]);
                if !unfilter(filter, row, above, step) {
                    let place = if self.interlaced { format!("row {y} of pass {}", pass.number) } else { format!("row {y}") };
                    return broken(format!("IDAT: {place} has the filter {filter}, and only 0 to 4 exist"));
                }
                self.row(row, pass, y, palette, alpha, &mut out)?;
                at += 1 + length;
            }
        }
        Ok(out)
    }

    /// Turns one row of samples into RGBA, at its place in the whole picture.
    fn row(&self, row: &[u8], pass: &Pass, y: u32, palette: &[u8], alpha: Option<&[u8]>, out: &mut [u8]) -> Result<(), Error> {
        let depth = usize::from(self.depth);
        // The sample number `n` of the row, as it is in the file
        let sample = |n: usize| -> u16 {
            match depth {
                8 => u16::from(row[n]),
                16 => u16::from_be_bytes([row[2 * n], row[2 * n + 1]]),
                _ => u16::from(row[n * depth / 8] >> (8 - depth - n * depth % 8)) & ((1 << depth) - 1),
            }
        };
        // And as a byte: 16 bits keep the upper byte, and fewer than 8 are spread so that the highest value is 255
        let byte = |value: u16| -> u8 {
            match depth {
                16 => (value >> 8) as u8,
                8 => value as u8,
                4 => value as u8 * 17,
                2 => value as u8 * 85,
                _ => value as u8 * 255,
            }
        };
        // The one color that tRNS makes transparent, in samples of the file. Of fewer than 16 bits only the lower ones count
        let mask = if depth == 16 { u16::MAX } else { (1 << depth) - 1 };
        let clear = |n: usize| alpha.map(|a| u16::from_be_bytes([a[2 * n], a[2 * n + 1]]) & mask);
        let line = (pass.y0 + y * pass.dy) as usize * self.width as usize;
        let mut place = (line + pass.x0 as usize) * 4;
        for x in 0..pass.width as usize {
            let pixel = match self.color {
                Color::Gray => {
                    let value = sample(x);
                    let gray = byte(value);
                    [gray, gray, gray, if clear(0) == Some(value) { 0 } else { 255 }]
                }
                Color::Rgb => {
                    let (r, g, b) = (sample(3 * x), sample(3 * x + 1), sample(3 * x + 2));
                    let seen = alpha.is_none() || (clear(0), clear(1), clear(2)) != (Some(r), Some(g), Some(b));
                    [byte(r), byte(g), byte(b), if seen { 255 } else { 0 }]
                }
                Color::Palette => {
                    let index = usize::from(sample(x));
                    let Some(color) = palette.get(3 * index..3 * index + 3) else {
                        return broken(format!("IDAT: a pixel uses color {index} of a palette with {} colors", palette.len() / 3));
                    };
                    [color[0], color[1], color[2], alpha.and_then(|a| a.get(index)).copied().unwrap_or(255)]
                }
                Color::GrayAlpha => {
                    let gray = byte(sample(2 * x));
                    [gray, gray, gray, byte(sample(2 * x + 1))]
                }
                Color::Rgba => [byte(sample(4 * x)), byte(sample(4 * x + 1)), byte(sample(4 * x + 2)), byte(sample(4 * x + 3))],
            };
            out[place..place + 4].copy_from_slice(&pixel);
            place += pass.dx as usize * 4;
        }
        Ok(())
    }
}

/// Takes the filter of one row away, in place. `above` is the row before, which a first row does not have: then it counts as
/// zeros. False for a filter that does not exist.
fn unfilter(filter: u8, row: &mut [u8], above: Option<&[u8]>, step: usize) -> bool {
    match (filter, above) {
        (0, _) | (2, None) => {}
        // Without a row above, Paeth always takes the pixel to the left
        (1, _) | (4, None) => {
            for i in step..row.len() {
                row[i] = row[i].wrapping_add(row[i - step]);
            }
        }
        (2, Some(above)) => {
            for (value, up) in row.iter_mut().zip(above) {
                *value = value.wrapping_add(*up);
            }
        }
        (3, _) => {
            for i in 0..row.len() {
                let left = if i >= step { u16::from(row[i - step]) } else { 0 };
                let up = above.map_or(0, |above| u16::from(above[i]));
                row[i] = row[i].wrapping_add(((left + up) / 2) as u8);
            }
        }
        (4, Some(above)) => {
            for i in 0..row.len() {
                let (left, corner) = if i >= step { (row[i - step], above[i - step]) } else { (0, 0) };
                row[i] = row[i].wrapping_add(paeth(left, above[i], corner));
            }
        }
        _ => return false,
    }
    true
}

/// The one of left, above and the corner between them that is closest to left + above - corner.
pub(super) fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
    let guess = a + b - c;
    let (da, db, dc) = ((guess - a).abs(), (guess - b).abs(), (guess - c).abs());
    if da <= db && da <= dc {
        left
    } else if db <= dc {
        up
    } else {
        corner
    }
}
