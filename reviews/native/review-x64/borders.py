#!/usr/bin/env python3
"""Runs programs from the borders of the language in the interpreter and as native code, and shows where they differ.
    python3 review-x64/borders.py PATH_TO_TANDA"""
import subprocess, sys, itertools, tempfile, os, pathlib
tanda = os.path.abspath(sys.argv[1])
MIN = "(-9223372036854775807 - 1)"
INTS = ["0", "1", "-1", "2", "-2", "3", "7", "-7", "10", "63", "64", "127", "128", "-128", "-129", "2147483647", "2147483648", "-2147483648",
        "-2147483649", "4294967295", "4294967296", "4611686018427387904", "9223372036854775806", "9223372036854775807", "-9223372036854775807", MIN]
FLOATS = ["0.0", "-0.0", "1.5", "-1.5", "0.1", "1e308", "-1e308", "5e-324", "(0.0/0.0)", "(1.0/0.0)", "(-1.0/0.0)", "9223372036854775807.0", "-9223372036854775808.0", "9223372036854774784.0", "4503599627370497.5"]
programs = {}
def P(name, text): programs[name] = text
# Every pair, with both sides known only while running, and with the second one written in the program
for op in "+ - * / %".split():
    fns = "\n".join(f"fn k{i}(a: Int) -> Int {{ a {op} {b} }}" for i, b in enumerate(INTS) if not (op in "/%" and b == "0"))
    P(f"int_dyn_{op}", f"""fn go(a: Int, b: Int) -> Int {{ a {op} b }}
let all = [{', '.join(INTS)}];
for a in all {{ for b in all {{ match try {{ go(a, b) }} {{ Ok(n) => print(f"{{a}} {op} {{b}} = {{n}}"), Err(e) => print(e) }} }} }}""")
    P(f"int_known_{op}", fns + "\nlet all = [" + ", ".join(INTS) + "];\nfor a in all {\n" + "\n".join(
        f"match try {{ k{i}(a) }} {{ Ok(n) => print(f\"{i} {{a}} {{n}}\"), Err(e) => print(e) }}" for i, b in enumerate(INTS) if not (op in "/%" and b == "0")) + "\n}")
    P(f"int_left_{op}", "\n".join(f"fn k{i}(a: Int) -> Int {{ {b} {op} a }}" for i, b in enumerate(INTS)) + "\nlet all = [" + ", ".join(INTS) + "];\nfor a in all {\n" + "\n".join(
        f"match try {{ k{i}(a) }} {{ Ok(n) => print(f\"{i} {{a}} {{n}}\"), Err(e) => print(e) }}" for i, b in enumerate(INTS)) + "\n}")
    P(f"float_{op}", f"""fn go(a: Float, b: Float) -> Float {{ a {op} b }}
let all = [{', '.join(FLOATS)}];
for a in all {{ for b in all {{ print(f"{{a}} {op} {{b}} = {{go(a, b)}}"); }} }}""")
    P(f"float_known_{op}", "\n".join(f"fn k{i}(a: Float) -> Float {{ a {op} {b} }}\nfn j{i}(a: Float) -> Float {{ {b} {op} a }}" for i, b in enumerate(FLOATS)) + "\nlet all = [" + ", ".join(FLOATS) + "];\nfor a in all {\n" + "\n".join(
        f"print(f\"{i} {{a}} {{k{i}(a)}} {{j{i}(a)}}\");" for i, b in enumerate(FLOATS)) + "\n}")
for op in "== != < <= > >=".split():
    P(f"cmp_{op}", f"""fn go(a: Int, b: Int) -> Bool {{ a {op} b }}
fn br(a: Int, b: Int) -> Int {{ if a {op} b {{ 1 }} else {{ 2 }} }}
fn fgo(a: Float, b: Float) -> Bool {{ a {op} b }}
fn fbr(a: Float, b: Float) -> Int {{ if a {op} b {{ 1 }} else {{ 2 }} }}
fn fno(a: Float, b: Float) -> Int {{ if !(a {op} b) {{ 1 }} else {{ 2 }} }}
fn fboth(a: Float, b: Float, c: Bool) -> Int {{ let mut n = 0; if a {op} b && c {{ n += 1; }} if a {op} b || c {{ n += 2; }} while a {op} b {{ n += 10; break; }} n }}
fn sel(a: Float, b: Float) -> Float {{ let r = if a {op} b {{ a }} else {{ b }}; r }}
let all = [{', '.join(INTS)}];
for a in all {{ for b in all {{ print(f"{{a}} {{b}} {{go(a, b)}} {{br(a, b)}}"); }} }}
let fs = [{', '.join(FLOATS)}];
for a in fs {{ for b in fs {{ print(f"{{a}} {{b}} {{fgo(a, b)}} {{fbr(a, b)}} {{fno(a, b)}} {{fboth(a, b, true)}} {{fboth(a, b, false)}} {{sel(a, b)}}"); }} }}""")
P("neg", f"""fn n(a: Int) -> Int {{ -a }}
fn f(a: Float) -> Float {{ -a }}
for a in [{', '.join(INTS)}] {{ match try {{ n(a) }} {{ Ok(n) => print(n), Err(e) => print(e) }}; match try {{ a.abs() }} {{ Ok(n) => print(n), Err(e) => print(e) }}; print(a.float()); }}
for a in [{', '.join(FLOATS)}] {{ print(f(a)); print(a.abs()); print(a.sqrt()); for m in [0, 1, 2, 3] {{ let r = try {{ match m {{ 0 => a.floor(), 1 => a.ceil(), 2 => a.round(), _ => a.int() }} }}; print(r); }} }}""")
for op in ["min", "max"]:
    P(op, f"""let fs = [{', '.join(FLOATS)}];
for a in fs {{ for b in fs {{ print(a.{op}(b)); }} }}
let all = [{', '.join(INTS)}];
for a in all {{ for b in all {{ print(a.{op}(b)); }} }}""")
P("args_many_int", "fn f(" + ", ".join(f"a{i}: Int" for i in range(40)) + ") -> Int { if a0 == 0 { " + " + ".join(f"a{i} * {i+1}" for i in range(40)) + " } else { f(a0 - 1, " + ", ".join(f"a{(i*7+1)%39+1}" for i in range(39)) + ") } }\nf(17, " + ", ".join(str(i * i) for i in range(39)) + ")")
mix = ["Int", "Float", "Str", "Bool"]
val = lambda i: [str(i), f"{i}.5", f'"s{i}"', "true" if i % 8 == 3 else "false"][i % 4]
P("args_mixed", "fn f(n: Int, " + ", ".join(f"a{i}: {mix[i%4]}" for i in range(60)) + ") -> Str { if n == 0 { f\"" + " ".join("{a%d}" % i for i in range(60)) + "\" } else { f(n - 1, " + ", ".join(f"a{(i + 4) % 60}" for i in range(60)) + ") } }\nf(5, " + ", ".join(val(i) for i in range(60)) + ")")
P("struct_wide", "struct W { " + ", ".join(f"a{i}: {mix[i%4]}" for i in range(30)) + " }\nfn t(w: W, n: Int) -> W { if n == 0 { w } else { t({a0: w.a0 + n, a1: w.a5, a5: w.a1, ..w}, n - 1) } }\nlet w = t(W { " + ", ".join(f"a{i}: {val(i)}" for i in range(30)) + " }, 7);\nw")
for n in (15, 16, 17):
    P(f"struct_{n}", f"struct W {{ " + ", ".join(f"a{i}: {mix[i%4]}" for i in range(n)) + " }\nfn t(w: W, v: W) -> (W, W) { (v, {a0: w.a0 + v.a0, ..w}) }\nlet w = W { " + ", ".join(f"a{i}: {val(i)}" for i in range(n)) + " };\nlet mut p = (w, w);\nfor _ in 0..5 { p = t(p.0, p.1); }\np")
P("floats_live", "fn f(x: Float) -> Float { " + " ".join(f"let a{i} = x * {i}.25;" for i in range(30)) + " let mut s = 0.0; for n in 0..3 { s = s * 2.0 + " + " + ".join(f"a{i} / (a{(i+1)%30} + {n}.0)" for i, n in zip(range(30), itertools.cycle([1, 2, 3]))) + "; print(s); } " + " + ".join(f"a{i}" for i in range(30)) + " + s }\nf(1.75)")
P("ints_live", "fn f(x: Int) -> Int { " + " ".join(f"let a{i} = x * {i+1} + {i};" for i in range(30)) + " let mut s = 0; for n in 0..3 { s = s % 1000 + " + " + ".join(f"a{i} / a{(i+1)%30} % a{(i+3)%30}" for i in range(30)) + "; print(s); } " + " + ".join(f"a{i}" for i in range(30)) + " + s }\nf(17)")
P("depth", "fn d(n: Int) -> Int { if n == 0 { 0 } else { 1 + d(n - 1) } }\nprint(d(990));\nprint(try { d(1200) });\nd(5000)")
P("depth_wide", "fn d(n: Int, " + ", ".join(f"a{i}: Int" for i in range(100)) + ") -> Int { if n == 0 { 0 } else { let r = d(n - 1, " + ", ".join(f"a{99-i}" for i in range(100)) + "); r + " + " + ".join(f"a{i}" for i in range(100)) + " } }\nprint(d(990, " + ", ".join(str(i) for i in range(100)) + "));\nd(1200, " + ", ".join(str(i) for i in range(100)) + ")")
P("switch", "enum E { " + ", ".join(f"V{i}(Int)" if i % 3 else f"V{i}" for i in range(40)) + " }\nfn f(e: E) -> Int { match e { " + ", ".join(f"E::V{i}(x) => x * {i}" if i % 3 else f"E::V{i} => {i}" for i in range(40)) + " } }\nfn g(n: Int) -> Int { match n { -3 => 1, -2 => 2, -1 => 3, 0 => 4, 1 => 5, 2 => 6, 5 => 7, 9223372036854775807 => 8, _ => 9 } }\nfn h(n: Int) -> Int { match n { 100 => 1, 101 => 2, 102 => 3, 103 => 4, 104 => 5, 110 => 6, _ => 9 } }\nfor e in [" + ", ".join(f"E::V{i}({i+5})" if i % 3 else f"E::V{i}" for i in range(40)) + "] { print(f(e)); }\nfor n in [" + ", ".join(INTS + [str(x) for x in range(95, 115)]) + "] { print(f\"{n} {g(n)} {h(n)}\"); }")
P("count_if", f"""fn c(xs: [Int], k: Int) -> Int {{ let mut n = 9223372036854775800; for x in xs {{ if x % 2 == 0 {{ n += 1; }} }} n }}
fn d(xs: [Int]) -> Int {{ let mut n = -9223372036854775800; for x in xs {{ if x % 8 != 0 {{ n -= 3; }} else {{ n += 1; }} }} n }}
print(c([1, 2, 3, 4], 0)); print(d([1, 2, 8])); print(try {{ d([1, 2, 3, 4]) }});
c([2, 2, 2, 2, 2, 2, 2, 2, 2, 2], 1)""")
P("steps_end", "let mut n = 0; while true { n += 1; } n")
P("index", "let xs = [1.5, 2.5, 3.5]; for i in [0, 2, -1, -3, 3, -4, 9223372036854775807, -9223372036854775807, 2305843009213693952] { print(try { xs[i] }); }")
P("index_set", "struct T { a: Int, b: Str, c: Bool, d: Float, e: Int } let mut xs = [T { a: 1, b: \"x\", c: true, d: 0.5, e: 3 }]; xs.push(xs[0]); for i in [0, 1, -1, -2, 2, -3, 461168601842738791] { print(try { xs[i].e += 7; xs[i].c = !xs[i].c; xs[i].b += \"y\"; xs[i].d *= 2.0; xs[i] }); } xs")
P("ranges", "for (a, b) in [(0, 0), (5, 0), (9223372036854775800, 9223372036854775807), (-9223372036854775807, -9223372036854775800)] { let mut n = 0; let mut last = 0; for i in a..b { n += 1; last = i; } print(f\"{n} {last}\"); }")
P("closures", "let k = 3.5; let s = \"cap\"; let n = 7; let fs = [|x: Int| f\"{s}{x + n}{k}\", |x: Int| f\"{x}{k * 2.0}\"]; for f in fs { print(f(5)); } fs.len()")
bad = 0
with tempfile.TemporaryDirectory() as d:
    for name, text in programs.items():
        f = pathlib.Path(d) / "p.tanda"; f.write_text(text)
        runs = []
        for more in ([], ["--native"]):
            try:
                r = subprocess.run([tanda, "--all", *more, str(f)], cwd=d, capture_output=True, text=True, timeout=200)
                runs.append((r.returncode, r.stdout, r.stderr))
            except subprocess.TimeoutExpired: runs.append(("timeout", "", ""))
        a, b = runs
        if a != b:
            bad += 1
            print("DIFFERENT", name)
            la, lb = (a[1] + a[2]).splitlines(), (b[1] + b[2]).splitlines()
            print("  codes", a[0], b[0], "lines", len(la), len(lb))
            for x, y in list((x, y) for x, y in itertools.zip_longest(la, lb) if x != y)[:4]: print("   int:", x, "\n   nat:", y)
        else:
            print("same", name, a[0], len(a[1].splitlines()), "lines;", (a[1] + a[2]).strip().splitlines()[-1][:100] if (a[1]+a[2]).strip() else ""); a[0] and print("     ", (a[2] or a[1])[:300])
print("different:", bad, "of", len(programs))
