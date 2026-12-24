// cut programs FILE [MOST] | cut repo DIR... : the time ends at the n-th value, for every n
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use tanda_core::value::Record;
use tanda_core::{work, Change, Error, Extern, Host, Need, Type, Value};
use tanda_vm::{run_counted, Limits};

#[derive(Default)]
struct Rec(Mutex<Vec<(String, bool)>>, Mutex<usize>);
impl Rec {
    fn say(&self, what: String) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push((what, work::expired()));
    }
}
fn deep(v: &Value) -> String {
    format!("{v:?}")
}
impl Host for Rec {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        self.say(format!("{name} {}", args.iter().map(deep).collect::<Vec<_>>().join(", ")));
        let out = |a: Vec<Value>, n: &[&str]| Value::Record(Arc::new(Record { name: None, names: n.iter().map(|s| Arc::from(*s)).collect::<Vec<_>>().into(), fields: a }));
        Ok(match name {
            "write" | "write_bytes" | "append" | "edit" | "remove" | "rename" | "copy" => Value::Unit,
            "edit_all" | "patch" | "remove_all" => Value::Int(1),
            "read" | "stdin" => Value::str("a,b\n1,2\n1,2\n"),
            "read_bytes" => Value::Bytes(Arc::new(vec![1, 2, 3])),
            "exists" => Value::Bool(true),
            "exec" | "try_exec" | "exec_in" => out(vec![Value::Int(0), Value::str("out"), Value::str("")], &["code", "out", "err"]),
            "clock" => Value::Float(1.0),
            "env" => Value::some(Value::str("v")),
            "args" => Value::list(vec![Value::str("x")]),
            _ => return Err(Error::new("R010", format!("{name} is not there"))),
        })
    }
    fn foreign(&self, f: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.say(format!("extern {} {}", f.name, args.iter().map(deep).collect::<Vec<_>>().join(", ")));
        Ok(Value::Int(1))
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        let mut n = self.1.lock().unwrap();
        *n += 1;
        *n
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        self.say("rollback".into());
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        self.say(format!("print {line}"));
    }
}

type Ran = (Result<Result<String, Error>, String>, Vec<(String, bool)>, bool);
fn go(p: &tanda_core::hir::Program, n: i64) -> Ran {
    let host = Rec::default();
    let limits = Limits { seconds: 1_000_000, ..Limits::default() };
    work::arm(n);
    let r = catch_unwind(AssertUnwindSafe(|| run_counted(p, &host, &limits).0));
    let expired = work::expired();
    work::arm(i64::MAX);
    let r = r.map(|r| r.map(|v| deep(&v))).map_err(|p| p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default());
    (r, host.0.into_inner().unwrap_or_else(|e| e.into_inner()), expired)
}

struct Sum {
    count: BTreeMap<String, usize>,
    shown: BTreeMap<String, usize>,
}
impl Sum {
    fn bad(&mut self, what: &str, src: &str, n: i64, more: String) {
        *self.count.entry(what.into()).or_default() += 1;
        let of = self.shown.entry(format!("{what}{src}")).or_default();
        *of += 1;
        if *of > 1 {
            return;
        }
        let all = self.shown.entry(what.into()).or_default();
        *all += 1;
        if *all <= 60 {
            println!("  [{what}] cut at {n}: {:?}\n      {}", src.chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect::<String>(), more.chars().take(400).collect::<String>());
        }
    }
    fn add(&mut self, what: &str) {
        *self.count.entry(what.into()).or_default() += 1;
    }
}

fn one(src: &str, most: i64, s: &mut Sum) {
    let Ok(Ok(tree)) = catch_unwind(|| tanda_syntax::parse(src)) else { return s.add("refused by the parser") };
    let p = match tanda_check::check(&tree, src) {
        Ok(p) => p,
        Err(e) => {
            if most < 0 {
                println!("  REFUSED {:?} {:?}", src.lines().rev().take(2).collect::<Vec<_>>(), e.first().map(|d| d.msg.clone()));
            }
            return s.add("refused by the checker");
        }
    };
    let most = most.abs();
    let full = go(&p, i64::MAX - 1);
    let again = go(&p, i64::MAX - 1);
    let par = src.contains("par_map");
    let same = |a: &Ran, b: &Ran| a.1 == b.1 && format!("{:?}", a.0) == format!("{:?}", b.0);
    if !same(&full, &again) && !par {
        return s.add("programs that are not the same twice");
    }
    // How many points there are
    let host = Rec::default();
    work::arm(i64::MAX - 1);
    let _ = catch_unwind(AssertUnwindSafe(|| run_counted(&p, &host, &Limits { seconds: 1_000_000, ..Limits::default() }).0));
    let points = i64::MAX - 1 - work::left_points();
    if points == 0 {
        return s.add("programs without a point");
    }
    s.add("programs cut");
    let step = (points / most).max(1);
    let mut n = 1;
    while n <= points {
        let (r, events, expired) = go(&p, n);
        s.add("cuts");
        if !expired {
            s.add("cuts that were not reached");
        }
        match &r {
            Err(panic) => s.bad("PANIC", src, n, panic.clone()),
            Ok(Err(e)) if e.code == "R009" && e.msg.contains("it took more") => s.add("R009"),
            Ok(Err(e)) if !expired || format!("{:?}", full.0) == format!("{r:?}") => {
                let _ = e;
                s.add("the same error as without a cut")
            }
            Ok(Err(e)) => s.bad("OTHER ERROR", src, n, format!("{e}; without a cut {:?}", full.0)),
            Ok(Ok(v)) => {
                if matches!(&full.0, Ok(Ok(w)) if w == v) {
                    s.add("ended well with the right value")
                } else {
                    s.bad("WRONG VALUE", src, n, format!("{v}; without a cut {:?}", full.0));
                }
            }
        }
        let texts = |e: &[(String, bool)]| e.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
        let (got, want) = (texts(&events), texts(&full.1));
        let fits = if par {
            let mut left = want.clone();
            got.iter().all(|g| left.iter().position(|w| w == g).map(|i| left.swap_remove(i)).is_some())
        } else {
            want.starts_with(&got)
        };
        if !fits {
            s.bad("WRONG EVENT", src, n, format!("got {:?}; without a cut {:?}", got.iter().rev().take(3).collect::<Vec<_>>(), want.iter().take(6).collect::<Vec<_>>()));
        }
        if !par && events.iter().any(|e| e.1 && e.0 != "rollback") {
            s.bad("right event, after the time", src, n, format!("{:?}", events.iter().find(|e| e.1)));
        }
        n += step;
    }
    // The mark does not stay for the next run on this thread
    let after = go(&p, i64::MAX - 1);
    if !par && !same(&full, &after) {
        s.bad("NEXT RUN DIFFERS", src, 0, format!("{:?}", after.0));
    }
}

fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(items) = std::fs::read_dir(dir) else { return };
    for item in items.flatten() {
        let (p, n) = (item.path(), item.file_name().to_string_lossy().into_owned());
        if ["target", "node_modules", ".git", "review", "dist"].contains(&&*n) {
            continue;
        }
        if p.is_dir() {
            walk(&p, out)
        } else {
            out.push(p)
        }
    }
}
fn literals(s: &str, out: &mut Vec<String>) {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '/' && b.get(i + 1) == Some(&'/') { while i < b.len() && b[i] != '\n' { i += 1 } continue }
        if b[i] == '\'' && b.get(i + 2) == Some(&'\'') { i += 3; continue }
        if b[i] == '\'' && b.get(i + 1) == Some(&'\\') { i += 4; continue }
        if b[i] == '"' {
            let mut t = String::new();
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' {
                    i += 1;
                    match b.get(i) {
                        Some('n') => t.push('\n'),
                        Some('t') => t.push('\t'),
                        Some('\n') => while b.get(i + 1).is_some_and(|c| c.is_whitespace()) { i += 1 },
                        Some(c) => t.push(*c),
                        None => {}
                    }
                } else { t.push(b[i]) }
                i += 1;
            }
            i += 1;
            out.push(t);
            continue;
        }
        i += 1;
    }
}

/// `sorted` and `list.sort` against the stable sort of std with the same order
fn sorts(turns: usize) {
    let mut x = 88172645463325252u64;
    let mut r = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; ((x >> 11) % n as u64) as usize };
    let Some(tanda_std::Lib::Pure(sort)) = tanda_std::lookup("list.sort") else { panic!() };
    let mut bad = 0;
    fn value(r: &mut dyn FnMut(usize) -> usize, d: usize, kind: usize) -> Value {
        let kind = if kind == 9 { [0, 1, 2, 3, 4, 5, 8][r(7)] } else { kind }; // what Json may hold: a tuple and Some never stand beside other kinds
        match kind {
            0 => Value::Int(r(5) as i64 - 2),
            1 => Value::Float([f64::NAN, -f64::NAN, 0.0, -0.0, 1.0, 1.5, f64::INFINITY, -1.0][r(8)]),
            2 => Value::str(["", "a", "b", "aa", "\u{e9}"][r(5)]),
            3 => Value::Null,
            4 => Value::Bool(r(2) == 0),
            5 if d > 0 => Value::list((0..r(4)).map(|_| value(r, d - 1, 9)).collect()),
            6 if d > 0 => Value::Tuple(Arc::new(vec![value(r, 0, 0), value(r, 0, 1)])),
            7 if d > 0 => Value::some(value(r, d - 1, 0)),
            8 if d > 0 => Value::Map(Arc::new((0..r(3)).map(|i| (tanda_core::value::Key(Value::Int(i as i64)), Value::Int(r(3) as i64))).collect())),
            _ => Value::Int(r(3) as i64),
        }
    }
    let at = |v: &Value| match v {
        Value::Str(a) => format!("{:p}", Arc::as_ptr(a) as *const u8),
        Value::List(a) | Value::Tuple(a) => format!("{:p}", Arc::as_ptr(a)),
        Value::Map(a) => format!("{:p}", Arc::as_ptr(a)),
        Value::Some(a) => format!("{:p}", Arc::as_ptr(a)),
        Value::Float(x) if x.is_nan() => "nan".into(),
        Value::Float(x) => format!("{:x}", x.to_bits()),
        v => format!("{v:?}"),
    };
    let (mut triples, mut odd) = (0, 0);
    for turn in 0..turns {
        let (n, kind) = (r(40), [0, 1, 2, 5, 6, 7, 8, 9, 9, 9][r(10)]);
        let list: Vec<Value> = (0..n).map(|_| value(&mut r, 2, kind)).collect();
        for _ in 0..if n > 2 { 5 } else { 0 } {
            let (a, b, c) = (&list[r(n)], &list[r(n)], &list[r(n)]);
            let o = |a: &Value, b: &Value| tanda_std::compare(a, b);
            triples += 1;
            if o(a, b) != o(b, a).reverse() || (o(a, b).is_le() && o(b, c).is_le() && !o(a, c).is_le()) {
                odd += 1;
                if odd < 4 { println!("NO ORDER {a:?} {b:?} {c:?}"); }
            }
        }
        let mut want = list.clone();
        want.sort_by(tanda_std::compare);
        let got = catch_unwind(AssertUnwindSafe(|| sort(&[Value::list(list.clone())], &[Type::Json]).unwrap()));
        let ok = matches!(&got, Ok(Value::List(g)) if g.len() == want.len() && g.iter().zip(&want).all(|(a, b)| at(a) == at(b)));
        if !ok {
            bad += 1;
            if bad < 4 { println!("WRONG SORT turn {turn} {list:?}\n got {:?}\n want {want:?}", got.ok()); }
        }
    }
    println!("RESULT sort {turns} lists, WRONG {bad}; {triples} triples, without an order {odd}");
}

static NOW: std::sync::Mutex<Option<(std::time::Instant, String)>> = std::sync::Mutex::new(None);

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] != "sort" { std::panic::set_hook(Box::new(|_| {})); }
    let mut s = Sum { count: BTreeMap::new(), shown: BTreeMap::new() };
    match a[1].as_str() {
        "sort" => return sorts(a[2].parse().unwrap()),
        "cross" => {
            // Each expression that can be cut in each place where its value is used
            let text = std::fs::read_to_string(&a[2]).unwrap();
            let pre = text.split_once("=====\n").unwrap().0;
            let ints = ["tm3[(2, 2)]", "tm.get((1, 1)).or(4)", "tm.get((4, 4)).or(4)", "sm2[\"x\"]", "(ps.unique().len())", "(ps.sort_by(|p| p.y)[0].x)", "(ps.group_by(|p| p.y).len())",
                "(ps.max_by(|p| p.y).unwrap().x)", "(str(t).len())", "(ps.to_json().len())", "(match ps[0].y { [1, 2] => 1, _ => 2 })", "([ps[0].y, ps[1].y].sort()[1][1])", 
                "({(1, 1): 5} + {(1, 1): 6})[(1, 1)]", "(ps.to_yaml().len())", "(\"[1, 2]\".json::<[Int]>()[1])", "(ps.map(|p| p.y).index_of([1, 3]).or(9))"];
            let bools = ["(t == u)", "(t != w)", "(t == w)", "(ps[0] == ps[2])", "(ps[0].y < ps[1].y)", "(ps[0].y >= ps[1].y)", "tm.has((1, 1))", "tm.has((4, 4))", "ps.contains(ps[1])", "(long == same)", "(\"abd\" < same)",
                "(ps[0].y == [1, 2])", "(ps[0].y != [1, 2])", "(tm == {(1, 1): 5})", "(Some(t) == Some(w))", "((t, 1) == (u, 1))"];
            let ways = ["{ let v = @; out(f\"{v}\"); v }", "{ let v = try { @ }; print(\"after\"); v.is_ok() }", "{ let v = try { ext(1); @ }; ext(2); v.or(#) }", "{ let f = || @; let v = f(); ext(3); v }",
                "{ let v = [1, 2].map(|_| @); ext(4); v }", "{ let v = [1, 2, 3].par_map(|_| @); ext(5); v }", "{ let v = [1, 2].par_map(|_| [1, 2].par_map(|_| @)); ext(6); v }", "{ let v = [1, 2].par_map(|_| (try { @ }).is_ok()); ext(7); v }",
                "{ let mut v = [@]; v.push(@); v[0] = @; ext(8); v }", "{ let v = {\"a\": @}; ext(9); v[\"a\"] }", "{ let v = Some(@); match v { Some(x) => { ext(10); x }, None => # } }", "{ if @ == @ { ext(11) } else { ext(12) } }",
                "{ let mut i = 0; while i < 2 { i += 1; if @ == # { ext(13); break; } }; i }", "{ let v = (@, @); ext(14); v.1 }", "{ let v = [2, 1].sort_by(|_| @); ext(15); v }", "{ let v = [1, 2].filter(|_| @ == #); ext(16); v }", "@"];
            let whole = ["{ let mut v = 10; v += @; ext(20); v }", "{ let v = 10 / @; ext(21); v }", "{ let v = [1, 2, 3][@ % 3]; ext(22); v }", "{ for i in 0..@ % 4 { ext(23 + i); }; 1 }", "{ match @ { 1 => ext(30), 5 => ext(31), 7 => ext(32), _ => ext(33) } }"];
            let truth = ["{ if @ { ext(40) } else { ext(41) } }", "{ if !@ && @ { ext(42) } else { ext(43) } }", "{ if @ || ext(44) == 0 { ext(45) } else { ext(46) } }", "{ assert(@); ext(47) }", "{ let mut i = 0; while @ && i < 2 { i += 1; ext(48); }; i }", "{ match @ { true => ext(49), false => ext(50) } }"];
            let mut n = 0;
            for (list, more, zero) in [(&ints[..], &whole[..], "4"), (&bools[..], &truth[..], "true")] {
                for e in list {
                    for way in ways.iter().chain(more) {
                        n += 1;
                        one(&format!("{pre}let end = {};\nprint(\"end\"); end", way.replace('@', e).replace('#', zero)), -400, &mut s);
                    }
                }
            }
            println!("  {n} crossed programs");
        }
        "programs" => {
            let text = std::fs::read_to_string(&a[2]).unwrap();
            let (pre, rest) = text.split_once("=====\n").unwrap();
            for p in rest.split("\n---\n") {
                one(&format!("{pre}{p}"), -3000, &mut s);
            }
        }
        _ => {
            let mut files = vec![];
            a[2..].iter().for_each(|d| walk(d.as_ref(), &mut files));
            files.sort();
            let mut all = vec![];
            for f in files {
                let Ok(t) = std::fs::read_to_string(&f) else { continue };
                match f.extension().and_then(|e| e.to_str()) {
                    Some("rs") => literals(&t, &mut all),
                    Some("tanda") => all.push(t),
                    Some("txt") => all.extend(t.split("\n=== ").map(|c| c.split_once('\n').map_or(c, |x| x.1)).map(|c| c.split_once("\n--- ").map_or(c, |x| x.0).to_string())),
                    Some("md") => all.extend(t.split("```").skip(1).step_by(2).map(|c| c.split_once('\n').map_or("", |x| x.1).to_string())),
                    _ => {}
                }
            }
            all.sort();
            all.dedup();
            let start = std::time::Instant::now();
            std::thread::spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                if let Some((t, p)) = &*NOW.lock().unwrap() { if t.elapsed().as_secs() > 60 { println!("STUCK for 60 s in {p:?}"); std::process::exit(9); } }
            });
            for (i, p) in all.iter().enumerate() {
                if start.elapsed().as_secs() > 240 {
                    println!("  out of time after {i} of {}", all.len());
                    break;
                }
                // A loop without an end has no limit of time here.
                if p.len() > 6000 || p.contains("map(|i| {x: b})") || p.contains("loop") || p.contains("while") || p.replace('_', "").contains("00000") {
                    s.add("left out");
                    continue;
                }
                *NOW.lock().unwrap() = Some((std::time::Instant::now(), p.clone()));
                one(p, 60, &mut s);
            }
        }
    }
    println!("RESULT cut {:?}", s.count);
}
