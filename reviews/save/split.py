"""A save that fails and stays half: what could not be taken back gets a run of its own. split.py [part ...]
   Failures are aimed: the wait for the disk of the first file fails, and then putting that file back. FP_LIST has the numbers of the calls."""
from cuts2 import *
import re, collections
W = 'needs write, exec\n'; O = ['--allow-exec', '--seconds', '0']; T4 = TEXTS
def norm(o, d): return re.sub(r'\d{20}-\d+', '<run>', o.replace(d + '/', ''))
def play(d, code, bad=(), kill_=0, log=None, wait=60):
    e = {'LD_PRELOAD': LIB, 'FP_ERR': 5, 'FP_LIST': ',' + ''.join(f'{x},' for x in bad)}
    if kill_: e['FP_KILL'] = kill_
    if log: e['FP_LOG'] = log
    return tanda(d, code, *(O if code else ('undo',)), env=e, wait=wait) if code else tanda(d, None, 'undo', env=e, wait=wait)
def ops_of(ready, code, bad=()):
    d = ready(); log = d + '-log'; play(d, code, bad, log=log); o = [norm(l.split(' ', 1)[1].strip(), d) for l in open(log)]; os.remove(log); shutil.rmtree(d); return o
def aim(ready, code, wanted):
    'the numbers of the calls that match, one after the other; each search sees the failures before it'
    bad = []
    for w in wanted:
        o = ops_of(ready, code, bad); hit = next((i for i, x in enumerate(o, 1) if i > (bad[-1] if bad else 0) and re.search(w, x)), None)
        if hit is None: print('   NO CALL', w, 'after', bad, o[-12:]); return None, o
        bad.append(hit)
    return bad, ops_of(ready, code, bad)
def anyof(d): return {w for w in T4 if subprocess.run(['grep', '-rqI', w, d]).returncode == 0}
def where(d, text):
    'in the folder, and in which runs'
    u = d + '/.tanda/undo'; r = [x for x in sorted(os.listdir(u)) if x[0] == '0' and subprocess.run(['grep', '-rqI', '--exclude=journal*', text, f'{u}/{x}']).returncode == 0] if os.path.isdir(u) else []
    return text in texts(d), len(r)
def notes(p): return [l for l in (p.stdout + p.stderr).splitlines() if l.startswith('note')]
def waits(p): return [l for l in notes(p) if 'could not be taken back completely' in l]
def go_back(d, most=90):
    'undo until it says no: how often, what it said, and those that changed nothing'
    idle = []; k = 0; seen = [rest(d)]; go_back.last = None
    while k < most:
        p = tanda(d, None, 'undo')
        if p.returncode: return k, p.stderr.strip(), idle, seen
        k += 1; all_ = files(tree(d)); seen.append(rest(d))
        if all_ == getattr(go_back, 'last', None): idle.append(k)
        go_back.last = all_
    return k, 'endless', idle, seen
HALF = [r'^fsync a$', r'^rename \S+/\d+ a$']
FAIL = 'let r = try { write("a","new a"); write("k","new k"); save() }; print(f"R {r}"); '
SHAPES = {'another file later': (FAIL + 'write("b","b1"); save(); write("c","c1"); save();', HALF), 'the same file later': (FAIL + 'write("a","later"); save(); write("a","later 2"); save();', HALF),
  'it ends': ('write("a","new a"); write("k","new k"); save();', HALF), 'it ends with an error of its own': (FAIL + 'write("b","b1"); fail("mine");', HALF),
  'two that stay, then a good one': (FAIL + 'let q = try { write("k","newer k"); write("dir/one","newer"); save() }; print(f"R {q}"); write("b","b1"); save();', HALF + [r'^fsync k$', r'^rename \S+/\d+ k$']),
  'a good part before': ('write("b","b1"); exec("true",[]); let r = try { write("a","new a"); write("k","new k"); exec("true",[]) }; print("R"); write("c","c1"); save();', [r'^(rename|linkat|link) \S*tmp\S* k$', r'^rename \S+/\d+ a$']),
  'the same file before and after': ('write("a","a one"); exec("true",[]); let r = try { write("a","a two"); write("k","new k"); exec("true",[]) }; print("R"); let q = try { write("a","a three"); save() }; print(f"R {q}"); write("c","c1"); save();', [r'^(rename|linkat|link) \S*tmp\S* k$', r'^rename \S+/\d+ a$'])}
SHAPES['the same file before and after, tried twice'] = (SHAPES['the same file before and after'][0].replace(' write("c"', ' let q2 = try { write("a","a four"); save() }; print(f"R {q2}"); write("c"'), SHAPES['the same file before and after'][1])
def ready(): return fresh(make)
@case
def shapes(_):
    'killed at each call from the first failure on; then a good run; then undo to the end'
    start = {k: v for k, v in rest(ready()).items()}
    for name, (code, wanted) in SHAPES.items():
        if os.environ.get('SHAPE', '') not in name: continue
        if name == 'a good part before' or name.startswith('the same file before and after'):      # without waiting for the disk there is no fsync: the second step fails instead
            o = ops_of(ready, W + code); wanted = [next((re.escape(x) for x in o if re.search(r'^rename \S*tmp\S* k$', x)), r'^rename .* k$'), wanted[1]]; wanted[0] = r'^rename \S*tmp\S* k$'
        bad, o = aim(ready, W + code, wanted)
        if not bad: continue
        d = ready(); p = play(d, W + code, bad); mid = rest(d); kinds = runs(d); n1 = notes(p); q = saves(d, 1); n2 = notes(q); q2 = saves(d, 25); n3 = notes(q2); k, e, idle, seen = go_back(d); end = rest(d)
        print(f'\n   -- {name}: failures at {bad} {[o[b - 1][:60] for b in bad]}, {len(o)} calls\n      not killed: exit {p.returncode}, {(p.stdout + p.stderr).strip()[:700]!r}\n      runs {kinds}, notes {n1} then {n2} then {n3}\n      undo {k}x -> {"start" if end == start else sorted(set(end.items()) ^ set(start.items()))}, {clean(e)[:300]}, undo without a change {idle}'); shutil.rmtree(d)
        for late in (0, 25):
            rows = {}
            for x in range(bad[0], len(o) + 1):
                d = ready(); play(d, W + code, bad, x); gone = set(T4) - anyof(d); before = where(d, 'PRECIOUS'); s = saves(d, 1 + late); gone2 = set(T4) - anyof(d); after = where(d, 'PRECIOUS'); w = waits(s) + noted(s); r = runs(d)
                k, e, idle, seen = go_back(d); end = rest(d); gone3 = set(T4) - anyof(d); bad_end = '' if end == start else 'NOT START ' + str(sorted(f'{a}={b[2][:9] if b[0] == "file" else b[0]}' for a, b in set(end.items()) ^ set(start.items())))
                lost = sorted(gone | gone2 | gone3); twice = 'PRECIOUS in ' + str(after[1]) + ' runs' if after[1] != 1 or before[1] > 1 else ''
                add(rows, f'{"LOST " + str(lost) + "; " if lost else ""}{bad_end or "start"}; {"" if "no run" in e else clean(e)[:260]}; notes {len(w)}; after the kill {before}, after a good run {after} (in the folder, in runs){"; undo without a change" if idle else ""}', (x, o[x - 1][:60])); shutil.rmtree(d)
            report(f'{name}, killed from call {bad[0]} to {len(o)}, then {1 + late} saves, then undo', rows)
@case
def double(_):
    'killed at each call from the first failure on; undo until PRECIOUS is back; then a is changed, by a program or by hand; then undo again: it must not come to the same part twice'
    start = rest(ready()); met = 0
    for name in ('another file later', 'the same file later', 'it ends', 'it ends with an error of its own', 'two that stay, then a good one'):
        code, wanted = SHAPES[name]; bad, o = aim(ready, W + code, wanted)
        if not bad: continue
        for how in ('by a program', 'by hand', 'by hand after one more run'):
            rows = {}
            for x in range(bad[0], len(o) + 1):
                d = ready(); play(d, W + code, bad, x); k = 0
                if 'after' in how: saves(d, 1)
                while k < 30 and rest(d).get('a') != start['a']:
                    if tanda(d, None, 'undo').returncode: break
                    k += 1
                if rest(d).get('a') != start['a']: add(rows, 'PRECIOUS does not come back', (x, o[x - 1][:60])); shutil.rmtree(d); continue
                left = runs(d)
                if how == 'by a program': tanda(d, W + 'write("a","again"); save();', *O); want_ = 'PRECIOUS'
                else: open(d + '/a', 'w').write('MINE'); want_ = 'MINE'
                n, e, idle, seen = go_back(d); a = rest(d).get('a', ('', '', b'nothing'))[2].decode(); wrong = a != want_ or 'no run' not in e or bool(idle); met += wrong
                add(rows, f'{"WRONG " if wrong else "right "}a is {a[:10]!r}; {"" if "no run" in e else clean(e)[:280]}{"; an undo changed nothing" if idle else ""}{"; runs left when a was back: " + str(left) if wrong else ""}', (x, o[x - 1][:60])); shutil.rmtree(d)
            report(f'{name}, a is changed {how}', rows)
    print(f'   in all {met} wrong')
@case
def undo_kill(_):
    'the run that waits is taken back by undo, which is killed at each call, maybe 25 saves, then undo again, killed too, then to the end'
    start = rest(ready())
    for name in ('it ends', 'another file later', 'two that stay, then a good one'):
        code, wanted = SHAPES[name]; bad, _ = aim(ready, W + code, wanted)
        if not bad: continue
        def half(): d = ready(); play(d, W + code, bad); return d
        d = half(); steps = 0
        while 'CUT' in runs(d) and len([1 for r in runs(d).values()]) > 1 and steps < 5: tanda(d, None, 'undo'); steps += 1
        shutil.rmtree(d)
        def at():
            d = half()
            for _ in range(steps): tanda(d, None, 'undo')
            return d
        o = ops_of(at, None); rows = {}
        for x in range(1, len(o) + 1):
            for y in (0, *range(1, len(o) + 1, 2)):
                for late in (0, 25):
                    d = at(); play(d, None, (), x); g = set(T4) - anyof(d)
                    if late: saves(d, late)
                    if y: play(d, None, (), y)
                    k, e, idle, _ = go_back(d); end = rest(d); g |= set(T4) - anyof(d)
                    add(rows, f'{"LOST " + str(sorted(g)) + "; " if g else ""}{"start" if end == start else "NOT START"}; {"" if "no run" in e else clean(e)[:260]}', (x, o[x - 1][:50], y, late)); shutil.rmtree(d)
        report(f'{name}: {steps} undos before it, then {len(o)} calls of undo', rows)
@case
def others(_):
    'no disk error at all: A wrote p for a program that it started, somebody else changes p, and then A fails. Where is what p was before A?'
    code = W + 'write("p","A wrote"); write("z","A"); exec("true",[]); print("now"); while !exists("other_go") { wait(0.01); } fail("A fails");'
    def mk(d): put(d, 'p', 'PRECIOUS')
    for name, act in (('B, a program', lambda d: tanda(d, W + 'write("p","B wrote"); save();', *O)), ('B without save()', lambda d: tanda(d, W + 'write("p","B wrote");', *O)), ('by hand', lambda d: open(d + '/p', 'w').write('MINE')), ('B removes p', lambda d: tanda(d, W + 'remove("p"); save();', *O))):
        for later in (False, True):
            d = fresh(mk); p = subprocess.Popen([TANDA, *O, '-e', code if not later else code.replace('fail("A fails");', 'let r = try { save() }; print(f"R {r}"); write("y","1"); save();')], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); p.stdout.readline(); act(d); put(d, 'other_go', ''); o, e = p.communicate(timeout=60)
            here = subprocess.run(['grep', '-rlI', 'PRECIOUS', d], capture_output=True, text=True).stdout.replace(d + '/', '').split(); show = lambda: {k: v[2].decode() for k, v in rest(d).items()}
            print(f'   {name}{", A saves instead of failing" if later else ""}: A says {(o + e).strip()[:330]!r}\n      PRECIOUS is in {[clean(h) for h in here]}, runs {runs(d)}, now {show()}'); k, e, idle, _ = go_back(d); print(f'      undo {k}x -> {show()}, {clean(e)[:260]}'); shutil.rmtree(d)
@case
def undo_fails(_):
    'undo of the run that waits fails at each call, once, then undo again'
    start = rest(ready()); code, wanted = SHAPES['it ends']; bad, _ = aim(ready, W + code, wanted); rows = {}
    def half(): d = ready(); play(d, W + code, bad); return d
    o = ops_of(half, None)
    for x in range(1, len(o) + 1):
        for late in (0, 25):
            d = half(); p = play(d, None, (x,)); 
            if late: saves(d, late)
            k, e, idle, _ = go_back(d); g = set(T4) - anyof(d); end = rest(d)
            add(rows, f'{"LOST " + str(sorted(g)) + "; " if g else ""}undo said {p.returncode} {clean(p.stderr)[:170]!r}; then {"start" if end == start else "NOT START"} {"" if "no run" in e else clean(e)[:200]}', (x, o[x - 1][:50], late)); shutil.rmtree(d)
    report(f'{len(o)} calls of undo', rows)
@case
def many(_):
    'the disk fails again and again: 40 programs that each stay half; the note, the size, the time, nothing pruned, undo of all'
    size = 100_000
    for same in (False, True):
        def mk(d):
            for i in range(40): put(d, f'f{i}', f'OLD{i}-' + 'x' * size)
        code = lambda i: W + (f'write("f0","new {i} " + "y".repeat({size}));' if same else f'write("f{i}","new {i}");') + ' save();'; f = lambda i: 'f0' if same else f'f{i}'
        d = fresh(mk); start = rest(d); said = []; state = [start]
        for i in range(40):
            def again(): return shutil.copytree(d, tempfile.mkdtemp(prefix='tanda-rvsave-', dir=BASE), dirs_exist_ok=True)
            bad, _ = aim(again, code(i), [rf'^fsync {f(i)}$', rf'^rename \S+/\d+ {f(i)}$'])
            if not bad: break
            p = play(d, code(i), bad); state.append(rest(d)); q = saves(d, 1, text=f'n{i}') if i % 4 == 3 else None
            if q: said.append((i + 1, [n[:170] for n in notes(q)], 'and once more:', len(notes(saves(d, 1, text=f'm{i}')))))
        du = lambda: int(subprocess.run(['du', '-sk', d + '/.tanda'], capture_output=True, text=True).stdout.split()[0])
        r = runs(d); t = time.time(); p = saves(d, 1); one = time.time() - t; saves(d, 25); e0 = fresh(mk); t = time.time(); saves(e0, 1); plain = time.time() - t; shutil.rmtree(e0); r2 = runs(d); kb = du()
        k, e, idle, _ = go_back(d, 120); end = rest(d)
        print(f'   {"one file 40 times" if same else "40 files"}: {len(state) - 1} runs that stay half; runs {r}, after 26 more saves {r2}, .tanda {kb} KB; one save takes {one * 1000:.0f} ms, in a new project {plain * 1000:.0f} ms\n      undo {k}x -> {"start" if end == start else "NOT START"}; {clean(e)[:300]}; without a change {len(idle)}')
        for s in said: print('      after', *s)
        shutil.rmtree(d)
@case
def in_a_circle(_):
    'overlapping runs, one of which stays half: is the order right, and does each undo take back one run?'
    code = W + 'write("p","A"); exec("true",[]); print("now"); while !exists("other_go") { wait(0.01); } let r = try { write("q","A"); write("r","A"); save() }; print(f"R {r}"); write("s","A"); save();'
    def mk(d): make(d); [put(d, x, x + '0') for x in 'pqr']
    def run_it(bad, b, log=None):
        d = fresh(mk); e = {**os.environ, 'LD_PRELOAD': LIB, 'FP_ERR': '5', 'FP_LIST': ',' + ''.join(f'{x},' for x in bad), **({'FP_LOG': log} if log else {})}
        p = subprocess.Popen([TANDA, *O, '-e', code], cwd=d, env=e, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); p.stdout.readline(); b and tanda(d, W + b, *O); put(d, 'other_go', ''); o, er = p.communicate(timeout=60); return d, o + er
    for name, b in (('no other run', ''), ('B changed p and q between: a circle, if A were one run', 'write("p","B"); write("q","B"); save();'), ('B changed only p', 'write("p","B"); save();'), ('B changed only q', 'write("q","B"); save();')):
        bad = []
        for w in (r'^fsync q$', r'^rename \S+/\d+ q$'):
            log = '/dev/shm/tanda-rvsave-log'; os.path.exists(log) and os.remove(log); d, _ = run_it(bad, b, log); o = [norm(l.split(' ', 1)[1].strip(), d) for l in open(log)]; shutil.rmtree(d)
            bad.append(next((i for i, x in enumerate(o, 1) if i > (bad[-1] if bad else 0) and re.search(w, x)), 0))
        d, said = run_it(bad, b); os.remove(d + '/other_go'); start = fresh(mk); s = rest(start); shutil.rmtree(start); now = rest(d); print(f'   {name}: failures at {bad}; {said.strip()[:330]!r}; runs {runs(d)}')
        show = lambda t: {k: v[2].decode() for k, v in t.items() if k in 'pqrs'}
        print('      now ', show(now))
        for i in range(6):
            p = tanda(d, None, 'undo'); print('      undo', p.returncode, show(rest(d)), clean((p.stdout + p.stderr).strip())[:230])
            if p.returncode: break
        print('      ->', 'start' if rest(d) == s else 'NOT START'); shutil.rmtree(d)
@case
def overlapped(_):
    'a second run is open; the first is killed while it is closed as two; one file is put back by hand; the second ends (prune); then undo to the end'
    start = dict(rest(ready())); hands = {'nothing by hand': lambda d: None, 'a by hand': lambda d: put(d, 'a', 'PRECIOUS'), 'k by hand': lambda d: put(d, 'k', 'SECOND'), 'b by hand': lambda d: os.path.exists(d + '/b') and os.remove(d + '/b'), 'c by hand': lambda d: os.path.exists(d + '/c') and os.remove(d + '/c')}
    hands['b and c by hand'] = lambda d: [os.path.exists(d + '/' + f) and os.remove(d + '/' + f) for f in 'bc']
    TWICE = ('write("b","b1"); exec("true",[]); let r = try { write("a","a two"); exec("true",[]); write("a","a three"); write("k","new k"); exec("true",[]) }; print("R"); write("c","c1"); save();', [r'^(rename|linkat|link) \S*tmp\S* k$', r'^rename \S+/\d+ a$'])
    for name in ('one file twice in the part that waits', 'a good part before', 'the same file later', 'another file later'):
        code, wanted = SHAPES.get(name, TWICE)
        if wanted[1] == TWICE[1][1] and 'fsync' not in wanted[0]: o = ops_of(ready, W + code); wanted = [r'^rename \S*tmp\S* k$', wanted[1]]
        bad, o = aim(ready, W + code, wanted)
        if not bad: continue
        d = ready(); play(d, W + code, bad); u = d + '/.tanda/undo'; print(f'   {name}: not killed, the parts are', [[(str(e['path']), e.get('waits')) for e in json.load(open(f'{u}/{r}/journal.json'))['entries']] for r in sorted(os.listdir(u)) if r[0] == '0']); shutil.rmtree(d)
        rows, both, tried = {}, collections.Counter(), 0
        for x in range(bad[-1], len(o) + 1):
            for hand, act in hands.items():
                d = ready(); b = subprocess.Popen([TANDA, '--allow-exec', '-e', 'needs read, write, exec\nwrite("other","1"); exec("touch",["at"]); while !exists("go") {}'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); end = time.time() + 20
                while not os.path.exists(d + '/at') and b.poll() is None and time.time() < end: time.sleep(.005)
                if b.poll() is not None: print('   THE SECOND RUN DID NOT WAIT', b.communicate()); return
                play(d, W + code, bad, x); two = len(runs(d)); act(d); put(d, 'go', ''); said = ''.join(b.communicate(timeout=60)); [os.path.exists(d + '/' + f) and os.remove(d + '/' + f) for f in ('at', 'go')]; tried += 1
                after = len(runs(d)); gone = set(T4) - anyof(d); words = []
                for _ in range(12):
                    p = tanda(d, None, 'undo'); words.append(clean((p.stdout + p.stderr).strip()))
                    if p.returncode: break
                fin = rest(d); gone |= set(T4) - anyof(d); diff = sorted(k for k, v in set(fin.items()) ^ set(start.items())); circle = any('at the same time' in w for w in words)
                key = ('LOST ' + str(sorted(gone)) + '; ' if gone else '') + ('CIRCLE; ' if circle else '') + ('start' if not diff else 'NOT START ' + str(sorted(set(diff)))) + ('' if len(words) < 12 else '; undo never ends')
                both[f'{two} folders after the kill, {after} after the second run'] += 1; rows.setdefault(key, []).append((x, hand, o[x - 1][:50], words[-1][:330], said[:160])); b.kill(); shutil.rmtree(d, ignore_errors=True)
        print(f'\n   -- {name}: killed at calls {bad[-1]} to {len(o)}, {tried} runs; {dict(both)}')
        for k, v in sorted(rows.items(), key=lambda t: t[0] == 'start'): print(f'      {len(v)} x {k}\n         first {v[0]}' + (f'\n         at {sorted(set((a, h) for a, h, *_ in v))[:14]}' if k != 'start' else ''))
if __name__ == '__main__':
    lib(); want = sys.argv[1:]
    for f in CASES:
        if f.__module__ != '__main__' or (want and f.__name__ not in want): continue
        print('\n### ' + f.__name__ + ': ' + f.__doc__, flush=True); t = time.time()
        try: f(None)
        except Exception as e: import traceback; print('EXCEPTION', traceback.format_exc()[-700:])
        print(f'   ({time.time() - t:.0f} s)', flush=True)
