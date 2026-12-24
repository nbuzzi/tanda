"""Lists of records together with lent places, for the number with own-types and fast-vm: random programs, and a model that says what every place holds after each step."""
import collections, json, random, resource, subprocess, sys, time
own, seconds = sys.argv[1], float(sys.argv[2]); P = '/tmp/own-recs.tanda'
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30)); resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
class Err(Exception): pass
HEAD = '''struct V { x: Int, y: Int }
struct R { a: Int, f: Float, s: Str, v: V, l: [Int] }
struct Box { rs: [R], n: Int }
impl V { fn turn(&mut self, d: Int) -> Int { self.x += d; self.y -= d; self.x } }
impl R {
  fn up(&mut self, d: Int) { self.a += d; self.v.x += 1; }
  fn risky(&mut self, d: Int) -> Int { self.a += d; self.l.push(d); if self.a % 3 == 0 { fail("three"); } self.l.len() }
  fn total(self) -> Int { self.a + self.v.x * 10 + self.l.sum() }
}
fn inc(n: &mut Int, d: Int) { n += d; }
fn both(r: &mut R, n: &mut Int) { r.a += n; n += r.v.y; r.s += "b"; }
fn all(rs: &mut [R], d: Int) { for r in &mut rs { r.a += d; } rs[0].v.turn(d); }
fn make(k: Int) -> R { R { a: k, f: 0.5, s: "s", v: V { x: k, y: 2 * k }, l: [k] } }
'''
def make(k): return {'a': k, 'f': .5, 's': 's', 'v': {'x': k, 'y': 2 * k}, 'l': [k]}
def copy(v): return json.loads(json.dumps(v))
def turn(v, d): v['x'] += d; v['y'] -= d; return v['x']
def risky(r, d):
    r['a'] += d; r['l'].append(d)
    if r['a'] % 3 == 0: raise Err
    return len(r['l'])
def total(r): return r['a'] + r['v']['x'] * 10 + sum(r['l'])
class G:
    def __init__(g, r): g.r = r
    def on(g, e, get, d=0):
        """Something that changes the record at e. get(st) is the record of the model."""
        r = g.r; k = r.randint(-3, 5); x = r.randrange(17); i = r.choice([0, 0, 0, 1, 5])
        def m(f): return lambda st: f(st, get(st))
        if x == 0: return f'{e}.a += {k};', m(lambda st, q: q.update(a=q['a'] + k))
        if x == 1: return f'inc(&mut {e}.a, {k});', m(lambda st, q: q.update(a=q['a'] + k))
        if x == 2: return f'inc(&mut {e}.v.y, {k});', m(lambda st, q: q['v'].update(y=q['v']['y'] + k))
        if x == 3:
            def f(st, q): z = turn(q['v'], k); st['n'] += z
            return f'let z = {e}.v.turn({k}); n += z;', m(f)
        if x == 4: return f'{e}.up({k});', m(lambda st, q: (q.update(a=q['a'] + k), q['v'].update(x=q['v']['x'] + 1)))
        if x == 5:
            def f(st, q): z = risky(q, k); st['n'] += z
            return f'let z = {e}.risky({k}); n += z;', m(f)
        if x == 6: return f'both(&mut {e}, &mut n);', m(lambda st, q: (q.update(a=q['a'] + st['n']), st.update(n=st['n'] + q['v']['y']), q.update(s=q['s'] + 'b')))
        if x == 7:
            def f(st, q):
                if i >= len(q['l']): raise Err
                q['l'][i] += k
            return f'inc(&mut {e}.l[{i}], {k});', m(f)
        if x == 8: return f'{e}.s += "z"; {e}.f += 0.5;', m(lambda st, q: q.update(s=q['s'] + 'z', f=q['f'] + .5))
        if x == 9: return f'match &mut {e}.v {{ w => {{ w.x += {k}; w.y = w.x; }} }}', m(lambda st, q: (q['v'].update(x=q['v']['x'] + k), q['v'].update(y=q['v']['x'])))
        if x == 10: return f'for w in &mut {e}.l {{ w += {k}; }}', m(lambda st, q: q.update(l=[w + k for w in q['l']]))
        if x == 11: return f'{e} = make({k});', m(lambda st, q: q.update(make(k)))
        if x == 12: return f'let old = {e}; {e}.a += 1; n += old.a; {e}.v = old.v;', m(lambda st, q: (st.update(n=st['n'] + q['a']), q.update(a=q['a'] + 1)))
        if x == 13 and d < 2:
            q_ = f'q{d}'; a = g.on(q_, get, d + 1); return f'match &mut {e} {{ {q_} => {{ {a[0]} {q_}.a += 1; }} }}', m(lambda st, q: (a[1](st), q.update(a=q['a'] + 1)))
        if x == 14:
            def f(st, q):
                if q['a'] > 4: raise Err
            return f'if {e}.a > 4 {{ fail("big"); }}', m(f)
        if x == 15:
            def f(st, q):
                q['a'] += k
                if q['a'] % 2 == 0: raise Err
                q['a'] += 10
            return f'match &mut {e} {{ u => {{ u.a += {k}; if u.a % 2 == 0 {{ fail("even"); }} u.a += 10; }} }}', m(f)
        def f(st, q):
            try: risky(q, k); q['a'] += 100
            except Err: q['a'] += 1000
        return f'match try {{ {e}.risky({k}); }} {{ Ok(_) => {{ {e}.a += 100; }} Err(w) => {{ {e}.a += 1000; }} }}', m(f)
    def stmt(g):
        r = g.r; x = r.randrange(12); name = r.choice(['xs', 'xs', 'b.rs', 'm["k"]', 'g[1]']); i = r.choice([0, 1, 2, 2, 9]); k = r.randint(0, 4); top = lambda st: st['r'][-1]
        def at(st):
            if i >= len(st[name]): raise Err
            return st[name][i]
        if x < 4: return g.on(f'{name}[{i}]', at)
        if x == 4:
            a = [g.on('r', top) for _ in range(r.randint(1, 2))]; stop = r.choice(['', '', f'if r.a > {k + 3} {{ break; }}', 'if r.a % 2 == 0 { continue; }'])
            def f(st):
                for q in st[name]:
                    if 'break' in stop and q['a'] > k + 3: break
                    if 'continue' in stop and q['a'] % 2 == 0: continue
                    st['r'].append(q)
                    try:
                        for _, h in a: h(st)
                    finally: st['r'].pop()
            return f'for r in &mut {name} {{ {stop} {" ".join(t for t, _ in a)} }}', f
        if x == 5:
            a = g.on(f'{name}[i]', lambda st: st[name][st['i']])
            def f(st):
                for z in range(len(st[name])): st['i'] = z; a[1](st)
            return f'for i in 0..{name}.len() {{ {a[0]} }}', f
        if x == 6:
            a = g.on('r', top)
            def f(st):
                q = at(st); q['a'] += 1; st['r'].append(q)
                try: a[1](st)
                finally: st['r'].pop()
            return f'match &mut {name}[{i}] {{ r => {{ r.a += 1; {a[0]} }} }}', f
        if x == 7:
            def f(st):
                for q in st[name]: q['a'] += k
                turn(st[name][0]['v'], k)
            return f'all(&mut {name}, {k});', f
        if x == 8: return f'{name}.push(make({k}));', lambda st: st[name].append(make(k))
        if x == 9:
            def f(st): st['n'] += total(st[name][0]); st[name][0]['a'] += k
            return f'let c = {name}; {name}[0].a += {k}; n += c[0].total();', f
        if x == 10:
            def f(st): at(st); st[name][i], st[name][0] = copy(st[name][0]), copy(st[name][i])
            return f'let c = {name}[{i}]; {name}[{i}] = {name}[0]; {name}[0] = c;', f
        a = g.on('r', top)
        def f(st):
            q = copy(st[name][0]); st['r'].append(q)
            try: a[1](st)
            finally: st['r'].pop()
            st['n'] += q['a']
        return f'{{ let mut r = {name}[0]; {a[0]} n += r.a; }}', f
NAMES = ['xs', 'b.rs', 'm["k"]', 'g[1]']
def program(seed):
    g = G(random.Random(seed)); st = {name: [make(i + j) for i in range(3)] for j, name in enumerate(NAMES)}; st.update(n=0, i=0, r=[])
    lines = ['let mut xs = [make(0), make(1), make(2)]; let mut b = Box { rs: [make(1), make(2), make(3)], n: 0 }; let mut m = {"k": [make(2), make(3), make(4)]}; let mut g = [[make(7)], [make(3), make(4), make(5)]]; let mut n = 0;']; out = []
    for _ in range(g.r.randint(3, 9)):
        steps = [g.stmt() for _ in range(g.r.randint(1, 3))]; lines.append(f'match try {{ {" ".join(a for a, _ in steps)} }} {{ Ok(_) => print("ok"), Err(e) => print("E") }}')
        try:
            for _, f in steps: f(st)
            out.append('ok')
        except Err: out.append('E')
        lines.append('print({x: xs, b: b.rs, m: m["k"], g: g, n: n}.to_json());'); out.append(copy({'x': st['xs'], 'b': st['b.rs'], 'm': st['m["k"]'], 'g': [[make(7)], st['g[1]']], 'n': st['n']}))
    return HEAD + '\n'.join(lines), out
if __name__ == '__main__':
    t0 = time.time(); seed = int(sys.argv[3]) if len(sys.argv) > 3 else 0; c = collections.Counter(); why = collections.Counter()
    while time.time() - t0 < seconds:
        seed += 1; source, want = program(seed); open(P, 'w').write(source)
        try: p = subprocess.run([own, P], capture_output=True, text=True, timeout=30, preexec_fn=limit); code, got, err = p.returncode, p.stdout.strip().split('\n'), p.stderr.strip()
        except subprocess.TimeoutExpired: code, got, err = 'TIMEOUT', [], ''
        if err[:1] in ('C', 'P') and err[1:4].isdigit(): c['refused'] += 1; why[err.split('\n')[0].split(' ', 2)[-1][:150]] += 1; continue
        seen = [json.loads(x) if x[:1] == '{' else x for x in got]; good = code == 0 and seen == want; c['same' if good else 'DIFFERENT'] += 1; c['caught errors'] += want.count('E')
        if not good and c['DIFFERENT'] <= 5: first = next((i for i, (x, y) in enumerate(zip(seen, want)) if x != y), min(len(seen), len(want))); print(f'== seed {seed} exit {code} {err[:300]}\n{source[len(HEAD):][:2500]}\nline {first}: here {seen[first:first + 1]}\n       model {want[first:first + 1]}', flush=True)
    print('programs', dict(c)); [print(f'   {n:5} {m}') for m, n in why.most_common(8)]
