"""One mistake put into a program whose output is known by the model, `tanda check --fix`, and then: accepted, and the same output?"""
import collections, json, os, random, re, subprocess, sys, time
sys.argv[1:1] = ['new']
from model import *
import model
tanda, seconds, seed = sys.argv[2], float(sys.argv[3]), int(sys.argv[4])
P = f'/tmp/own-fix-{os.getpid()}.tanda'
class Wrong(Gen):
    """Makes one statement that is written as in Rust, and whose meaning there is clear."""
    kind = None
    def stmt(g, s, depth):
        if g.kind and not g.used and g.r.random() < .15:
            x = getattr(g, g.kind)(s)
            if x: g.used = True; return x
        return super().stmt(s, depth)
    used = False
    def alias(g, s):
        p = g.place(s, 'I', True)
        if not p or '"]' in p[0]: return None
        a, b = g.int(s), g.int(s); z = g.name('z'); between = g.stmt(s.inner(), 0) if g.r.random() < .3 else None; again = g.r.random() < .5
        g.shape = 'alias' + (', something between' if between else '') + (', read afterwards' if again else '')
        def f(env):
            c = g.conc(env, p); g.at(env, c)
            if between: between[1](env)
            y = a[1](env); g.put(env, c, g.at(env, c) + y)
            if again: g.out.append(str(g.at(env, c)))
        return f"let {z} = &mut {p[0]}; {between[0] if between else ''} {z} += {a[0]};" + (f" print({z});" if again else ''), f
    def turned(g, s):
        a, v = g.int(s), g.vex(s, 0, 1); n = g.name('r'); g.shape = 'number on the left' + (', with a call' if '(' in a[0] + v[0].replace('(V {', '') else '')
        def f(env):
            x = a[1](env); y = v[1](env); r = oper('*', y, x); g.out += [str(r['a']), str(r['b'])]
        return f"let {n} = {a[0]} * {v[0]}; print({n}.a); print({n}.b);", f
def places(text, pattern): return [m for m in re.finditer(pattern, text)]
def cut(text, m, new=''): return text[:m.start()] + new + text[m.end():]
def mistakes(r, text):
    kinds = [('no mark in a head', r'(?<=in )&mut (?=[a-z])|(?<=match )&mut (?=[a-z])', ''), ('iter for iter_mut', r'\.iter_mut\(\)', '.iter()'), ('values for values_mut', r'\.values_mut\(\)', '.values()'),
             ('no mark in a call', r'(?<=[(])&mut (?=[a-z])|(?<=[a-z0-9\])], )&mut (?=[a-z])', ''), ('self for &mut self', r'(?<=\()&mut self', 'self'), ('&self for &mut self', r'(?<=\()&mut self', '&self'), ('let for let mut', r'(?<=let )mut ', ''), ('no mark at a parameter', r'(?<=: )&mut (?=[A-Z\[{(])', '')]
    r.shuffle(kinds)
    for name, pat, new in kinds:
        found = places(text, pat)
        if name == '&self for &mut self' or not found: 
            if not found: continue
        out = cut(text, r.choice(found), new)
        if name == 'no mark at a parameter' and r.random() < .7: name += ' nor in the calls'; out = re.sub(r'(?<=[(])&mut (?=[a-z])(?!self)|(?<=[a-z0-9\])], )&mut (?=[a-z])', '', out)
        return name, out
    return None
c = collections.Counter(); t0 = time.time()
def errors(t): 
    got, raw, err = run(tanda, P); return got, raw
while time.time() - t0 < seconds:
    seed += 1; r = random.Random(seed); own = r.random() < .45
    g = (Wrong if own else Gen)(seed)
    if own: g.kind = r.choice(['alias', 'alias', 'turned'])
    try: text, want, end = g.program()
    except (Enough, RecursionError): continue
    if own:
        if not g.used: continue
        name, wrong = g.shape, text
    else:
        open(P, 'w').write(text); got, raw = errors(P)
        if got is None or (got.get('printed') or []) != want: c['skipped: refused or unlike the model before'] += 1; continue
        x = mistakes(r, text)
        if not x: continue
        name, wrong = x
    open(P, 'w').write(wrong); got, raw = errors(P)
    if got is None: c['no answer'] += 1; continue
    errs = [e for e in got.get('errors') or [] if e['code'][0] in 'CP']
    if not errs: c[f'{name}: accepted as written, ' + ('same' if (got.get('printed') or []) == want else 'OTHER RESULT')] += 1; continue
    if any(e['code'] == 'C030' and 'is a part of' in e['msg'] for e in errs): c['skipped: aliases'] += 1; continue
    subprocess.run([tanda, 'check', '--fix', P], capture_output=True, text=True, timeout=60, preexec_fn=limit)
    now = open(P).read()
    if now == wrong: c[f'{name}: refused without a fix'] += 1; continue
    got, raw = errors(P); errs2 = [e for e in (got or {}).get('errors') or [] if e['code'][0] in 'CP']
    if got is None or errs2:
        k = f'{name}: fixed, still refused'; c[k] += 1
        if c[k] <= 3: print('==', k, 'seed', seed, json.dumps(errs2[:1]), "first:", errs[0]["msg"][:120])
        continue
    good = (got.get('printed') or []) == want and bool(got.get('errors')) == bool(end); k = f'{name}: fixed, ' + ('SAME' if good else 'OTHER RESULT'); c[k] += 1
    if not good and c[k] <= 3:
        i = next((i for i, (a, b) in enumerate(zip(wrong, now)) if a != b), 0); open(f'review/found/fix-{seed}.tanda', 'w').write(wrong)
        print(f"== {k} seed {seed}: {errs[0]['msg'][:200]}\n   {wrong[max(0, i - 130):i + 170]!r}\n   {now[max(0, i - 130):i + 170]!r}\n   printed {(got.get('printed') or [])[-3:]} instead of {want[-3:]}", flush=True)
for k in sorted(c): print(f'{c[k]:6} {k}')
