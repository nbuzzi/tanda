//! Whole programs, as agents write them for real tasks.
mod common;
use common::ok;

#[test]
fn whole_programs() {
    for source in [
        // Notes that are still open, by file
        r#"let mut out = [];
for f in files("**/*.{rs,py}") {
    for (i, line) in read(f.path).lines().enumerate() {
        if line.contains("TODO") {
            out.push({file: f.path, line: i + 1, text: line.trim()});
        }
    }
}
out.sort_by(|r| (r.file, r.line))"#,
        // Prices in a file of settings
        r#"needs write("data")
struct Item { id: Int, name: Str, price: Float, tags: [Str], note: Option<Str> }
let mut items = read("data/items.json").json::<[Item]>();
let mut changed = 0;
for i in 0..items.len() {
    if items[i].tags.contains("sale") && items[i].price > 10 {
        items[i].price = (items[i].price * 0.9 * 100).round().float() / 100;
        changed += 1;
    }
}
write("data/items.json", items.to_json_pretty());
f"{changed} of {items.len()} changed""#,
        // Sales by country
        r#"struct Sale { country: Str, amount: Float, year: Int }
let sales: Vec<Sale> = read("sales.csv").csv();
let totals = sales
    .iter()
    .filter(|s| s.year == 2024)
    .group_by(|s| s.country)
    .pairs()
    .map(|(country, rows)| {country, total: rows.map(|r| r.amount).sum(), count: rows.len()})
    .sort_by(|r| -r.total);
totals.take(3)"#,
        // A summary of a log with a regex
        r#"let mut levels: HashMap<String, i64> = HashMap::new();
let mut slow = vec![];
for line in read("app.log").lines() {
    let Some(m) = line.captures(r"^(\S+) (\w+) (.*?)(\d+)ms") else { continue; };
    levels.insert(m[2], levels.get(m[2]).unwrap_or(0) + 1);
    if m[4].int() > 500 { slow.push((m[1], m[4].int())); }
}
for (level, n) in levels.iter() { println!("{level}: {n}"); }
slow.len()"#,
        // Packages of a repository
        r#"needs exec("git"), write("CHANGELOG.md")
fn commits(since: Str) -> [{hash: Str, title: Str}] {
    exec("git", ["log", f"--since={since}", "--format=%h%x09%s"]).out.lines()
        .filter_map(|l| l.split_once("\t").map(|(hash, title)| {hash, title}))
}
let all = commits("2024-03-01");
let fixes = all.filter(|c| c.title.lower().starts_with("fix"));
write("CHANGELOG.md", fixes.map(|c| f"- {c.title} ({c.hash})").join("\n") + "\n");
fixes.len()"#,
        // An answer of a service
        r#"needs net("api.example.com"), env("TOKEN")
let token = env("TOKEN").expect("set TOKEN");
let r = post("https://api.example.com/v1/items", ({name: "a", tags: ["x", "y"], n: 1}).to_json(), {"Authorization": f"Bearer {token}"});
let data = r.body.json();
if data.error.is_null() { data.items.list().map(|i| {id: i.id.int(), name: i.name.str()}) } else { fail(data.error.message.str()) }"#,
        // Settings changed in place
        r#"needs write
let mut done = [];
for path in files("services/*/package.json").map(|f| f.path) {
    let mut p = read(path).json();
    if p.get("scripts").is_none() { continue; }
    p.version = "2.0.0";
    p.scripts.test = "run test";
    p["keywords"] = ["a", "b"];
    write(path, p.to_json_pretty() + "\n");
    done.push(path);
}
done"#,
        // Errors that are handled
        r#"let results = files("*.json").map(|f| (f.path, try { read(f.path).json() }));
let broken = results.filter(|(_, r)| r.is_err()).map(|(p, r)| {
    match r { Ok(_) => p, Err(e) => f"{p}: {e}" }
});
if broken.is_empty() { "all fine" } else { broken.join("\n") }"#,
        // A tree with enums
        r#"enum Token { Num(Float), Op(Str), Open, Close }
fn tokens(s: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.matches("[0-9.]") { num += c; continue; }
        if !num.is_empty() { out.push(Token::Num(num.float())); num = ""; }
        match c {
            "(" => out.push(Token::Open),
            ")" => out.push(Token::Close),
            "+" | "-" | "*" | "/" => out.push(Token::Op(c)),
            " " => {}
            other => panic!("unexpected {other}"),
        }
    }
    if num.len() > 0 { out.push(Token::Num(num.float())); }
    out
}
fn sum(ts: [Token]) -> Float {
    let mut total = 0.0;
    for t in ts {
        total += match t { Token::Num(n) => n, Token::Op(_) | Token::Open | Token::Close => 0 };
    }
    total
}
test "sum" { assert_eq!(sum(tokens("1 + (2.5)")), 3.5); }
sum(tokens("1 + 2"))"#,
        // Main in the way of Rust
        r#"use std::collections::HashMap;
const LIMIT: usize = 3;
fn count(text: &str) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for w in text.split_whitespace() {
        m.insert(w.to_lowercase(), m.get(w.to_lowercase()).unwrap_or(0) + 1);
    }
    m
}
fn main() {
    let counts = count(&read("a.txt"));
    let mut pairs: Vec<(String, usize)> = counts.into_iter().collect();
    pairs = pairs.sort_by(|(_, n)| -n);
    for (w, n) in pairs.iter().take(LIMIT) {
        println!("{:>5} {}", n, w);
    }
}"#,
        // Loops and state
        r#"fn collatz(n: Int) -> [Int] requires n > 0 ensures result.last() == Some(1) {
    let mut n = n;
    let mut out = [n];
    while n != 1 {
        n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
        out.push(n);
    }
    out
}
let best = (1..30).map(|n| (n, collatz(n).len())).max_by(|(_, len)| len)?;
f"{best.0} takes {best.1} steps, on average {(1..30).map(|n| collatz(n).len()).sum().float() / 29:.2}""#,
        // Two tables joined
        r#"struct User { id: Int, name: Str }
struct Order { user: Int, total: Float }
let users = read("users.csv").csv::<User>().map(|u| (u.id, u.name)).to_map();
let orders = read("orders.csv").csv::<Order>();
let mut per_user = {:};
for o in orders {
    let name = users.get(o.user).or("unknown");
    let old = per_user.get(name).or((0, 0.0));
    per_user[name] = (old.0 + 1, old.1 + o.total);
}
per_user.pairs().map(|(name, (n, total))| {name: name, n: n, mean: total / n.float()})"#,
    ] {
        ok(source);
    }
}
