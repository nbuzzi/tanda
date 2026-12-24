"""mem.py EXE: memory and time of the checker alone. Linux only, every process may have 3 GB."""
import os, resource, subprocess, sys, tempfile
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "params.py"), encoding="utf8").read()
src = src[src.index("def dbl("):src.index("bad = 0; n = 0")]
exec(src)
exe = os.path.abspath(sys.argv[1])
cap = lambda: resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30)) or resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
def one(side, text):
    with tempfile.TemporaryDirectory() as d:
        f = os.path.join(d, "p.tanda"); open(f, "w", encoding="utf8", newline="\n").write(text)
        try: r = subprocess.run([exe, side, f], capture_output=True, preexec_fn=cap, timeout=40)
        except subprocess.TimeoutExpired: return "no end in 40 s"
        return (r.stdout.decode() if r.returncode == 0 else f"ended with {r.returncode}: " + r.stderr.decode("utf8", "replace")).strip().replace("\n", " | ")[:150]
print("Each: branch 8c0e6d8 / main bdd1c26 / d4583fc, which ran on the other computer")
cases = [(n + (" as a constant" if k == 0 else " as a parameter"), f"{pre}const X: {ty} = {e};\n1" if k == 0 else f"{pre}fn f(x: {ty} = {e}) -> Int {{ 1 }}\nf()") for n, pre, ty, e, _ in C for k in (0, 1) if pre and len(pre) > 60]
for n in (1, 25, 50, 100):
    cases.append((f"{n} constants, each a joined list of 768,000", L + "".join(f"const Q{i} = L9 + L8;\n" for i in range(n)) + "1"))
    cases.append((f"{n} parameters, each a joined list of 768,000", L + "".join(f"fn q{i}(a: [Int] = L9 + L8) {{ }}\n" for i in range(n)) + "1"))
    cases.append((f"one constant of {n} joined lists of 768,000", L + "const Q = [" + ", ".join(["L9 + L8"] * n) + "];\n1"))
    cases.append((f"{n} constants, each a joined text of 768,000", S + "".join(f"const Q{i} = S9 + S8;\n" for i in range(n)) + "1"))
TT = lambda k: "const D0 = [1];\n" + "".join(f"const D{i} = [D{i-1}, D{i-1}];\n" for i in range(1, k + 1))
for k in (16, 17, 18, 20, 22, 24): cases.append((f"[D, D] {k} times as Json", TT(k) + f"const X: Json = D{k};\n1")); cases.append((f"[D, D] {k} times, compared", TT(k) + f"const X = D{k} == D{k};\n1"))
for name, text in cases:
    print(f"{name} ({len(text)} bytes)"); [print(f"    {s}: {one(s, text)}", flush=True) for s in ("new", "old", "mid")]
