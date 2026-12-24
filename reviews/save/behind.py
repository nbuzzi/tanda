"""What undo does after it refused a run that wrote over an edit (rule of 82498c8). behind.py [REPEATS]
   1 lost: the only copy of the edit goes without a word   2 stuck: an older run is never reached   3 behind: an older run goes back although the refused one changed
   the same path later   4 silent: undo is cut at a random moment, or its output is closed, and the next one goes on without a refusal"""
import keeps, random
from keeps import *
EDIT = 'MY EDIT IS LONGER'
def run(d, code, acts=(), kill=False):
    for f in os.listdir(d):
        if re.match(r'(go|at)\d', f): os.remove(d + '/' + f)
    p = subprocess.Popen([TANDA, *FLAGS, '-e', HEAD + code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        for n, act in enumerate(acts):
            end = time.time() + 30
            while not os.path.exists(f'{d}/at{n}'):
                if p.poll() is not None or time.time() > end:
                    said = ''.join(p.communicate()); started(said, code); keeps.REFUSED.setdefault('NO PAUSE ' + clean(said)[:200], code[:160]); return 'NO PAUSE', clean(said)[:300]
                time.sleep(.005)
            time.sleep(.1)
            if kill and n == len(acts) - 1: p.kill(); p.communicate(); return -9, ''
            act(d); put(d, f'go{n}', '')
        o, e = p.communicate(timeout=60); started(o + e, code); return p.returncode, clean((o + e).strip())[:250]
    finally:
        if p.poll() is None: p.kill(); p.communicate()
def undo(d):
    q = subprocess.run([TANDA, 'undo'], cwd=d, capture_output=True, text=True, timeout=60); return q.returncode, clean((q.stdout + q.stderr).strip())[:520]
def copies(d): return [clean(x.replace(d + '/', '')) for x in subprocess.run(['grep', '-rlI', '--exclude=journal*', EDIT, d], capture_output=True, text=True).stdout.split()]
def edit(f): return lambda d: put(d, f, EDIT)
none = lambda d: None
plain = lambda d: {k: v for k, v in snap(d).items() if '.tanda' not in k}
def show(name, d, said, extra=''):
    print(f'   {name}: {extra}'); [print('      ', s) for s in said]; print('       end', plain(d), 'copies of the edit:', copies(d))
def lost():
    print('### 1 lost')
    for old in ('PRECIOUS', None):
        for how in ('killed', 'ended'):
            for after in ('a run', 'undo', 'undo, then a run', 'undo, then undo'):
                d = fresh(lambda d: old and put(d, 'p', old)); W = 'write("p","A wrote"); ' + START + pause(0) + START + 'write("p","C wrote"); ' + START + pause(1)
                r = run(d, W, [edit('p'), none], kill=how == 'killed'); before = copies(d); said = [r]
                if 'undo,' in after: said.append(undo(d))
                put(d, 'p', old) if old else remove(d)
                said.append(run(d, 'write("z","1")') if after.endswith('run') else undo(d))
                show(f'{how}; the first state is put back by hand; {after}; p was {old!r}', d, said, 'NO COPY BEFORE, a mistake of this test' if not before else 'kept' if copies(d) else 'LOST'); shutil.rmtree(d)
def stuck():
    print('### 2 stuck')
    shapes_ = {'a program made a folder of p': ('write("p","A"); ' + sh('rm p; mkdir p; echo x > p/in'), none), 'the folder of p may not be written': ('write("s/p","A"); ' + START, lambda d: os.chmod(d + '/s', 0o555)),
      's was removed and is a file now': ('remove_all("s"); ' + START, lambda d: put(d, 's', 'MINE'))}
    for name, (code, then) in shapes_.items():
        for kill in (False, True):
            d = fresh(lambda d: (put(d, 'p', 'PRECIOUS'), put(d, 's/p', 'PRECIOUS'))); run(d, 'write("older","1")'); r = run(d, code + pause(0), [none], kill=kill); then(d); said = [undo(d) for _ in range(6)]
            show(f'{name}; {"killed" if kill else "ended"} {r}', d, said, 'the older run was reached' if not os.path.exists(d + '/older') else 'THE OLDER RUN WAS NEVER REACHED in 6 times undo'); os.path.isdir(d + '/s') and os.chmod(d + '/s', 0o755); shutil.rmtree(d)
def behind():
    print('### 3 behind'); mid = START + pause(0) + START
    cases = {'same text': ('write("p","1")', 'write("p","A"); ' + mid + 'write("p","1");', 'p'), 'other text': ('write("p","1")', 'write("p","A"); ' + mid + 'write("p","2");', 'p'), 'gone in both': ('remove("p")', 'write("p","A"); ' + mid + 'remove("p");', 'p'),
      'older made the folder': ('write("n/y","1")', 'write("n/x","A"); ' + mid + 'write("n/x","C");', 'n/x'), 'older made the folder, both write one file': ('write("n/x","1")', 'write("n/x","A"); ' + mid + 'write("n/x","1");', 'n/x'),
      'older removed the folder': ('remove_all("s")', 'write("s/p","A"); ' + mid + 'write("s/p","C");', 's/p'), 'older removed the folder, and the newer again': ('remove_all("s")', 'write("s/p","A"); ' + mid + 'remove_all("s");', 's/p'),
      'older removed the folder, a file is there': ('remove_all("s")', 'write("s","A"); ' + mid + 'write("s","C");', 's'), 'older moved it': ('rename("p","q")', 'write("p","A"); ' + mid + 'rename("p","q2");', 'p'), 'other file': ('write("o","1")', 'write("p","A"); ' + mid + 'write("p","C");', 'p')}
    for name, (one, two, f) in cases.items():
        for kill in (False, True):
            d = fresh(lambda d: (put(d, 'p', 'PRECIOUS'), put(d, 's/p', 'PRECIOUS'))); r1 = run(d, one); r = run(d, two + START + pause(1), [edit(f), none], kill=kill); mid_ = plain(d); said = [undo(d) for _ in range(3)]
            end = plain(d); at = lambda t: {k: v for k, v in t.items() if k == f or k.startswith(f + '/')}
            v = ('the path of the edit stayed' if at(mid_) == at(end) else 'THE PATH OF THE EDIT WAS CHANGED by an undo') + ('' if copies(d) else ', NO COPY OF THE EDIT')
            show(f'{name}; {"killed" if kill else "ended"} {r1} {r}; before undo {mid_}', d, said, v); shutil.rmtree(d)
def silent(times):
    print('### 4 silent'); rows, first = collections.Counter(), {}
    def do(w):
        how, i = w; rnd = random.Random(i); d = fresh(lambda d: put(d, 'p', 'PRECIOUS'))
        try:
            run(d, 'write("older","1")'); run(d, 'write("p","A"); ' + START + pause(0) + START + 'write("p","C"); ' + START, [edit('p')]); told = False
            if how == 'closed': subprocess.run(f'"{TANDA}" undo >&- 2>&-', shell=True, cwd=d)
            elif how == 'full': subprocess.run(f'"{TANDA}" undo >/dev/full 2>/dev/full', shell=True, cwd=d)
            else: p = subprocess.Popen([TANDA, 'undo'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); time.sleep(rnd.random() * .03); p.kill(); told = bool(''.join(p.communicate()).strip())
            rc, said = undo(d); older = not os.path.exists(d + '/older')
            r = 'told at once' if told else 'the next undo refuses' if not older and rc else 'NOT TOLD, and the next undo took back the older run' + (', with a note' if 'passed over' in said else ', WITHOUT A NOTE')
            return how, r + ('' if copies(d) else ', NO COPY OF THE EDIT'), said
        finally: shutil.rmtree(d, ignore_errors=True)
    with cf.ThreadPoolExecutor(2) as ex:
        for how, r, said in ex.map(do, [(h, i) for h in ('killed', 'closed', 'full') for i in range(times if h == 'killed' else 5)]): rows[how + ': ' + r] += 1; first.setdefault(how + ': ' + r, said)
    for k, n in rows.items(): print(f'   {n} x {k}\n      {first[k]}')
def shared():
    print('### 5 shared: the newer run cannot put p back, its other file q is back; the older run changed q before')
    for name, two in {'q too': 'write("q","2"); write("p","A"); ', 'not q': 'write("p","A"); '}.items():
        for kill in (False, True):
            d = fresh(lambda d: (put(d, 'p', 'PRECIOUS'), put(d, 'q', '0'))); run(d, 'write("q","1")'); r = run(d, two + sh('rm p; mkdir p; echo x > p/in') + pause(0), [none], kill=kill); said = [undo(d) for _ in range(5)]
            show(f'{name}; {"killed" if kill else "ended"} {r}', d, said, 'q went back to the start' if open(d + '/q').read() == '0' else 'THE OLDER RUN STAYS, q is ' + repr(open(d + '/q').read())); shutil.rmtree(d)
def progress():
    print('### 6 progress: folders without the right to write, one more is opened before each undo')
    for order in ((0, 1, 2, 3), (3, 2, 1, 0)):
        d = fresh(lambda d: [put(d, f's{i}/f', 'PRECIOUS') for i in range(4)]); run(d, 'write("older","1")'); run(d, 'for i in 0..4 { write(f"s{i}/f","A"); }'); [os.chmod(f'{d}/s{i}', 0o555) for i in range(4)]; said = [undo(d)]; older = []
        for i in order: os.chmod(f'{d}/s{i}', 0o755); said.append(undo(d)); older.append(not os.path.exists(d + '/older'))
        said.append(undo(d)); back = all(open(f'{d}/s{i}/f').read() == 'PRECIOUS' for i in range(4))
        show(f'order {order}', d, said, f'all back: {back}; the older run gone after each undo: {older}'); shutil.rmtree(d)
    d = fresh(lambda d: [put(d, f's{i}/f', 'PRECIOUS') for i in range(2)]); run(d, 'write("older","1")'); run(d, 'for i in 0..2 { write(f"s{i}/f","A"); }'); os.chmod(d + '/s1', 0o555); said = []
    for _ in range(4): said.append(undo(d)); put(d, 's0/f', 'A')
    show('one goes back each time and somebody writes it again', d, said, 'the older run was reached' if not os.path.exists(d + '/older') else 'the older run was not reached'); os.chmod(d + '/s1', 0o755); shutil.rmtree(d)
def many():
    print('### 7 many: 10 good runs, then 15 others; how many of the good ones can still be taken back')
    for kind in ('runs with nothing left but a copy', 'good runs', 'killed runs with an edit, not touched'):
        d = fresh(lambda d: [put(d, f'p{i}', 'PRECIOUS') for i in range(15)]); [run(d, f'write("g{i}","1")') for i in range(10)]
        for i in range(15):
            if kind == 'good runs': run(d, f'write("p{i}","A")'); continue
            run(d, f'write("p{i}","A"); ' + START + pause(0) + START + f'write("p{i}","C"); ' + START + pause(1), [edit(f'p{i}'), none], kill=True)
            if 'nothing' in kind: put(d, f'p{i}', 'PRECIOUS')
        run(d, 'write("last","1")'); there = len([x for x in os.listdir(d + '/.tanda/undo') if '-' in x]); kept_ = len(copies(d)); said = [undo(d) for _ in range(30)]
        print(f'   {kind}: {there} folders, {kept_} copies of edits before undo; good runs taken back {sum(not os.path.exists(f"{d}/g{i}") for i in range(10))} of 10; copies after {len(copies(d))}\n      first {said[0]}\n      last {said[-1]}'); shutil.rmtree(d)
def big():
    print('### 8 big: a run that measures more than 200 MB writes over an edit')
    for size in (1 << 20, 201 << 20):
        def make(d): put(d, 'p', 'PRECIOUS'); f = open(d + '/large', 'wb'); f.truncate(size); f.close()
        d = fresh(make); r = run(d, 'write("p","A"); ' + START + pause(0) + START + 'write("p","C"); remove("large"); ' + START, [edit('p')]); c = copies(d); print(f'   {size >> 20} MB: run {r}\n      copies of the edit after it: {c}; undo {undo(d)}'); shutil.rmtree(d)
def unreadable():
    print('### 9 unreadable: a whole run with a file that nobody may read; an older run with another file, one with the same')
    for how in ('chmod', 'folder closed'):
        for same in (False, True):
            for over in (False, True):
                d = fresh(lambda d: (put(d, 's/p', 'PRECIOUS'), put(d, 'q', '0'))); run(d, 'write("s/p","0ld run")' if same else 'write("older","1")')
                r = run(d, 'write("q","2"); write("s/p","A"); ' + START + pause(0) + START + ('write("s/p","C"); ' + START if over else ''), [edit('s/p') if over else none]); shut, opened = (('s/p', 0), ('s/p', 0o644)) if how == 'chmod' else (('s', 0), ('s', 0o755))
                os.chmod(d + '/' + shut[0], shut[1]); said = [undo(d), undo(d), undo(d)]; os.chmod(d + '/' + opened[0], opened[1]); said += ['readable again', undo(d), undo(d), undo(d)]
                show(f'{how}; the older run has {"the same file" if same else "another file"}; {"with an overwritten edit" if over else "no stranger"} {r}', d, said, '' if not over or copies(d) else 'NO COPY OF THE EDIT'); shutil.rmtree(d)
if __name__ == '__main__':
    parts = os.environ.get('ONLY_PART', 'lost stuck behind silent shared progress many big unreadable').split(); n = int(sys.argv[1]) if len(sys.argv) > 1 else 200
    for part in parts:
        try: silent(n) if part == 'silent' else globals()[part]()
        except Exception: import traceback; print('EXCEPTION', traceback.format_exc()[-600:]); keeps.REFUSED['EXCEPTION in ' + part] = ''
        sys.stdout.flush()
    print('programs that did not start, or a mistake of this test:', keeps.REFUSED); sys.exit(3 if keeps.REFUSED else 0)
