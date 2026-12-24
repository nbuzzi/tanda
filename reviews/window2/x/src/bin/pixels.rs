//! pixels SECONDS SEED: random pictures through X11 against what was drawn; the server puts each part where the protocol says.
//! pixels screen: draws on a real server for each size that somebody writes into /tmp/size, and writes what has to be seen to /out/exp-N.ppm.
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tanda_window::*;
use x::*;
#[derive(Default)]
struct Seen { parts: Vec<Vec<u8>>, bad: Vec<String> }

fn paint(c: &mut Canvas, r: &mut Rng) {
    let (w, h) = (c.width() as f64, c.height() as f64);
    c.clear(Color::rgb(r.next() as u8, r.next() as u8, r.next() as u8));
    for _ in 0..12 { let mut n = |m: f64| r.next() as f64 / u64::MAX as f64 * m; let (x, y, a, b) = (n(w), n(h), n(w), n(h)); let k = Color::rgb(n(255.0) as u8, n(255.0) as u8, n(255.0) as u8); c.rect(Rect::new(x - a / 2.0, y - b / 2.0, a, b), k); c.line((x, y), (a, b), 1.0, k); }
}
/// The picture of these parts, or why it is none
fn together(parts: &[Vec<u8>], big: bool, depth: u8) -> Result<(Vec<u32>, u32, u32), String> {
    let at = |r: &[u8], i: usize| u16::from_le_bytes([r[i], r[i + 1]]) as u32;
    let (w, h) = parts.iter().fold((0, 0), |(w, h), r| (w.max(at(r, 12) + at(r, 16)), h.max(at(r, 14) + at(r, 18))));
    let mut all = vec![u32::MAX; (w * h) as usize];
    for r in parts {
        let (pw, ph, x, y) = (at(r, 12), at(r, 14), at(r, 16), at(r, 18));
        if r[1] != 2 || r[20..24] != [0, depth, 0, 0] || r.len() as u32 != 24 + pw * ph * 4 { return Err(format!("a part of {pw}x{ph} with {} bytes and head {:?}", r.len(), &r[..24])); }
        for (i, p) in r[24..].chunks_exact(4).enumerate() {
            let p = [p[0], p[1], p[2], p[3]]; let v = if big { u32::from_be_bytes(p) } else { u32::from_le_bytes(p) };
            let to = &mut all[((y + i as u32 / pw) * w + x + i as u32 % pw) as usize];
            if *to != u32::MAX { return Err("a pixel came twice".into()); } *to = v & 0xFF_FFFF;
        }
    }
    if all.contains(&u32::MAX) { return Err("a pixel is missing".into()); }
    Ok((all, w, h))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "screen" {
        let o = || Options::new("Pixels", 320, 200);
        let (mut w, (mut twin, t)) = (Window::open(o()).unwrap(), Window::without_screen(o()).unwrap());
        for step in 0.. {
            let end = Instant::now() + Duration::from_secs(40);
            let size = loop { if let Some((w, h)) = std::fs::read_to_string(format!("/tmp/size{step}")).ok().and_then(|s| { let (w, h) = s.trim().split_once(' ')?; Some((w.parse().ok()?, h.parse().ok()?)) }) { break (w, h) } if Instant::now() > end { return } w.show().unwrap(); };
            t.send(Event::Resized { width: size.0, height: size.1 }); twin.pump().unwrap(); let mut r = Rng(step);
            for _ in 0..30 { let s = r.0; paint(w.canvas(), &mut r); paint(twin.canvas(), &mut Rng(s)); w.show().unwrap(); }
            twin.show().unwrap(); let (p, pw, ph) = t.shown().unwrap();
            let mut out = format!("P6 {pw} {ph} 255\n").into_bytes(); for v in p { out.extend(&v.to_be_bytes()[1..]); }
            std::fs::write(format!("/out/exp-{step}.ppm"), out).unwrap(); std::fs::write(format!("/tmp/done{step}"), "").unwrap();
        }
        return;
    }
    let end = Instant::now() + Duration::from_secs(a[0].parse().unwrap()); let mut r = Rng(a[1].parse().unwrap());
    let mut late = 0u64; let (mut n, mut wrong, mut again, mut windows, mut most, mut refused) = (0u64, 0u64, 0u64, 0u64, 0usize, 0u64);
    let mut number = 90 + a[1].parse::<u16>().unwrap() * 100;
    while Instant::now() < end {
        windows += 1; number += 1; if number % 100 == 99 { number -= 60 }
        let l = listen(number); let big = r.one_in(2); let depth = if r.one_in(5) { 32 } else { 24 };
        let longest = [4096, 4096, 5000, 16384, 65535][r.below(5)];
        let mut g = greeting(depth, (30000, 30000), longest, big as u8); g[57] = 32; g[58] = [8, 16, 32][r.below(3)];
        let seen = Arc::new(Mutex::new(Seen::default())); let give = seen.clone(); let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut s = l.accept().unwrap().0; s.set_nodelay(true).unwrap(); let Ok((mut seq, _)) = serve_until(&mut s, &g, 43, 1) else { return }; tell.send(s.try_clone().unwrap()).unwrap();
            while let Ok(q) = request(&mut s) { seq = seq.wrapping_add(1); if q.len() > longest as usize * 4 { give.lock().unwrap().bad.push(format!("{} bytes for {longest} words", q.len())); }
                if let Some(a) = answer(&q, seq, "") { let _ = s.write_all(&a); } if q[0] == 72 { give.lock().unwrap().parts.push(q); } }
        });
        let small = r.one_in(2); let side = |r: &mut Rng| if small { 1 + r.below(90) as u32 } else if r.one_in(4) { 4000 + r.below(3000) as u32 } else { 1 + r.below(1300) as u32 };
        let low = |r: &mut Rng, w: u32| (side(r)).min(3_000_000 / w).max(1);
        let follow = r.one_in(2); let w0 = side(&mut r); let h0 = low(&mut r, w0);
        let o = || Options { rate: 1_000_000, size: if follow { Size::Follow } else { Size::Fixed }, ..Options::new("p", w0, h0) };
        let mut w = match Window::open(o()) { Ok(w) => w, Err(e) => { refused += 1; if refused < 3 { println!("depth {depth}: {e:?}"); } continue } };
        let (mut twin, t) = Window::without_screen(o()).unwrap(); let mut to = told.recv().unwrap();
        // The size that the window has now, which may be another one than was asked for
        let _ = w.pump(); let mut size = None::<(u32, u32)>; let mut before = (0, 0);
        for _ in 0..12 {
            if size.is_none() || r.one_in(2) { before = size.unwrap_or((w0, h0)); let nw = side(&mut r); let nh = low(&mut r, nw); size = Some((nw, nh)); let mut e = event(22, 0, 0); e[4..8].copy_from_slice(&0x40_0001u32.to_le_bytes()); e[8..12].copy_from_slice(&0x40_0001u32.to_le_bytes()); e[20..22].copy_from_slice(&(nw as u16).to_le_bytes()); e[22..24].copy_from_slice(&(nh as u16).to_le_bytes()); to.write_all(&e).unwrap(); t.send(Event::Resized { width: nw, height: nh }); std::thread::sleep(Duration::from_millis(3)); } else { before = (0, 0); }
            let (sw, sh) = size.unwrap(); w.pump().unwrap(); twin.pump().unwrap(); let seed = r.next(); paint(w.canvas(), &mut Rng(seed)); paint(twin.canvas(), &mut Rng(seed));
            // One more that a part of the server's time may still belong to an Expose
            let all = |seen: &Arc<Mutex<Seen>>, want: usize| { let t = Instant::now(); loop { { let mut s = seen.lock().unwrap(); if s.parts.iter().map(|p| p.len() / 4 - 6).sum::<usize>() >= want || t.elapsed() > Duration::from_secs(5) { return std::mem::take(&mut s.parts) } } std::thread::yield_now(); } };
            w.show().unwrap(); twin.show().unwrap(); let want = t.shown().unwrap(); let parts = all(&seen, (sw * sh) as usize); most = most.max(parts.len()); n += 1;
            let mut check = |what: &str, parts: &[Vec<u8>]| { let got = together(parts, big, depth); if got.as_ref() != Ok(&want) { if got.as_ref().is_ok_and(|g| (g.1, g.2) == before) { late += 1; return } wrong += 1; if wrong < 9 { println!("WRONG {what}: window {sw}x{sh}, first {w0}x{h0}, follow {follow}, big-endian {big}, {longest} words, {} parts: {}", parts.len(), match got { Err(e) => e, Ok(g) => format!("{}x{} for {}x{}, {} pixels differ", g.1, g.2, want.1, want.2, g.0.iter().zip(&want.0).filter(|(a, b)| a != b).count()) }); } } };
            check("show", &parts);
            if r.one_in(3) { let mut e = event(12, 0, 0); e[4..8].copy_from_slice(&0x40_0001u32.to_le_bytes()); e[8..32].fill(0); to.write_all(&e).unwrap(); std::thread::sleep(Duration::from_millis(3)); w.canvas().clear(Color::WHITE); w.pump().unwrap(); check("sent again", &all(&seen, (sw * sh) as usize)); again += 1; }
        }
        let s = seen.lock().unwrap(); if !s.bad.is_empty() { wrong += 1; println!("TOO LONG {:?}", s.bad[0]); }
    }
    println!("{windows} windows ({refused} refused), {n} pictures and {again} sent again, up to {most} parts, {wrong} wrong; {late} times the new size was not there yet");
}
