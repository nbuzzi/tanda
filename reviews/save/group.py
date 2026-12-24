"""A model of section 4 of 016 (saving together), compared with the simple rule: one save for each function, in the same order.
   group.py [N]: all lists of N functions (default 3), with a foreign change at every moment, a kill at every step, a full disk, a path that is refused.
   The design is taken as it is written. The names in ALL are repairs; each difference is put down to the first repair that ends it."""
import itertools, sys, random, collections, time
# What a function does. s: the state grows, w: a blind write made of the state, a: read and add, c: copy, d: delete, m: move, x: an error, r: refuse
FN = {
    'state': [('s',)], 'f': [('s',), ('w', 'f')], 'g': [('s',), ('w', 'g')], 'fg': [('s',), ('w', 'f'), ('w', 'g')], 'addf': [('s',), ('a', 'f')],
    'big': [('s',), ('w', 'g', 9)], 'copy': [('s',), ('c', 'f', 'g')], 'delf': [('s',), ('d', 'f')], 'move': [('s',), ('m', 'f', 'h')],
    'fail': [('s',), ('w', 'f'), ('x',)], 'refuse': [('r',), ('s',), ('w', 'g')]}
# changed: after R010 only the paths that were changed are forgotten, not all that J touched
# knows:   what the program knows about files goes back to the mark too, before a function runs again
# alone:   when no path is the reason, each function gets its own save, as in the simple rule
# back:    a group that was cut is taken back by whoever writes next, also when it is not the last thing that was written
ALL = ('changed', 'knows', 'alone', 'back')


class Killed(Exception):
    pass


class World:
    def __init__(w, fns, limit, fix, foreign=(), kill=None, free=99, deny=None, known='fgh', after=None):
        w.fns, w.limit, w.fix, w.foreign, w.kill, w.free, w.deny, w.after = fns, limit, fix, dict(foreign), kill, free, deny, after
        w.disk = {'f': ('f0',), 'g': ('g0',)}
        w.base = {p: w.disk[p] for p in known if p in w.disk}
        w.t, w.log, w.ans, w.state, w.runs = 0, [], {}, (), []

    def tick(w):
        for p in w.foreign.get(w.t, ()):
            w.disk[p] = ('X' + p,)
            w.log.append(('X', p))
        if w.kill == w.t:
            raise Killed
        w.t += 1

    def answer(w, i, a):
        w.ans[i] = a
        w.log.append(('A', i))

    def run(w, i, st, pend, moved):
        """-> state, pending, answer, touched, moved. pending None: it has to wait for the next group"""
        if ('R', i) not in w.log:
            w.log.append(('R', i))
        p0, s0, m0, pend, moved, touched = pend, st, moved, dict(pend), set(moved), set()

        def look(p):
            if p in pend:
                return pend[p][0]
            w.base[p] = w.disk.get(p)
            return w.disk.get(p)

        def put(p, v, size=1):
            if p not in pend:
                now = w.disk.get(p)
                if p in w.base and w.base[p] != now:
                    del w.base[p]
                    raise ValueError('R010 ' + p)
                w.base[p] = now
            pend[p] = (v, size)
        try:
            for op in w.fns[i]:
                k = op[0]
                for p in op[1:]:
                    if isinstance(p, str):
                        touched.add(p)
                        if p in m0:
                            return s0, None, None, touched, m0
                if k == 's':
                    st = st + (i,)
                elif k == 'w':
                    put(op[1], ('w',) + st, *op[2:])
                elif k == 'a':
                    put(op[1], (look(op[1]) or ()) + (i,))
                elif k in 'cm':
                    v = look(op[1])
                    if v is None:
                        raise ValueError('missing')
                    put(op[2], v)
                    moved.add(op[2])
                    if k == 'm':
                        put(op[1], None, 0)
                        moved.add(op[1])
                elif k == 'd':
                    if look(op[1]) is None:
                        raise ValueError('missing')
                    put(op[1], None, 0)
                    moved.add(op[1])
                elif k == 'x':
                    raise ValueError('fail')
                elif k == 'r' and len(st) == 1:
                    return s0, p0, (409,), touched, m0
        except ValueError as e:
            return s0, p0, (500, str(e)), touched, m0
        return st, pend, (200, st), touched, moved

    def swap(w, pend):
        run = {'files': {p: (w.disk.get(p), v) for p, (v, _) in pend.items()}, 'closed': False}
        w.runs.append(run)
        for p, (v, _) in pend.items():
            w.tick()
            if v is None:
                w.disk.pop(p, None)
            else:
                w.disk[p] = v
        w.tick()
        run['closed'] = True
        w.tick()

    def go(w):
        queue = collections.deque(range(len(w.fns)))
        try:
            while queue:
                w.group(queue)
            w.tick()
        except Killed:
            w.restart()
        return w

    def group(w, queue):
        group, st, pend, moved = [], w.state, {}, set()
        while queue and len(group) < w.limit:
            i = queue[0]
            w.tick()
            mark = (st, dict(pend), dict(w.base))
            s, p, a, touched, moved = w.run(i, st, pend, moved)
            if p is None:
                w.base = mark[2] if 'knows' in w.fix else w.base
                break
            queue.popleft()
            group.append((i, mark, a, touched, p != pend))
            st, pend = s, p
            if not pend:
                w.settle(group, st)
                group = []
        if group:
            w.save(group, st, pend, queue)

    def settle(w, group, st):
        w.state = st
        for r in group:
            w.answer(r[0], r[2])

    def save(w, group, st, pend, queue):
        if not pend:
            return w.settle(group, st)
        w.tick()
        bad, reason = [p for p in pend if w.base.get(p) != w.disk.get(p)], 'X'
        if not bad and w.deny in pend and pend[w.deny][0] != w.disk.get(w.deny):
            bad, reason = [w.deny], 'D'
        if bad:
            j = next(n for n, r in enumerate(group) if r[3] & set(bad) and r[4])
            i, mark, _, touched, _ = group[j]
            later = [r[0] for r in group[j + 1:]]
            if 'knows' in w.fix:
                w.base = dict(mark[2])
            if j:
                w.save(group[:j], mark[0], mark[1], queue)
            if reason == 'X':
                for p in (bad if 'changed' in w.fix or w.limit == 1 else touched):
                    w.base.pop(p, None)
                w.answer(i, (500, 'R010 ' + bad[0]))
            elif len(group) == 1:
                w.answer(i, (500, 'denied'))
            else:
                w.one(i)
            queue.extendleft(reversed(later))
            return
        need = sum(size for _, size in pend.values())
        if need > w.free:
            if 'knows' in w.fix:
                w.base = dict(group[0][1][2])
            if len(group) > 1 and 'alone' in w.fix:
                for r in group:
                    w.one(r[0])
                return
            for r in group:
                if r[4]:
                    w.answer(r[0], (500, 'full'))
            queue.extendleft(reversed([r[0] for r in group if not r[4]]))
            return
        w.free -= need
        w.swap(pend)
        for p, (v, _) in pend.items():
            if v is None:
                w.base.pop(p, None)
            else:
                w.base[p] = v
        w.settle(group, st)

    def one(w, i):
        limit, w.limit = w.limit, 1
        queue = collections.deque([i])
        while queue:
            w.group(queue)
        w.limit = limit

    def back(w, every):
        for r in [r for r in reversed(w.runs) if not r['closed']]:
            now = [w.disk.get(p) for p in r['files']]
            pairs = list(r['files'].values())
            if all(n == new for n, (_, new) in zip(now, pairs)):
                r['closed'] = True          # complete: it counts
                continue
            if (r is not w.runs[-1] and not every) or any(n not in pair for n, pair in zip(now, pairs)):
                continue
            for p, (old, _) in r['files'].items():
                if old is None:
                    w.disk.pop(p, None)
                else:
                    w.disk[p] = old
            w.runs.remove(r)

    def restart(w):
        w.log.append(('K',))
        every = 'back' in w.fix
        if w.after:                         # another program saves before the server is there again
            if every:
                w.back(True)
            old = w.disk.get(w.after)
            new = (old or ()) + ('P',)
            w.disk[w.after] = new
            w.runs.append({'files': {w.after: (old, new)}, 'closed': True})
        w.back(every)


def freeze(d):
    return tuple(sorted(d.items()))


def order(w):
    """What somebody outside can see: an answer before a foreign change, and a foreign change before the first run"""
    seen, out = [], set()
    for e in w.log:
        if e[0] == 'X':
            out |= {(a, e) for a in seen if a[0] == 'A'}
        if e[0] == 'R':
            out |= {(x, e) for x in seen if x[0] == 'X'}
        seen.append(e)
    return out


def places(foreign, most):
    for at in itertools.combinations_with_replacement(range(most), len(foreign)):
        d = {}
        for t, p in zip(at, foreign):
            d.setdefault(t, []).append(p)
        yield d


def right(names, kw, fix, foreign, killed, cache):
    """All that the simple rule can give"""
    key = (names, fix)
    if key not in cache:
        out, fns, most = collections.defaultdict(list), [FN[n] for n in names], 6 * len(names) + 2
        for at in places(foreign, most):
            for kill in range(most) if killed else [None]:
                w = World(fns, 1, fix, at, kill, **kw).go()
                out[freeze(w.disk) if killed else (freeze(w.ans), w.state, freeze(w.disk))].append((dict(w.ans), order(w)))
        cache[key] = out
    return cache[key]


def same(w, killed, table):
    mine = order(w)
    if killed:
        return any(all(a.get(i) == x for i, x in w.ans.items()) and all(o in seen or o[1][0] == 'R' for o in mine) for a, seen in table.get(freeze(w.disk), ()))
    return any(mine <= seen for _, seen in table.get((freeze(w.ans), w.state, freeze(w.disk)), ()))


def tell(names, at, kill, kw, w):
    parts = [' + '.join(names)] + ([f'foreign {at}'] if at else []) + ([f'killed at step {kill}'] if kill is not None else []) + ([str(kw)] if kw else [])
    return f"{'; '.join(parts)} -> answers {w.ans}, state {w.state}, files {w.disk}, log {' '.join(''.join(map(str, e)) for e in w.log)}"


SETTINGS = [((), False, {}), (('f',), False, {}), (('g',), False, {}), (('f', 'g'), False, {}), (('g', 'f'), False, {}), ((), False, {'free': 3}), ((), False, {'free': 1}),
            ((), False, {'deny': 'f'}), ((), False, {'deny': 'g'}), (('f',), False, {'known': ''}), (('f',), False, {'free': 2}), ((), True, {}), ((), True, {'after': 'h'}),
            ((), True, {'after': 'f'}), (('g',), True, {})]


def compare(n, budget):
    start, orders, faults, first, partial = time.time(), 0, collections.Counter(), {}, []
    for foreign, killed, kw in SETTINGS:
        cache, here = {}, collections.Counter()
        for names in itertools.product(FN, repeat=n):
            if time.time() - start > budget:
                partial.append(str((foreign, killed, kw)))
                break
            fns = [FN[x] for x in names]
            for at in places(foreign, 3 * n + 3):
                for kill in range(4 * n + 6) if killed else [None]:
                    orders += 1

                    def good(fix):
                        ref = ALL if 'back' in fix else ALL[:3]     # a new start does the same in the simple rule
                        return same(World(fns, 64, fix, at, kill, **kw).go(), killed, right(names, kw, ref, foreign, killed, cache))
                    if good(()):
                        continue
                    why = next((f for f in ALL if good((f,))), None) or ('two repairs together' if good(ALL) else 'NO REPAIR HELPS')
                    here[why] += 1
                    size = (n, len(foreign) + (kill is not None) + len(kw), sum(len(FN[x]) for x in names), kill or 0)
                    if why not in first or size < first[why][0]:
                        first[why] = (size, tell(names, at, kill, kw, World(fns, 64, (), at, kill, **kw).go()))
        faults += here
        print(f'   {n} functions, foreign {foreign}, killed {killed}, {kw}: {orders} orders so far, differ here {dict(here)}, {time.time() - start:.0f} s', flush=True)
    print(f'== {n} functions: {orders} orders, {sum(faults.values())} differ from the simple rule' + (f'; NOT COMPLETE, the time was over at {partial}' if partial else ''))
    for why, (_, text) in first.items():
        print(f'  [{why}] {faults[why]} times, the shortest: {text}')


def undo(n):
    """After a run without trouble one undo has to give files that were there after some function of the simple rule"""
    bad, total, steps = 0, 0, collections.Counter()
    for names in itertools.product(FN, repeat=n):
        fns = [FN[x] for x in names]
        w = World(fns, 64, ()).go()
        total += 1
        if not w.runs:
            continue
        for p, (old, _) in w.runs[-1]['files'].items():
            if old is None:
                w.disk.pop(p, None)
            else:
                w.disk[p] = old
        was = [freeze(World(fns[:k], 1, ALL).go().disk) for k in range(n + 1)]
        if freeze(w.disk) in was:
            steps[n - max(k for k in range(n + 1) if was[k] == freeze(w.disk))] += 1
        else:
            bad += 1
    print(f'== undo after {n} functions: {total} lists, {bad} give files that were never there; functions that one undo takes back: {dict(sorted(steps.items()))}')


def waiting(rate, save, more, limit):
    """Requests come at random. At most 1000 are open, more get a 503, and so does what has waited 10 s. A function runs 0.5 ms (assumed)"""
    r, t, come = random.Random(1), 0.0, []
    while t < (300_000 if rate == 1 else 30_000):
        t += r.expovariate(rate / 1000)
        come.append(t)
    now, k, wait, lost, line = 0.0, 0, [], 0, collections.deque()

    def arrive():
        nonlocal k, lost
        while k < len(come) and come[k] <= now:
            if len(line) < 1000:
                line.append(come[k])
            else:
                lost += 1
            k += 1
    while k < len(come) or line:
        if not line:
            now = max(now, come[k])
        arrive()
        begin, group = now, []
        while line and len(group) < limit and now - begin < 50:
            c = line.popleft()
            if now - c > 10_000:
                lost += 1
                continue
            group.append(c)
            now += 0.5
            arrive()
        if group:
            now += save + more * (len(group) - 1)
            wait += [now - c for c in group]
    wait.sort()
    return f'{wait[len(wait) // 2]:.0f}, {wait[len(wait) * 99 // 100]:.0f}, {wait[-1]:.0f} ms, {len(wait) / now * 1000:.0f}/s, {lost} of {len(come)}'


def waits():
    print('== waiting (arithmetic, not measured) | group: median, 99 of 100, longest, answers a second, 503 | one save for each: the same')
    for save, more, name in ((90, 0, 'one file, 90 ms'), (90, 6.7, 'a file for each, 90 ms + 6.7 ms'), (90, 1.5, 'a file for each, 8 threads, + 1.5 ms'), (5, 0, 'one file, 5 ms')):
        for rate in (1, 100, 2000):
            print(f'   {rate}/s, {name} | {waiting(rate, save, more, 64)} | {waiting(rate, save, more, 1)}', flush=True)


if __name__ == '__main__':
    most = int(sys.argv[1]) if len(sys.argv) > 1 else 3
    waits()
    for size in range(1, most + 1):
        undo(size)
        compare(size, 1500)
