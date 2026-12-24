"""cycles.py RUNS EXE,EXE,... PROGRAM...: least cycles in millions of each program, native, the binaries in turns"""
import ctypes, subprocess, sys, os
from ctypes import wintypes
k = ctypes.windll.kernel32
def cycles(cmd, cwd):
    p = subprocess.Popen(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    out = p.communicate()[0]
    c = ctypes.c_ulonglong(); k.QueryProcessCycleTime(wintypes.HANDLE(int(p._handle)), ctypes.byref(c))
    return c.value, out, p.returncode
n = int(sys.argv[1]); exes = sys.argv[2].split(',')
here = os.path.dirname(os.path.abspath(__file__)); data = os.path.join(here, 'data')
for prog in sys.argv[3:]:
    modes = [[e, '--native', prog] for e in exes] + [[exes[-1], prog]]
    best = [None] * len(modes); outs = [None] * len(modes)
    for _ in range(n):
        for i, m in enumerate(modes):
            c, o, r = cycles(m, data); outs[i] = (o, r)
            best[i] = c if best[i] is None else min(c, best[i])
    print(os.path.basename(prog), ' '.join(f'{b/1e6:.1f}' for b in best), '(natives..., interpreter)', 'SAME' if len(set(outs)) == 1 else 'DIFFERENT ' + repr(outs)[:300], flush=True)
