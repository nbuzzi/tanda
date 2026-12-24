// eq random N SEED | grow | stack
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;
use tanda_core::types::EnumType;
use tanda_core::value::{whole, EnumValue, Key, Record};
use tanda_core::{Type, Value};
struct Count;
static NOW: AtomicUsize = AtomicUsize::new(0);
static TOP: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let n = NOW.fetch_add(l.size(), Relaxed) + l.size();
        TOP.fetch_max(n, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Count = Count;

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % n as u64) as usize
    }
}
/// The comparison of the old main, by calls
fn slow(a: &Value, b: &Value) -> bool {
    use Value::*;
    let all = |a: &[Value], b: &[Value]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| slow(a, b));
    match (a, b) {
        (Unit, Unit) | (None, None) | (Null, Null) => true,
        (Bool(a), Bool(b)) => a == b,
        (Int(a), Int(b)) => a == b,
        (Float(a), Float(b)) => a == b,
        (Int(a), Float(b)) | (Float(b), Int(a)) => whole(*b) == Option::Some(*a),
        (Str(a), Str(b)) => a == b,
        (Bytes(a), Bytes(b)) => a == b,
        (Range(a, b), Range(c, d)) => (a, b) == (c, d),
        (List(a), List(b)) | (Tuple(a), Tuple(b)) => all(a, b),
        (Map(a), Map(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|o| slow(v, o))),
        (Record(a), Record(b)) => a.names == b.names && all(&a.fields, &b.fields),
        (Enum(a), Enum(b)) => a.of.name == b.of.name && a.variant == b.variant && all(&a.args, &b.args),
        (Some(a), Some(b)) | (Ok(a), Ok(b)) | (Err(a), Err(b)) => slow(a, b),
        _ => false,
    }
}
fn leaf(r: &mut Rng, nan: bool) -> Value {
    match r.n(if nan { 14 } else { 13 }) {
        0 => Value::Unit,
        1 => Value::None,
        2 => Value::Null,
        3 => Value::Bool(r.n(2) == 0),
        4 | 5 => Value::Int(r.n(3) as i64),
        6 => Value::Float(r.n(3) as f64),
        7 => Value::Float(if r.n(2) == 0 { -0.0 } else { 0.0 }),
        8 => Value::Float(0.5),
        9 => Value::Float([f64::INFINITY, 9007199254740992.0, 9.3e18][r.n(3)]),
        10 => Value::Int([9007199254740993, i64::MAX, 9007199254740992][r.n(3)]),
        11 => Value::str(["", "1", "a"][r.n(3)]),
        12 => Value::Range(0, r.n(2) as i64),
        _ => Value::Float(f64::NAN),
    }
}
struct Made {
    of: Arc<EnumType>,
    names: [Arc<[Arc<str>]>; 2],
}
fn wrap(m: &Made, r: &mut Rng, kids: Vec<Value>, kind: usize) -> Value {
    match kind {
        0 => Value::list(kids),
        1 => Value::Tuple(Arc::new(kids)),
        2 | 3 => {
            let mut all: Vec<(Key, Value)> = kids.into_iter().enumerate().map(|(i, v)| (Key(Value::Int(i as i64)), v)).collect();
            for i in (1..all.len()).rev() {
                all.swap(i, r.n(i + 1));
            }
            Value::Map(Arc::new(all.into_iter().collect()))
        }
        4 | 5 => {
            let mut kids = kids;
            kids.resize(2, Value::None);
            Value::Record(Arc::new(Record { name: Some("R".into()), names: m.names[kind - 4].clone(), fields: kids }))
        }
        6 | 7 => Value::Enum(Arc::new(EnumValue { of: m.of.clone(), variant: kind as u32 - 6, args: kids })),
        8 => Value::Some(Arc::new(kids.into_iter().next().unwrap_or(Value::Unit))),
        9 => Value::Ok(Arc::new(kids.into_iter().next().unwrap_or(Value::Unit))),
        _ => Value::Err(Arc::new(kids.into_iter().next().unwrap_or(Value::Unit))),
    }
}
/// A plan of a DAG, that can be built with other sharing
enum Node {
    Leaf(Value),
    In(usize, Vec<usize>),
}
fn build(m: &Made, r: &mut Rng, plan: &[Node], at: usize, share: usize, memo: &mut HashMap<usize, Vec<Value>>, odd: Option<usize>) -> Value {
    if let Some(have) = memo.get(&at) {
        if r.n(100) < share {
            return have[r.n(have.len())].clone();
        }
    }
    let v = match &plan[at] {
        Node::Leaf(v) if odd == Some(at) => {
            if let Value::Int(i) = v {
                Value::Float(*i as f64)
            } else {
                leaf(r, false)
            }
        }
        Node::Leaf(v) => v.clone(),
        Node::In(kind, kids) => {
            let kids = kids.iter().map(|k| build(m, r, plan, *k, share, memo, odd)).collect();
            wrap(m, r, kids, *kind)
        }
    };
    memo.entry(at).or_default().push(v.clone());
    v
}
fn random(n: usize, seed: u64) {
    let mut r = Rng(seed * 7919 + 1);
    let of = Arc::new(EnumType { name: "E".into(), variants: vec![("A".into(), vec![]), ("B".into(), vec![])] });
    let m = Made { of, names: [Arc::from([Arc::from("a"), Arc::from("b")]), Arc::from([Arc::from("a"), Arc::from("c")])] };
    let unique = tanda_std::lookup("list.unique");
    let (mut equal, mut big, mut bad, mut uniq) = (0, 0, 0, 0);
    for turn in 0..n {
        let nan = r.n(6) == 0;
        let leaves = 1 + r.n(6);
        let mut plan: Vec<Node> = (0..leaves).map(|_| Node::Leaf(leaf(&mut r, nan))).collect();
        let mut size: Vec<usize> = vec![1; leaves];
        let large = turn % 8 == 0;
        let most = if large { 120_000 } else { 600 };
        for _ in 0..r.n(60) + 2 {
            let count = r.n(4);
            let near = 1 + r.n(8);
            let kids: Vec<usize> = (0..count).map(|_| if r.n(3) > 0 { plan.len() - 1 - r.n(near.min(plan.len())) } else { r.n(plan.len()) }).collect();
            let all = 1 + kids.iter().map(|k| size[*k]).sum::<usize>();
            if all > most {
                continue;
            }
            size.push(all);
            plan.push(Node::In(r.n(11), kids));
        }
        let top = plan.len() - 1;
        let odd = if r.n(2) == 0 { Some(r.n(leaves)) } else { None };
        let s = [0, 50, 90, 100];
        let (sa, sb) = (s[r.n(4)], s[r.n(4)]);
        let a = build(&m, &mut r, &plan, top, sa, &mut HashMap::new(), None);
        let b = build(&m, &mut r, &plan, top, sb, &mut HashMap::new(), odd);
        big += (size[top] > 10_000) as usize;
        // together, so that both have been compared in one go, and a part of a in b
        let c = Value::list(vec![a.clone(), b.clone(), a.clone()]);
        let d = Value::list(vec![b.clone(), a.clone(), a.clone()]);
        for (x, y) in [(&a, &b), (&b, &a), (&a, &a), (&c, &d)] {
            let want = slow(x, y);
            equal += want as usize;
            if (x == y) != want {
                bad += 1;
                if bad < 4 {
                    println!("WRONG EQUAL want {want} turn {turn} size {}", size[top]);
                }
            }
        }
        if let (Some(tanda_std::Lib::Pure(f)), false) = (unique, large) {
            let list: Vec<Value> = (0..12).map(|_| { let at = r.n(plan.len()); let o = if r.n(3) == 0 { Some(r.n(leaves)) } else { None }; build(&m, &mut r, &plan, at, 60, &mut HashMap::new(), o) }).collect();
            let mut want: Vec<&Value> = vec![];
            for v in &list {
                if !want.iter().any(|w| slow(w, v)) {
                    want.push(v);
                }
            }
            let got = f(&[Value::list(list.clone())], &[Type::Json]).unwrap();
            let Value::List(got) = got else { panic!() };
            uniq += 1;
            if got.len() != want.len() {
                bad += 1;
                if bad < 8 {
                    println!("WRONG UNIQUE want {} got {} turn {turn}", want.len(), got.len());
                }
            }
        }
    }
    println!("RESULT random {n} values, {big} with more than 10000 parts, {} comparisons, {equal} equal, {uniq} unique, WRONG {bad}", n * 4);
}
fn layers(w: usize, d: usize, k: usize) -> Value {
    let of = Arc::new(EnumType { name: "T".into(), variants: vec![("Leaf".into(), vec![]), ("Node".into(), vec![])] });
    let node = |variant, args| Value::Enum(Arc::new(EnumValue { of: of.clone(), variant, args }));
    let mut row: Vec<Value> = (0..w).map(|_| node(0, vec![])).collect();
    for _ in 0..d {
        row = (0..w).map(|i| node(1, vec![row[(k * i) % w].clone(), row[(k * i + 1) % w].clone()])).collect();
    }
    row[0].clone()
}
fn grow() {
    for (w, d) in [(125, 20), (251, 20), (499, 20), (997, 20), (1999, 20)] {
        let (a, b) = (layers(w, d, 2), layers(w, d, 3));
        let before = NOW.load(Relaxed);
        TOP.store(before, Relaxed);
        let t = Instant::now();
        let same = a == b;
        println!("RESULT grow width {w} levels {d}: nodes at most {} each, equal {same}, memory {} KB, {} ms", w * d, (TOP.load(Relaxed) - before) / 1024, t.elapsed().as_millis());
    }
}
fn stack() {
    let names: Arc<[Arc<str>]> = Arc::from([Arc::from("next"), Arc::from("value")]);
    let chain = |n: i64| (0..n).fold(Value::None, |next, i| Value::Some(Arc::new(Value::Record(Arc::new(Record { name: Some("I".into()), names: names.clone(), fields: vec![next, Value::Int(i)] })))));
    for kb in [64, 128, 256] {
        std::thread::scope(|s| {
            let ok = std::thread::Builder::new().stack_size(kb << 10).spawn_scoped(s, || {
                let (a, b) = (chain(1_000_000), chain(1_000_000));
                let same = a == b;
                let text = format!("{a:?}").len();
                let list = Value::list(vec![a, b]);
                let Some(tanda_std::Lib::Pure(f)) = tanda_std::lookup("list.unique") else { return 0 };
                let u = f(&[list], &[Type::Json]).is_ok();
                println!("RESULT stack {kb} KB: equal {same}, debug text {text}, unique {u}");
                1
            }).unwrap().join().is_ok();
            println!("RESULT stack {kb} KB ended {ok}");
        });
    }
}
fn main() {
    let a: &'static [String] = Vec::leak(std::env::args().collect());
    let n = move |i: usize| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(1);
    match a[1].as_str() {
        "random" => std::thread::Builder::new().stack_size(1 << 30).spawn(move || random(n(2), n(3) as u64)).unwrap().join().unwrap(),
        "grow" => grow(),
        _ => stack(),
    }
}
