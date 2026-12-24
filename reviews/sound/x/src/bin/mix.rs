//! mix SECONDS SEED: random sounds, written as WAV by this program, played with random changes, against a second mixer in f64.
use std::time::{Duration, Instant};
use tanda_sound::*;
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15); let mut z = self.0; z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9); z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB); z ^ z >> 31 }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
    fn part(&mut self) -> f64 { (self.next() >> 11) as f64 / (1u64 << 53) as f64 }
}
/// A WAV file and what has to come out of it
fn wav(r: &mut Rng) -> (Vec<u8>, u32, Vec<[f64; 2]>) {
    let rate = [8000, 11025, 22050, 44100, 48000, 48000, 96000, 768000, 100, 47999][r.below(10)];
    let channels = 1 + r.below(2); let kind = r.below(6);
    let frames = match r.below(6) { 0 => r.below(4), 1 => r.below(300), _ => r.below(40_000) };
    let hz = 20.0 + r.part() * 3000.0; let loud = [0.2, 1.0, 1.0, 3.0][r.below(4)];
    let (mut data, mut want) = (vec![], vec![]);
    for i in 0..frames {
        let mut f = [0.0; 2];
        for c in 0..channels {
            let mut v = (i as f64 * hz / rate as f64 * std::f64::consts::TAU + c as f64).sin() * 0.7 + r.part() * 0.3; if kind >= 4 { v *= loud; } 
            f[c] = match kind {
                0 => { let b = (v * 127.0 + 128.0) as u8; data.push(b); (b as f64 - 128.0) / 128.0 }
                1 => { let b = (v * 32767.0) as i16; data.extend(b.to_le_bytes()); b as f64 / 32768.0 }
                2 => { let b = (v * 8388607.0) as i32; data.extend(&b.to_le_bytes()[..3]); b as f64 / 8388608.0 }
                3 => { let b = (v * 2147483647.0) as i32; data.extend(b.to_le_bytes()); b as f64 / 2147483648.0 }
                k => {
                    let odd = r.below(4000); let v = match odd { 0 => f64::NAN, 1 => f64::INFINITY, 2 => 1e30, 3 => -1e30, _ => v };
                    if k == 4 { data.extend((v as f32).to_le_bytes()) } else { data.extend(v.to_le_bytes()) }
                    let v = v as f32; if v.is_finite() { (v as f64).clamp(-8.0, 8.0) } else { 0.0 }
                }
            };
        }
        if channels == 1 { f[1] = f[0]; } want.push(f);
    }
    let bits = [8u16, 16, 24, 32, 32, 64][kind]; let code = if kind >= 4 { 3u16 } else { 1 };
    let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
    if r.below(3) == 0 { let n = r.below(9); out.extend(b"LIST"); out.extend((n as u32).to_le_bytes()); out.extend(vec![b'd'; n + n % 2]); }
    let ext = r.below(3) == 0; out.extend(b"fmt "); out.extend(if ext { 40u32 } else { 16 }.to_le_bytes()); out.extend(if ext { 0xFFFEu16 } else { code }.to_le_bytes()); out.extend((channels as u16).to_le_bytes()); out.extend((rate as u32).to_le_bytes());
    let block = channels as u16 * bits / 8; out.extend((rate as u32).wrapping_mul(block as u32).to_le_bytes()); out.extend(block.to_le_bytes()); out.extend(bits.to_le_bytes());
    if ext { out.extend(22u16.to_le_bytes()); out.extend(bits.to_le_bytes()); out.extend(3u32.to_le_bytes()); out.extend(code.to_le_bytes()); out.extend([0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]); }
    out.extend(b"data"); out.extend(if r.below(8) == 0 { u32::MAX } else { data.len() as u32 }.to_le_bytes()); out.extend(&data);
    (out, rate as u32, want)
}
struct Mine { s: std::rc::Rc<Vec<[f64; 2]>>, step: u128, k: u128, repeat: bool, edge: f64, now: [f64; 2], from: [f64; 2], to: [f64; 2], at: u32, long: u32, v: f64, pan: f64, stop: bool, over: bool, id: Voice }
const ONE: u128 = 1 << 32;
impl Mine {
    fn gains(&self) -> [f64; 2] { [self.v * (1.0 - self.pan).min(1.0), self.v * (1.0 + self.pan).min(1.0)] }
    fn go(&mut self, to: [f64; 2], long: u32) { if to != self.to { self.from = self.now; self.to = to; self.at = 0; self.long = long; } }
    fn add(&mut self, out: &mut [[f64; 2]]) {
        // What was changed counts from the beginning of a piece, and only the last of it
        if self.stop { self.go([0.0; 2], 192) } else { let g = self.gains(); let long = if self.k == 0 { self.edge as u32 } else { 192 }; self.go(g, long) }
        let n = self.s.len() as u128;
        for o in out {
            if n == 0 { self.over = true } if self.over { return }
            let mut p = self.k * self.step; if self.repeat { p %= n * ONE } else if p >= n * ONE { self.over = true; return }
            let (i, t) = ((p / ONE) as i64, (p % ONE) as f64 / ONE as f64);
            let g = |i: i64| -> [f64; 2] { if self.repeat { self.s[i.rem_euclid(n as i64) as usize] } else if i < 0 || i >= n as i64 { [0.0; 2] } else { self.s[i as usize] } };
            let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2)); self.k += 1;
            let end = if self.repeat || ((p / ONE) as i128) < n as i128 - ((self.edge as u128 * self.step) >> 32) as i128 { 1.0 } else { ((n * ONE - p) as f64 / self.step as f64 / self.edge).min(1.0) };
            self.at = (self.at + 1).min(self.long);
            for s in 0..2 {
                self.now[s] = if self.at >= self.long { self.to[s] } else { self.from[s] + (self.to[s] - self.from[s]) * self.at as f64 / self.long as f64 };
                // Catmull-Rom, written with its four weights
                let w = [(-t * t * t + 2.0 * t * t - t) / 2.0, (3.0 * t * t * t - 5.0 * t * t + 2.0) / 2.0, (-3.0 * t * t * t + 4.0 * t * t + t) / 2.0, (t * t * t - t * t) / 2.0];
                o[s] += (a[s] * w[0] + b[s] * w[1] + c[s] * w[2] + d[s] * w[3]) * end * self.now[s];
            }
            if self.stop && self.now == [0.0; 2] || !self.repeat && self.k * self.step >= n * ONE { self.over = true }
        }
    }
}
fn main() {
    for hz in [10_000.0f64, 30_000.0, 40_000.0, 44_000.0] { let s = (0..96_000).map(|i| (i as f64 * hz / 96_000.0 * std::f64::consts::TAU).sin() as f32 * 0.5).collect(); let x = Sound::from_samples(96_000, 1, s).unwrap(); let (mut p, mut o) = Player::without_device(); p.play(&x, Play::default()).unwrap(); let y = o.take(40_000); let m = y[4000..].iter().fold(0f32, |a, b| a.max(b.abs())); println!("a tone of {hz} Hz in a file of 96,000 a second, loud 0.5: comes out {m:.3} loud"); }
    let a: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect(); let mut r = Rng(a[1] << 32); let end = Instant::now() + Duration::from_secs(a[0]);
    let (mut runs, mut pieces, mut limited, mut wrong, mut worst, mut worst_loud, mut over) = (0u64, 0u64, 0u64, 0u64, 0f64, 0f64, 0u64); let mut most = 0;
    while Instant::now() < end {
        runs += 1; let start = r.0;
        let sounds: Vec<_> = (0..1 + r.below(5)).map(|_| { let (b, rate, s) = wav(&mut r); let x = Sound::from_wav(&b).unwrap(); assert_eq!((x.frames(), x.rate()), (s.len(), rate)); (x, rate, std::rc::Rc::new(s)) }).collect();
        let (mut p, mut out) = Player::without_device(); let mut mine: Vec<Mine> = vec![]; let mut gain = 1f64; let quiet = r.below(2) == 0; let mut dead = false;
        for _ in 0..60 {
            for _ in 0..r.below(4) {
                let (volume, pan) = ([0.0, 1.0, r.part(), r.part() * if quiet { 0.1 } else { 10.0 }][r.below(4)], [0.0, -1.0, 1.0, r.part() * 2.0 - 1.0][r.below(4)]);
                match r.below(6) {
                    0..=2 if mine.len() < 100 => { let (x, rate, s) = &sounds[r.below(sounds.len())]; let repeat = r.below(4) == 0; let id = p.play(x, Play { volume, pan, repeat }).unwrap(); let step = ((*rate as u128) << 32) / 48000;
                        let edge = if repeat { 192 } else { ((s.len() as u128 * ONE / step) / 4).clamp(1, 192) as u32 };
                        let m = Mine { s: s.clone(), step, k: 0, repeat, edge: edge as f64, now: [0.0; 2], from: [0.0; 2], to: [0.0; 2], at: 0, long: 1, v: volume, pan, stop: false, over: false, id }; mine.push(m); }
                    3 if !mine.is_empty() => { let i = r.below(mine.len()); p.set_volume(mine[i].id, volume).unwrap(); if !mine[i].stop { mine[i].v = volume; } }
                    4 if !mine.is_empty() => { let i = r.below(mine.len()); p.set_pan(mine[i].id, pan).unwrap(); if !mine[i].stop { mine[i].pan = pan; } }
                    5 if !mine.is_empty() => { let i = r.below(mine.len()); p.stop(mine[i].id); if mine[i].k == 0 { mine.remove(i); } else if !mine[i].stop { mine[i].stop = true; } }
                    _ => {}
                }
            }
            most = most.max(mine.len()); let mut want = vec![[0f64; 2]; 480]; mine.iter_mut().for_each(|m| m.add(&mut want));
            let mut loud = false;
            for w in &mut want { let peak = w[0].abs().max(w[1].abs()); if peak * gain > 1.0 { gain = 1.0 / peak } else { gain = (gain * (1.0 + std::f64::consts::LN_2 / 14400.0)).min(1.0) } loud |= gain < 1.0; *w = w.map(|s| s * gain); }
            let got = out.take(480); pieces += 1; limited += loud as u64;
            let far = got.chunks(2).zip(&want).map(|(g, w)| (g[0] as f64 - w[0]).abs().max((g[1] as f64 - w[1]).abs())).fold(0.0, f64::max);
            if got.iter().any(|s| !s.is_finite() || s.abs() > 1.0) { over += 1; }
            if loud { worst_loud = worst_loud.max(far) } else { worst = worst.max(far) }
            if far > if loud { 2e-3 } else { 3e-4 } && !dead { wrong += 1; dead = true; if wrong < 9 { println!("WRONG run {runs} (state {start}): off by {far}, loud {loud}, {} sounds, rates {:?}", mine.len(), sounds.iter().map(|s| (s.1, s.2.len())).collect::<Vec<_>>()); } }
            for m in &mine { let plays = p.is_playing(m.id); if plays == (m.over || m.stop) && !dead { wrong += 1; dead = true; println!("WRONG is_playing {plays} but over {} stopped {} in run {runs}", m.over, m.stop); } }
            mine.retain(|m| !m.over);
        }
    }
    println!("{runs} runs, {pieces} pieces of 10 ms ({limited} turned down), up to {most} sounds, {wrong} wrong, {over} outside of -1..1; far at most {worst:.2e}, turned down {worst_loud:.2e}");
}
