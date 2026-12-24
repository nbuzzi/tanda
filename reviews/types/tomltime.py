"""tomltime.py NEW OLD: large flat TOML, the two programs in turns; the least of each counts"""
import os, subprocess, sys, tempfile, time
kinds = {"lines": lambda n: "".join(f"k{i}.b = [1.5, 2, \"text {i}\"] # c\n" for i in range(n // 32)), "one list of numbers": lambda n: "a = [" + "1.5, " * (n // 5) + "]", "tables": lambda n: "".join(f"[[item]]\nname = \"n{i}\"\nsize = {i}\n" for i in range(n // 36)), "one long text": lambda n: 'a = "' + "x" * n + '"', "names with dots": lambda n: "".join(f"a{i}.b.c.d.e.f.g.h = 1\n" for i in range(n // 27))}
with tempfile.TemporaryDirectory() as d:
    for k, f in [(k, f) for k, f in kinds.items() if not sys.argv[3:] or k in sys.argv[3:]]:
        for mb in (1, 10):
            t = f(mb << 20); open(d + "/t.toml", "w").write(t); open(d + "/p.tanda", "w").write('let j: Json = read("t.toml").toml(); 1')
            best = {}; count = {}
            for turn in range(5):
                for w, exe in (("new", sys.argv[1]), ("old", sys.argv[2])) if turn % 2 else (("old", sys.argv[2]), ("new", sys.argv[1])):
                    s = os.times(); r = subprocess.run([exe, "p.tanda", "--seconds", "100"], cwd=d, capture_output=True, text=True); e = os.times(); c = e.children_user + e.children_system - s.children_user - s.children_system
                    best[w] = min(best.get(w, 1e9), c)
                    if r.stdout.strip() != "1": print("  ", k, mb, w, "ANSWER", (r.stdout + r.stderr)[:200])
            print(f"RESULT time {k}, {len(t) / (1 << 20):.1f} MB: new {best['new']:.2f} s, old {best['old']:.2f} s of the processor, {100 * best['new'] / max(best['old'], 0.01) - 100:+.0f} %", flush=True)
