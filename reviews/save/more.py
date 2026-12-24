"""Portable: a second writer from Python, a clock that went back, a file that is held open, growth over many turns."""
from common import *
import threading
from cases import case, show, undo, W, O
def talk(d, code, act, *o):
    p = subprocess.Popen([TANDA, *O, '-e', code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    out = []
    for l in p.stdout:
        out.append(l.rstrip())
        if l.strip() == 'now': act()
    p.wait(); print('  ', out); return p
@case
def stuck2(d):
    'someone else changes the file once; the program has the change before the try, and only save() inside'
    put(d, 'state', '0\n')
    talk(d, W + 'for i in 1..=6 { write("state", f"{i}\\n"); write("other", f"{i}\\n"); if i == 2 { print("now"); wait(0.7); } match try { save() } { Ok(_) => print(f"{i} saved"), Err(e) => print(f"{i} {e}") } }', lambda: put(d, 'state', 'user\n')); print('  ', brief(tree(d)))
@case
def clock2(d):
    'the clock was put back an hour between two runs (the first run gets the number it would have had)'
    show(tanda(d, W + 'write("a","1\\n"); save();', *O)); u = d + '/.tanda/undo/'
    r = [x for x in os.listdir(u) if x[0] == '0'][0]; n, pid = r.split('-'); os.rename(u + r, u + f'{int(n) + 3600 * 10**9:020d}-{pid}')
    show(tanda(d, W + 'write("b","1\\n"); save();', *O)); undo(d); print('  ', brief(tree(d)))
@case
def clock3(d):
    'the same with 20 runs before'
    for i in range(20): tanda(d, W + f'write("a","{i}\\n"); save();', *O)
    u = d + '/.tanda/undo/'
    for r in os.listdir(u):
        if r[0] == '0': n, pid = r.split('-'); os.rename(u + r, u + f'{int(n) + 3600 * 10**9:020d}-{pid}')
    put(d, 'precious', 'old\n'); show(tanda(d, W + 'write("precious","new\\n"); save();', *O)); undo(d); print('  ', brief(tree(d)))
@case
def held_open(d):
    'another program has one of two files open without sharing during a save'
    if not WIN: return
    put(d, 'one', '0\n'); put(d, 'two', '0\n'); import ctypes; k = ctypes.windll.kernel32; k.CreateFileW.restype = ctypes.c_void_p; h = []
    def act(): h.append(k.CreateFileW(d + '\\two', 0x80000000, 3, None, 3, 0, None)); threading.Timer(1.5, lambda: k.CloseHandle(ctypes.c_void_p(h[0]))).start()
    talk(d, W + 'write("one","1\\n"); write("two","1\\n"); print("now"); wait(0.5); let r = try { save() }; print(f"{r}"); print(exec("cmd",["/c","type one two"]).out); wait(1.5); let r = try { save() }; print(f"{r}");', act); print('  ', brief(tree(d)))
@case
def grow(d):
    'turns with save(), and without'
    import ctypes
    from ctypes import wintypes as w
    class M(ctypes.Structure): _fields_ = [('cb', w.DWORD), ('f', w.DWORD)] + [(x, ctypes.c_size_t) for x in 'a ws c d e g pf h'.split()]
    for name, code in (('save', W + 'let mut i = 0; loop { i += 1; write("a", f"{i}\\n"); let r = try { write("b", f"{i}\\n"); if i % 3 == 0 { fail("x") } }; save(); }'), ('wait(1/60)', 'let mut n = 0; loop { n += 1; let r = try { if n % 2 == 0 { fail("x") } }; wait(1.0/60.0); }')):
        p = subprocess.Popen([TANDA, *O, '-e', code], cwd=d, stdout=subprocess.DEVNULL); t0 = time.time()
        for _ in range(8):
            time.sleep(10); h = int(p._handle); m = M(cb=ctypes.sizeof(M)); c = w.DWORD(); ctypes.windll.psapi.GetProcessMemoryInfo(w.HANDLE(h), ctypes.byref(m), m.cb); ctypes.windll.kernel32.GetProcessHandleCount(w.HANDLE(h), ctypes.byref(c))
            x = [w.FILETIME() for _ in range(4)]; ctypes.windll.kernel32.GetProcessTimes(w.HANDLE(h), *map(ctypes.byref, x)); cpu = sum(((f.dwHighDateTime << 32) + f.dwLowDateTime) / 1e7 for f in x[2:])
            j = len(os.listdir(d + '/.tanda/undo')) if os.path.isdir(d + '/.tanda') else 0
            print('  ', name, round(time.time() - t0), 's, private KB', m.pf // 1024, 'handles', c.value, 'cpu', round(cpu, 2), 's, journals', j, 'temps', sum(x.startswith('.tanda-tmp') for x in os.listdir(d)), 'turn', open(d + '/a').read().strip() if name == 'save' else '', flush=True)
        p.kill(); p.wait()
