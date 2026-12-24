"""cycles.py OLD NEW PROGRAM...: least cycles of the process with --native, the two in turns, 15 runs each."""
import ctypes, subprocess, sys, os
k = ctypes.windll.kernel32
def run(exe, prog, cwd):
    p = subprocess.Popen([exe, '--native', prog], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, cwd=cwd)
    out = p.stdout.read(); p.wait()
    c = ctypes.c_ulonglong(); assert k.QueryProcessCycleTime(ctypes.c_void_p(int(p._handle)), ctypes.byref(c))
    return c.value, out
old, new = sys.argv[1:3]
for prog in sys.argv[3:]:
    a, b = [], []
    for _ in range(15):
        x, o1 = run(old, prog, os.path.dirname(old)); y, o2 = run(new, prog, os.path.dirname(old)); a.append(x); b.append(y)
        assert o1 == o2, (o1, o2)
    print(os.path.basename(prog), min(a) / 1e6, min(b) / 1e6, o1[:40], flush=True)
