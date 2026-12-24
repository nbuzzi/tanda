//! probe cases FILE...      programs split by "=== name" lines, in the interpreter, as IR and as machine code
//! probe random FROM COUNT  random programs, the same way
//! probe show SEED          one of them
//! probe ir FILE            the IR of a program;  probe code FILE OUT  its machine code, and where each function begins
mod gen;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use tanda_core::{hir, Host};
use tanda_host::{LocalHost, Options as Allowed};
use tanda_native::{run, Checks, Engine, Limits, Options, Start};

fn checked(code: &str) -> Result<hir::Program, String> {
    let tree = tanda_syntax::parse(code).map_err(|e| format!("{e:?}"))?;
    tanda_check::check(&tree, code).map_err(|e| format!("{e:?}"))
}

#[derive(Clone, Debug)]
struct Cap { steps: u64, depth: usize, items: usize, bytes: usize }
const FREE: Cap = Cap { steps: 300_000, depth: 200, items: 100_000, bytes: 1 << 20 };

fn seen(host: &LocalHost, p: &hir::Program, cap: &Cap, engine: Option<Engine>) -> (String, u64) {
    let seconds = 20;
    let Cap { steps, depth, items, bytes } = *cap;
    let end = catch_unwind(AssertUnwindSafe(|| host.declare(&p.needs).map(|()| match engine {
        Some(engine) => {
            let l = Limits { seconds, steps, depth, items, bytes };
            run(p, Start::Main, host, &l, &Options { engine, checks: Checks { keep: true, fail_at: None } })
        }
        None => tanda_vm::run_counted(p, host, &tanda_vm::Limits { seconds, steps, depth, items, bytes, ..Default::default() }),
    })));
    let steps = if let Ok(Ok((_, s))) = &end { *s } else { 0 };
    let printed = host.printed();
    let changes = host.commit().map(|c| c.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>());
    let _ = host.rollback(0);
    let end = match end { Ok(e) => format!("{e:?}"), Err(_) => "PANIC".into() };
    (format!("{end}\n{printed:?}\n{changes:?}"), steps)
}

/// What differs, or nothing
fn compare(root: &std::path::Path, code: &str, limits: bool) -> Result<Option<String>, String> {
    let p = checked(code)?;
    let host = || LocalHost::new(Allowed { root: root.into(), plan: true, ..Allowed::default() }).unwrap();
    if let Ok(l) = catch_unwind(AssertUnwindSafe(|| tanda_lower::lower(&p, &p.main))).unwrap_or_else(|_| panic!("lower panics\n{code}")) {
        if let Err(e) = tanda_ir::verify(&l.module) { return Ok(Some(format!("VERIFY {e}"))); }
        if let Err(e) = tanda_ir::verify_ownership(&l.module) { return Ok(Some(format!("OWNERSHIP {e}"))); }
    }
    let (want, steps) = seen(&host(), &p, &FREE, None);
    let mut caps = vec![FREE];
    if limits {
        for s in [steps, steps.saturating_sub(1), steps / 2, steps / 3, 7, 1] { caps.push(Cap { steps: s, ..FREE }); }
        for d in [0, 1, 2] { caps.push(Cap { depth: d, ..FREE }); }
        for i in [1, 3, 9] { caps.push(Cap { items: i, ..FREE }); }
        for b in [4, 30] { caps.push(Cap { bytes: b, ..FREE }); }
    }
    for (i, cap) in caps.iter().enumerate() {
        let want = if i == 0 { want.clone() } else { seen(&host(), &p, cap, None).0 };
        for engine in [Engine::Interpreter, Engine::Machine] {
            let found = seen(&host(), &p, cap, Some(engine)).0;
            if found != want {
                return Ok(Some(format!("{engine:?} {}\n want {want}\nfound {found}", if i == 0 { String::new() } else { format!("{cap:?}") })));
            }
        }
    }
    Ok(None)
}

fn main() {
    let t = std::thread::Builder::new().stack_size(1 << 30).spawn(work).unwrap();
    t.join().unwrap();
}

fn work() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::env::temp_dir().join(format!("probe{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
    match args[0].as_str() {
        "cases" => {
            let (mut n, mut bad, mut refused) = (0, 0, 0);
            for file in &args[1..] {
                let text = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
                for part in text.split("=== ").skip(1) {
                    let (name, code) = part.split_once('\n').unwrap();
                    n += 1;
                    eprintln!(". {name}");
                    match compare(&dir, code, true) {
                        Ok(None) => {}
                        Ok(Some(d)) => { bad += 1; println!("### {name}\n{code}\n{d}\n") }
                        Err(e) => { refused += 1; println!("--- {name}: refused {}\n", &e[..e.len().min(400)]) }
                    }
                }
            }
            println!("{n} programs, {bad} differ, {refused} refused");
        }
        "random" => {
            std::panic::set_hook(Box::new(|_| {}));
            let (from, count): (u64, u64) = (args[1].parse().unwrap(), args[2].parse().unwrap());
            let (mut ok, mut bad, mut errors) = (0, 0, 0);
            let mut why: HashMap<String, u32> = HashMap::new();
            for seed in from..from + count {
                let code = gen::program(seed);
                if code.len() > 60_000 { *why.entry("too long".into()).or_default() += 1; continue; }
                std::fs::write(format!("last-{from}.tanda"), &code).unwrap();
                match compare(&dir, &code, seed % 4 == 0) {
                    Ok(None) => { ok += 1;
                        if let Ok(p) = checked(&code) { let h = LocalHost::new(Allowed { root: dir.clone(), plan: true, ..Allowed::default() }).unwrap();
                            if seen(&h, &p, &FREE, None).0.starts_with("Ok((Err") { errors += 1 } } }
                    Ok(Some(d)) => { bad += 1; println!("### seed {seed}\n{}\n", &d.chars().take(1500).collect::<String>()) }
                    Err(e) => { let k: String = e.split("msg: ").nth(1).unwrap_or(&e).chars().take(70).collect(); *why.entry(k).or_default() += 1; }
                }
            }
            let mut why: Vec<_> = why.into_iter().collect();
            why.sort_by_key(|w| std::cmp::Reverse(w.1));
            println!("{count} programs from {from}: {ok} the same ({errors} end with an error), {bad} differ, {} refused", why.iter().map(|w| w.1).sum::<u32>());
            for (w, n) in why.iter().take(12) { println!("   {n} {w}"); }
        }
        "show" => println!("{}", gen::program(args[1].parse().unwrap())),
        "ir" => {
            let p = checked(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
            println!("{}", tanda_ir::print(&tanda_lower::lower(&p, &p.main).unwrap().module));
        }
        "code" => {
            let p = checked(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
            let l = tanda_lower::lower(&p, &p.main).unwrap();
            let image = tanda_x64::compile(&l.module);
            std::fs::write(&args[2], &image.code).unwrap();
            for (f, at) in l.module.funcs.iter().zip(&image.funcs) { println!("{:#x} {}", at, f.name); }
        }
        _ => panic!("cases, random, show, ir or code"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
