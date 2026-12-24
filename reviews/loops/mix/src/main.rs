//! review-mix run FILE: programs with \0 between them. review-mix one FILE: the same, a process of its own for each. review-mix long: chains of 100,000 parts
use std::sync::Mutex;
use tanda_core::{Change, Diag, Error, Host, Need, Type, Value};
#[derive(Default)]
struct Mem(Mutex<Vec<String>>);
impl Host for Mem {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> { Err(Error::new("R010", format!("{name} is not there"))) }
    fn declare(&self, _: &[Need]) -> Result<(), Error> { Ok(()) }
    fn savepoint(&self) -> usize { 0 }
    fn rollback(&self, _: usize) -> Result<(), Error> { Ok(()) }
    fn commit(&self) -> Result<Vec<Change>, Error> { Ok(vec![]) }
    fn print(&self, line: &str) { self.0.lock().unwrap().push(line.into()) }
}
fn run(src: &str) -> serde_json::Value {
    let say = |e: Vec<Diag>| serde_json::json!({"refused": e.iter().map(|d| { let (l, c) = d.span.place(src); format!("{} {l}:{c} {}", d.code, d.msg) }).collect::<Vec<_>>().join("; ")});
    let ast = match tanda_syntax::parse(src) { Ok(a) => a, Err(e) => return say(e) };
    let hir = match tanda_check::check(&ast, src) { Ok(a) => a, Err(e) => return say(e) };
    let mem = Mem::default();
    let (end, steps) = tanda_vm::run_counted(&hir, &mem, &tanda_vm::Limits { seconds: 30, steps: 50_000_000, ..Default::default() });
    let end = match end { Ok(v) => { let t = format!("{v:?}"); if t.len() > 200 { format!("{}... {} bytes", t.chars().take(60).collect::<String>(), t.len()) } else { t } } Err(e) => format!("ERROR {} {}", e.code, e.msg) };
    serde_json::json!({"end": end, "steps": steps, "printed": mem.0.into_inner().unwrap()})
}
fn long(name: &str) -> String {
    let n = 100_000; let half = |p: &str| vec![p; n / 2].join(" + ");
    let sides = |p: &str, mid: &str| format!("{} + {mid} + {}", half(p), half(p));
    let around = |ty: &str, e: String| format!("let r: {ty} = 'o: loop {{\nlet x: {ty} = {e};\nprint(\"not reached\");\nbreak x;\n}};\nr");
    match name {
        "Str" => around("Str", sides("\"a\"", "({ print(\"m\"); break \"b\"; })")),
        "Int" => around("Int", sides("1", "({ print(\"m\"); break 7; })")),
        "list" => around("[Int]", sides("[1]", "({ print(\"m\"); break [7]; })")),
        "Bytes" => around("Bytes", format!("let_b + {}", sides("b", "({ break b; })")).replace("let_b", "b")).replacen("let r", "let b = \"q\".bytes();\nlet r", 1),
        "Str, label of the outer loop, inside of a try" => format!("let r: Str = 'o: loop {{\nfor i in 0..3 {{\nlet t = try {{ {} }};\nprint(\"not reached\");\n}}\nbreak \"end\";\n}};\nr", sides("\"a\"", "({ print(\"m\"); break 'o \"b\"; })")),
        "Str, += and continue" => format!("let mut s = \"s\";\nfor i in 0..3 {{\ns += {};\n}}\ns", sides("\"a\"", "({ print(\"m\"); continue; })")),
        "Str, the break last" => around("Str", format!("{} + break \"b\"", half("\"a\""))),
        "Str, the break first" => around("Str", format!("({{ break \"b\"; }}) + {}", half("\"a\""))),
        "Str, a break in every second part" => around("Str", vec!["\"a\" + ({ break \"b\"; })"; n / 2].join(" + ")),
        "Str, the break's own value is long" => format!("let r: Str = loop {{ let x: Str = \"q\" + break {}; }};\nr.len()", half("\"a\"")),
        "Str, only sometimes" => format!("let mut n = 0;\nlet r: Str = loop {{\nn += 1;\nlet x: Str = {};\nif n == 1 {{ print(str(x.len())); }}\n}};\nr", sides("\"a\"", "(if n == 2 { break \"b\"; } else { \"c\" })")),
        "f-string" => around("Str", format!("f\"{}{{({{ print(\"m\"); break \"b\"; \"\" }})}}{}\"", "{1}a".repeat(n / 2), "{2}b".repeat(n / 2))),
        _ => panic!(),
    }
}
const LONG: [&str; 12] = ["Str", "Int", "list", "Bytes", "Str, label of the outer loop, inside of a try", "Str, += and continue", "Str, the break last", "Str, the break first", "Str, a break in every second part", "Str, the break's own value is long", "Str, only sometimes", "f-string"];
fn alone(args: &[&str]) -> String {
    let o = std::process::Command::new(std::env::current_exe().unwrap()).args(args).output().unwrap();
    if o.status.success() { String::from_utf8_lossy(&o.stdout).trim().chars().take(400).collect() } else { format!("ENDED {} {}", o.status, String::from_utf8_lossy(&o.stderr).trim().replace('\n', " | ").chars().take(160).collect::<String>()) }
}
fn main() {
    let a: Vec<String> = std::env::args().collect(); let text = |f: &str| std::fs::read_to_string(f).unwrap();
    match &*a[1] {
        "run" => { let t = text(&a[2]); big(move || for p in t.split('\0') { println!("{}", run(p)); }) }
        "nth" => { let t = text(&a[2]); let n: usize = a[3].parse().unwrap(); big(move || println!("{}", run(t.split('\0').nth(n).unwrap()))) }
        "one" => for (i, p) in text(&a[2]).split('\0').enumerate() { println!("--- {}\n{}", p.trim().replace('\n', "\n    "), alone(&["nth", &a[2], &i.to_string()])); },
        "longone" => { let s = long(&a[2]); big(move || println!("{}", run(&s))) }
        _ => for n in LONG { let t = std::time::Instant::now(); println!("{n}: {} ({:.1} s)", alone(&["longone", n]), t.elapsed().as_secs_f64()); },
    }
}
/// The stack that the command gives itself
fn big(work: impl FnOnce() + Send + 'static) { std::thread::Builder::new().stack_size(256 << 20).spawn(work).unwrap().join().unwrap() }
