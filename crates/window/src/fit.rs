//! A picture of one size in a window of another: where it stands, and how its pixels are made bigger or smaller.

/// Where the picture stands in the window, in pixels of the screen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// As big as possible, in the middle, without changing its form
pub fn place(picture: (u32, u32), window: (u32, u32)) -> Place {
    let [pw, ph, ww, wh] = [picture.0, picture.1, window.0, window.1].map(u64::from);
    if pw == 0 || ph == 0 || ww == 0 || wh == 0 {
        return Place { x: 0, y: 0, width: 0, height: 0 };
    }
    let (width, height) = if pw * wh <= ph * ww { (((pw * wh + ph / 2) / ph).max(1), wh) } else { (ww, ((ph * ww + pw / 2) / pw).max(1)) };
    let (width, height) = (width.min(ww) as u32, height.min(wh) as u32);
    Place { x: (window.0 - width) / 2, y: (window.1 - height) / 2, width, height }
}

/// Which pixel a pixel of the screen shows, and how much of the next one, of 256
fn sources(from: usize, to: usize) -> Vec<(usize, u32)> {
    let source = |i: usize| {
        if to < from {
            return ((2 * i + 1) * from / (2 * to), 0);
        }
        let (at, end) = (i * from / to, (i + 1) * from);
        let border = (at + 1) * to;
        (at, if end > border { ((end - border) * 256 / from) as u32 } else { 0 })
    };
    (0..to).map(source).collect()
}

/// `part` of 256 of `b`, and the rest of `a`
fn mix(a: u32, b: u32, part: u32) -> u32 {
    let both = |mask: u32| ((a & mask) * (256 - part) + (b & mask) * part) >> 8 & mask;
    both(0x00FF_00FF) | ((a >> 8 & 255) * (256 - part) + (b >> 8 & 255) * part) & 0xFF00
}

/// Draws the picture into a window of this size, with black around it. A pixel that lies on a border shows both sides, each by its part:
/// so the picture is sharp and still has the same form at sizes such as one and a half.
pub fn scale(picture: &[u32], size: (u32, u32), window: (u32, u32), out: &mut Vec<u32>) {
    let at = place(size, window);
    let row = window.0 as usize;
    out.clear();
    out.resize(row * window.1 as usize, 0);
    if at.width == 0 || at.height == 0 {
        return;
    }
    let (width, left) = (size.0 as usize, at.x as usize);
    let columns = sources(width, at.width as usize);
    let stretch = |y: usize, line: &mut Vec<u32>| {
        let from = &picture[y * width..][..width];
        line.clear();
        line.extend(columns.iter().map(|&(x, part)| if part == 0 { from[x] } else { mix(from[x], from[x + 1], part) }));
    };
    // The two rows of the picture that were made last
    let (mut upper, mut lower) = ((usize::MAX, vec![]), (usize::MAX, vec![]));
    for (i, (y, part)) in sources(size.1 as usize, at.height as usize).into_iter().enumerate() {
        if upper.0 != y {
            std::mem::swap(&mut upper, &mut lower);
            if upper.0 != y {
                stretch(y, &mut upper.1);
                upper.0 = y;
            }
        }
        let line = &mut out[(at.y as usize + i) * row + left..][..at.width as usize];
        if part == 0 {
            line.copy_from_slice(&upper.1);
            continue;
        }
        if lower.0 != y + 1 {
            stretch(y + 1, &mut lower.1);
            lower.0 = y + 1;
        }
        line.iter_mut().zip(&upper.1).zip(&lower.1).for_each(|((to, a), b)| *to = mix(*a, *b, part));
    }
}
