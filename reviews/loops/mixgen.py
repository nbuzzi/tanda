"""Sums and other operators with sides that leave a loop. This file runs the programs itself and says what has to come out, with the steps.
mixgen.py make N SEED FILE WANT / mixgen.py compare OUT WANT FILE"""
import json, random, sys
class Brk(Exception):
    def __init__(s, at, v=None): s.at, s.v = at, v
class Cont(Exception):
    def __init__(s, at): s.at = at
class Ret(Exception): pass
class Fail(Exception): pass
class Skip(Exception): pass
TY = {"S": "Str", "I": "Int", "L": "[Int]"}
class Make:
    def __init__(s, seed): s.r = random.Random(seed); s.n = 0; s.left = 45
    def id(s): s.n += 1; return s.n
    def lit(s, t): return ("lit", t, {"S": s.r.choice(["a", "é", "bc", ""]), "I": s.r.randint(0, 5), "L": [s.r.randint(0, 9) for _ in range(s.r.randint(1, 2))]}[t])
    def target(s, c):
        ok = [(i, l["lab"] if i < len(c["loops"]) - 1 or s.r.random() < .4 else None) for i, l in enumerate(c["loops"]) if i == len(c["loops"]) - 1 or l["lab"] and all(m["lab"] != l["lab"] for m in c["loops"][i + 1:])]
        ok = [(i, n) for i, n in ok if n or i == len(c["loops"]) - 1]; return s.r.choice(ok) if ok else None
    def jump(s, c, d):
        r = s.r; t = s.target(c)
        if c["try"] and r.random() < .15: return ("fail",)
        if not t or not c["lam"] and r.random() < .06: return ("ret", s.e("S", c, d - 1)) if not c["lam"] else None
        i, lab = t; ty = c["loops"][i]["ty"]
        if r.random() < .3: return ("cont", i, lab)
        return ("brk", i, lab, s.e(ty, c, d - 1) if ty else None)
    def e(s, t, c, d):
        r = s.r; s.left -= 1; k = r.random()
        if d <= 0 or s.left < 0: return ("var", t) if k < .4 else s.lit(t)
        if k < .42:
            n = r.choice([2, 2, 3, 4, 6]); parts = [s.e(t, c, d - 1) for _ in range(n)]
            if r.random() < .3:
                j = s.jump(c, d)
                if j: parts[-1] = ("raw", j)
            return ("add", t, parts)
        if k < .64:
            j = s.jump(c, d)
            if not j: return s.lit(t)
            if r.random() < .5: return ("never", s.id(), j)
            return ("if", s.id(), r.randint(1, 3), r.randint(0, 2), j, s.e(t, c, d - 1))
        if k < .72: return ("tr", s.id(), s.e(t, c, d - 1))
        if k < .80:
            if t == "S": return ("f", [r.choice(["", "x", "ü "]) for _ in range(3)], s.e("I", c, d - 1), s.e("S", c, d - 1)) if r.random() < .7 else ("str", s.e("I", c, d - 1))
            if t == "I": return (r.choice(["sub", "mul"]), s.e("I", c, d - 1), s.e("I", c, 0)) if r.random() < .6 else ("len", s.e(r.choice("SL"), c, d - 1))
            return ("list", [s.e("I", c, d - 1) for _ in range(2)])
        if k < .88: return s.loopv(t, c, d)
        if k < .94: return ("try", t, s.e(t, {**c, "try": True}, d - 1), s.lit(t))
        return ("lam", t, s.id(), r.choice([True, False]), s.loopv(t, dict(loops=[], **{"try": False}, lam=True), d))
    def loopv(s, t, c, d):
        lab = s.r.choice(["a", "b", "out", None]); inner = {**c, "loops": c["loops"] + [dict(lab=lab, ty=t)]}; n = s.id()
        return ("loop", t, lab, n, s.r.randint(1, 3), s.lit(t), s.body(inner, d - 1), s.e(t, inner, d - 1))
    def body(s, c, d): return [s.st(c, d) for _ in range(s.r.randint(1, 3))]
    def st(s, c, d):
        r = s.r; k = r.random(); t = r.choice("SSILL")
        if d > 0 and k < .25:
            kind = r.choice(["for", "while", "whilelet"]); lab = r.choice(["a", "b", "out", None]); return (kind, lab, s.id(), r.randint(1, 3), s.body({**c, "loops": c["loops"] + [dict(lab=lab, ty=None)]}, d - 1))
        k = r.random(); e = s.e(t, c, d)
        if k < .3: return ("let", t, s.id(), e)
        if k < .6: return ("plus", t, e)
        if k < .75: return ("self", t, e)
        if k < .85: return ("front", t, e)
        if k < .93: return ("cmp", s.id(), t, e, s.e(t, c, d - 1), r.choice(["==", "!="]))
        return ("push", s.e("I", c, d))
V = {"S": "s", "I": "k", "L": "xs"}
def q(x): return json.dumps(x, ensure_ascii=False)
def lab(l): return f" '{l}" if l else ""
def head(l): return f"'{l}: " if l else ""
def J(j):
    if j[0] == "fail": return 'fail("no")'
    if j[0] == "ret": return "return " + R(j[1])
    if j[0] == "cont": return "continue" + lab(j[2])
    return "break" + lab(j[2]) + ((" (\n" + R(j[3]) + ")" if j[2] else " " + R(j[3])) if j[3] else "")
def R(e):
    k = e[0]
    if k == "lit": return q(e[2])
    if k == "var": return V[e[1]]
    if k == "raw": return J(e[1])
    if k == "add": return "(" + " + ".join(R(p) for p in e[2]) + ")"
    if k == "never": return f'({{ print("{e[1]}"); {J(e[2])}; }})'
    if k == "if": return f'(if k % {e[2]} == {e[3]} {{ print("{e[1]}"); {J(e[4])} }} else {{ {R(e[5])} }})'
    if k == "tr": return f'({{ print("{e[1]}"); {R(e[2])} }})'
    if k == "f": return f'f"{e[1][0]}{{{R(e[2])}}}{e[1][1]}{{{R(e[3])}}}{e[1][2]}"'
    if k == "str": return f"str({R(e[1])})"
    if k == "len": return f"({R(e[1])}).len()"
    if k in ("sub", "mul"): return f"({R(e[1])} {'-' if k == 'sub' else '*'} {R(e[2])})"
    if k == "list": return "[" + ", ".join(map(R, e[1])) + "]"
    if k == "try": return f"(match try {{ let y: {TY[e[1]]} = {R(e[2])}; y }} {{ Ok(y) => y, Err(_) => {R(e[3])} }})"
    if k == "loop": return f"({{ {NEW}\nlet mut n{e[3]} = 0;\n{head(e[2])}loop {{\nn{e[3]} += 1; if n{e[3]} > {e[4]} {{ break {R(e[5])}; }}\n{B(e[6])}\nbreak {R(e[7])};\n}} }})"
    if k == "lam": return f"({{ let f{e[2]} = |p: Int| {R(e[4])};\nf{e[2]}(1){' + ' + f'f{e[2]}(2)' if e[3] else ''} }})"
NEW = 'let mut s = "s"; let mut k = 1; let mut xs = [4];'
def B(b): return "\n".join(S(x) for x in b)
def S(x):
    k = x[0]
    if k == "for": return f"{head(x[1])}for i{x[2]} in 0..{x[3]} {{\nk += 1;\n{B(x[4])}\n}}"
    if k == "while": return f"let mut i{x[2]} = 0;\n{head(x[1])}while i{x[2]} < {x[3]} {{\ni{x[2]} += 1; k += 1;\n{B(x[4])}\n}}"
    if k == "whilelet": return f"let mut i{x[2]} = [{', '.join('7' * x[3])}];\n{head(x[1])}while let Some(z) = i{x[2]}.pop() {{\nk += 1;\n{B(x[4])}\n}}"
    if k == "let": return f"let v{x[2]}: {TY[x[1]]} = {R(x[3])}; print(f\"v{x[2]}={{v{x[2]}}}\");"
    if k == "plus": return f"{V[x[1]]} += {R(x[2])};"
    if k == "self": return f"{V[x[1]]} = {V[x[1]]} + {R(x[2])};"
    if k == "front": return f"{V[x[1]]} = {R(x[2])} + {V[x[1]]};"
    if k == "cmp": return f"if {R(x[3])} {x[5]} {R(x[4])} {{ print(\"c{x[1]}\"); }}"
    if k == "push": return f"xs.push({R(x[1])});"
def program(b): return f"fn work() -> Str {{\n{NEW}\n{B(b)}\nprint(f\"{{s}} {{k}} {{xs}}\");\n\"end\"\n}}\nprint(work());"
class Run:
    def __init__(s): s.out = []; s.steps = 1; s.did = 0; s.left = 0
    def p(s, x): s.out.append(str(x)); s.big(str(x))
    def big(s, v):
        if isinstance(v, int) and abs(v) > 1 << 60 or isinstance(v, str) and len(v.encode()) > 900 or isinstance(v, list) and len(v) > 30: raise Skip
        return v
    def jump(s, j, v, d):
        k = j[0]
        if k == "fail": raise Fail
        if k == "ret": raise Ret(s.e(j[1], v, d))
        if k == "cont": s.left += 1; raise Cont(j[1])
        x = s.e(j[3], v, d) if j[3] else None; s.left += 1; raise Brk(j[1], x)
    def show(s, v): return "[" + ",".join(map(str, v)) + "]" if isinstance(v, list) else str(v)
    def e(s, e, v, d):
        k = e[0]; s.did += 1
        if s.did > 60000: raise Skip
        if k == "lit": return e[2]
        if k == "var": return v[e[1]]
        if k == "raw": s.jump(e[1], v, d)
        if k == "add":
            got = [s.e(p, v, d) for p in e[2]]; x = got[0]
            for y in got[1:]: x = x + y
            return s.big(x)
        if k == "never": s.p(e[1]); s.jump(e[2], v, d)
        if k == "if":
            if v["I"] >= 0 and v["I"] % e[2] == e[3] or v["I"] < 0 and -(-v["I"] % e[2]) == e[3]: s.p(e[1]); s.jump(e[4], v, d)
            return s.e(e[5], v, d)
        if k == "tr": s.p(e[1]); return s.e(e[2], v, d)
        if k == "f": a = s.e(e[2], v, d); b = s.e(e[3], v, d); return s.big(f"{e[1][0]}{a}{e[1][1]}{b}{e[1][2]}")
        if k == "str": return str(s.e(e[1], v, d))
        if k == "len": return len(s.e(e[1], v, d))
        if k == "sub": a = s.e(e[1], v, d); return s.big(a - s.e(e[2], v, d))
        if k == "mul": a = s.e(e[1], v, d); return s.big(a * s.e(e[2], v, d))
        if k == "list": return [s.e(p, v, d) for p in e[1]]
        if k == "try":
            try: return s.e(e[2], v, d)
            except Fail: return e[3][2]
        if k == "loop":
            w = {"S": "s", "I": 1, "L": [4]}; n = 0
            while True:
                n += 1
                if n > e[4]: return e[5][2]
                try: s.b(e[6], w, d + 1); return s.e(e[7], w, d + 1)
                except Brk as x:
                    if x.at != d: raise
                    return x.v
                except Cont as x:
                    if x.at != d: raise
                    s.steps += 1
        if k == "lam":
            x = None
            for _ in range(2 if e[3] else 1): s.steps += 1; y = s.e(e[4], v, 0); x = y if x is None else x + y
            return s.big(x)
    def b(s, b, v, d):
        for x in b: s.st(x, v, d)
    def st(s, x, v, d):
        k = x[0]
        if k in ("for", "while", "whilelet"):
            for i in range(x[3]):
                if k == "for": s.steps += 1
                v["I"] += 1
                try: s.b(x[4], v, d + 1)
                except Brk as y:
                    if y.at != d: raise
                    break
                except Cont as y:
                    if y.at != d: raise
                if k != "for": s.steps += 1
        elif k == "let": s.p(f"v{x[2]}=" + s.show(s.e(x[3], v, d)))
        elif k in ("plus", "self"): v[x[1]] = s.big(v[x[1]] + s.e(x[2], v, d))
        elif k == "front": v[x[1]] = s.big(s.e(x[2], v, d) + v[x[1]])
        elif k == "cmp":
            a = s.e(x[3], v, d); b = s.e(x[4], v, d)
            if (a == b) == (x[5] == "=="): s.p(f"c{x[1]}")
        elif k == "push": n = s.e(x[1], v, d); v["L"] = s.big(v["L"] + [n])
def want(b):
    r = Run(); v = {"S": "s", "I": 1, "L": [4]}
    try: r.b(b, v, 0); r.p(f"{v['S']} {v['I']} {r.show(v['L'])}"); r.p("end")
    except Ret as x: r.p(x.args[0])
    except Skip: return None
    return dict(printed=r.out, steps=r.steps, left=r.left)
if sys.argv[1] == "make":
    n, seed = int(sys.argv[2]), int(sys.argv[3]); ps, ws, jumps, size = [], [], 0, 0
    for i in range(n):
        m = Make(seed * 1000003 + i); b = [(m.r.choice(["for", "while", "whilelet"]), m.r.choice(["a", "out", None]), m.id(), m.r.randint(1, 3), None) for _ in range(m.r.randint(1, 2))]
        for j, x in enumerate(b): m.left = 40; b[j] = (*x[:4], m.body(dict(loops=[dict(lab=x[1], ty=None)], **{"try": False}, lam=False), 3))
        w = want(b)
        if w is None or not w["left"] and i % 5: continue
        p = program(b)
        if len(p) > 6000: continue
        ps.append(p); ws.append(w); jumps += w["left"]; size += len(p)
        if size > 40_000_000: break
    open(sys.argv[4], "w", encoding="utf8", newline="\n").write("\0".join(ps)); json.dump(ws, open(sys.argv[5], "w"))
    print(len(ps), "programs", size // len(ps), "characters each,", jumps, "jumps that ran")
else:
    out = [json.loads(l) for l in open(sys.argv[2], encoding="utf8")]; ws = json.load(open(sys.argv[3])); ps = open(sys.argv[4], encoding="utf8").read().split("\0"); count = {}
    for o, w, p in zip(out, ws, ps):
        k = "refused " + o["refused"].split(" ")[0] if "refused" in o else "OTHER RESULT" if o["printed"] != w["printed"] or o["end"][:5] == "ERROR" else "right" if o["steps"] == w["steps"] else "OTHER STEPS"
        count.setdefault(k, []).append((len(p), p, o, w))
    print("RESULT", len(out), "of", len(ws), {k: len(v) for k, v in count.items()})
    for k, v in count.items():
        if k != "right":
            for x in sorted(v, key=lambda x: x[0])[:4]: print(f"--- {k}\n{x[1]}\n  got  {json.dumps(x[2], ensure_ascii=False)[:500]}\n  want {json.dumps(x[3], ensure_ascii=False)[:500]}")
