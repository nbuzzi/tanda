"""A save fails in the middle, and nothing can be taken back (the disk turned read-only, or every call fails). What is said, and is it so?"""
from common import *
lib(); W = 'needs write\n'; O = ['--seconds', '0']
def make(d): put(d, 'a', 'a0\n'); put(d, 'b', 'b0\n'); put(d, 'c', 'c0\n')
for name, code in (('save()', 'write("a","a1\\n"); write("b","b1\\n"); rename("c","d"); save();'), ('save() in a try', 'write("a","a1\\n"); write("b","b1\\n"); rename("c","d"); match try { save() } { Ok(_) => print("saved"), Err(e) => print(f"try got: {e}") }; print(read("a").trim());'), ('no save()', 'write("a","a1\\n"); write("b","b1\\n"); rename("c","d");')):
    d = fresh(make); log = d + '-log'; tanda(d, W + code, *O, env={'LD_PRELOAD': LIB, 'FP_LOG': log}); ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]; os.remove(log); shutil.rmtree(d); print('\n### ' + name, len(ops), 'calls')
    for err, how in ((30, 'EROFS from there on'), (28, 'ENOSPC from there on')):
        seen = {}
        for n in range(1, len(ops) + 1):
            d = fresh(make); p = tanda(d, W + code, *O, env={'LD_PRELOAD': LIB, 'FP_N': n, 'FP_ERR': err, 'FP_FROM': 1}); t = {k: v[2].decode().strip() for k, v in files(tree(d)).items()}
            state = 'nothing changed' if t == {'a': 'a0', 'b': 'b0', 'c': 'c0'} else 'all changed' if t == {'a': 'a1', 'b': 'b1', 'd': 'c0'} else 'MIXED'
            u = tanda(d, None, 'undo'); t2 = {k: v[2].decode().strip() for k, v in files(tree(d)).items()}; said = ' / '.join(l for l in (p.stdout + p.stderr).splitlines() if 'let ' not in l and 'write(' not in l)
            seen.setdefault((state, p.returncode, said[:420], u.returncode, 'start' if t2 == {'a': 'a0', 'b': 'b0', 'c': 'c0'} else str(t2)), []).append(n); shutil.rmtree(d)
        for k, v in seen.items(): print(f'   {how}: {k[0]}, exit {k[1]}, says {k[2]!r} | undo later: exit {k[3]} -> {k[4]} | {len(v)} calls, first {v[0]} {ops[v[0]-1][:50]}')
