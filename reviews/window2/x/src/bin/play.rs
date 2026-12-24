//! play MODE SECONDS: a real window that tells what comes in. Modes: play (each frame shown), once (one picture and then only pump),
//! follow (the canvas follows the window), many (windows one after another), pace WIDTHxHEIGHT, signs (all letters)
use std::time::{Duration, Instant};
use tanda_window::*;

fn scene(c: &mut Canvas, text: &str, mouse: (f64, f64)) {
    c.clear(Color::rgb(20, 24, 40));
    let (w, h) = (c.width() as f64, c.height() as f64);
    c.rect(Rect::new(0.0, 0.0, w, 2.0), Color::WHITE); c.rect(Rect::new(0.0, h - 2.0, w, 2.0), Color::WHITE);
    c.rect(Rect::new(0.0, 0.0, 2.0, h), Color::WHITE); c.rect(Rect::new(w - 2.0, 0.0, 2.0, h), Color::WHITE);
    c.circle(60.0, 60.0, 30.0, Color::rgb(230, 80, 70));
    let _ = c.polygon(&[(120.0, 90.0), (160.0, 30.0), (200.0, 90.0)], Color::rgba(80, 200, 120, 160));
    c.line((210.0, 90.0), (290.0, 30.0), 4.0, Color::rgb(255, 200, 80));
    c.text(12.0, 110.0, 24.0, text, Color::WHITE);
    c.rect(Rect::new(mouse.0 - 5.0, mouse.1 - 5.0, 10.0, 10.0), Color::rgb(0, 255, 255));
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let end = Instant::now() + Duration::from_secs_f64(a[1].parse().unwrap());
    let start = Instant::now();
    match a[0].as_str() {
        "many" => {
            let n: u32 = a[2].parse().unwrap();
            let mut slowest = Duration::ZERO;
            for i in 0..n {
                let t = Instant::now();
                let mut w = Window::open(Options { rate: 1000, ..Options::new(&format!("n {i}"), 200 + i % 50, 100) }).unwrap();
                w.canvas().clear(Color::rgb(i as u8, 90, 90)); w.show().unwrap(); w.show().unwrap();
                slowest = slowest.max(t.elapsed());
            }
            println!("{n} windows, slowest {slowest:?}, open files now {}", std::fs::read_dir("/proc/self/fd").map_or(0, |d| d.count()));
        }
        "pace" => {
            let (w, h) = a[2].split_once('x').unwrap();
            let (w, h) = (w.parse().unwrap(), h.parse().unwrap());
            let mut win = Window::open(Options::new("pace", w, h)).unwrap();
            let mut times = vec![]; let mut show = vec![]; let mut n = 0u32;
            win.show().unwrap();
            let begin = Instant::now();
            while Instant::now() < end { win.canvas().clear(Color::rgb(n as u8, 60, 90)); let t = Instant::now(); let s = win.show().unwrap(); times.push(s * 1e3); show.push(t.elapsed().as_secs_f64() * 1e3); n += 1; }
            let rate = n as f64 / begin.elapsed().as_secs_f64();
            times.sort_by(f64::total_cmp);
            let at = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
            println!("{w}x{h}: {n} frames, {rate:.3} a second; frame ms: least {:.2}, 1% {:.2}, middle {:.2}, 99% {:.2}, most {:.2}; {} over 20 ms", at(0.0), at(0.01), at(0.5), at(0.99), at(1.0), times.iter().filter(|t| **t > 20.0).count());
        }
        // N frames without a pause, for counting instructions
        "frames" => {
            let (w, h) = a[3].split_once('x').unwrap();
            let mut win = Window::open(Options { rate: 1000, ..Options::new("frames", w.parse().unwrap(), h.parse().unwrap()) }).unwrap();
            for _ in 0..a[2].parse::<u32>().unwrap() { win.show().unwrap(); }
        }
        "signs" => {
            let mut w = Window::open(Options::new("signs", 780, 560)).unwrap();
            let all: Vec<char> = (0x20u32..0x250).chain(0x1E00..0x1F00).chain([0x2018, 0x2019, 0x201C, 0x201D, 0x2013, 0x2014, 0x2026, 0x2022, 0x20AC, 0x2190, 0x2191, 0x2192, 0x2193, 0x2665]).filter_map(char::from_u32).filter(|c| !c.is_control()).collect();
            let text: String = all.chunks(64).map(|l| l.iter().collect::<String>() + "\n").collect();
            while Instant::now() < end && w.is_open() { w.canvas().clear(Color::BLACK); w.canvas().text(4.0, 4.0, 24.0, &text, Color::WHITE); w.show().unwrap(); }
        }
        mode => {
            let mut w = match Window::open(Options { size: if mode == "follow" { Size::Follow } else { Size::Fixed }, ..Options::new(&format!("Review {mode} ñ€"), 320, 160) }) { Ok(w) => w, Err(e) => { println!("open: {e}"); return } };
            println!("open: scale {}, id {:?}", w.scale(), w.handle());
            let (mut text, mut before, mut mouse, mut frames) = (String::new(), String::new(), (0.0, 0.0), 0);
            loop {
                let i = w.input();
                let held: Vec<_> = Key::ALL.iter().filter(|k| i.held(**k)).map(|k| k.name()).collect();
                let new: Vec<_> = Key::ALL.iter().filter(|k| i.pressed(**k)).map(|k| k.name()).collect();
                let b: Vec<_> = [Button::Left, Button::Middle, Button::Right].into_iter().filter(|b| i.button_held(*b)).collect();
                let now = format!("held {held:?} buttons {b:?} focus {} open {}", w.is_focused(), w.is_open());
                let extra = !i.text().is_empty() || !new.is_empty() || i.wheel() != (0.0, 0.0) || i.mouse() != mouse;
                if now != before || extra { println!("{:6.2} {now} pressed {new:?} text {:?} wheel {:?} mouse {:?}", start.elapsed().as_secs_f64(), i.text(), i.wheel(), i.mouse()); }
                before = now; mouse = i.mouse(); text.push_str(i.text());
                if !w.is_open() || Instant::now() > end { break }
                let size = (w.canvas().width(), w.canvas().height());
                if mode != "once" || frames < std::env::var("FIRST").map_or(1, |v| v.parse().unwrap()) { scene(w.canvas(), &text, mouse); if let Err(e) = w.show() { println!("show: {e}, open {}", w.is_open()); break } }
                else { std::thread::sleep(Duration::from_millis(16)); if let Err(e) = w.pump() { println!("pump: {e}"); break } }
                if (w.canvas().width(), w.canvas().height()) != size { println!("{:6.2} canvas {}x{}", start.elapsed().as_secs_f64(), w.canvas().width(), w.canvas().height()); }
                frames += 1;
            }
            println!("typed: {text:?}, {frames} frames");
        }
    }
}
