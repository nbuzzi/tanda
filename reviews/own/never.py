"""Sums with a side that never gives a value: return, break, continue, fail and ?, in chains, in f"...", in what is lent. A small model says what is printed."""
import collections, random, resource, subprocess, sys, time, json
own, main, seconds = sys.argv[1], sys.argv[2], float(sys.argv[3]); P = '/tmp/own-never.tanda'
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def run(t):
    try: r = subprocess.run([t, P], capture_output=True, text=True, timeout=20, preexec_fn=limit); return r.returncode, r.stdout.strip().split('\n'), r.stderr.strip()
    except subprocess.TimeoutExpired: return 'TIMEOUT', [], ''
class Err(Exception): pass
class Brk(Exception): pass
class Con(Exception): pass
class Ret(Exception):
    def __init__(s, v): s.v = v
TYPES = {'Str': ('Str', lambda n: f'"{"abc"[n % 3]}"', lambda n: 'abc'[n % 3], '{}.to_json()', lambda v: json.dumps(v)),
         'list': ('[Int]', lambda n: f'[{n}]', lambda n: [n], '{}.to_json()', lambda v: json.dumps(v, separators=(',', ':'))),
         'Bytes': ('Bytes', lambda n: f'"{"x" * n}".bytes()', lambda n: 'x' * n, '{}.len()', lambda v: str(len(v))),
         'V': ('V', lambda n: f'V {{ n: {n} }}', lambda n: ('V', n), '{}.n', lambda v: str(v[1])),
         'Int': ('Int', lambda n: str(n), lambda n: n, '{}', str)}
def add(a, b): return ('V', a[1] * 2 + b[1]) if isinstance(a, tuple) else a + b
class G:
    def __init__(g, r): g.r = r; g.t = r.choice(['Str', 'Str', 'list', 'list', 'Bytes', 'V', 'Int']); g.T, g.text, g.value, g.show, g.shown = TYPES[g.t]; g.never = 0; g.names = ['s']
    def lit(g): n = g.r.randint(1, 3); return g.text(n), g.value(n)
    def leaf(g):
        r = g.r; x = r.random(); t, v = g.lit()
        if x < .3: return t, lambda e: v
        if x < .45: return f'say({t})', lambda e: (e['out'].append(g.shown(v)), v)[1]
        if x < .6: n = r.choice(g.names); return n, lambda e: e[n]
        g.never += 1; kind = r.choice(['return', 'return', 'break', 'continue', 'fail', '?', 'if', 'block'])
        def leave(e):
            if kind in ('return', 'if', 'block'): raise Ret(v)
            raise {'break': Brk, 'continue': Con, 'fail': Err, '?': Err}[kind]
        if kind == 'return': return r.choice([f'{{ return {t}; }}', f'({{ return {t}; }})']), leave
        if kind in ('break', 'continue'): return f'{{ {kind}; }}', leave
        if kind == 'fail': return 'fail("e")', leave
        if kind == '?': return 'gone?', leave
        k = r.randint(0, 2); u, w = g.lit()
        def f(e):
            if e['k'] == k: raise Ret(v)
            return w
        return f'(if k == {k} {{ return {t}; }} else {{ {u} }})', f
    def ex(g, d=0):
        if d < 3 and g.r.random() < (.95, .55, .35)[d]:
            a, b = g.ex(d + 1), g.ex(d + 1); left = a[0] if d and g.r.random() < .5 or a[0][0] != '{' else f'({a[0]})'
            left = f'({left})' if left[0] == '{' or ' + ' in left and g.r.random() < .5 else left; right = f'({b[0]})' if ' + ' in b[0] else b[0]
            def f(e): x = a[1](e); return add(x, b[1](e))
            return f'{left} + {right}', f
        if g.t == 'Str' and g.r.random() < .15:
            a = g.ex(d + 1); q = a[0]
            if '"' not in q: return f'f"<{{{q}}}>"', lambda e: '<' + a[1](e) + '>'
        a = g.leaf(); return (f'({a[0]})' if a[0][0] == '{' else a[0]), a[1]
    def stmt(g):
        r = g.r; x = r.randrange(9); outer = g.names
        if x == 0:
            a = g.ex(); n = f'v{len(g.names)}'; g.names = g.names + [n]
            def f(e): e[n] = a[1](e)
            return f'let {n}: {g.T} = {a[0]};', f
        if x == 1:
            a = g.ex()
            def f(e): v = a[1](e); e['s'] = add(e['s'], v)
            return f's += {a[0]};', f
        if x == 2:
            a = g.ex()
            def f(e): e['s'] = add(e['s'], a[1](e))
            return f's = s + ({a[0]});', f
        if x == 3:
            a = g.ex()
            def f(e): e['out'].append(g.shown(a[1](e)))
            return f'say({a[0]});', f
        if x == 4:
            a = g.ex()
            def f(e): e['xs'][0] = a[1](e)
            return f'xs[0] = {a[0]};', f
        if x in (5, 6, 7):
            g.names = g.names + ['x']; first = g.lit(); a = g.ex(); g.names = outer; op = r.choice(['x += {};', 'x = x + ({});', 'x = {};'])
            def f(e):
                for i in range(len(e['xs'])):
                    e['x'] = e['xs'][i]
                    try: e['x'] = add(e['x'], first[1]); v = a[1](e); e['x'] = v if op == 'x = {};' else add(e['x'], v)
                    except Brk: e['xs'][i] = e['x']; break
                    except Con: e['xs'][i] = e['x']; continue
                    except Ret: e['xs'][i] = e['x']; raise
                    except Err: e['xs'][i] = e['x']; raise
                    e['xs'][i] = e['x']
            return f'for x in &mut xs {{ x += {first[0]}; {op.format(a[0])} }}', f
        a = g.stmt(); g.names = outer; n = f'r{r.randint(0, 999)}'
        def f(e):
            try: a[1](e)
            except Err: e['out'].append('caught')
        return f'let {n} = try {{ {a[0]} }}; if !{n}.is_ok() {{ print("caught"); }}', f
def program(seed):
    g = G(random.Random(seed)); body = [g.stmt() for _ in range(g.r.randint(1, 4))]; g.names = ['s']; last = g.ex() if g.r.random() < .4 else ('s', lambda e: e['s']); zero = g.lit(); a, b = g.lit(), g.lit()
    head = 'struct V { n: Int } impl V { fn add(self, o: V) -> V { V { n: self.n * 2 + o.n } } }\n' + f'fn say(v: {g.T}) -> {g.T} {{ print({g.show.format("v")}); v }}\n'
    text = head + f'fn t(k: Int, xs: &mut [{g.T}]) -> {g.T} {{ let mut s = {zero[0]}; let gone: Option<{g.T}> = None; for i in 0..2 {{ {" ".join(x[0] for x in body)} }} for j in 0..1 {{ return {last[0]}; }} s }}\n'
    text += f'let mut ys = [{a[0]}, {b[0]}];\nfor k in 0..3 {{ match try {{ t(k, &mut ys) }} {{ Ok(v) => {{ print({g.show.format("v")}); }} Err(m) => {{ print("error"); }} }} for y in ys {{ print({g.show.format("y")}); }} }}\n'
    out = []; ys = [a[1], b[1]]
    for k in range(3):
        e = {'out': out, 'k': k, 's': zero[1], 'xs': list(ys)}
        try:
            try:
                for i in range(2):
                    try:
                        for x in body: x[1](e)
                    except Brk: break
                    except Con: continue
                try: v = last[1](e)
                except (Brk, Con): v = e['s']
            except Ret as r: v = r.v
            out.append(g.shown(v)); ys = e['xs']
        except Err: out.append('error')
        out += [g.shown(y) for y in ys]
    return g.t, g.never, text, out
if __name__ == '__main__':
    c = collections.Counter(); bad = collections.Counter(); t0 = time.time(); seed = 0; tried = crashed = 0; refused = collections.Counter()
    while time.time() - t0 < seconds:
        seed += 1; t, never, text, want = program(seed)
        if not never: continue
        open(P, 'w').write(text); code, got, err = run(own); first = (err or got[0]).split('\n')[0]
        if first[:1] in 'CP' and first[1:4].isdigit(): c['refused'] += 1; refused[first.split(' ', 2)[-1][:90]] += 1; continue
        k = 'same' if code == 0 and got == want else 'CRASH' if isinstance(code, int) and (code < 0 or code > 2) else 'DIFFERENT'; c[k] += 1; c[f'{k} {t}'] += 1
        if k != 'same' and c[k] <= 4: print(f'== {k} seed {seed}\n{text}  exit {code} {err[:200]}\n  here  {got}\n  model {want}', flush=True)
        if tried < 60 and t in ('Str', 'list', 'Bytes'):
            open(P, 'w').write(text.replace('&mut ', '')) if False else None
            tried += 1
    print('programs', seed, dict(c)); [print(f'   {n:5} {m}') for m, n in refused.most_common(8)]
    # The control: forms without anything new, which main has to fail on
    for form in ('"a" + { return "b"; }', '[1] + { return [2]; }', '"a" + ({ return "b"; } + "c")', '({ return "b"; }) + "a"', '"a" + fail("e")', '"a" + { return "b"; } + "c"', 'f"{"a" + { return "b"; }}"'):
        T = '[Int]' if '[' in form else 'Str'; open(P, 'w').write(f'fn f() -> {T} {{ {form} }}\nlet r = try {{ f() }}; print(r.is_ok()); 1')
        a, b = run(own), run(main); print(f'{form:36} own: exit {a[0]} {a[1]} {a[2][:80]!r}   main: exit {b[0]} {b[1]} {b[2][-90:]!r}')
