//! Checks (and runs) the programs of a file, and writes one line for each: the whole tree as a hash, and the value or the messages.
mod both_common;
use std::hash::{Hash, Hasher};
use std::io::Write;
#[test]
fn outcomes() {
    let all = std::fs::read_to_string(std::env::var("PROGRAMS").unwrap()).unwrap();
    let mut out = std::io::BufWriter::new(std::fs::File::create(std::env::var("OUTCOMES").unwrap()).unwrap());
    let start = std::time::Instant::now();
    std::panic::set_hook(Box::new(|_| {}));
    for source in all.split('\0') {
        if start.elapsed().as_secs() > 210 {
            break;
        }
        let line = std::panic::catch_unwind(|| {
            let Ok(parsed) = tanda_syntax::parse(source) else { return "PARSE".to_string() };
            match tanda_check::check(&parsed, source) {
                Ok(p) => {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    format!("{p:?}").hash(&mut h);
                    format!("OK\t{:x}\t{}\t{:?}", h.finish(), p.main.result, tanda_vm::run(&p, &both_common::Outside, &tanda_vm::Limits { seconds: 1, steps: 200_000, ..Default::default() }))
                }
                Err(d) => format!("NO\t{}", d.iter().map(|d| format!("{} {:?} {} {:?}", d.code, d.span, d.msg, d.fix)).collect::<Vec<_>>().join(" ;; ")),
            }
        })
        .unwrap_or_else(|_| "PANIC".into());
        writeln!(out, "{}", line.replace('\n', " / ")).unwrap();
    }
}

/// How the time grows with the number of results that stay open.
#[test]
fn growth() {
    type Make = fn(usize) -> String;
    let kinds: [(&str, Make); 5] = [
        ("never known, let c = a.x + b.y", |n| format!("let f = |a, b| {{ {} 1 }};", "let c = a.x + b.y;".repeat(n))),
        ("open to the end, let v: Json = i * i", |n| format!("for i in [] {{ {} }}", "let v: Json = i * i;".repeat(n))),
        ("open to the end, let v: Float = i * i", |n| format!("for i in [] {{ {} }}", "let v: Float = i * i;".repeat(n))),
        ("known at the end by a pattern", |n| format!("for i in [] {{ {} match i % 3 {{ 0 => {{}}, _ => {{}} }} }}", "let v = i * i;".repeat(n))),
        ("a chain, known at its end", |n| {
            let lets: String = (0..n).map(|k| format!("let a{} = a{k} + a{k};", k + 1)).collect();
            format!("for i in [] {{ let a0 = i + 1; {lets} match a{n} {{ 0 => {{}}, _ => {{}} }} }}")
        }),
    ];
    for (name, make) in kinds {
        for n in [500, 1000, 2000, 4000] {
            let source = make(n);
            let parsed = tanda_syntax::parse(&source).unwrap();
            let mut times: Vec<f64> = (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let _ = tanda_check::check(&parsed, &source);
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!("TIME {name:42} {n:5} {:9.1} ms", times[0]);
        }
    }
}
