"""Interrupts a program with several save() at every call that changes the disk, and undo as well."""
from common import *
def make(d):
    put(d, 'a.txt', 'a0\n'); put(d, 'b.txt', 'b0\n'); put(d, 'd/x', 'x0\n'); put(d, 'd/y', 'y0\n')
    put(d, 'big', 'B' * 1_500_000); put(d, 'run.sh', 'echo 0\n', 0o755); put(d, 'secret', 's0\n', 0o600)
    put(d, 'f', 'f0\n'); put(d, 'g/in', 'g0\n'); os.symlink('a.txt', d + '/l'); put(d, 'l2', 'l0\n')
PARTS = [
 'write("a.txt","a1\\n"); write("n/m/new","n1\\n"); remove("d/x"); rename("b.txt","c.txt"); remove("f"); write("f/in","f1\\n"); remove_all("g"); write("g","g1\\n"); write("run.sh","echo 1\\n"); write("secret","s1\\n"); remove("l");',
 'edit("a.txt","a1","a2"); append("big","2"); rename("c.txt","e/b2"); remove_all("n"); write("d/x","x2\\n"); write("l","l2\\n"); copy("run.sh","copy.sh");',
 'write("a.txt","a3\\n"); exec("true",[]); write("a.txt","a4\\n"); remove("d/y"); exec("true",[]); write("d/z","z3\\n"); remove_all("f"); write("secret","s3\\n");',
]
HEAD = 'needs write, exec\n'
def code(k): return HEAD + ''.join(p + '\nsave();\n' for p in PARTS[:k])
OPT = ['--allow-exec', '--seconds', '0']
def states():
    out = []
    for k in range(len(PARTS) + 1):
        d = fresh(make)
        if k:
            p = tanda(d, code(k), *OPT); assert p.returncode == 0, p.stderr
        out.append(tree(d)); shutil.rmtree(d)
    return out
bad = {}
def fault(kind, n, op, what):
    bad.setdefault((kind, what), []).append((n, op))
def which(S, t): return [i for i, s in enumerate(S) if files(t) == s]
def mixed(S, t):
    return [k for k in range(len(S) - 1) if all(files(t).get(p) in (S[k].get(p), S[k + 1].get(p)) for p in set(files(t)) | set(S[k]) | set(S[k + 1]))]
def undo_all(S, d, kind, n, op, start=None):
    last = start
    for i in range(6):
        p = tanda(d, None, 'undo')
        t = tree(d); w = which(S, t)
        if p.returncode:
            if 'no run' in p.stderr:
                if w != [0]: fault(kind, n, op, f'undo ends at {w}')
                return
            fault(kind, n, op, 'undo refuses: ' + p.stderr.strip()[:150]); return
        if not w: fault(kind, n, op, 'undo leaves no whole state: ' + str({k: (brief(files(t)).get(k), brief(S[0]).get(k)) for k in set(files(t)) | set(S[0]) if files(t).get(k) != S[0].get(k)})[:300]); return
        if last is not None and w[0] > last: fault(kind, n, op, f'undo goes up {last}->{w}')
        last = w[0]
def main():
    lib(); S = states(); full = code(len(PARTS)); runs = 0
    log = '/dev/shm/tanda-rvsave-log'
    def ops(cmd, d):
        if os.path.exists(log): os.remove(log)
        p = cmd({'LD_PRELOAD': LIB, 'FP_LOG': log}); return p, [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]
    d = fresh(make); p, trace = ops(lambda e: tanda(d, full, *OPT, env=e), d); assert which(S, tree(d)) == [len(PARTS)], p.stderr
    undo_all(S, d, 'plain', 0, '-', len(PARTS)); shutil.rmtree(d)
    print('calls that change the disk in the run:', len(trace))
    if '-v' in sys.argv: print('\n'.join(f'{i+1} {t}' for i, t in enumerate(trace)))
    for n in range(1, len(trace) + 1):
        d = fresh(make); tanda(d, full, *OPT, env={'LD_PRELOAD': LIB, 'FP_N': n}); t = tree(d); runs += 1
        if not mixed(S, t): fault('kill', n, trace[n-1], 'a file is neither old nor new')
        undo_all(S, d, 'kill', n, trace[n-1]); shutil.rmtree(d)
    for name, env in [('EIO once', {'FP_ERR': 5}), ('ENOSPC from there on', {'FP_ERR': 28, 'FP_FROM': 1}), ('EROFS from there on', {'FP_ERR': 30, 'FP_FROM': 1}), ('EACCES once', {'FP_ERR': 13})]:
        for n in range(1, len(trace) + 1):
            d = fresh(make); p = tanda(d, full, *OPT, env={'LD_PRELOAD': LIB, 'FP_N': n, **env}); t = tree(d); w = which(S, t); runs += 1
            if p.returncode not in (0, 1): fault(name, n, trace[n-1], f'exit {p.returncode} {p.stderr[:100]}')
            if p.returncode == 0 and w != [len(PARTS)]: fault(name, n, trace[n-1], f'said well, but the files are {w}')
            if p.returncode == 1 and not w:
                fault(name, n, trace[n-1], ('said it: ' if 'not possible to take back' in p.stderr or 'not taken back:' in p.stderr.replace('and not taken back:', '') else 'SILENT: ') + 'files are mixed')
                if not mixed(S, t): fault(name, n, trace[n-1], 'a file is neither old nor new')
            if 'TEMP' in t and 'FP_FROM' not in env: fault(name, n, trace[n-1], 'temporary file stays')
            undo_all(S, d, name + ', then undo', n, trace[n-1]); shutil.rmtree(d)
    # undo itself
    for steps in range(len(PARTS)):
        def ready():
            d = fresh(make); tanda(d, full, *OPT)
            for _ in range(steps): tanda(d, None, 'undo')
            return d
        d = ready(); p, tr = ops(lambda e: tanda(d, None, 'undo', env=e), d); shutil.rmtree(d)
        for name, env in [('kill', {}), ('EIO once', {'FP_ERR': 5}), ('ENOSPC on', {'FP_ERR': 28, 'FP_FROM': 1})]:
            for n in range(1, len(tr) + 1):
                d = ready(); tanda(d, None, 'undo', env={'LD_PRELOAD': LIB, 'FP_N': n, **env}); runs += 1
                if not mixed(S, tree(d)): fault('undo ' + name, n, tr[n-1], 'a file is neither old nor new')
                undo_all(S, d, f'undo of save {len(PARTS)-steps}, {name}, then undo', n, tr[n-1]); shutil.rmtree(d)
    print('runs:', runs)
    for (kind, what), at in bad.items(): print(f'\n[{kind}] {what}\n   {len(at)} times, first: {at[:4]}')
if __name__ == "__main__": main()
