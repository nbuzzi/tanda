use std::io::{Read, Write, BufRead, BufReader};
use std::net::*;
use std::time::{Duration, Instant};
static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0); static FAILED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn show(mut t: Vec<f64>, secs: f64) { t.sort_by(|a, b| a.partial_cmp(b).unwrap()); let n = t.len(); if n == 0 { println!("nothing"); return; }
    let at = |p: f64| t[((n as f64 * p) as usize).min(n - 1)] * 1e6; println!("{:.0} per second, middle {:.0} us, 99% {:.0} us, longest {:.0} us ({} in all)", n as f64 / secs, at(0.5), at(0.99), at(1.0), n); }
fn ask(s: &mut TcpStream, buf: &mut [u8]) -> bool {
    if s.write_all(b"GET /items/5 HTTP/1.1\r\nhost: localhost\r\nuser-agent: load\r\naccept: */*\r\n\r\n").is_err() { return false; }
    let mut n = 0; loop { match s.read(&mut buf[n..]) { Ok(0) | Err(_) => return false, Ok(k) => n += k }
        if let Some(i) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") { let h = String::from_utf8_lossy(&buf[..i]).to_string(); let l: usize = h.split("content-length: ").nth(1).unwrap().split("\r\n").next().unwrap().parse().unwrap(); if n >= i + 4 + l { return true; } } } }
fn main() {
    let a: Vec<String> = std::env::args().collect(); let port: u16 = a[2].parse().unwrap(); let n = |i: usize| a[i].parse::<u64>().unwrap(); let to = ("127.0.0.1", port);
    match &*a[1] {
        "http" | "fresh" => { let fresh = a[1] == "fresh"; let end = Instant::now() + Duration::from_secs(n(4)); let start = Instant::now();
            let ts: Vec<_> = (0..n(3)).map(|_| std::thread::spawn(move || { let mut t = vec![]; let mut buf = [0; 4096]; let mut s = None;
                while Instant::now() < end { let b = Instant::now(); if s.is_none() || fresh { let c = match TcpStream::connect(to) { Ok(c) => c, Err(_) => { REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed); std::thread::sleep(Duration::from_millis(50)); continue } }; c.set_nodelay(true).unwrap(); c.set_read_timeout(Some(Duration::from_secs(1))).unwrap(); s = Some(c); }
                    if ask(s.as_mut().unwrap(), &mut buf) { t.push(b.elapsed().as_secs_f64()) } else { FAILED.fetch_add(1, std::sync::atomic::Ordering::Relaxed); s = None } } t })).collect();
            let all: Vec<Vec<f64>> = ts.into_iter().map(|t| t.join().unwrap()).collect(); let served = all.iter().filter(|t| !t.is_empty()).count(); print!("{served} clients served, {} times no answer in 1 s, {} times refused, ", FAILED.load(std::sync::atomic::Ordering::Relaxed), REFUSED.load(std::sync::atomic::Ordering::Relaxed)); show(all.concat(), start.elapsed().as_secs_f64()); }
        "ping" => { let mut s = TcpStream::connect(to).unwrap(); s.set_nodelay(true).unwrap(); let mut t = vec![]; let b0 = Instant::now(); for _ in 0..n(3) { let b = Instant::now(); s.write_all(&[7; 64]).unwrap(); s.read_exact(&mut [0; 64]).unwrap(); t.push(b.elapsed().as_secs_f64()); std::thread::sleep(Duration::from_millis(n(4))); } show(t, b0.elapsed().as_secs_f64()); }
        "uping" => { let s = UdpSocket::bind("127.0.0.1:0").unwrap(); s.connect(to).unwrap(); s.set_read_timeout(Some(Duration::from_secs(1))).unwrap(); let mut t = vec![]; let b0 = Instant::now(); for _ in 0..n(3) { let b = Instant::now(); s.send(&[7; 64]).unwrap(); if s.recv(&mut [0; 64]).is_ok() { t.push(b.elapsed().as_secs_f64()); } if n(4) > 0 { std::thread::sleep(Duration::from_millis(n(4))); } } show(t, b0.elapsed().as_secs_f64()); }
        "serve" => for s in TcpListener::bind(to).unwrap().incoming() { std::thread::spawn(move || { let mut s = s.unwrap(); s.set_nodelay(true).unwrap(); let mut r = BufReader::new(s.try_clone().unwrap()); let mut l = String::new();
            loop { l.clear(); if r.read_line(&mut l).unwrap_or(0) == 0 { return; } let p = l.split(' ').nth(1).unwrap().to_string(); loop { l.clear(); if r.read_line(&mut l).unwrap_or(0) == 0 { return; } if l == "\r\n" { break; } }
                let b = format!("{{\"path\":\"{p}\",\"ok\":true}}"); if s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{b}", b.len()).as_bytes()).is_err() { return; } } }); },
        _ => for s in TcpListener::bind(to).unwrap().incoming() { let mut s = s.unwrap(); s.set_nodelay(true).unwrap(); let mut b = [0; 1000]; while let Ok(n) = s.read(&mut b) { if n == 0 || s.write_all(&b[..n]).is_err() { break; } } },
    }
}
