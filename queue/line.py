"""The line of Tanda before the shared queue: at most two builds of Tanda are in the shared queue at the same time (one may be running).
While the file AFTER exists, nothing new of Tanda goes into the shared queue."""
import ctypes, os, time
ROOT = os.path.dirname(os.path.abspath(__file__)); LINE = os.path.join(ROOT, 'line'); AFTER = os.path.join(ROOT, 'AFTER')
def alive(pid, since):          # never os.kill here: on Windows it ends the process
    k = ctypes.windll.kernel32; k.OpenProcess.restype = ctypes.c_void_p; h = k.OpenProcess(0x1000, False, pid)
    if not h: return False
    h = ctypes.c_void_p(h); code = ctypes.c_ulong(); k.GetExitCodeProcess(h, ctypes.byref(code))
    t = [ctypes.c_ulonglong() for _ in range(4)]; known = k.GetProcessTimes(h, *map(ctypes.byref, t)); k.CloseHandle(h)
    return code.value == 259 and not (known and t[0].value / 1e7 - 11644473600 > since + 5)
def ahead(mine):                # living builds of Tanda that came before
    n = 0
    for name in sorted(os.listdir(LINE)):
        if name == mine: break
        f = os.path.join(LINE, name)
        try:
            if alive(int(name.split('-')[1]), os.path.getmtime(f)): n += 1
            else: os.remove(f)
        except (OSError, ValueError, IndexError): pass
    return n
def enter():
    os.makedirs(LINE, exist_ok=True); mine = '%020d-%d' % (time.time_ns(), os.getpid()); open(os.path.join(LINE, mine), 'w').close()
    while os.path.exists(AFTER) or ahead(mine) >= 2: time.sleep(5)
    return os.path.join(LINE, mine)
