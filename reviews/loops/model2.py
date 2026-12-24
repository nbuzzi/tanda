"""Random programs with labels, while let, break value, try, lambdas and match; this file runs them itself and says what has to come out.
python model.py make N SEED FILE WANT   /   python model.py compare OUT WANT"""
import json, random, sys

class Fail(Exception): pass
class Ret(Exception): pass
class Brk(Exception):
    def __init__(s, at, v=None): s.at, s.v = at, v
class Cont(Exception):
    def __init__(s, at): s.at = at
class Long(Exception): pass

LABELS = ["a", "b", "out", "x1"]
class Maker:
    def __init__(s, seed): s.r = random.Random(seed); s.n = 0; s.size = 0
    def name(s, p): s.n += 1; return f"{p}{s.n}"
    def label(s): return s.r.choice(LABELS) if s.r.random() < .6 else None
    def target(s, loops, pred=lambda l: True):
        """An index into loops and how it is written, or None"""
        ok = []
        for i, l in enumerate(loops):
            if not pred(l): continue
            if i == len(loops) - 1: ok.append((i, None))
            if l["label"] and all(m["label"] != l["label"] for m in loops[i + 1:]): ok.append((i, l["label"]))
        return s.r.choice(ok) if ok else None
    def cond(s, vs):
        r = s.r
        if vs and r.random() < .8:
            return ("mod", r.choice(vs), r.randint(2, 4), r.randint(0, 2))
        return ("fuel", r.randint(2, 5), r.randint(0, 2))
    def value(s, ty, vs, loops, tr, d):
        r = s.r
        k = r.random()
        if ty == "opt": return ("none",) if k < .4 else ("some", s.value("int", vs, loops, tr, d))
        if ty == "num": return ("float", r.randint(0, 9)) if k < .4 else s.value("int", vs, loops, tr, d)
        if ty == "str": return ("text", r.choice(["s", "ñ", ""]), r.choice(vs) if vs else None)
        if ty == "list": return ("list", [r.choice(vs) if vs and r.random() < .5 else r.randint(0, 9) for _ in range(r.randint(0, 3))])
        if d > -2 and r.random() < .35: return ("args", r.randint(0, 5), [s.value("int", vs, loops, tr, d - 1) for _ in range(3)])
        if tr is not None and loops and vs and r.random() < .35:
            t = s.target(loops)
            if t: return ("orjump", s.cond(vs), s.jump(loops, vs, tr, -5, t), r.choice(vs))
        if k < .4 or not vs: return ("lit", r.randint(0, 9))
        if k < .7: return ("plus", r.choice(vs), r.randint(0, 5))
        if k < .8 and d > 0:
            return ("vloop", s.label(), s.value("int", vs, [], tr, 0))
        if k < .9 and loops and tr is not None:
            t = s.target(loops)
            if t: return ("orjump", s.cond(vs), s.jump(loops, vs, tr, 0, t), r.choice(vs))
        return ("var", r.choice(vs))
    def jump(s, loops, vs, tr, d, t=None):
        r = s.r
        t = t or s.target(loops)
        i, lab = t; l = loops[i]
        if r.random() < .4: return ("cont", i, lab)
        if l["ty"] == "drop": return ("break", i, lab, s.value(r.choice(["int", "str"]), vs, loops, None, 0) if r.random() < .5 else None)
        if l["ty"]: return ("break", i, lab, s.value(l["ty"], vs, loops, tr, d))
        return ("break", i, lab, None)
    def body(s, loops, vs, tr, d):
        vs = list(vs); out = []
        for _ in range(s.r.randint(1, 4)):
            st = s.stmt(loops, vs, tr, d); out.append(st); s.size += 1
            if st[0] in ("let",) and st[2] in ("int",): vs.append(st[1])
        return out
    def stmt(s, loops, vs, tr, d):
        r = s.r; k = r.random()
        if r.random() < .25: return ("show", s.name("s"), s.value("int", vs, loops, tr, 0))
        if d <= 0 or s.size > 25 or k < .2: return ("log", s.name("t"), r.choice(vs) if vs else None)
        if k < .42 and loops:
            j = s.jump(loops, vs, tr, d - 1)
            return ("if", s.cond(vs), s.body(loops, vs, tr, 0) + [j])
        if k < .47: return ("if", s.cond(vs), s.body(loops, vs, tr, d - 1))
        if k < .57:
            v = s.name("i"); lab = s.label()
            head = None
            if loops and r.random() < .3: head = (s.cond(vs), s.jump(loops, vs, tr, 0))
            kind = r.choice(["range", "list", "str"])
            return ("for", lab, v, kind, r.randint(0, 4), head, s.body(loops + [dict(label=lab, ty=None)], vs + ([v] if kind != "str" else []), tr, d - 1))
        if k < .64:
            v = s.name("w"); lab = s.label()
            return ("while", lab, v, r.randint(0, 4), s.body(loops + [dict(label=lab, ty=None)], vs + [v], tr, d - 1))
        if k < .73:
            v = s.name("p"); lab = s.label(); head = None
            if loops and r.random() < .4: head = (s.cond(vs), s.jump(loops, vs, tr, 0))
            return ("whilelet", lab, s.name("q"), v, r.randint(0, 4), head, s.body(loops + [dict(label=lab, ty=None)], vs + [v], tr, d - 1))
        if k < .78:
            lab = s.label()
            return ("loop", lab, s.body(loops + [dict(label=lab, ty="drop")], vs, tr, d - 1))
        if k < .88:
            lab = s.label(); ty = r.choice(["int", "int", "str", "list", "opt", "num"]); inner = loops + [dict(label=lab, ty=ty)]
            b = s.body(inner, vs, tr, d - 1)
            b.append(("if", ("fuel", r.randint(1, 3), 0), [("break", len(loops), None, s.value(ty, vs, inner, tr, 0))]))
            if ty == "num": b.append(("if", ("fuel", 7, 1), [("break", len(loops), None, ("float", 3))]))
            if ty == "opt": b.append(("if", ("fuel", 7, 1), [("break", len(loops), None, ("some", ("lit", 1)))]))
            return ("let", s.name("v"), ty, lab, b)
        if k < .95: return ("try", s.body(loops, vs, True, d - 1), s.cond(vs))
        if k < .97: return ("if", s.cond(vs), [("ret",)])
        if k < .985: return ("lambda", s.name("f"), r.choice(LABELS), r.randint(0, 4))
        return ("match", r.choice(vs) if vs else None, s.body(loops, vs, tr, d - 1), s.jump(loops, vs, tr, 0) if loops else ("log", s.name("t"), None))

ARGS = ["add3($0, $1, $2)", "with(log, $0, $1, $2)", "[$0, $1, $2][1]", "($0, log, $1, $2).2", "R { a: log, b: $0, c: [$1], d: $2 }.c[0]", "($0) * 0 + ((log, $1).1) + ($2) * 0"]
PRE = "struct R { a: [Str], b: Int, c: [Int], d: Int }\nfn add3(a: Int, b: Int, c: Int) -> Int { b }\nfn with(l: [Str], a: Int, b: Int, c: Int) -> Int { b + l.len() * 0 }\n"
def lab(l): return f" '{l}" if l else ""
def head(l): return f"'{l}: " if l else ""
def cond(c): return f"{c[1]} % {c[2]} == {c[3]}" if c[0] == "mod" else f"fuel % {c[1]} == {c[2]}"
def val(v):
    k = v[0]
    if k == "none": return "None"
    if k == "some": return f"Some({val(v[1])})"
    if k == "float": return f"{v[1]}.5"
    if k == "text": return f'f"{v[1]}{{{v[2]}}}"' if v[2] else f'"{v[1]}"'
    if k == "list": return "[" + ", ".join(map(str, v[1])) + "]"
    if k == "lit": return str(v[1])
    if k == "plus": return f"{v[1]} + {v[2]}"
    if k == "vloop": return f"{head(v[1])}loop {{ break{lab(v[1])} {val(v[2])}; }}"
    if k == "args": return ARGS[v[1]].replace("$0", val(v[2][0])).replace("$1", val(v[2][1])).replace("$2", val(v[2][2]))
    if k == "orjump": return f"if {cond(v[1])} {{ {one(v[2])} }} else {{ {v[3]} }}"
    return v[1]
def one(st, sugar=True):
    k = st[0]; b = lambda x: "{ " + " ".join(one(y, sugar) for y in x) + " }"
    fuel = "fuel -= 1; if fuel < 0 { return log; } "
    lb = lambda x: "{ " + fuel + " ".join(one(y, sugar) for y in x) + " }"
    pre = lambda h: f"if {cond(h[0])} {{ {one(h[1])} }} " if h else ""
    if k == "log": return f'log.push(f"{st[1]}:{{{st[2]}}}");' if st[2] else f'log.push("{st[1]}");'
    if k == "show": return f'let {st[1]} = {val(st[2])}; log.push(f"{st[1]}={{{st[1]}}}");'
    if k == "if": return f"if {cond(st[1])} {b(st[2])}"
    if k == "cont": return f"continue{lab(st[2])};"
    if k == "break": return f"break{lab(st[2])}{' ' + val(st[3]) if st[3] else ''};"
    if k == "ret": return "return log;"
    if k == "for":
        n = st[4]; it = {"range": f"0..{n}", "list": "[" + ", ".join(str(5 - i) for i in range(n)) + "]", "str": '"' + "xñz!"[:n] + '"'}[st[3]]
        return f"{head(st[1])}for {st[2]} in {'{ ' + pre(st[5]) + it + ' }' if st[5] else it} {lb(st[6])}"
    if k == "while": return f"let mut {st[2]} = 0; {head(st[1])}while {st[2]} < {st[3]} {{ {st[2]} += 1; {lb(st[4])[2:]}"
    if k == "whilelet":
        q = f"let mut {st[2]}: [Int] = [{', '.join(str(i) for i in range(st[4]))}]; "
        e = f"{{ {pre(st[5])}{st[2]}.pop() }}" if st[5] else f"{st[2]}.pop()"
        return f"{q}{head(st[1])}while let Some({st[3]}) = {e} {lb(st[6])}"
    if k == "loop": return f"{head(st[1])}loop {lb(st[2])}"
    if k == "let":
        v = st[1]; show = {"int": f"{{{v}}}", "str": f"{{{v}}}", "num": f"{{{v}}}", "list": f"{{{v}.len()}}", "opt": f"{{{v}.or(-1)}}"}[st[2]]
        return f'let {v} = {head(st[3])}loop {lb(st[4])}; log.push(f"{v}={show}");'
    if k == "try": return f'match try {{ {" ".join(one(y, sugar) for y in st[1])} if {cond(st[2])} {{ [0][9]; }} }} {{ Ok(_) => {{ }}, Err(_) => {{ log.push("err"); }} }}'
    if k == "lambda": return f"let {st[1]} = |p: Int| {{ '{st[2]}: loop {{ for j in 0..3 {{ if j == p {{ break '{st[2]} j * 10; }} }} break -1; }} }}; log.push(f\"{{{st[1]}({st[3]})}}\");"
    if k == "match": return f"match {st[1] or 'fuel'} % 3 {{ 0 => {b(st[2])}, 1 => {{ {one(st[3], sugar)} }}, _ => {{ }} }}"
def program(body): return PRE + "fn work() -> [Str] { let mut log: [Str] = []; let mut fuel = 60; " + "\n".join(one(x) for x in body) + ' log.push("end"); log }\nprint(work().join(" "));'

class Run:
    def __init__(s): s.log = []; s.fuel = 60; s.steps = 1; s.long = 0
    def cond(s, c, e): x = e[c[1]] if c[0] == "mod" else s.fuel; m = c[2] if c[0] == "mod" else c[1]; w = c[3] if c[0] == "mod" else c[2]; return rem(x, m) == w
    def val(s, v, e):
        k = v[0]
        if k == "none": return None
        if k == "some": return s.val(v[1], e)
        if k == "float": return v[1] + .5
        if k == "text": return v[1] + (str(e[v[2]]) if v[2] else "")
        if k == "list": return [e[x] if isinstance(x, str) else x for x in v[1]]
        if k == "lit": return v[1]
        if k == "plus": return e[v[1]] + v[2]
        if k == "vloop": return s.val(v[2], e)
        if k == "args":
            got = [s.val(x, e) for x in v[2]]
            if v[1] < 2: s.steps += 1
            return got[1]
        if k == "orjump":
            if s.cond(v[1], e): s.do(v[2], e)
            return e[v[3]]
        return e[v[1]]
    def body(s, b, e):
        e = dict(e)
        for st in b: s.do(st, e)
    def turn(s, b, e, at):
        """One turn. True when the loop is left. `at` is its number."""
        try:
            s.fuel -= 1
            if s.fuel < 0: raise Ret
            s.body(b, e)
        except Brk as x:
            if x.at != at: raise
            s.got = x.v; return True
        except Cont as x:
            if x.at != at: raise
        return False
    def do(s, st, e):
        k = st[0]; d = e["#"]; inner = {**e, "#": d + 1}
        s.long += 1
        if s.long > 200000: raise Long
        if k == "log": s.log.append(st[1] + (f":{e[st[2]]}" if st[2] else ""))
        elif k == "show": s.log.append(f"{st[1]}={s.val(st[2], e)}")
        elif k == "if":
            if s.cond(st[1], e): s.body(st[2], e)
        elif k == "cont": raise Cont(st[1])
        elif k == "break": raise Brk(st[1], s.val(st[3], e) if st[3] else None)
        elif k == "ret": raise Ret
        elif k == "for":
            if st[5] and s.cond(st[5][0], e): s.do(st[5][1], e)
            for i in range(st[4]):
                s.steps += 1
                if s.turn(st[6], {**inner, st[2]: i if st[3] == "range" else 5 - i}, d): break
        elif k == "while":
            i = 0
            while i < st[3]:
                i += 1
                if s.turn(st[4], {**inner, st[2]: i}, d): break
                s.steps += 1
        elif k == "whilelet":
            q = list(range(st[4]))
            while True:
                if st[5] and s.cond(st[5][0], e): s.do(st[5][1], e)
                if not q: break
                if s.turn(st[6], {**inner, st[3]: q.pop()}, d): break
                s.steps += 1
        elif k == "loop":
            while not s.turn(st[2], inner, d): s.steps += 1
        elif k == "let":
            while not s.turn(st[4], inner, d): s.steps += 1
            v = s.got; e[st[1]] = v
            s.log.append(f"{st[1]}=" + (str(len(v)) if st[2] == "list" else str(-1 if v is None else v) if st[2] == "opt" else str(float(v)) if st[2] == "num" else str(v)))
        elif k == "try":
            try:
                s.body(st[1], e) if False else None
                f = dict(e)
                for x in st[1]: s.do(x, f)
                if s.cond(st[2], e): raise Fail
            except Fail: s.log.append("err")
        elif k == "lambda":
            s.steps += 1; p = st[3]
            s.steps += min(p + 1, 3); s.log.append(str(p * 10 if p < 3 else -1))
        elif k == "match":
            m = rem(e[st[1]] if st[1] else s.fuel, 3)
            if m == 0: s.body(st[2], e)
            elif m == 1: s.do(st[3], dict(e))
def rem(a, b): return a - b * int(a / b)
def want(body):
    r = Run()
    try: r.body(body, {"#": 0}); r.log.append("end")
    except Ret: pass
    except Long: return None
    size = len(" ".join(r.log).encode()) // 1024
    return dict(log=" ".join(r.log), steps=r.steps + len(r.log) // 32 + 2 * size)

if sys.argv[1] == "make":
    n, seed = int(sys.argv[2]), int(sys.argv[3]); ps, ws = [], []
    for i in range(n):
        m = Maker(seed * 1000003 + i); b = []
        vs = []
        for _ in range(m.r.randint(2, 5)):
            m.size = 0; st = m.stmt([], vs, None, 5); b.append(st)
            if st[0] == "let" and st[2] == "int": vs.append(st[1])
        w = want(b)
        if w is None: continue
        ps.append(program(b)); ws.append(w)
    open(sys.argv[4], "w", encoding="utf8", newline="\n").write("\0".join(ps)); json.dump(ws, open(sys.argv[5], "w"))
    print(len(ps), "programs", sum(len(p) for p in ps) // len(ps), "characters each")
else:
    out = [json.loads(l) for l in open(sys.argv[2], encoding="utf8")]; ws = json.load(open(sys.argv[3])); ps = open(sys.argv[4], encoding="utf8").read().split("\0")
    count = {}
    for o, w, p in zip(out, ws, ps):
        k = "refused " + o["refused"].split(" ")[0] if "refused" in o else "right" if o["printed"] == [w["log"]] and o["steps"] == w["steps"] else "OTHER STEPS" if o["printed"] == [w["log"]] else "OTHER RESULT"
        count.setdefault(k, []).append((len(p), p, o, w))
    print("RESULT", len(out), len(ws), {k: len(v) for k, v in count.items()})
    for k, v in count.items():
        if k != "right":
            for x in sorted(v, key=lambda x: x[0])[:4]: print(f"--- {k}\n{x[1]}\n  got {json.dumps(x[2])[:600]}\n  want {json.dumps(x[3])[:600]}")
