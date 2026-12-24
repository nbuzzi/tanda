//! From Rust: data that is too deep, and texts that are cut into more items than the small `Limits::items` of a server. Many times with one Caller, in a thread with the stack that is promised.
use std::sync::Arc;
use tanda_embed::{Caller, Error, Limits, Nothing, Program, Value};
fn nest(levels: usize) -> Value { (0..levels).fold(Value::Int(1), |inside, _| Value::list(vec![inside])) }
fn load(source: &str) -> Program { Program::load(source).unwrap_or_else(|e| panic!("{}", e[0].render(source))) }
fn told(r: Result<Value, Error>) -> String { match r { Ok(Value::Str(s)) => s.to_string(), Ok(Value::Int(n)) => n.to_string(), Ok(_) => "a value".into(), Err(e) => format!("THE CALL ENDS {} {}", e.code, e.msg) } }
fn deep() {
    let program = load("struct S { j: Json }
fn id(j: Json) -> Json { j }
fn wrap(j: Json) -> Json { [j] }
fn caught(j: Json) -> Str { let mut k: Json = {a: 1}; let r = try { k[\"a\"] = j; }; match r { Ok(_) => \"fits\", Err(e) => k.to_json() + e } }
fn field(s: S) -> Json { s }
fn list(l: [Json]) -> Json { l }
fn steps(j: Json) -> Int { let r = try { let k: Json = [j]; loop { } }; 1 }");
    let mut caller = Caller::new(&program, Limits { steps: 100_000, ..Limits::default() });
    let f = |name: &str, sig: &str| program.function(name, sig).unwrap();
    let (id, wrap, caught, field, list, steps) = (f("id", "fn(Json) -> Json"), f("wrap", "fn(Json) -> Json"), f("caught", "fn(Json) -> Str"), f("field", "fn(S) -> Json"), f("list", "fn([Json]) -> Json"), f("steps", "fn(Json) -> Int"));
    let mut seen = std::collections::BTreeMap::new();
    for round in 0..300 {
        for n in [255usize, 256, 257, 5000] {
            let mut say = |what: &str, r: Result<Value, Error>| {
                let text = told(r);
                let old = seen.entry((what.to_string(), n)).or_insert(text.clone());
                assert_eq!(*old, text, "{what} {n} in round {round}");
            };
            say("id", caller.call(&id, [nest(n)], &Nothing));
            say("wrap", caller.call(&wrap, [nest(n)], &Nothing));
            say("caught", caller.call(&caught, [nest(n)], &Nothing));
            say("list", caller.call(&list, [Value::List(Arc::new(vec![nest(1), nest(n)]))], &Nothing));
            match program.record("S", [("j", nest(n))]) { Ok(s) => say("field", caller.call(&field, [s], &Nothing)), Err(e) => say("field", Err(e)) }
            say("steps", caller.call(&steps, [nest(n)], &Nothing));
        }
    }
    for ((what, n), text) in seen { println!("{what:7} {n:5} {}", text.chars().take(150).collect::<String>()); }
}
const ITEMS: usize = 1000;
fn small(source: &str, sig: &str) -> (Program, tanda_embed::Function, Caller) {
    let program = load(source);
    let f = program.function("f", sig).unwrap();
    let caller = Caller::new(&program, Limits { items: ITEMS, ..Limits::default() });
    (program, f, caller)
}
fn cut() -> usize {
    let ones = |n: usize| format!("[{}1]", "1,".repeat(n - 1));
    let names = |n: usize| (0..n).map(|i| format!("\"k{i}\": 1")).collect::<Vec<_>>().join(",");
    // The type of `xs`, what cuts, and the text for n items
    type Text<'a> = Box<dyn Fn(usize) -> String + 'a>;
    let cuts: Vec<(&str, &str, Text)> = vec![
        ("[Str]", "t.lines()", Box::new(|n| "\n".repeat(n))), ("[Str]", "t.words()", Box::new(|n| "a ".repeat(n))), ("[Str]", "t.chars()", Box::new(|n| "é".repeat(n))),
        ("[Str]", "t.split(\",\")", Box::new(|n| ",".repeat(n - 1))), ("[Str]", "t.find_all(\"a\")", Box::new(|n| "ab".repeat(n))), ("[Str]", "t.find_all(\"a*\")", Box::new(|n| "b".repeat(n - 1))),
        ("[Int]", "t.jsonl()", Box::new(|n| "1\n".repeat(n))), ("[{Str: Str}]", "t.csv()", Box::new(|n| "a\n".to_string() + &"1\n".repeat(n))), ("[C]", "t.csv()", Box::new(|n| "a\n".to_string() + &"1\n".repeat(n))),
        ("[Int]", "t.json()", Box::new(ones)), ("{Str: Int}", "t.json()", Box::new(move |n| format!("{{{}}}", names(n)))), ("[Int]", "t.json::<Json>().list().map(|x| x.int())", Box::new(ones)),
        ("[Int]", "t.json::<{Str: [Int]}>()[\"a\"]", Box::new(move |n| format!("{{\"a\":{}}}", ones(n)))), ("[Int]", "t.json::<Json>().a.list().map(|x| x.int())", Box::new(move |n| format!("{{\"a\":{}}}", ones(n)))),
        ("[Int]", "t.yaml()", Box::new(ones)), ("{Str: Int}", "t.yaml()", Box::new(move |n| format!("{{{}}}", names(n)))), ("[Int]", "t.toml::<{Str: [Int]}>()[\"a\"]", Box::new(move |n| format!("a = {}", ones(n)))),
        ("{Str: Int}", "t.toml()", Box::new(|n| (0..n).map(|i| format!("k{i} = 1\n")).collect())), ("[Int]", "t.bytes().list()", Box::new(|n| "a".repeat(n))),
    ];
    let mut wrong = 0;
    for (ty, call, text) in &cuts {
        let empty = if ty.starts_with('{') { "{:}" } else { "[]" };
        let (_p, f, mut caller) = small(&format!("struct C {{ a: Int }}\nfn f(t: Str) -> Str {{ let mut xs: {ty} = {empty}; let r = try {{ xs = {call}; }}; match r {{ Ok(_) => str(xs.len()), Err(e) => f\"caught, left {{xs.len()}}: {{e}}\" }} }}"), "fn(Str) -> Str");
        let mut ask = |n: usize| told(caller.call(&f, [Value::str(text(n))], &Nothing));
        let got = [ask(ITEMS - 1), ask(ITEMS), ask(ITEMS + 1), ask(3)];
        let good = got[0] == "999" && got[1] == "1000" && got[2].starts_with("caught, left 0: ") && got[3] == "3";
        wrong += usize::from(!good);
        println!("{} {ty:13} {call:45} N-1: {} | N: {} | N+1: {} | then 3: {}", if good { "right" } else { "WRONG" }, got[0], got[1], got[2], got[3]);
    }
    for (what, body) in [("push", "let mut xs = []; for i in 0..n { xs.push(i); }"), ("insert", "let mut xs = []; for i in 0..n { xs.insert(0, i); }"), ("extend", "let mut xs = []; for i in 0..n { xs.extend([i]); }"), ("+", "let mut xs = [0]; for i in 1..n { let ys = xs + [i]; xs = ys; }"), ("+=", "let mut xs = [0]; for i in 1..n { xs += [i]; }"),
        ("a range", "let xs = (0..n).map(|x| x);"), ("flatten", "let xs = [(0..n - 1).map(|x| x), [1]].flatten();"), ("flat_map", "let xs = (0..2).flat_map(|x| (0..if x == 0 { n - 500 } else { 500 }).map(|y| y));"), ("a map", "let mut m = {0: 0}; for i in 0..n { m[i] = i; }"), ("lines + lines", "let t = \"\\n\".repeat(n - 1); let xs = t.lines() + [\"a\"];")] {
        let (_p, f, mut caller) = small(&format!("fn f(n: Int) -> Int {{ let r = try {{ {body} }}; if r.is_ok() {{ 1 }} else {{ 2 }} }}"), "fn(Int) -> Int");
        let (fits, over) = (told(caller.call(&f, [Value::Int(1000)], &Nothing)), told(caller.call(&f, [Value::Int(1001)], &Nothing)));
        let good = fits == "1" && over.starts_with("THE CALL ENDS R009");
        wrong += usize::from(!good);
        println!("{} stays R009: {what:15} N: {fits} | N+1: {over}", if good { "right" } else { "WRONG" });
    }
    wrong
}
fn main() {
    let wrong = std::thread::Builder::new().stack_size(tanda_embed::STACK + (256 << 10)).spawn(|| { deep(); cut() }).unwrap().join().unwrap();
    println!("wrong with small limits: {wrong}");
    if let Ok(text) = std::fs::read_to_string("/proc/self/status") { println!("{}", text.lines().find(|l| l.starts_with("VmHWM")).unwrap_or("")); }
}
