//! draw SECONDS SEED: random shapes against a slow and simple second drawing, one pixel at a time. Then wild numbers, for panics only.
use std::time::{Duration, Instant};
use tanda_window::*;
use x::Rng;
const W: u32 = 40;
const H: u32 = 30;
const OLD: Color = Color::rgb(9, 60, 200);

fn num(r: &mut Rng) -> f64 {
    match r.below(6) {
        0 => r.below(60) as f64 - 10.0,
        1 => (r.below(240) as f64 - 40.0) / 4.0,
        2 => (r.below(600) as f64) / 7.0 - 20.0,
        3 => (r.next() as i32) as f64 / 1e3,
        _ => (r.next() % 1_000_000) as f64 / 1e4 - 30.0,
    }
}
fn wild(r: &mut Rng) -> f64 {
    const N: [f64; 26] = [0.0, -0.0, 0.5, 1.0, -1.0, 7.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, f64::MIN_POSITIVE, 5e-324, 1e9, -1e9, 1e15, -1e18, 1e300, -1e300, 2147483647.5, -2147483648.5, 4294967296.0, 9007199254740993.0, 1e154, -1e154, 39.5];
    match r.below(5) { 0 => f64::from_bits(r.next()), 1 => num(r), _ => N[r.below(N.len())] }
}
fn mixed(low: Color, c: Color) -> Color {
    let m = |l: u8, h: u8| ((h as f64 * c.a as f64 + l as f64 * (255 - c.a as i32) as f64) / 255.0).round() as u8;
    Color::rgb(m(low.r, c.r), m(low.g, c.g), m(low.b, c.b))
}

fn main() {
    let a: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
    let mut r = Rng(a[1]);
    let end = Instant::now() + Duration::from_secs(a[0]);
    let (mut rounds, mut wrong, mut panics, mut wilds, mut edge) = ([0u64; 6], [0u64; 6], 0u64, 0u64, 0u64);
    let image = { let mut b = vec![0; 7 * 5 * 4]; b.iter_mut().for_each(|b| *b = r.next() as u8); for p in b.chunks_mut(4) { if p[3] < 80 { p[3] = 0 } else if p[3] > 180 { p[3] = 255 } } b };
    let picture = Image::from_rgba(7, 5, image.clone()).unwrap();
    while Instant::now() < end {
        let clip = (!r.one_in(3)).then(|| Rect::new(num(&mut r), num(&mut r), num(&mut r), num(&mut r)));
        let color = Color::rgba(r.next() as u8, r.next() as u8, r.next() as u8, [255, 0, 128, r.next() as u8][r.below(4)]);
        let mut c = Canvas::new(W, H).unwrap();
        c.clear(OLD);
        c.clip(clip);
        let n: Vec<f64> = (0..12).map(|_| num(&mut r)).collect();
        let kind = r.below(6);
        // Some(color to mix) when painted, None when not, and Err when it is too close to an edge to say
        let corners: Vec<(f64, f64)> = (0..3 + r.below(4)).map(|i| (n[i * 2 % 12], n[(i * 2 + 1) % 12])).collect();
        let flip = r.one_in(2);
        match kind {
            0 => c.rect(Rect::new(n[0], n[1], n[2], n[3]), color),
            1 => c.circle(n[0], n[1], n[2], color),
            2 => c.polygon(&corners, color).unwrap(),
            3 => c.line((n[0], n[1]), (n[2], n[3]), n[4], color),
            4 => c.image(&picture, n[0], n[1]),
            _ => c.image_part(&picture, Rect::new(n[0] / 4.0, n[1] / 4.0, n[2] / 4.0, n[3] / 4.0), Rect::new(n[4], n[5], n[6], n[7]), flip),
        }
        let inside = |x: f64, y: f64, r: &Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        let winding = |ps: &[(f64, f64)], x: f64, y: f64| -> Result<bool, ()> {
            let mut w = 0;
            for i in 0..ps.len() {
                let (a, b) = (ps[i], ps[(i + 1) % ps.len()]);
                let cross = (b.0 - a.0) * (y - a.1) - (x - a.0) * (b.1 - a.1);
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                if len > 0.0 && (cross / len).abs() < 1e-6 { return Err(()); }
                if a.1 <= y && b.1 > y && cross > 0.0 { w += 1; } else if b.1 <= y && a.1 > y && cross < 0.0 { w -= 1; }
            }
            Ok(w != 0)
        };
        let texel = |x: f64, y: f64, from: Rect, to: Rect, flip: bool| -> Result<Option<Color>, ()> {
            if !(from.width > 0.0 && from.height > 0.0 && to.width > 0.0 && to.height > 0.0) || !inside(x, y, &to) { return Ok(None); }
            let mut u = (x - to.x) / to.width; if flip { u = 1.0 - u; }
            let (u, v) = (from.x + u * from.width, from.y + (y - to.y) / to.height * from.height);
            if (u - u.round()).abs() < 1e-9 || (v - v.round()).abs() < 1e-9 { return Err(()); }
            if u < 0.0 || v < 0.0 || u >= 7.0 || v >= 5.0 { return Ok(None); }
            let p = &image[(v as usize * 7 + u as usize) * 4..][..4];
            Ok(Some(Color::rgba(p[0], p[1], p[2], p[3])))
        };
        let mut miss = None;
        for py in 0..H { for px in 0..W {
            let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
            let want = if clip.as_ref().is_some_and(|k| !inside(x, y, k)) { Ok(None) } else { match kind {
                0 => Ok(inside(x, y, &Rect::new(n[0], n[1], n[2], n[3])).then_some(color)),
                1 => { let d = (x - n[0]).hypot(y - n[1]); if n[2] > 0.0 && (d - n[2]).abs() < 1e-6 { Err(()) } else { Ok((n[2] > 0.0 && d < n[2]).then_some(color)) } }
                2 => winding(&corners, x, y).map(|w| w.then_some(color)),
                3 => {
                    let h = n[4].max(1.0) / 2.0; let (a, b) = ((n[0] + 0.5, n[1] + 0.5), (n[2] + 0.5, n[3] + 0.5));
                    let l = (b.0 - a.0).hypot(b.1 - a.1); let (ux, uy) = if l > 0.0 { ((b.0 - a.0) / l, (b.1 - a.1) / l) } else { (1.0, 0.0) };
                    let (t, s) = ((x - a.0) * ux + (y - a.1) * uy, (x - a.0) * uy - (y - a.1) * ux);
                    let d = (s.abs() - h).max(-h - t).max(t - l - h);
                    if d.abs() < 1e-6 { Err(()) } else { Ok((d < 0.0).then_some(color)) }
                }
                4 => texel(x, y, Rect::new(0.0, 0.0, 7.0, 5.0), Rect::new(n[0], n[1], 7.0, 5.0), false),
                _ => texel(x, y, Rect::new(n[0] / 4.0, n[1] / 4.0, n[2] / 4.0, n[3] / 4.0), Rect::new(n[4], n[5], n[6], n[7]), flip),
            } };
            match want { Err(()) => edge += 1, Ok(w) => { let w = w.map_or(OLD, |w| mixed(OLD, w)); if c.get(px, py) != Some(w) && miss.is_none() { miss = Some((px, py, w, c.get(px, py))); } } }
        } }
        rounds[kind] += 1;
        if let Some(m) = miss { wrong[kind] += 1; if wrong[kind] <= 3 { println!("WRONG kind {kind} clip {clip:?} numbers {n:?} corners {corners:?} flip {flip}: {m:?}"); } }

        // Wild numbers: nothing outside of the clip changes, and nothing panics
        for _ in 0..20 {
            wilds += 1;
            let v: Vec<f64> = (0..12).map(|_| wild(&mut r)).collect();
            let s = r.next();
            let got = std::panic::catch_unwind(|| {
                let mut c = Canvas::new(W, H).unwrap(); c.clear(OLD);
                let k = Rect::new(5.0, 6.0, 20.0, 10.0);
                c.clip(Some(if s % 3 == 0 { Rect::new(v[8], v[9], v[10], v[11]) } else { k }));
                match s / 3 % 7 {
                    0 => c.rect(Rect::new(v[0], v[1], v[2], v[3]), Color::WHITE), 1 => c.circle(v[0], v[1], v[2], Color::WHITE),
                    2 => c.polygon(&[(v[0], v[1]), (v[2], v[3]), (v[4], v[5]), (v[6], v[7])], Color::WHITE).unwrap(),
                    3 => c.line((v[0], v[1]), (v[2], v[3]), v[4], Color::WHITE),
                    4 => c.image_part(&picture, Rect::new(v[0], v[1], v[2], v[3]), Rect::new(v[4], v[5], v[6], v[7]), s & 1 == 0),
                    5 => { c.text(v[0], v[1], v[2], "añ\n\t|\u{301}\u{300}x\r\0Ǩ", Color::WHITE); text_size(v[2], "a\u{301}\n"); }
                    _ => c.image(&picture, v[0], v[1]),
                }
                s % 3 == 0 || (0..H).all(|y| (0..W).all(|x| (5..25).contains(&x) && (6..16).contains(&y) || c.get(x, y) == Some(OLD)))
            });
            match got { Err(_) => { panics += 1; println!("PANIC {v:?} {s}"); } Ok(false) => { println!("OUTSIDE {v:?} {s}"); panics += 1; } _ => {} }
        }
    }
    println!("rect circle polygon line image image_part: rounds {rounds:?}, wrong {wrong:?}; {edge} pixels too close to an edge; {wilds} wild, {panics} bad");
    // A window that changes its size while the program draws
    let options = Options { size: Size::Follow, rate: 1000, ..Options::new("", 50, 50) };
    let (mut w, remote) = Window::without_screen(options).unwrap();
    for i in 0..3000 {
        if r.one_in(2) { remote.send(Event::Resized { width: r.below(300) as u32, height: r.below(300) as u32 }); }
        let v: Vec<f64> = (0..5).map(|_| num(&mut r) * 5.0).collect();
        w.canvas().clip(Some(Rect::new(v[0], v[1], v[2], v[3])));
        w.canvas().circle(v[0], v[1], v[2], Color::WHITE);
        w.canvas().text(v[1], v[2], v[3].abs(), "hello", Color::WHITE);
        if i % 7 == 0 { w.show().unwrap(); } else { w.pump().unwrap(); }
    }
    println!("3000 changes of size while drawing: fine");
    for (far, extra) in [(1e6, 5.0), (1e7, 5.0), (1e8, 5.0), (1e9, 5.0)] {
        let mut c = Canvas::new(200, 9).unwrap();
        c.circle(100.0, -far, far + extra, Color::WHITE);
        let got: Vec<usize> = (0..9).map(|y| (0..200).filter(|x| c.get(*x, y) == Some(Color::WHITE)).count()).collect();
        let right: Vec<usize> = (0..9).map(|y| { let d = extra - y as f64 - 0.5; if d <= 0.0 { return 0 } let half = (d * (2.0 * far + y as f64 + 0.5 + extra)).sqrt(); (0..200).filter(|x| (*x as f64 + 0.5 - 100.0).abs() < half).count() }).collect();
        println!("circle with its middle {far:e} above and radius {far:e} + {extra}: row lengths {got:?}, right {right:?}");
    }
}
