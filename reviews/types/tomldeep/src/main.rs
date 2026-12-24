// Texts through the public way, `Str.toml()`, on the stack that tanda-embed promises. Each case in a process of its own: review-tomldeep all
use tanda_embed::{Caller, Limits, Nothing, Program, Value, STACK};
const TEXT: &str = "fn f(s: Str) -> Str { match try { s.toml::<Json>() } { Ok(_) => \"taken\", Err(e) => e } }";
fn cases() -> Vec<(&'static str, String)> {
    let key = |n: usize| vec!["a"; n].join("."); let k = key(79);
    let nest = |open: &str, last: &str, close: &str| format!("a = {{{}{last}{}}}", open.repeat(78), close.repeat(78));
    vec![
        ("control: 79 inline tables with 79 names, as the author has it", format!("{}{k} = 1{}", format!("{k} = {{").repeat(79), "}".repeat(79))),
        ("the = on the next line", nest(&format!("{k}\n= {{"), "a = 1", "}")),
        ("a comment before the =", nest(&format!("{k} # c\n= {{"), "a = 1", "}")),
        ("the same with \\r\\n", nest(&format!("{k}\r\n= {{"), "a = 1", "}")),
        ("the = on the next line, 5 of 79", format!("a = {{{}a = 1{}}}", format!("{k}\n= {{").repeat(5), "}".repeat(5))),
        ("no = at all", nest(&format!("{k} {{"), "a = 1", "}")),
        ("a comma before the =", nest(&format!("{k}, = {{"), "a = 1", "}")),
        ("a ] before the =", nest(&format!("{k}] = {{"), "a = 1", "}")),
        ("a list in it, no =", nest(&format!("{k} [{{"), "a = 1", "}]")),
        ("not closed", format!("a = {{{}", format!("{k}\n= {{").repeat(78))),
        ("arrays of tables in each other, 79 names, and below it 250", format!("{}\n[[{k}.b]]\n{}", (1..80).map(|n| format!("[[{}]]", key(n))).collect::<Vec<_>>().join("\n"), format!("{}a = 1{}", format!("{} = {{", key(49)).repeat(5), "}".repeat(5)))),
        ("81 brackets, a mistake in the last one, then a line that is deep", format!("a = {}{{x = 1 ]{}\n= {{{}a = 1{}", "[".repeat(81), "]".repeat(80), format!("{k} = {{").repeat(78), "}".repeat(79))),
        ("10 MB of [", format!("a = {}", "[".repeat(10 << 20))),
        ("10 MB of a = {", "a = {".repeat(2 << 20)),
        ("10 MB of names in one key", format!("{}a = 1", "a.".repeat(5 << 20))),
        ("300 lines, each opens a list that is not closed", "x = [\n".repeat(300)),
        ("flat, 100,000 lines", (0..100_000).map(|i| format!("k{i}.b.c = [1.5, {{c.d = 1.5, \"e.f\" = '[{{'}}] # a.b.c = [\n")).collect()),
        ("flat, one list with 200,000 numbers", format!("a = [{}]", "1.5, ".repeat(200_000))),
        ("flat, one list with 50,000 tables over lines", format!("a = [\n{}]", "  {b.c = 1.5, d.e = [1.5]},\n".repeat(50_000))),
    ]
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "all" {
        println!("stack {STACK}");
        for (i, (name, t)) in cases().iter().enumerate() {
            let o = std::process::Command::new(&a[0]).arg(i.to_string()).output().unwrap(); let e = String::from_utf8_lossy(&o.stderr).trim().replace('\n', " | ");
            println!("{} {name} ({} bytes): {} {}", if o.status.success() { "ok     " } else { "CRASHED" }, t.len(), String::from_utf8_lossy(&o.stdout).trim(), if o.status.success() { String::new() } else { format!("{:?} {}", o.status, &e[..e.len().min(160)]) });
        }
        return;
    }
    let text = cases().swap_remove(a[1].parse().unwrap()).1;
    std::thread::Builder::new().stack_size(STACK).spawn(move || {
        let p = Program::load(TEXT).unwrap_or_else(|e| panic!("{}", e[0].render(TEXT))); let f = p.function("f", "fn(Str) -> Str").unwrap();
        let r = Caller::new(&p, Limits::default()).call(&f, [Value::str(text)], &Nothing);
        println!("{}", match r { Ok(v) => format!("{v:?}").chars().take(160).collect(), Err(e) => e.to_string() });
    }).unwrap().join().unwrap();
}
