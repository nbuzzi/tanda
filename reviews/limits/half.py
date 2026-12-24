"""Random changes of Json in many places, most of them near 256 levels, inside of try. A model says after each program what every place holds. Nothing may be half changed."""
exec(open('review/common.py').read()); import collections, copy, hashlib, random
class Bad(Exception): pass
def levels(v):
    best = 0; left = [(v, 0)]
    while left:
        x, d = left.pop()
        if isinstance(x, (list, dict)): d += 1; best = max(best, d); left.extend((y, d) for y in (x.values() if isinstance(x, dict) else x))
    return best
def fits(v):
    if levels(v) > 256: raise Bad
    return v
def deep(n):
    k = 1
    for _ in range(n): k = [k]
    return k
def text(v): return json.dumps(v, separators=(',', ':'), ensure_ascii=False)
def at(v, path):
    for p in path:
        if isinstance(p, str) and isinstance(v, dict) and p in v: v = v[p]
        elif isinstance(p, int) and isinstance(v, list) and p < len(v): v = v[p]
        else: raise Bad
    return v
def lit(v): return "{" + ", ".join(f"{k}: {lit(x)}" for k, x in v.items()) + "}" if isinstance(v, dict) else "[" + ", ".join(map(lit, v)) + "]" if isinstance(v, list) else str(v)
def dup(v): return json.loads(text(v))
def put(v, path, new):
    """a copy of v with new there"""
    v = dup(v); box = at(v, path[:-1]); p = path[-1]
    if isinstance(p, str) and isinstance(box, dict) or isinstance(p, int) and isinstance(box, list) and p < len(box): box[p] = new; return v
    raise Bad
START = {'j': {'a': 1, 'b': [2, {'c': 3}]}, 'k': {'a': [1]}, 's.j': {'a': {'b': 0}}, 's.l[0]': {'a': 5}, 'm["k"]': {'b': [0]}, 't.1': {'a': [0, 0]}, 'x[1][0]': {'a': 1}}
class G:
    def __init__(g, r): g.r = r
    def path(g, v, new):
        """a path that is there, or nearly"""
        out = []; r = g.r
        while isinstance(v, (dict, list)) and len(out) < 4 and (not out or r.random() < .6):
            keys = list(v) if isinstance(v, dict) else list(range(len(v)))
            p = r.choice(keys) if keys and r.random() < .9 else r.choice(['a', 'n']) if isinstance(v, dict) else 7
            out.append(p); v = v[p] if p in keys else None
        return out or ['a']
    def show(g, path): return ''.join(f'[{json.dumps(p)}]' for p in path)
    def value(g, st):
        r = g.r; x = r.random()
        if x < .5: n = r.choice([1, 2, 250, 251, 252, 253, 254, 254, 255, 255, 255, 256, 256]); return f'deep({n})', lambda st: deep(n)
        place = r.choice(list(st)); p = [] if r.random() < .5 else g.path(st[place], False); t = place + g.show(p)
        if x < .65: return t, lambda st: at(st[place], p)
        if x < .85: return f'wrap({t})', lambda st: fits([at(st[place], p)])
        return f'key({t})', lambda st: fits({'q': at(st[place], p)})
    def stmt(g, st):
        r = g.r; place = r.choice(list(st)); x = r.random(); v = g.value(st); p = g.path(st[place], True); q = [z for z in p[:-1]]
        def write(st, new): st[place] = fits(put(st[place], p, new))
        if x < .3: return f'{place}{g.show(p)} = {v[0]};', lambda st: write(st, v[1](st))
        if x < .5:
            name = r.choice(['a', 'b', 'n'])
            def f(st):
                new = v[1](st); box = at(st[place], q)
                if not isinstance(box, dict): raise Bad
                st[place] = fits(put(st[place], q + [name], new))
            return f'{place}{g.show(q)}.set("{name}", {v[0]});', f
        if x < .6:
            other = r.choice(list(st))
            def f(st): new = v[1](st); st[other] = new
            return f'{other} = {v[0]};', f
        if x < .67:
            def f(st): st[place] = fits([st[place]])
            return f'{place} = [{place}];', f
        if x < .75:
            def f(st): write(st, v[1](st)); st['n'] += 3
            return f'n += {{ {place}{g.show(p)} = {v[0]}; 1 }} + 2;', f
        if x < .82:
            def f(st): new = v[1](st); st['l'] = st['l'] + [fits([new])]
            return f's.l.push(wrap({v[0]}));', f
        if x < .88:   # a copy that a closure changes: what it was made of stays
            def f(st):
                new = v[1](st)
                try: put(at(st[place], []), ['a'], fits([new])); fits(put(st[place], ['a'], [new])); st['n'] += 100
                except Bad: st['n'] += 1000
            return f'n += (|c: Json, w: Json| {{ let mut d = c; match try {{ d["a"] = [w]; }} {{ Ok(_) => 100, Err(e) => if txt(d) == txt(c) {{ 1000 }} else {{ -7 }} }} }})({place}, {v[0]});', f
        if x < .94:
            def f(st):
                new = v[1](st); base = st[place]
                for i in range(4):
                    try: fits(put(base, ['a'], fits(wrapn(new, i)))); st['n'] += 1
                    except Bad: st['n'] += 10
            return f'{{ let w = {v[0]}; let c = {place}; n += (0..4).par_map(|i| {{ let mut d = c; match try {{ d["a"] = many(w, i); }} {{ Ok(_) => 1, Err(e) => if txt(d) == txt(c) {{ 10 }} else {{ -7 }} }} }}).sum(); }}', f
        def f(st):
            new = v[1](st); st['l'] = st['l'] + [new]; st['l2'] = fits([st['s.l[0]']] + st['l']); st['l'] = st['l'][:-1]
        return f'{{ let u: Json = s.l + [{v[0]}]; }}', f
def wrapn(v, n):
    for _ in range(n): v = [v]
    return v
HEAD = HELP + '''struct S { j: Json, l: [Json] }
fn wrap(j: Json) -> Json { [j] }
fn key(j: Json) -> Json { let y: Json = {q: j}; y }
fn many(j: Json, n: Int) -> Json { let mut k = j; for i in 0..n { k = [k]; } k }
fn txt(j: Json) -> Str { j.to_json() }
fn mark(j: Json) -> Str { j.to_json().bytes().sha256()[..10] }
'''
def program(seed):
    r = random.Random(seed); g = G(r); st = dup(START); st['n'] = 0; st['l'] = []; hidden = ('n', 'l', 'l2'); lines = []; out = []; told = 0
    decl = [f'let mut j: Json = {lit(START["j"])};', f'let mut k: Json = {lit(START["k"])};', f'let sj: Json = {lit(START["s.j"])}; let s0: Json = {lit(START["s.l[0]"])}; let mut s = S {{ j: sj, l: [s0] }};',
            f'let m0: Json = {lit(START["m[" + chr(34) + "k" + chr(34) + "]"])}; let mut m = {{"k": m0}};', f'let t0: Json = {lit(START["t.1"])}; let mut t = (1, t0);', f'let x0: Json = {lit(START["x[1][0]"])}; let mut x = [[x0], [x0]]; let mut n = 0;']
    for _ in range(r.randint(3, 9)):
        view = {a: b for a, b in st.items() if a not in hidden}; steps = [g.stmt(view) for _ in range(r.choice([1, 1, 1, 2, 3]))]; times = r.choice([1, 1, 2, 2, 3]); body = ' '.join(a for a, _ in steps)
        lines.append(f'for turn in 0..{times} {{ match try {{ {body} }} {{ Ok(_) => print("ok"), Err(e) => print(if e.contains("nested") {{ "deep" }} else {{ "other" }}) }} }}')
        for _ in range(times):
            try:
                for _, f in steps: f(st)
                out.append('ok')
            except Bad: out.append('E'); told += 1
        lines.append('print(f"{mark(j)} {mark(k)} {mark(s.j)} {mark(s.l[0])} {mark(m["k"])} {mark(t.1)} {mark(x[1][0])} {mark(x[0][0])} {s.l.len()} {n}");')
        out.append(' '.join(hashlib.sha256(text(st[a]).encode()).hexdigest()[:10] for a in START) + ' ' + hashlib.sha256(text(START['x[1][0]']).encode()).hexdigest()[:10] + f' {1 + len(st["l"])} {st["n"]}')
    return HEAD + '\n'.join(decl + lines), out, told
if __name__ == '__main__':
    seconds = float(sys.argv[3]); t0 = time.time(); seed = int(sys.argv[4]) if len(sys.argv) > 4 else 0; c = collections.Counter(); why = collections.Counter(); ended = asked = 0
    while time.time() - t0 < seconds:
        seed += 1; source, want, told = program(seed); a = run(own, source, wait=30); got = a[1].split('\n'); deeps = got.count('deep'); got = ['E' if x in ('deep', 'other') else x for x in got]
        if a[2][:1] in ('C', 'P') and a[2][1:4].isdigit(): c['refused'] += 1; why[a[2].split('\n')[0][:150]] += 1; continue
        good = a[0] == 0 and got == want; c['same' if good else 'DIFFERENT'] += 1; c['caught errors'] += told; c['of them too deep'] += deeps
        if not good and c['DIFFERENT'] <= 5: first = next((i for i, (x, y) in enumerate(zip(got, want)) if x != y), min(len(got), len(want))); print(f'== seed {seed}: exit {a[0]} {a[2][:300]}\n{source[len(HEAD):][:3000]}\nline {first}: here {got[first:first + 2]}\n        model {want[first:first + 2]}', flush=True)
        if deeps and asked < 60: b = run(main, source, wait=30); asked += 1; ended += b[0] == 1 and 'R009' in b[2]
    print('programs', dict(c)); [print(f'   {n:5} {m}') for m, n in why.most_common(8)]; print(f'CONTROL: of {asked} programs with a caught error of depth, main ends {ended} with R009')
