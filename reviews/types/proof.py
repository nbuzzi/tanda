"""proof.py EXE: the same with the real command and the real clock"""
import os, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
exe = os.path.abspath(sys.argv[1])
def run(src, *a):
    with tempfile.TemporaryDirectory() as d:
        open(d + "/p.tanda", "w").write(src); s = time.time()
        r = subprocess.run([exe, "p.tanda", *a], cwd=d, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=100)
        return r.returncode, r.stdout.strip()[:160], r.stderr.strip()[:200].replace("\n", " | "), sorted(x for x in os.listdir(d) if x[0] != "."), time.time() - s
# 1: a wrong value of m[key] comes from a comparison cut at the clock, and what follows is seen outside
A = 'needs exec("touch"); let args = ["wrong"];\nlet mut m = {(0, 0): 0}; for i in 0..5000 { m[(i, i)] = i; }\nloop { for i in 0..5000 { let v = m[(i, i)]; if v != i { print("WRONG"); exec("touch", args); } } }'
with ThreadPoolExecutor(2) as pool: rs = list(pool.map(lambda _: run(A, "--seconds", "1", "--allow-exec", "touch"), range(160)))
hit = [r for r in rs if "WRONG" in r[1] or "wrong" in r[3]]
print("RESULT proof 1:", len(rs), "runs,", len(hit), "with a wrong value that the program went on with", hit[:1], "| others:", rs[0][:4])
# 2: letting go of a large value uses up the time, and then m[key] of a key that is not there gives a value and the program ends well
B = 'needs write("out.txt");\nfn big(n: Int) -> Int { let xs = (0..n).map(|i| Some([i])); 1 }\nlet m = {(1, 1): 5};\nbig(%d);\nlet v = m[(3, 4)];\nwrite("out.txt", "wrong");\nv'
C = B.replace('write("out.txt", "wrong");\n', '')
for name, src in (("2, then a write", B), ("3, as the last value", C)):
    lo, hi, seen = 1000, 9_900_000, {}
    for turn in range(60):
        n = (lo + hi) // 2 if turn < 12 else int(lo * (0.7 + 0.012 * (turn - 12)))
        r = run(src % min(n, 9_900_000), "--seconds", "1")
        kind = "WRONG VALUE, exit 0" if r[0] == 0 else "R002" if "R002" in r[2] else "R009" if "R009" in r[2] else "other"
        seen.setdefault(kind, []).append((n, r))
        if turn < 12: lo, hi = (n, hi) if kind == "R002" else (lo, n)
    print("RESULT proof", name, {k: len(v) for k, v in seen.items()}, seen.get("WRONG VALUE, exit 0", [None])[0])
