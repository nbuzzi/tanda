// A Machine or a host that goes away without its end. review-ending LIBRARY (the one of crates/ffi/tests/library/engine.rs)
use std::path::{Path, PathBuf};
use std::time::Instant;
use tanda_core::{End, Error, Host, Value};
use tanda_host::{Allow, LocalHost, Options};
use tanda_vm::{Compiled, Limits, Machine};
const TEXT: &str = "needs write, lib(\"./engine\")
extern \"./engine\" { fn engine_open(log: cstr, name: cstr); fn engine_block(); fn engine_version() -> i32; closing fn engine_close() -> f64; }
fn open(name: Str) -> Int { write(\"f\", name); engine_open(args()[0], name); engine_version() }
fn version() -> Int { engine_version() }
fn close() -> Int { engine_close(); 1 }
fn block() -> Int { engine_block(); 1 }
";
fn dir(n: &str, lib: &Path) -> PathBuf {
    let d = std::env::temp_dir().join(format!("review-ending-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); std::fs::copy(lib, d.join("engine.so")).unwrap(); d
}
fn host(d: &Path, needs: &[tanda_core::Need]) -> LocalHost {
    let h = LocalHost::new(Options { root: d.into(), lib: Allow::All, args: vec![d.join("log").to_str().unwrap().into()], ..Options::default() }).unwrap();
    h.declare(needs).unwrap(); h
}
fn log(d: &Path) -> String { format!("log [{}] f {}", std::fs::read_to_string(d.join("log")).unwrap_or_default().trim().replace('\n', " / "), std::fs::read_to_string(d.join("f")).unwrap_or("-".into())) }
fn show(r: Result<Value, Error>) -> String { match r { Ok(v) => format!("{v:?}"), Err(e) => format!("{} {}", e.code, e.msg) } }
fn main() {
    let lib = PathBuf::from(std::env::args().nth(1).unwrap());
    let program = tanda_check::check(&tanda_syntax::parse(TEXT).unwrap(), TEXT).unwrap();
    let needs = program.needs.clone();
    let at = |name: &str| program.funcs.iter().position(|f| &*f.name == name).unwrap();
    let limits = Limits::default();
    let call = |m: &mut Machine, c: &Compiled, h: &LocalHost, f: &str, a: &[&str]| show(m.call(c, at(f), a.iter().map(|s| Value::str(*s)).collect::<Vec<_>>().into_iter(), h, &limits));
    let new = || Compiled::new(&program).unwrap();
    {
        println!("## the Machine is dropped, then the host, and nobody says that it is over");
        let (d, c) = (dir("a", &lib), new()); let h = host(&d, &needs); let mut m = Machine::default();
        println!("   open: {}", call(&mut m, &c, &h, "open", &["one"])); drop(m);
        let h2 = host(&d, &needs); let c2 = new(); let mut m2 = Machine::default();
        println!("   another host while the first is there: {}; not closed: {:?}", call(&mut m2, &c2, &h2, "open", &["two"]), h.not_closed());
        drop(h); println!("   after the drop: {}", log(&d));
        println!("   another host then: {}", call(&mut m2, &c2, &h2, "open", &["two"])); h2.end(c2.closing(), End::Good); println!("   its end: {}, commit {:?}", log(&d), h2.commit().map(|c| c.len()).map_err(|e| e.msg));
    }
    {
        println!("## the same on another thread than the one that drops it");
        let (d, c) = (dir("b", &lib), new()); let h = host(&d, &needs);
        let m = std::thread::scope(|s| s.spawn(|| { let mut m = Machine::default(); println!("   open: {}", call(&mut m, &c, &h, "open", &["one"])); }).join());
        println!("   {}", m.is_ok()); drop(h); println!("   after the drop: {}", log(&d));
    }
    {
        println!("## the end is said on another thread than the calls");
        let (d, c) = (dir("c", &lib), new()); let h = host(&d, &needs);
        std::thread::scope(|s| { s.spawn(|| { let mut m = Machine::default(); println!("   open: {}", call(&mut m, &c, &h, "open", &["one"])); }).join().unwrap(); });
        h.end(c.closing(), End::Good); println!("   {}", log(&d)); h.end(c.closing(), End::Good); println!("   said twice: {}", log(&d));
    }
    {
        println!("## one Compiled for two hosts of two projects, whose libraries are two files: the first closes its own");
        let (d1, d2, c) = (dir("d1", &lib), dir("d2", &lib), new()); let (h1, h2) = (host(&d1, &needs), host(&d2, &needs)); let (mut a, mut b) = (Machine::default(), Machine::default());
        println!("   {} {}", call(&mut a, &c, &h1, "open", &["one"]), call(&mut b, &c, &h2, "open", &["two"]));
        println!("   the first closes: {}", call(&mut a, &c, &h1, "close", &[]));
        h1.end(c.closing(), End::Good); h2.end(c.closing(), End::Good); println!("   first {}\n   second {}; not closed {:?}", log(&d1), log(&d2), h2.not_closed());
    }
    {
        println!("## stop from another thread between two calls of a Machine: who closes?");
        let (d, c) = (dir("e", &lib), new()); let h = host(&d, &needs); let mut m = Machine::default(); println!("   open: {}", call(&mut m, &c, &h, "open", &["one"]));
        let t = Instant::now(); std::thread::scope(|s| { s.spawn(|| println!("   stop: {:?} after {:.1} s, not closed {:?}", h.stop().map_err(|e| e.msg), t.elapsed().as_secs_f64(), h.not_closed())); });
        println!("   {}; a call then: {}", log(&d), call(&mut m, &c, &h, "version", &[])); h.end(c.closing(), End::Failed); println!("   the end after it: {}, not closed {:?}", log(&d), h.not_closed());
    }
    println!("## tanda-embed");
    match tanda_embed::Program::load(TEXT) { Ok(_) => println!("   TAKEN"), Err(e) => println!("   {} {}", e[0].code, e[0].msg) }
    for n in ["a", "b", "c", "d1", "d2", "e"] { let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("review-ending-{}-{n}", std::process::id()))); }
}
