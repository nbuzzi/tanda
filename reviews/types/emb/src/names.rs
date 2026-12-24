//! names: values of other programs, with the same names and other contents. drops: deep values that go away in every place.
use std::sync::Arc;
use std::thread::Builder;
use tanda_embed::{Caller, Limits, Nothing, Program, Value};

fn load(s: &str) -> Program { Program::load(s).unwrap_or_else(|e| panic!("{}", e[0].render(s))) }
fn call(p: &Program, f: &str, sig: &str, args: Vec<Value>) -> Result<Value, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Caller::new(p, Limits::default()).call(&p.function(f, sig).unwrap(), args, &Nothing).map_err(|e| e.to_string()))).unwrap_or_else(|_| Err("PANIC".into()))
}

pub fn names() {
    // type, its declarations, expressions that make values of it, and what `show` does with x. A value is good for another program when it is told so in `good`.
    let forms: [(&str, &[&str], &str, &[&str]); 5] = [
        ("P", &["struct P { a: Int, b: Int }", "struct P { b: Int, a: Int }", "struct P { a: Int }", "struct P { a: Str, b: Int }", "struct P { a: Int, b: Int, c: Int }", "struct P { a: Int, c: Int }", "struct P { a: Float, b: Int }", "struct P { a: Option<Int>, b: Int }", "enum P { A(Int, Int) }"],
            "x", &["P { a: 1, b: 2 }", "P { b: 1, a: 2 }", "P { a: 1 }", "P { a: \"t\", b: 2 }", "P { a: 1, b: 2, c: 3 }", "P { a: 1, c: 2 }", "P { a: 1.5, b: 2 }", "P { a: Some(1), b: 2 }", "P::A(1, 2)"]),
        ("E", &["enum E { A(Int), B }", "enum E { B, A(Int) }", "enum E { A(Str), B }", "enum E { A(Int) }", "enum E { A(Int), C }", "enum E { A(Int, Int), B }", "enum E { A(Int), B, C(Str) }", "struct E { a: Int }"],
            "x", &["E::A(1)", "E::A(1)", "E::A(\"t\")", "E::A(1)", "E::A(1)", "E::A(1, 2)", "E::A(1)", "E { a: 1 }"]),
        // The enum looks the same everywhere, and what is in it does not.
        ("E", &["struct P { a: Int, b: Int }\nenum E { A(P), B }", "struct P { b: Int, a: Int }\nenum E { A(P), B }", "struct P { a: Str, b: Int }\nenum E { A(P), B }", "enum P { X, Y }\nenum E { A(P), B }", "enum P { Y, X }\nenum E { A(P), B }"],
            "x", &["E::A(P { a: 1, b: 2 })", "E::A(P { b: 1, a: 2 })", "E::A(P { a: \"t\", b: 1 })", "E::A(P::X)", "E::A(P::Y)"]),
        // Only the last of 3000 is wrong.
        ("N", &["struct N { v: Int, next: Option<N> }", "struct N { v: Str, next: Option<N> }", "struct N { next: Option<N>, v: Int }", "struct M { v: Int }\nstruct N { v: Int, next: Option<N>, m: M }"],
            "x", &["{ let mut a = N { v: 1, next: None }; for i in 0..3000 { a = N { v: i, next: Some(a) }; } a }", "{ let mut a = N { v: \"s\", next: None }; for i in 0..3000 { a = N { v: \"t\", next: Some(a) }; } a }", "{ let mut a = N { v: 1, next: None }; for i in 0..3000 { a = N { v: i, next: Some(a) }; } a }", "{ let mut a = N { v: 1, next: None, m: M { v: 1 } }; for i in 0..3000 { a = N { v: i, next: Some(a), m: M { v: 1 } }; } a }"]),
        ("T", &["enum T { Leaf(Int), Node(T, T) }", "enum T { Leaf(Str), Node(T, T) }", "enum T { Node(T, T), Leaf(Int) }", "struct L { a: Int }\nenum T { Leaf(L), Node(T, T) }"],
            "x", &["T::Node(T::Leaf(1), T::Leaf(2))", "T::Node(T::Leaf(\"a\"), T::Leaf(\"b\"))", "T::Node(T::Leaf(1), T::Leaf(2))", "T::Node(T::Leaf(L { a: 1 }), T::Leaf(L { a: 2 }))"]),
    ];
    let wraps: [(&str, &str); 7] = [("@", "#"), ("[@]", "[#, #]"), ("Option<@>", "Some(#)"), ("{Str: @}", "{\"k\": #}"), ("(Int, @)", "(1, #)"), ("{r: @}", "{r: #}"), ("[[Option<@>]]", "[[None, Some(#)]]")];
    let (mut tried, mut refused, mut wrong) = (0, 0, 0);
    for (ty, decls, _, makes) in forms { for (wt, wv) in wraps {
        let ty = wt.replace('@', ty);
        let all: Vec<Program> = decls.iter().zip(makes).map(|(d, m)| load(&format!("{d}\nfn make() -> {ty} {{ let v = {m}; {} }}\nfn show(x: {ty}) -> Str {{ f\"{{x}}\" }}\nfn back(x: {ty}) -> {ty} {{ x }}\nfn same(x: {ty}, y: {ty}) -> Bool {{ x == y }}", wv.replace('#', "v")))).collect();
        for (i, from) in all.iter().enumerate() {
            let v = call(from, "make", &format!("fn() -> {ty}"), vec![]).unwrap();
            let text = call(from, "show", &format!("fn({ty}) -> Str"), vec![v.clone()]);
            for (k, to) in all.iter().enumerate() {
                tried += 1;
                let got = call(to, "show", &format!("fn({ty}) -> Str"), vec![v.clone()]);
                let back = call(to, "back", &format!("fn({ty}) -> {ty}"), vec![v.clone()]);
                let own = call(to, "make", &format!("fn() -> {ty}"), vec![]).unwrap();
                let same = call(to, "same", &format!("fn({ty}, {ty}) -> Bool"), vec![v.clone(), own]);
                let ok = if i == k { got == text && back.as_ref() == Ok(&v) && same == Ok(Value::Bool(true)) } else { refused += 1; [&got, &back, &same].iter().all(|r| matches!(r, Err(e) if e.starts_with("R004"))) };
                if !ok { wrong += 1; if wrong < 12 { println!("WRONG {ty}: {:?} made for {:?} goes into {:?}: show {:?}, back {:?}, same {same:?}", makes[i], decls[i], decls[k], got.map(|x| format!("{x:?}").chars().take(200).collect::<String>()), back.is_ok()); } }
            }
            // Two loads of the same text are as good as one.
            let twin = load(&format!("{}\nfn show(x: {ty}) -> Str {{ f\"{{x}}\" }}", decls[i])); tried += 1;
            if call(&twin, "show", &format!("fn({ty}) -> Str"), vec![v]) != text { wrong += 1; println!("WRONG twin of {:?}", decls[i]); }
        }
    } }
    // Two structs of one program with the same fields, and one of another program with a name that is not here
    let p = load("struct P { a: Int }\nstruct Q { a: Int }\nfn p(x: P) -> Int { x.a }\nfn q(x: Q) -> Int { x.a }"); let o = load("struct Z { a: Int }\nfn z(x: Z) -> Int { x.a }");
    let v = p.record("P", [("a", Value::Int(1))]).unwrap(); let z = o.record("Z", [("a", Value::Int(1))]).unwrap();
    println!("a P where a Q is wanted: {:?}; a Z of another program: {:?}", call(&p, "q", "fn(Q) -> Int", vec![v]), call(&p, "q", "fn(Q) -> Int", vec![z]));
    println!("RESULT names: {tried} values into programs, {refused} have to be refused, WRONG {wrong}");
}

const CHAIN: &str = "struct N { v: Int, next: Option<N> }\nenum T { Leaf, Node(T, T) }\nstruct D { d: {Str: D}, l: [D], r: Result<Int, D> }
fn chain(n: Int) -> N { let mut a = N { v: 0, next: None }; for i in 0..n { a = N { v: i, next: Some(a) }; } a }
fn left(n: Int) -> T { let mut a = T::Leaf; for i in 0..n { a = if i % 2 == 0 { T::Node(a, T::Leaf) } else { T::Node(T::Leaf, a) }; } a }
fn shared(n: Int) -> T { let mut a = T::Leaf; for i in 0..n { a = T::Node(a, a); } a }
fn mixed(n: Int) -> D { let mut a = D { d: {:}, l: [], r: Ok(1) }; for i in 0..n { a = if i % 3 == 0 { D { d: {\"k\": a}, l: [], r: Ok(1) } } else if i % 3 == 1 { D { d: {:}, l: [a], r: Ok(1) } } else { D { d: {:}, l: [], r: Err(a) } }; } a }
fn fails(n: Int) -> Int { let a = chain(n); let b = left(n); let c = [mixed(n)]; [1][n] }
fn pars(n: Int) -> Int { [1, 2, 3, 4].par_map(|i| { let a = chain(n); let b = left(n); if i == 3 { [1][n] } else { a.v } }).len() }
fn caught(n: Int) -> Int { let mut k = 0; for i in 0..3 { let r = try { let a = mixed(n); let f = |x: Int| if a.l.len() == 9 { x } else { 1 }; f(1) + [1][n] }; if r.is_err() { k += 1; } } k }
fn fns(n: Int) -> Int { let mut f = |x: Int| x; for i in 0..n { let g = f; f = |x| if x < 0 { g(x) } else { x }; } f(3) }";
const MAKERS: [(&str, &str); 4] = [("chain", "fn(Int) -> N"), ("left", "fn(Int) -> T"), ("shared", "fn(Int) -> T"), ("mixed", "fn(Int) -> D")];

/// `cargo run drops`: each case is a process of its own, because a stack that is too small ends it.
pub fn drops() {
    let me = std::env::current_exe().unwrap();
    for case in ["small", "both", "error", "mapped", "end", "local", "local2"] {
        let o = std::process::Command::new(&me).args(["drop", case]).output().unwrap();
        println!("RESULT drop {case}: {} {}{}", o.status, String::from_utf8_lossy(&o.stdout).trim().replace('\n', " | "), String::from_utf8_lossy(&o.stderr).trim().replace('\n', " | ").chars().take(300).collect::<String>());
    }
}
struct Holder(std::cell::RefCell<Vec<Value>>);
thread_local!(static HELD: Holder = const { Holder(std::cell::RefCell::new(vec![])) });

pub fn drop_case(case: &str) {
    let p = load(CHAIN); let n = 300_000;
    let make = |f: &str, sig: &str| call(&p, f, sig, vec![Value::Int(if f == "shared" { 200_000 } else { n })]).unwrap();
    let small = |work: Box<dyn FnOnce() + Send>| Builder::new().stack_size(64 << 10).spawn(work).unwrap().join().unwrap();
    match case {
        // Made here, let go on a thread with 64 KB
        "small" => for (f, sig) in MAKERS { let v = make(f, sig); small(Box::new(move || drop(v))); print!("{f} "); let v = make(f, sig); small(Box::new(move || drop(vec![Value::some(v.clone()), Value::list(vec![v])]))); },
        // Two threads let go of the same parts at the same moment
        "both" => for (f, sig) in MAKERS { for _ in 0..8 { let v = make(f, sig); let w = v.clone(); let gate = Arc::new(std::sync::Barrier::new(2)); let g = gate.clone();
            let t = Builder::new().stack_size(64 << 10).spawn(move || { g.wait(); drop(v) }).unwrap(); let u = Builder::new().stack_size(64 << 10).spawn(move || { gate.wait(); drop(w) }).unwrap(); t.join().unwrap(); u.join().unwrap(); } print!("{f} "); },
        "error" | "mapped" => { let q = p.clone(); let which = case == "error"; let out = Builder::new().stack_size(tanda_embed::STACK).spawn(move || if which { ["fails", "caught", "fns"].map(|f| format!("{f} {:?}", call(&q, f, "fn(Int) -> Int", vec![Value::Int(300_000)]))).join(", ") } else { format!("{:?}", call(&q, "pars", "fn(Int) -> Int", vec![Value::Int(300_000)])) }).unwrap().join().unwrap(); print!("{out}") }
        // What a thread keeps for itself goes when it ends. `end`: it used nothing deep before that. `local`: it did.
        "end" | "local" | "local2" => for (f, sig) in MAKERS { let v = make(f, sig); let w = (case != "end").then(|| make(f, sig));
            Builder::new().stack_size(if case == "local2" { 2 << 20 } else { 64 << 10 }).spawn(move || { HELD.with(|h| h.0.borrow_mut().push(v)); if let Some(w) = w { drop(w) } }).unwrap().join().unwrap(); println!("{f} "); },
        _ => {}
    }
    println!("done");
}
