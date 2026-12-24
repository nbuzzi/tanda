//! The code of the branch as it is, with `work::rehearse`: calls inside of a host, calls one after the other, and the real clock
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;
use std::time::Duration;
use tanda_core::work::{self, Rehearsal};
use tanda_embed::{Caller, Limits, Nothing, Prints, Program, Value};

const LIB: &str = "struct P { x: Int, y: [Int] }
fn a(n: Int) -> Int { let m = {(1, 1): 5, (3, 4): n}; print(\"a1\"); let v = m[(3, 4)]; print(f\"a2 {v}\"); v }
fn b(n: Int) -> Int { let ps = [P { x: n, y: [1, 2] }, P { x: n, y: [1, 3] }, P { x: n, y: [1, 2] }]; print(\"b1\"); let u = ps.unique().len(); print(f\"b2 {u}\"); if ps[0] == ps[2] { print(\"b3\"); u } else { print(\"b4\"); -1 } }
fn c(n: Int) -> Int { let r = [1, 2, 3].par_map(|i| [(1, 1), (3, 4)].par_map(|k| { let m = {(1, 1): 5, (3, 4): n}; m[k] + i }).sum()); print(f\"c {r}\"); r.sum() }
fn d(n: Int) -> Int { let r = try { let m = {(1, 1): 5}; print(\"d1\"); m[(n, n)] }; print(f\"d2 {r.is_ok()}\"); let s = [[3], [n], [1]].sort(); print(str(s)); s[0][0] }
fn e(n: Int) -> Int { for i in 0..4 { if [i, n] == [2, n] { print(f\"e {i}\"); } } n }";
const FNS: [&str; 5] = ["a", "b", "c", "d", "e"];
type Out = Result<Value, String>;
fn msg(r: std::thread::Result<Result<Value, tanda_embed::Error>>) -> Out {
    match r { Ok(Ok(v)) => Ok(v), Ok(Err(e)) => Err(e.to_string()), Err(p) => Err(format!("PANIC {:?}", p.downcast_ref::<String>().cloned().or(p.downcast_ref::<&str>().map(|s| s.to_string())))) }
}

mod names;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| &**s) { Some("names") => return names::names(), Some("drops") => return names::drops(), Some("drop") => return names::drop_case(&a[2]), _ => {} }
    std::panic::set_hook(Box::new(|_| {}));
    let p = Program::load(LIB).unwrap_or_else(|e| panic!("{}", e[0].render(LIB)));
    let f = |n: &str| p.function(n, "fn(Int) -> Int").unwrap();
    let set = |after: Option<usize>| { let r = after.map(|after| Rehearsal { after, ..Default::default() }); work::rehearse(r.clone()); r };
    let hit = |r: &Option<Rehearsal>| r.as_ref().is_some_and(|r| r.happened.load(SeqCst));
    let call = |c: &mut Caller, n: &str| { let l = Mutex::new(vec![]); let r = msg(catch_unwind(AssertUnwindSafe(|| c.call(&f(n), [Value::Int(6)], &Prints(|s: &str| l.lock().unwrap().push(s.to_string())))))); (r, l.into_inner().unwrap()) };
    let mut good = BTreeMap::new();
    for n in FNS { good.insert(n, call(&mut Caller::new(&p, Limits::default()), n)); }
    println!("{good:?}");
    let late = "R009 it took more than 60 s";
    let (mut bad, mut runs, mut cuts) = (0, 0, 0);
    let mut wrong = |what: String| { bad += 1; if bad < 20 { println!("WRONG {what}") } };
    // One after the other, on one thread, with the same caller and another one
    let mut same = Caller::new(&p, Limits::default());
    for n in FNS { for after in 1..60 {
        let r = set(Some(after)); let got = call(&mut same, n); set(None); runs += 1;
        let h = hit(&r); cuts += h as usize;
        if if h { got.0 != Err(late.into()) || !good[n].1.starts_with(&got.1) } else { got != good[n] } { wrong(format!("{n} after {after} hit {h}: {got:?}")) }
        for m in FNS { runs += 2; let g = call(&mut same, m); if g != good[m] { wrong(format!("{m} after a cut {n} at {after}: {g:?}")) } let g = call(&mut Caller::new(&p, Limits::default()), m); if g != good[m] { wrong(format!("{m} by a new caller after a cut {n}")) } }
    } }
    println!("RESULT one after the other: {runs} calls, {cuts} cut short");
    // The host of the outer one makes a call at each line. Either, both or none is cut.
    let (mut runs, mut oc, mut ic) = (0, 0, 0);
    let olds: Vec<Option<usize>> = std::iter::once(None).chain((1..24).map(Some)).collect();
    for o in ["a", "b", "d", "e"] { for i in FNS { for &oa in &olds { for &ia in &olds {
        let lines = Mutex::new(vec![]); let inner = Mutex::new(vec![]);
        let host = Prints(|s: &str| {
            lines.lock().unwrap().push(s.to_string());
            let keep = work::rehearsal();
            let r = set(ia); let got = msg(catch_unwind(AssertUnwindSafe(|| Caller::new(&p, Limits::default()).call(&f(i), [Value::Int(6)], &Nothing)))); let h = hit(&r);
            work::rehearse(keep);
            inner.lock().unwrap().push((got, h));
        });
        let r = set(oa); let got = msg(catch_unwind(AssertUnwindSafe(|| Caller::new(&p, Limits::default()).call(&f(o), [Value::Int(6)], &host)))); set(None);
        let h = hit(&r); runs += 1; oc += h as usize;
        let lines = lines.into_inner().unwrap();
        if if h { got != Err(late.into()) || !good[o].1.starts_with(&lines) } else { (got.clone(), lines.clone()) != good[o] } { wrong(format!("outer {o} {oa:?} inner {i} {ia:?} hit {h}: {got:?} {lines:?}")) }
        for (got, h) in inner.into_inner().unwrap() { ic += h as usize; if got != if h { Err(late.into()) } else { good[i].0.clone() } { wrong(format!("inner {i} {ia:?} of {o} {oa:?} hit {h}: {got:?}")) } }
    } } } }
    println!("RESULT inside of a host: {runs} outer calls, {oc} cut short, {ic} inner calls cut short");
    // The real clock: a host that is slow, and then compares values of its own
    let big = |last: i64| Value::list((0..200_000).map(|i| Value::list(vec![Value::Int(if i == 199_999 { last } else { i })])).collect());
    let q = Program::load("fn f(n: Int) -> Int { print(\"x\"); n }").unwrap();
    let g = q.function("f", "fn(Int) -> Int").unwrap();
    for wait in [0, 1200] {
        let (x, y) = (big(7), big(7)); let seen = Mutex::new(vec![]);
        let mut c = Caller::new(&q, Limits { seconds: 1, ..Limits::default() });
        let r = c.call(&g, [Value::Int(1)], &Prints(|_: &str| { std::thread::sleep(Duration::from_millis(wait)); seen.lock().unwrap().push((x == y, x == y, work::over())); }));
        println!("RESULT the host compares two equal values after {wait} ms of 1 s: (==, == again, over) {:?}; the call gives {:?}; outside == is {}", seen.into_inner().unwrap(), r.map_err(|e| e.to_string()), x == y);
    }
    println!("RESULT emb WRONG {bad}");
}
