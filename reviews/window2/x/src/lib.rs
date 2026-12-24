//! A false X server on 127.0.0.1, right in everything until it is told otherwise.
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Count;
pub static NOW: AtomicUsize = AtomicUsize::new(0);
pub static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
    pub fn one_in(&mut self, n: usize) -> bool { self.below(n) == 0 }
}

pub fn greeting(depth: u8, size: (u16, u16), longest: u16, msb: u8) -> Vec<u8> {
    let mut b = vec![];
    let long = |b: &mut Vec<u8>, v: &[u32]| b.extend(v.iter().flat_map(|v| v.to_le_bytes()));
    let short = |b: &mut Vec<u8>, v: &[u16]| b.extend(v.iter().flat_map(|v| v.to_le_bytes()));
    long(&mut b, &[1, 0x40_0000, 0x1F_FFFF, 256]);
    short(&mut b, &[5, longest]);
    b.extend([1, 2, msb, 0, 32, 32, 8, 255, 0, 0, 0, 0]);
    b.extend(b"Test!\0\0\0");
    b.extend([1, 1, 32, 0, 0, 0, 0, 0, depth, if depth == 24 { 32 } else { 16 }, 32, 0, 0, 0, 0, 0]);
    long(&mut b, &[77, 0, 0xFF_FFFF, 0, 0]);
    short(&mut b, &[size.0, size.1, 200, 150, 1, 1]);
    long(&mut b, &[33]);
    b.extend([0, 0, depth, 2, 1, 0, 0, 0, 0, 0, 0, 0, depth, 0, 1, 0, 0, 0, 0, 0]);
    long(&mut b, &[33]);
    b.extend([4, 8, 0, 1]);
    long(&mut b, &[0xFF_0000, 0xFF00, 0xFF, 0]);
    let mut all = vec![1, 0, 11, 0, 0, 0];
    all.extend(((b.len() / 4) as u16).to_le_bytes());
    all.extend(b);
    all
}

/// Reads the hello. Gives the name and the secret that the program sent.
pub fn hello(s: &mut TcpStream) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut h = [0; 12];
    s.read_exact(&mut h)?;
    let [n, d] = [6, 8].map(|a| u16::from_le_bytes([h[a], h[a + 1]]) as usize);
    let mut l = vec![0; n.next_multiple_of(4) + d.next_multiple_of(4)];
    s.read_exact(&mut l)?;
    Ok((l[..n].to_vec(), l[n.next_multiple_of(4)..][..d].to_vec()))
}

pub fn request(s: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut h = [0; 4];
    s.read_exact(&mut h)?;
    let len = u16::from_le_bytes([h[2], h[3]]) as usize * 4;
    if len < 4 { return Err(std::io::ErrorKind::InvalidData.into()); }
    let mut r = h.to_vec();
    r.resize(len, 0);
    s.read_exact(&mut r[4..])?;
    Ok(r)
}

/// The right answer to a request, when it has one
pub fn answer(r: &[u8], seq: u16, dpi: &str) -> Option<Vec<u8>> {
    let mut a = vec![1, 0];
    a.extend(seq.to_le_bytes());
    a.resize(32, 0);
    let mut more: Vec<u8> = vec![];
    match r[0] {
        16 => a[8..12].copy_from_slice(&(100 + r.len() as u32).to_le_bytes()),
        20 => more = dpi.as_bytes().to_vec(),
        43 => {}
        98 => a[8..10].copy_from_slice(&[1, 135]),
        135 => a[1] = 1,
        101 => {
            a[1] = 6;
            let signs = |c: u8| match c { 24 => [0x71u32, 0x51, 0x6CA, 0x6EA, 0x40, 0], 48 => [0xFE51, 0xFE57, 0, 0, 0, 0], 92 => [0xFE03, 0, 0, 0, 0, 0], _ => [0x61, 0x41, 0, 0, 0, 0] };
            more = (r[4]..=255).take(r[5] as usize).flat_map(signs).flat_map(u32::to_le_bytes).collect();
        }
        119 => { a[1] = 2; more = vec![50, 62, 66, 0, 37, 0, 64, 0, 77, 0, 0, 0, 0, 0, 92, 0]; }
        _ => return None,
    }
    more.resize(more.len().next_multiple_of(4), 0);
    a[4..8].copy_from_slice(&((more.len() / 4) as u32).to_le_bytes());
    a.extend(more);
    Some(a)
}

/// Listens, and makes DISPLAY and XAUTHORITY point to it
pub fn listen(number: u16) -> TcpListener {
    let l = TcpListener::bind(("127.0.0.1", 6000 + number)).unwrap();
    std::env::set_var("DISPLAY", format!("127.0.0.1:{number}"));
    std::env::set_var("XAUTHORITY", "/nonexistent");
    l
}

pub fn event(kind: u8, detail: u8, state: u16) -> [u8; 32] {
    let mut p = [0; 32];
    (p[0], p[1]) = (kind, detail);
    p[8..12].copy_from_slice(&0x40_0001u32.to_le_bytes());
    p[24..28].copy_from_slice(&[3, 0, 4, 0]);
    p[28..30].copy_from_slice(&state.to_le_bytes());
    p
}

/// Answers rightly until `stop` requests with this code came, then gives back the stream
pub fn serve_until(s: &mut TcpStream, greet: &[u8], code: u8, stop: usize) -> std::io::Result<(u16, Vec<u8>)> {
    hello(s)?;
    s.write_all(greet)?;
    let (mut seq, mut seen) = (0u16, 0);
    loop {
        let r = request(s)?;
        seq = seq.wrapping_add(1);
        if let Some(a) = answer(&r, seq, "") { s.write_all(&a)?; }
        if r[0] == code { seen += 1; if seen == stop { return Ok((seq, r)); } }
    }
}
