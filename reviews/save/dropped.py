"""A run that was cut and does not stay as one, because its old contents are said to be somewhere else. Are they, and what when somebody changes that file?
   For each kill: maybe one more save (the run is looked at), then a hand, then undo; or 25 more saves, then undo. dropped.py SECONDS"""
from cuts2 import *
import concurrent.futures as cf
def anyof(d): return {w for w in TEXTS if subprocess.run(['grep', '-rqI', w, d]).returncode == 0}
def names(d): return [f for f in ('a', 'b', 't', 'k', 'one', 'c', 'dir/one', 'dir2/one', 'dir2/two', 'dir/two') if os.path.isfile(f'{d}/{f}')]
def removed(d, f): os.remove(f'{d}/{f}')
def edited(d, f): open(f'{d}/{f}', 'r+').write('MINEMINE')
def replaced(d, f): put(d, 'zz', 'MINE'); os.replace(d + '/zz', f'{d}/{f}')
def program(d, f): tanda(d, W + f'write("{f}", "MINE"); save();', *O)
def program_removes(d, f): tanda(d, W + f'remove("{f}"); save();', *O)
def moved_away(d, f): os.makedirs(d + '/else', exist_ok=True); os.rename(f'{d}/{f}', d + '/else/x')
HANDS = [removed, edited, replaced, program, program_removes, moved_away]
MORE = [('same contents twice', 'remove("a"); rename("k","b"); write("c","x"); save();', lambda d: (make(d), put(d, 'k', 'PRECIOUS'))), ('copy, then change', 'copy("a","b"); write("a","new a"); write("k","new k"); save();', make),
  ('append', 'copy("a","b"); append("a","more"); remove("k"); save();', make), ('move over', 'rename("a","b"); rename("k","a"); write("dir/one","x"); save();', make), ('two flushes', 'rename("a","b"); exec("true",[]); rename("b","c"); write("k","new k"); exec("true",[]); remove("dir/one");', make)]
def one(code, mk, n, looked, hand, f, late, opts):
    d = fresh(mk); w = W.replace('write', 'write, exec') if 'exec(' in code else W
    try:
        kill(d, w + code, n, *opts); texts0 = texts(d)
        if looked: saves(d, 1)
        kept = runs(d)
        if f not in names(d): return None
        before = texts(d); hand(d, f); after = texts(d); mine = before - after      # what this hand took away itself
        there = anyof(d); q = saves(d, 25) if late else None; end = anyof(d); all_ = {x for x in TEXTS if x in full}
        lost = all_ - end - mine; k, e = undo_all(d); back = texts(d)
        what = f'LOST {sorted(lost)}, nobody touched it' if lost else 'the old contents are kept'
        if mine and not lost: what += f'; what the hand took away: {"in the folder again after undo" if mine <= back else "still in .tanda" if mine <= anyof(d) else "gone"}'
        return what + f'; before: {kept}' + (f'; note {len(noted(q))}' if q else '') + f'; undo {k}x{"" if "no run" in e else ": " + clean(e)[:230]}'
    except Exception as e: return 'EXCEPTION ' + repr(e)[:200]
    finally: shutil.rmtree(d, ignore_errors=True)
if __name__ == '__main__':
    lib(); end = time.time() + float(sys.argv[1]); total = 0
    with cf.ThreadPoolExecutor(3) as ex:
        for name, code, mk in [(n, c, make) for n, c in CODES[:4] + CODES[4:5] + CODES[6:7]] + MORE:
            opts = ('--allow-exec', *O) if 'exec(' in code else O
            d = fresh(mk); full = texts(d); ops, p = trace(d, (W.replace('write', 'write, exec') if 'exec(' in code else W) + code, *opts); shutil.rmtree(d); rows = {}
            if p.returncode: print('  ', name, 'does not run', p.stderr[:300]); continue
            work = [(n, l, h, f, late) for late in (0, 1) for h in HANDS for n in range(1, len(ops) + 1) for l in (0, 1) for f in ('a', 'b', 'c', 'k', 'dir2/one', 't')]
            def do(w): return None if time.time() > end else (w, one(code, mk, *w, opts))
            for x in ex.map(do, work):
                if x and x[1]: total += 1; add(rows, x[1], (x[0][0], ops[x[0][0] - 1][:40], 'looked' if x[0][1] else '', x[0][2].__name__, x[0][3], 'late' if x[0][4] else ''))
            report(f'{name}: {len(ops)} calls', dict(sorted(rows.items(), key=lambda r: (not r[0].startswith('LOST'), -len(r[1])))[:14])); lost = sum(len(v) for k, v in rows.items() if k.startswith('LOST')); print(f'      in all {sum(map(len, rows.values()))}, LOST {lost}', flush=True)
    print(total, 'cases', '(the time was over)' if time.time() > end else '')
