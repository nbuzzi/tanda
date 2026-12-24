//! Checks the programs of a file and writes one line for each: the whole tree as a hash, or all messages in their order.
use std::hash::{Hash, Hasher};
use std::io::Write;
fn number(name: &str) -> usize {
    std::env::var(name).unwrap().parse().unwrap()
}
#[test]
fn outcomes() {
    let all = std::fs::read_to_string(std::env::var("PROGRAMS").unwrap()).unwrap();
    let all: Vec<&str> = all.split('\0').collect();
    let (to, seconds, start) = (std::env::var("OUTCOMES").unwrap(), number("SECONDS_"), std::time::Instant::now());
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|scope| {
        for part in 0..2 {
            let (all, to) = (&all, &to);
            scope.spawn(move || {
                let mut out = std::io::BufWriter::new(std::fs::File::create(format!("{to}.{part}")).unwrap());
                for source in all.iter().skip(part).step_by(2) {
                    if start.elapsed().as_secs() as usize > seconds {
                        break;
                    }
                    let line = std::panic::catch_unwind(|| {
                        let Ok(parsed) = tanda_syntax::parse(source) else { return "PARSE".to_string() };
                        match tanda_check::check(&parsed, source) {
                            Ok(p) => {
                                let mut h = std::collections::hash_map::DefaultHasher::new();
                                format!("{p:?}").hash(&mut h);
                                format!("OK\t{:x}\t{}", h.finish(), p.main.result)
                            }
                            Err(d) => format!("NO\t{d:?}"),
                        }
                    });
                    writeln!(out, "{}", line.unwrap_or_else(|_| "PANIC".into()).replace('\n', " / ")).unwrap();
                }
            });
        }
    });
}
#[test]
fn growth() {
    let (kind, n) = (number("KIND"), number("N"));
    let chain = |first: &str, last: &str| {
        let lets: String = (0..n).map(|k| format!("let a{} = a{k} + a{k};", k + 1)).collect();
        format!("for i in [] {{ let a0 = {first}; {lets} {last} }}")
    };
    let (name, source) = match kind {
        0 => ("never known, let c = a.x + b.y", format!("let f = |a, b| {{ {} 1 }};", "let c = a.x + b.y;".repeat(n))),
        1 => ("open to the end, let v: Json = i * i", format!("for i in [] {{ {} }}", "let v: Json = i * i;".repeat(n))),
        2 => ("known at the end by a pattern", format!("for i in [] {{ {} match i % 3 {{ 0 => {{}}, _ => {{}} }} }}", "let v = i * i;".repeat(n))),
        3 => ("a chain, known at its end", chain("i + 1", &format!("match a{n} {{ 0 => {{}}, _ => {{}} }}"))),
        4 => ("a chain, known at its beginning", chain("i + 1", "let z: Int = i;")),
        5 => ("n open types that become one", {
            let names: String = (0..n).map(|k| format!("let mut l{k} = []; for j in l{k} {{ let w = j * j; }} ")).collect();
            let one: String = (1..n).map(|k| format!("l{k} = l{};", k - 1)).collect();
            format!("{names}{one} l0.push(1);")
        }),
        6 => ("defaults that wait, \"1\".json()", "let r = \"1\".json(); let q = [r, r]; let s = r + 1;".repeat(n)),
        _ => ("lambdas in a lambda", format!("let f = |a| {{ {} a }}; f(1);", "let g = |b| b + a; let h = g(a);".repeat(n))),
    };
    let parsed = tanda_syntax::parse(&source).unwrap();
    let start = std::time::Instant::now();
    let good = tanda_check::check(&parsed, &source).is_ok();
    let time = start.elapsed().as_secs_f64();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak = status.lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() / 1024;
    println!("TIME {name:38} {n:6} {time:9.3} s {peak:5} MB accepted {good}");
}
