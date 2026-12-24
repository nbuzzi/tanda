//! Every place where a value can wait, with every way to leave: are there copies of the list afterwards?
use crate::common::Memory;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use tanda_core::Value;
use tanda_vm::{run_counted, Limits};
struct Counting;
static LARGE: AtomicUsize = AtomicUsize::new(0);
const ITEMS: usize = 5_000;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { LARGE.fetch_add(usize::from(l.size() >= ITEMS * 8), Ordering::Relaxed); System.alloc(l) }
    unsafe fn dealloc(&self, at: *mut u8, l: Layout) { System.dealloc(at, l) }
}
#[global_allocator]
static COUNTING: Counting = Counting;

const PLACES: &[&str] = &[
    "two(xs, @);", "let a = (xs, @);", "let a = [xs.len(), @];", "let a = [[xs], [[@]]];", "let a = R { a: xs, b: @ };", "let a = E::V(xs, @);", "let a = {1: xs, 2: [@]};", "let a = {(xs, 1): 1, (xs, @): 2};",
    "let a = xs + [@];", "let a = xs + xs + [@];", "let a = [@] + xs + [@];", "let a = f\"{xs}{@}\";", "let a = str(xs) + str(@);", "let a = xs.fold(@, |a, b| a);", "let a = [1].fold(xs, |a, b| if @ > 5 { a } else { a });", "let a = [1, 2].fold(xs, |a, b| if b == 2 { [@] } else { a });",
    "let a = [xs].map(|y| two(y, @));", "let a = [1, 2].map(|k| if k == 2 { [@] } else { xs });", "let a = [xs, xs].map(|y| if y.len() + @ > 0 { y } else { y });", "let a = [1, 2].filter_map(|k| if k == 2 { Some([@]) } else { Some(xs) });", "let a = [1, 2].flat_map(|k| if k == 2 { [[@]] } else { [xs] });",
    "let a = [xs].filter(|y| y.len() + @ > 0);", "let a = [xs].filter(bad);", "let a = [xs].map(worse);", "let a = [xs].any(|y| y.len() + @ < 0);", "let a = [xs].all(bad);", "let a = [xs].count(bad);", "let a = [xs].find(bad);", "let a = [xs].find(|y| y.len() + @ > 0);", "let a = [xs].position(bad);",
    "let a = [xs, xs].sort_by(|y| y.len() + @);", "let a = [1, 2].sort_by(|k| if k == 2 { [@] } else { xs });", "let a = [xs].group_by(|y| y.len() + @);", "let a = [xs].partition(bad);", "let a = [xs].max_by(|y| y.len() + @);", "[xs].each(|y| { two(y, @); });", "let a = [xs].map(|y| y).map(|y| @);",
    "let a = Some(xs).map(|y| y.len() + @);", "let a = Some(xs).and_then(|y| Some(y.len() + @));", "let a = Some(xs).map(worse);", "let a: Result<[Int], Str> = Ok(xs); let b = a.map(|y| y.len() + @);", "let a = Some(xs).or([@]);", "let a = {1: xs}.get(@);", "let a = {1: xs}.get(1).or([@]);", "let a = {1: xs}[@];",
    "let a = xs == [@];", "let a = [xs] < [[@]];", "let a = xs[@];", "let a = xs[@..];", "let a = (xs, 5).0[@];", "assert (xs, @).0.len() > 0;", "assert xs == [@];", "assert xs.len() > 0, f\"{xs}{@}\";",
    "match (xs, @) { (a, 1) => { }, _ => { } }", "match Some(xs) { Some(ys) if ys.len() + @ > 0 => { }, _ => { } }", "match Some(Some(xs)) { Some(Some(ys)) if ys.len() + @ > 0 => { }, _ => { } }", "match ((xs, 1), 2) { ((ys, 1), _) if @ > 5 => { }, _ => { @; } }", "match Some(xs) { Some(ys) => { @; }, _ => { } }", "match (xs, [xs]) { (a, [b]) => { @; }, _ => { } }",
    "match E::V(xs, 1) { E::V(a, b) if @ > 7 => { }, E::V(a, _) => { @; }, _ => { } }", "if let Some(ys) = Some(xs) { @; }", "if let Some((ys, 1)) = Some((xs, 1)) { @; }", "let (a, b) = (xs, @);", "let Some(a) = Some(xs) else { return 1; }; @;",
    "for y in [xs] { @; }", "for y in [xs, xs] { two(y, @); }", "for (a, b) in [(xs, 1)] { @; }", "for (k, v) in {1: xs} { @; }", "for p in {1: xs} { @; }", "for y in xs { @; }", "for y in xs + [@] { }", "for y in [[xs]] { for z in y { for w in z { @; } } }", "for c in str(xs) { @; }",
    "let mut q = [xs]; while let Some(y) = q.pop() { @; }", "let mut q = [xs]; while let Some(y) = { @; q.pop() } { }", "let mut n = 0; while two(xs, @) < 0 && n < 2 { n += 1; }",
    "let r2 = R { a: xs, b: 1 }; let a = R { ..r2, b: @ };", "let mut ys = xs; @;", "let mut ys = [xs]; ys[@] = xs;", "let mut ys = [xs]; ys[0] = xs + [@];", "let mut ys = [xs]; ys.push([@]);", "let mut ys = {1: xs}; ys.insert(two(xs, 1), [@]);", "let mut ys = [[1]]; ys[0] += xs + [@];", "let mut ys = [xs]; ys[0].push(@);", "let mut ys = [xs]; ys.insert(0, xs + [@]);",
    "let g = |a: [Int], b: Int| a.len() + b; g(xs, @);", "let g = |a: [Int], b: Int| { let c = a; two(c, @) }; g(xs, 1);", "let g = |b: Int| two(xs, b); g(@);", "let k = try { two(xs, [0][3]) }; let a = (xs, @);", "let k = try { let k = try { (xs, [0][3]) }; two(xs, @) };", "let a = { let z = xs; (z, @) };",
    "let a = if xs.len() > 0 { (xs, @) } else { (xs, 1) };", "let a = [xs, xs].par_map(|y| y.len() + @);", "let a = (xs, [1].par_map(|k| k + @));", "let j: Json = xs; let a = [j, @];", "let a = xs.to_json() + str(@);", "let a = {a: xs, b: @};", "let a = two(xs, two(xs, two(xs, @)));", "print((xs, @).1);", "let a = loop { two(xs, @); break xs; };", "let a = loop { break (xs, @); };",
    "let a = [@, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, two(xs, @)];",
];
const WAYS: &[(&str, &str, &str)] = &[
    ("no jump", "if i >= 0 { 1 } else { 1 }", "$"),
    ("continue", "if i >= 0 { continue 'turn; } else { 1 }", "$"),
    ("break of a loop with a value", "if i >= 0 { break 'v xs.len(); } else { 1 }", "let v = 'v: loop { $ break 1; };"),
    ("break of a loop with the list", "if i >= 0 { break 'v xs; } else { 1 }", "let v = 'v: loop { $ break [1]; };"),
    ("return", "if i >= 0 { return 1; } else { 1 }", "way(xs, i);"),
    ("? of a function", "[1].get(5)?", "way(xs, i);"),
    ("return with ensures", "if i >= 0 { return 1; } else { 1 }", "way(xs, i);"),
    ("return of a lambda", "if i >= 0 { return 1; } else { 1 }", "let v = [1].map(|q| -> Int { $ 1 });"),
    ("error in try", "[0][3]", "let r = try { $ 1 };"),
    ("error in try, then return", "[0][3]", "let r = try { way(xs, i) };"),
];

pub fn main() {
    let (mut refused, mut ran, mut slow, mut wrong, mut why) = (0, 0, 0, 0, std::collections::BTreeMap::new());
    for place in PLACES {
        for (name, jump, way) in WAYS {
            let body = place.replace('@', &format!("({jump})"));
            let more = match *name {
                "return" | "error in try, then return" => format!("fn way(xs: [Int], i: Int) -> Int {{ {body} 1 }}"),
                "return with ensures" => format!("fn way(xs: [Int], i: Int) -> Int ensures result + xs.len() > 0 {{ {body} 1 }}"),
                "? of a function" => format!("fn way(xs: [Int], i: Int) -> Option<Int> {{ {body} Some(1) }}"),
                _ => String::new(),
            };
            let source = format!("struct R {{ a: [Int], b: Int }}\nenum E {{ V([Int], Int), W }}\nfn two(a: [Int], b: Int) -> Int {{ a.len() + b }}\nfn bad(a: [Int]) -> Bool {{ [0][3] > 0 }}\nfn worse(a: [Int]) -> Int {{ [0][3] }}\n{more}
let mut xs = (0..{ITEMS}).map(|x| x);\n'turn: for i in 0..30 {{\n  xs.push(i);\n  {}\n}}\nxs.len()", way.replace('$', &body));
            let program = match tanda_syntax::parse(&source).and_then(|t| tanda_check::check(&t, &source)) {
                Ok(p) => p,
                Err(e) => { refused += 1; *why.entry(format!("{} {}", e[0].code, e[0].msg)).or_insert(0) += 1; if *name == "no jump" && !place.contains("bad") && !place.contains("worse") { println!("  REFUSED {place}: {} {}", e[0].code, e[0].msg) } continue }
            };
            LARGE.store(0, Ordering::Relaxed);
            let result = run_counted(&program, &Memory::default(), &Limits::default()).0;
            let large = LARGE.load(Ordering::Relaxed);
            ran += 1;
            match result {
                Ok(Value::Int(n)) if n == ITEMS as i64 + 30 => {}
                Err(e) if e.code == "R002" && !name.contains("try") && (place.contains("bad") || place.contains("worse") || place.contains("[@]") || *name == "no jump") => { continue }
                other => { wrong += 1; println!("  OTHER RESULT [{name}] {place}: {:?}", other.map_err(|e| e.to_string())); }
            }
            // The place itself may copy, as it does without a jump. One copy a turn more than that is one too many.
            if *name == "no jump" { why.insert(format!("~{place}"), large); }
            let own = why.get(&format!("~{place}")).copied().unwrap_or(0);
            if *name != "no jump" && large >= own.max(8) + 20 { slow += 1; println!("  COPIES {large}, without the jump {own} [{name}] {place}"); }
        }
    }
    println!("RESULT copies: {ran} programs ran, {refused} refused, OTHER RESULT {wrong}, with copies {slow}");
    for (k, v) in why.iter().filter(|(k, _)| !k.starts_with('~')) { println!("  refused {v}: {}", k.chars().take(160).collect::<String>()); }
    for (k, v) in why.iter().filter(|(k, v)| k.starts_with('~') && **v > 28) { println!("  without a jump {v} large pieces: {k}"); }
}
