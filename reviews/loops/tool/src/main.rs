#![allow(dead_code)]
// The same file twice, so that its tokens can be seen: `tokens(src)` of the old and of the new one.
extern crate new_core as tanda_core;
pub(crate) const MAX_ERRORS: usize = 10;
#[path = "../../../crates/syntax/src/lexer.rs"]
mod new_lexer;
#[path = "../../old/crates/syntax/src/lexer.rs"]
mod old_lexer;

use std::collections::BTreeMap;
use std::time::Instant;

macro_rules! tokens {
    ($name:ident, $lexer:ident) => {
        fn $name(src: &str) -> String {
            let l = $lexer::lex(src, 0);
            let toks: Vec<String> = l.tokens.iter().map(|t| format!("{:?}@{}-{}{}", t.tok, t.span.start, t.span.end, t.nl)).collect();
            format!("{} {:?} {:?}", toks.join(" "), l.texts, l.errors)
        }
    };
}
tokens!(old_tokens, old_lexer);
tokens!(new_tokens, new_lexer);

macro_rules! side {
    ($m:ident, $core:ident, $syn:ident, $chk:ident, $vm:ident) => {
        mod $m {
            use std::sync::Mutex;
            use $core::{Change, Error, Host, Need, Type, Value};
            #[derive(Default)]
            pub struct Mem(pub Mutex<Vec<String>>);
            impl Host for Mem {
                fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
                    match name {
                        "read" => Ok(Value::str("a,b\n1,2\n")),
                        "write" => Ok(Value::Unit),
                        _ => Err(Error::new("R010", format!("{name} is not there"))),
                    }
                }
                fn declare(&self, _: &[Need]) -> Result<(), Error> { Ok(()) }
                fn savepoint(&self) -> usize { 0 }
                fn rollback(&self, _: usize) -> Result<(), Error> { Ok(()) }
                fn commit(&self) -> Result<Vec<Change>, Error> { Ok(vec![]) }
                fn print(&self, line: &str) { self.0.lock().unwrap().push(line.into()) }
            }
            fn plain(s: String) -> String {
                s.replace("defaults: [], ", "").replace("Break(None, None)", "Break").replace("Continue(None)", "Continue")
                    .replace("Break(0)", "Break").replace("Continue(0)", "Continue")
            }
            pub fn parse(src: &str) -> Result<String, String> {
                $syn::parse(src).map(|p| plain(format!("{p:?}"))).map_err(|e| e.iter().map(|d| format!("{} {}-{} {}", d.code, d.span.start, d.span.end, d.msg)).collect::<Vec<_>>().join("; "))
            }
            pub struct Ran { pub hir: String, pub end: String, pub steps: u64, pub printed: Vec<String> }
            pub fn run(src: &str, steps: u64) -> Result<Ran, String> {
                let say = |e: Vec<$core::Diag>| e.iter().map(|d| format!("{} {}-{} {}", d.code, d.span.start, d.span.end, d.msg)).collect::<Vec<_>>().join("; ");
                let ast = $syn::parse(src).map_err(say)?;
                let hir = $chk::check(&ast, src).map_err(say)?;
                let mem = Mem::default();
                let limits = $vm::Limits { seconds: 20, steps, ..Default::default() };
                let (end, steps) = $vm::run_counted(&hir, &mem, &limits);
                let end = match end { Ok(v) => format!("{v:?}"), Err(e) => format!("ERROR {} {:?} {}", e.code, e.span, e.msg) };
                Ok(Ran { hir: plain(format!("{hir:?}")), end, steps, printed: mem.0.into_inner().unwrap() })
            }
        }
    };
}
side!(old, old_core, old_syntax, old_check, old_vm);
side!(new, new_core, new_syntax, new_check, new_vm);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 11) as usize % n }
    fn pick<'a, T: ?Sized>(&mut self, xs: &[&'a T]) -> &'a T { xs[self.below(xs.len())] }
}

fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(items) = std::fs::read_dir(dir) else { return };
    for item in items.flatten() {
        let p = item.path();
        let n = item.file_name().to_string_lossy().into_owned();
        if ["target", "node_modules", ".git", "review", "dist"].contains(&&*n) { continue }
        if p.is_dir() { walk(&p, out) } else { out.push(p) }
    }
}

/// Text literals of a Rust file, and the raw ones
fn literals(s: &str, out: &mut Vec<String>) {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '/' && b.get(i + 1) == Some(&'/') { while i < b.len() && b[i] != '\n' { i += 1 } continue }
        if b[i] == '\'' && b.get(i + 2) == Some(&'\'') { i += 3; continue }
        if b[i] == '\'' && b.get(i + 1) == Some(&'\\') { i += 4; continue }
        if b[i] == 'r' && matches!(b.get(i + 1), Some('"' | '#')) {
            let mut j = i + 1; let mut h = 0;
            while b.get(j) == Some(&'#') { h += 1; j += 1 }
            if b.get(j) == Some(&'"') {
                j += 1; let st = j;
                while j < b.len() && !(b[j] == '"' && (1..=h).all(|k| b.get(j + k) == Some(&'#'))) { j += 1 }
                out.push(b[st..j.min(b.len())].iter().collect()); i = j + 1 + h; continue
            }
        }
        if b[i] == '"' {
            let mut t = String::new(); i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' {
                    i += 1;
                    match b.get(i) {
                        Some('n') => t.push('\n'), Some('t') => t.push('\t'), Some('r') => t.push('\r'), Some('0') => t.push('\0'),
                        Some('\n') => { while b.get(i + 1).is_some_and(|c| c.is_whitespace()) { i += 1 } }
                        Some(c) => t.push(*c), None => {}
                    }
                } else { t.push(b[i]) }
                i += 1;
            }
            i += 1; out.push(t); continue
        }
        i += 1;
    }
}

fn corpus(dirs: &[String]) -> Vec<String> {
    let mut files = vec![];
    dirs.iter().for_each(|d| walk(std::path::Path::new(d), &mut files));
    let mut out = vec![];
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        match f.extension().and_then(|e| e.to_str()).unwrap_or("") {
            "tanda" => out.push(text),
            "txt" => for part in text.split("\n=== ") {
                let body = part.split_once('\n').map_or("", |x| x.1);
                out.push(body.split("\n--- ").next().unwrap_or("").to_string());
            },
            "md" | "mdx" | "astro" | "json" | "mjs" | "py" => {
                for (i, part) in text.split("```").enumerate() {
                    if i % 2 == 1 { out.push(part.split_once('\n').map_or(part, |x| x.1).to_string()) }
                }
                if !matches!(f.extension().and_then(|e| e.to_str()), Some("md" | "mdx")) { literals(&text, &mut out) }
            }
            "rs" => literals(&text, &mut out),
            _ => {}
        }
    }
    out.sort(); out.dedup();
    out
}

fn show(s: &str) -> String { let s: String = s.chars().take(300).collect(); format!("{s:?}") }

fn say(count: &mut BTreeMap<&'static str, u64>, src: &str, what: &'static str, a: &str, b: &str) {
    let n = count.entry(what).or_insert(0);
    *n += 1;
    if *n <= 12 { println!("  [{what}] {}\n     old {}\n     new {}", show(src), show(a), show(b)); }
}

fn from(x: &str, y: &str) -> (String, String) {
    let at = x.chars().zip(y.chars()).take_while(|(p, q)| p == q).count().saturating_sub(60);
    (x.chars().skip(at).collect(), y.chars().skip(at).collect())
}

/// Old programs mean the same. Gives what was found.
fn same(src: &str, count: &mut BTreeMap<&'static str, u64>, run: bool, tokens: bool) {
    match (old::parse(src), new::parse(src)) {
        (Ok(x), Ok(y)) if x == y => *count.entry("same tree").or_insert(0) += 1,
        (Ok(x), Ok(y)) => { let (x, y) = from(&x, &y); return say(count, src, "OTHER TREE", &x, &y) }
        (Ok(_), Err(e)) => return say(count, src, "NOW REFUSED", "ok", &e),
        (Err(e), Ok(_)) => return say(count, src, "now accepted", &e, "ok"),
        (Err(x), Err(y)) if x == y => { *count.entry("same error").or_insert(0) += 1; return }
        (Err(x), Err(y)) => return say(count, src, "other error", &x, &y),
    }
    if tokens {
        let (a, b) = (old_tokens(src), new_tokens(src));
        if a != b { let (a, b) = from(&a, &b); say(count, src, "OTHER TOKENS", &a, &b) } else { *count.entry("same tokens").or_insert(0) += 1 }
    }
    if run {
        match (old::run(src, 2_000_000), new::run(src, 2_000_000)) {
            (Ok(x), Ok(y)) => {
                if x.end.contains("R009") && !x.end.contains("steps") { return }
                if x.hir != y.hir { let (a, b) = from(&x.hir, &y.hir); say(count, src, "other hir", &a, &b) }
                let text = |r: String, s: u64, p: &[String]| format!("{r} {s} {p:?}");
                let (a, b) = (text(x.end, x.steps, &x.printed), text(y.end, y.steps, &y.printed));
                if a == b { *count.entry("same run").or_insert(0) += 1 } else { let (a, b) = from(&a, &b); say(count, src, "OTHER RUN", &a, &b) }
            }
            (Err(x), Err(y)) if x == y => *count.entry("same check error").or_insert(0) += 1,
            (Err(x), Err(y)) => say(count, src, "other check error", &x, &y),
            (Ok(_), Err(y)) => say(count, src, "NOW REFUSED BY CHECK", "ok", &y),
            (Err(x), Ok(_)) => say(count, src, "now accepted by check", &x, "ok"),
        }
    }
}

const IN: &[&str] = &["a: for", "a: for b", "a:for", "a: loop {", "a: loop { break", "b: while x", "names: loop", "a:\tfor", "x", "", ",", " ", "a", "ab c", "a:{", "a: {", "a: { b", "ñ", "a: for ñ", "for", "loop", " a: for", "a: loop //", "a: loop #", "a: for \\'x", "a: for \\\\", "a: for \\n", "a: for \"", "a: for \"b\"", "it", "_: loop", "a: while /*", "a: for {x}", "a: loop)", "a: for,"];
const WS: &[&str] = &["", " ", " ", " ", " ", "  ", "\t", "\u{a0}", "\u{3000}", " /* c */ ", " /* ' */ ", " /* 'a' */", " // it's\n", " # 'b\n", "\n", "\r\n", "\u{2028}", "\u{85}", "\u{1680}", "\u{2000}", "\u{2009}", "\u{200a}", "\u{202f}", "\u{205f}", "\u{2029}", "\u{feff}", "\u{200b}", "\u{200d}", "\u{2060}", "\u{ad}", "\u{180e}", "\u{b}", "\u{c}", " \u{a0} \t", "\u{feff}\n", "\r"];
const FORMS: &[&str] = &["let x =~T~;", "g(T~,~T~)~;", "[T~,~T~];", "{T~:~T~}", "match s {~T~=>~T~,~_ =>~T~}", "match s {~T~|~T~=> 1, _ => 2 }", "match s {~T~if a~=>~T~, _ => T }", "if s ==~T~{~g(T~)~} else {~T~}", "for c in~T~{ g(c) }",
    "loop { if s ==~T~{ break }~g(T~); continue }", "loop { match s { T~=> break,~T~=> continue,~_ => g(T) } }", "T~+~T~;", "T~.len()~;", "f\"{m[T]} {T}\"", "f'x{s}'~+~T", "s ==~T~&&~T~!= s", "s ==~T~or~s ==~T", "s ==~T~and s !=~T", "assert s ==~T~,~T~;", "test \"q\" { g(T~) }",
    "while s !=~T~{ break~}", "let y = if a {~T~} else {~T~}~;", "m[T~]", "let h = |x|~T~;", "T~;~T", "r'x'~+~T", "'''t'''~+~T", "\"u\"~+~T", "g(\"it's\"~,~T~)", "(T~,~T~)", "0..n", "return T~;", "s.split(T~).join(T~)", "{ a:~T~, b:~T }", "loop { break }~T", "loop { break; T~}", "loop { continue }~T", "if a { break\nT }", "let z: Str =~T~;", "g(T~)?;", "T~==~T", "T~as Str", "T~is s", "T~in s", "T~else", "match a { true =>~T~, false =>~T~}", "let Some(k) =~T~else { g(T~) };", "const Q =~T~;", "fn k(a: Str) -> Str requires a !=~T~ensures result !=~T~{ a }", "needs read(T~)"];

fn form(r: &mut Rng, f: &str, open: char, inner: &[&str], ws: &[&str]) -> String {
    let mut out = String::new();
    for c in f.chars() {
        match c {
            'T' => { out.push(open); out.push_str(r.pick(inner)); out.push(open) }
            '~' => out.push_str(r.pick(ws)),
            c => out.push(c),
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| args.get(i).and_then(|n| n.parse::<u64>().ok()).unwrap_or(1000);
    let end = |count: BTreeMap<&'static str, u64>| println!("RESULT {count:?}");
    match &*args[0] {
        "repo" => {
            let all = corpus(&args[1..]);
            println!("{} programs or pieces", all.len());
            let mut count = BTreeMap::new();
            all.iter().for_each(|p| same(p, &mut count, true, true));
            end(count)
        }
        "mutate" => {
            let all = corpus(&args[3..]);
            let mut r = Rng(num(2) * 7919 + 1);
            let mut count = BTreeMap::new();
            for _ in 0..num(1) {
                let p = &all[r.below(all.len())];
                if p.len() > 3000 { continue }
                let mut p = p.clone();
                for _ in 0..1 + r.below(3) {
                    let spots: Vec<usize> = p.match_indices('"').map(|x| x.0).collect();
                    let t = r.pick(IN);
                    if spots.len() >= 2 && r.below(3) > 0 {
                        // Another text there, in single quotes
                        let k = r.below(spots.len() / 2) * 2;
                        let (a, b) = (spots[k], spots[k + 1]);
                        p = format!("{}'{t}'{}", &p[..a], &p[b + 1..]);
                    } else {
                        let mut at = r.below(p.len() + 1);
                        while !p.is_char_boundary(at) { at -= 1 }
                        p.insert_str(at, r.pick(&["'", " ", "\n", ";", "{", "}", "'x'", "'a: for'", "break ", "'a", ",", "\u{a0}", "\u{feff}", "\u{200b}", "\u{2003}", "//"]));
                    }
                }
                same(&p, &mut count, r.below(20) == 0, true);
            }
            end(count)
        }
        "texts" => {
            let mut r = Rng(num(2) * 104729 + 3);
            let mut count = BTreeMap::new();
            let few: Vec<&str> = WS.iter().copied().filter(|w| w.is_ascii()).collect();
            let ws = if args.get(3).is_some_and(|a| a == "plain") { &few[..] } else { WS };
            for _ in 0..num(1) {
                let mut p = String::new();
                for _ in 0..1 + r.below(4) {
                    let f = r.pick(FORMS);
                    p.push_str(&form(&mut r, f, '\'', IN, ws));
                    p.push_str(r.pick(&[" ", "\n", "; ", "\n", " // it's\n", ""]));
                }
                same(&p, &mut count, false, true);
            }
            end(count)
        }
        // Labels beside texts in single quotes: the same as with double quotes, or refused
        "labels" => {
            let mut r = Rng(num(2) * 15485863 + 5);
            let mut count: BTreeMap<String, (u64, Vec<String>)> = BTreeMap::new();
            const SAFE: &[&str] = &["x", "", ",", " ", "ab c", ")", "; ", "a: for", "a: loop {", "}", ":", "ñ", "if", " in "];
            const HEADS: &[&str] = &["'L: for c in s.split(T) { B }", "'L: for c in [T, T] { B }", "'L: while s != T { B }", "'L: loop { B }", "'L: while let Some(c) = q.pop() { B }", "let v = 'L: loop { B };", "let v = 'L: loop { if s == T { break 'L T; } B };"];
            const BODY: &[&str] = &["if s == T { break 'L; }", "if s == T { continue 'L; } g(T);", "match s { T => break 'L, T => continue 'L, _ => g(T) }", "g(T); break 'L", "break 'L; // it is done", "g(T, T)", "match s { T => { }, _ => break 'L }", "if s == T || s == T { break 'L }", "continue 'L"];
            for _ in 0..num(1) {
                let head = r.pick(HEADS);
                let mut b: Vec<&str> = vec![];
                for _ in 0..1 + r.below(2) { b.push(r.pick(BODY)) }
                let f = head.replace('B', &b.join(r.pick(&[" ", "\n", "; "]))).replace('L', r.pick(&["a", "out", "in_", "or1", "x"]));
                let mut parts = f.split('T'); let (mut one, mut two) = (parts.next().unwrap().to_string(), String::new());
                two.push_str(&one);
                for part in parts { let t = r.pick(SAFE); one.push_str(&format!("'{t}'{part}")); two.push_str(&format!("\"{t}\"{part}")); }
                let what = match (new::parse(&two), new::parse(&one)) {
                    (Err(_), _) => "not a program".to_string(),
                    (Ok(a), Ok(b)) if a == b => "right".into(),
                    (Ok(_), Ok(_)) => "ANOTHER MEANING".into(),
                    (Ok(_), Err(e)) => format!("refused {}", e.split(' ').next().unwrap_or("")),
                };
                let e = count.entry(what.clone()).or_default(); e.0 += 1;
                if what != "right" && e.1.len() < 8 { e.1.push(one) }
            }
            for (k, (n, some)) in count { println!("RESULT {k}: {n}"); some.iter().for_each(|s| println!("    {}  -> {}", show(s), new::parse(s).err().unwrap_or_default())) }
        }
        "time" => {
            for (name, unit, tail) in [("'a:{',", "'a:{',", "'"), ("continue 'a,';", "continue 'a,';", "'"), ("'a: loop+',", "'a: loop+',", "'"), ("break 'a+'+", "break 'a+'+", "'x"), ("plain", "g('a', 1);", ""), ("'a: for b';", "'a: for b';", ""), ("'a: for b' c;", "'a: for b' c;", ""), ("f{'a: for b'}", "f\"{'a: for b' }\";", ""), ("break 'a, b';", "break 'a, b';", ""), ("nbsp", "'a: for b'\u{a0};", ""), ("many nbsp", "\u{a0}", ""), ("name", "'a\u{a0}", "")] {
                for size in [50_000usize, 100_000, 200_000, 400_000] {
                    let src = unit.repeat(size / unit.len()) + tail;
                    let t = Instant::now(); let _ = new_lexer::lex(&src, 0); let n = t.elapsed();
                    let t = Instant::now(); let _ = old_lexer::lex(&src, 0); let o = t.elapsed();
                    let t = Instant::now(); let _ = new::parse(&src); let np = t.elapsed(); let t = Instant::now(); let _ = old::parse(&src); let op = t.elapsed();
                    println!("RESULT {name:?} {size} bytes: new {n:?}, old {o:?}; with the parser new {np:?}, old {op:?}");
                }
            }
        }
        // Programs with \0 between them, one line of JSON for each
        "run" => {
            let text = std::fs::read_to_string(&args[1]).unwrap();
            let work = move || for p in text.split('\0') {
                let line = match new::run(p, 5_000_000) {
                    Err(e) => serde_json::json!({"refused": e}),
                    Ok(r) => serde_json::json!({"end": r.end, "steps": r.steps, "printed": r.printed}),
                };
                println!("{line}");
            };
            std::thread::Builder::new().stack_size(256 << 20).spawn(work).unwrap().join().unwrap();
        }
        _ => panic!("what?"),
    }
}
