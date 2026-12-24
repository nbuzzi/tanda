"""Cut runs and the limits of undo: one save above 200 MB after a cut run, and a program that is killed at the same call 30 times."""
from common import *
from cases import case, W, O
lib()
def make(d): put(d, 'a', 'PRECIOUS'); put(d, 'dir/one', 'ONE'); put(d, 'n', '0\n'); put(d, 'mid', 'M' * 1_000_000)
def du(d): return int(subprocess.run(['du', '-sk', d], capture_output=True, text=True).stdout.split()[0])
def facts(d):
    u = d + '/.tanda/undo'; t = tree(d)
    return f'undo folder {du(u) if os.path.isdir(u) else 0} KB in {sum(x[0] == "0" for x in os.listdir(u)) if os.path.isdir(u) else 0} runs, temporary files {t.get("TEMP", 0)}, whole folder {du(d)} KB'
def trace(d, code):
    log = d + '-log'; tanda(d, code, *O, env={'LD_PRELOAD': LIB, 'FP_LOG': log}); ops = [l.split(' ', 1)[1].strip().replace(d + '/', '') for l in open(log)]; os.remove(log); return ops
def undo_all(d):
    k = 0; e = ''
    while k < 60:
        p = tanda(d, None, 'undo'); e = p.stderr.strip()[:160]
        if p.returncode: break
        k += 1
    return k, e
def texts(d): return [w for w in ('PRECIOUS', 'ONE') if any(v[0] == 'file' and w.encode() == v[2].rstrip(b'-') for v in files(tree(d)).values())]
def where(d): return subprocess.run(['grep', '-rlE', '-x', '(PRECIOUS|ONE)-*', d], capture_output=True, text=True).stdout.replace(d + '/', '').split()
@case
def large_after_cut(_):
    'rename is cut at each call that leaves the content at neither name; then one save above 200 MB; then undo'
    code = W + 'rename("a","b"); rename("dir/one","two"); save();'
    d = fresh(make); start = files(tree(d)); ops = trace(d, code); shutil.rmtree(d); seen = 0
    for n in range(1, len(ops) + 1):
        d = fresh(make); tanda(d, code, *O, env={'LD_PRELOAD': LIB, 'FP_N': n})
        if len(texts(d)) == 2: shutil.rmtree(d); continue
        seen += 1
        if seen <= 4:
            for i in range(4): open(f'{d}/big{i}', 'wb').write(b'x' * 55_000_000)
            p = tanda(d, W + 'for i in 0..4 { write(f"big{i}", "small"); } save();', *O)
            print(f'   cut at {n} {ops[n-1]} | in the folder {texts(d)} | large save: exit {p.returncode} {(p.stdout + p.stderr).strip()[:110]!r} | texts still at {where(d)}')
            u = undo_all(d); print(f'      undo {u[0]} times, then: {u[1]} | texts in the folder {texts(d)}, anywhere {where(d)}')
        shutil.rmtree(d)
    print('   calls that leave a content at neither name:', seen, 'of', len(ops))
@case
def thirty(_):
    'the same program is killed at the same call 30 times in a row, then undo until it says no'
    code = W + 'let n = read("n").trim().int(); write("n", f"{n + 1}\\n"); append("mid", "x"); write(f"new/{n}", "1"); if exists("a") { rename("a","b"); } else if exists("b") { rename("b","a"); } save(); write("n", f"{n + 100}\\n"); save();'
    d = fresh(make); start = files(tree(d)); ops = trace(d, code); shutil.rmtree(d); bad = 0; most = (0, '')
    step = int(sys.argv[2]) if len(sys.argv) > 2 else 3
    for n in range(1, len(ops) + 1, step):
        d = fresh(make); after = []
        for r in range(30): tanda(d, code, *O, env={'LD_PRELOAD': LIB, 'FP_N': n}); after.append(du(d))
        f = facts(d); there = texts(d); k, e = undo_all(d); t = files(tree(d)); back = t == start; k1 = du(d); most = max(most, (after[-1], f'{n} {ops[n-1]}'))
        if not back: bad += 1
        print(f'   {n:3} {ops[n-1][:75]} | {f} | KB after 1, 10, 30: {after[0]}, {after[9]}, {after[29]} | texts {there} | undo {k}x, {"BACK AT THE START" if back else "start NOT reached: " + str({x: (brief(t).get(x), brief(start).get(x)) for x in set(t) | set(start) if t.get(x) != start.get(x)})[:260]} | {e[:110]} | KB at the end {k1}, anywhere {where(d)}')
        shutil.rmtree(d)
    print('   not back at the start:', bad, '| most on the disk:', most)
