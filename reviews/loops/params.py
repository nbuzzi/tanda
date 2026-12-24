"""params.py EXE: the value of a parameter beside the same constant. Both have to be taken or refused, for the same reason, in little time."""
import subprocess, sys, tempfile, time, os, re, resource
resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
exe = os.path.abspath(sys.argv[1]); sys.stdout.reconfigure(encoding="utf8")
def run(files, *a):
    with tempfile.TemporaryDirectory() as d:
        for n, t in files.items(): open(os.path.join(d, n), "w", encoding="utf8", newline="\n").write(t)
        s = time.time()
        try: r = subprocess.run([exe, *a, "p.tanda", "--seconds", "10"], cwd=d, capture_output=True, stdin=subprocess.DEVNULL, timeout=60)
        except subprocess.TimeoutExpired: return "TIMEOUT", "", 60
        return r.returncode, (r.stdout + r.stderr).decode("utf8", "replace").strip().replace("\n", " | "), time.time() - s
def dbl(name, first, n): return f"const {name}0 = {first};\n" + "".join(f"const {name}{i} = {name}{i-1} + {name}{i-1};\n" for i in range(1, n + 1))
S, L = dbl("S", '"' + "x" * 1000 + '"', 9), dbl("L", "[" + ", ".join("1" for _ in range(1000)) + "]", 9)
deep = lambda n: "[" * n + "1" + "]" * n
T = "".join(f"const D{i} = [D{i-1}, D{i-1}];\n" for i in range(1, 19)); T = "const D0 = [1];\n" + T
C = [("text of 512,000", S, "Str", "S9", "len"), ("text of 1,000,000", S, "Str", "S0" + " + S9" + " + S8" + " + S7 + S6 + S5" + " + S3 + S2 + S1 + S0", ""), ("text over a million", S, "Str", "S9 + S9", ""), ("text over a million by one", S + 'const M = S9 + S8 + S7 + S6 + S5 + S3 ;\nconst Q = M;\n', "Str", 'M + S3', ""),
 ("list of 512,000", L, "[Int]", "L9", ""), ("list over a million", L, "[Int]", "L9 + L9", ""), ("list of lists", L, "[[Int]]", "[L9, L9]", ""), ("record with two large", L, "([Int], [Int])", "(L9, L9)", ""), ("map with two large", L, "{Int: [Int]}", "{1: L9, 2: L9}", ""),
 ("tree of two times itself, 15", T, "Json", "D15", ""), ("Json, two times itself, 18", T, "Json", "D18", ""), ("Json 100 deep", "", "Json", deep(100), ""), ("Json 127 deep", "", "Json", deep(127), ""), ("Json 128 deep", "", "Json", deep(128), ""), ("Json 129 deep", "", "Json", deep(129), ""), ("Json 200 deep", "", "Json", deep(200), ""),
 ("Int largest", "", "Int", "9223372036854775807", ""), ("Int smallest", "", "Int", "-9223372036854775808", ""), ("Int over", "", "Int", "9223372036854775807 + 1", ""), ("Int mul over", "const B = 9223372036854775807;\n", "Int", "B * 2", ""), ("smallest / -1", "", "Int", "(-9223372036854775807 - 1) / -1", ""), ("smallest % -1", "", "Int", "(-9223372036854775807 - 1) % -1", ""), ("- of smallest", "const B = -9223372036854775807 - 1;\n", "Int", "-B", ""),
 ("Float from Int", "", "Float", "9007199254740993", ""), ("Float 1e308*10", "", "Float", "1e308 * 10.0", ""), ("0.0/0.0", "", "Float", "0.0 / 0.0", ""), ("1 / 0", "", "Int", "1 / 0", ""), ("1 % 0", "", "Int", "1 % 0", ""), ("Option", "", "Option<Int>", "Some(3)", ""), ("Option by itself", "", "Option<Int>", "3", ""), ("Bytes", "", "Bytes", '"a".bytes()', ""), ("a call", "", "Int", '"abc".len()', ""), ("f-string", "", "Str", 'f"a{1}"', ""), ("if", "", "Int", "if true { 1 } else { 2 }", ""), ("Json with NaN", "", "Json", "{a: 0.0 / 0.0}", ""), ("Json with infinity", "", "Json", "[1e308 * 10.0]", ""), ("Json twice a key", "", "Json", "{a: 1, a: 2}", ""), ("twice a key", "", "{Int: Int}", "{1: 1, 1: 2}", "")]
bad = 0; n = 0
norm = lambda t: re.sub(r"^lib\.tanda: ", "", re.sub(r"\d+:\d+", "", re.sub(r"(a const|the value of a parameter)\b", "X", t)).split(" | ")[0]).split(" fix:")[0]
for name, pre, ty, e, _ in C:
    a = run({"p.tanda": f"{pre}const X: {ty} = {e};\nfn f(x: {ty}) -> {ty} {{ x }}\nlet v = f(X); str(v).len()"})
    b = run({"p.tanda": f"{pre}fn f(x: {ty} = {e}) -> {ty} {{ x }}\nlet v = f(); str(v).len()"})
    c = run({"p.tanda": 'use "lib.tanda";\nlet v = f(); str(v).len()', "lib.tanda": f"{pre}fn f(x: {ty} = {e}) -> {ty} {{ x }}\n"})
    d = run({"p.tanda": f"{pre}fn f(x: {ty} = {e}) -> {ty} {{ x }}\n1"}, "check")
    n += 1; k = [norm(x[1]) for x in (a, b, c)]; same = a[0] == b[0] == c[0] and k[0] == k[1] and (k[0] == k[2] or a[0] == 2 and k[0].split()[:1] == k[2].split()[:1]) and (d[0] == 0) == (a[0] == 0 or not a[1].startswith("C"))
    late = max(x[2] for x in (a, b, c, d)) > 5
    bad += not same or late
    print(("ok   " if same and not late else "BAD  ") + f"{name}: const [{a[0]}] {a[1][:130]} {a[2]:.1f}s", "" if same else f"\n       param [{b[0]}] {b[1][:200]} \n       library [{c[0]}] {c[1][:200]}\n       check [{d[0]}] {d[1][:120]}", f"{b[2]:.1f}s {c[2]:.1f}s")
print("RESULT params", n, "values, BAD", bad)
P = {
 "a default whose value is a call": 'fn g(k: Int = 3) -> Int { k }\nfn f(a: Int = g()) -> Int { a }\nf()',
 "a function whose body calls another with its default": 'fn g(k: Int = N) -> Int { k * 2 }\nfn f(a: Int = N + 1) -> Int { a + g() + g(a) }\nconst N = 5;\nf()',
 "itself": 'fn f(n: Int = 3) -> Int { if n == 0 { 0 } else { 1 + f(n - 1) } }\nf()',
 "a constant in a circle": 'const A = B; const B = A;\nfn f(n: Int = A) -> Int { n }\nf()',
 "wrong constant once": 'const A = nope;\nfn f(n: Int = A) -> Int { n }\nf() + f()',
 "many functions with a large value": S + "".join(f"fn f{i}(a: Str = S9) -> Int {{ a.len() }}\n" for i in range(3000)) + "f1()",
 "many calls with a large value": L + "fn f(a: [Int] = L9) -> Int { a.len() }\nlet mut n = 0;\n" + "n += f();\n" * 3000 + "n",
 "a large value in a loop": L + "fn f(a: [Int] = L9) -> Int { a.len() }\nlet mut n = 0; for i in 0..200000 { n += f(); } n",
 "a large value that is changed": L + "fn f(a: [Int] = L9) -> Int { let mut b = a; b.push(1); b.len() }\nf() + f()",
 "message shows the value": S + "fn f(x: Int, a: Str = S9 + \"b\") -> Int { x }\nf()",
 "value over lines": 'fn f(x: Int, a: [Int] = [1,\n 2]) -> Int { x }\nf()',
 "jump in the arguments with a default": 'fn f(x: [Int], a: Int, b: [Int] = [1, 2]) -> Int { x.len() + a + b.len() }\nlet mut xs = [1]; let v = loop { xs.push(2); f(xs, if xs.len() > 3 { break f(xs, 1); } else { 0 }); }; v',
 "while Some": 'let mut xs = [1]; while Some(x) = xs.pop() { print(x) }', "if Some and more": 'let xs = [1]; if Some(x) = xs.get(0) && true { print(x) }', "else if Ok": 'let r: Result<Int, Str> = Ok(1); if false { } else if Ok(x) = r { print(x) }',
 "if call": 'fn f(x: Int) -> Int { x }\nlet x = 1; if f(x) = 1 { }', "while Some with a name of its own": 'let mut xs = [1]; let x = 5; while Some(x) = xs.pop() { print(x) }', "if Some with a loop around": 'let mut xs = [1]; loop { if Some(x) = xs.pop() { print(x); } else { break; } }',
 "label with one letter": "'a: for x in [1] { for y in [1] { break 'b; } }", "label far": "'outer: for x in [1] { break 'outre; }", "two near labels": "'cat: for x in [1] { 'car: for y in [1] { break 'cap; } }",
 "text and U+00A0": "let s = 'a: for x'\u00a0== \"b\"; s", "another result": "'a: for x in [1] { print(x) } //'\u00a0+ \"b\"", "U+200B after a text": "let s = 'a: for x'\u200b== \"b\"; s", "U+FEFF": "['a: loop'\ufeff, 'b'\ufeff].len()", "label and U+00A0": "'a:\u00a0for x in [1] { break\u00a0'a\u00a0; }\n1", "label U+2028": "'a:\u2028for x in [1] { break\u2028'a; }\n1", "break, line, label": "'a: loop { break\n'a; }\n1",
 "label, word in the line": "'a: for c in ['if'] { break 'a; }\n1", "label in a hole": "f\"{'a: loop { loop { break 'a 5; } }}\"",
}
for name, src in P.items():
    r = run({"p.tanda": src})
    with tempfile.TemporaryDirectory() as d:
        f = os.path.join(d, "p.tanda"); open(f, "w", encoding="utf8", newline="\n").write(src); subprocess.run([exe, "check", "--fix", "p.tanda"], cwd=d, capture_output=True, stdin=subprocess.DEVNULL, timeout=60); w = open(f, encoding="utf8").read()
    print(f"{name}: [{r[0]}] {r[2]:.1f}s {ascii(r[1][:260])}" + (f"\n    FIXED {ascii(w[-160:])} -> {ascii(run({'p.tanda': w})[1][:160])}" if w != src else ""))
