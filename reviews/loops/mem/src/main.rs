// mem SIDE FILE: only reads and checks the program. Time, and the most memory that the process had.
macro_rules! side {
    ($m:ident, $core:ident, $syn:ident, $chk:ident) => {
        fn $m(src: &str) -> String {
            let say = |e: Vec<$core::Diag>| e.first().map_or(String::new(), |d| format!("{} {}", d.code, d.msg));
            match $syn::parse(src).map_err(say).and_then(|t| $chk::check(&t, src).map_err(say)) { Ok(p) => { std::mem::forget(p); "taken".into() } Err(e) => e }
        }
    };
}
side!(new, new_core, new_syntax, new_check);
side!(old, old_core, old_syntax, old_check);
side!(mid, mid_core, mid_syntax, mid_check);
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = std::fs::read_to_string(&a[2]).unwrap();
    let work = move || {
        let start = std::time::Instant::now();
        let end = match &*a[1] { "new" => new(&src), "old" => old(&src), _ => mid(&src) };
        let most = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").to_string();
        println!("{:.2}s {} {}", start.elapsed().as_secs_f64(), most.split_whitespace().skip(1).collect::<Vec<_>>().join(" "), end);
    };
    std::thread::Builder::new().stack_size(256 << 20).spawn(work).unwrap().join().unwrap();
}
