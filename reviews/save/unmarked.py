"""The disk refuses everything for a while (as when it is mounted read only after an error): the save, taking it back, and the journal. Then it works again.
   What was promised to undo, and what is left of it, directly and after N more saves."""
from revert import *
def main():
    lib(); d = fresh(make); start = mine(d); shutil.rmtree(d)
    for what in ('save() and the end', 'no save()', 'after a save()'):
        d = ready(what); log = d + '-log'; run(d, what, {'LD_PRELOAD': LIB, 'FP_LOG': log}); ops = [l.split(' ', 1)[1].strip() for l in open(log)]; os.remove(log); shutil.rmtree(d)
        rows = {}
        for n in range(8, len(ops) + 1):
            for c in (15, 30, 200):
                for later in (0, 1, 25):
                    d = ready(what)
                    try:
                        p = run(d, what, {'LD_PRELOAD': LIB, 'FP_N': n, 'FP_ERR': 30, 'FP_FROM': 1, 'FP_COUNT': c}); now = mine(d); said = p.stdout + p.stderr
                        if now == start or p.returncode == 0: continue
                        promised = '`tanda undo` can try again' in said; unmarked = '.tanda/undo (' in said.split('not taken back:', 1)[-1]
                        s = saves(d, later) if later else None; told = 'tanda undo' in (getattr(s, 'stdout', '') or '') + (getattr(s, 'stderr', '') or '') if s is not None else '-'
                        gone = set(TEXTS) - anyof(d); undo_all(d); back = mine(d) == start
                        add(rows, (later, 'promised' if promised else 'not promised', 'journal not written' if unmarked else 'journal written', 'undo -> start' if back else 'undo does NOT reach the start', f'LOST {len(gone)} texts' if gone else 'no text lost', f'note: {told}'), (n, os.path.basename(ops[n - 1])[:30], c))
                    finally: shutil.rmtree(d, ignore_errors=True)
        print(f'\n### {what}, {len(ops)} calls')
        for r, at in sorted(rows.items()): print(f'   {len(at)} x {r[0]} later saves; ' + '; '.join(r[1:]) + f' | first {at[:2]}')
        sys.stdout.flush()
if __name__ == '__main__': main()
