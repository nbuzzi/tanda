//! model SECONDS SEED: smooth shapes against exact areas of a second, simple drawing; text against itself; wild numbers.
//! model hash N: one number for N random pictures, wild numbers too. model cost: the dearest single calls.
use std::time::{Duration, Instant};
use tanda_window::*;
use x::Rng;
const W: u32 = 40;
const H: u32 = 30;
type P = (f64, f64);
fn num(r: &mut Rng) -> f64 {
    match r.below(6) { 0 => r.below(60) as f64 - 10.0, 1 => (r.below(240) as f64 - 40.0) / 4.0, 2 => r.below(600) as f64 / 7.0 - 20.0, 3 => (r.next() as i32) as f64 / 1e3, _ => (r.next() % 1_000_000) as f64 / 1e4 - 30.0 }
}
fn wild(r: &mut Rng) -> f64 {
    const N: [f64; 26] = [0.0, -0.0, 0.5, 1.0, -1.0, 7.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, f64::MIN_POSITIVE, 5e-324, 1e9, -1e9, 1e15, -1e18, 1e300, -1e300, 2147483647.5, -2147483648.5, 4294967296.0, 9007199254740993.0, 1e154, -1e154, 39.5];
    match r.below(5) { 0 => f64::from_bits(r.next()), 1 => num(r), _ => N[r.below(N.len())] }
}
/// The signed area of the polygon inside of one pixel: cut at four lines, then the sum of the corners
fn area(ps: &[P], px: f64, py: f64) -> f64 {
    let mut v: Vec<P> = ps.iter().map(|p| (p.0 - px, p.1 - py)).collect();
    for side in 0..4 {
        let d = |p: P| match side { 0 => p.0, 1 => 1.0 - p.0, 2 => p.1, _ => 1.0 - p.1 };
        let mut o = vec![];
        for i in 0..v.len() { let (a, b) = (v[i], v[(i + 1) % v.len()]); let (da, db) = (d(a), d(b));
            if da >= 0.0 { o.push(a) }
            if (da >= 0.0) != (db >= 0.0) { let t = da / (da - db); o.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)); } }
        v = o;
    }
    (0..v.len()).map(|i| { let (a, b) = (v[i], v[(i + 1) % v.len()]); a.0 * b.1 - b.0 * a.1 }).sum::<f64>() / 2.0
}
/// The area of a rectangle with round corners inside of one pixel, from 200 thin rows. A circle is one with nothing straight.
fn round(l: f64, t: f64, r: f64, b: f64, rad: f64, px: f64, py: f64) -> f64 {
    (0..200).map(|i| { let y = py + (i as f64 + 0.5) / 200.0; if y < t || y > b { return 0.0 }
        let up = (t + rad - y).max(y - (b - rad)).max(0.0); let inset = rad - (rad * rad - up * up).max(0.0).sqrt();
        ((r - inset).min(px + 1.0) - (l + inset).max(px)).max(0.0) }).sum::<f64>() / 200.0
}
fn text(r: &mut Rng) -> String {
    const S: [&str; 14] = ["a", "g", "W", "ñ", "Ş", "8", "@", ".", " ", "\t", "\n", "e\u{301}", "字", "|"];
    (0..1 + r.below(8)).map(|_| S[r.below(14)]).collect()
}
fn any(c: &mut Canvas, r: &mut Rng, n: fn(&mut Rng) -> f64, pic: &Image) {
    let v: Vec<f64> = (0..12).map(|_| n(r)).collect();
    let k = Color::rgba(r.next() as u8, r.next() as u8, r.next() as u8, [255, 120, r.next() as u8][r.below(3)]);
    match r.below(8) {
        0 => c.rect(Rect::new(v[0], v[1], v[2], v[3]), k), 1 => c.circle(v[0], v[1], v[2], k), 2 => c.round_rect(Rect::new(v[0], v[1], v[2], v[3]), v[4], k),
        3 => c.polygon(&(0..6).map(|i| (v[i * 2], v[i * 2 + 1])).collect::<Vec<_>>(), k).unwrap(), 4 => c.line((v[0], v[1]), (v[2], v[3]), v[4], k),
        5 => c.image(pic, v[0], v[1]), 6 => c.image_part(pic, Rect::new(v[0] / 4.0, v[1] / 4.0, v[2] / 4.0, v[3] / 4.0), Rect::new(v[4], v[5], v[6], v[7]), r.one_in(2)),
        _ => { let t = text(r); c.text(v[0], v[1], v[2], &t, k) }
    }
}
fn picture(r: &mut Rng) -> Image { Image::from_rgba(7, 5, (0..140).map(|_| r.next() as u8).collect()).unwrap() }

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "hash" {
        let (mut r, mut h) = (Rng(77), 0xcbf29ce484222325u64); let pic = picture(&mut r);
        for i in 0..a[1].parse::<u32>().unwrap() { let mut c = Canvas::new(97, 61).unwrap();
            for _ in 0..12 { any(&mut c, &mut r, if i % 3 == 0 { wild } else { num }, &pic); }
            for p in c.pixels() { h = (h ^ *p as u64).wrapping_mul(0x100000001b3); } }
        return println!("hash of {} pictures: {h:016x}", a[1]);
    }
    if a[0] == "cost" {
        let mut c = Canvas::new(6000, 6000).unwrap();
        let mut t = |name: &str, f: &mut dyn FnMut(&mut Canvas)| { let s = Instant::now(); f(&mut c); println!("{name:60} {:?}", s.elapsed()); };
        t("clear", &mut |c| c.clear(Color::WHITE)); t("clear with alpha", &mut |c| c.clear(Color::rgba(1, 2, 3, 9)));
        for (s, x) in [("@", -10000.0), ("@", 0.0), ("8", 0.0), ("S", 0.0)] { for size in [201.0, 6000.0, 12000.0, 30000.0, 100000.0] { t(&format!("text {s} size {size} at {x}"), &mut |c| c.text(x, 0.0, size, s, Color::WHITE)); } }
        let full = |size: f64| { let line = "@".repeat((6000.0 / size * 1.5) as usize + 1); vec![line; (6000.0 / size) as usize + 1].join("\n") };
        for size in [1.0, 4.0, 12.0, 199.0, 201.0, 600.0, 3000.0] { let s = full(size); t(&format!("a canvas full of @, size {size}, {} letters", s.len()), &mut |c| c.text(0.0, 0.0, size, &s, Color::WHITE)); }
        let s = "@".repeat(3_000_000); t("3 million letters left of the canvas", &mut |c| c.text(-1e9, 0.0, 12.0, &s, Color::WHITE));
        let s = "a\n".repeat(3_000_000); t("3 million lines above it", &mut |c| c.text(0.0, -1e9, 12.0, &s, Color::WHITE));
        for (n, f) in [("polygon of 4096 corners, side to side", (|i| (if i % 2 == 0 { 0.0 } else { 6000.0 }, i as f64 * 1.46)) as fn(usize) -> P), ("polygon of 4096 corners, up and down", |i| (i as f64 * 1.46, if i % 2 == 0 { 0.0 } else { 6000.0 })), ("polygon of 4096 corners, all through all", |i| ((i * 2654435761 % 6000) as f64, (i * 40503 % 6000) as f64)), ("the same, 1e9 wide", |i| ((i * 2654435761 % 6000) as f64 * 1e6 - 3e9, (i * 40503 % 6000) as f64 * 1e6 - 3e9))] {
            let p: Vec<P> = (0..4096).map(f).collect(); t(n, &mut |c| c.polygon(&p, Color::WHITE).unwrap()); }
        t("circle", &mut |c| c.circle(3000.0, 3000.0, 3000.0, Color::WHITE)); t("circle 1e9", &mut |c| c.circle(0.0, 0.0, 1e300, Color::WHITE));
        t("round_rect, all corners", &mut |c| c.round_rect(Rect::new(0.0, 0.0, 6000.0, 6000.0), 1e9, Color::WHITE)); t("line 1e300", &mut |c| c.line((-1e300, -1e300), (1e300, 1e300), 1e300, Color::WHITE));
        return;
    }
    let mut r = Rng(a[1].parse().unwrap()); let end = Instant::now() + Duration::from_secs(a[0].parse().unwrap());
    let mut worst = std::collections::BTreeMap::<String, (f64, u64, u64, String)>::new();
    let (mut texts, mut bad, mut wilds, mut panics) = (0u64, 0u64, 0u64, 0u64); let pic = picture(&mut r);
    let old = Color::rgb(9, 60, 200);
    while Instant::now() < end {
        let n: Vec<f64> = (0..12).map(|_| num(&mut r)).collect(); let mut c = Canvas::new(W, H).unwrap(); let k = Color::WHITE;
        let corners: Vec<P> = (0..3 + r.below(4)).map(|i| (n[i * 2 % 12], n[(i * 2 + 1) % 12])).collect();
        let kind = r.below(5); let small = r.one_in(2); let rad = if small { n[2].abs() % 6.0 } else { n[2] };
        let size = |v: f64| if v <= 0.0 { "none" } else if v < 0.5 { "under 0.5" } else if v < 1.0 { "0.5 to 1" } else if v < 2.0 { "1 to 2" } else if v < 5.0 { "2 to 5" } else { "5 and more" };
        let lines = { let h = n[4].max(1.0) / 2.0; let (a, b) = ((n[0] + 0.5, n[1] + 0.5), (n[2] + 0.5, n[3] + 0.5)); let l = (b.0 - a.0).hypot(b.1 - a.1); let (x, y) = if l > 0.0 { ((b.0 - a.0) / l * h, (b.1 - a.1) / l * h) } else { (h, 0.0) };
            [(a.0 - x + y, a.1 - y - x), (b.0 + x + y, b.1 + y - x), (b.0 + x - y, b.1 + y + x), (a.0 - x - y, a.1 - y + x)] };
        let rr = n[4].min(n[2] / 2.0).min(n[3] / 2.0).max(0.0);
        let name = match kind {
            0 => { c.rect(Rect::new(n[0], n[1], n[2], n[3]), k); "rect".into() }
            1 => { c.circle(n[0], n[1], rad, k); format!("circle, radius {}", size(rad)) }
            2 => { c.polygon(&corners, k).unwrap(); if corners.len() == 3 { "triangle".into() } else { "polygon that may cross itself".into() } }
            3 => { c.line((n[0], n[1]), (n[2], n[3]), n[4], k); "line".into() }
            _ => { c.round_rect(Rect::new(n[0], n[1], n[2], n[3]), n[4], k); let thin = n[2].min(n[3]); format!("round_rect, side {}, radius {}", size(thin), size(rr)) }
        };
        let e = worst.entry(name).or_insert((0.0, 0, 0, String::new())); e.1 += 1;
        for y in 0..H { for x in 0..W { let (px, py) = (x as f64, y as f64);
            let want = match kind {
                0 => ((n[0] + n[2]).min(px + 1.0) - n[0].max(px)).max(0.0) * ((n[1] + n[3]).min(py + 1.0) - n[1].max(py)).max(0.0),
                1 => if rad > 0.0 { round(n[0] - rad, n[1] - rad, n[0] + rad, n[1] + rad, rad, px, py) } else { 0.0 },
                2 => area(&corners, px, py).abs().min(1.0), 3 => area(&lines, px, py).abs(),
                _ => if n[2] > 0.0 && n[3] > 0.0 { round(n[0], n[1], n[0] + n[2], n[1] + n[3], rr, px, py) } else { 0.0 },
            };
            let got = c.get(x, y).unwrap().r as f64 / 255.0; let d = (got - want).abs();
            if d > 0.0025 { e.2 += 1 }
            if d > e.0 { e.0 = d; e.3 = format!("pixel {x},{y}: {got:.3} for an area of {want:.3}; {n:?} {}", if kind == 2 { format!("{corners:?}") } else { String::new() }); }
        } }
        // Text: moved by whole pixels it is the same, in two halves it is the same, and on a used canvas as on a new one
        for _ in 0..3 { texts += 1; let s = text(&mut r); let size = [12.0, 7.3, 24.0, 1.0, 199.9, 200.1, 60.5][r.below(7)]; let (x, y) = (r.below(90) as f64 / 3.0 - 10.0, r.below(90) as f64 / 3.0 - 10.0);
            let col = Color::rgba(250, 1, 9, [255, 90][r.below(2)]);
            let draw = |c: &mut Canvas, x, y| { c.clear(old); c.text(x, y, size, &s, col); };
            let mut a = Canvas::new(W, H).unwrap(); draw(&mut a, x, y); let mut b = a.clone(); draw(&mut b, x + 3.0, y + 2.0);
            let moved = (0..H - 2).all(|j| (0..W - 3).all(|i| a.get(i, j) == b.get(i + 3, j + 2)));
            let mut h = Canvas::new(W, H).unwrap(); h.clear(old); let m = r.below(W as usize) as f64; h.clip(Some(Rect::new(0.0, 0.0, m, 99.0))); h.text(x, y, size, &s, col); h.clip(Some(Rect::new(m, 0.0, 99.0, 99.0))); h.text(x, y, size, &s, col);
            if !moved || h != a { bad += 1; if bad < 6 { println!("TEXT moved {moved} halves {} : {s:?} size {size} at {x},{y}", h == a); } } }
        for _ in 0..20 { wilds += 1; let seed = r.next();
            let got = std::panic::catch_unwind(|| { let mut r = Rng(seed); let mut c = Canvas::new(W, H).unwrap(); c.clear(old); c.clip(Some(Rect::new(5.0, 6.0, 20.0, 10.0))); any(&mut c, &mut r, wild, &pic);
                (0..H).all(|y| (0..W).all(|x| (5..25).contains(&x) && (6..16).contains(&y) || c.get(x, y) == Some(old))) });
            if !matches!(got, Ok(true)) { panics += 1; println!("WILD seed {seed}: {got:?}"); } }
    }
    println!("{texts} texts, {bad} bad; {wilds} wild shapes, {panics} bad");
    for (name, (d, n, off, at)) in worst { println!("{name:52} {n:7} shapes, {off:8} pixels more than 0.0025 off, the worst {d:.3}: {}", at.chars().take(if d > 0.01 { 330 } else { 0 }).collect::<String>()); }
}
