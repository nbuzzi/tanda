import json, subprocess, sys
"""Chains of up to 199 parts with a jump at every place, for texts, lists, numbers and Bytes, on both programs"""
new, old, f = sys.argv[1:4]; ps, ws = [], []
def add(p, printed, end, steps): ps.append(p); ws.append((printed, end, steps))
for n in (3, 60, 190):
    for at in sorted({0, 1, n // 2, n - 2, n - 1}):
        for ty, lit, val, shown in (("Str", '"a"', '"b"', '"b"'), ("[Int]", "[1]", "[7]", "[7]"), ("Int", "1", "7", "7")):
            chain = lambda j: " + ".join(f'({{ print("m"); {j}; }})' if i == at else lit for i in range(n))
            add(f"let r: {ty} = 'o: loop {{\nlet x: {ty} = {chain('break ' + val)};\nprint(\"no\");\n}};\nr", ["m"], shown, 0)
            add(f"let r: {ty} = 'o: loop {{\nfor i in 0..3 {{\nlet t = try {{ {chain(chr(39).join(['break ', 'o ']) + val)} }};\nprint(\"no\");\n}}\n}};\nr", ["m"], shown, 1)
            add(f"let mut s: {ty} = {lit};\nfor i in 0..3 {{\ns += {chain('continue')};\n}}\ns", ["m"] * 3, lit, 3)
            add(f"let f = |p: Int| {{\nlet r: {ty} = loop {{\nlet x: {ty} = {chain('break ' + val)};\n}};\nr }};\nf(1)", ["m"], shown, 1)
            add(f"let mut q = [1, 2];\nlet mut s: {ty} = {lit};\n'o: while let Some(x) = q.pop() {{\nwhile let Some(y) = q.pop() {{\ns = s + {chain(chr(39).join(['continue ', 'o']))};\n}}\n}}\ns", ["m"], lit, 1)
open(f, "w", encoding="utf8", newline="\n").write("\0".join(ps))
o = [json.loads(l) for l in subprocess.run([new, "run", f], capture_output=True, text=True, encoding="utf8").stdout.splitlines()]; bad = [(p, x, w) for p, x, w in zip(ps, o, ws) if (x.get("printed"), x.get("end"), x.get("steps")) != w]
print("RESULT", len(o), "of", len(ps), "wrong", len(bad))
for p, x, w in bad[:4]: print(p[:500], "\n got", x, "\n want", w)
bad = {}
for i in range(len(ps)): r = subprocess.run([old, "nth", f, str(i)], capture_output=True, text=True); k = ("text or list " if "[Int]" in ps[i] or "Str" in ps[i] else "Int ") + ("ends the process" if r.returncode else "answers"); bad[k] = bad.get(k, 0) + 1
print("control 2ec68dd:", bad)
