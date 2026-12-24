//! A program that opens a window, inside of a program in Rust that allowed nothing
use tanda_embed::*;
use tanda_host::{LocalHost, Options};
fn main() {
    let p = Program::load("needs window\nlet w = window(\"Embedded\", 90, 90);\nw.show();\nw.is_open()").unwrap_or_else(|e| panic!("{e:?}"));
    println!("Nothing: {:?}", Caller::new(&p, Limits::default()).run(&Nothing).map_err(|e| e.to_string()));
    for (window, declare) in [(false, true), (false, false), (true, true)] {
        let h = LocalHost::new(Options { window, ..Options::default() }).unwrap(); if declare { h.declare(p.needs()).unwrap(); }
        println!("LocalHost window {window} declare {declare}: {:?}", Caller::new(&p, Limits::default()).run(&h).map_err(|e| e.to_string()));
    }
    // No limit of time, one that ends inside of one operation, and a window that comes back into another host
    let loops = Program::load("needs window\nlet w = window(\"Embedded\", 90, 90);\nlet mut xs = (0..2000000).map(|i| i * 7919 % 2000003);\nlet mut n = 0;\nwhile n < 100000 { xs = xs.sort().rev(); n += 1; }").unwrap();
    for (own, host_seconds) in [(Some(2), None), (None, Some(2)), (Some(2), Some(2)), (Some(9), Some(1))] {
        let h = LocalHost::new(Options { window: true, seconds: host_seconds, ..Options::default() }).unwrap(); h.declare(loops.needs()).unwrap(); let t = std::time::Instant::now();
        println!("limits {own:?}, host {host_seconds:?}: {:?} after {:?}", Caller::new(&loops, Limits { seconds: own, ..Limits::default() }).run(&h).map_err(|e| e.to_string()), t.elapsed());
    }
    let two = Program::load("needs window\nfn make() -> Window { window(\"Embedded\", 90, 90) }\nfn use_it(w: Window) -> Bool { w.clear(\"red\"); w.show(); w.is_open() }\nfn many(w: Window) -> [Window] { [w, w] }").unwrap();
    let host = || { let h = LocalHost::new(Options { window: true, seconds: None, ..Options::default() }).unwrap(); h.declare(two.needs()).unwrap(); h }; let (h1, h2) = (host(), host());
    let mut c = Caller::new(&two, Limits { seconds: None, ..Limits::default() });
    let (make, use_it, many) = (two.function("make", "fn() -> Window").unwrap(), two.function("use_it", "fn(Window) -> Bool").unwrap(), two.function("many", "fn(Window) -> [Window]").unwrap());
    let w = c.call(&make, [], &h1).unwrap(); println!("own host {:?}", c.call(&use_it, [w.clone()], &h1).map_err(|e| e.to_string())); println!("another host {:?}", c.call(&use_it, [w.clone()], &h2).map_err(|e| e.to_string())); println!("Nothing {:?}", c.call(&use_it, [w.clone()], &Nothing).map_err(|e| e.to_string())); println!("many {:?}", c.call(&many, [w.clone()], &h1).map_err(|e| e.to_string()));
    h1.commit().unwrap(); println!("after commit {:?}", c.call(&use_it, [w], &h1).map_err(|e| e.to_string()));
}
