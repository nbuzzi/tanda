"""The disk says no: fsync, fdatasync or close fails at the n-th time, or each time from there on. When save() or the end says yes, that is a lie."""
from cuts2 import *
CODE = 'write("a","new a"); rename("k","m"); write("n/x","x"); remove_all("dir"); save(); print("saved");'
def main():
    want = sys.argv[1:]
    for what, code, args in (('save()', W + CODE, O), ('the end, no save()', W + CODE.replace(' save(); print("saved");', ''), O), ('second save()', W + 'write("z","1"); save(); ' + CODE, O), ('undo', None, None)):
        def ready(): d = fresh(make); what == 'undo' and tanda(d, W + CODE, *O); return d
        d = ready(); start = rest(d); shutil.rmtree(d); print('\n### ' + what)
        for only in ('fsync', 'fdatasync', 'close'):
            d = ready(); log = d + '-log'; tanda(d, code, *(args or ('undo',)), env={'LD_PRELOAD': LIB, 'FP_LOG': log, 'FP_ONLY': only}); ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)] if os.path.exists(log) else []; ops and os.remove(log); good = rest(d); shutil.rmtree(d)
            print(f'   {only}: {len(ops)} calls {[re_run(o) for o in ops]}')
            for err, name in ((5, 'EIO'), (28, 'ENOSPC')):
                for on in (False, True):
                    rows = {}
                    for n in range(1, len(ops) + 1):
                        d = ready(); p = tanda(d, code, *(args or ('undo',)), env={'LD_PRELOAD': LIB, 'FP_N': n, 'FP_ERR': err, 'FP_ONLY': only, **({'FP_FROM': 1} if on else {})}); now = {k: v for k, v in rest(d).items() if k != 'z'}
                        state = 'all old' if now == {k: v for k, v in start.items()} else 'all new' if now == {k: v for k, v in good.items() if k != 'z'} else 'MIXED'
                        said = clean((p.stderr.strip() or ' '.join(l for l in p.stdout.splitlines() if l.startswith('note')) or '(nothing)').split('\n -->')[0])[:300]; lie = 'SAID YES: ' if p.returncode == 0 and said == '(nothing)' else ''
                        add(rows, f'{lie}{state}, exit {p.returncode}, saved {"saved" in p.stdout}, {said}', (n, re_run(ops[n - 1]))); shutil.rmtree(d)
                    report(f'   {only} {name} {"from there on" if on else "once"}', {k: [x[1] for x in v] for k, v in rows.items()})
def re_run(o): return re.sub(r'\d{20}-\d+', '<run>', re.sub(r'tanda-tmp-\d+', 'tanda-tmp', o))
import re
if __name__ == '__main__': lib(); main()
