//! Random programs whose types are known while they are written, so that the checker accepts most of them.
use std::fmt::Write;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    fn one_in(&mut self, n: usize) -> bool { self.below(n) == 0 }
}

#[derive(Clone, PartialEq, Debug)]
enum T { Int, Float, Str, Bool, List(Box<T>), Opt(Box<T>), Res(Box<T>), Tup(Vec<T>), Rec(usize), En(usize), Map(Box<T>, Box<T>), Json, Fun(Box<T>, Box<T>) }
use T::*;
fn b(t: T) -> Box<T> { Box::new(t) }

#[derive(Clone)]
struct Var { name: String, ty: T, mutable: bool }

struct G {
    r: Rng,
    recs: Vec<Vec<(String, T)>>,
    ens: Vec<Vec<(String, Vec<T>)>>,
    funcs: Vec<(String, Vec<T>, T)>,
    vars: Vec<Var>,
    n: usize,
    in_loop: bool,
    /// The result of the function that is written, when `return` may stand here
    ret: Option<T>,
    left: i32,
    /// How many expressions may still be made of others
    size: i32,
}

pub fn program(seed: u64) -> String {
    let mut g = G { r: Rng(seed.wrapping_mul(7919) + 13), recs: vec![], ens: vec![], funcs: vec![], vars: vec![], n: 0, in_loop: false, ret: None, left: 0, size: 0 };
    let mut out = String::from("fn json_of(n: Int) -> Json { if n == 0 { {\"a\": [1, 2]} } else { if n == 1 { [1, \"x\"] } else { if n == 2 { {\"a\": {\"b\": \"t\"}, \"b\": 2} } else { 5 } } } }\n");
    for i in 0..1 + g.r.below(3) {
        let many = if g.r.one_in(4) { 9 + g.r.below(9) } else { 1 + g.r.below(4) };
        let fields: Vec<(String, T)> = (0..many).map(|k| (format!("f{k}"), g.ty(if many > 8 { 0 } else { 2 }))).collect();
        let text: Vec<String> = fields.iter().map(|(n, t)| format!("{n}: {}", g.show(t))).collect();
        let _ = writeln!(out, "struct R{i} {{ {} }}", text.join(", "));
        g.recs.push(fields);
        let vs: Vec<(String, Vec<T>)> = (0..2 + g.r.below(3)).map(|k| { let n = if g.r.one_in(6) { 9 } else { g.r.below(3) }; (format!("V{k}"), (0..n).map(|_| g.ty(1)).collect()) }).collect();
        let text: Vec<String> = vs.iter().map(|(n, ts)| if ts.is_empty() { n.clone() } else { format!("{n}({})", ts.iter().map(|t| g.show(t)).collect::<Vec<_>>().join(", ")) }).collect();
        let _ = writeln!(out, "enum E{i} {{ {} }}", text.join(", "));
        g.ens.push(vs);
    }
    for i in 0..1 + g.r.below(4) {
        let params: Vec<T> = (0..g.r.below(4)).map(|_| g.ty(2)).collect();
        let result = g.ty(2);
        g.vars = params.iter().enumerate().map(|(k, t)| Var { name: format!("p{k}"), ty: t.clone(), mutable: false }).collect();
        g.ret = Some(result.clone());
        g.left = 12;
        g.size = 60;
        let mut body = String::new();
        let n = g.r.below(4);
        g.stmts(n, &mut body, 1);
        let e = g.e(&result, 3);
        let head: Vec<String> = params.iter().enumerate().map(|(k, t)| format!("p{k}: {}", g.show(t))).collect();
        let _ = writeln!(out, "fn g{i}({}) -> {} {{\n{body}  {e}\n}}", head.join(", "), g.show(&result));
        g.funcs.push((format!("g{i}"), params, result));
    }
    g.vars.clear();
    g.ret = None;
    g.left = 40;
    g.size = 160;
    let n = 4 + g.r.below(7);
    g.stmts(n, &mut out, 0);
    let mut all = vec![];
    for v in g.seen() { if !has_fun(&v.ty, &g) { all.push(v.name.clone()); } }
    if all.is_empty() { all.push("1".into()); }
    for v in &all { let _ = writeln!(out, "print({v});"); }
    let _ = writeln!(out, "{}", all[0]);
    out
}

fn has_fun(t: &T, g: &G) -> bool {
    match t {
        Fun(..) => true,
        List(a) | Opt(a) | Res(a) => has_fun(a, g),
        Tup(a) => a.iter().any(|a| has_fun(a, g)),
        Map(_, a) => has_fun(a, g),
        Rec(i) => g.recs[*i].iter().any(|f| has_fun(&f.1, g)),
        En(i) => g.ens[*i].iter().flat_map(|v| &v.1).any(|t| has_fun(t, g)),
        _ => false,
    }
}

impl G {
    fn show(&self, t: &T) -> String {
        match t {
            Int => "Int".into(), Float => "Float".into(), Str => "Str".into(), Bool => "Bool".into(), Json => "Json".into(),
            List(a) => format!("[{}]", self.show(a)),
            Opt(a) => format!("Option<{}>", self.show(a)),
            Res(a) => format!("Result<{}, Str>", self.show(a)),
            Tup(a) => format!("({})", a.iter().map(|a| self.show(a)).collect::<Vec<_>>().join(", ")),
            Rec(i) => format!("R{i}"), En(i) => format!("E{i}"),
            Map(k, v) => format!("{{{}: {}}}", self.show(k), self.show(v)),
            Fun(a, r) => format!("fn({}) -> {}", self.show(a), self.show(r)),
        }
    }
    fn ty(&mut self, depth: usize) -> T {
        let n = if depth == 0 { 10 } else { 30 };
        match self.r.below(n) {
            0..=2 => Int, 3..=7 => Str, 8 => Bool, 9 => Float,
            10..=14 => List(b(self.ty(depth - 1))),
            15..=17 => Opt(b(self.ty(depth - 1))),
            18 => Res(b(self.ty(depth - 1))),
            19..=20 => Tup((0..2 + self.r.below(2)).map(|_| self.ty(depth - 1)).collect()),
            21..=23 if !self.recs.is_empty() => Rec(self.r.below(self.recs.len())),
            24..=25 if !self.ens.is_empty() => En(self.r.below(self.ens.len())),
            26 | 27 => { let k = if self.r.one_in(3) { Int } else { Str }; Map(b(k), b(self.ty(depth - 1))) }
            28 => Json,
            29 if depth > 1 => Fun(b(self.ty(0)), b(self.ty(1))),
            _ => List(b(Str)),
        }
    }
    fn fresh(&mut self) -> String { self.n += 1; format!("v{}", self.n) }
    /// Variables that nothing hides
    fn seen(&self) -> Vec<Var> {
        let mut out: Vec<Var> = vec![];
        for v in self.vars.iter().rev() { if out.iter().all(|o| o.name != v.name) { out.push(v.clone()); } }
        out
    }
    fn data(&self, t: &T) -> bool { // becomes Json without an error of the checker
        match t { Fun(..) => false, List(a) | Opt(a) | Res(a) => self.data(a), Tup(a) => a.iter().all(|a| self.data(a)), Map(k, a) => **k == Str && self.data(a),
            Rec(i) => self.recs[*i].iter().all(|f| self.data(&f.1)), En(i) => self.ens[*i].iter().flat_map(|v| &v.1).all(|t| self.data(t)), _ => true }
    }
    fn ordered(&self, t: &T) -> bool { match t { Int | Str | Bool | Float => true, List(a) => self.ordered(a), Tup(a) => a.iter().all(|a| self.ordered(a)), _ => false } }

    /// Places of this type, from a variable on
    fn places(&mut self, want: Option<&T>, change: bool) -> Vec<(String, T)> {
        let mut out = vec![];
        for v in self.seen() { if !change || v.mutable { self.along(v.name.clone(), &v.ty, want, change, 3, &mut out); } }
        out
    }
    fn along(&mut self, at: String, ty: &T, want: Option<&T>, change: bool, depth: usize, out: &mut Vec<(String, T)>) {
        if want.is_none_or(|w| w == ty) { out.push((at.clone(), ty.clone())); }
        if depth == 0 { return; }
        match ty {
            Rec(i) => for (n, t) in self.recs[*i].clone() { self.along(format!("{at}.{n}"), &t, want, change, depth - 1, out); },
            Tup(ts) => for (i, t) in ts.iter().enumerate() { self.along(format!("{at}.{i}"), t, want, change, depth - 1, out); },
            List(t) => { let i = self.index(); self.along(format!("{at}[{i}]"), t, want, change, depth - 1, out); }
            Map(k, t) => { let k = self.key(k); self.along(format!("{at}[{k}]"), t, want, change, depth - 1, out); }
            _ => {}
        }
    }
    /// A variable of this type, without a path, so that looking for places ends
    fn plain(&mut self, t: &T, other: &str) -> String {
        let v: Vec<_> = self.seen().into_iter().filter(|v| v.ty == *t).collect();
        if v.is_empty() { other.into() } else { v[self.r.below(v.len())].name.clone() }
    }
    fn index(&mut self) -> String {
        match self.r.below(12) { 0..=5 => "0".into(), 6..=7 => "-1".into(), 8 => "1".into(), 9 => "2".into(), _ => self.plain(&Int, "3") }
    }
    fn key(&mut self, k: &T) -> String {
        if self.r.one_in(8) { return self.plain(k, if *k == Int { "7" } else { "\"no\"" }); }
        if *k == Int { format!("{}", self.r.below(3)) } else { format!("\"{}\"", ["a", "b", "k"][self.r.below(3)]) }
    }

    fn block(&mut self, n: usize, value: Option<&T>, depth: usize) -> String {
        let mark = self.vars.len();
        let mut s = String::from("{ ");
        self.stmts(n, &mut s, 9);
        if let Some(t) = value { let e = self.e(t, depth); s += &e; }
        self.vars.truncate(mark);
        s + " }"
    }

    fn stmts(&mut self, n: usize, out: &mut String, level: usize) {
        for _ in 0..n {
            if self.left <= 0 { return; }
            self.left -= 1;
            let s = self.stmt();
            if level < 2 { let _ = writeln!(out, "{}{s}", "  ".repeat(level)); } else { *out += &s; *out += " "; }
        }
    }

    fn stmt(&mut self) -> String {
        match self.r.below(40) {
            0..=9 => self.let_(),
            10..=16 => { // assignment
                let p = self.places(None, true);
                if p.is_empty() { return self.let_(); }
                let (at, ty) = p[self.r.below(p.len())].clone();
                let op = match ty { Int => ["=", "+=", "-=", "*="][self.r.below(4)], Float | Str | List(_) if self.r.below(3) > 0 => "+=", _ => "=" };
                let e = self.e(&ty, 2);
                format!("{at} {op} {e};")
            }
            17..=22 => { // a builtin that changes
                let p: Vec<_> = self.places(None, true).into_iter().filter(|p| matches!(p.1, List(_) | Map(..) | Json)).collect();
                if p.is_empty() { return self.let_(); }
                let (at, ty) = p[self.r.below(p.len())].clone();
                match &ty {
                    List(t) => match self.r.below(8) {
                        0..=3 => { let e = self.e(t, 2); format!("{at}.push({e});") }
                        4 => format!("{at}.pop();"),
                        5 => { let (i, e) = (self.index(), self.e(t, 1)); format!("{at}.insert({i}, {e});") }
                        6 => { let i = self.index(); format!("{at}.remove({i});") }
                        _ => { let e = self.e(&ty, 2); format!("{at}.extend({e});") }
                    },
                    Map(k, t) => match self.r.below(4) {
                        0 => { let k = self.key(k); format!("{at}.remove({k});") }
                        1 => { let (k, e) = (self.key(k), self.e(t, 2)); format!("{at}.insert({k}, {e});") }
                        _ => { let (k, e) = (self.key(k), self.e(t, 2)); format!("{at}[{k}] = {e};") }
                    },
                    _ => { let e = self.e(&Json, 2); let k = ["a", "b"][self.r.below(2)];
                        match self.r.below(4) { 0 => format!("{at}.set(\"{k}\", {e});"), 1 => format!("{at}.remove(\"{k}\");"), 2 => format!("{at}[\"{k}\"] = {e};"), _ => format!("{at}[0] = {e};") } }
                }
            }
            23..=26 => { // for
                let n = 1 + self.r.below(3);
                let (outer, mark) = (std::mem::replace(&mut self.in_loop, true), self.vars.len());
                let head = match self.r.below(5) {
                    0 | 1 => { let v = self.fresh(); let to = self.r.below(4); self.vars.push(Var { name: v.clone(), ty: Int, mutable: false }); format!("for {v} in 0..{to}") }
                    2 | 3 => {
                        let t = self.ty(1);
                        let l = self.e(&List(b(t.clone())), 1);
                        let v = self.fresh();
                        match &t {
                            Tup(ts) if self.r.one_in(2) => { let mut names = vec![]; for t in ts { let v = self.fresh(); names.push(v.clone()); self.vars.push(Var { name: v, ty: t.clone(), mutable: false }); }
                                format!("for ({}) in ({l})", names.join(", ")) }
                            _ => { self.vars.push(Var { name: v.clone(), ty: t, mutable: false }); format!("for {v} in ({l})") }
                        }
                    }
                    _ => {
                        let t = self.ty(1);
                        let l = self.e(&Map(b(Str), b(t.clone())), 1);
                        let (k, v) = (self.fresh(), self.fresh());
                        self.vars.push(Var { name: k.clone(), ty: Str, mutable: false }); self.vars.push(Var { name: v.clone(), ty: t, mutable: false });
                        format!("for ({k}, {v}) in ({l})")
                    }
                };
                let body = self.block(n, None, 0);
                self.vars.truncate(mark);
                self.in_loop = outer;
                format!("{head} {body}")
            }
            27 => { let c = self.e(&Bool, 1); let v = self.fresh(); let outer = std::mem::replace(&mut self.in_loop, true); let body = self.block(2, None, 0); self.in_loop = outer;
                format!("let mut {v} = 0; while ({c}) && {v} < 3 {{ {v} += 1; {body} }}") }
            28..=30 => { let c = self.e(&Bool, 2); let (n, m) = (1 + self.r.below(2), self.r.below(3)); let a = self.block(n, None, 0);
                if m == 0 { format!("if ({c}) {a}") } else { let b = self.block(m, None, 0); format!("if ({c}) {a} else {b}") } }
            31..=33 => { let n = 1 + self.r.below(3); let v = self.fresh(); let t = self.ty(1); let body = self.block(n, Some(&t), 2);
                self.vars.push(Var { name: v.clone(), ty: Res(b(t.clone())), mutable: false }); format!("let {v}: Result<{}, Str> = try {body};", self.show(&t)) }
            34 => { let t = [Int, Str, List(b(Str)), List(b(Int))][self.r.below(4)].clone(); let (x, y, m) = (self.e(&t, 1), self.e(&t, 1), self.e(&Str, 2)); let op = ["==", "!=", "<"][self.r.below(3)]; format!("assert ({x}) {op} ({y}), {m};") }
            35 if self.in_loop => { let c = self.e(&Bool, 1); let w = ["break", "continue"][self.r.below(2)]; format!("if ({c}) {{ {w}; }}") }
            36 if self.ret.is_some() => { let c = self.e(&Bool, 1); let t = self.ret.clone().unwrap(); let e = self.e(&t, 2); format!("if ({c}) {{ return {e}; }}") }
            37 => { let t = self.ty(1); if has_fun(&t, self) { return self.let_(); } let e = self.e(&t, 2); format!("print({e});") }
            38 => { let t = self.ty(1); let e = self.e(&t, 2); format!("let _ = {e};") }
            _ => self.let_(),
        }
    }

    fn let_(&mut self) -> String {
        let t = self.ty(2);
        let mut e = self.e(&t, 3);
        if let (Tup(ts), true) = (&t, self.r.one_in(3)) {
            let names: Vec<String> = ts.iter().map(|_| self.fresh()).collect();
            for (n, t) in names.iter().zip(ts) { self.vars.push(Var { name: n.clone(), ty: t.clone(), mutable: false }); }
            return format!("let ({}): {} = {e};", names.join(", "), self.show(&t));
        }
        let mutable = self.r.below(3) > 0;
        let name = match self.vars.last() { Some(v) if self.r.one_in(12) && !v.name.starts_with('p') => v.name.clone(), _ => self.fresh() };
        if self.r.one_in(6) { let v = self.seen(); if let Some(v) = v.iter().find(|v| v.ty == t) { e = v.name.clone(); } }
        self.vars.push(Var { name: name.clone(), ty: t.clone(), mutable });
        format!("let {}{name}: {} = {e};", if mutable { "mut " } else { "" }, self.show(&t))
    }

    /// The body of a lambda with these parameters
    fn lambda(&mut self, params: &[T], result: &T, depth: usize) -> String {
        let mark = self.vars.len();
        let (vars, l, r) = (self.vars.clone(), std::mem::replace(&mut self.in_loop, false), self.ret.take());
        self.vars.iter_mut().for_each(|v| v.mutable = false);
        let mut names = vec![];
        for t in params { let v = self.fresh(); names.push(format!("{v}: {}", self.show(t))); self.vars.push(Var { name: v, ty: t.clone(), mutable: false }); }
        let body = if self.r.one_in(3) { let n = 1 + self.r.below(2); self.block(n, Some(result), depth.saturating_sub(1)) } else { let e = self.e(result, depth.saturating_sub(1)); format!("({e})") };
        (self.vars, self.in_loop, self.ret) = (vars, l, r);
        self.vars.truncate(mark);
        format!("|{}| {body}", names.join(", "))
    }

    fn leaf(&mut self, t: &T) -> String {
        if self.r.below(3) > 0 {
            let p = self.places(Some(t), false);
            if !p.is_empty() { return p[self.r.below(p.len())].0.clone(); }
        }
        match t {
            Int => { let n = if self.r.one_in(20) { 7 } else { 6 }; ["0", "1", "2", "3", "7", "-1", "9223372036854775807"][self.r.below(n)].into() }
            Float => ["0.0", "1.5", "-2.25", "100.0"][self.r.below(4)].into(),
            Str => { let s = ["\"\"", "\"a\"", "\"b\"", "\"xyz\"", "\"añ€\"", "\"hello world\""][self.r.below(6)]; if self.r.one_in(2) { format!("({s} + str({}))", self.r.below(9)) } else { s.into() } }
            Bool => ["true", "false"][self.r.below(2)].into(),
            List(a) => { let n = self.r.below(3); if n == 0 { return format!("(try {{ let e: {} = []; e }}).or([])", self.show(t)); } let a: Vec<_> = (0..n).map(|_| self.leaf(a)).collect(); format!("[{}]", a.join(", ")) }
            Opt(a) => if self.r.one_in(4) { "None".into() } else { format!("Some({})", self.leaf(a)) },
            Res(a) => if self.r.one_in(4) { let s = self.leaf(&Str); format!("Err({s})") } else { format!("Ok({})", self.leaf(a)) },
            Tup(a) => { let a: Vec<_> = a.clone().iter().map(|a| self.leaf(a)).collect(); format!("({})", a.join(", ")) }
            Rec(i) => { let f: Vec<_> = self.recs[*i].clone().iter().map(|(n, t)| format!("{n}: {}", self.leaf(t))).collect(); format!("R{i} {{ {} }}", f.join(", ")) }
            En(i) => { let vs = self.ens[*i].clone(); let (n, ts) = &vs[self.r.below(vs.len())]; if ts.is_empty() { return format!("E{i}::{n}"); } let a: Vec<_> = ts.iter().map(|t| self.leaf(t)).collect(); format!("E{i}::{n}({})", a.join(", ")) }
            Map(k, v) => { let e = self.leaf(v); let k = self.key(k); format!("{{{k}: {e}}}") }
            Json => format!("json_of({})", self.r.below(4)),
            Fun(a, r) => { let a = (**a).clone(); self.lambda(&[a], r, 1) }
        }
    }

    fn e(&mut self, t: &T, depth: usize) -> String {
        if depth == 0 || self.r.one_in(4) { return self.leaf(t); }
        let d = depth - 1;
        self.size -= 1;
        if self.size < 0 { return self.leaf(t); }
        // What gives any type
        match self.r.below(34) {
            0 => { let c = self.e(&Bool, d); let (x, y) = (self.e(t, d), self.e(t, d)); return format!("(if ({c}) {{ {x} }} else {{ {y} }})"); }
            1 | 2 => { let n = 1 + self.r.below(2); let s = self.block(n, Some(t), d); return format!("({s})"); }
            3 | 4 => {
                let f: Vec<_> = self.funcs.iter().filter(|f| f.2 == *t).cloned().collect();
                if !f.is_empty() { let (n, ps, _) = f[self.r.below(f.len())].clone(); let a: Vec<_> = ps.iter().map(|p| self.e(p, d)).collect(); return format!("{n}({})", a.join(", ")); }
            }
            5 => { let (o, x) = (self.e(&Opt(b(t.clone())), d), self.e(t, d)); return format!("(try {{ {o} }}).or(None).or({x})"); }
            6 => { let (n, x) = (1 + self.r.below(2), self.e(t, d)); let s = self.block(n, Some(t), d); return format!("(try {s}).or({x})"); }
            7 => { let o = self.e(&Opt(b(t.clone())), d); if self.r.one_in(3) { return format!("({o})?"); } let x = self.e(t, d); return format!("({o}).or({x})"); }
            8 => { let a = self.ty(1); let l = self.e(&List(b(a.clone())), d); let i = self.e(t, d); let f = self.lambda(&[t.clone(), a], t, d); return format!("({l}).fold({i}, {f})"); }
            9 => { let a = self.ty(1); let (o, x) = (self.e(&Opt(b(a.clone())), d), self.e(t, d)); let v = self.fresh();
                let mark = self.vars.len(); self.vars.push(Var { name: v.clone(), ty: a, mutable: false });
                let g = if self.r.one_in(2) { let g = self.e(&Bool, d); format!("Some({v}) if ({g}) => {{ {v}; {x} }}, ") } else { String::new() };
                let y = self.e(t, d); self.vars.truncate(mark); let z = self.e(t, d);
                return format!("(match ({o}) {{ {g}Some({v}) => ({y}), None => ({z}) }})"); }
            10 => { let i = self.r.below(self.ens.len()); let x = self.e(&En(i), d); let mut arms = String::new();
                for (n, ts) in self.ens[i].clone() { let mark = self.vars.len(); let mut names = vec![];
                    for t in &ts { if self.r.one_in(3) { names.push("_".to_string()); } else { let v = self.fresh(); names.push(v.clone()); self.vars.push(Var { name: v, ty: t.clone(), mutable: false }); } }
                    let y = self.e(t, d); self.vars.truncate(mark);
                    arms += &if ts.is_empty() { format!("E{i}::{n} => ({y}), ") } else { format!("E{i}::{n}({}) => ({y}), ", names.join(", ")) }; }
                return format!("(match ({x}) {{ {arms}}})"); }
            11 => { // out of a place that changes
                let p = self.places(Some(&List(b(t.clone()))), true);
                if !p.is_empty() { let at = p[self.r.below(p.len())].0.clone(); if self.r.one_in(2) { let i = self.index(); return format!("{at}.remove({i})"); } let x = self.leaf(t); return format!("{at}.pop().or({x})"); } }
            12 => { let l = self.e(&List(b(t.clone())), d); let i = self.index(); return format!("({l})[{i}]"); }
            13 => { let a = self.ty(0); let f = self.e(&Fun(b(a.clone()), b(t.clone())), 0); let x = self.e(&a, d); let v = self.fresh(); return format!("({{ let {v} = {f}; {v}({x}) }})"); }
            14 if self.in_loop => { let c = self.e(&Bool, d); let x = self.e(t, d); let w = ["break", "continue"][self.r.below(2)]; return format!("(if ({c}) {{ {w} }} else {{ {x} }})"); }
            15 if self.ret.is_some() => { let c = self.e(&Bool, d); let x = self.e(t, d); let rt = self.ret.clone().unwrap(); let y = self.e(&rt, d); return format!("(if ({c}) {{ return {y} }} else {{ {x} }})"); }
            16 => { let r = self.e(&Res(b(t.clone())), d); let x = self.e(t, d); return format!("({r}).or({x})"); }
            _ => {}
        }
        match t {
            Int => match self.r.below(12) {
                0..=3 => { let (x, y) = (self.e(t, d), self.e(t, d)); format!("({x} {} {y})", ["+", "-", "*", "/", "%", "+"][self.r.below(6)]) }
                4 | 5 => { let a = self.ty(1); let l = self.e(&List(b(a)), d); format!("({l}).len()") }
                6 | 7 => { let l = self.e(&Str, d); format!("({l}).len()") }
                8 => { let l = self.e(&List(b(Int)), d); format!("({l}).sum()") }
                9 => { let a = self.ty(1); let l = self.e(&List(b(a.clone())), d); let f = self.lambda(&[a], &Bool, d); format!("({l}).count({f})") }
                10 => { let (x, y) = (self.e(t, d), self.e(t, d)); format!("{}({x}, {y})", ["min", "max"][self.r.below(2)]) }
                _ => { let j = self.e(&Json, d); format!("({j})[\"b\"].int()") }
            },
            Float => match self.r.below(4) { 0 => { let x = self.e(&Int, d); format!("({x}).float()") } 1 => { let x = self.e(t, d); format!("({x}).abs().sqrt()") } _ => { let (x, y) = (self.e(t, d), self.e(t, d)); format!("({x} {} {y})", ["+", "-", "*", "/"][self.r.below(4)]) } },
            Str => match self.r.below(11) {
                0..=2 => { let (x, y) = (self.e(t, d), self.e(t, d)); if self.r.one_in(2) { format!("({x} + {y})") } else { let z = self.leaf(t); format!("({x} + {y} + {z})") } }
                3 | 4 => { let a = self.ty(1); if has_fun(&a, self) { return self.leaf(t); } let x = self.e(&a, d); let y = self.e(t, d); let (p, q) = (self.fresh(), self.fresh()); format!("({{ let {p} = {x}; let {q} = {y}; f\"{{{p}}}-{{{q}}}\" }})") }
                5 => { let x = self.e(&Int, d); format!("str({x})") }
                6 => { let x = self.e(t, d); format!("({x})[0..1]") }
                7 => { let l = self.e(&List(b(Str)), d); format!("({l}).join(\",\")") }
                8 => { let x = self.e(t, d); format!("({x}).upper()") }
                9 => { let j = self.e(&Json, d); format!("str({j})") }
                _ => { let x = self.e(t, d); let y = self.leaf(t); format!("({x}).replace(\"a\", {y})") }
            },
            Bool => match self.r.below(8) {
                0..=2 => { let mut a = self.ty(2); if has_fun(&a, self) { a = Str; } let o = self.ordered(&a); let (x, y) = (self.e(&a, d), self.e(&a, d)); format!("(({x}) {} ({y}))", ["==", "!=", "<", "<=", ">", ">="][self.r.below(if o { 6 } else { 2 })]) }
                3 | 4 => { let (x, y) = (self.e(t, d), self.e(t, d)); format!("(({x}) {} ({y}))", ["&&", "||"][self.r.below(2)]) }
                5 => { let x = self.e(t, d); format!("(!({x}))") }
                6 => { let a = self.ty(1); let l = self.e(&List(b(a.clone())), d); let f = self.lambda(&[a], &Bool, d); format!("({l}).{}({f})", ["any", "all"][self.r.below(2)]) }
                _ => { let a = self.ty(1); let l = self.e(&Opt(b(a)), d); format!("({l}).{}()", ["is_some", "is_none"][self.r.below(2)]) }
            },
            List(a) => match self.r.below(13) {
                0 | 1 => { let (x, y) = (self.e(t, d), self.e(t, d)); format!("({x} + {y})") }
                2 | 3 => { let n = 1 + self.r.below(3); let a: Vec<_> = (0..n).map(|_| self.e(a, d)).collect(); format!("[{}]", a.join(", ")) }
                4 | 5 => { let s = self.ty(1); let l = self.e(&List(b(s.clone())), d); let f = self.lambda(&[s], a, d); format!("({l}).map({f})") }
                6 => { let l = self.e(t, d); let f = self.lambda(&[(**a).clone()], &Bool, d); format!("({l}).filter({f})") }
                7 => { let s = self.ty(1); let l = self.e(&List(b(s.clone())), d); let f = self.lambda(&[s], &Opt(a.clone()), d); format!("({l}).filter_map({f})") }
                8 => { let s = self.ty(1); let l = self.e(&List(b(s.clone())), d); let f = self.lambda(&[s], t, d); format!("({l}).flat_map({f})") }
                9 => { let l = self.e(t, d); let f = self.lambda(&[(**a).clone()], &Int, d); format!("({l}).sort_by({f})") }
                10 => { let l = self.e(t, d); format!("({l})[{}]", ["0..1", "1..", "..1", "..0"][self.r.below(4)]) }
                11 => { let m = self.e(&Map(b(Str), a.clone()), d); format!("({m}).values()") }
                _ => { let l = self.e(t, d); let f = self.lambda(&[(**a).clone()], &Bool, d); format!("({l}).partition({f}).{}", self.r.below(2)) }
            },
            Opt(a) => match self.r.below(9) {
                0..=2 => { let x = self.e(a, d); format!("Some({x})") }
                3 => { let l = self.e(&List(a.clone()), d); let m = ["first()", "last()", "get(1)", "get(-1)"][self.r.below(4)]; format!("({l}).{m}") }
                4 => { let l = self.e(&List(a.clone()), d); let f = self.lambda(&[(**a).clone()], &Bool, d); format!("({l}).find({f})") }
                5 => { let s = self.ty(1); let o = self.e(&Opt(b(s.clone())), d); let f = self.lambda(&[s], a, d); format!("({o}).map({f})") }
                6 => { let s = self.ty(1); let o = self.e(&Opt(b(s.clone())), d); let f = self.lambda(&[s], t, d); format!("({o}).and_then({f})") }
                7 => { let m = self.e(&Map(b(Str), a.clone()), d); let k = self.key(&Str); format!("({m}).get({k})") }
                _ => { let x = self.e(&Res(a.clone()), d); format!("({x}).ok()") }
            },
            Res(a) => match self.r.below(4) {
                0 | 1 => { let n = self.r.below(3); let s = self.block(n, Some(a), d); format!("(try {s})") }
                2 => { let s = self.ty(1); let o = self.e(&Res(b(s.clone())), d); let f = self.lambda(&[s], a, d); format!("({o}).map({f})") }
                _ => { let (o, s) = (self.e(&Opt(a.clone()), d), self.e(&Str, d)); format!("({o}).ok_or({s})") }
            },
            Tup(a) => { let a: Vec<_> = a.clone().iter().map(|a| self.e(a, d)).collect(); format!("({})", a.join(", ")) }
            Rec(i) => { let fs = self.recs[*i].clone();
                if self.r.one_in(2) { let base = self.e(t, d); let (n, ft) = fs[self.r.below(fs.len())].clone(); if fs.len() > 1 { let e = self.e(&ft, d); return format!("R{i} {{ {n}: {e}, ..({base}) }}"); } }
                let f: Vec<_> = fs.iter().map(|(n, t)| format!("{n}: {}", self.e(t, d))).collect(); format!("R{i} {{ {} }}", f.join(", ")) }
            En(i) => { let vs = self.ens[*i].clone(); let (n, ts) = &vs[self.r.below(vs.len())]; if ts.is_empty() { return format!("E{i}::{n}"); } let a: Vec<_> = ts.iter().map(|t| self.e(t, d)).collect(); format!("E{i}::{n}({})", a.join(", ")) }
            Map(k, v) => match self.r.below(3) {
                0 if **k == Str => { let l = self.e(&List(b(Str)), d); let f = self.lambda(&[Str], &Tup(vec![Str, (**v).clone()]), d); format!("({l}).map({f}).to_map()") }
                _ => { let (x, y) = (self.e(v, d), self.e(v, d)); let (p, q) = (self.key(k), self.key(k)); format!("{{({p}): {x}, ({q}): {y}}}") }
            },
            Json => { let mut a = self.ty(1); if !self.data(&a) { a = Int; } let (v, x) = (self.fresh(), self.e(&a, d));
                match self.r.below(4) { 0 => { let j = self.e(t, d); format!("({j})[\"a\"]") } 1 => { let j = self.e(t, d); format!("({{ let {v}: Json = {{\"a\": {x}, \"b\": {j}}}; {v} }})") } _ => format!("({{ let {v}: Json = {x}; {v} }})") } }
            Fun(..) => self.leaf(t),
        }
    }
}
