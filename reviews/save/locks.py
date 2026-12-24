"""The lock of a project, frozen and killed holders, undo of runs that overlap, dropped changes, and moves that are cut."""
from common import *
import collections, concurrent.futures as cf, threading
from cases import case, show, undo, W, O
only = sys.argv[1:]
def start(d, code, *o, env={}): return subprocess.Popen([TANDA, *O, *o, '-e', code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True, env={**os.environ, **{k: str(v) for k, v in env.items()}})
def state(p):
    try: return open(f'/proc/{p.pid}/stat').read().rsplit(')', 1)[1].split()[0]
    except OSError: return 'gone'
def stopped(p, t=30):
    end = time.time() + t
    while time.time() < end:
        s = state(p)
        if s in 'TZ' or s == 'gone': return s == 'T'
        time.sleep(.01)
    return False
def line(p, want):
    for l in p.stdout:
        if l.strip() == want: return
def small(d): return {k: v[2].decode() if v[0] == 'file' else v[0] for k, v in files(tree(d)).items() if k != 'go'}
def freeze(name): return {'LD_PRELOAD': LIB, 'FP_STOP': 1, 'FP_N': name}
B = W + 'let s = read("x"); write("x", s + "B"); write("y","B"); write("new","B"); rename("z","z2"); save(); print("B saved");'
def base(d): [put(d, f, '0') for f in 'xyz']
@case
def frozen(_):
    'B is frozen (SIGSTOP) at each call of its save; A takes back meanwhile without the lock; B goes on'
    AC = W + 'write("x","A1"); exec("true",[]); print("flushed"); while !exists("go") { wait(0.05); } fail("a fails")'
    def begin():
        d = fresh(base); a = start(d, AC); line(a, 'flushed'); return d, a
    d, a = begin(); log = d + '-log'; tanda(d, B, *O, env={'LD_PRELOAD': LIB, 'FP_LOG': log}); ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]; os.remove(log); a.kill(); a.wait(); shutil.rmtree(d)
    def one(n):
        for again in range(6):
            d, a = begin(); b = start(d, B, env=freeze(n)); s = stopped(b); put(d, 'go', ''); t = time.time(); ao = a.communicate(timeout=90)[0]; took = time.time() - t; mid = small(d); held = state(b) == 'T'
            if state(b) != 'gone': b.send_signal(signal.SIGCONT)
            bo = b.communicate(timeout=90)[0]; end = small(d); u = tanda(d, None, 'undo'); un = small(d); shutil.rmtree(d)
            if held or not s: break
        ok = b.returncode == 0; quiet = 'not taken back:' not in ao.replace('and not taken back:', '')
        verdict = 'TEST INVALID, not held' if not held else 'OVERWRITTEN' if ok and quiet and end.get('x') == 'A1B' else 'B stopped with R010' if not ok else 'fine, A says it'
        return n, ops[n-1][-60:], f'tries {again+1}', verdict, f'A {took:.0f} s ' + ('says taken back' if quiet else 'says not taken back'), f'B exit {b.returncode}', f'mid {mid}', f'end {end}', f'undo {u.returncode} {u.stderr.strip()[:70]} {un}'
    with cf.ThreadPoolExecutor(8) as ex: rows = list(ex.map(one, range(1, len(ops) + 1)))
    print('  ', dict(collections.Counter(r[3] for r in rows)))
    for r in rows: print('  ', ' | '.join(map(str, r)))
@case
def holder(_):
    'B is frozen in its save: how long do others wait, and what do they say'
    d = fresh(base); b = start(d, B, env=freeze(12)); print('   frozen', stopped(b))
    def timed(name, f): t = time.time(); r = f(); return f'   {name}: {time.time()-t:.1f} s, exit {r.returncode}, {(r.stdout + r.stderr).strip()[:160]!r}'
    def term():
        p = start(d, W + 'write("q","1"); save();'); time.sleep(3); p.terminate(); o = p.communicate()[0]; return subprocess.CompletedProcess([], p.returncode, o, '')
    def term_end():
        p = start(d, W + 'write("q","1");'); time.sleep(3); p.terminate(); o = p.communicate()[0]; return subprocess.CompletedProcess([], p.returncode, o, '')
    jobs = {'--seconds 5': lambda: tanda(d, W + 'write("q","1"); save();', '--seconds', '5', wait=100), 'no limit': lambda: tanda(d, W + 'write("q","1"); let r = try { save() }; print(r);  write("q2","1"); fail("end")', '--seconds', '0', wait=200), 'undo': lambda: tanda(d, None, 'undo', wait=100), 'SIGTERM after 3 s in save': term, 'SIGTERM after 3 s at the end': term_end}
    with cf.ThreadPoolExecutor(6) as ex:
        for x in [ex.submit(timed, k, f) for k, f in jobs.items()]: print(x.result())
    b.kill(); b.wait(); print(timed('after the holder is killed', lambda: tanda(d, W + 'write("q","1"); save();', *O))); print('  ', small(d)); 
    for _ in range(3): undo(d); print('  ', small(d))
    shutil.rmtree(d)
@case
def overlap(d):
    'A changes x and starts a program; B saves y meanwhile; A changes y at its end; undo'
    base(d); a = start(d, W + 'write("x","A"); exec("true",[]); print("s"); while !exists("go") { wait(0.02); } write("y", read("y") + "A");'); line(a, 's')
    show(tanda(d, W + 'write("y","B"); save();', *O)); put(d, 'go', ''); print('  ', a.communicate()[0]); print('  ', small(d)); undo(d); undo(d); print('  ', small(d))
@case
def overlap2(d):
    'the same, but A does not touch y again: undo takes back B, although A ended last'
    base(d); a = start(d, W + 'write("x","A"); exec("true",[]); print("s"); while !exists("go") { wait(0.02); } write("z","A");'); line(a, 's')
    show(tanda(d, W + 'write("y","B"); save();', *O)); put(d, 'go', ''); print('  ', a.communicate()[0]); undo(d); print('  ', small(d)); undo(d); print('  ', small(d))
def race(d, roots, files, turns=60):
    ps = [subprocess.Popen([TANDA, *O, *([f'--allow-write={d}', f'--allow-read={d}'] if 'out' in f else []), '-e', f'''needs write{', read' if 'out' in f else ''}
let mut done = 0; let mut again = 0; let mut last = ""; while done < {turns} && clock() < 60.0 {{ let r = try {{ write("{f}", f"{{read("{f}").trim().int() + 1}}\\n"); save() }}; match r {{ Ok(_) => {{ done += 1; }}, Err(e) => {{ again += 1; last = e; }} }} }}
print(f"done {{done}} again {{again}} last error: {{last}}");'''] , cwd=r, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) for r, f in zip(roots, files)]
    return [p.communicate(timeout=300)[0][:260] for p in ps]
@case
def outside(d):
    'two projects write one file in a folder outside of both, 2 x 100 additions, 5 rounds; then a project inside of the other'
    os.mkdir(d + '/a'); os.mkdir(d + '/b'); os.mkdir(d + '/a/sub')
    for _ in range(5): put(d, 'out/n', '0\n'); o = race(d, [d + '/a', d + '/b'], [d + '/out/n'] * 2); print('   outside: 2 x 60 wanted, file has', open(d + '/out/n').read().strip(), o)
    for _ in range(5): put(d, 'a/sub/n', '0\n'); o = race(d, [d + '/a', d + '/a/sub'], ['sub/n', 'n']); print('   nested: 2 x 60 wanted, file has', open(d + '/a/sub/n').read().strip(), o)
@case
def foreign(d):
    'a Python program that replaces the file the whole time, with a check of its own; 300 saves'
    put(d, 'n', '0\n'); stop = []; mine = [0]
    def other():
        while not stop:
            # a file of its own: every line that it adds must be there at the end
            s = open(d + '/log').read(); open(d + '/t', 'w').write(s + f'p{mine[0]}\n')
            if open(d + '/log').read() == s: os.rename(d + '/t', d + '/log'); mine[0] += 1
            time.sleep(.003)
    put(d, 'log', ''); t = threading.Thread(target=other); t.start()
    p = tanda(d, 'needs write\nlet mut done = 0; let mut again = 0; while done < 300 { let r = try { append("log", f"t{done}\\n"); save() }; if r == Ok(()) { done += 1; } else { again += 1; } } print(f"{again} times R010");', '--seconds', '0'); stop.append(1); t.join()
    have = set(open(d + '/log').read().split()); print('  ', p.stdout[:80], p.stderr[:200], '| lines of tanda missing', sum(f't{i}' not in have for i in range(300)), '| lines of the other missing', sum(f'p{i}' not in have for i in range(mine[0])), 'of', mine[0], '(both have a gap, so some are the fault of the other)')
@case
def starve(d):
    'A saves without a pause (20 files each); how long does B wait for one save?'
    for where in (d, tempfile.mkdtemp(prefix='tanda-rvsave-', dir='/var/tmp')):
        a = start(where, W + 'let mut n = 0; loop { n += 1; for i in 0..20 { write(f"f{i}", f"{n}"); } save(); if n == 3 { write("up",""); } }')
        while not os.path.exists(where + '/up'): time.sleep(.05)
        for _ in range(8): t = time.time(); p = tanda(where, W + 'write("mine", f"{clock()}"); save();', '--seconds', '0', wait=200); print(f'   {"disk" if where != d else "memory"}: {time.time()-t:.2f} s exit {p.returncode} {p.stderr.strip()[:100]}', flush=True)
        a.kill(); a.wait()
        if where != d: shutil.rmtree(where)
@case
def starve_big(d):
    'the same on the disk with 200 files each: does a save wait 60 s, and does taking back give up the lock after 10 s?'
    where = tempfile.mkdtemp(prefix='tanda-rvsave-', dir='/var/tmp')
    a = start(where, W + 'let mut n = 0; loop { n += 1; for i in 0..200 { write(f"f{i}", f"{n}"); } save(); if n == 2 { write("up",""); } }')
    while not os.path.exists(where + '/up'): time.sleep(.05)
    for _ in range(6): t = time.time(); p = tanda(where, W + 'write("mine", f"{clock()}"); save();', '--seconds', '0', wait=200); print(f'   save: {time.time()-t:.2f} s exit {p.returncode} {p.stderr.strip()[:100]}', flush=True)
    a.kill(); a.wait(); shutil.rmtree(where)
def drop(name, before, act, code):
    def f(d):
        for k, v in before.items(): put(d, k, v)
        p = start(d, W + code)
        for l in p.stdout:
            if l.strip() == 'now': subprocess.run(act, shell=True, cwd=d, check=True)
            else: print('    ', l.rstrip()[:230])
        p.wait(); print('  ', small(d)); undo(d); print('  ', small(d))
    f.__name__ = 'drop_' + name; f.__doc__ = f'{act}   ||   {code}'; case(f)
R = 'print(f"{r}"); '
drop('folder_gone', {'d/x': '0', 'o': '0'}, 'rm -r d', 'write("d/n","1"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'let r = try { write("d/n","2"); write("o","2"); save() }; ' + R)
drop('folder_file', {'d/x': '0', 'o': '0'}, 'rm -r d; echo f > d', 'write("d/n","1"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'let r = try { write("d/n","2"); save() }; ' + R + 'let r = try { write("o","2"); save() }; ' + R)
drop('folder_link', {'d/x': '0', 'e/x': '9', 'o': '0'}, 'rm -r d; ln -s e d', 'write("d/x","1"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'let r = try { write("d/x","2"); write("o","2"); save() }; ' + R)
drop('remove_all_new', {'d/x': '0', 'o': '0'}, 'echo user > d/new', 'remove_all("d"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'print(exists("d/x")); let r = try { remove_all("d"); write("o","2"); save() }; ' + R)
drop('move_from', {'a': '0', 'o': '0'}, 'echo user > a', 'rename("a","b"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'let r = try { rename("a","b"); save() }; ' + R)
drop('move_to', {'a': '0', 'o': '0'}, 'echo user > b', 'rename("a","b"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'let r = try { rename("a","b"); save() }; ' + R + 'let r = try { rename("a","c"); save() }; ' + R)
drop('copy_from', {'a': '0', 'o': '0'}, 'echo user > a', 'copy("a","b"); write("o","1"); print("now"); wait(0.4); let r = try { read("a") }; ' + R + 'let r = try { save() }; ' + R + 'let r = try { copy("a","b"); save() }; ' + R)
drop('both_make', {'o': '0'}, 'mkdir d; echo user > d/u', 'write("d/n","1"); write("o","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'let r = try { write("d/n","2"); save() }; ' + R)
drop('outer', {'s': '0', 'o': '0'}, 'echo user > s', 'let q = try { write("o","1"); let r = try { write("s","1"); print("now"); wait(0.4); save() }; ' + R + 'print(read("o")); write("o","3"); let k = try { write("s","3"); fail("in") }; print(read("s")); write("s","4"); fail("out") }; print(f"{q}"); print(read("o") + read("s")); write("s", read("s") + "5"); let r = try { save() }; ' + R)
drop('after_exec', {'s': '0', 'o': '0'}, 'echo user > s', 'write("o","1"); exec("true",[]); write("s","1"); print("now"); wait(0.4); let r = try { save() }; ' + R + 'print(read("o")); let r = try { write("s", read("s") + "2"); save() }; ' + R)
drop('exec_finds', {'s': '0'}, 'echo user > s', 'print(read("s")); let r = try { write("s","1"); print("now"); wait(0.4); exec("true",[]) }; ' + R + 'for i in 2..=4 { let r = try { write("s", read("s") + f"{i}"); exec("true",[]) }; ' + R + '}')
drop('exec_outside', {'s': '0'}, 'echo user > s', 'write("s","1"); print("now"); wait(0.4); for i in 1..=3 { let r = try { exec("true",[]) }; ' + R + ' }')
drop('stale', {'n': '5'}, 'echo 100 > n', 'let old = read("n").trim().int(); let r = try { write("n", f"{old+1}"); save() }; ' + R + 'print("now"); wait(0.4); let r = try { write("n", f"{old+2}"); save() }; ' + R + 'let r = try { write("n", f"{old+2}"); save() }; ' + R)
@case
def move_cut(_):
    'a save that only moves (and one that renames a folder) is killed at each call; where is the content? then 20 more saves of a restarted service'
    for name, code in (('file', 'rename("a","b"); save();'), ('folder', 'rename("dir","dir2"); save();'), ('no save, end of run', 'rename("a","b");'), ('link becomes file', 'remove("l"); write("l","new"); save();')):
        def make(d): put(d, 'a', 'PRECIOUS'); put(d, 'dir/one', 'ONE'); put(d, 'dir/two', 'TWO'); os.symlink('a', d + '/l')
        d = fresh(make); log = d + '-log'; tanda(d, W + code, *O, env={'LD_PRELOAD': LIB, 'FP_LOG': log}); ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]; os.remove(log); shutil.rmtree(d); gone = []
        for n in range(1, len(ops) + 1):
            d = fresh(make); tanda(d, W + code, *O, env={'LD_PRELOAD': LIB, 'FP_N': n}); s = files(tree(d)); text = [v[2].rstrip(b'-') for v in s.values() if v[0] == 'file']
            lost = [w for w in (b'PRECIOUS', b'ONE', b'TWO') if w not in text] + (['link'] if 'l' not in s else [])
            if lost:
                show(p := tanda(d, W + 'for i in 1..=20 { write("other", f"{i}"); save(); }', *O)) if not gone else tanda(d, W + 'for i in 1..=20 { write("other", f"{i}"); save(); }', *O)
                while tanda(d, None, 'undo').returncode == 0: pass
                left = subprocess.run(['grep', '-rl', '-e', 'PRECIOUS', '-e', 'ONE', '-e', 'TWO', d], capture_output=True, text=True).stdout.replace(d + '/', '').split()
                gone.append((n, ops[n-1], 'missing in the folder:', lost, 'after 20 saves and all undo, files with the texts:', left, 'l' in files(tree(d))))
            shutil.rmtree(d)
        print('  ', name, len(ops), 'calls;', len(gone), 'of them leave something missing'); [print('     ', g) for g in gone[:6]]
