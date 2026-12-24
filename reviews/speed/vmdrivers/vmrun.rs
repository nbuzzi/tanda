//! vmrun OUT SEED < programs     runs each program (separated by a line "=====") with several limits; one line for each into OUT
//! vmrun show SEED N < programs  everything about program N
use std::fmt::Write as _;
use std::io::{Read, Write as _};
use std::sync::Mutex;
use tanda_core::{hir, Change, Error, Host, Need, Type, Value};

#[derive(Default)]
struct Memory {
    printed: Mutex<Vec<String>>,
    writes: Mutex<Vec<String>>,
}
impl Host for Memory {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        match name {
            "write" => {
                self.writes.lock().unwrap().push(tanda_std::text(&args[0]));
                Ok(Value::Unit)
            }
            _ => Err(Error::new("R010", format!("{name} is not there"))),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        self.writes.lock().unwrap().len()
    }
    fn rollback(&self, n: usize) -> Result<(), Error> {
        self.writes.lock().unwrap().truncate(n);
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        self.printed.lock().unwrap().push(line.into());
    }
}
fn compile(text: &str) -> Result<hir::Program, String> {
    let tree = tanda_syntax::parse(text).map_err(|e| format!("{e:?}"))?;
    tanda_check::check(&tree, text).map_err(|e| format!("{e:?}"))
}
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}
/// Floats bit for bit
fn bits(v: &Value, out: &mut String) {
    match v {
        Value::Float(x) => drop(write!(out, "{:016x},", x.to_bits())),
        Value::List(l) => { out.push('['); l.iter().for_each(|v| bits(v, out)); out.push(']') }
        Value::Tuple(l) => { out.push('('); l.iter().for_each(|v| bits(v, out)); out.push(')') }
        Value::Record(r) => { out.push('{'); r.fields.iter().for_each(|v| bits(v, out)); out.push('}') }
        Value::Map(m) => m.iter().for_each(|(k, v)| { let _ = write!(out, "{:?}:", k.0); bits(v, out) }),
        Value::Some(v) | Value::Ok(v) | Value::Err(v) => { out.push('S'); bits(v, out) }
        other => drop(write!(out, "{other:?},")),
    }
}
fn once(p: &hir::Program, limits: &tanda_vm::Limits) -> (String, u64, bool) {
    let host = Memory::default();
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tanda_vm::run_counted(p, &host, limits)));
    let mut s = String::new();
    let (mut steps, mut good) = (0, false);
    match out {
        Err(_) => s.push_str("PANIC"),
        Ok((end, n)) => {
            steps = n;
            match end {
                Ok(v) => { good = true; s.push_str("ok "); bits(&v, &mut s) }
                Err(e) => drop(write!(s, "error {} {} {:?}", e.code, e.msg, e.span)),
            }
            let _ = write!(s, " steps {n}");
        }
    }
    let _ = write!(s, "\nprinted {:?}\nwrote {:?}", host.printed.lock().unwrap(), host.writes.lock().unwrap());
    (s, steps, good)
}
fn main() {
    std::thread::Builder::new().stack_size(512 << 20).spawn(work).unwrap().join().unwrap();
}
fn work() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let show = (a[0] == "show").then(|| a[2].parse::<usize>().unwrap());
    let seed: u64 = a[1].parse().unwrap();
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    let text = text.replace("\r\n", "\n");
    let mut out = if show.is_none() { Some(std::io::BufWriter::new(std::fs::File::create(&a[0]).unwrap())) } else { None };
    let (mut refused, mut good, mut all, mut runs, mut most) = (0, 0, 0, 0, 0u64);
    for (i, src) in text.split("=====\n").filter(|t| !t.is_empty()).enumerate() {
        if show.is_some_and(|n| n != i) { continue; }
        all += 1;
        let p = match compile(src) {
            Ok(p) => p,
            Err(e) => {
                refused += 1;
                if refused < 4 || show.is_some() { println!("REFUSED {i} {}", &e[..e.len().min(400)]); }
                if let Some(o) = &mut out { let _ = writeln!(o, "{i} refused"); }
                continue;
            }
        };
        let free = tanda_vm::Limits { steps: 300_000, items: 3000, bytes: 60_000, depth: 40, ..Default::default() };
        let (first, steps, fine) = once(&p, &free);
        good += u64::from(fine);
        most = most.max(steps);
        let mut told = vec![(format!("steps {}", free.steps), first)];
        let mut r = seed ^ (i as u64).wrapping_mul(0x9e3779b97f4a7c15);
        let mut random = |n: u64| { r ^= r << 13; r ^= r >> 7; r ^= r << 17; (r >> 9) % n.max(1) };
        for k in 0..4 {
            let few = match k { 0 => steps, 1 => steps.saturating_sub(1), _ => random(steps) };
            told.push((format!("steps {few}"), once(&p, &tanda_vm::Limits { steps: few, ..free.clone() }).0));
        }
        // Without a limit of steps `par_map` uses threads
        if steps < free.steps {
            told.push(("no limit".into(), once(&p, &tanda_vm::Limits { steps: u64::MAX, ..free.clone() }).0));
        }
        let depth = 1 + random(4) as usize;
        told.push((format!("depth {depth}"), once(&p, &tanda_vm::Limits { depth, ..free.clone() }).0));
        let bytes = 2 + random(40) as usize;
        told.push((format!("bytes {bytes}"), once(&p, &tanda_vm::Limits { bytes, ..free.clone() }).0));
        let items = 1 + random(5) as usize;
        told.push((format!("items {items}"), once(&p, &tanda_vm::Limits { items, ..free.clone() }).0));
        runs += told.len();
        if show.is_some() {
            println!("{src}");
            told.iter().for_each(|(l, t)| println!("## {l}\n{t}"));
        }
        if let Some(o) = &mut out {
            let _ = write!(o, "{i}");
            told.iter().for_each(|(_, t)| { let _ = write!(o, " {:016x}", fnv(t)); });
            let _ = writeln!(o);
        }
    }
    println!("programs {all} refused {refused} with a value {good} runs {runs} most steps {most}");
}
