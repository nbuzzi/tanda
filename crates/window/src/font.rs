//! The letters that `text` draws: strokes of a round pen, from `letters.txt`, at any size. docs/decisions/011-windows-and-drawing.md says
//! why they are not a font file. Only sums, products and square roots are used, so they are the same on every computer.
use crate::accents;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

/// The height of a line in units, and the thickness of the pen is one of them.
pub const HEIGHT: f64 = 12.0;
/// How many pieces a bend is drawn with. At a size of 1000 pixels it is still less than half a pixel wrong.
const PIECES: u32 = 10;
/// Where the middle of the pen is on capitals, small letters, the line, and below it
const LINES: [f64; 4] = [3.5, 5.5, 9.5, 11.5];

type Point = (f64, f64);

#[derive(Default, Clone)]
struct Letter {
    advance: f64,
    /// Each goes straight from point to point. One with a single point is a dot.
    strokes: Vec<Vec<Point>>,
}

struct Font {
    letters: HashMap<char, Letter>,
    marks: HashMap<char, Letter>,
}

fn font() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| {
        let mut parts: [HashMap<char, Letter>; 3] = Default::default();
        let mut part = 0;
        for line in include_str!("letters.txt").lines() {
            let mut chars = line.chars();
            match chars.next() {
                None => part += 1,
                // The words at the beginning
                Some(_) if part == 0 => {}
                Some(c) => {
                    parts[part].insert(c, read(chars.as_str(), part == 1));
                }
            }
        }
        let [_, letters, marks] = parts;
        Font { letters, marks }
    })
}

fn read(text: &str, wide: bool) -> Letter {
    let (advance, strokes) = if wide { text.trim().split_once(' ').unwrap_or((text.trim(), "")) } else { ("0", text) };
    let strokes = strokes.split(" / ").map(str::trim).filter(|s| !s.is_empty()).map(stroke).collect();
    Letter { advance: advance.parse().unwrap_or_default(), strokes }
}

fn middle(a: Point, b: Point) -> Point {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

fn stroke(text: &str) -> Vec<Point> {
    let closed = text.starts_with('@');
    let point = |word: &str| {
        let bend = word.starts_with('(');
        let (x, y) = word.trim_matches(['(', ')']).split_once(',').unwrap_or_default();
        (bend, (x.parse().unwrap_or_default(), y.parse().unwrap_or_default()))
    };
    let mut points: Vec<(bool, Point)> = text.trim_start_matches('@').split_whitespace().map(point).collect();
    if let (true, Some(first), Some(last)) = (closed, points.first(), points.last()) {
        let start = (false, middle(first.1, last.1));
        points.insert(0, start);
        points.push(start);
    }
    let mut line: Vec<Point> = vec![];
    let mut bend: Option<Point> = None;
    let mut curve = |by: Option<Point>, to: Point| {
        if let (Some(by), Some(&from)) = (by, line.last()) {
            line.extend((1..PIECES).map(|i| {
                let (t, u) = (f64::from(i) / f64::from(PIECES), f64::from(PIECES - i) / f64::from(PIECES));
                let at = |a: f64, b: f64, c: f64| u * u * a + 2.0 * u * t * b + t * t * c;
                (at(from.0, by.0, to.0), at(from.1, by.1, to.1))
            }));
        }
        line.push(to);
    };
    for (bends, at) in points {
        match (bends, bend) {
            (false, by) => {
                curve(by, at);
                bend = None;
            }
            (true, by) => {
                if let Some(by) = by {
                    curve(Some(by), middle(by, at));
                }
                bend = Some(at);
            }
        }
    }
    line
}

/// The letter without its mark, and the mark
fn apart(c: char) -> Option<(&'static Letter, Option<char>)> {
    let font = font();
    let letter = |c: char| font.letters.get(if c == '\u{a0}' { &' ' } else { &c });
    if let Some(whole) = letter(c) {
        return Some((whole, None));
    }
    let (base, mark) = accents::split(c)?;
    let base = match base {
        'i' if !below(mark) => 'ı',
        'j' => 'ȷ',
        other => other,
    };
    Some((letter(base)?, Some(mark)))
}

fn below(mark: char) -> bool {
    matches!(mark, '\u{326}'..='\u{328}')
}

/// How far a character goes to the right, in units
pub fn advance(c: char) -> f64 {
    apart(c).map_or(5.7, |(letter, _)| letter.advance)
}

/// The strokes of a character. One that is not here is an empty box, so that it is seen that something is missing.
pub fn strokes(c: char) -> Vec<Vec<Point>> {
    let Some((letter, mark)) = apart(c) else {
        return vec![vec![(1.0, 3.5), (4.7, 3.5), (4.7, 9.5), (1.0, 9.5), (1.0, 3.5)]];
    };
    let mut strokes = letter.strokes.clone();
    if let Some((mark, sign)) = mark.and_then(|mark| Some((mark, font().marks.get(&mark)?))) {
        let all = || letter.strokes.iter().flatten();
        let most = |of: fn(f64, f64) -> f64, start: f64| all().fold(start, |x, p| of(x, p.0));
        let x = (most(f64::min, f64::INFINITY) + most(f64::max, f64::NEG_INFINITY)) / 2.0;
        let small = all().all(|p| p.1 >= 5.0);
        let y = if below(mark) { 0.0 } else { 1.6 + if small { 1.8 } else { 0.0 } };
        strokes.extend(sign.strokes.iter().map(|s| s.iter().map(|p| (p.0 + x, p.1 + y)).collect()));
    }
    strokes
}

/// How full each pixel of a letter is, 255 for all of it, row by row
pub struct Mask {
    pub xs: Range<i64>,
    pub ys: Range<i64>,
    pub full: Vec<u8>,
}

impl Mask {
    /// A character of this size whose cell begins at `x` and `y`, both from 0 to 1. Only what lies inside of `within` is drawn.
    pub fn new(c: char, size: f64, (x, y): Point, within: (Range<i64>, Range<i64>)) -> Mask {
        let unit = size / HEIGHT;
        // Thinner than a pixel it would only be gray.
        let pen = unit.max((2.0 * unit).min(1.0));
        // The edges of the pen that lie on a line are moved to whole pixels.
        let base = (10.0 * unit + 0.5).floor();
        let whole = |units: f64| (units * unit + 0.5).floor();
        let rows = [base - whole(7.0) + pen / 2.0, base - whole(5.0) + pen / 2.0, base - pen / 2.0, base + whole(2.0) - pen / 2.0];
        let row = |at: f64| match LINES.iter().position(|line| at <= *line) {
            Some(0) => rows[0] + (at - LINES[0]) * unit,
            Some(i) => rows[i - 1] + (at - LINES[i - 1]) * (rows[i] - rows[i - 1]) / (LINES[i] - LINES[i - 1]),
            None => rows[3] + (at - LINES[3]) * unit,
        };
        let strokes: Vec<Vec<Point>> = strokes(c).iter().map(|s| s.iter().map(|p| (x + p.0 * unit, y + row(p.1))).collect()).collect();
        // The distance at which a pixel is empty. A dot is a little bigger than the pen.
        let reach = |stroke: &[Point]| if stroke.len() == 1 { pen * 0.62 + 0.5 } else { pen / 2.0 + 0.5 };
        let around = |of: fn(&Point) -> f64, within: &Range<i64>| {
            let ends = strokes.iter().flat_map(|s| s.iter().flat_map(|p| [of(p) - reach(s), of(p) + reach(s)]));
            let (low, high) = ends.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
            part(low, high, within)
        };
        let (xs, ys) = (around(|p| p.0, &within.0), around(|p| p.1, &within.1));
        let wide = (xs.end - xs.start) as usize;
        let mut full = vec![0; wide * (ys.end - ys.start) as usize];
        for stroke in &strokes {
            let reach = reach(stroke);
            for i in 0..stroke.len().max(2) - 1 {
                let (a, b) = (stroke[i], stroke[(i + 1).min(stroke.len() - 1)]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let length = dx * dx + dy * dy;
                let columns = part(a.0.min(b.0) - reach, a.0.max(b.0) + reach, &xs);
                for y in part(a.1.min(b.1) - reach, a.1.max(b.1) + reach, &ys) {
                    let line = (y - ys.start) as usize * wide;
                    for x in columns.clone() {
                        let (px, py) = (x as f64 + 0.5 - a.0, y as f64 + 0.5 - a.1);
                        // The nearest point of this piece
                        let along = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
                        let (px, py) = (px - along * dx, py - along * dy);
                        let cover = (reach - (px * px + py * py).sqrt()).clamp(0.0, 1.0);
                        let pixel = &mut full[line + (x - xs.start) as usize];
                        *pixel = (*pixel).max((cover * 255.0 + 0.5) as u8);
                    }
                }
            }
        }
        Mask { xs, ys, full }
    }
}

/// The pixels that are touched between two places
fn part(from: f64, to: f64, within: &Range<i64>) -> Range<i64> {
    let start = (from.floor() as i64).clamp(within.start, within.end.max(within.start));
    start..(to.ceil() as i64).clamp(start, within.end.max(start))
}

#[cfg(test)]
pub fn known() -> impl Iterator<Item = (char, usize)> {
    font().letters.iter().chain(&font().marks).map(|(c, letter)| (*c, letter.strokes.len()))
}
