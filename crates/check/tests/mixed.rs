//! Programs put together at random from parts of good ones. Most are refused. One that is accepted has to be sound, and has to run
//! without a value of the wrong type. TANDA_MIXED sets how many are tried, and TANDA_SEED which ones.
mod common;
use common::{holds, run, sound};
use std::panic::catch_unwind;

const PARTS: &[&str] = &[
    "struct A { n: Int fn up(mut self, by: Int) -> Int { if by == 0 { return 0; } self.n += by; self.n } fn get(self) -> Int { self.n } }\nlet mut a = A { n: 1 }; a.up(2) + a.get()",
    "interface S { fn put(mut self, x: Str) -> Int; fn name(self) -> Str { \"s\" } }\nstruct A: S { xs: [Str] fn put(mut self, x: Str) -> Int { self.xs.push(x); self.xs.len() } }\nstruct B: S { t: Str fn put(mut self, x: Str) -> Int { self.t += x; 0 } fn name(self) -> Str { self.t } }\nfn f<T: S>(s: T) -> Str { s.name() }\nlet mut ss: [S] = [A { xs: [] }, B { t: \"q\" }]; ss[1].put(\"z\"); ss.map(|s| f(s))",
    "interface R<T> { fn all(self) -> [T]; fn first(self) -> Option<T> { self.all().get(0) } }\nstruct L<T>: R<T> { xs: [T] fn all(self) -> [T] { self.xs } }\nlet r: R<Int> = L { xs: [1, 2] }; (r.first(), L { xs: [\"a\"] }.first())",
    "struct Page<T> { items: [T], total: Int }\nfn page<T>(items: [T], n: Int = 2) -> Page<T> { Page { items: items.take(n), total: items.len() } }\nlet p = page([1, 2, 3]); page([\"a\"]).items.len() + p.total",
    "fn top<T: Ordered>(xs: [T]) -> Option<T> { let mut b = None; for x in xs { b = match b { Some(y) if y > x => Some(y), _ => Some(x) }; } b }\ntop([3, 1, 2])",
    "enum Found<T> { One(T), Many([T]), Nothing }\nfn look<T>(xs: [T], f: fn(T) -> Bool) -> Found<T> { let hits = xs.filter(f); if hits.is_empty() { Found::Nothing } else { Found::Many(hits) } }\nmatch look([1, 2], |n| n > 1) { Found::One(n) => n, Found::Many(ns) => ns.len(), Found::Nothing => 0 }",
    "fn count<K: Key, V>(xs: [V], f: fn(V) -> K) -> {K: Int} { let mut m = {:}; for x in xs { m[f(x)] = m.get(f(x)).or(0) + 1; } m }\ncount([\"a\", \"bb\"], |s| s.len())",
    "fn add<T: Number>(a: T, b: T) -> T { a * 2 + b }\nadd(1, 2); add(1.5, 2)",
    "struct Row { name: Str, size: Int }\nlet rows = [Row { name: \"a\", size: 1 }, {size: 2, name: \"b\"}];\nrows.filter(|r| r.size > 1).map(|r| r.name)",
    "struct Row { name: Str, size: Int }\nfn big(rows: [Row], min: Int) -> [Row] requires min >= 0 ensures result.len() >= 0 { rows.filter(|r| r.size >= min).sort_by(|r| -r.size) }\nbig([], 1).len()",
    "enum S { C(Float), B(Float, Int), E }\nlet s = S::B(1, 2);\nmatch s { S::C(r) => r, S::B(a, b) => a * b, S::E => 0 }",
    "let mut m = {:}; for w in \"a b a\".words() { m[w] = m.get(w).or(0) + 1; } m.pairs()",
    "let mut xs = []; for i in 0..3 { xs.push(i); xs[0] += 1; } let ys = xs; ys.push(2.5); (xs, ys[1..])",
    "let j = \"{\\\"a\\\": [1, \\\"x\\\"]}\".json(); let k: Json = {a: 1, b: [j.a[0], None]}; for x in j.a { print(x == k.b); } j.a.list().map(|x| str(x))",
    "fn f(x: Option<Int>) -> Option<Float> { let y = x?; Some(y + 1.5) }\n[f(None), f(Some(1))].filter_map(|x| x)",
    "let f = |a, b| a + b; let g = |x| x.len(); (f(1, 2), g(\"abc\"))",
    "let mut n = 0; while n < 5 { n += 1; if n == 3 { continue; } if n > 4 { break; } } let t = (n, \"a\"); t.0",
    "let r = try { [1, 2].get(7)? }; match r { Ok(x) => x, Err(e) => e.len() }",
    "fn f(n: Int) -> Str { let s = \"a\" + { return \"b\"; } + str(n); for i in 0..n { let t = [i] + { continue; }; let b = i < { break; }; } s[{ return s; }..] } f(2) + (if true { \"c\" } else { fail(\"no\") })",
    "let x = if let Some(v) = [1].first() { v } else { 2.5 }; f\"{x:.2}\" + \"!\"",
    "let p = [(\"a\", 1), (\"b\", 2)].to_map(); let q = p.values().fold(0.5, |a, b| a + b); q < 3 && p.has(\"a\")",
    "const A = [1, 2]\nlet s = A.map(|x| {k: x, v: [x]}); s[0].v[0] + s.map(|t| t.k).max().or(0)",
    "let o: Option<{a: Int, b: Str}> = \"{\\\"a\\\": 1, \\\"b\\\": \\\"c\\\"}\".json(); o.map(|r| r.a).or(1)",
    "let fs = [|x: Int| x, |x| x * 2]; fs.map(|h| h(3)).sum()",
    "[[1], [2, 3]].flatten().enumerate().map(|(i, x)| { let y = i * x; y - 1 }).unique().rev()",
    "let mut r = {a: [1], b: {c: \"x\"}}; r.a.push(2); r.b.c += \"y\"; r.a[-1] = 5; let z = {b: r.b, a: r.a}; r == z",
    "needs lib(\"a\")\nextern \"a\" { fn sum(x: i32, y: f64) -> f64; fn text(s: cstr) -> cstr; fn fill(out: out bytes, from: in bytes); fn at() -> ptr; }\nlet mut r = {b: \"ab\".bytes(), n: 1}; let old = r.b; fill(r.b, old); let p = at(); (sum(r.n, 2), text(\"a\").or(\"\"), r.b == old, p == Ptr::NULL, r.b.len())",
    "let mut xs = [Some(1), None, Some(3)]; let mut s = 0; while let Some(x) = xs.pop() { if let Some(n) = x { s += n; } if s > 3 { break; } } (s, xs.len())",
    "fn pad(t: Str, n: Int = 2, with: [Str] = [\"-\"]) -> Str { t + with[0].repeat(n) }\n[pad(\"a\"), \"b\".pad(1), pad(\"c\", 3, [\"+\"])].join(\"\")",
    "let mut n = 0; let r = 'a: loop { let s = loop { n += 1; if n > 5 { break 'a (n, [\"x\"]); } if n % 2 == 0 { break f\"{n}\"; } }; if s == \"9\" { break (0, []); } }; r.1.len() + r.0",
    "let mut out = [\"\"]; 'a: for w in [\"ab\", \"c\"] { for c in w { for i in 0..3 { if i == 1 { continue 'a; } if c == \"c\" { break 'a; } out.push(c + w); } } } out",
    "let u = [3, 1, 2].sort_by(|x| (x % 2, x)).group_by(|x| x > 1); u[true].zip(0..2)",
];

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Words, numbers, texts and signs, with the spaces after them
fn words(source: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = source.char_indices().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < chars.len() {
        let start = i;
        let c = chars[i].1;
        i += 1;
        if c == '"' {
            while i < chars.len() && chars[i].1 != '"' {
                i += if chars[i].1 == '\\' { 2 } else { 1 };
            }
            i += 1;
        } else if c.is_alphanumeric() || c == '_' {
            while i < chars.len() && (chars[i].1.is_alphanumeric() || chars[i].1 == '_') {
                i += 1;
            }
        }
        while i < chars.len() && chars[i].1.is_whitespace() {
            i += 1;
        }
        let end = chars.get(i).map_or(source.len(), |c| c.0);
        out.push(&source[chars[start].0..end]);
    }
    out
}

/// From one opening bracket or word to where it ends, so that whole expressions move.
fn piece(words: &[&str], from: usize) -> usize {
    let mut depth = 0i32;
    for (i, w) in words.iter().enumerate().skip(from) {
        match w.trim() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        if depth <= 0 {
            return if depth < 0 { i } else { i + 1 };
        }
    }
    words.len()
}

/// 1 for each step that went well: parsed, accepted, ran to its end
fn attempt(source: &str) -> (usize, usize, usize) {
    let Ok(tree) = tanda_syntax::parse(source) else { return (0, 0, 0) };
    let p = match tanda_check::check(&tree, source) {
        Ok(p) => p,
        Err(found) => {
            assert!(!found.is_empty() && found.len() <= 10);
            for d in found {
                assert!(!d.msg.contains('\n'), "{}", d.msg);
                for span in [Some(d.span), d.fix.map(|f| f.span)].into_iter().flatten() {
                    assert!(source.get(span.start as usize..span.end as usize).is_some(), "{}: {span:?}", d.msg);
                }
            }
            return (1, 0, 0);
        }
    };
    sound(&p, source);
    // Loops may have no end any more, so it gets a number of steps that is enough for the good ones.
    let Ok(value) = run(&p) else { return (1, 1, 0) };
    assert!(holds(&value, &p.main.result), "{value:?} is not {}", p.main.result);
    (1, 1, 1)
}

#[test]
fn whatever_is_accepted_is_sound() {
    let set = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let count = set("TANDA_MIXED", 4_000) as usize;
    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ set("TANDA_SEED", 0));
    let parts: Vec<Vec<&str>> = PARTS.iter().map(|p| words(p)).collect();
    for p in PARTS {
        // The parts themselves are looked at like everything else.
        let _ = tanda_check::check(&common::parse(p), p);
    }
    let (mut parsed, mut accepted, mut ran) = (0, 0, 0);
    for _ in 0..count {
        let mut program = parts[random.below(parts.len())].clone();
        for _ in 0..1 + random.below(3) {
            let other = &parts[random.below(parts.len())];
            let at = random.below(program.len());
            let end = piece(&program, at);
            let from = random.below(other.len());
            let to = piece(other, from);
            match random.below(4) {
                0 => drop(program.splice(at..end, other[from..to].iter().copied())),
                1 => drop(program.splice(at..at, other[from..to].iter().copied())),
                2 => drop(program.drain(at..end)),
                _ => {
                    let from = random.below(program.len());
                    let to = piece(&program, from);
                    let own: Vec<&str> = program[from..to].to_vec();
                    program.splice(at..end, own);
                }
            }
            if program.is_empty() {
                program = parts[0].clone();
            }
        }
        let source = program.concat();
        let (p, a, r) = catch_unwind(|| attempt(&source)).unwrap_or_else(|_| panic!("the program was\n{source}"));
        (parsed, accepted, ran) = (parsed + p, accepted + a, ran + r);
    }
    println!("{count} tried, {parsed} parsed, {accepted} accepted, {ran} ran to their end");
    assert!(accepted > count / 100, "only {accepted} of {count} were accepted");
}
