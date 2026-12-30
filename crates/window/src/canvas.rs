//! A picture in memory and what can be drawn into it. A pixel on the edge of a shape gets a part of the color: for rectangles, lines and
//! polygons as much as the area that is inside, and for what is round it follows from the distance to the edge. At whole numbers all edges
//! are sharp. Images are not smoothed: a pixel shows the one of the image below its middle.
//!
//! A camera moves and zooms what is drawn after it. A part of a picture can be turned.
//!
//! Nothing here depends on the computer: `+ - * /`, `sqrt` and rounding give the same bits everywhere, and `sin`, `hypot` and others do
//! not, so they are not used.
//!
//! Whatever the numbers are, only pixels inside of the clip are visited. A shape with a NaN, or without a size, paints nothing.
use crate::{accents, font, Error};
use font::Mask;
use std::collections::HashMap;
use std::ops::Range;

/// The longest side of a picture
pub const MAX_SIDE: u32 = 16_384;
/// The most pixels of a picture: 8K, which is 7680 by 4320, fits
pub const MAX_PIXELS: u64 = 36_000_000;
/// The most corners of a polygon
pub const MAX_CORNERS: usize = 4096;
/// Corners further away are moved here. The numbers are still exact enough there.
const FAR: f64 = 1e9;
/// The biggest text. One letter is then six times as high as a canvas can be.
const MAX_TEXT: f64 = 100_000.0;
/// Letters up to this size are kept, and so many bytes of them
const KEPT: (f64, usize) = (200.0, 4 << 20);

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

    /// Four bytes for each pixel, as `from_rgba` takes them
    pub(crate) fn rgba(&self) -> &[u8] {
        &self.rgba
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

/// The pixels that are touched between two places
fn touched(from: f64, to: f64, clip: &Range<usize>) -> Range<usize> {
    if from.is_nan() || to.is_nan() || from >= to {
        return 0..0;
    }
    let inside = |v: f64| v.clamp(clip.start as f64, clip.end as f64) as usize;
    let first = inside(from.floor());
    first..inside(to.ceil()).max(first)
}

/// How much of this pixel lies between two places
fn cover(pixel: usize, from: f64, to: f64) -> f64 {
    ((pixel + 1) as f64).min(to) - (pixel as f64).max(from)
}

/// One color over another. Rounded, so that alpha 255 gives exactly the upper one and alpha 0 the lower one.
fn over(low: u32, color: Color) -> u32 {
    let a = u32::from(color.a);
    let mix = |low: u32, high: u8| (u32::from(high) * a + (low & 255) * (255 - a) + 127) / 255;
    mix(low >> 16, color.r) << 16 | mix(low >> 8, color.g) << 8 | mix(low, color.b)
}

/// A pixel of an image over one of a canvas
#[inline(always)]
fn put(to: &mut u32, [r, g, b, a]: [u8; 4]) {
    match a {
        0 => {}
        255 => *to = Color { r, g, b, a }.word(),
        _ => *to = over(*to, Color { r, g, b, a }),
    }
}

/// What is drawn into. It has no alpha of its own and begins black.
#[derive(Debug, Clone)]
pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    clip: (Range<usize>, Range<usize>),
    letters: Letters,
    /// Room in which `image_part` notes its columns, kept so that a sprite asks for no memory
    columns: Vec<(usize, usize)>,
    camera: Camera,
}

/// The place that is shown at the left upper corner, and how many pixels one step is there
#[derive(Debug, Clone, Copy)]
struct Camera {
    x: f64,
    y: f64,
    zoom: f64,
}

impl Camera {
    fn place(&self, (x, y): (f64, f64)) -> (f64, f64) {
        ((x - self.x) * self.zoom, (y - self.y) * self.zoom)
    }

    fn rect(&self, r: Rect) -> Rect {
        let (x, y) = self.place((r.x, r.y));
        Rect::new(x, y, r.width * self.zoom, r.height * self.zoom)
    }
}

/// Two are the same when they show the same.
impl PartialEq for Canvas {
    fn eq(&self, other: &Canvas) -> bool {
        (self.width, self.height, &self.pixels) == (other.width, other.height, &other.pixels)
    }
}

/// Letters that were drawn already, by character, size and the part of a pixel where they begin
#[derive(Default)]
struct Letters {
    masks: HashMap<(char, u64, u8), Mask>,
    bytes: usize,
}

impl Clone for Letters {
    fn clone(&self) -> Letters {
        Letters::default()
    }
}

impl std::fmt::Debug for Letters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} letters", self.masks.len())
    }
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Result<Canvas, Error> {
        let pixels = vec![0; pixels(width, height)?];
        Ok(Canvas {
            width,
            height,
            pixels,
            clip: (0..width as usize, 0..height as usize),
            letters: Letters::default(),
            columns: vec![],
            camera: Camera { x: 0.0, y: 0.0, zoom: 1.0 },
        })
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

    /// From now on what is drawn is seen from here: the point `x`, `y` comes to the left upper corner, and everything is `zoom` times as
    /// big. `camera(0.0, 0.0, 1.0)` is the canvas itself again, for what stays on the screen. It moves shapes, pictures and text, and not
    /// `clip` or `clear`. Numbers that are no camera (not finite, or no zoom above 0) change nothing.
    pub fn camera(&mut self, x: f64, y: f64, zoom: f64) {
        if x.is_finite() && y.is_finite() && zoom.is_finite() && zoom > 0.0 {
            self.camera = Camera { x, y, zoom };
        }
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

    /// The same, of which only a part is inside of a shape
    fn part(&mut self, y: usize, xs: Range<usize>, color: Color, cover: f64) {
        let a = (f64::from(color.a) * cover.clamp(0.0, 1.0) + 0.5) as u8;
        self.run(y, xs, Color { a, ..color });
    }

    pub fn rect(&mut self, rect: Rect, color: Color) {
        self.round_rect(rect, 0.0, color);
    }

    /// A rectangle whose corners are quarters of a circle. The radius is at most half of the shorter side.
    pub fn round_rect(&mut self, rect: Rect, radius: f64, color: Color) {
        let (rect, radius) = (self.camera.rect(rect), radius * self.camera.zoom);
        let (left, top, right, bottom) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
        if radius.is_nan() {
            return;
        }
        let (xs, ys) = (touched(left, right, &self.clip.0), touched(top, bottom, &self.clip.1));
        let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0).max(0.0);
        // The pixels of a row that no corner and no side touches, between sides that are `round` further in
        let whole = |v: f64| v.clamp(xs.start as f64, xs.end as f64) as usize;
        let between = |round: f64| {
            let start = whole((left + round).ceil());
            start..whole((right - round).floor()).max(start)
        };
        // The same in every row of a rectangle with sharp corners
        let straight = between(0.0);
        for y in ys {
            let high = cover(y, top, bottom);
            // How far the middle of this row is above or below the straight part of the sides
            let middle = y as f64 + 0.5;
            let up = (top + radius - middle).max(middle - (bottom - radius)).max(0.0);
            let round = if up > 0.0 { radius } else { 0.0 };
            let inner = if round > 0.0 { between(round) } else { straight.clone() };
            self.part(y, inner.clone(), color, high);
            for x in (xs.start..inner.start).chain(inner.end..xs.end) {
                let middle = x as f64 + 0.5;
                let side = (left + round - middle).max(middle - (right - round));
                let mut full = cover(x, left, right) * high;
                if round > 0.0 && side > 0.0 {
                    full = full.min(radius + 0.5 - (side * side + up * up).sqrt());
                }
                self.part(y, x..x + 1, color, full);
            }
        }
    }

    pub fn circle(&mut self, x: f64, y: f64, radius: f64, color: Color) {
        let ((x, y), radius) = (self.camera.place((x, y)), radius * self.camera.zoom);
        if radius.is_nan() || radius <= 0.0 {
            return;
        }
        let radius = radius.min(FAR);
        // One that is smaller than a pixel is as faint as it is small.
        let most = (2.0 * radius).min(1.0);
        let (near, far) = (radius - 0.5, radius + 0.5);
        for row in touched(y - far, y + far, &self.clip.1) {
            let up = row as f64 + 0.5 - y;
            let half = |reach: f64| if reach > 0.0 { (reach * reach - up * up).max(0.0).sqrt() } else { 0.0 };
            let xs = touched(x - half(far), x + half(far), &self.clip.0);
            // Those that are inside with their whole circle around the middle
            let inner = span(x - half(near), x + half(near), &xs);
            self.part(row, inner.clone(), color, most);
            for column in (xs.start..inner.start).chain(inner.end..xs.end) {
                let side = column as f64 + 0.5 - x;
                self.part(row, column..column + 1, color, (far - (side * side + up * up).sqrt()).clamp(0.0, 1.0) * most);
            }
        }
    }

    /// A line from the middle of one pixel to the middle of another, both painted: so whole numbers give sharp lines. It is never thinner
    /// than one pixel.
    pub fn line(&mut self, from: (f64, f64), to: (f64, f64), width: f64, color: Color) {
        if width.is_nan() {
            return;
        }
        let camera = self.camera;
        let half = (width * camera.zoom).clamp(1.0, FAR) / 2.0;
        let middle = |(x, y): (f64, f64)| camera.place((x + 0.5, y + 0.5));
        let Some(((ax, ay), (bx, by))) = shorten(middle(from), middle(to)) else { return };
        let (dx, dy) = (bx - ax, by - ay);
        let length = (dx * dx + dy * dy).sqrt();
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
        let camera = self.camera;
        let seen: Vec<(f64, f64)> = corners.iter().map(|&corner| camera.place(corner)).collect();
        self.fill(&seen, color);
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
        let left = near.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let right = near.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let xs = touched(left, right, &self.clip.0);
        if xs.is_empty() {
            return;
        }
        let (first, wide) = (xs.start, xs.len());
        let (mut next, mut active) = (0, vec![]);
        // How much more of each pixel is inside than of the one before it
        let mut more = vec![0.0; wide + 1];
        for row in touched(top, bottom, &self.clip.1) {
            let (y, end) = (row as f64, (row + 1) as f64);
            while next < sides.len() && sides[next].0 .1 < end {
                active.push(sides[next]);
                next += 1;
            }
            active.retain(|side| side.1 .1 > y);
            for &((ax, ay), (bx, by), down) in &active {
                let (from, to) = (ay.max(y), by.min(end));
                let at = |y: f64| ax + (y - ay) / (by - ay) * (bx - ax) - first as f64;
                side(&mut more, at(from), at(to), (to - from) * f64::from(down));
            }
            let (mut at, mut inside) = (0, 0.0);
            while at < wide {
                let start = at;
                inside += std::mem::take(&mut more[at]);
                at += 1;
                while at < wide && more[at] == 0.0 {
                    at += 1;
                }
                self.part(row, first + start..first + at, color, f64::abs(inside));
            }
            more[wide] = 0.0;
        }
    }

    /// The whole image in its own size, with its left upper corner here
    pub fn image(&mut self, image: &Image, x: f64, y: f64) {
        if self.camera.zoom != 1.0 {
            let (width, height) = (f64::from(image.width), f64::from(image.height));
            return self.image_part(image, Rect::new(0.0, 0.0, width, height), Rect::new(x, y, width, height), false);
        }
        let (x, y) = self.camera.place((x, y));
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
            for (to, &color) in self.pixels[y * row..][xs.clone()].iter_mut().zip(line.as_chunks().0.iter().skip(left)) {
                put(to, color);
            }
        }
    }

    /// A part of the image, made as big as `to`, and mirrored from left to right with `flip`. Each pixel is the one of the image that
    /// lies below its middle. What `from` has outside of the image stays empty.
    pub fn image_part(&mut self, image: &Image, from: Rect, to: Rect, flip: bool) {
        let to = self.camera.rect(to);
        let good = |r: &Rect| r.width > 0.0 && r.height > 0.0;
        if !good(&from) || !good(&to) {
            return;
        }
        let source = |pixel: usize, start: f64, size: f64, first: f64, length: f64, flip: bool, end: u32| {
            let part = (pixel as f64 + 0.5 - start) / size;
            let part = if flip { 1.0 - part } else { part };
            let at = inside(first + part * length, first, length);
            // Cutting off is `floor` for what is not below 0, without the call that `floor` is on some processors.
            (at >= 0.0 && at < f64::from(end)).then_some(at as usize)
        };
        let row = self.width as usize;
        // Which column of the image each column of the canvas shows, the same for all rows
        let mut columns = std::mem::take(&mut self.columns);
        columns.clear();
        columns.extend(
            span(to.x, to.x + to.width, &self.clip.0)
                .filter_map(|x| Some((x, source(x, to.x, to.width, from.x, from.width, flip, image.width)?))),
        );
        // As they are in the image, one beside the other: a sprite in its own size that is not mirrored
        let aside = columns.windows(2).all(|two| two[1].0 == two[0].0 + 1 && two[1].1 == two[0].1 + 1);
        let aside = columns.first().copied().filter(|_| aside);
        for y in span(to.y, to.y + to.height, &self.clip.1) {
            let Some(line) = source(y, to.y, to.height, from.y, from.height, false, image.height) else { continue };
            let line = image.rgba[line * image.width as usize * 4..][..image.width as usize * 4].as_chunks::<4>().0;
            let pixels = &mut self.pixels[y * row..][..row];
            match aside {
                Some((x, at)) => {
                    for (to, &color) in pixels[x..][..columns.len()].iter_mut().zip(&line[at..]) {
                        put(to, color);
                    }
                }
                None => {
                    for &(x, at) in &columns {
                        put(&mut pixels[x], line[at]);
                    }
                }
            }
        }
        self.columns = columns;
    }

    /// The same, turned by `angle` around the middle of `to`: in radians, and clockwise as it is seen. After `flip`, so a figure that
    /// looks to the left turns as one that looks to the right does. An angle that is no finite number paints nothing.
    pub fn image_turned(&mut self, image: &Image, from: Rect, to: Rect, flip: bool, angle: f64) {
        if angle == 0.0 {
            return self.image_part(image, from, to, flip);
        }
        let good = |r: &Rect| r.width > 0.0 && r.height > 0.0;
        if !angle.is_finite() || !good(&from) || !good(&to) {
            return;
        }
        let to = self.camera.rect(to);
        let (sin, cos) = turn(angle);
        let (half_wide, half_high) = (to.width / 2.0, to.height / 2.0);
        let (middle_x, middle_y) = (to.x + half_wide, to.y + half_high);
        // As far as a corner can be from the middle, to each side
        let reach_x = cos.abs() * half_wide + sin.abs() * half_high;
        let reach_y = sin.abs() * half_wide + cos.abs() * half_high;
        let xs = touched(middle_x - reach_x, middle_x + reach_x, &self.clip.0);
        let row = self.width as usize;
        for y in touched(middle_y - reach_y, middle_y + reach_y, &self.clip.1) {
            let down = y as f64 + 0.5 - middle_y;
            for x in xs.clone() {
                let right = x as f64 + 0.5 - middle_x;
                // Where this pixel lies in the picture before it was turned, from 0 to 1 across it and down it
                let across = (right * cos + down * sin + half_wide) / to.width;
                let along = (down * cos - right * sin + half_high) / to.height;
                if !((0.0..1.0).contains(&across) && (0.0..1.0).contains(&along)) {
                    continue;
                }
                let across = if flip { 1.0 - across } else { across };
                let (at_x, at_y) =
                    (inside(from.x + across * from.width, from.x, from.width), inside(from.y + along * from.height, from.y, from.height));
                if at_x >= 0.0 && at_x < f64::from(image.width) && at_y >= 0.0 && at_y < f64::from(image.height) {
                    let at = (at_y as usize * image.width as usize + at_x as usize) * 4;
                    put(&mut self.pixels[y * row + x], [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2], image.rgba[at + 3]]);
                }
            }
        }
    }

    /// Text with its left upper corner here. `size` is the height of a line, and below 1 there is nothing to see. It is sharpest when `y`
    /// is a whole number.
    pub fn text(&mut self, x: f64, y: f64, size: f64, text: &str, color: Color) {
        let ((x, y), size) = (self.camera.place((x, y)), size * self.camera.zoom);
        if !(x.is_finite() && y.is_finite()) || !(1.0..=MAX_TEXT).contains(&size) {
            return;
        }
        let (clip_x, clip_y) = (self.clip.0.clone(), self.clip.1.clone());
        let unit = size / font::HEIGHT;
        // Strokes and marks may go a little over the edges of the cell.
        let seen = |from: f64, to: f64, clip: &Range<usize>| {
            to + 2.0 * unit + 2.0 > clip.start as f64 && from - 2.0 * unit - 2.0 < clip.end as f64
        };
        for (line, letters) in text.split('\n').enumerate() {
            let top = y + line as f64 * size;
            if !seen(top, top + size, &clip_y) {
                if top > clip_y.end as f64 {
                    break;
                }
                continue;
            }
            for (at, c) in cells(letters) {
                let left = x + at * unit;
                if !seen(left, left + 9.0 * unit, &clip_x) {
                    if left > clip_x.end as f64 {
                        break;
                    }
                    continue;
                }
                self.letter(c, left, top, size, color);
            }
        }
    }

    /// One letter that is near the clip
    fn letter(&mut self, c: char, left: f64, top: f64, size: f64, color: Color) {
        // It begins at a quarter of a pixel, so there are not too many to keep.
        let quarter = |v: f64| (v * 4.0 + 0.5).floor() / 4.0;
        let (left, top) = (quarter(left), quarter(top));
        let (column, row) = (left.floor(), top.floor());
        let place = (left - column, top - row);
        let (column, row) = (column as i64, row as i64);
        let clip = |clip: &Range<usize>, start: i64| clip.start as i64 - start..clip.end as i64 - start;
        let (xs, ys) = (clip(&self.clip.0, column), clip(&self.clip.1, row));
        let drawn;
        let mask = if size <= KEPT.0 {
            let key = (c, size.to_bits(), (place.0 * 16.0 + place.1 * 4.0) as u8);
            if !self.letters.masks.contains_key(&key) {
                let mask = Mask::new(c, size, place, (-1000..1000, -1000..1000));
                // Some more for what the table needs itself
                let bytes = mask.full.len() + 100;
                if self.letters.bytes + bytes > KEPT.1 {
                    self.letters = Letters::default();
                }
                self.letters.bytes += bytes;
                self.letters.masks.insert(key, mask);
            }
            &self.letters.masks[&key]
        } else {
            drawn = Mask::new(c, size, place, (xs.clone(), ys.clone()));
            &drawn
        };
        let wide = (mask.xs.end - mask.xs.start) as usize;
        let xs = mask.xs.start.max(xs.start)..mask.xs.end.min(xs.end);
        if wide == 0 || xs.is_empty() {
            return;
        }
        for (y, full) in mask.ys.clone().zip(mask.full.chunks_exact(wide)).filter(|(y, _)| ys.contains(y)) {
            let start = (y + row) as usize * self.width as usize;
            let pixels = &mut self.pixels[start + (xs.start + column) as usize..start + (xs.end + column) as usize];
            for (pixel, full) in pixels.iter_mut().zip(&full[(xs.start - mask.xs.start) as usize..]) {
                match (u32::from(*full) * u32::from(color.a) + 127) / 255 {
                    0 => {}
                    a => *pixel = over(*pixel, Color { a: a as u8, ..color }),
                }
            }
        }
    }
}

/// A place in an image that was worked out for a part from `first` that is `length` long. The far side of the part belongs to what
/// comes after it in a sheet, and the middle of a pixel on the left edge of a mirrored place comes out there: it gets the last pixel.
fn inside(at: f64, first: f64, length: f64) -> f64 {
    if at >= first + length {
        (first + length).ceil() - 1.0
    } else {
        at
    }
}

/// The sine and the cosine of an angle, the same to the last bit on every computer, which those of the system are not. A quarter of a
/// turn, a half and three quarters are exact, so a picture turned by them keeps every pixel.
fn turn(angle: f64) -> (f64, f64) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let angle = angle % TAU;
    let quarters = (angle / FRAC_PI_2).round();
    // At most an eighth of a turn to each side, where the two sums below are exact enough after a few terms
    let rest = angle - quarters * FRAC_PI_2;
    let square = rest * rest;
    let (mut sin, mut cos, mut odd, mut even) = (rest, 1.0, rest, 1.0);
    for n in 1..9 {
        let twice = f64::from(2 * n);
        even *= -square / (twice * (twice - 1.0));
        odd *= -square / (twice * (twice + 1.0));
        cos += even;
        sin += odd;
    }
    match (quarters as i64).rem_euclid(4) {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

/// The width and height of a text that is drawn with this size
pub fn text_size(size: f64, text: &str) -> (f64, f64) {
    if !size.is_finite() || size <= 0.0 {
        return (0.0, 0.0);
    }
    let width = |line| cells(line).last().map_or(0.0, |(at, c)| at + font::advance(c));
    let widest = text.split('\n').map(width).fold(0.0, f64::max);
    (widest * size / font::HEIGHT, text.split('\n').count() as f64 * size)
}

/// The characters of a line and where each begins, in units of the font. A letter and a mark that follows it are one character.
fn cells(line: &str) -> impl Iterator<Item = (f64, char)> + '_ {
    /// Tabs go to the next multiple of this.
    const TAB: f64 = 24.0;
    let mut letters = line.chars().peekable();
    let mut at = 0.0;
    std::iter::from_fn(move || loop {
        let mut c = letters.next()?;
        while let Some(whole) = letters.peek().and_then(|mark| accents::join(c, *mark)) {
            letters.next();
            c = whole;
        }
        match c {
            '\t' => at = ((at / TAB).floor() + 1.0) * TAB,
            c if c.is_control() || ('\u{300}'..='\u{36f}').contains(&c) => {}
            c => {
                let start = at;
                at += font::advance(c);
                return Some((start, c));
            }
        }
    })
}

/// A piece of the side of a shape inside of one row. Right of it `height` more is inside, and of the pixels that it goes through a part.
fn side(more: &mut [f64], a: f64, b: f64, height: f64) {
    let (mut left, mut right, end) = (a.min(b), a.max(b), (more.len() - 1) as f64);
    if left >= end {
        return;
    }
    if right <= 0.0 {
        more[0] += height;
        return;
    }
    let along = right - left;
    let part = |from: f64, to: f64| if along > 0.0 { (to - from) / along * height } else { height };
    if left < 0.0 {
        more[0] += part(left, 0.0);
        left = 0.0;
    }
    right = right.min(end);
    let mut at = left as usize;
    loop {
        let (from, to) = (left.max(at as f64), right.min((at + 1) as f64));
        let here = part(from, to);
        let empty = (from + to) / 2.0 - at as f64;
        more[at] += here * (1.0 - empty);
        more[at + 1] += here * empty;
        at += 1;
        if at as f64 >= right {
            return;
        }
    }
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
