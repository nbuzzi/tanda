"""A save fails, and then taking back fails too: at a second call, or for a while (a disk that is full and has room again). revert.py SECONDS
   What the message promises is compared with the folder, with what undo then does, and with what is left after 25 more saves."""
from cuts2 import *
import re, concurrent.futures as cf
S = 'write("a","new a"); rename("k","m"); write("n/x","x"); remove_all("dir");'
PROGRAMS = {'save() and the end': W + S + ' save();', 'no save()': W + S, 'after a save()': W + 'write("z","1"); save(); ' + S + ' save();',
  'goes on, 25 saves': W + 'let r = try { ' + S + ' save() }; print(f"R {r}"); for i in 1..=25 { write("other", f"{i}"); save(); }',
  'goes on, same files': W + 'let r = try { ' + S + ' save() }; print(f"R {r}"); for i in 1..=25 { let q = try { write("a", f"later {i}"); save() }; if i == 1 { print(f"Q {q}"); } }', 'undo': None}
def mine(d): return {k: v for k, v in rest(d).items() if k not in ('z', '.tanda')}
def anyof(d): return {w for w in TEXTS if subprocess.run(['grep', '-rqI', w, d]).returncode == 0}
def temps(d): return [os.path.relpath(os.path.join(r, f), d) for r, ds, fs in os.walk(d) if '.tanda/' not in r + '/' for f in fs if f.startswith('.tanda-tmp')]
def env(n, how): return {'LD_PRELOAD': LIB, 'FP_N': n, 'FP_ERR': 28 if how[0] == 'for' else 5, **({'FP_N2': how[1]} if how[0] == 'and' else {'FP_FROM': 1, 'FP_COUNT': how[1]} if how[0] == 'for' else {})}
def ready(what):
    d = fresh(make)
    if what == 'undo': tanda(d, W + S + ' save();', *O)
    return d
def run(d, what, e): return tanda(d, None, 'undo', env=e) if what == 'undo' else tanda(d, PROGRAMS[what], *O, env=e)
def differ(now, old):
    out = {p for p in set(now) | set(old) if now.get(p) != old.get(p)}
    return {p for p in out if not any(q != p and q.startswith(p + '/') for q in out)}
def one(what, n, how, late, start):
    d = ready(what)
    try:
        base = mine(d); p = run(d, what, env(n, how)); now = mine(d); text = p.stdout + p.stderr; rows = []
        said = text if what != 'undo' else p.stderr
        first = re.search(r'^(?:error: )?(R.*)$', said, re.M); msg = first.group(1) if first else ''
        new = 'goes on' in what; ok = ('"Ok"' in msg[:9] or 'Ok(' in msg[:8]) if new else p.returncode == 0
        for t in temps(d):
            if t not in said: rows.append('SILENT: a temporary file stays and is not named')
        gone = set(TEXTS) - anyof(d)
        if gone: rows.append(f'LOST {sorted(gone)} right after the run')
        what_changed = differ(now, base)
        if what == 'goes on, same files': what_changed -= {'a'}
        listed = said.split('not taken back:', 1)[1] if 'not taken back:' in said.replace('and not taken back:', '') else ''
        if what == 'undo': listed = said
        again = '`tanda undo` can try again' in said or 'undo can be run again' in said
        if ok: state = 'success'
        elif not what_changed: state = 'error, all is old' + (', and it says not taken back' if listed and what != 'undo' else '')
        elif what == 'undo' and now == start: state = 'undo failed, and all is back'
        else:
            quiet = sorted(x for x in what_changed if x not in listed); state = 'error, files are mixed, ' + (f'SILENT about {quiet}' if quiet and what != 'undo' else 'named') + (', undo is promised' if again else ', undo is NOT promised')
        if late and 'goes on' not in what: saves(d, 25)
        gone = set(TEXTS) - anyof(d)
        if gone and not ok and state != 'undo failed, and all is back': rows.append(f'LOST after 25 more saves')
        if not ok:
            k, e = undo_all(d); t = mine(d); end = 'start' if t == start else 'as before' if t == now else 'ELSEWHERE'
            if what == 'goes on, same files' and end != 'start': end += f' (a is {t.get("a", ("", "", b"nothing"))[2][:12]!r})'
            if what_changed or 'all is old' not in state: state += f'; undo -> {end}{"" if "no run" in e else ": " + clean(e)[:200]}'
            elif t != start: state += f'; undo -> {end}{"" if "no run" in e else ": " + clean(e)[:160]}'
        return ' | '.join([state] + rows), clean(re.sub(r'tanda-tmp-\d+', 'tanda-tmp', said.strip()))[:420]
    except Exception as e: return 'EXCEPTION ' + repr(e)[:200], ''
    finally: shutil.rmtree(d, ignore_errors=True)
def main():
    lib(); end = time.time() + float(sys.argv[1]); d = fresh(make); start = mine(d); shutil.rmtree(d); total = 0
    with cf.ThreadPoolExecutor(3) as ex:
        for what in PROGRAMS:
            stop = min(end, time.time() + (end - time.time()) / (len(PROGRAMS) - list(PROGRAMS).index(what)))
            def trace_(e):
                d = ready(what); log = d + '-log'; run(d, what, {**e, 'LD_PRELOAD': LIB, 'FP_LOG': log}); o = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)] if os.path.exists(log) else []
                o and os.remove(log); shutil.rmtree(d); return o
            ops = trace_({}); most = len(ops)
            if 'goes on' in what: most = next((i for i, o in enumerate(ops) if 'journal' in o and i > 60), 90); most = min(len(ops), max(most, 90))
            work = []
            for n in range(1, most + 1):
                after = len(trace_(env(n, ('once',)))); last = min(after, n + 45)
                work += [(n, ('once',), l) for l in (0, 1)] + [(n, ('and', m), l) for m in range(n + 1, last + 1) for l in (0, 1)] + [(n, ('for', c), l) for c in (2, 4, 8, 15, 30) for l in (0, 1)]
            R = __import__('random').Random(1); R.shuffle(work); rows = {}; texts_ = {}; done = 0
            def do(w): return None if time.time() > stop else (w, one(what, *w, start))
            for x in ex.map(do, work):
                if x: done += 1; (n, how, l), (row, said) = x; add(rows, row, (n, ops[n - 1][:46] if n <= len(ops) else '', how, 'late' if l else 'at once')); texts_.setdefault(row, said)
            total += done; print(f'\n### {what}: {most} calls, {done} of {len(work)} pairs of failures')
            for row, at in sorted(rows.items(), key=lambda r: (not re.search('LOST|SILENT|ELSEWHERE|EXCEPTION', r[0]), -len(r[1])))[:22]: print(f'   {len(at)} x {row}\n        first {at[:2]}\n        says {texts_[row]!r}')
            sys.stdout.flush()
    print(total, 'cases')
if __name__ == '__main__': main()
