"""Random programs that overlap, changes by hand, kills and undo in between, against a small model that knows every state.
   model.py SECONDS SEED [-v]   One round has its own seed, so it can be repeated: model.py 0 SEED -v"""
import json, random
from common import *
from collections import Counter
P = '''needs write, exec
let me = args()[0]; let mut n = 0;
loop {
  let step = f"ctl/{me}-{n}";
  while !exists(step) { wait(0.002); }
  let mut quit = false;
  for l in read(step).lines() {
    let p = l.split(" ");
    if p[0] == "w" { write(p[1], p[2]); }
    if p[0] == "d" { remove(p[1]); }
    if p[0] == "m" { rename(p[1], p[2]); }
    if p[0] == "flush" { exec("true", []); }
    if p[0] == "save" { save(); }
    if p[0] == "end" { quit = true; }
  }
  if quit { break; }
  print(n); n += 1;
}'''
NAMES = ['a', 'b', 'c', 'd/x', 'd/y']; O = ['--allow-exec', '--seconds', '0']
class Unit:
    def __init__(s, who): s.who, s.ev, s.folder, s.closed, s.cut = who, [], None, False, False
class Fault(Exception): pass
def disk(d):
    out = {}
    for r, ds, fs in os.walk(d):
        ds[:] = [x for x in ds if x not in ('.tanda', 'ctl')]
        for f in fs:
            if not f.startswith('.tanda-tmp-') and f != 'keep': out[os.path.relpath(os.path.join(r, f), d)] = open(os.path.join(r, f)).read()
    return out
def folders(d):
    u = d + '/.tanda/undo'; return {x for x in os.listdir(u) if x[0] == '0' and os.path.exists(f'{u}/{x}/journal.json')} if os.path.isdir(u) else set()
def play(seed, say):
    R = random.Random(seed); d = fresh(lambda d: None); os.mkdir(d + '/ctl'); put(d, 'd/keep', ''); born = [0]; know = {}; cur = {}; log = []; stats = Counter(); seq = [0]; new = [0]
    note = lambda *x: (log.append(' '.join(map(str, x))), say and print('   ', *x))
    for n in NAMES:
        if R.random() < .7: put(d, n, f'{n}0'); cur[n] = f'{n}0'
    start = dict(cur); units = []; hand = []; ps = {}; kill = {}
    def event(unit, path, before, after): seq[0] += 1; unit.append((seq[0], path, before, after))
    def text(): new[0] += 1; return R.choice([f't{new[0]:05d}'] * 9 + ['same'])
    def begin(who):
        born[0] += 1; who += str(born[0]); know[who] = {}
        env = {**os.environ}
        if R.random() < .25: env.update(LD_PRELOAD=LIB, FP_N=str(R.randint(2, 140)))
        ps[who] = [subprocess.Popen([TANDA, *O, '-e', P, '--', who], cwd=d, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True), 0, None]; note('start', who, env.get('FP_N', ''))
    def look(who, unit, want, sure):
        'what is on the disk now belongs to this unit'
        now = disk(d)
        if sure and now != want: raise Fault(f'after a step the folder is {now}, and it should be {want}')
        for p in sorted(set(cur) | set(now)):
            if cur.get(p) != now.get(p):
                if now.get(p) not in (cur.get(p), want.get(p)): raise Fault(f'{p} is neither old nor new after a kill: {now.get(p)}')
                event(unit.ev, p, cur.get(p), now.get(p))
        cur.clear(); cur.update(now)
    def step(who):
        p, n, unit = ps[who]; want = dict(cur); lines = []; K = know[who]; may = [x for x in NAMES if x not in K or K[x] == cur.get(x)]; used = set()
        for _ in range(R.randint(1, 3)):
            there = [x for x in want if x in may]; k = R.random()
            if not may: break
            if k < .5 or not there: a = R.choice(may); t = text(); used.add(a); lines.append(f'w {a} {t}'); want[a] = t
            elif k < .7: a = R.choice(there); used.add(a); lines.append(f'd {a}'); del want[a]
            else:
                a = R.choice(there); free = [x for x in may if x not in want]
                if free: b = R.choice(free); used |= {a, b}; lines.append(f'm {a} {b}'); want[b] = want.pop(a)
        kind = R.choices(['flush', 'save', 'end'], [5, 4, 2])[0]; lines.append(kind)
        if unit is None: unit = Unit(who); units.append(unit)
        before = folders(d); put(d, 'ctl/tmp', '\n'.join(lines)); os.rename(d + '/ctl/tmp', f'{d}/ctl/{who}-{n}'); note(who, '; '.join(lines))
        if kind == 'end': out, err = p.communicate(timeout=60); ok = p.returncode == 0
        else:
            ok = p.stdout.readline().strip() == str(n)
            if not ok: out, err = p.communicate(timeout=60)
        if not ok and p.returncode != -9: raise Fault(f'{who} ended with {p.returncode}: {err.strip()[:300]}')
        look(who, unit, want, ok)
        K.update({x: want.get(x) for x in used})
        if kind == 'flush': K.clear()
        if not ok: note(who, 'is killed'); stats['killed'] += 1; unit.cut = True
        if unit.folder is None:
            mine = [x for x in folders(d) - before if x.endswith(f'-{p.pid}')]
            if mine: unit.folder = mine[-1]
        if unit.folder is None and unit.ev: raise Fault('a run changed something and has no journal')
        if unit.folder is None and unit in units: units.remove(unit); unit = None
        if ok and kind == 'flush': ps[who] = [p, n + 1, unit]
        elif ok and kind == 'save':
            if unit: unit.closed = True
            ps[who] = [p, n + 1, None]
        else:
            if unit and ok: unit.closed = True
            del ps[who]
        stats[kind] += 1
    def by_hand():
        a = R.choice(NAMES); t = None if a in cur and R.random() < .3 else f'hand{seq[0]}'; now = cur.get(a)
        if t is None: os.remove(d + '/' + a); del cur[a]
        else: put(d, a, t); cur[a] = t
        event(hand, a, now, t); note('by hand', a, t); stats['by hand'] += 1
    def undo():
        there = folders(d); mine = [u for u in units if u.folder in there]; gone = [u for u in units if u.folder not in there and u.ev]
        for u in units:
            if u.folder not in there and u.cut and u.ev and any(b is not None and b not in cur.values() for _, _, b, _ in u.ev): stats['a cut run is gone'] += 1
        mine = [u for u in mine if u.ev]
        alive = any(x[2] and x[2].ev for x in ps.values()); p = tanda(d, None, 'undo', wait=90); now = disk(d); said = (p.stdout + ' ' + p.stderr).strip().replace('\n', ' / ')[:260]
        note('undo ->', p.returncode, said)
        last = lambda u: u.ev[-1][0]
        def first(u, path): return min(s for s, q, _, _ in u.ev if q == path)
        def blocks(u): return [o for o in mine if o is not u and any(s > first(u, q) for s, q, _, _ in o.ev if any(q == q2 for _, q2, _, _ in u.ev))]
        def strange(u): return sorted({q for q in {q for _, q, _, _ in u.ev} for evs in [hand] + [g.ev for g in gone] for s, q2, _, _ in evs if q2 == q and s > first(u, q)})
        def before(u, path): return next(b for _, q, b, _ in u.ev if q == path)
        def lost(u): return [q for q in strange(u) if cur.get(q) != before(u, q)]
        def back(u):
            t = dict(cur)
            for q in {q for _, q, _, _ in u.ev}:
                b = next(b for _, q2, b, _ in u.ev if q2 == q)
                if b is None: t.pop(q, None)
                else: t[q] = b
            return t
        top = max(mine, key=last) if mine else None; reach = []; todo = [top] if top else []
        while todo:
            u = todo.pop()
            if u not in reach: reach.append(u); todo += blocks(u)
        free = [u for u in reach if not blocks(u)]
        good = [u for u in free if not strange(u)]
        def comes_back(u, seen=()): return u in seen or any(comes_back(o, seen + (u,)) for o in blocks(u))
        circle = bool(top) and comes_back(top); both = circle and bool(free)   # one that is free and one in a circle: the rule leaves it open
        if circle: stats[('a circle and one that is free: ' if both else 'only a circle: ') + ('refused' if p.returncode else 'TOOK ONE BACK')] += 1
        if circle and not p.returncode and os.environ.get('STRICT'): raise Fault(f'a circle, and undo took something back: {said}')
        if p.returncode:
            if now != cur: raise Fault(f'undo refused and changed something: {said} | {now} instead of {cur}')
            if not alive and not circle and good and len(free) == 1: raise Fault(f'undo refuses, and the model would take back {good[0].who} {good[0].ev}: {said}')
            stats['refused: ' + ('still running' if 'still running' in said else 'no run' if 'no run' in said else 'at the same time' if 'same time' in said else 'changed after' if 'changed after' in said else said[:90])] += 1; return False
        fit = [u for u in mine if back(u) == now]
        if not fit: raise Fault(f'undo leaves a state that no run had before: {now}, before {cur}; runs {[(u.who, u.ev) for u in mine]}; {said}')
        fair = [u for u in fit if (u in free or circle) and not lost(u)]
        if not fair:
            u = fit[0]; why = f'someone else changed {lost(u)} after it' if lost(u) else 'the runs that should go first stay' if blocks(u) else f'it is not in the way of the last run {top.who} {top.ev}'
            raise Fault(f'undo takes back {u.who} {u.ev}, but {why}; {said}')
        u = max(fair, key=last)
        if not circle and u is not max(free, key=last) and back(max(free, key=last)) != now: raise Fault(f'undo takes back {u.who}, and the newest that is free is {max(free, key=last).who}: {said}')
        if not circle and ('passed over' in said) != (u is not top): 
            if back(top) != now: raise Fault(f'the note about a run that was passed over is wrong: {said}')
        units.remove(u); cur.clear(); cur.update(now); stats['undone' if u is top else 'undone, one passed over'] += 1; return True
    try:
        busy = R.randint(1, 3); steps = R.randint(4, 45); most = R.choice([2, 2, 3])
        for _ in range(steps):
            k = R.random()
            if len(ps) < busy and k < .4: begin(R.choice('ABC'))
            elif k < .82 and ps: step(R.choice(sorted(ps)))
            elif k < .87: by_hand()
            elif k < .97: undo()
        for who in sorted(ps):
            if R.random() < .5: ps[who][0].kill(); ps[who][0].wait(); (ps[who][2] and setattr(ps[who][2], 'cut', True)); del ps[who]; note(who, 'is killed between two steps')
        while ps:
            for who in sorted(ps): step(who)
        for _ in range(60):
            if not undo(): break
        else: raise Fault('undo has no end')
        if not hand and all(u.folder in folders(d) for u in units) and not units and cur != start: raise Fault(f'all is undone, and it is not the start: {cur} instead of {start}')
        stats['rounds back at the start' if cur == start else 'rounds that end elsewhere'] += 1
        return stats, None, log
    except Fault as f: return stats, str(f), log
    except Exception as e: return stats, 'EXCEPTION ' + repr(e)[:300], log
    finally:
        for p in ps.values(): p[0].kill(); p[0].communicate()
        shutil.rmtree(d, ignore_errors=True)
def fixed(name, before, steps, want):
    'the same steps each time: who, and what it does; then undo until it says no'
    d = fresh(lambda d: None); os.mkdir(d + '/ctl'); ps = {}
    for k, v in before.items(): put(d, k, v)
    for who, do in steps:
        if who not in ps: ps[who] = [subprocess.Popen([TANDA, *O, '-e', P, '--', who], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True), 0]
        p, n = ps[who]; put(d, 'ctl/tmp', do.replace('; ', '\n')); os.rename(d + '/ctl/tmp', f'{d}/ctl/{who}-{n}'); ps[who][1] += 1
        if do.endswith('end'): e = p.communicate(timeout=60)[1]; del ps[who]
        else: e = '' if p.stdout.readline().strip() == str(n) else p.communicate()[1]
        if e: print('   ', who, do, 'says', e[:200])
    print(f'\n### {name}\n    {steps}\n    now {disk(d)}\n    the rule: {want}')
    for _ in range(6):
        p = tanda(d, None, 'undo'); print('    undo', p.returncode, disk(d), (p.stdout + p.stderr).strip().replace('\n', ' / ')[:330])
        if p.returncode: break
    shutil.rmtree(d)
def all_fixed():
    b = {'a': '0', 'b': '0', 'c': '0', 'old': '0'}; U = [('U', 'w old U; end')]
    fixed('a circle of two, and an older run that has nothing to do with it', b, U + [('A', 'w a A; flush'), ('B', 'w a B; w b B; flush'), ('A', 'w b A; end'), ('B', 'end')], 'nothing is taken back, old stays U')
    fixed('a circle of three, and an older run', b, U + [('A', 'w a A; flush'), ('B', 'w a B; w b B; flush'), ('C', 'w b C; w c C; flush'), ('A', 'w c A; end'), ('B', 'end'), ('C', 'end')], 'nothing is taken back')
    fixed('T is blocked by F, which is free, and by C, which is in a circle with T; C is newer than F', b, U + [('T', 'w a T; w b T; flush'), ('F', 'w a F; end'), ('C', 'w b C; w c C; flush'), ('T', 'w c T; end'), ('C', 'end')], 'nothing is taken back, and b, c are named')
    fixed('the same, F is newer than C', b, U + [('T', 'w a T; w b T; flush'), ('C', 'w b C; w c C; flush'), ('F', 'w a F; end'), ('T', 'w c T; end'), ('C', 'end')], 'nothing is taken back, and b, c are named')
    fixed('T is blocked by F and G, both free', b, U + [('T', 'w a T; w b T; flush'), ('F', 'w a F; end'), ('G', 'w b G; end'), ('T', 'w c T; end')], 'G, F, T, U')
    fixed('blocked in a row: T by A, A by B', b, U + [('T', 'w a T; flush'), ('A', 'w a A; w b A; flush'), ('B', 'w b B; end'), ('A', 'end'), ('T', 'w c T; end')], 'B, A, T, U')
    far = [('T', 'w a T; flush'), ('A', 'w a A; w b A; flush'), ('B', 'w b B; w c B; flush'), ('C', 'w c C; w d/x C; flush'), ('B', 'w d/x B; end'), ('C', 'end'), ('A', 'end')]
    fixed('the circle B and C is two steps away from T', b, U + far + [('T', 'w d/y T; end')], 'nothing is taken back, and c, d/x are named')
    fixed('the same, and T is also blocked by F, which is free and the newest of those', b, U + [('T', 'w e T; flush')] + far + [('F', 'w e F; end'), ('T', 'w d/y T; end')], 'nothing is taken back, and c, d/x are named')
    fixed('the same circle, but the newest run N has nothing to do with it: N goes, then nothing', b, U + far + [('T', 'w d/y T; end'), ('N', 'w new N; end')], 'N, then nothing')
def job(seed): s, f, l = play(seed, False); return seed, s, f, l
if __name__ == '__main__':
    lib(); t, seed = float(sys.argv[1]), int(sys.argv[2])
    if '-v' in sys.argv: print(play(seed, True)[:2]); sys.exit()
    all_fixed()
    import concurrent.futures as cf
    end = time.time() + t; total = Counter(); faults = []; n = 0
    with cf.ThreadPoolExecutor(4) as ex:
        run = {ex.submit(job, seed + i) for i in range(8)}; i = 8
        while run:
            done, run = cf.wait(run, return_when=cf.FIRST_COMPLETED)
            for x in done:
                s, st, f, l = x.result(); n += 1; total += st
                if f: faults.append((len(l), s, f, l))
                if time.time() < end: run.add(ex.submit(job, seed + i)); i += 1
    print(f'{n} rounds from seed {seed}, {len(faults)} with a fault'); print('  ', dict(total)); faults.sort()
    kinds = Counter(f[:60] for _, _, f, _ in faults); print('  ', dict(kinds)); seen = Counter()
    for k, s, f, l in faults:
        seen[f[:40]] += 1
        if seen[f[:40]] <= 3: print(f'\n--- seed {s}: {f[:900]}'); print('\n'.join('      ' + x for x in l))
