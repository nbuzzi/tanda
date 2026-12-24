//! file SECONDS SEED: broken WAV files. Prints panics, slow ones, and the most memory next to the size of the file.
use std::alloc::*; use std::sync::atomic::{AtomicUsize, Ordering::Relaxed}; use std::time::*;
struct C; static NOW: AtomicUsize = AtomicUsize::new(0); static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for C { unsafe fn alloc(&self, l: Layout) -> *mut u8 { let n = NOW.fetch_add(l.size(), Relaxed) + l.size(); PEAK.fetch_max(n, Relaxed); System.alloc(l) } unsafe fn dealloc(&self, p: *mut u8, l: Layout) { NOW.fetch_sub(l.size(), Relaxed); System.dealloc(p, l) } }
#[global_allocator] static A: C = C;
fn next(s: &mut u64) -> usize { *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15); let mut z = *s; z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9); z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB); (z ^ z >> 31) as usize }
fn main() {
    let a: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect(); let mut s = a[1] << 40; let end = Instant::now() + Duration::from_secs(a[0]);
    let (mut n, mut good, mut bad, mut slow, mut ratio) = (0u64, 0u64, 0u64, Duration::ZERO, 0f64); let mut texts = std::collections::BTreeMap::<String, u64>::new();
    while Instant::now() < end {
        n += 1; let bits = [8u16, 16, 24, 32, 64][next(&mut s) % 5]; let ch = 1 + next(&mut s) as u16 % 2; let data = next(&mut s) % 3000;
        let mut f = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec(); f.extend([1u16, 3, 0xFFFE, 2][next(&mut s) % 4].to_le_bytes()); f.extend(ch.to_le_bytes()); f.extend([48000u32, 768000, 100, 99, 0, u32::MAX][next(&mut s) % 6].to_le_bytes()); f.extend([0; 4]); f.extend((ch * bits / 8).to_le_bytes()); f.extend(bits.to_le_bytes()); f.extend(b"data"); f.extend((data as u32).to_le_bytes()); f.extend((0..data).map(|_| next(&mut s) as u8));
        for _ in 0..next(&mut s) % 4 { let at = next(&mut s) % f.len().min(60); let v = [0u32, 1, u32::MAX, 0x7FFF_0000, 0x7FFF_FFFF, 0x8000_0000, 65535][next(&mut s) % 7].to_le_bytes(); match next(&mut s) % 4 { 0 => f[at] = next(&mut s) as u8, 1 => for i in 0..4 { if at + i < f.len() { f[at + i] = v[i] } }, 2 => { let l = next(&mut s) % f.len(); f.truncate(l.max(1)) } _ => { let b = next(&mut s) as u8; f.insert(at, b) } } }
        let before = NOW.load(Relaxed); PEAK.store(before, Relaxed); let t = Instant::now(); let got = std::panic::catch_unwind(|| tanda_sound::Sound::from_wav(&f)); slow = slow.max(t.elapsed()); ratio = ratio.max((PEAK.load(Relaxed) - before) as f64 / (f.len() + 500) as f64);
        match got { Err(_) => bad += 1, Ok(Ok(x)) => { good += 1; let (mut p, mut o) = tanda_sound::Player::without_device(); p.play(&x, tanda_sound::Play { repeat: next(&mut s) % 2 == 0, ..Default::default() }).unwrap(); if o.take(960).iter().any(|v| !v.is_finite() || v.abs() > 1.0) { println!("NOT A SAMPLE"); } } Ok(Err(e)) => { let t: String = e.to_string().chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect(); *texts.entry(t.replace("##", "#").replace("##", "#").replace("##", "#")).or_default() += 1; } }
    }
    println!("{n} files, {good} played, {bad} panics, slowest {slow:?}, memory at most {ratio:.1} times the file"); let mut t: Vec<_> = texts.into_iter().collect(); t.sort_by_key(|t| std::cmp::Reverse(t.1)); t.iter().take(14).for_each(|(t, n)| println!("{n:8} {t}"));
}
