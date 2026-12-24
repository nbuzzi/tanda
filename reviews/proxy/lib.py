import subprocess, sys, os, time, socket, threading, tempfile, json, struct
WIN = os.name == 'nt'
HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get('TANDA') or os.path.join(HERE, '..', 'target', 'release' if os.path.exists(os.path.join(HERE, '..', 'target', 'release', 'tanda' + ('.exe' if WIN else ''))) else 'debug', 'tanda' + ('.exe' if WIN else ''))
BIN = os.path.abspath(BIN)
DIR = tempfile.mkdtemp(prefix='tanda-net-')
def start(code, *opts, cmd=None, **kw):
    f = tempfile.NamedTemporaryFile('w', suffix='.tanda', dir=DIR, delete=False, encoding='utf-8'); f.write(code); f.close()
    return subprocess.Popen([BIN, *(cmd or []), *opts, '--root', DIR, f.name], cwd=DIR, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, **kw)
def run(code, *opts, cmd=None, timeout=100):
    t = time.time(); p = start(code, *opts, cmd=cmd)
    try: out = p.communicate(timeout=timeout)[0]
    except subprocess.TimeoutExpired: p.kill(); out = b'KILLED ' + p.communicate()[0]
    return p.returncode, out.decode('utf-8', 'replace').strip().replace(DIR, 'DIR'), time.time() - t
def show(name, code, *opts, **kw):
    c, o, t = run(code, *opts, **kw)
    print(f'## {name} [{" ".join(opts)}] exit {c} {t:.2f}s\n{o[:700]}', flush=True); return c, o, t
def free():
    s = socket.socket(); s.bind(('127.0.0.1', 0)); p = s.getsockname()[1]; s.close(); return p
def dial(port, tries=200):
    for _ in range(tries):
        try: return socket.create_connection(('127.0.0.1', port), 5)
        except OSError: time.sleep(0.02)
    raise SystemExit('no server')
if WIN:
    import ctypes, ctypes.wintypes as w
    k = ctypes.WinDLL('kernel32'); k.OpenProcess.restype = w.HANDLE; k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]; k.CloseHandle.argtypes = [w.HANDLE]
    def asked(pid, f):
        h = k.OpenProcess(0x1000, False, pid)
        try: return f(w.HANDLE(h))
        finally: k.CloseHandle(h)
    def cpu(pid):
        def f(h):
            t = [w.FILETIME() for _ in range(4)]; k.GetProcessTimes(h, *map(ctypes.byref, t)); return sum((x.dwHighDateTime << 32 | x.dwLowDateTime) for x in t[2:]) / 1e7
        return asked(pid, f)
    def rss(pid):
        def f(h):
            m = (ctypes.c_size_t * 10)(); k.K32GetProcessMemoryInfo(h, ctypes.byref(m), 80); return m[2] // (1 << 20)   # WorkingSetSize
        return asked(pid, f)
    def fds(pid):
        def f(h): n = w.DWORD(); k.GetProcessHandleCount(h, ctypes.byref(n)); return n.value
        return asked(pid, f)
    def threads(pid): return -1
    def busy():
        def t(): a = [w.FILETIME() for _ in range(3)]; k.GetSystemTimes(*map(ctypes.byref, a)); return [x.dwHighDateTime << 32 | x.dwLowDateTime for x in a]
        a = t(); time.sleep(1); b = t(); d = [y - x for x, y in zip(a, b)]; return f'{100 * (1 - d[0] / (d[1] + d[2])):.0f} % of {os.cpu_count()} processors busy'
else:
    def rss(pid): return int(open(f'/proc/{pid}/statm').read().split()[1]) * 4 // 1024
    def fds(pid): return len(os.listdir(f'/proc/{pid}/fd'))
    def threads(pid): return len(os.listdir(f'/proc/{pid}/task'))
    def cpu(pid):
        f = open(f'/proc/{pid}/stat').read().split(') ')[1].split(); return (int(f[11]) + int(f[12])) / os.sysconf('SC_CLK_TCK')
    def busy(): return f'load {os.getloadavg()} of {os.cpu_count()}'
