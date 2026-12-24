//! hostile CASE: one small thing each, with a limit of 40 s outside of it
use std::io::Write;
use std::time::{Duration, Instant};
use tanda_window::*;
use x::*;
#[global_allocator]
static A: Count = Count;
fn mb() -> usize { PEAK.load(std::sync::atomic::Ordering::Relaxed) >> 20 }

fn main() {
    let case = std::env::args().nth(1).unwrap();
    std::thread::spawn(|| { let limit = if std::env::args().nth(1).is_some_and(|c| ["frozen", "repaint", "sip", "sip-unix", "threads", "life"].contains(&&*c)) { 330 } else { 40 }; std::thread::sleep(Duration::from_secs(limit)); println!("STILL WAITING after {limit} s, most memory {} MB", mb()); std::process::exit(9) });
    let l = listen(std::env::var("N").map_or(77, |n| n.parse().unwrap()));
    let start = Instant::now();
    let options = |w, h| Options { rate: 1000, ..Options::new("t", w, h) };
    let g = greeting(24, (8000, 4000), 65535, 0);
    match case.as_str() {
        // one byte each half second of a greeting that says it is long
        "drip" => {
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; let _ = hello(&mut s); let _ = s.write_all(&[1, 0, 11, 0, 0, 0, 255, 255]); while s.write_all(&[0]).is_ok() { std::thread::sleep(Duration::from_millis(500)); } });
            println!("open: {:?}", Window::open(options(20, 10)).map(|_| ()));
        }
        // after the window is open: `flood` packets that nobody waits for, `mapping` a new keyboard after each answer about it
        "flood" | "mapping" | "events" => {
            let c = case.clone();
            std::thread::spawn(move || {
                let mut s = l.accept().unwrap().0;
                let (mut seq, _) = serve_until(&mut s, &g, 43, 1).unwrap();
                if c == "mapping" {
                    let mut m = event(34, 0, 0); m[4] = 1;
                    let _ = s.write_all(&m);
                    loop { let Ok(r) = request(&mut s) else { return }; seq = seq.wrapping_add(1); if r[0] == 119 { let _ = s.write_all(&m); } if let Some(a) = answer(&r, seq, "") { if s.write_all(&a).is_err() { return } } }
                }
                let mut p = event(if c == "flood" { 1 } else { 6 }, 0, 0); p[4..8].fill(0);
                let many = p.repeat(60_000);
                while s.write_all(&many).is_ok() {}
            });
            let mut w = Window::open(options(20, 10)).unwrap();
            println!("open after {:?}", start.elapsed());
            std::thread::sleep(Duration::from_millis(100));
            println!("pump: {:?}", w.pump());
        }
        // a server that never reads the picture, a few bytes at a time
        "sip" => {
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; serve_until(&mut s, &g, 43, 1).unwrap(); let mut b = [0; 60_000]; while std::io::Read::read(&mut s, &mut b).is_ok_and(|n| n > 0) { std::thread::sleep(Duration::from_millis(900)); } });
            let mut w = Window::open(options(4000, 3000)).unwrap();
            let t = Instant::now();
            println!("show: {:?} after {:?}", w.show(), t.elapsed());
        }
        // a server with the shortest allowed messages, and a window wider than they are
        "wide" => {
            let g = greeting(24, (8000, 4000), 4096, 0);
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; let r = serve_until(&mut s, &g, 72, 1); println!("server: a picture of {} words, and it said that it takes 4096", r.unwrap().1.len() / 4); });
            let mut w = Window::open(options(5000, 10)).unwrap();
            println!("show: {:?}", w.show());
            std::thread::sleep(Duration::from_millis(200));
        }
        // an authority file without an end
        "zero" => {
            std::env::set_var("XAUTHORITY", "/dev/zero");
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; let _ = serve_until(&mut s, &g, 43, 1); });
            println!("open: {:?}, most memory {} MB", Window::open(options(20, 10)).map(|_| ()), mb());
        }
        // which secret goes to which server
        "cookie" => {
            let entry = |family: u16, address: &[u8], number: &[u8], secret: &[u8]| { let mut f = family.to_be_bytes().to_vec(); for t in [address, number, b"MIT-MAGIC-COOKIE-1", secret] { f.extend((t.len() as u16).to_be_bytes()); f.extend(t); } f };
            let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
            let mut f = entry(256, name.trim().as_bytes(), b"77", b"SECRET-OF-THIS-PC");
            f.extend(entry(0, &[127, 0, 0, 1], b"77", b"secret-of-127.0.0.1"));
            let at = std::env::temp_dir().join("review-cookie");
            std::fs::write(&at, f).unwrap();
            std::env::set_var("XAUTHORITY", &at);
            let t = std::thread::spawn(move || { let mut s = l.accept().unwrap().0; let (_, d) = hello(&mut s).unwrap(); println!("the server at 127.0.0.1 got {:?}", String::from_utf8_lossy(&d)); });
            let _ = Window::open(options(20, 10)); t.join().unwrap(); let _ = std::fs::remove_file(at);
        }
        // the server refuses, with signs that a terminal obeys
        "refuse" => {
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; let _ = hello(&mut s); let t = b"\x1b]0;owned\x07\x1b[31mred\0\0\0"; let mut a = vec![0, t.len() as u8, 11, 0, 0, 0, t.len() as u8 / 4, 0]; a.extend(t); let _ = s.write_all(&a); });
            println!("open: {:?}", Window::open(options(20, 10)).map(|_| ()).map_err(|e| e.to_string()));
        }
        // the program does something else while the mouse moves: N movements
        "busy" => {
            let n: usize = std::env::args().nth(2).unwrap().parse().unwrap();
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; serve_until(&mut s, &g, 43, 1).unwrap(); let _ = s.write_all(&event(6, 0, 0).repeat(n)); std::thread::sleep(Duration::from_secs(30)); });
            let mut w = Window::open(options(20, 10)).unwrap();
            std::thread::sleep(Duration::from_secs(1));
            let mut last = Ok(());
            for _ in 0..50 { last = w.pump(); if last.is_err() { break } std::thread::sleep(Duration::from_millis(5)); }
            println!("{n} movements, then pump: {last:?}, open {}", w.is_open());
        }
        // the window is destroyed: the event, and behind it the error of a picture that was on its way
        "gone" => {
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; let (seq, _) = serve_until(&mut s, &g, 72, 1).unwrap(); let mut b = event(17, 0, 0).to_vec(); let mut e = [0; 32]; e[1] = 9; e[2..4].copy_from_slice(&seq.to_le_bytes()); e[10] = 72; b.extend(e); let _ = s.write_all(&b); std::thread::sleep(Duration::from_secs(5)); });
            let mut w = Window::open(options(20, 10)).unwrap();
            println!("show: {:?}", w.show()); std::thread::sleep(Duration::from_millis(200)); println!("show: {:?}", w.show());
        }
        // a host with two addresses (from /etc/hosts): behind the first nobody answers, behind the second is a good server
        "addresses" => {
            use std::net::ToSocketAddrs;
            println!("order: {:?}", ("two", 6078).to_socket_addrs().map(|a| a.collect::<Vec<_>>()));
            let a: Vec<_> = ("two", 6078).to_socket_addrs().unwrap().collect(); let _dead = std::net::TcpListener::bind(a[0]).unwrap(); let good = std::net::TcpListener::bind(a[1]).unwrap();
            // A queue that is full: what comes after that is dropped, as by a firewall
            let mut full = vec![]; while let Ok(s) = std::net::TcpStream::connect_timeout(&a[0], Duration::from_millis(300)) { full.push(s); }
            println!("queue of the first full after {}", full.len());
            std::thread::spawn(move || { let mut s = good.accept().unwrap().0; println!("the second address was tried"); let _ = serve_until(&mut s, &g, 43, 1); std::thread::sleep(Duration::from_secs(60)); });
            std::env::set_var("DISPLAY", "two:78"); let t = Instant::now();
            println!("open: {:?} after {:?}", Window::open(options(20, 10)).map(|_| ()), t.elapsed());
        }
        // a socket of the system whose server does not accept, with a full queue
        "queue" => {
            std::fs::create_dir_all("/tmp/.X11-unix").unwrap(); let _dead = std::os::unix::net::UnixListener::bind("/tmp/.X11-unix/X79").unwrap();
            let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)); let c = n.clone();
            std::thread::spawn(move || { let mut full = vec![]; while let Ok(s) = std::os::unix::net::UnixStream::connect("/tmp/.X11-unix/X79") { full.push(s); c.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } });
            std::thread::sleep(Duration::from_secs(1)); println!("queue full after {}", n.load(std::sync::atomic::Ordering::SeqCst));
            std::env::set_var("DISPLAY", ":79"); let t = Instant::now();
            println!("open: {:?} after {:?}", Window::open(options(20, 10)).map(|_| ()), t.elapsed());
        }
        // a server that takes in nothing after the window is there: how long does show() keep the program?
        "frozen" => {
            let n = |i| std::env::args().nth(i).unwrap().parse().unwrap();
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; serve_until(&mut s, &g, 43, 1).unwrap(); std::thread::sleep(Duration::from_secs(300)); });
            let mut w = Window::open(options(n(2), n(3))).unwrap();
            let t = Instant::now();
            println!("show of {}x{}: {:?} after {:?}", n(2), n(3), w.show(), t.elapsed());
        }
        // a slow line, 500 KB a second: a picture that show() may send, then an Expose, which sends it again out of pump()
        "repaint" => {
            std::thread::spawn(move || {
                let mut s = l.accept().unwrap().0; serve_until(&mut s, &g, 43, 1).unwrap();
                let size = 2560 * 1440 * 4; let (mut got, mut told) = (0, false); let mut b = vec![0; 50_000];
                while let Ok(n) = std::io::Read::read(&mut s, &mut b) { if n == 0 { break } got += n; std::thread::sleep(Duration::from_millis(100)); if got >= size && !told { told = true; let mut e = event(12, 0, 0); e[4..8].copy_from_slice(&0x40_0001u32.to_le_bytes()); e[8..32].fill(0); let _ = s.write_all(&e); } }
            });
            let mut w = Window::open(options(2560, 1440)).unwrap();
            let t = Instant::now();
            println!("show: {:?} after {:?}", w.show(), t.elapsed());
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(90) { let p = Instant::now(); let r = w.pump(); if r.is_err() || p.elapsed() > Duration::from_secs(1) { println!("pump: {r:?} after {:?} in it, open {}", p.elapsed(), w.is_open()); break } std::thread::sleep(Duration::from_millis(50)); }
        }
        // 20,000 times Expose, with a new size between, so that they cannot be joined: how many pictures go out?
        "expose" => {
            let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)); let count = seen.clone();
            std::thread::spawn(move || {
                let mut s = l.accept().unwrap().0; serve_until(&mut s, &g, 43, 1).unwrap(); let mut other = s.try_clone().unwrap();
                std::thread::spawn(move || { let mut e = event(12, 0, 0); e[4..8].copy_from_slice(&0x40_0001u32.to_le_bytes()); e[8..32].fill(0); let mut c = event(22, 0, 0); c[20..24].copy_from_slice(&[20, 0, 10, 0]); let _ = other.write_all(&[e, c].concat().repeat(20_000)); });
                while let Ok(r) = request(&mut s) { if r[0] == 72 { count.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } }
            });
            let mut w = Window::open(options(20, 10)).unwrap(); w.show().unwrap();
            let t = Instant::now(); let mut pumps = 0; while t.elapsed() < Duration::from_secs(3) { w.pump().unwrap(); pumps += 1; std::thread::sleep(Duration::from_millis(5)); }
            println!("40,000 packets, {pumps} pumps, pictures sent: {}, open {}", seen.load(std::sync::atomic::Ordering::SeqCst), w.is_open());
        }
        // random keys, buttons and movements, some with a new keyboard between: is the state in the end that of the last ones?
        "order" => {
            std::thread::spawn(move || {
                let mut s = l.accept().unwrap().0; let (mut seq, _) = serve_until(&mut s, &g, 43, 1).unwrap(); let mut other = s.try_clone().unwrap();
                std::thread::spawn(move || { let mut r = Rng(9); let mut at;
                    for round in 0..300u16 { let mut b = vec![];
                        for _ in 0..200 { at = [r.below(300) as u16, r.below(200) as u16]; let mut m = event(6, 0, 0); m[24..26].copy_from_slice(&at[0].to_le_bytes()); m[26..28].copy_from_slice(&at[1].to_le_bytes()); b.extend(m);
                            if r.one_in(3) { let mut m = event(4 + r.below(2) as u8, 1, 0); m[24..26].copy_from_slice(&at[0].to_le_bytes()); m[26..28].copy_from_slice(&at[1].to_le_bytes()); b.extend(m); }
                            if r.one_in(5) { b.extend(event(2 + r.below(2) as u8, 24, 0)); }
                            if r.one_in(40) { let mut m = event(34, 0, 0); m[4] = 1; b.extend(m); } }
                        // The end of a round: key and button by whether it is odd, and a place that says the round
                        let odd = (round % 2) as u8; let mut m = event(5 - odd, 1, 0); m[24..26].copy_from_slice(&round.to_le_bytes()); b.extend(event(3 - odd, 24, 0)); b.extend(m); b.extend({ let mut k = event(2, 10, 0); k[1] = 10; k }); b.extend(event(3, 10, 0));
                        if other.write_all(&b).is_err() { return } std::thread::sleep(Duration::from_millis(12)); } });
                loop { let Ok(r) = request(&mut s) else { return }; seq = seq.wrapping_add(1); if let Some(a) = answer(&r, seq, "") { if s.write_all(&a).is_err() { return } } }
            });
            let mut w = Window::open(options(300, 200)).unwrap(); let (mut ends, mut wrong, mut quiet) = (0, 0, 0); let t = Instant::now();
            while t.elapsed() < Duration::from_secs(20) && quiet < 200 { w.pump().unwrap(); quiet += 1; let i = w.input();
                if i.released(Key::Digit1) { quiet = 0; ends += 1; let round = i.mouse().0 - 0.5; let odd = round % 2.0 == 1.0;
                    // Only when nothing of the next round came with it
                    if i.mouse().1 == 4.5 { if i.held(Key::Q) != odd || i.button_held(Button::Left) != odd { wrong += 1; println!("round {round}: key {} button {}", i.held(Key::Q), i.button_held(Button::Left)); } } else { ends -= 1 } }
                std::thread::sleep(Duration::from_millis(1)); }
            println!("{ends} ends of rounds looked at, {wrong} wrong, open {}", w.is_open());
        }
        // 1,000 windows that are asked for at the same time at a socket of the system that is full: what do they leave behind?
        // TRIES times one after the other at a full socket, then it comes to life: while nobody waits, or (MID=1) in the middle of a try
        "life" => {
            use std::io::{Read, Write}; use std::os::unix::net::{UnixListener, UnixStream}; use std::sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering::SeqCst}};
            let env = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<usize>().ok()); let (tries, mid, port) = (env("TRIES").unwrap_or(3), env("MID").is_some(), 6000 + env("N").unwrap_or(77));
            std::fs::create_dir_all("/tmp/.X11-unix").unwrap(); let dead = UnixListener::bind("/tmp/.X11-unix/X78").unwrap(); std::env::set_var("DISPLAY", ":78");
            let full = Arc::new(Mutex::new(vec![])); let f = full.clone(); let done = Arc::new(std::sync::atomic::AtomicBool::new(false)); let d = done.clone(); std::thread::spawn(move || loop { match UnixStream::connect("/tmp/.X11-unix/X78") { Ok(s) if !d.load(SeqCst) => f.lock().unwrap().push(s), _ => return } }); std::thread::sleep(Duration::from_secs(1));
            let count = |what: &str| println!("{what}: {} threads, {} files", std::fs::read_dir("/proc/self/task").unwrap().count(), std::fs::read_dir("/proc/self/fd").unwrap().count()); count("before");
            let opened = Arc::new(AtomicUsize::new(0)); let spoke = Arc::new(AtomicUsize::new(0)); let (o2, s2) = (opened.clone(), spoke.clone());
            std::thread::spawn(move || for s in l.incoming() { let (mut s, g, o2) = (s.unwrap(), g.clone(), o2.clone()); std::thread::spawn(move || { if let Ok((mut seq, _)) = serve_until(&mut s, &g, 43, 1) { o2.fetch_add(1, SeqCst); while let Ok(q) = request(&mut s) { seq = seq.wrapping_add(1); if let Some(a) = answer(&q, seq, "") { let _ = s.write_all(&a); } } } }); });
            let live = move || { done.store(true, SeqCst); full.lock().unwrap().clear(); std::thread::spawn(move || for s in dead.incoming() { let mut s: UnixStream = s.unwrap(); let s2 = s2.clone(); let mut b = [0; 60_000]; s.set_read_timeout(Some(Duration::from_secs(1))).unwrap(); let n = s.read(&mut b).unwrap_or(0); if n == 0 { continue } s.set_read_timeout(None).unwrap(); std::thread::spawn(move || { s2.fetch_add(1, SeqCst); let mut t = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap(); t.write_all(&b[..n]).unwrap(); let (mut a, mut c) = (t.try_clone().unwrap(), s.try_clone().unwrap()); std::thread::spawn(move || std::io::copy(&mut a, &mut c)); let _ = std::io::copy(&mut s, &mut t); }); }); };
            let mut said = std::collections::BTreeMap::<String, usize>::new(); let t = Instant::now(); let mut threads = 0;
            for _ in 0..tries { *said.entry(format!("{:?}", Window::open(options(9, 9)).map(|_| ()))).or_default() += 1; threads = threads.max(std::fs::read_dir("/proc/self/task").unwrap().count()); }
            println!("{tries} tries after each other: {said:?} after {:?}, at most {threads} threads", t.elapsed()); count("after");
            if mid { std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(4)); live() }); } else { live(); std::thread::sleep(Duration::from_secs(2)); count("alive, nobody waits"); }
            for i in 0..3 { let t = Instant::now(); match Window::open(options(30, 20)) { Err(e) => println!("open {i}: {e:?} after {:?}", t.elapsed()), Ok(mut w) => { let took = t.elapsed(); w.canvas().clear(Color::WHITE); println!("open {i}: fine after {took:?}, show {:?}, pump {:?}", w.show(), w.pump()); } } }
            std::thread::sleep(Duration::from_secs(1)); println!("the server heard {} that spoke, and {} windows were made", spoke.load(SeqCst), opened.load(SeqCst));
        }
        "threads" => {
            std::fs::create_dir_all("/tmp/.X11-unix").unwrap(); let dead = std::os::unix::net::UnixListener::bind("/tmp/.X11-unix/X78").unwrap();
            let c = std::thread::spawn(move || { let mut full = vec![]; loop { match std::os::unix::net::UnixStream::connect("/tmp/.X11-unix/X78") { Ok(s) => full.push(s), Err(_) => { std::thread::sleep(Duration::from_secs(99)); drop(full); return } } } });
            std::thread::sleep(Duration::from_secs(1)); std::env::set_var("DISPLAY", ":78");
            let count = |what: &str| println!("{what}: {} threads, {} files", std::fs::read_dir("/proc/self/task").unwrap().count(), std::fs::read_dir("/proc/self/fd").unwrap().count());
            count("before"); let t = Instant::now();
            let all: Vec<_> = (0..100).map(|_| std::thread::Builder::new().stack_size(1 << 18).spawn(|| Window::open(Options::new("t", 9, 9)).map(|_| ()).map_err(|e| format!("{e:?}"))).unwrap()).collect();
            let mut said = std::collections::BTreeMap::<String, usize>::new(); for a in all { *said.entry(format!("{:?}", a.join().unwrap())).or_default() += 1; }
            println!("100 tries at once: {said:?} after {:?}", t.elapsed()); std::thread::sleep(Duration::from_secs(1)); count("after"); std::thread::sleep(Duration::from_secs(5)); count("5 s later");
            drop(dead); std::thread::sleep(Duration::from_secs(1)); count("when the server is gone"); drop(c);
        }
        // the server that sips, 60 KB each 0.9 s, on a socket of the system: is the limit of 24 s for 1280x720 kept?
        "sip-unix" => {
            use std::io::{Read, Write}; use std::os::unix::net::{UnixListener, UnixStream};
            std::fs::create_dir_all("/tmp/.X11-unix").unwrap(); let _ = std::fs::remove_file("/tmp/.X11-unix/X77"); let u = UnixListener::bind("/tmp/.X11-unix/X77").unwrap(); std::env::set_var("DISPLAY", ":77");
            // The good server is on TCP; this only carries the bytes until the window is there.
            let open = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)); let o = open.clone();
            std::thread::spawn(move || { let mut s = l.accept().unwrap().0; serve_until(&mut s, &g, 43, 1).unwrap(); let mut b = [0; 60_000]; while s.read(&mut b).is_ok_and(|n| n > 0) {} });
            std::thread::spawn(move || { let mut s: UnixStream = u.accept().unwrap().0; let mut t = std::net::TcpStream::connect("127.0.0.1:6077").unwrap(); let (mut s2, mut t2) = (s.try_clone().unwrap(), t.try_clone().unwrap());
                std::thread::spawn(move || std::io::copy(&mut t2, &mut s2)); let mut b = [0; 60_000]; loop { let n = s.read(&mut b).unwrap_or(0); if n == 0 { return } let _ = t.write_all(&b[..n]); if o.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(900)); } } });
            let mut w = Window::open(options(1280, 720)).unwrap(); open.store(true, std::sync::atomic::Ordering::SeqCst); let t = Instant::now();
            println!("show: {:?} after {:?}", w.show(), t.elapsed());
        }
        // a canvas of a fixed size, shown once; then the window gets bigger and the program only looks for events
        "refit" => {
            let (mut w, r) = Window::without_screen(options(20, 10)).unwrap();
            w.canvas().clear(Color::WHITE); w.show().unwrap();
            r.send(Event::Resized { width: 40, height: 20 }); r.send(Event::MouseMoved { x: 20.5, y: 10.5 }); w.pump().unwrap();
            let (_, a, b) = r.shown().unwrap(); println!("window 40x20, picture still {a}x{b}, pictures {}, mouse in the canvas {:?}", r.frames(), w.input().mouse());
        }
        _ => panic!("which case?"),
    }
    println!("ended after {:?}, most memory {} MB", start.elapsed(), mb());
}
