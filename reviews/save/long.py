"""Growth over many turns, and what wait() costs."""
from common import *
import resource
def watch(name, code, *opt, every=2.0, last=400):
    d = fresh(lambda d: None)
    p = subprocess.Popen([TANDA, *opt, '-e', code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env={**os.environ})
    import threading; out = []; threading.Thread(target=lambda: out.extend(p.stdout), daemon=True).start()
    t0 = time.time(); rows = []
    while p.poll() is None and time.time() - t0 < last:
        try:
            st = open(f'/proc/{p.pid}/status').read(); rss = int(st.split('VmRSS:')[1].split()[0]); th = int(st.split('Threads:')[1].split()[0]); fds = len(os.listdir(f'/proc/{p.pid}/fd'))
            j = os.listdir(d + '/.tanda/undo') if os.path.isdir(d + '/.tanda/undo') else []
            tm = sum(f.startswith('.tanda-tmp') for _, _, fs in os.walk(d) for f in fs) if 'nofiles' not in name else 0
            rows.append((round(time.time() - t0, 1), rss, fds, th, len(j), tm))
        except Exception: pass
        time.sleep(every)
    done = p.poll() is not None; p.kill(); p.wait(); time.sleep(.1)
    pick = rows[:: max(1, len(rows) // 7)] + rows[-1:]
    print(f'\n### {name}: finished={done} after {time.time()-t0:.0f} s; (s, rss KB, fds, threads, journals, temps)'); [print('  ', r) for r in pick]; print('  ', ''.join(out)[-400:]); sys.stdout.flush(); shutil.rmtree(d)
which = sys.argv[1:]
N = 100_000
T = {
 'save': (f'needs write\nfor i in 1..={N} {{ write("a", f"{{i}}\\n"); save(); }} print(clock());', '--seconds', '0'),
 'saveread': (f'needs write\nwrite("log",""); for i in 1..={N} {{ let r = try {{ write("s", f"{{i}}"); if i % 3 == 0 {{ fail("x") }} save() }}; if i % 1000 == 0 {{ print(i); }} }} print(clock());', '--seconds', '0'),
 'nosave': (f'let mut n = 0; for i in 1..={N} {{ n += i; wait(0); let r = try {{ if i % 2 == 0 {{ fail("x") }} 1 }}; }} print(n); print(clock());', '--seconds', '0'),
 'nosavewrite': (f'needs write\nfor i in 1..={N} {{ write("a", f"{{i}}\\n"); }} print(clock());', '--seconds', '0'),
 'newfiles': (f'needs write\nfor i in 1..=30000 {{ write("t.txt", f"{{i}}\\n"); save(); rename("t.txt", f"d{{i % 50}}/{{i}}"); save(); remove(f"d{{i % 50}}/{{i}}"); save(); }} print(clock());', '--seconds', '0', '--all'),
 'exec': ('needs exec\nfor i in 1..=5000 { exec("true", []); } print(clock());', '--seconds', '0', '--allow-exec'),
}
for k, (code, *opt) in T.items():
    if k in which: watch(k, code, *opt)
if 'wait' in which:
    d = fresh(lambda d: None)
    for each, code in [('wait(1/60) alone', 'let a = clock(); let mut w = 0.0; for i in 0..600 { let b = clock(); wait(1.0/60.0); let c = clock() - b; if c > w { w = c; } } print(f"{(clock()-a)/600.0*1000.0} ms each, worst {w*1000.0}");'),
                       ('wait up to the next 1/60', 'let a = clock(); let mut late = 0; for i in 1..=600 { let left = a + i.float()/60.0 - clock(); if left > 0.0 { wait(left); } else { late += 1; } } print(f"{(clock()-a)} s for 600 turns, late {late}");'),
                       ('save each turn, 1/60', 'needs write\nlet a = clock(); let mut late = 0; for i in 1..=600 { write("a", f"{i}"); save(); let left = a + i.float()/60.0 - clock(); if left > 0.0 { wait(left); } else { late += 1; } } print(f"{(clock()-a)} s for 600 turns, late {late}");')]:
        for base in (d,) if 'save' not in each else (d, tempfile.mkdtemp(prefix='tanda-rvsave-', dir='/var/tmp')):
            r0 = resource.getrusage(resource.RUSAGE_CHILDREN); p = tanda(base, code, '--seconds', '0'); r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
            print(each, 'tmpfs' if base == d else 'disk', '|', p.stdout.strip()[:120], p.stderr.strip()[:200], '| cpu', round(r1.ru_utime + r1.ru_stime - r0.ru_utime - r0.ru_stime, 3), 's', flush=True)
            if base != d: shutil.rmtree(base)
    shutil.rmtree(d)
