"""Which file is it? Files of one length and one time that change places, are made again, or are written in place."""
import itertools, json
from common import *
from collections import Counter
lib(); W = 'needs write, exec\n'; O = ['--allow-exec', '--seconds', '0']; want = sys.argv[1:]
MODES = [('real', {}), ('looked at late', {'FP_SHIFT': 10}), ('even seconds', {'FP_TIME': '2'}), ('even seconds, late', {'FP_TIME': '2', 'FP_SHIFT': 10}), ('no index, late', {'FP_INO': 'zero', 'FP_SHIFT': 10}), ('index moves, late', {'FP_INO': 'moving', 'FP_SHIFT': 10})]
def E(m, **k): return {'LD_PRELOAD': LIB, **{a: str(b) for a, b in m.items()}, **{a: str(b) for a, b in k.items()}}
def body(x, size): return x.encode() * size
def write(p, x, size): os.makedirs(os.path.dirname(p), exist_ok=True); open(p, 'wb').write(body(x, size)); os.utime(p, T0)
def content(d, size, outside=True):
    out = set()
    for r, ds, fs in os.walk(d):
        if not outside: ds[:] = [x for x in ds if x != '.tanda']
        for f in fs:
            if not outside and f.startswith('.tanda-tmp'): continue
            p = os.path.join(r, f)
            if not os.path.islink(p) and os.path.getsize(p) == size: b = open(p, 'rb').read(); out |= {x for x in 'ABCDX' if b == body(x, size)}
    return ''.join(sorted(out))
def undo_all(d, m):
    k = 0
    while k < 9:
        p = tanda(d, None, 'undo', env=E(m))
        if p.returncode: return k, p.stderr.strip().replace('\n', ' / ')[:170]
        k += 1
    return k, 'endless'
def kinds(d):
    u = d + '/.tanda/undo'; out = []
    for r in sorted(os.listdir(u)) if os.path.isdir(u) else []:
        if r[0] == '0' and os.path.exists(f'{u}/{r}/journal.json'): j = json.load(open(f'{u}/{r}/journal.json')); out.append('CUT' if j.get('cut') else 'open' if j['bytes'] is None else 'closed')
    return dict(Counter(out))
def mk(size, extra=None):
    def f(d):
        for n, x in (('a', 'A'), ('b', 'B'), ('c', 'C'), ('p/f', 'A'), ('q/f', 'B')): write(f'{d}/{n}', x, size)
        os.link(d + '/a', d + '/h')
    return f
CODES = {'onto': 'remove("a"); rename("b","a");', 'swap': 'rename("a","t"); rename("b","a"); rename("t","b");', 'circle': 'rename("a","t"); rename("b","a"); rename("c","b"); rename("t","c");',
  'folders': 'rename("p","t"); rename("q","p"); rename("t","q");', 'hard link': 'remove("a"); rename("b","a"); rename("h","b");', 'swap with hard link': 'rename("a","t"); rename("h","a"); rename("t","h");',
  'copy and remove': 'remove("a"); copy("b","a"); remove("b");', 'copy back': 'copy("a","t"); remove("a"); copy("b","a"); remove("b"); rename("t","b");', 'onto after reading': 'read("a"); read("b"); remove("a"); rename("b","a");'}
def clean(t): return {k: v for k, v in files(t).items() if k != 'other'}
def places(only=None):
    for size in (8, 2_000_000):
        for (mode, m), (name, code) in itertools.product(MODES, CODES.items()):
            if size > 8 and mode not in ('real', 'looked at late'): continue
            d = fresh(mk(size)); start = clean(tree(d)); log = d + '-log'; p = tanda(d, W + code + ' save();', *O, env=E(m, FP_LOG=log)); done = clean(tree(d))
            ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]; os.remove(log); k, e = undo_all(d, m); good = clean(tree(d)) == start; shutil.rmtree(d); rows = {}
            for save, stage in ((' save();', 'save'), ('', 'end'), (' save();', 'undo')) if p.returncode == 0 else ():
                n = 0
                while n < len(ops) + 40:
                    n += 1; d = fresh(mk(size)); q = tanda(d, W + code + save, *O, env=E(m, **({} if stage == 'undo' else {'FP_N': n})))
                    if stage == 'undo': q = tanda(d, None, 'undo', env=E(m, FP_N=n))
                    if q.returncode >= 0: shutil.rmtree(d); break
                    tanda(d, W + 'write("other","1"); save();', *O, env=E(m)); r = kinds(d); there = content(d, size); k2, e2 = undo_all(d, m); t = clean(tree(d))
                    lost = set('ABC') - set(there); at = 'start' if t == start else 'done' if t == done else 'between'
                    if lost: rows.setdefault(f'LOST {sorted(lost)} {r}', []).append((stage, n))
                    elif 'CUT' in r and at != 'start': rows.setdefault(f'cut, and undo {k2}x does not reach the start: {e2}', []).append((stage, n))
                    elif 'no run' not in e2: rows.setdefault(f'undo says {e2}', []).append((stage, n))
                    else: rows.setdefault(f'fine', []).append((stage, n))
                    shutil.rmtree(d)
            print(f'   {size} bytes, {mode}, {name}: exit {p.returncode} {p.stderr.strip()[:120]}; whole run and undo {k}x: {"start" if good else "NOT START " + e} | ' + ' | '.join(f'{len(v)} x {w} {v[:3] if w != "fine" else ""}' for w, v in rows.items()), flush=True)
def again(p, size, x):
    'deletes and makes it again until it has the same index; gives whether that worked'
    ino = os.lstat(p).st_ino
    for _ in range(200):
        os.remove(p); write(p, x, size)
        if os.lstat(p).st_ino == ino: return 'same index'
    return 'other index'
def inplace(p, size, x):
    with open(p, 'r+b') as f: f.write(body(x, size))
    os.utime(p, T0); return 'same index'
def replaced(p, size, x): write(p + '~', x, size); os.replace(p + '~', p); return 'other index'
ACTS = {'made again': again, 'written in place, time set back': inplace, 'replaced by rename, same time': replaced}
def others():
    'X is written by somebody else. Is X, or what was there, gone without a word?'
    for base in ('/dev/shm', '/var/tmp'):
        for size, (mode, m), (act, f) in itertools.product((8, 2_000_000), MODES, ACTS.items()):
            if size > 8 and mode not in ('real', 'looked at late'): continue
            for name, code in (('remove', 'remove("a");'), ('move', 'rename("a","n");'), ('onto', 'remove("a"); rename("b","a");'), ('write without reading', 'write("a","new");'), ('write after reading', 'read("a"); write("a","new");'), ('copy', 'copy("a","n");')):
                d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=base); mk(size)(d); p = subprocess.Popen([TANDA, *O, '-e', W + code + ' print("now"); wait(0.5); save();'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env={**os.environ, **{k: str(v) for k, v in E(m).items()}})
                p.stdout.readline(); idx = f(d + '/a', size, 'X'); o = p.communicate()[0].strip().replace('\n', ' / '); here = content(d, size, False); k, e = undo_all(d, m); back = content(d, size, False)
                print(f'   before save | {base} {size} {mode} | {act} ({idx}) | {name}: ' + ('refused' if p.returncode else f'SAVED OVER IT, X in the folder {"X" in here}, after undo {k}x {"X" in back} {e if "no run" not in e else ""}'), flush=True); shutil.rmtree(d)
            for name, code in (('write', 'write("a","new-text");'), ('onto', 'remove("a"); rename("b","a");'), ('move', 'rename("a","n");')):
                d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=base); mk(size)(d); tanda(d, W + code + ' save();', *O, env=E(m)); t = d + ('/n' if name == 'move' else '/a'); os.utime(t, T0)
                if os.path.getsize(t) != size: shutil.rmtree(d); continue
                idx = f(t, size, 'X'); k, e = undo_all(d, m); print(f'   before undo | {base} {size} {mode} | {act} ({idx}) | {name}: undo {k}x {e}; X is {"still there" if "X" in content(d, size, False) else "GONE"}', flush=True); shutil.rmtree(d)
def aged():
    'without the library: files that are really 2.5 s old when the program looks at them, and are changed 0.3 s later; 20 rounds each'
    import concurrent.futures as cf
    def one(x):
        base, (act, f), (name, code), i = x
        d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=base); mk(8)(d); time.sleep(2.5); p = subprocess.Popen([TANDA, *O, '-e', W + code + ' print("now"); wait(0.6); save();'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        p.stdout.readline(); time.sleep(.3); idx = f(d + '/a', 8, 'X') if f else 'nobody'; p.communicate(); here = content(d, 8, False); k, e = undo_all(d, {}); r = f'{base} {act} ({idx}) {name}: ' + ('refused' if p.returncode else f'saved, X after undo {"X" in content(d, 8, False)}'); shutil.rmtree(d); return r
    jobs = list(itertools.product(('/dev/shm', '/var/tmp'), [*ACTS.items(), ('nothing', None), ('only linked', lambda p, s, x: os.link(p, p + '-l') or 'same index'), ('only chmod', lambda p, s, x: os.chmod(p, 0o600) or 'same index')], (('remove', 'remove("a");'), ('onto', 'remove("a"); rename("b","a");'), ('write', 'write("a","new-text");')), range(20)))
    with cf.ThreadPoolExecutor(16) as ex: c = Counter(ex.map(one, jobs))
    for r in sorted(c.items()): print('  ', r[1], 'x', r[0])
if __name__ == '__main__':
    d = fresh(mk(8)); put(d, 't.c', '#include <stdio.h>\n#include <sys/stat.h>\nint main(){struct stat s;for(int i=0;i<2;i++){stat("c",&s);printf("mtime %ld ctime %ld.%09ld index %ld; ",(long)s.st_mtime,(long)s.st_ctim.tv_sec,s.st_ctim.tv_nsec,(long)s.st_ino);}}')
    subprocess.run(['gcc', '-o', 'tanda-look', 't.c'], cwd=d, check=True); os.utime(d + '/c')
    for mode, m in MODES: print('   the switch:', mode, '->', subprocess.run([d + '/tanda-look'], cwd=d, capture_output=True, text=True, env={**os.environ, **E(m)}).stdout)
    shutil.rmtree(d)
    for f in (places, others, aged):
        if want and f.__name__ not in want: continue
        print(f'\n### {f.__name__}: {f.__doc__ or "killed at each call of the save, of the end, and of undo; then one more run, and undo"}'); f()
