//! fuzz SECONDS SEED NUMBER [FIRST SESSION]: hostile sessions, one after another. Prints panics, slow sessions and the most memory.
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};
use tanda_window::*;
use x::*;
#[global_allocator]
static A: Count = Count;

fn spoil(r: &mut Rng, b: &mut Vec<u8>) {
    if b.is_empty() { return; }
    for _ in 0..1 + r.below(4) {
        let at = if r.one_in(2) { r.below(b.len().min(48)) } else { r.below(b.len()) };
        match r.below(7) {
            0 => b[at] = r.next() as u8,
            1 => b[at] = 255,
            2 => b[at] = 0,
            3 => b[at] ^= 1 << r.below(8),
            4 => { let n = r.below(64); b.truncate(b.len().saturating_sub(n).max(1)); }
            5 => { let n = r.below(64); (0..n).for_each(|_| b.push(r.next() as u8)); }
            _ => { let v = [0u32, 1, 0xFFFF, 0x7FFF_FFFF, u32::MAX, 0x40_0000, 1 << 22][r.below(7)].to_le_bytes(); for (i, x) in v.iter().enumerate() { if at + i < b.len() { b[at + i] = *x; } } }
        }
    }
}

fn some_event(r: &mut Rng) -> Vec<u8> {
    let mut e: Vec<u8> = (0..32).map(|_| r.next() as u8).collect();
    match r.below(12) {
        0 => {}
        1 => { e[0] = 35; let n = r.below(300) as u32; e[4..8].copy_from_slice(&n.to_le_bytes()); (0..n * 4).for_each(|_| e.push(r.next() as u8)); }
        2 => { e[0] = 1; let n = r.below(300) as u32; e[4..8].copy_from_slice(&n.to_le_bytes()); (0..n * 4).for_each(|_| e.push(r.next() as u8)); }
        3 => { e[0] = 34; e[4] = r.below(3) as u8; }
        4 => { e = event(22, 0, 0).to_vec(); let v = [0u16, 1, 7, 300, 2000, 65535]; let (w, h) = (v[r.below(6)], v[r.below(6)]); e[20..22].copy_from_slice(&w.to_le_bytes()); e[22..24].copy_from_slice(&h.to_le_bytes()); }
        5 => { e[0] = 35; e[4..8].copy_from_slice(&u32::MAX.to_le_bytes()); }
        6 => { e[0] = 0; }
        _ => { e = event(2 + r.below(9) as u8 | if r.one_in(4) { 128 } else { 0 }, r.next() as u8, r.next() as u16).to_vec(); }
    }
    e
}

fn session(mut s: TcpStream, r: &mut Rng) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_millis(40)))?;
    s.set_write_timeout(Some(Duration::from_millis(500)))?;
    s.set_nodelay(true)?;
    hello(&mut s)?;
    let depth = if r.one_in(12) { [1, 8, 15, 16, 30, 32][r.below(6)] } else { 24 };
    let mut g = greeting(depth, [(800, 600), (1, 1), (0, 0), (65535, 65535)][r.below(4)], [65535, 4096, 4095, 0][if r.one_in(5) { r.below(4) } else { 0 }], r.below(2) as u8);
    let hard = r.below(4); // 0: only the greeting, 1: answers, 2: events, 3: all
    if (hard == 0 || hard == 3 && r.one_in(4)) && r.one_in(2) { spoil(r, &mut g); }
    if hard == 0 && r.one_in(4) { g[0] = r.below(3) as u8; g[1] = r.next() as u8; }
    if r.one_in(3) { for part in g.chunks(1 + r.below(90)) { s.write_all(part)?; } } else { s.write_all(&g)?; }
    let (mut seq, mut old) = (0u16, vec![]);
    loop {
        let q = request(&mut s)?;
        seq = seq.wrapping_add(1);
        if hard >= 2 { for _ in 0..r.below(4) { let e = some_event(r); if r.one_in(3) || e[0] != 0 { s.write_all(&e)?; } } }
        let Some(mut a) = answer(&q, seq, "Xft.dpi: 192\n") else { if r.one_in(400) { return Ok(()); } continue };
        if hard % 2 == 1 {
            match r.below(30) {
                0 => spoil(r, &mut a),
                1 => { s.write_all(&old)?; }
                2 => { a[2] ^= 1; s.write_all(&a)?; a[2] ^= 1; }
                3 => { let n = r.below(a.len()); s.write_all(&a[..n])?; return Ok(()); }
                4 => { a = vec![0; 32]; a[1] = r.next() as u8; a[2..4].copy_from_slice(&seq.to_le_bytes()); a[10] = q[0]; }
                5 => { let n = [0u32, 1, 100_000, 4_194_300, 4_194_304, u32::MAX][r.below(6)]; a[4..8].copy_from_slice(&n.to_le_bytes()); if n == 4_194_300 || n == 100_000 { a.resize(32 + n as usize * 4, r.next() as u8); } }
                6 => a[1] = r.next() as u8,
                7 => { let n = a.len(); if n > 32 { a[32..].iter_mut().for_each(|b| *b = r.next() as u8); } }
                8 => return Ok(()),
                9 => { a.resize(32, 0); a[4..8].fill(0); }
                _ => {}
            }
        }
        if r.one_in(3) { for part in a.chunks(1 + r.below(2000)) { s.write_all(part)?; } } else { s.write_all(&a)?; }
        old = a;
    }
}

fn authority(r: &mut Rng) -> Vec<u8> {
    let mut f = vec![];
    for _ in 0..r.below(6) {
        f.extend([[1, 0], [255, 255], [0, 0], [0, 6]][r.below(4)]);
        for t in [&b"host"[..], b"", b"MIT-MAGIC-COOKIE-1", b"0123456789abcdef"] { f.extend((t.len() as u16).to_be_bytes()); f.extend(t); }
    }
    if r.one_in(30) { f.extend([255, 255, 0, 0, 0, 0, 0, 18]); f.extend(b"MIT-MAGIC-COOKIE-1"); f.extend([255, 255]); f.resize(f.len() + 65535, 7); }
    if r.one_in(2) { spoil(r, &mut f); }
    f
}

fn main() {
    let a: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
    let l = listen(a[2] as u16);
    let auth = std::env::temp_dir().join(format!("review-auth-{}", a[2]));
    std::env::set_var("XAUTHORITY", &auth);
    let seed = a[1]; let first = a.get(3).copied().unwrap_or(0);
    std::thread::spawn(move || { let mut n = first; for s in l.incoming() { let s = s.unwrap(); let mut r = Rng(seed << 32 | n); n += 1; let _ = session(s.try_clone().unwrap(), &mut r); let _ = s.shutdown(Shutdown::Both); } });
    let (end, mut n, mut opened, mut bad, mut slowest) = (Instant::now() + Duration::from_secs(a[0]), first, 0u64, 0u64, Duration::ZERO);
    let mut errors = std::collections::BTreeMap::<String, u64>::new();
    while Instant::now() < end {
        let start = Instant::now();
        let before = NOW.load(std::sync::atomic::Ordering::Relaxed);
        PEAK.store(before, std::sync::atomic::Ordering::Relaxed);
        let mut r = Rng(!(seed << 32 | n));
        std::fs::write(&auth, authority(&mut r)).unwrap();
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let size = [(20, 10), (300, 200), (1, 700), (3000, 1)][r.below(4)];
            let t = Instant::now(); let step = |what: &str, t: Instant| if t.elapsed() > Duration::from_secs(1) { println!("STEP {what} took {:?} in session {n}", t.elapsed()) };
            let w = Window::open(Options { rate: 1000, resizable: r.one_in(2), size: if r.one_in(2) { Size::Follow } else { Size::Fixed }, ..Options::new("ñ", size.0, size.1) }); step("open", t); let mut w = w.map_err(|e| (false, e))?;
            for _ in 0..r.below(12) {
                w.canvas().clear(Color::WHITE);
                let t = Instant::now(); let s = w.show(); step("show", t); s.map_err(|e| (true, e))?;
                if r.one_in(5) { w.set_title("x").map_err(|e| (true, e))?; }
                if !w.is_open() { break; }
            }
            Ok::<(), (bool, Error)>(())
        }));
        let took = start.elapsed();
        let peak = PEAK.load(std::sync::atomic::Ordering::Relaxed) - before;
        slowest = slowest.max(took);
        match got {
            Err(_) => { bad += 1; println!("PANIC seed {seed} session {n}"); }
            Ok(result) => {
                let text = match &result { Ok(()) => { opened += 1; "fine".into() } Err((o, e)) => { opened += *o as u64; e.to_string() } };
                let text: String = text.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).take(70).collect();
                *errors.entry(if text.contains("not let this") { "not let in".into() } else { text }).or_default() += 1;
            }
        }
        if took > Duration::from_secs(3) { println!("SLOW {took:?} session {n}"); }
        if peak > 700 << 20 { println!("MEMORY {} MB session {n}", peak >> 20); }
        n += 1;
    }
    println!("{n} sessions, {opened} opened, {bad} panics, slowest {slowest:?}");
    let mut e: Vec<_> = errors.into_iter().collect();
    e.sort_by_key(|e| std::cmp::Reverse(e.1));
    e.iter().take(40).for_each(|(t, n)| println!("{n:8} {t}"));
    let _ = std::fs::remove_file(&auth);
}
