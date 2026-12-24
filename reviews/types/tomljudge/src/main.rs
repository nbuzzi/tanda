// levels() of the branch (levels.rs is cut out of toml.rs by the job) against the depth that the parser really builds, also for broken texts.
use std::collections::BTreeMap;
use toml::de::{DeTable, DeValue};
use toml_parser::{decoder::Encoding, parser::{parse_document, EventReceiver}, ErrorSink, Source, Span};
const MAX_LEVELS: usize = 256;
include!("levels.rs");
const NO: usize = 99_999; // refused before the parser
fn said(t: &str) -> usize { levels(t).unwrap_or(NO) }
fn deep(v: &DeValue) -> usize { match v { DeValue::Array(a) => 1 + a.iter().map(|v| deep(v.get_ref())).max().unwrap_or(0), DeValue::Table(t) => table(t), _ => 0 } }
fn table(t: &DeTable) -> usize { 1 + t.iter().map(|(_, v)| deep(v.get_ref())).max().unwrap_or(0) }
struct Rng(u64);
impl Rng { fn n(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; ((self.0 >> 9) % n as u64) as usize } fn of<'a>(&mut self, l: &[&'a str]) -> &'a str { l[self.n(l.len())] } }
const NAMES: [&str; 9] = ["a", "b", "c", "\"x.y\"", "'[z.q]'", "\"{=\"", "1", "\"\\\"]\"", "''"];
const WS: [&str; 5] = ["", "", " ", "\t", "  "];
const LINE: [&str; 5] = ["\n", "\r\n", " # c [[{ a.b = '\n", "\n\n", " #\r\n"];
const SCALAR: [&str; 14] = ["1", "1.5", "-2.5e3", "1979-05-27T07:32:00.999Z", "07:32:00.5", "\"a.b[{\"", "'c.d]}='", "\"\"\"m.n\n[{ = \\\"\"\" \"\"\"", "'''x.y\r\n{[ = '''", "true", "inf", "\"\"", "\"\\u0041.\"", "0xff"];
const ANY: [&str; 24] = ["a", ".", "=", "{", "}", "[", "]", ",", "\n", "\r\n", "\r", " ", "#c.[{\n", "1.2.3", "1", "\"", "'", "\"x.y\"", "'z.='", "\"\"\"", "'''", "a.b.c", "[[", "]]"];
fn key(r: &mut Rng, o: &mut Vec<String>) { for i in 0..1 + r.n(4) { if i > 0 { o.push(r.of(&WS).into()); o.push(".".into()); o.push(r.of(&WS).into()); } o.push(r.of(&NAMES).into()); } }
fn gap(r: &mut Rng, o: &mut Vec<String>) { o.push(if r.n(4) == 0 { r.of(&LINE) } else { r.of(&WS) }.into()); }
fn value(r: &mut Rng, o: &mut Vec<String>, left: usize) {
    match if left == 0 { 0 } else { r.n(3) } {
        1 => { o.push("[".into()); for _ in 0..r.n(4) { gap(r, o); value(r, o, left - 1); gap(r, o); o.push(",".into()); } gap(r, o); o.push("]".into()); }
        2 => { o.push("{".into()); let n = r.n(4); for i in 0..n { gap(r, o); key(r, o); gap(r, o); o.push("=".into()); gap(r, o); value(r, o, left - 1); gap(r, o); if i + 1 < n { o.push(",".into()); } } o.push("}".into()); }
        _ => o.push(r.of(&SCALAR).into()),
    }
}
fn document(r: &mut Rng, headers: bool) -> Vec<String> {
    let mut o = vec![];
    for _ in 0..1 + r.n(5) {
        if headers && r.n(3) == 0 { let two = r.n(2) == 0; o.push(if two { "[[" } else { "[" }.into()); o.push(r.of(&WS).into()); key(r, &mut o); o.push(r.of(&WS).into()); o.push(if two { "]]" } else { "]" }.into()); o.push(r.of(&LINE).into()); }
        else { key(r, &mut o); o.push(r.of(&WS).into()); o.push("=".into()); o.push(r.of(&WS).into()); value(r, &mut o, 4); o.push(r.of(&LINE).into()); }
    }
    o
}
fn main() {
    std::thread::Builder::new().stack_size(1 << 30).spawn(|| {
        let a: Vec<String> = std::env::args().collect(); let (n, mut r) = (a[2].parse::<usize>().unwrap(), Rng(a[3].parse::<u64>().unwrap() * 7919 + 17));
        if a[1] == "judge" {
            let (mut good, mut broken, mut refused, mut more) = (0, 0, 0, 0); let mut less: BTreeMap<(bool, usize), (usize, String)> = BTreeMap::new();
            for i in 0..n {
                let headers = i % 4 == 3; let mut o = document(&mut r, headers);
                if i % 2 == 1 { for _ in 0..1 + r.n(4) { let at = r.n(o.len()); match r.n(4) { 0 => { o.remove(at); if o.is_empty() { o.push("a".into()) } } 1 => o.insert(at, r.of(&ANY).into()), 2 => o[at] = r.of(&ANY).into(), _ => { let b = r.n(o.len()); o.swap(at, b) } } } }
                let mut t: String = o.concat(); if i % 16 == 5 { let mut at = r.n(t.len()); while !t.is_char_boundary(at) { at -= 1 } t.truncate(at); }
                let (tree, errors) = DeTable::parse_recoverable(&t); let (real, said) = (table(tree.get_ref()), said(&t)); let ok = errors.is_empty();
                if ok { good += 1 } else { broken += 1; if i % 2 == 0 { refused += 1 } }
                if ok && said == NO { println!("REFUSED, but toml takes it: {t:?}"); }
                if ok && said > real { more += 1; if more < 4 { println!("MORE than there is: said {said}, real {real}: {t:?}") } }
                let headed = t.lines().any(|l| l.trim_start().starts_with('[')); let real = if headed { real.saturating_sub(8) } else { real };
                if said < real { let e = less.entry((ok, real - said)).or_insert((0, t.clone())); e.0 += 1; if t.len() < e.1.len() { e.1 = t } }
            }
            println!("RESULT judge: {n} texts, {good} valid, {broken} broken ({refused} of them without a change), said more {more}");
            for ((ok, by), (count, t)) in less { println!("  LESS than there is by {by}, {}: {count} times, shortest {t:?}", if ok { "VALID for the parser" } else { "broken" }); }
        } else if a[1] == "guard" {
            // 78 to 84 brackets, a mistake among them, and after that something that `toml` builds very deep
            let k = vec!["k"; 79].join("."); let mut hits = 0; let mut seen: BTreeMap<(usize, usize), (usize, String)> = BTreeMap::new(); let mut any = (0, 0);
            for _ in 0..n {
                let piece = |r: &mut Rng, n: usize| (0..r.n(n)).map(|_| r.of(&["{", "[", "}", "]", "x = 1", "x", "=", ",", " ", "\n", "x.y", "{x = 1", "1", "#\n"])).collect::<String>();
                let (up, down, kind) = (78 + r.n(7), 78 + r.n(7), r.n(3)); let one = |r: &mut Rng, a: &'static str, b: &'static str| if kind == 0 || kind == 2 && r.n(2) == 0 { a } else { b };
                let mut t = String::from("a = "); for _ in 0..up { t += one(&mut r, "[", "{k = "); } let mid = piece(&mut r, 6); t += &mid; for _ in 0..down { t += one(&mut r, "]", "}"); }
                let after = piece(&mut r, 5); let start = r.of(&["= {", "b = {", "{", "b.c = {", "[b]\n= {", "[[b]]\nc = {"]); t += "\n"; t += &after; t += start; t += &format!("{k} = {{").repeat(78); t += "a = 1"; t += &"}".repeat(79);
                let (tree, _) = DeTable::parse_recoverable(&t); let (real, said) = (table(tree.get_ref()), said(&t));
                if real > 420 { any.0 += 1; } if said > 256 { any.1 += 1; }
                if said <= 256 && real > 420 { hits += 1; let e = seen.entry((real / 1000, said / 50)).or_insert((0, String::new())); e.0 += 1; let s = format!("{up} open, {mid:?}, {down} closed, {after:?} {start:?}"); if e.1.is_empty() || s.len() < e.1.len() { e.1 = s } }
            }
            println!("RESULT guard: {n} texts, {} really deeper than 420, {} counted over 256, COUNT TOO SMALL {hits}", any.0, any.1);
            for ((k, s), (count, t)) in seen { println!("  {k}xxx levels, counted about {}: {count} times, shortest {t}", s * 50); }
        } else if a[1] == "edge" {
            // Texts without a mistake around 80 brackets and 80 names, written in every way. What `toml` takes has to be taken.
            let mut count: BTreeMap<(&str, usize, bool, &str), usize> = BTreeMap::new(); let mut wrong = 0;
            for _ in 0..n {
                let size = 76 + r.n(8); let names = |r: &mut Rng, n: usize| (0..n).map(|i| format!("{}{}", if i > 0 { r.of(&[".", ".", " . ", "\t."]) } else { "" }, r.of(&NAMES))).collect::<String>();
                let (kind, t) = match r.n(9) {
                    0 => ("lists", { let mut t = String::from("a = "); for _ in 0..size { t += "["; t += r.of(&["", "1, ", "'[', ", "\n", " # [[{\n", "[], ", "{a.b.c = [1]}, "]); } for _ in 0..size { t += r.of(&["", "\n", ","]); t += "]"; } t }),
                    1 => ("tables in lines", { let mut t = String::from("a = "); for _ in 0..size { t += "{"; t += r.of(&["", "z = 1, ", "z.y = [[]], ", "z = \"{\", "]); t += r.of(&["b", "'b.c'", "\"[\""]); t += " = "; } t += "1"; t += &"}".repeat(size); t }),
                    2 => ("mixed", { let mut t = String::from("a = "); let mut end = String::new(); for _ in 0..size { if r.n(2) == 0 { t += "["; end.insert(0, ']'); } else { t += "{b = "; end.insert(0, '}'); } } t += "1"; t += &end; t }),
                    3 => ("names of a key", format!("{} = 1", names(&mut r, size))),
                    4 => ("names of a key in a table", format!("a = {{b = [{{{} = [1]}}]}}", names(&mut r, size))),
                    5 => ("names of a header", format!("[{}]\nx = 1", names(&mut r, size))),
                    6 => ("names of an array of tables", format!("[[{0}]]\nx = 1\n[[{0}]]\nx = 2", (0..size).map(|_| "'a.b'").collect::<Vec<_>>().join("."))),
                    7 => ("header and key and brackets", format!("[[h.i]]\n[h.i.{}]\n{} = {}1{}", names(&mut r, 70), names(&mut r, 75), "[".repeat(size), "]".repeat(size))),
                    _ => ("many short ones", { let l = [names(&mut r, 1), "a.b.c.d = 1\n".replace("a", "q"), "w = [[[1]], [[2]]]\n".into()]; let i = 1 + r.n(2); (0..200).map(|k| l[i].replacen(['q', 'w'], &format!("k{k}"), 1)).collect() }),
                };
                let (tree, errors) = DeTable::parse_recoverable(&t); let (real, s) = (table(tree.get_ref()), levels(&t)); let ok = errors.is_empty();
                let answer = match s { None => "refused at 80", Some(l) if l > MAX_LEVELS => "refused at 256", _ => "taken" }; *count.entry((kind, size, ok, answer)).or_insert(0) += 1;
                if ok && answer != "taken" && real <= MAX_LEVELS { wrong += 1; if wrong < 4 { println!("REFUSED, but toml takes it, {kind} {size}: {}", t.chars().take(300).collect::<String>()) } }
            }
            println!("RESULT edge: {n} texts, taken by toml and refused by the count: {wrong}");
            for ((kind, size, ok, answer), c) in count { if kind != "many short ones" || !ok { println!("  {kind}, {size}: toml {}, count {answer}: {c}", if ok { "takes it" } else { "refuses it" }); } }
        } else {
            // A piece again and again: does the count stay small while the tree grows?
            let long = vec!["k"; 79].join("."); let mut seen: BTreeMap<(bool, usize), (usize, String)> = BTreeMap::new(); let mut hits = 0;
            for _ in 0..n {
                let mut piece = String::new(); let len = 3 + r.n(5); let at = r.n(len);
                for i in 0..len { piece += if i == at { &long } else { r.of(&["{", "{", "[", "=", "=", ",", "\n", "]", "}", " ", ".", "a", "1", "#\n", "\"x\""]) }; }
                let t = format!("{}{}{}{}", ["", "a = ", "a = [", "a = {"][r.n(4)], piece.repeat(79), r.of(&["", "1", "= 1", "a = 1"]), r.of(&["", "}", "]"]).repeat(79));
                let (tree, errors) = DeTable::parse_recoverable(&t); let (real, said) = (table(tree.get_ref()), said(&t));
                if said <= 256 && real > 420 { hits += 1; let e = seen.entry((errors.is_empty(), real / 1000)).or_insert((0, piece.clone())); e.0 += 1; if piece.len() < e.1.len() { e.1 = piece } }
            }
            println!("RESULT amplify: {n} texts, {hits} with a count of at most 256 and more than 420 real levels");
            for ((ok, k), (count, p)) in seen { println!("  {k}xxx levels, {}: {count} times, 79 times the piece {:?}", if ok { "VALID for the parser" } else { "broken" }, p.replace(&long, "<79 names>")); }
        }
    }).unwrap().join().unwrap();
}
