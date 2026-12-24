//! cost WHAT TIMES: one kind of work, for counting instructions. `list` gives all with the time of each.
use std::hint::black_box;
use std::time::Instant;
use tanda_window::*;

fn work(what: &str) -> Option<Box<dyn FnMut()>> {
    let size = |b: bool| if b { (1920, 1080) } else { (1280, 720) };
    let big = what.ends_with("1080");
    let (w, h) = size(big);
    let mut c = Canvas::new(w, h).unwrap();
    let small = |a: u8| Image::from_rgba(32, 32, (0..1024).flat_map(|i| [i as u8, 9, 200, if a == 1 { if i % 3 == 0 { 0 } else { 255 } } else { a }]).collect()).unwrap();
    let page: String = (0..40).map(|i| format!("{i:3} The quick brown fox jumps over the lazy dog, and then it does it again ({i}).\n")).collect();
    let accents = page.replace('o', "ó").replace('a', "ą").replace('e', "ě");
    let sprites = move |c: &mut Canvas, i: &Image| for n in 0..1000u32 { c.image(i, f64::from(n * 37 % (w - 32)), f64::from(n * 91 % (h - 32))) };
    let shown = |inside: (u32, u32), canvas: (u32, u32)| { let (mut win, r) = Window::without_screen(Options { rate: 1000, ..Options::new("", canvas.0, canvas.1) }).unwrap(); r.send(Event::Resized { width: inside.0, height: inside.1 }); win.pump().unwrap(); Box::new(move || { win.show().unwrap(); }) as Box<dyn FnMut()> };
    Some(match what.trim_end_matches("-1080").trim_end_matches("-720") {
        "nothing" => Box::new(move || { black_box(&mut c); }),
        "clear" => Box::new(move || black_box(&mut c).clear(Color::rgb(1, 2, 3))),
        "clear-alpha" => Box::new(move || black_box(&mut c).clear(Color::rgba(1, 2, 3, 90))),
        "sprites-opaque" => { let i = small(255); Box::new(move || sprites(&mut c, &i)) }
        "sprites-holes" => { let i = small(1); Box::new(move || sprites(&mut c, &i)) }
        "sprites-alpha" => { let i = small(120); Box::new(move || sprites(&mut c, &i)) }
        "picture-whole" => { let i = Image::from_rgba(w, h, vec![255; (w * h * 4) as usize]).unwrap(); Box::new(move || black_box(&mut c).image(&i, 0.0, 0.0)) }
        "text-page" => Box::new(move || black_box(&mut c).text(4.0, 4.0, 12.0, &page, Color::WHITE)),
        "text-accents" => Box::new(move || black_box(&mut c).text(4.0, 4.0, 12.0, &accents, Color::WHITE)),
        "show-same" => shown((w, h), (w, h)),
        "show-fit-from-320x180" => shown((w, h), (320, 180)),
        "show-fit-from-1280x720" => shown((w, h), (1280, 720)),
        _ => return None,
    })
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "list" {
        for what in ["clear-720", "clear-1080", "clear-alpha-1080", "picture-whole-1080", "sprites-opaque-720", "sprites-holes-720", "sprites-alpha-720", "text-page-720", "text-accents-720"] {
            let mut f = work(what).unwrap();
            let mut best = f64::MAX;
            for _ in 0..60 { let t = Instant::now(); f(); best = best.min(t.elapsed().as_secs_f64()); }
            println!("{what:24} best of 60: {:.3} ms", best * 1e3);
        }
        return;
    }
    let mut f = work(&a[0]).unwrap();
    (0..a[1].parse::<u32>().unwrap()).for_each(|_| f());
}
