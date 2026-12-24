"""Cut runs since 941ade1: what stays, what is said, and what undo does. Arguments select cases."""
import json
from common import *
from collections import Counter
CASES = []
def case(f): CASES.append(f); return f
W = 'needs write\n'; O = ['--seconds', '0']; TEXTS = ('PRECIOUS', 'SECOND', 'ONE', 'TWO')
def make(d): put(d, 'a', 'PRECIOUS'); put(d, 'k', 'SECOND'); put(d, 'dir/one', 'ONE'); put(d, 'dir/two', 'TWO')
def trace(d, code, *o, env={}):
    log = d + '-log'; p = tanda(d, code, *(o or O), env={'LD_PRELOAD': LIB, 'FP_LOG': log, **env})
    ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)] if os.path.exists(log) else []
    if ops: os.remove(log)
    return ops, p
def kill(d, code, n, *o): return tanda(d, code, *(o or O), env={'LD_PRELOAD': LIB, 'FP_N': n})
def noted(p): return [l for l in (p.stdout + p.stderr).splitlines() if 'cut in the middle' in l]
def texts(d): return {w for w in TEXTS if any(v[0] == 'file' and v[2].rstrip(b'-') == w.encode() for v in files(tree(d)).values())}
def anywhere(d): return subprocess.run(['grep', '-rlE', '|'.join(TEXTS), d], capture_output=True, text=True).stdout.replace(d + '/', '').split()
def runs(d):
    u = d + '/.tanda/undo'; out = []
    for r in sorted(os.listdir(u)) if os.path.isdir(u) else []:
        if r[0] != '0': continue
        try: j = json.load(open(f'{u}/{r}/journal.json')); out.append('CUT' if j.get('cut') else 'open' if j['bytes'] is None else 'large' if j['dropped'] else 'closed')
        except FileNotFoundError: out.append('nojournal')
    return dict(Counter(out))
def undo_all(d, most=80):
    k = 0
    while k < most:
        p = tanda(d, None, 'undo')
        if p.returncode: return k, p.stderr.strip()
        k += 1
    return k, 'endless'
def saves(d, k, name='other', text='{i}'): return tanda(d, W + f'for i in 1..={k} {{ write("{name}", f"{text}"); save(); }}', *O)
def big(d):
    for i in range(4): open(f'{d}/big{i}', 'wb').write(b'x' * 55_000_000)
    return tanda(d, W + 'for i in 0..4 { write(f"big{i}", "small"); } save();', *O)
def rest(d): return {k: v for k, v in files(tree(d)).items() if not k.startswith(('other', 'big'))}
def clean(d): return ' '.join(x if not x.startswith('0') else '<run>' for x in d.replace('\n', ' / ').replace('/', '/ ').split(' ')).replace('/ ', '/')
CODES = [('move', 'rename("a","b"); save();'), ('move without save', 'rename("a","b");'), ('folder', 'rename("dir","dir2"); save();'),
  ('onto', 'remove("a"); rename("k","a"); save();'), ('swap', 'rename("a","t"); rename("k","a"); rename("t","k"); save();'),
  ('edit', 'write("a","new a"); write("k","new k"); remove_all("dir"); write("n/m/x","x"); save();'),
  ('two saves', 'rename("a","b"); write("k","new k"); save(); rename("b","c"); write("k","newer"); rename("dir/one","one"); save();'),
  ('kind', 'remove("a"); write("a/in","x"); remove_all("dir"); write("dir","now a file"); save();')]
def report(title, rows):
    print('  ', title)
    for what, at in rows.items(): print(f'      {len(at)} x {what} | first: {at[:3]}')
def add(rows, what, at): rows.setdefault(what, []).append(at)
@case
def missing(_):
    'killed at each call: is each content in the folder; then 25 other saves, then undo until it says no'
    for name, code in CODES:
        d = fresh(make); start = rest(d); ops, _ = trace(d, W + code); shutil.rmtree(d); rows = {}
        for n in range(1, len(ops) + 1):
            d = fresh(make); kill(d, W + code, n); cut = rest(d); lost = set(TEXTS) - texts(d); p1 = saves(d, 1); p2 = saves(d, 24); r = runs(d)
            k, e = undo_all(d); now = rest(d)
            at = 'start' if now == start else 'as the kill left it' if now == cut else 'ELSEWHERE'
            add(rows, f'missing in the folder {sorted(lost)}; notes {len(noted(p1))}+{len(noted(p2))}; runs {r}; undo {k}x -> {at}; {"" if "no run" in e else clean(e)[:200]}{"; TEXT GONE " + str(set(TEXTS) - texts(d)) if at != "start" and name in ("move", "move without save", "folder") and set(TEXTS) - texts(d) else ""}', (n, ops[n-1][:60])); shutil.rmtree(d)
        report(f'{name}: {len(ops)} calls', rows)
@case
def undo_cut(_):
    'undo killed at each call; then 25 other saves, then undo until it says no'
    for name, code in CODES:
        def ready(): d = fresh(make); tanda(d, W + code, *O); return d
        d = fresh(make); start = rest(d); shutil.rmtree(d); d = ready(); done = rest(d); ops, _ = trace(d, None, 'undo'); shutil.rmtree(d); rows = {}
        for n in range(1, len(ops) + 1):
            d = ready(); kill(d, None, n, 'undo'); cut = rest(d); p1 = saves(d, 1); p2 = saves(d, 24); r = runs(d); k, e = undo_all(d); now = rest(d)
            at = 'start' if now == start else 'done' if now == done else 'as the kill left it' if now == cut else 'ELSEWHERE'
            add(rows, f'killed: {"start" if cut == start else "done" if cut == done else "between"}; notes {len(noted(p1))}+{len(noted(p2))}; runs {r}; undo {k}x -> {at}; {"" if "no run" in e else clean(e)[:200]}', (n, ops[n-1][:60])); shutil.rmtree(d)
        report(f'{name}: {len(ops)} calls of undo', rows)
@case
def large(_):
    'killed at each call of onto and edit, then a save above 200 MB, then undo; then 21 more saves, then undo'
    for name, code in CODES[3:4] + CODES[5:6]:
        d = fresh(make); start = rest(d); ops, _ = trace(d, W + code); shutil.rmtree(d); rows = {}
        for n in range(1, len(ops) + 1):
            d = fresh(make); kill(d, W + code, n)
            if texts(d) == set(TEXTS): shutil.rmtree(d); continue
            p = big(d); r = runs(d); q = saves(d, 1); u = undo_all(d); here = 'start' if rest(d) == start else 'not start'
            saves(d, 21); v = undo_all(d); then = 'start' if rest(d) == start else 'not start'
            add(rows, f'note with the large save {len(noted(p))}, with the next one {len(noted(q))}; runs {r}; undo {u[0]}x -> {here}: {clean(u[1])[:120]}; after 21 more saves undo {v[0]}x -> {then}: {clean(v[1])[:160]}', (n, ops[n-1][:60])); shutil.rmtree(d)
        report(f'{name}: {len(ops)} calls', rows)
@case
def note(_):
    'who sees the note about a cut run'
    code = W + CODES[5][1]; d = fresh(make); ops, _ = trace(d, code); shutil.rmtree(d); at = next(i for i, o in enumerate(ops) if o.startswith('rename') and o.endswith(' k')) 
    def ready(): d = fresh(make); kill(d, code, at + 1); return d
    loop = W + 'let mut i = 0; loop { i += 1; write("other", f"{i}"); save(); wait(0.05); }'
    def killed(d, sig, after=2.0):
        p = subprocess.Popen([TANDA, *O, '-e', loop], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); time.sleep(after); p.send_signal(sig); o, e = p.communicate(timeout=30)
        return subprocess.CompletedProcess([], p.returncode, o, e)
    for name, f in [('a run that ends well', lambda d: saves(d, 1)), ('a run without save()', lambda d: tanda(d, W + 'write("other","1");')), ('--json', lambda d: tanda(d, W + 'write("other","1"); save();', '--json', *O)),
                    ('a run that ends with an error after save()', lambda d: tanda(d, W + 'write("other","1"); save(); fail("no")', *O)), ('a service that gets SIGTERM', lambda d: killed(d, signal.SIGTERM)),
                    ('a service that gets SIGKILL', lambda d: killed(d, signal.SIGKILL)), ('--plan', lambda d: tanda(d, W + 'write("other","1"); save();', '--plan', *O)), ('a save above 200 MB', big), ('undo', lambda d: tanda(d, None, 'undo'))]:
        d = ready(); p = f(d); q = saves(d, 1); r = saves(d, 1)
        print(f'   {name}: exit {p.returncode}, note {noted(p)} | in the run after it {len(noted(q))}, and after that {len(noted(r))} | {runs(d)}'); shutil.rmtree(d)
@case
def by_hand(_):
    'killed at each call, then someone changes a file, then undo at once, or after another run'
    HANDS = {'edited in place: a': lambda d: open(d + '/a', 'a').write('+mine') if os.path.isfile(d + '/a') else None, 'replaced: a': lambda d: (put(d, 'z', 'MINE'), os.replace(d + '/z', d + '/a')) if not os.path.isdir(d + '/a') else None,
      'old name removed: a': lambda d: os.path.isfile(d + '/a') and os.remove(d + '/a'), 'new name removed: b': lambda d: os.path.isfile(d + '/b') and os.remove(d + '/b'), 'new name edited: b': lambda d: os.path.isfile(d + '/b') and open(d + '/b', 'a').write('+mine')}
    for name, code in CODES[:1] + CODES[3:4] + CODES[5:6]:
        d = fresh(make); start = rest(d); ops, _ = trace(d, W + code); shutil.rmtree(d)
        for hand, change in HANDS.items():
            for other in (0, 1):
                rows = {}
                for n in range(1, len(ops) + 1):
                    d = fresh(make); kill(d, W + code, n); before = rest(d); change(d); mine = rest(d)
                    if mine == before: shutil.rmtree(d); continue
                    if other: p = saves(d, 1); r = runs(d)
                    k, e = undo_all(d); now = rest(d); t = 'start' if now == start else 'unchanged' if now == mine else 'something else'
                    add(rows, f'{"note " + str(len(noted(p))) + " " + str(r) + "; " if other else ""}undo {k}x -> {t}{"" if "no run" in e else "; " + clean(e)[:330]}; in the folder missing {sorted(set(TEXTS) - texts(d))}, of these anywhere {sorted(w for w in set(TEXTS) - texts(d) if subprocess.run(["grep", "-rq", w, d]).returncode == 0)}', (n, ops[n-1][:50])); shutil.rmtree(d)
                if rows: report(f'{name}, {hand}, {"after another run" if other else "at once"}', rows)
@case
def forever(_):
    'killed at each call, then 60 saves that write the same files again, as a service that was started again: what stays?'
    code = W + 'write("state", "new"); write("list", "new"); write("sum", "new"); save();'
    def mk(d): put(d, 'state', 'S' * 200_000); put(d, 'list', 'L' * 200_000); put(d, 'sum', 'M' * 200_000)
    d = fresh(mk); ops, _ = trace(d, code); shutil.rmtree(d); rows = {}
    for n in range(1, len(ops) + 1):
        d = fresh(mk); kill(d, code, n); p = tanda(d, W + 'for i in 1..=60 { write("state", f"s{i}"); write("list", f"l{i}"); write("sum", f"m{i}"); save(); }', *O); r = runs(d); k, e = undo_all(d)
        add(rows, f'{r}, notes {noted(p)}, undo {k}x: {clean(e)[:300]}', (n, ops[n-1][:50])); shutil.rmtree(d)
    report(f'{len(ops)} calls', rows)
    n = next(i for i, o in enumerate(ops) if o.startswith('rename') and o.endswith(' sum')) + 1
    d = fresh(mk); size = []
    for i in range(100):
        tanda(d, W + f'write("state", "{i}" + "S".repeat(200000)); write("list", "{i}" + "L".repeat(200000)); write("sum", "{i}" + "M".repeat(200000)); save();', *O, env={'LD_PRELOAD': LIB, 'FP_N': n})
        if i in (0, 9, 29, 99): size.append((i + 1, int(subprocess.run(['du', '-sk', d + '/.tanda'], capture_output=True, text=True).stdout.split()[0]), runs(d)))
    t0 = time.time(); p = saves(d, 1); print('   the same kill 100 times: (runs, KB, kinds)', size, '| one more save', round(time.time() - t0, 2), 's', noted(p)); shutil.rmtree(d)
@case
def same_time(_):
    'files of the same size and time, as from an archive: killed at each call, one more save, undo'
    for size in (8, 300_000, 3_000_000):
        A, B = b'A' * size, b'B' * size
        def mk(d):
            for n, x in (('a', A), ('b', B)): open(f'{d}/{n}', 'wb').write(x); os.utime(f'{d}/{n}', (1_700_000_000, 1_700_000_000))
        def where(d): return ''.join(sorted({x for r, _, f in os.walk(d) for n in f for x, y in (('A', A), ('B', B)) if os.path.getsize(p := os.path.join(r, n)) == size and open(p, 'rb').read() == y}))
        for name, code in (('onto', 'remove("a"); rename("b","a"); save();'), ('swap', 'rename("a","t"); rename("b","a"); rename("t","b"); save();'), ('onto, no save', 'remove("a"); rename("b","a");'), ('copy onto', 'remove("a"); copy("b","a"); save();')):
            d = fresh(mk); start = files(tree(d)); ops, p = trace(d, W + code)
            if p.returncode: print('   ', name, 'does not run:', p.stderr[:200]); shutil.rmtree(d); continue
            shutil.rmtree(d); rows = {}
            for n in range(1, len(ops) + 1):
                d = fresh(mk); kill(d, W + code, n); w0 = where(d); saves(d, 1); w1 = where(d); r = runs(d); k, e = undo_all(d); t = {x: v for x, v in files(tree(d)).items() if x != 'other'}
                bad = 'LOST ' if len(w1) < 2 else ''
                add(rows, f'{bad}contents after the kill {w0}, after the next save {w1}; {r}; undo {k}x -> {"start" if t == start else "NOT start"} {"" if "no run" in e else clean(e)[:200]}', (n, ops[n-1][:50])); shutil.rmtree(d)
            report(f'{size} bytes, {name}: {len(ops)} calls', rows)
if __name__ == '__main__':
    lib(); want = sys.argv[1:]
    for f in CASES:
        if want and f.__name__ not in want: continue
        d = fresh(lambda d: None); print('\n### ' + f.__name__ + ': ' + f.__doc__, flush=True); t = time.time()
        try: f(d)
        except Exception as e: print('EXCEPTION', repr(e)[:300])
        print(f'   ({time.time() - t:.0f} s)', flush=True); shutil.rmtree(d, ignore_errors=True)
