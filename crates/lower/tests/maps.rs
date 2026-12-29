//! Maps, in the interpreter and as IR: the same value, errors, order and steps. What a loop does with a map may not go through the general
//! functions of the runtime, which convert whole values.
mod common;
use common::*;
use tanda_ir::{abi, Op};
use tanda_vm::Limits;

/// With every limit of steps, and few items
fn everywhere(source: &str) {
    same_with(source, |out| {
        let steps = (0..out.steps.min(30)).chain((1..8).map(|part| out.steps * part / 8));
        let steps = steps.map(|steps| Limits { steps, ..Limits::default() });
        steps.chain([0, 1, 2, 5, 9, 40].map(|items| Limits { items, ..Limits::default() })).collect()
    });
}

const DATA: &str = "struct P { name: Str, xs: [Int], n: Int }
struct Wide { a: Int, b: Int, c: Int, d: Int, e: Int, f: Int, g: Int, h: Int, i: Int, j: Int, k: Int, l: Int, m: Int, n: Int, o: Int, p: Int, q: Str }
fn wide(n: Int) -> Wide { Wide { a: n, b: n, c: n, d: n, e: n, f: n, g: n, h: n, i: n, j: n, k: n, l: n, m: n, n: n, o: n, p: n, q: f\"w{n}\" } }
fn bad(n: Int) -> Str { if n > 2 { fail(f\"no {n}\") } else { f\"good {n}\" } }
let words = \"the cat and the dog and the bird that saw a cat in the tree by the old house near the sea\".split(\" \");\n";

#[test]
fn reading_and_writing() {
    for source in [
        "let mut m: {Str: Int} = {:}; for w in words { m[w] = m.get(w).or(0) + 1; } m",
        "let mut m: {Str: Int} = {:}; for w in words { if m.has(w) { m[w] += 1; } else { m[w] = 1; } } (m, m.len())",
        "let mut m: {Int: Int} = {:}; for i in 0..60 { m[i * 7 % 40] = i; } let mut n = 0; for i in 0..40 { n += m[i]; } (m, n)",
        "let mut m = {\"a\": 1}; m[\"a\"] += 5; m[\"b\"] += 1; m",
        "let mut m = {\"a\": 1}; let r = try { m[\"b\"] -= 1 }; let q = try { m[\"a\"] /= 0 }; (m, r, q)",
        "let m = {\"a\": \"x\", \"b\": \"y\", \"a\".lower(): \"z\"}; (m, m[\"a\"], m[\"c\"])",
        "let m: {Str: Int} = {:}; (m.is_empty(), m.len(), m.get(\"x\"), m.get(\"x\").or(4), m[\"\"])",
        "let mut m = {1: \"a\", 2: \"b\"}; let old = m; m[1] = \"c\"; m[3] = m[2]; m[2] += \"!\"; (old, m)",
        "let mut m = {1: \"a\"}; m[1] = m[1]; m[1] = m[1] + m[1]; m[2] = m[1]; m",
        "let mut m = {\"a\": [1]}; m[\"a\"].push(2); m[\"b\"] = m[\"a\"]; m[\"a\"].push(3); m[\"b\"][0] = 9; m[\"a\"] += [4, 5]; (m, m[\"a\"].pop())",
        "let mut m = {\"a\": {\"b\": {\"c\": 1}}}; let old = m; m[\"a\"][\"b\"][\"c\"] = 2; m[\"a\"][\"x\"] = {:}; m[\"a\"][\"b\"][\"d\"] = 3; (old, m)",
        "let mut m = {\"a\": {\"b\": 1}}; m[\"x\"][\"b\"] = 2;",
        "let mut m = {\"a\": {\"b\": 1}}; let r = try { m[\"a\"][\"z\"] += 2 }; (r, m)",
        "let mut m: {Int: {Int: [Str]}} = {:}; for i in 0..30 { let k = i % 3; if !m.has(k) { m[k] = {:}; } if !m[k].has(i % 5) { m[k][i % 5] = []; } m[k][i % 5].push(str(i)); } m",
        "let mut xs = [{\"a\": 1}, {\"b\": 2}]; xs[0][\"b\"] = 5; xs[1][\"b\"] += 1; xs[-1][\"c\"] = 7; xs[2][\"a\"] = 1;",
        "let mut m = {1: P { name: \"p\", xs: [1], n: 1 }}; m[1].name += \"q\"; m[1].xs.push(m[1].n); m[1].n = m[1].xs.len(); m[2] = m[1]; m[2].name = \"z\"; m",
        "let mut m = {1: wide(1)}; let old = m; m[1].q += \"!\"; m[2] = wide(2); m[2].p = m[1].a; (old[1].q, m, m[2].q.len(), m[3].q)",
        "let mut m = {(1, \"a\"): 1.5}; m[(1, \"b\")] = 2.5; m[(1, \"a\")] *= 2.0; (m, m[(1, \"a\")], m.get((2, \"a\")), m.has((1, \"b\")), m[(3, \"c\")])",
        "let mut m = {true: \"t\"}; m[false] = \"f\"; m[1 < 2] = \"u\"; (m, m[false], m.get(true))",
        "let mut m: {Str: Option<Str>} = {:}; m[\"a\"] = None; m[\"b\"] = Some(\"x\"); m[\"a\"] = m[\"b\"]; (m, m.get(\"a\"), m.get(\"q\"), m[\"b\"].or(\"y\"))",
        "let mut m: {Int: Result<Int, Str>} = {:}; m[1] = Err(\"e\"); m[2] = Ok(3); m[1] = m[2]; m[3] = Err(\"last\"); m",
        "let mut m: {Int: ()} = {:}; m[1] = (); m[2] = (); (m.len(), m.has(1), m.has(3))",
        "let f = |x: Int| x + 1; let mut m = {\"f\": f}; let s = \"q\"; m[\"g\"] = |x: Int| x + s.len(); (m[\"f\"](1), m[\"g\"](1), m[\"h\"](1))",
        "let mut m = {\"a\": 1}; m.insert(\"b\", 2); m.insert(\"a\", 3); let r = m.remove(\"a\"); m.insert(\"a\", 4); (m, r, m.remove(\"zz\"))",
        "let mut m = {\"a\": [\"x\"]}; let v = [\"y\", \"z\"]; m.insert(\"b\", v); m.insert(\"a\", v); m[\"b\"].push(\"new\"); (v, m)",
        "let mut m = {\"a\": {1: \"x\"}}; m[\"a\"].insert(2, \"y\"); m[\"a\"].remove(1); let r = m[\"b\"].remove(1); r",
        "let mut m = {\"a\": 1}; m[\"b\"] = { m[\"c\"] = 5; m.len() }; m",
        "let mut m = {\"a\": \"x\"}; let t = m[\"a\"] + { m[\"a\"] = \"y\"; m[\"a\"] }; (t, m)",
        "let mut m = {\"a\": \"x\"}; let r = try { m[\"a\"] = bad(1); m[\"b\"] = bad(5); 1 }; (m, r)",
        "let r = try { let m = {\"k\": bad(1), bad(2): bad(3)}; m }; r",
        "let m = {\"a\": \"x\"}; (m.get(\"a\").or(bad(1)), m.get(\"b\").or(bad(2)), m.get(\"a\").or(bad(3)))",
        "let mut m = {\"a\": \"x\"}; let r = m.get(\"a\").or({ m[\"a\"] = \"other\"; \"d\" }); (r, m)",
        "let mut m = {\"a\": [1, 2, 3]}; let mut n = 0; for i in 0..3 { n += m[\"a\"][i]; } (n, m[\"a\"].len(), m[\"a\"][5])",
        "let a = {1: \"x\", 2: \"y\"}; let mut b = {2: \"y\"}; let before = a == b; b[1] = \"x\"; (before, a == b, a != b, {1: a} == {1: b})",
        "let t = \"k\".repeat(3000); let mut m: {Str: Int} = {:}; m[t] = 1; m[t] += 1; (m[t], m.get(t + \"\"), m.has(\"k\"))",
        "fn f(m: {Str: [Int]}) -> {Str: [Int]} { let mut n = m; n[\"a\"].push(1); n } let m = {\"a\": [0]}; (f(m), f(f(m)), m)",
    ] {
        everywhere(&format!("{DATA}{source}"));
    }
}

#[test]
fn going_through_a_map() {
    for source in [
        "let m = {\"a\": 1, \"b\": 2, \"c\": 3}; let mut t = \"\"; for (k, v) in m { if v == 2 { continue; } t += k + str(v); } t",
        "let m = {\"a\": [1], \"b\": [2, 3]}; let mut all: [[Int]] = []; for (_, v) in m { all.push(v); } for pair in m { all.push(pair.1); if pair.0 == \"a\" { break; } } all",
        "let mut m = {1: \"a\", 2: \"b\"}; for (k, v) in m { m[k + 10] = v + \"!\"; m.remove(k); } m",
        "let m = {1: wide(1), 2: wide(2)}; let mut out: [(Int, Wide)] = []; for (k, w) in m { print(w.q); if k == 2 { fail(w.q); } } for p in m { out.push(p); } out",
        "let m = {1: wide(1), 2: wide(2)}; let mut out: [(Int, Wide)] = []; for p in m { out.push(p); } out",
        "for (k, v) in {\"a\": {1: \"x\"}} { for (i, t) in v { print(k + str(i) + t); } }",
        "let mut m: {(Int, Str): Str} = {:}; for i in 0..20 { m[(i % 6, str(i % 4))] = str(i); } for ((a, b), v) in m { print(f\"{a} {b} {v}\"); } m.remove((1, \"1\")); (m.keys(), m.values(), m.pairs())",
        "let mut m: {Int: Str} = {:}; for i in 0..70 { m[i] = str(i); } for i in 0..70 { if i % 3 != 1 { m.remove(i); } } m[0] = \"again\"; (m, m.keys(), m.values(), m.pairs().len())",
        "let m = words.map(|w| (w, w.len())).to_map(); (m, m.pairs().sort_by(|p| p.0))",
        "let g = words.group_by(|w| w.len()); let h = words.group_by(|w| (w.len(), w[0..1])); (g, h, g[3].len())",
        "let m = (0..40).group_by(|i| i % 7 == 0); (m[true], m)",
        "let m = [(1, wide(1)), (2, wide(2)), (1, wide(3))].to_map(); (m[1].q, m.pairs(), m.values().len())",
        "let j: Json = {\"a\": {\"b\": [1, 2]}}; let m: {Str: Json} = {\"x\": j}; let mut n = m; n[\"x\"][\"a\"][\"b\"][0] = 5; n[\"y\"] = n[\"x\"][\"a\"]; (m, n, n[\"x\"][\"q\"])",
        "let m = {\"b\": [1.5], \"a\": [2.0]}; let j: Json = m; (j, f\"{m}\", m)",
    ] {
        everywhere(&format!("{DATA}{source}"));
    }
}

/// The functions of the runtime that a program calls anywhere
fn asked(source: &str) -> Vec<&'static str> {
    let program = compiled(source);
    let module = lowered(&program, &program.main).module;
    let ops = module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts);
    ops.filter_map(|inst| if let Op::Rt(at, _) = &inst.op { Some(abi::TABLE[*at as usize].name) } else { None }).collect()
}

#[test]
fn values_of_maps_are_never_converted() {
    let file =
        |name: &str| std::fs::read_to_string(format!("{}/../../bench/speed/tanda/{name}.tanda", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let programs = [
        file("map_keys"),
        "let m = {\"a\": [1, 2]}; let mut n = 0; for i in 0..2 { n += m[\"a\"][i] + m[\"a\"].len(); } n".to_string(),
        "let mut m = {\"a\": [1]}; m[\"a\"][0] += 1; m[\"a\"].push(2); m[\"b\"] = []; m.insert(\"c\", [3]);".to_string(),
        "let mut m: {(Int, Str): {Int: Int}} = {:}; m[(1, \"x\")] = {:}; m[(1, \"x\")][2] = 3; for (_, v) in m { for (_, n) in v { } }"
            .to_string(),
        "let m = {\"a\": 1}; let n = m.get(\"a\").or(2) + m.len(); m.has(\"b\") || m.is_empty()".to_string(),
    ];
    for source in programs {
        let asked = asked(&source);
        assert!(asked.iter().any(|name| name.starts_with("map_")), "{source}");
        assert!(!asked.iter().any(|name| ["call", "change"].contains(name)), "{asked:?}\n{source}");
    }
}
