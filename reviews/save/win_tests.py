"""Windows: exactness of wait, stops, crashes. Stops only processes that it started, by their id."""
import ctypes, os, random, shutil, signal, subprocess, sys, tempfile, time, collections
from ctypes import wintypes as w
T = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'target', 'debug', 'tanda.exe'))
O = ['--allow-exec', '--seconds', '0']
def run(d, code, *o, **k): return subprocess.run([T, *o] + (['-e', code] if code else []), cwd=d, capture_output=True, text=True, timeout=120, **k)
def get(d, n):
    try: return open(os.path.join(d, n)).read()
    except OSError as e: return type(e).__name__
root = tempfile.mkdtemp(prefix='tanda-review-')
def new(): return tempfile.mkdtemp(dir=root)
def alive(pid):
    k = ctypes.windll.kernel32; h = k.OpenProcess(0x1000, 0, pid)
    if not h: return False
    c = w.DWORD(); k.GetExitCodeProcess(h, ctypes.byref(c)); k.CloseHandle(h); return c.value == 259
try:
    if 'wait' in sys.argv:
        d = new()
        for t in ('0.001', '0.005', '1.0/60.0', '0.020', '0.1'):
            print(t, run(d, f'let a = clock(); let n = 60; for i in 0..n {{ wait({t}); }} print(f"{{(clock()-a)/60.0*1000.0}} ms each");', *O).stdout.strip())
        print(run(d, 'let a = clock(); let mut late = 0; for i in 1..=300 { let left = a + i.float()/60.0 - clock(); if left > 0.0 { wait(left); } else { late += 1; } } print(f"{clock()-a} s for 300 turns of 1/60, late {late}");', *O).stdout.strip())
    if 'stop' in sys.argv:
        child = os.path.join(root, 'child.py')
        open(child, 'w').write('import os,subprocess,sys,time\nif len(sys.argv)<2:\n p=subprocess.Popen([sys.executable,__file__,"x"])\n open("pids","w").write(f"{os.getpid()} {p.pid}")\n os.rename("pids","up")\ntime.sleep(60)\n')
        code = 'needs write, exec\nwrite("s","1\\n"); save(); write("a","1\\n"); exec("' + sys.executable.replace('\\', '/') + '", [' + repr(child.replace('\\', '/')).replace("'", '"') + ']);'
        for how in ('break', 'close', 'breaktwice', 'kill') * 3:
            d = new(); err = open(d + '/err.log', 'w')
            si = subprocess.STARTUPINFO(); si.dwFlags = 1; si.wShowWindow = 0
            flags = subprocess.CREATE_NEW_CONSOLE if how == 'close' else subprocess.CREATE_NEW_PROCESS_GROUP
            p = subprocess.Popen([T, *O, '-e', code], cwd=d, stdout=err, stderr=err, stdin=subprocess.DEVNULL, startupinfo=si, creationflags=flags)
            for _ in range(200):
                if os.path.exists(d + '/up'): break
                time.sleep(.05)
            time.sleep(.2); pids = [int(x) for x in get(d, 'up').split()]
            if how.startswith('break'):
                for _ in range(2 if how == 'breaktwice' else 1): os.kill(p.pid, signal.CTRL_BREAK_EVENT)
            elif how == 'kill': p.kill()
            else:
                helper = f'import ctypes;k=ctypes.windll.kernel32;k.FreeConsole();print(k.AttachConsole({p.pid}));h=k.GetConsoleWindow();print(h);k.FreeConsole();print(ctypes.windll.user32.PostMessageW(h,0x10,0,0))'
                print('  helper', subprocess.run([sys.executable, '-c', helper], capture_output=True, text=True, creationflags=0x08000000).stdout.split())
            try: c = p.wait(20)
            except subprocess.TimeoutExpired: c = 'HANGS'; p.kill()
            time.sleep(.5); err.close(); left = [x for x in pids if alive(x)]
            print(how, '| exit', c, '| a:', get(d, 'a').strip(), '| s:', get(d, 's').strip(), '| left running:', len(left), 'of 2 |', get(d, 'err.log').strip().replace('\n', ' / ')[:200], flush=True)
            for x in left: subprocess.run(['taskkill', '/f', '/pid', str(x)], capture_output=True)
    if 'crash' in sys.argv:
        c = collections.Counter(); end = time.time() + 150; rounds = 0
        code = 'needs write\nlet mut n = 0; loop { n += 1; let t = f"{n}\\n".repeat(20000); write("one", t); write("two", t); if n % 2 == 0 { rename("three","four"); } else { write("three", t); if n > 1 { remove("four"); } } save(); }'
        while time.time() < end:
            rounds += 1; d = new(); p = subprocess.Popen([T, *O, '-e', code], cwd=d, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
            t0 = time.time()
            while not os.path.exists(d + '/two') and p.poll() is None and time.time() - t0 < 20: time.sleep(.002)
            time.sleep(random.random() * .25)
            early = p.poll(); p.kill(); e = p.communicate()[1]
            if early is not None: c['ended by itself: ' + e.strip()[:200]] += 1
            def whole(n):
                t = get(d, n); return t if t.endswith('Error') else (t.split('\n', 1)[0] if t == (t.split('\n', 1)[0] + '\n') * 20000 else 'BROKEN')
            c['whole' if 'BROKEN' not in map(whole, ('one', 'two', 'three', 'four')) else 'broken file'] += 1
            u = run(d, None, 'undo'); s = [whole(x) for x in ('one', 'two')]
            c[f'undo {u.returncode} {"same" if s[0] == s[1] else "different"} {u.stderr.strip()[:150]}'] += 1; shutil.rmtree(d, ignore_errors=True)
        print('kills:', rounds, dict(c))
finally:
    shutil.rmtree(root, ignore_errors=True)
