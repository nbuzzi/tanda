"""Kills inside of undo, then undo again, killed too, then undo until it says no. nested.py SECONDS"""
from cuts2 import *
import concurrent.futures as cf
def undo_ops(d): ops, _ = trace(d, None, 'undo'); return ops
def kinds(d): return runs(d)
def anyof(d): return {w for w in TEXTS if subprocess.run(['grep', '-rqI', w, d]).returncode == 0}
def pick(n, most): return list(range(1, n + 1)) if n <= most else sorted({1 + i * (n - 1) // (most - 1) for i in range(most)})
def chain(name, code, first, a, b, c, start, late):
    """first: the run itself is killed there (0: whole). a, b, c: where undo is killed (0: not at all)"""
    d = fresh(make)
    try:
        if first: kill(d, W + code, first)
        else: tanda(d, W + code, *O)
        done = rest(d); trail = []
        for x in (a, b, c):
            if not x: continue
            p = kill(d, None, x, 'undo'); trail.append(p.returncode); gone = set(TEXTS) - anyof(d)
            if gone: return f'LOST {sorted(gone)} after undo killed', trail
            if late: saves(d, late)
        if not (a or b or c) and late: saves(d, late)
        gone = set(TEXTS) - anyof(d)
        if gone: return f'LOST {sorted(gone)} after {late} more saves', trail
        k, e = undo_all(d); now = rest(d); gone = set(TEXTS) - anyof(d)
        if gone: return f'LOST {sorted(gone)} at the end; {clean(e)[:200]}', trail
        if 'no run' not in e: return f'undo stops: {clean(e)[:260]}', trail
        return 'start' if now == start else 'as before undo' if now == done else 'ELSEWHERE ' + str(sorted(set(now.items()) ^ set(start.items())))[:200], trail
    except Exception as e: return 'EXCEPTION ' + repr(e)[:200], []
    finally: shutil.rmtree(d, ignore_errors=True)
def passed(end):
    'A is blocked by B, which is free: undo of B killed at each call, again killed, then to the end; three runs in a row'
    from model import P, O as OO, disk
    def ready():
        d = fresh(lambda d: None); os.mkdir(d + '/ctl'); ps = {}
        for f in ('a', 'b', 'c', 'old'): put(d, f, '0')
        for who, n, do in (('T', 0, 'w a T\nm b b2\nflush'), ('A', 0, 'w a A\nw c A\nflush'), ('B', 0, 'w c B\nd old\nend'), ('A', 1, 'end'), ('T', 1, 'w t T\nend')):
            if who not in ps: ps[who] = subprocess.Popen([TANDA, *OO, '-e', P, '--', who], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            put(d, 'ctl/tmp', do); os.rename(d + '/ctl/tmp', f'{d}/ctl/{who}-{n}')
            if do.endswith('end'): ps[who].communicate(timeout=60)
            else: ps[who].stdout.readline()
        return d
    d = ready(); ops, _ = trace(d, None, 'undo'); shutil.rmtree(d); rows = {}; start = {'a': '0', 'b': '0', 'c': '0', 'old': '0'}
    for a in range(1, len(ops) + 1):
        for b in (0, *range(1, len(ops) + 1, 3)):
            if time.time() > end: break
            d = ready(); kill(d, None, a, 'undo'); b and kill(d, None, b, 'undo'); k, e = undo_all(d); now = disk(d); shutil.rmtree(d)
            add(rows, f'{"start" if now == start else "NOT START " + str(now)}; {"" if "no run" in e else clean(e)[:200]}', (a, b))
    report(f'a row of three, {len(ops)} calls of undo', rows)
if __name__ == '__main__':
    lib(); end = time.time() + float(sys.argv[1]); passed(time.time() + 240); total = 0
    with cf.ThreadPoolExecutor(3) as ex:
        for name, code in CODES:
            d = fresh(make); start = rest(d); ops, _ = trace(d, W + code); u = len(undo_ops(d)); shutil.rmtree(d); rows = {}
            work = [(0, a, b, 0, 0) for a in pick(u, 30) for b in (0, *pick(u, 12))] + [(0, a, b, c, 0) for a in pick(u, 7) for b in pick(u, 7) for c in pick(u, 7)] + [(0, a, b, 0, 25) for a in pick(u, 12) for b in (0, u // 2)]
            work += [(f, a, 0, 0, l) for f in range(1, len(ops) + 1) for a in pick(u, 10) for l in (0, 1)] + [(f, a, b, 0, 0) for f in pick(len(ops), 10) for a in pick(u, 6) for b in pick(u, 6)]
            stop = time.time() + max(0, end - time.time()) / (len(CODES) - [c[0] for c in CODES].index(name)); __import__("random").Random(1).shuffle(work); asked = len(work); before_ = total
            def do(w): return None if time.time() > stop else (w, chain(name, code, *w[:4], start, w[4]))
            for x in ex.map(do, work):
                if x: total += 1; add(rows, x[1][0], x[0])
            report(f'{name}: {total - before_} of {asked} chains; the run {len(ops)} calls, undo {u}; (run killed at, undo killed at, again, again, saves after each)', rows); sys.stdout.flush()
    print(total, 'chains', '(the time was over)' if time.time() > end else '')
