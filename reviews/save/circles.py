"""Random graphs of runs that overlap, with circles near and far from the newest run. circles.py SECONDS SEED
   An edge X -> Y: Y changed a file after X did, so Y has to go before X. Each edge has its own file. The rule is checked after each undo."""
import random, concurrent.futures as cf
from common import *
from model import P, O, disk
from collections import Counter
def one(seed):
    R = random.Random(seed); n = R.randint(3, 7); d = fresh(lambda d: None); os.mkdir(d + '/ctl'); ps = {}; stats = Counter()
    edges = [(x, y) for x in range(n) for y in range(x + 1, n) if R.random() < .35] + [(y, x) for y in range(1, n) for x in range(y) if R.random() < R.choice([0, .12, .2])]
    order2 = list(range(n)); R.shuffle(order2); name = lambda e: f'f{e[0]}{e[1]}'
    if R.random() < .7: order2.remove(0); order2.append(0)
    ph1 = {i: [name(e) for e in edges if e[0] == i] + [name(e) for e in edges if e[1] == i and e[0] < i] + [f'own{i}'] for i in range(n)}
    ph2 = {i: [name(e) for e in edges if e[1] == i and e[0] > i] + ([f'last{i}'] if R.random() < .6 else []) for i in range(n)}
    seq, last = 0, {}; content = {}; before = {}
    try:
        for i in range(n):
            ps[i] = subprocess.Popen([TANDA, *O, '-e', P, '--', f'P{i}'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        for i, k in [(i, 0) for i in range(n)] + [(i, 1) for i in order2]:
            fs = (ph1, ph2)[k][i]; put(d, 'ctl/tmp', '\n'.join([f'w {f} r{i}' for f in fs] + (['flush'] if k == 0 else ['end']))); os.rename(d + '/ctl/tmp', f'{d}/ctl/P{i}-{k}')
            if k == 0 and ps[i].stdout.readline().strip() != '0': return seed, stats, 'a program failed: ' + ps[i].communicate()[1][:300], edges
            if k == 1 and (ps[i].communicate(timeout=60) or 1) and ps[i].returncode: return seed, stats, f'program {i} ended with {ps[i].returncode}', edges
            for f in fs: before[i, f] = content.get(f); content[f] = f'r{i}'; seq += 1; last[i] = seq
        left = set(range(n)); circles = 0
        while True:
            now = disk(d)
            if now != content: return seed, stats, f'the folder is {now} and should be {content}', edges
            p = tanda(d, None, 'undo'); said = (p.stdout + p.stderr).strip().replace('\n', ' / ')
            if not left: stats['all taken back'] += 1; return seed, stats, None if p.returncode and 'no run' in said else 'it goes on after the end: ' + said, edges
            top = max(left, key=last.get); out = {i: {y for x, y in edges if x == i and y in left} for i in left}
            def reach(i): 
                seen, todo = set(), [i]
                while todo:
                    for y in out[todo.pop()]:
                        if y not in seen: seen.add(y); todo.append(y)
                return seen
            all_ = reach(top) | {top}; ring = {i for i in all_ if i in reach(i)}
            if ring:
                near = 0; edge = {top}
                while not edge & ring: edge = {y for i in edge for y in out[i]}; near += 1
                stats[f'a circle {near} steps away'] += 1; want = {name(e) for e in edges if e[0] in ring and e[1] in ring and e[0] in reach(e[1])}
                if not p.returncode: return seed, stats, f'a circle {sorted(ring)} can be reached from {top}, and undo took something back: {said}', edges
                if disk(d) != content: return seed, stats, 'it refused and changed something: ' + said, edges
                named = {w for w in said.split('same time:')[-1].replace(',', ' ').split() if w[0] == 'f' and w[1:].isdigit()}
                if len(want) <= 10 and named != want: stats[f'names: {"too many" if named > want else "too few" if named < want else "others"}'] += 1; stats['names, example', seed, tuple(sorted(named)), tuple(sorted(want))] += 1
                return seed, stats, None, edges
            free = [i for i in all_ if not out[i]]; u = max(free, key=last.get)
            if p.returncode: return seed, stats, f'without a circle undo refuses; {u} is free: {said}', edges
            for (i, f), b in before.items():
                if i == u:
                    if b is None: content.pop(f)
                    else: content[f] = b
            if disk(d) != content: return seed, stats, f'{u} should have been taken back, newest {top}: {said}', edges
            if ('passed over' in said) != (u != top): return seed, stats, f'wrong note, {u} was taken back, newest {top}: {said}', edges
            stats['right' if u == top else 'right, passed over'] += 1; left.remove(u)
    except Exception as e: return seed, stats, 'EXCEPTION ' + repr(e)[:300], edges
    finally:
        for p in ps.values(): p.kill(); p.communicate()
        shutil.rmtree(d, ignore_errors=True)
if __name__ == '__main__':
    end, seed = time.time() + float(sys.argv[1]), int(sys.argv[2]); total = Counter(); bad = []; n = 0
    with cf.ThreadPoolExecutor(3) as ex:
        run = {ex.submit(one, seed + i) for i in range(6)}; i = 6
        while run:
            done, run = cf.wait(run, return_when=cf.FIRST_COMPLETED)
            for x in done:
                s, st, f, e = x.result(); n += 1; total += st
                if f: bad.append((len(e), s, f, e))
                if time.time() < end: run.add(ex.submit(one, seed + i)); i += 1
    print(f'{n} graphs from seed {seed}, {len(bad)} with a fault'); print('  ', {k: v for k, v in total.items() if isinstance(k, str)}); print('   names:', [k[1:] for k in total if not isinstance(k, str)][:6])
    for _, s, f, e in sorted(bad)[:8]: print(f'   seed {s}: {f[:600]} | edges {e}')
