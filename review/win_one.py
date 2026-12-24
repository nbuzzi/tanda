"""For a computer with Windows. Command, below 10 minutes:  python review/win_one.py PATH\\TO\\tanda.exe > win.txt 2>&1
Works only in a temporary folder of its own (on the disk of TEMP, best NTFS) and stops only processes that it started, by their id."""
import collections, ctypes, os, random, shutil, signal, subprocess, sys, tempfile, threading, time
from ctypes import wintypes as w
T = os.path.realpath(sys.argv[1]); only = sys.argv[2:]
O = ['--allow-exec', '--seconds', '0']; W = 'needs write, exec\n'; T0 = (1_700_000_000, 1_700_000_000)
k = ctypes.windll.kernel32; k.OpenProcess.restype = ctypes.c_void_p; k.CreateFileW.restype = ctypes.c_void_p
root = tempfile.mkdtemp(prefix='tanda-review-')
def new(): return tempfile.mkdtemp(dir=root)
def run(d, code, *o): return subprocess.run([T, *(o or O)] + (['-e', code] if code else []), cwd=d, capture_output=True, text=True, timeout=120)
def text(p):
    try: return open(p, newline='').read()
    except OSError as e: return type(e).__name__
def put(p, s, same=False):
    os.makedirs(os.path.dirname(p), exist_ok=True); open(p, 'w', newline='').write(s)
    if same: os.utime(p, T0)
def one(p): return (p.stdout + p.stderr).strip().replace('\n', ' / ')[:260]
def files(d, inner=False):
    out = {}
    for r, ds, fs in os.walk(d):
        if not inner: ds[:] = [x for x in ds if x != '.tanda']
        for f in fs:
            if inner or not f.startswith('.tanda-tmp'): out[os.path.relpath(os.path.join(r, f), d)] = text(os.path.join(r, f))
    return out
def alive(pid):
    h = k.OpenProcess(0x1000, 0, pid)
    if not h: return False
    c = w.DWORD(); k.GetExitCodeProcess(ctypes.c_void_p(h), ctypes.byref(c)); k.CloseHandle(ctypes.c_void_p(h)); return c.value == 259
def stops():
    'Ctrl+Break once, twice at once, twice 1.5 s apart, closing the console, kill: does anything that was started stay?'
    child = os.path.join(root, 'child.py')
    put(child, 'import os,subprocess,sys,time,signal\nsignal.signal(signal.SIGBREAK, signal.SIG_IGN)\nif len(sys.argv)<2:\n p=subprocess.Popen([sys.executable,__file__,"x"])\n open("pids","w").write(f"{os.getpid()} {p.pid}")\n os.rename("pids","up")\ntime.sleep(60)\n')
    q = lambda s: '"' + s.replace('\\', '/') + '"'
    code = W + f'write("s","1\\n"); save(); write("a","1\\n"); exec({q(sys.executable)}, [{q(child)}]);'
    for how in ('break', 'twice at once', 'twice 1.5 s', 'close', 'kill') * 3:
        d = new(); err = open(d + '/err.log', 'w'); si = subprocess.STARTUPINFO(); si.dwFlags = 1; si.wShowWindow = 0
        p = subprocess.Popen([T, *O, '-e', code], cwd=d, stdout=err, stderr=err, stdin=subprocess.DEVNULL, startupinfo=si, creationflags=subprocess.CREATE_NEW_CONSOLE if how == 'close' else subprocess.CREATE_NEW_PROCESS_GROUP)
        t = time.time()
        while not os.path.exists(d + '/up') and time.time() - t < 20 and p.poll() is None: time.sleep(.05)
        if not os.path.exists(d + '/up'): print('  ', how, 'the child did not start:', text(d + '/err.log')[:200]); p.kill(); p.wait(); err.close(); continue
        time.sleep(.2); pids = [int(x) for x in text(d + '/up').split()]
        if how == 'kill': p.kill()
        elif how == 'close': subprocess.run([sys.executable, '-c', f'import ctypes;k=ctypes.windll.kernel32;k.FreeConsole();k.AttachConsole({p.pid});h=k.GetConsoleWindow();k.FreeConsole();ctypes.windll.user32.PostMessageW(h,0x10,0,0)'], creationflags=0x08000000)
        else:
            os.kill(p.pid, signal.CTRL_BREAK_EVENT)
            if how != 'break':
                time.sleep(1.5 if '1.5' in how else 0)
                if p.poll() is None: os.kill(p.pid, signal.CTRL_BREAK_EVENT)
        try: c = p.wait(20)
        except subprocess.TimeoutExpired: c = 'HANGS'; p.kill()
        time.sleep(.7); err.close(); left = [x for x in pids if alive(x)]
        print(f'   {how}: exit {c}, a: {text(d + "/a").strip()}, s: {text(d + "/s").strip()}, left running {len(left)} of 2 | {text(d + "/err.log").strip()[:160]!r}', flush=True)
        for x in left: subprocess.run(['taskkill', '/f', '/pid', str(x)], capture_output=True)
        run(d, None, 'undo')
def left():
    'a program that ends by itself leaves another one running: it has to go on'
    d = new(); child = os.path.join(root, 'leave.py'); put(child, 'import subprocess,sys,time\nif len(sys.argv)<2:\n p=subprocess.Popen([sys.executable,__file__,"x"],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)\n print(p.pid)\nelse: time.sleep(20)\n')
    q = lambda s: '"' + s.replace('\\', '/') + '"'; p = run(d, W + f'print(exec({q(sys.executable)}, [{q(child)}]).out);'); pid = int(p.stdout.split()[0]); time.sleep(.5); print('   still runs:', alive(pid)); alive(pid) and subprocess.run(['taskkill', '/f', '/pid', str(pid)], capture_output=True)
def kills():
    'killed at any time in a loop of saves that swap files of one length and one time, 3 names in a circle, a folder, a change of case; then one more run, then undo'
    names = ['a', 'b', 'c']; n = 40
    # Each turn is one save. The contents only move, so each of them has to be somewhere after any kill, outside of .tanda.
    codes = {'swap': 'for i in 0..40 { rename(f"a{i}","t"); rename(f"b{i}",f"a{i}"); rename("t",f"b{i}"); }', 'circle': 'for i in 0..40 { rename(f"a{i}","t"); rename(f"b{i}",f"a{i}"); rename(f"c{i}",f"b{i}"); rename("t",f"c{i}"); }',
             'move': 'if exists("a0") { for i in 0..40 { rename(f"a{i}",f"m{i}"); } } else { for i in 0..40 { rename(f"m{i}",f"a{i}"); } }', 'folder': 'if exists("d") { rename("d","e"); } else { rename("e","d"); }',
             'case': 'for i in 0..40 { if up { rename(f"A{i}",f"a{i}"); } else { rename(f"a{i}",f"A{i}"); } } up = !up;'}
    for name, code in codes.items():
        c = collections.Counter(); end = time.time() + 45
        while time.time() < end:
            d = new(); all = set()
            for x in names:
                for i in range(n): s = f'{x}{i:07d}'; put(f'{d}/{x}{i}', s, True); all.add(s)
            for i in range(n): s = f'd{i:07d}'; put(f'{d}/d/{i}', s, True); all.add(s)
            p = subprocess.Popen([T, *O, '-e', W + 'let mut up = false; write("up",""); save(); loop { ' + code + ' save(); }'], cwd=d, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True); t = time.time()
            while not os.path.exists(d + '/up') and p.poll() is None and time.time() - t < 20: time.sleep(.002)
            time.sleep(random.random() * .6); early = p.poll(); p.kill(); e = p.communicate()[1]
            if early is not None: c['ended by itself: ' + e.strip()[:160]] += 1
            have = set(files(d).values()); miss = all - have; c['after the kill: all in the folder' if not miss else 'after the kill: some at no name in the folder'] += 1
            o = run(d, W + 'write("other","1"); save();'); deep = set(files(d, True).values()); c['after one more run: all somewhere' if all <= deep else 'LOST'] += 1
            if 'cut in the middle' in o.stdout + o.stderr: c['note about a cut run'] += 1
            u = [run(d, None, 'undo') for _ in range(2)]; have = set(files(d).values()); c['after two undo: all in the folder' if all <= have else 'after two undo: SOME MISSING IN THE FOLDER'] += 1
            for x in u:
                if x.returncode: c['undo: ' + ' '.join(y for y in one(x).split() if 'undo/' not in y)[:110]] += 1
            shutil.rmtree(d, ignore_errors=True)
        print('  ', name, dict(c), flush=True)
def undo_kills():
    'undo is killed at any time, then one more run, then undo until it says no: the start?'
    c = collections.Counter(); end = time.time() + 60
    while time.time() < end:
        d = new()
        for x in 'abc':
            for i in range(60): put(f'{d}/{x}{i}', f'{x}{i:07d}', True)
        start = files(d); r = run(d, W + 'for i in 0..60 { rename(f"a{i}","t"); rename(f"b{i}",f"a{i}"); rename("t",f"b{i}"); write(f"c{i}","new"); } save();')
        if r.returncode: print('  ', one(r)); break
        p = subprocess.Popen([T, 'undo'], cwd=d, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(random.random() * .15); p.kill(); p.wait(); s = files(d); run(d, W + 'write("other","1"); save();')
        for _ in range(4):
            u = run(d, None, 'undo')
            if u.returncode: break
        s2 = files(d); c[('killed in the middle' if s != start and any(s.get(f'a{i}') == start[f'a{i}'] for i in range(60)) else 'before or after') + (' -> start' if s2 == start else ' -> NOT START: ' + one(u)[:120])] += 1; shutil.rmtree(d, ignore_errors=True)
    print('  ', dict(c))
def identity():
    'somebody else makes the file again, writes in place and sets the time back, or replaces it, before the save and before undo'
    def again(p): os.remove(p); put(p, 'XXXXXXXX', True)
    def inplace(p): f = open(p, 'r+'); f.write('XXXXXXXX'); f.close(); os.utime(p, T0)
    def replaced(p): put(p + '~', 'XXXXXXXX', True); os.replace(p + '~', p)
    for act in (again, inplace, replaced):
        for name, code in (('remove', 'remove("a");'), ('move', 'rename("a","n");'), ('onto', 'remove("a"); rename("b","a");'), ('write without reading', 'write("a","new-text");'), ('copy', 'copy("a","n");')):
            d = new(); put(d + '/a', 'AAAAAAAA', True); put(d + '/b', 'BBBBBBBB', True)
            p = subprocess.Popen([T, *O, '-e', W + code + ' print("now"); wait(0.5); save();'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True); p.stdout.readline(); i = os.stat(d + '/a').st_ino; act(d + '/a'); j = os.stat(d + '/a').st_ino; o = p.communicate()[0]
            u = run(d, None, 'undo'); print(f'   before the save, {act.__name__}, same index {i == j}, {name}: ' + ('refused' if p.returncode else f'SAVED; after undo ({u.returncode}) X in the folder: {"XXXXXXXX" in files(d).values()}'))
            d = new(); put(d + '/a', 'AAAAAAAA', True); put(d + '/b', 'BBBBBBBB', True); run(d, W + code + ' save();'); t = d + ('/n' if name in ('move', 'copy') else '/a')
            if os.path.exists(t): os.utime(t, T0); act(t); u = run(d, None, 'undo'); print(f'   before undo, {act.__name__}, {name}: exit {u.returncode}, X still there: {"XXXXXXXX" in files(d).values()}')
def held():
    'one of two files is open without sharing during a save, and again during undo'
    d = new(); put(d + '/one', '0'); put(d + '/two', '0'); p = subprocess.Popen([T, *O, '-e', W + 'write("one","1"); write("two","1"); print("now"); wait(0.5); let r = try { save() }; print(f"{r}"); wait(1.5); let r = try { save() }; print(f"{r}");'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    p.stdout.readline(); h = k.CreateFileW(d + '\\two', 0x80000000, 0, None, 3, 0, None); threading.Timer(1.5, lambda: k.CloseHandle(ctypes.c_void_p(h))).start(); print('  ', p.communicate()[0].splitlines(), files(d))
    run(d, W + 'write("one","2"); write("two","2"); save();'); h = k.CreateFileW(d + '\\two', 0x80000000, 0, None, 3, 0, None); u = run(d, None, 'undo'); print('   undo while it is open:', u.returncode, one(u), files(d)); k.CloseHandle(ctypes.c_void_p(h)); u = run(d, None, 'undo'); print('   undo after that:', u.returncode, one(u), files(d))
try:
    print(sys.getwindowsversion(), run(root, None, '--version').stdout.strip())
    for f in (stops, left, identity, held, kills, undo_kills):
        if only and f.__name__ not in only: continue
        print(f'\n### {f.__name__}: {f.__doc__}', flush=True)
        try: f()
        except Exception as e: print('EXCEPTION', repr(e)[:300])
finally:
    shutil.rmtree(root, ignore_errors=True)
