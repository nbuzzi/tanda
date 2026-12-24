import os, shutil, stat, subprocess, sys, tempfile, time, signal
NOEVEN = []
HERE = os.path.dirname(os.path.abspath(__file__))
TANDA = os.path.join(HERE, '..', 'target', 'release', 'tanda')
TANDA = os.path.realpath(os.environ.get('TANDA_BIN') or TANDA)
WIN = os.name == 'nt'
if WIN: TANDA = os.path.realpath(os.path.join(HERE, '..', 'target', 'debug', 'tanda.exe'))
LIB = '/dev/shm/tanda-rvsave-fault.so'
BASE = tempfile.gettempdir() if WIN else '/dev/shm'
def lib():
    if WIN: return
    subprocess.run(['gcc', '-O1', '-shared', '-fPIC', '-o', LIB, HERE + '/fault.c', '-ldl'], check=True)
SAME = os.environ.get('SAME', '')   # utime: one real time and one length for all files that a test makes; stat: each look at a file says one time
T0 = (1_700_000_000, 1_700_000_000)
if SAME == 'stat' and not WIN: os.environ.update(LD_PRELOAD=LIB, FP_TIME='fixed'); os.path.exists(LIB) or lib()
def even(root):
    'one time for all files; for what programs outside of Tanda write too'
    for d, ds, fs in os.walk(root):
        ds[:] = [x for x in ds if x != '.tanda']
        for x in fs:
            p = os.path.join(d, x)
            if x.startswith('.tanda-tmp-') or not stat.S_ISREG(os.lstat(p).st_mode): continue
            os.utime(p, T0)
def tree(root):
    out = {}
    for d, ds, fs in os.walk(root):
        ds[:] = [x for x in ds if not (d == root and x == '.tanda')]
        for x in ds + fs:
            p = os.path.join(d, x); r = os.path.relpath(p, root); s = os.lstat(p)
            if x.startswith('.tanda-tmp-'): out.setdefault('TEMP', 0); out['TEMP'] += 1; continue
            m = oct(stat.S_IMODE(s.st_mode))
            if stat.S_ISLNK(s.st_mode): out[r] = ('link', os.readlink(p))
            elif stat.S_ISDIR(s.st_mode): out[r] = ('dir', m)
            elif stat.S_ISREG(s.st_mode): out[r] = ('file', m, open(p, 'rb').read() if s.st_mode & 0o400 else '?')
            else: out[r] = ('other',)
    return out
def files(t): return {k: v for k, v in t.items() if k != 'TEMP'}
def tanda(root, code=None, *opts, env={}, wait=60):
    if SAME == 'utime' and not NOEVEN: even(root)
    cmd = [TANDA, *opts] + ([] if code is None else ['-e', code])
    p = subprocess.run(cmd, cwd=root, env={**os.environ, **{k: str(v) for k, v in env.items()}}, capture_output=True, text=True, timeout=wait)
    return p
def fresh(make):
    d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=BASE); make(d); SAME and even(d); return d
def put(d, p, text, mode=None):
    p = os.path.join(d, p); os.makedirs(os.path.dirname(p), exist_ok=True)
    open(p, 'w').write(text.ljust(8, '-') if SAME and len(text) > 2 and text.strip().isupper() and text.isalpha() else text)
    if mode is not None: os.chmod(p, mode)
    if SAME: os.utime(p, T0)
def brief(t): return {k: (v if not isinstance(v, tuple) or v[0] != 'file' else (v[1], v[2][:24])) for k, v in t.items()}
