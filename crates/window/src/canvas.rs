//! A picture in memory and what can be drawn into it. One rule for every shape: a pixel is painted when its middle lies inside. So
//! shapes that touch each other neither overlap nor leave a gap, and nothing depends on the processor.
//!
//! Whatever the numbers are, only pixels inside of the clip are visited. A shape with a NaN, or without a size, paints nothing.
use crate::{accents, font, Error};
use std::ops::Range;

/// The longest side of a picture
pub const MAX_SIDE: u32 = 16_384;
/// The most pixels of a picture: 8K, which is 7680 by 4320, fits
pub const MAX_PIXELS: u64 = 36_000_000;
/// The most corners of a polygon
pub const MAX_CORNERS: usize = 4096;
/// Corners further away are moved here. The numbers are still exact enough there.
const FAR: f64 = 1e9;

/// A color. `a` is 255 when nothing shines through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }

    /// `#rgb`, `#rrggbb`, `#rrggbbaa`, or one of a few names
    pub fn parse(text: &str) -> Option<Color> {
        const NAMES: [(&str, u32); 12] = [
            ("black", 0x000000),
            ("white", 0xFFFFFF),
            ("gray", 0x808080),
            ("red", 0xFF0000),
            ("green", 0x008000),
            ("blue", 0x0000FF),
            ("yellow", 0xFFFF00),
            ("orange", 0xFFA500),
            ("purple", 0x800080),
            ("pink", 0xFFC0CB),
            ("cyan", 0x00FFFF),
            ("brown", 0xA52A2A),
        ];
        let Some(digits) = text.strip_prefix('#') else {
            return NAMES.iter().find(|(name, _)| *name == text).map(|(_, rgb)| Color::opaque(*rgb));
        };
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            3 => Some(Color::rgb((value >> 8) as u8 * 17, (value >> 4 & 15) as u8 * 17, (value & 15) as u8 * 17)),
            6 => Some(Color::opaque(value)),
            8 => Some(Color { a: value as u8, ..Color::opaque(value >> 8) }),
            _ => None,
        }
    }

    const fn opaque(rgb: u32) -> Color {
        Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    }

    const fn word(self) -> u32 {
        (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }
}

/// The number of pixels, when a picture may have this size
fn pixels(width: u32, height: u32) -> Result<usize, Error> {
    let all = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 {
        return Err(Error::Limit(format!("a picture of {width} by {height} has no pixels")));
    }
    if width > MAX_SIDE || height > MAX_SIDE || all > MAX_PIXELS {
        return Err(Error::Limit(format!(
            "a picture of {width} by {height} is too big: at most {MAX_SIDE} on a side and {MAX_PIXELS} pixels together"
        )));
    }
    Ok(all as usize)
}

/// A picture with an alpha channel, to be drawn into a canvas
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    /// From four bytes for each pixel, red, green, blue and alpha, row by row from the top. The colors are not multiplied by alpha.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Image, Error> {
        let need = pixels(width, height)? * 4;
        if rgba.len() != need {
            return Err(Error::Limit(format!("an image of {width} by {height} needs {need} bytes, and there are {}", rgba.len())));
        }
        Ok(Image { width, height, rgba })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

/// A rectangle: its left upper corner and its size
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }
}

/// The pixels whose middle lies from `from` up to and without `to`, and inside of `clip`
fn span(from: f64, to: f64, clip: &Range<usize>) -> Range<usize> {
    if from.is_nan() || to.is_nan() {
        return 0..0;
    }
    let pixel = |edge: f64| (edge - 0.5).ceil().clamp(clip.start as f64, clip.end as f64) as usize;
    let first = pixel(from);
    first..pixel(to).max(first)
}

/// One color over another. Rounded, so that alpha 255 gives exactly the upper one and alpha 0 the lower one.
fn over(low: u32, color: Color) -> u32 {
    let a = u32::from(color.a);
    let mix = |low: u32, high: u8| (u32::from(high) * a + (low & 255) * (255 - a) + 127) / 255;
    mix(low >> 16, color.r) << 16 | mix(low >> 8, color.g) << 8 | mix(low, color.b)
}

/// What is drawn into. It has no alpha of its own and begins black.
#[derive(Debug, Clone, PartialEq)]
pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    clip: (Range<usize>, Range<usize>),
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Result<Canvas, Error> {
        let pixels = vec![0; pixels(width, height)?];
        Ok(Canvas { width, height, pixels, clip: (0..width as usize, 0..height as usize) })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Row by row from the top, each as 0x00RRGGBB
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// The color at a place, when it is inside
    pub fn get(&self, x: u32, y: u32) -> Option<Color> {
        let inside = x < self.width && y < self.height;
        inside.then(|| Color::opaque(self.pixels[y as usize * self.width as usize + x as usize]))
    }

    /// From now on only this part is painted. `None` is everything again. `clear` obeys it too.
    pub fn clip(&mut self, part: Option<Rect>) {
        let (width, height) = (0..self.width as usize, 0..self.height as usize);
        self.clip = match part {
            Some(r) => (span(r.x, r.x + r.width, &width), span(r.y, r.y + r.height, &height)),
            None => (width, height),
        };
    }

    /// Everything in one color. Alpha counts, so a dark color with a small alpha makes what was there fade away.
    pub fn clear(&mut self, color: Color) {
        for y in self.clip.1.clone() {
            self.run(y, self.clip.0.clone(), color);
        }
    }

    /// A part of a row that is inside already
    fn run(&mut self, y: usize, xs: Range<usize>, color: Color) {
        if xs.is_empty() {
            return;
        }
        let row = y * self.width as usize;
        let row = &mut self.pixels[row + xs.start..row + xs.end];
        match color.a {
            0 => {}
            255 => row.fill(color.word()),
            _ => row.iter_mut().for_each(|p| *p = over(*p, color)),
        }
    }

    pub fn rect(&mut self, rect: Rect, color: Color) {
        self.edges(rect.x, rect.y, rect.x + rect.width, rect.y + rect.height, color);
    }

    fn edges(&mut self, left: f64, top: f64, right: f64, bottom: f64, color: Color) {
        let xs = span(left, right, &self.clip.0);
        for y in span(top, bottom, &self.clip.1) {
            self.run(y, xs.clone(), color);
        }
    }

    pub fn circle(&mut self, x: f64, y: f64, radius: f64, color: Color) {
        if radius.is_nan() || radius <= 0.0 {
            return;
        }
        for row in span(y - radius, y + radius, &self.clip.1) {
            let up = row as f64 + 0.5 - y;
            let half = (radius * radius - up * up).sqrt();
            let xs = span(x - half, x + half, &self.clip.0);
            self.run(row, xs, color);
        }
    }

    /// A line from the middle of one pixel to the middle of another, both painted. It is never thinner than one pixel.
    pub fn line(&mut self, from: (f64, f64), to: (f64, f64), width: f64, color: Color) {
        if width.is_nan() {
            return;
        }
        let half = width.clamp(1.0, FAR) / 2.0;
        let middle = |(x, y): (f64, f64)| (x + 0.5, y + 0.5);
        let Some(((ax, ay), (bx, by))) = shorten(middle(from), middle(to)) else { return };
        let (dx, dy) = (bx - ax, by - ay);
        let length = dx.hypot(dy);
        // One that begins where it ends is a square.
        let (dx, dy) = if length > 0.0 { (dx / length * half, dy / length * half) } else { (half, 0.0) };
        self.fill(
            &[(ax - dx + dy, ay - dy - dx), (bx + dx + dy, by + dy - dx), (bx + dx - dy, by + dy + dx), (ax - dx - dy, ay - dy + dx)],
            color,
        );
    }

    /// The inside of a line that goes through all corners and back to the first one. Where it crosses itself, everything is inside that
    /// it goes around. Corners more than 1e9 away are taken as if they were there.
    pub fn polygon(&mut self, corners: &[(f64, f64)], color: Color) -> Result<(), Error> {
        if corners.len() > MAX_CORNERS {
            return Err(Error::Limit(format!("a polygon has {} corners, and at most {MAX_CORNERS} are possible", corners.len())));
        }
        self.fill(corners, color);
        Ok(())
    }

    fn fill(&mut self, corners: &[(f64, f64)], color: Color) {
        if corners.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return;
        }
        let near: Vec<(f64, f64)> = corners.iter().map(|(x, y)| (x.clamp(-FAR, FAR), y.clamp(-FAR, FAR))).collect();
        // Each side from its upper end to its lower one, and whether it goes down
        let mut sides: Vec<(Point, Point, i32)> = (0..near.len())
            .map(|i| (near[i], near[(i + 1) % near.len()]))
            .filter(|(a, b)| a.1 != b.1)
            .map(|(a, b)| if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) })
            .collect();
        sides.sort_by(|a, b| a.0 .1.total_cmp(&b.0 .1));
        let top = near.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let bottom = near.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        let (mut next, mut active, mut crossings) = (0, vec![], vec![]);
        for row in span(top, bottom, &self.clip.1) {
            let y = row as f64 + 0.5;
            while next < sides.len() && sides[next].0 .1 <= y {
                active.push(sides[next]);
                next += 1;
            }
            active.retain(|side| side.1 .1 > y);
            crossings.clear();
            crossings.extend(active.iter().map(|((ax, ay), (bx, by), down)| (ax + (y - ay) / (by - ay) * (bx - ax), *down)));
            crossings.sort_by(|a: &(f64, i32), b| a.0.total_cmp(&b.0));
            let (mut around, mut start) = (0, 0.0);
            for &(x, down) in &crossings {
                if around == 0 {
                    start = x;
                }
                around += down;
                if around == 0 {
                    self.run(row, span(start, x, &self.clip.0), color);
                }
            }
        }
    }

    /// The whole image in its own size, with its left upper corner here
    pub fn image(&mut self, image: &Image, x: f64, y: f64) {
        let (width, row) = (image.width as usize, self.width as usize);
        let xs = span(x, x + f64::from(image.width), &self.clip.0);
        let ys = span(y, y + f64::from(image.height), &self.clip.1);
        if xs.is_empty() {
            return;
        }
        // The pixel of the image below the middle of the first one of the canvas
        let first = |start: usize, from: f64| (start as f64 + 0.5 - from).floor().max(0.0) as usize;
        let (left, top) = (first(xs.start, x), first(ys.start, y));
        for (y, line) in ys.zip(image.rgba.chunks_exact(width * 4).skip(top)) {
            for (to, &[r, g, b, a]) in self.pixels[y * row..][xs.clone()].iter_mut().zip(line.as_chunks().0.iter().skip(left)) {
                match a {
                    0 => {}
                    255 => *to = Color { r, g, b, a }.word(),
                    _ => *to = over(*to, Color { r, g, b, a }),
                }
            }
        }
    }

    /// A part of the image, made as big as `to`, and mirrored from left to right with `flip`. Each pixel is the one of the image that
    /// lies below its middle. What `from` has outside of the image stays empty.
    pub fn image_part(&mut self, image: &Image, from: Rect, to: Rect, flip: bool) {
        let good = |r: &Rect| r.width > 0.0 && r.height > 0.0;
        if !good(&from) || !good(&to) {
            return;
        }
        let source = |pixel: usize, start: f64, size: f64, first: f64, length: f64, flip: bool, end: u32| {
            let part = (pixel as f64 + 0.5 - start) / size;
            let part = if flip { 1.0 - part } else { part };
            let at = (first + part * length).floor();
            (at >= 0.0 && at < f64::from(end)).then_some(at as usize)
        };
        let row = self.width as usize;
        // Which column of the image each column of the canvas shows, the same for all rows
        let columns: Vec<(usize, usize)> = span(to.x, to.x + to.width, &self.clip.0)
            .filter_map(|x| Some((x, source(x, to.x, to.width, from.x, from.width, flip, image.width)? * 4)))
            .collect();
        for y in span(to.y, to.y + to.height, &self.clip.1) {
            let Some(line) = source(y, to.y, to.height, from.y, from.height, false, image.height) else { continue };
            let line = &image.rgba[line * image.width as usize * 4..][..image.width as usize * 4];
            let pixels = &mut self.pixels[y * row..][..row];
            for &(x, at) in &columns {
                let color = Color { r: line[at], g: line[at + 1], b: line[at + 2], a: line[at + 3] };
                match color.a {
                    0 => {}
                    255 => pixels[x] = color.word(),
                    _ => pixels[x] = over(pixels[x], color),
                }
            }
        }
    }

    /// Text with its left upper corner here. `size` is the height of a line, and each letter is half as wide. It is sharpest at 12, 24,
    /// 36 and so on.
    pub fn text(&mut self, x: f64, y: f64, size: f64, text: &str, color: Color) {
        if !(x.is_finite() && y.is_finite() && size.is_finite()) || size <= 0.0 {
            return;
        }
        let (clip_x, clip_y) = (self.clip.0.clone(), self.clip.1.clone());
        let point = size / font::HEIGHT as f64;
        for (line, letters) in text.split('\n').enumerate() {
            let top = y + line as f64 * size;
            if top > clip_y.end as f64 {
                break;
            }
            if span(top, top + size, &clip_y).is_empty() {
                continue;
            }
            for (column, c) in cells(letters) {
                let left = x + column as f64 * size / 2.0;
                if left > clip_x.end as f64 {
                    break;
                }
                if span(left, left + size / 2.0, &clip_x).is_empty() {
                    continue;
                }
                for (row, bits) in font::rows(c).into_iter().enumerate() {
                    let mut at = 0;
                    while at < font::WIDTH {
                        let on = |at: usize| at < font::WIDTH - 1 && bits >> (font::WIDTH - 2 - at) & 1 == 1;
                        let start = at;
                        while on(at) {
                            at += 1;
                        }
                        if at > start {
                            let (up, down) = (top + point * row as f64, top + point * (row + 1) as f64);
                            self.edges(left + point * start as f64, up, left + point * at as f64, down, color);
                        }
                        at += 1;
                    }
                }
            }
        }
    }
}

/// The width and height of a text that is drawn with this size
pub fn text_size(size: f64, text: &str) -> (f64, f64) {
    if !size.is_finite() || size <= 0.0 {
        return (0.0, 0.0);
    }
    let widest = text.split('\n').map(|line| cells(line).last().map_or(0, |(column, _)| column + 1)).max().unwrap_or(0);
    (widest as f64 * size / 2.0, text.split('\n').count() as f64 * size)
}

/// The characters of a line with the column of each. A letter and a mark that follows it are one character.
fn cells(line: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut letters = line.chars().peekable();
    let mut column = 0;
    std::iter::from_fn(move || loop {
        let mut c = letters.next()?;
        while let Some(whole) = letters.peek().and_then(|mark| accents::join(c, *mark)) {
            letters.next();
            c = whole;
        }
        match c {
            '\t' => column = (column / 4 + 1) * 4,
            c if c.is_control() || ('\u{300}'..='\u{36f}').contains(&c) => {}
            c => {
                column += 1;
                return Some((column - 1, c));
            }
        }
    })
}

type Point = (f64, f64);

/// The part of a line that lies in a square around everything that can be seen, with its slope unchanged
fn shorten(a: Point, b: Point) -> Option<(Point, Point)> {
    // Its width needs room too.
    const NEAR: f64 = FAR / 2.0;
    if ![a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()) {
        return None;
    }
    // Half of it, so that the difference of two numbers never overflows
    let (dx, dy) = (b.0 / 2.0 - a.0 / 2.0, b.1 / 2.0 - a.1 / 2.0);
    let (mut first, mut last) = (0.0f64, 2.0f64);
    for (start, step) in [(a.0, dx), (a.1, dy)] {
        if step == 0.0 {
            if start.abs() > NEAR {
                return None;
            }
            continue;
        }
        let (one, two) = ((-NEAR - start) / step, (NEAR - start) / step);
        first = first.max(one.min(two));
        last = last.min(one.max(two));
    }
    let at = |t: f64| match t {
        0.0 => a,
        2.0 => b,
        t => (a.0 + dx * t, a.1 + dy * t),
    };
    (first <= last).then(|| (at(first), at(last)))
}
