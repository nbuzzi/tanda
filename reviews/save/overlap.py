"""One file, several runs. A wrote p for a program that it started; then others change p (programs, by hand, back to A's text, removed); then A fails
   (an error of its own, the disk at some call of its save, or a kill); then maybe one more change; then undo to the end. overlap.py SECONDS
   The rule: later runs go first. What A left is taken back when p has A's text again. When that never comes, undo says so, names the place of the old
   text, and older runs can still be taken back. The old text is always somewhere. No text of somebody else is ever overwritten."""
import itertools, random, re, concurrent.futures as cf
from common import *
from collections import Counter
W = 'needs write, exec\n'; O = ['--allow-exec', '--seconds', '0']; OLD = 'PRECIOUS'
A = W + 'write("p","A wrote"); write("z","A"); exec("true",[]); print("now"); while !exists("go") { wait(0.005); } '
ENDS = {'fails': 'fail("A fails");', 'saves': 'let r = try { write("x","A"); save() }; print(f"R {r}"); write("y","1"); save();', 'saves and ends': 'write("x","A"); save();'}
ACTS = ['program', 'other', 'back', 'removed', 'old']
def now(d, f='p'): return open(f'{d}/{f}').read() if os.path.isfile(f'{d}/{f}') else None
def act(d, what, i, runs_):
    if what == 'program':
        before = now(d); t = f'program {i}'; q = tanda(d, W + f'write("p","{t}"); save();', *O)
        if q.returncode: raise RuntimeError('a program could not write: ' + q.stderr[:200])
        runs_.append((before, t))
    elif what == 'removed': os.path.exists(d + '/p') and os.remove(d + '/p')
    else: open(d + '/z_tmp', 'w').write({'other': f'by hand {i}', 'back': 'A wrote', 'old': OLD}[what]); os.replace(d + '/z_tmp', d + '/p')
def places(d): return subprocess.run(['grep', '-rlI', '--exclude=journal*', OLD, d], capture_output=True, text=True).stdout.replace(d + '/', '').split()
def one(seq, end, at, post, trace=False):
    """at: the calls that fail (or, with end 'killed', nothing)"""
    d = fresh(lambda d: (put(d, 'p', OLD), put(d, 'old', '0'))); log = d + '-log'; p = None
    try:
        tanda(d, W + 'write("old","U"); save();', *O); runs_ = []
        e = {**os.environ, 'LD_PRELOAD': LIB, 'FP_ERR': '5', 'FP_LIST': ',' + ''.join(f'{x},' for x in at), **({'FP_LOG': log} if trace else {})}
        p = subprocess.Popen([TANDA, *O, '-e', A + ENDS.get(end, 'wait(9);')], cwd=d, env=e, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); p.stdout.readline()
        for i, a in enumerate(seq): act(d, a, i, runs_)
        mark = sum(1 for _ in open(log)) if trace else 0
        if end == 'killed': p.kill()
        put(d, 'go', ''); o, er = p.communicate(timeout=60); said = o + er
        if trace: return mark, [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]
        end_p = now(d); hand0 = bool(seq) and seq[-1] == "other"; os.remove(d + "/go"); good = '"Ok"' in said or (end == 'saves and ends' and p.returncode == 0)
        for i, a in enumerate(post): act(d, a, 10 + i, runs_)
        cur = now(d); told = []; bad = []; prev = None; hand = cur if cur and cur.startswith('by hand') else None
        if OLD not in (cur or '') and not places(d): bad.append('LOST the old text, before any undo')
        if end_p == OLD: return "taken back at once", [b for b in ([] if not hand0 else ["A overwrote what somebody wrote by hand"])], clean(said)[:300], []
        # what the rule gives
        x = cur; blocked = False
        for before, after in reversed(runs_):
            if x == after: x = before
            elif x == before: pass
            else: blocked = True; break
        if good: want = 'a good run'
        elif blocked: want = 'blocked'
        elif x == 'A wrote': want = OLD
        elif x == OLD: want = OLD
        else: want = 'never'
        for k in range(14):
            q = tanda(d, None, 'undo'); t = (q.stdout + q.stderr).strip(); told.append(t); here = now(d)
            if OLD != here and not places(d): bad.append('LOST the old text in undo'); break
            if hand and here != hand: bad.append('undo overwrote what somebody wrote by hand'); break
            if q.returncode and (t == prev or 'no run to take back' in t): break
            prev = t
        else: bad.append('undo has no end')
        end_ = now(d); older = now(d, 'old'); text = ' '.join(told); named = [f for f in re.findall(r'\.tanda/undo/[\w./-]*\w', text) if os.path.isfile(f'{d}/{f}') and OLD in open(f'{d}/{f}', errors='replace').read()]
        if want == OLD and end_ != OLD: bad.append(f'p is {end_!r} at the end, and the old text could come back')
        if want == 'never' and end_ != x: bad.append(f'p is {end_!r} and should stay {x!r}')
        if want == 'never' and not named: bad.append('undo does not name the place of the old text')
        if want in (OLD, 'never') and older != '0': bad.append('the older run is not taken back')
        if want == 'blocked' and older != 'U': bad.append('note: an older run went although a good one is in the way')
        if 'changed by someone else' in said and not seq: bad.append('A says that someone else changed p, and nobody did')
        return want, [('killed: ' if end == 'killed' else '') + b for b in bad], clean(said)[:300], [clean(t)[:200] for t in told]
    except Exception as x: return 'EXCEPTION', [repr(x)[:200]], '', []
    finally:
        if p: p.kill(); p.communicate()
        os.path.exists(log) and os.remove(log); shutil.rmtree(d, ignore_errors=True)
def clean(s): return re.sub(r'\d{20}-\d+', '<run>', s.replace('\n', ' / '))
def main():
    lib(); end = time.time() + float(sys.argv[1]); work = []
    for n in range(4):
        for seq in itertools.product(ACTS, repeat=n):
            for post in ((), ('other',), ('back',), ('program',)):
                work.append((n + len(post), seq, 'fails', (), post))
                if n < 3: work.append((n + len(post), seq, 'killed', (), post))
    for seq in ((), ('program',), ('other',), ('program', 'program'), ('removed',), ('program', 'other')):
        for e in ('saves', 'saves and ends'):
            mark, ops = one(seq, e, (), (), True)
            for x in range(mark + 1, len(ops) + 1):
                for post in ((), ('back',)):
                    work.append((9, seq, e, (x,), post))
                    work += [(9, seq, e, (x, y), post) for y in range(x + 1, min(x + 12, len(ops)) + 1, 2)]
    asked = len(work); work.sort(key=lambda w: w[0] if w[0] < 3 else 3); head = [w for w in work if w[0] < 3]; tail = [w for w in work if w[0] >= 3]; random.Random(1).shuffle(tail); total = Counter(); rows = {}
    def do(w): return None if time.time() > end else (w, one(*w[1:]))
    with cf.ThreadPoolExecutor(3) as ex:
        for x in ex.map(do, head + tail):
            if not x: continue
            w, (want, bad, said, told) = x; total[want] += 1
            for b in bad: rows.setdefault(b if "p is" not in b else re.sub(r"'(by hand|program) \d+'", r"'\1'", b), []).append((w[1:], said, told))
    print(f'{sum(total.values())} of {asked} cases; what the rule gives: {dict(total)}; {sum(map(len, rows.values()))} complaints')
    for b, at in sorted(rows.items(), key=lambda r: -len(r[1])):
        w, said, told = min(at, key=lambda a: (len(a[0][0]) + len(a[0][3]) + len(a[0][2]))); print(f'   {len(at)} x {b}\n      the shortest: others {w[0]}, A {w[1]} {w[2]}, then {w[3]}\n      A says {said!r}\n      undo says {told[:6]}')
if __name__ == '__main__': main()
