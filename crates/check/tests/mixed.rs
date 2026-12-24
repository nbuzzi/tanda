//! Programs put together at random from parts of good ones. Most are refused. One that is accepted has to be sound, and has to run
//! without a value of the wrong type. TANDA_MIXED sets how many are tried, and TANDA_SEED which ones.
mod common;
use common::{holds, run, sound};
use std::panic::catch_unwind;

const PARTS: &[&str] = &[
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
    "struct P { x: Int, tags: [Str] }\nimpl P { fn new(x: Int) -> Self { Self { x, tags: [] } } fn big(self, n: Int) -> Bool { self.x > n } fn add(self, t: Str) -> P { P { x: self.x + 1, tags: self.tags + [t] } } }\nlet p = P::new(2).add(\"a\"); let f = P::big; [p, P::new(0)].filter(|q| q.big(1)).map(|q| q.tags.len()).sum() + if f(p, 1) { 1 } else { p.x }",
    "struct Q { x: Int, y: Int, m: {Str: [Int]} }\nimpl Q { fn up(&mut self, n: Int) -> Int { self.x += n; add(&mut self.m[\"a\"], self.x); self.x } fn with(mut self, n: Int) -> Self { self.up(n); self } }\nfn add(xs: &mut [Int], n: Int) requires n > 0 ensures xs.len() > 0 { xs.push(n); }\nfn swap(a: &mut Int, b: &mut Int) { let t = a; a = b; b = t; }\nlet mut qs = [Q { x: 1, y: 2, m: {\"a\": []} }]; qs[0].up(qs[0].y); swap(&mut qs[0].x, &mut qs[0].y); (try { qs[0].up(1) }, Q::up(&mut qs[-1], 1), qs[0].with(3).x)",
    "enum G { H(Int, [Str]), W }\nimpl G { fn go(&mut self) -> Int { match self { G::H(n, xs) if n > 0 => { n += 1; for s in &mut xs { s += \"!\"; if n == 3 { return n; } } n } _ => 0 } } }\nlet mut gs = [G::H(1, [\"a\"]), G::W]; for g in &mut gs { g.go(); } (gs[0].go(), gs)",
    "let mut m = {\"a\": [1], \"b\": []}; for (i, (k, v)) in m.iter_mut().enumerate() { v.push(i); let n = v.len(); for x in &mut v { x += n; } } let mut o = Some((1, 2)); if let Some((a, b)) = &mut o { a = b; b += 1; } for v in m.values_mut() { v = []; } (m, o)",
    "fn largest<T: PartialOrd>(xs: [T]) -> Option<T> { let mut best = xs.first()?; for x in xs { if x > best { best = x; } } Some(best) }\nfn pair<A, B, F: Fn(A) -> B>(a: A, f: F) -> (A, B) { (a, f(a)) }\nfn trade<T>(a: &mut T, b: &mut T) { let t = a; a = b; b = t; }\nfn count<K>(xs: [K]) -> {K: Int} { let mut m: {K: Int} = {:}; for x in xs { m[x] = m.get(x).or(0) + 1; } m }\nlet mut p = pair(2, |n| [n]); trade(&mut p.0, &mut p.1[0]); (largest([\"a\", \"b\"]), largest::<Int>([]), p, count([1, 1]), [[1]].map(largest))",
    "fn sum<T>(xs: [T], zero: T) -> T { let mut n = zero; for x in xs { n += x * x - -x; } n }\nfn show<T>(x: T) -> Str { f\"{x} \" + str(x) + x.to_json() }\nstruct R { a: Int }\nimpl R { fn with<T>(self, f: fn(Int) -> T, n: T) -> [T] { [f(self.a), n] } }\n(sum([1, 2], 0), sum([0.5], 1), show([Some(1)]), show(\"a\"), R { a: 1 }.with(|x| x == 1, false))",
    "struct V { x: Float, n: [Int] }\nimpl V { fn add(self, o: V) -> V { V { x: self.x + o.x, n: self.n + o.n } } fn mul(self, k: Float) -> V { V { x: self.x * k, n: self.n } } fn neg(self) -> V { self * -1 } }\nenum E { A(V), B }\nimpl E { fn sub(self, n: Int) -> E { match self { E::A(v) => E::A(v * n), E::B => E::B } } }\nlet v = V { x: 1, n: [1] };\nlet mut all = [v, v * 2, -v];\nfor a in &mut all { a += v * 3; a *= 2; }\nlet mut i = 0; all[i] += { i = 1; all[0] + v };\nlet mut e = E::A(all[1]); e -= 2; (all, e, E::B - 1, all.fold(v, |a, b| a + b))",
    "struct W { n: Int, xs: [Int] }\nimpl W { fn hit(&mut self, n: Int) -> Int { self.n -= n; assert self.n > 0; self.n } }\nfn all(ws: &mut [W]) -> Option<Int> { for w in ws { let r = try { for x in &mut w.xs { x += 1; w.n += 10 / x; if x > 5 { return Some(x); } } w.hit(2); [Some(1)].get(w.n)? }; if r.is_err() { w.n = 9; } } None }\nlet mut ws = [W { n: 1, xs: [1, -1] }]; let mut o = Some([1]); let r = try { if let Some(v) = &mut o { v.push(all(&mut ws).or(3)); fail(\"x\") } }; let s = [1, 2].par_map(|n| { let mut t = (n, [n]); try { match &mut t { (a, b) => { a += 1; b.push(a); b[a]; } } }; t }); (ws, o, r, s)",
    "struct N { at: Int, next: Option<Int>, log: [Str] }\nimpl N { fn go(&mut self, by: Int = 1, t: Str = \"a\") -> Int { while let Some(n) = &mut self.next { n -= by; self.log.push(t); if n < 1 { return n; } } self.at } }\nfn more(xs: &mut [Int], n: Int = 2, ys: [Int] = [1]) { xs.push(n); xs.extend(ys); }\nlet mut ns = [N { at: 1, next: Some(3), log: [] }]; let mut g = [[1, 2], [3]]; let r = 'a: loop { for n in &mut ns { n.go(); n.go(2, \"b\"); for row in &mut g { more(&mut row); for x in &mut row { x += 1; if x == 3 { break 'a (x, row.len()); } if x > 3 { continue 'a; } } } } break (0, 0); }; (r, g, ns[0].log)",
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
