"""The repair "undo keeps edits": keeps.py edits|rightly|price|race [REPEATS]. TANDA_BIN is the new one, CONTROL the one before it.
   edits: somebody changes a file of a run while none of its programs runs: undo must leave that. The control has to show the fault.
   rightly: no stranger at all: undo must do what the control does, and go back to the start.   price: many files, 100 starts, in turns."""
from common import *
import json, re, collections, resource, concurrent.futures as cf
CONTROL = os.path.realpath(os.environ['CONTROL']); Q = json.dumps
HEAD = 'needs read, write, exec, lib("libc.so.6")\nextern "libc.so.6" { fn getpid() -> i32; }\n'; FLAGS = ['--allow-exec', '--allow-lib=libc.so.6']
def sh(cmd): return f'exec("sh",["-c",{Q(cmd)}]);'
REFUSED = {}
def started(said, code):
    m = re.search(r'\b[CPT]0\d\d \d+:\d+ [^/]*', said)
    if m: REFUSED.setdefault(m.group(0)[:120], code[:160])
def clean(s): return re.sub(r'\d{20}-\d+', '<run>', s.replace('\n', ' / '))
START, LIBRARY = 'exec("true",[]);', 'getpid();'
def pause(n): return f' print("at{n}"); exec("touch",["at{n}"]); while !exists("go{n}") {{ }} '
def bare(n): return f' while !exists("go{n}") {{ }} '
def snap(d): return {k: v for k, v in files(tree(d)).items() if not re.match(r'(go|at)\d', k)}
def undo_all(tool, d, most=6, raw=None):
    said = []
    for _ in range(most):
        q = subprocess.run([tool, 'undo'], cwd=d, capture_output=True, text=True, timeout=60); raw is not None and raw.append(q.stdout + q.stderr + ' '); said.append((q.returncode, clean((q.stdout + q.stderr).strip())[:260]))
        if q.returncode: break
    return said
def play(tool, code, acts, make, flags=FLAGS):
    'acts: what the stranger does at each pause; gives exit, words, the folder before undo, the words of undo, the folder after it'
    d = fresh(make); p = None
    try:
        p = subprocess.Popen([tool, *flags, '-e', HEAD + code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        for n, act in enumerate(acts):
            end = time.time() + 30
            while not os.path.exists(f'{d}/at{n}'):
                if p.poll() is not None or time.time() > end: raise RuntimeError('A did not come to its pause: ' + (lambda t: (started(t, code), t)[1])(p.communicate()[1])[:300])
                time.sleep(.005)
            time.sleep(.25); os.path.isfile(d + "/p") and os.chmod(d + "/p", 0o644); act(d); put(d, f'go{n}', '')
        o, e = p.communicate(timeout=120); started(o + e, code); time.sleep(.05); start = None; mid = snap(d); said = undo_all(tool, d); return p.returncode, clean((o + e).strip())[:300], mid, said, snap(d)
    finally:
        if p: p.kill(); p.communicate()
        shutil.rmtree(d, ignore_errors=True)
def remove(d, f='p'):
    f = d + '/' + f; shutil.rmtree(f) if os.path.isdir(f) and not os.path.islink(f) else os.path.lexists(f) and os.remove(f)
def timed(d):
    s = os.stat(d + '/p'); old = open(d + '/p').read(); put(d, 'p', 'MINE'.ljust(len(old), '!')[:len(old)]); os.utime(d + '/p', ns=(s.st_atime_ns, s.st_mtime_ns))
def replaced(d): put(d, 'new', 'MY EDIT'); os.replace(d + '/new', d + '/p')
def link(d): put(d, 'other_file', 'ELSEWHERE'); remove(d); os.symlink('other_file', d + '/p')
EDITS = {'longer': lambda d: put(d, 'p', 'MY EDIT IS LONGER THAN IT WAS'), 'same length': lambda d: put(d, 'p', 'MY EDIT'), 'same length and time': timed, 'replaced': replaced, 'removed': remove,
  'renamed': lambda d: os.rename(d + '/p', d + '/p2'), 'a folder now': lambda d: (remove(d), put(d, 'p/in', 'MINE')), 'a link now': link, 'back to the old text': lambda d: put(d, 'p', 'PRECIOUS')}
def shapes():
    'name, code, number of pauses, at which of them the stranger acts'
    w = 'write("p","A wrote"); '
    for name, after in {'exec': START, 'a library': LIBRARY, 'several starts': START * 4, 'exec and a library in turns': START + LIBRARY + START + LIBRARY, 'a write of another file, then exec': 'write("x","A"); ' + START,
        'exec, then a write of another file': START + ' write("x","A");', 'par_map with 8 starts': 'let r = (1..=8).map(|x| x).par_map(|i| { exec("true",[]) }); print(r.len());',
        'a command in try that fails': 'let r = try { write("x","A"); exec("no-such-program",[]) }; print("caught");', 'a library, then fail() in try': 'let r = try { write("x","A"); getpid(); fail("own"); }; print("caught");',
        'nothing at all': '', 'an exec that writes p itself again': sh('printf more >> other_out')}.items():
        yield name, w + START + pause(0) + after, 1, (0,)
    yield 'an edit before the second of three starts', w + START + START + pause(0) + START + START, 1, (0,)
    yield 'two pauses, the edit at the first', w + START + pause(0) + START + pause(1) + START, 2, (0,)
    yield 'two pauses, the edit at the second', w + START + pause(0) + START + pause(1) + START, 2, (1,)
    un = sh('echo x >> p; chmod 000 p')
    def_ = 'the edit after a program left p unreadable'
    yield def_, w + un + pause(0) + START, 1, (0,)
    yield 'two writes with a program each, the edit between them, then try with a third that fails', w + START + 'write("p","2"); ' + START + pause(0) + 'let r = try { write("x","3"); ' + START + ' fail("own"); }; ' + START, 1, (0,)
    yield 'the edit inside of try, between two writes of other files, and fail()', w + START + 'let r = try { write("x","3"); ' + START + pause(0) + ' write("x","4"); ' + START + ' fail("own"); }; ' + START, 1, (0,)
    yield 'the edit inside of try, p written before it in the same try, and fail()', w + START + 'let r = try { write("p","2"); ' + START + pause(0) + ' write("x","4"); ' + START + ' fail("own"); }; ' + START, 1, (0,)
    yield 'written before a library', w + LIBRARY + pause(0) + LIBRARY, 1, (0,)
    yield 'a formatter changed p, then the edit', w + sh('printf FORMATTED > p') + pause(0) + START, 1, (0,)
    yield 'the edit, then a formatter changes another file', w + 'write("k","K"); ' + START + pause(0) + sh('printf FORMATTED > k') + START, 1, (0,)
def edits(times):
    rows, bad, seen, n = collections.Counter(), {}, collections.Counter(), 0
    work = [(name, code, pauses, at, old, kind, t) for name, code, pauses, at in shapes() for old in ('PRECIOUS', None) for kind in EDITS for t in range(times) if not (old is None and 'old text' in kind)]
    def do(w):
        name, code, pauses, at, old, kind, t = w; make = lambda d: (old and put(d, 'p', old), put(d, 'k', 'k')); out = []
        for tool in (TANDA, CONTROL):
            try:
                rc, said, mid, undo, end = play(tool, code, [EDITS[kind] if i in at else (lambda d: None) for i in range(pauses)], make)
                mine = lambda t: {k: v for k, v in t.items() if k.split('/')[0] in ('p', 'p2', 'other_file')}
                out.append((rc, said, undo, 'kept' if mine(mid) == mine(end) else 'OVERWRITTEN', brief(mine(mid)), brief(mine(end))))
            except Exception as e: out.append((None, repr(e)[:300], '', 'EXCEPTION', '', ''))
        return w, out
    with cf.ThreadPoolExecutor(3) as ex:
        for w, (new, old_) in ex.map(do, work):
            n += 1; rows['new: ' + new[3]] += 1; rows['control: ' + old_[3]] += 1; seen[(w[0], old_[3])] += 1
            silent = new[3] == 'kept' and w[5] != 'back to the old text' and not any('changed' in u[1] for u in new[2])
            if new[3] != 'kept' or silent: bad.setdefault((w[0], 'silent: undo does not say that p was changed' if silent else new[3]), []).append((w[4], w[5], new))
    print(f'{n} cases: {dict(rows)}'); print('   where the control shows the fault:', {k[0]: v for k, v in seen.items() if k[1] == 'OVERWRITTEN'}); print('   where it never does:', sorted({k[0] for k in seen} - {k[0] for k in seen if k[1] == 'OVERWRITTEN'}))
    for (name, what), at in bad.items(): print(f'   {len(at)} x {what}: {name}; kinds {sorted({(str(a[0]), a[1]) for a in at})}\n      first {at[0]}')
GIT = 'git -c user.name=x -c user.email=x@example.invalid -c commit.gpgsign=false '
def rightly_cases():
    w = 'write("p","one two\\n"); write("q","first\\n"); '; fmt = 'tr a-z A-Z < p > t; cat t > p; rm t'; app = 'printf more >> p'
    files_ = 'for i in 1..=20 { write(f"out/f{i}", f"run {i}\\n"); } '
    yield 'a formatter', w + sh(fmt)
    yield 'a formatter twice', w + sh(fmt) + sh(app) + sh(app)
    yield 'a formatter, then other starts', w + sh(fmt) + START * 3 + LIBRARY
    yield 'a formatter, then a library, then a formatter', w + sh(app) + LIBRARY + sh(app)
    yield 'sed -i twice', w + sh('sed -i s/one/ONE/ p') + sh('sed -i s/two/TWO/ p')
    yield 'sed -i that changes nothing', w + sh('sed -i s/zzz/y/ p') + START
    yield 'git add and commit', w + sh(GIT + 'init -q . && ' + GIT + 'add p q') + sh(GIT + 'commit -q -m x') + START
    yield 'git checkout takes p back', w + sh(GIT + 'init -q . && ' + GIT + 'add p q && ' + GIT + 'commit -q -m x') + 'write("p","second\\n"); ' + sh(GIT + 'add p; ' + GIT + 'commit -q -m y') + sh(GIT + 'checkout -q HEAD~1 -- p') + START
    yield 'git stash and pop', w + sh(GIT + 'init -q . && ' + GIT + 'add p q && ' + GIT + 'commit -q -m x') + 'write("p","second\\n"); ' + sh(GIT + 'stash -q') + sh(GIT + 'stash pop -q') + START
    yield 'a build that writes many files', files_ + sh('for i in $(seq 300); do echo built $i > out/f$i; done') + sh('for i in $(seq 150); do echo again $i > out/f$i; done') + START
    yield 'deleted by a program', w + sh('rm p') + START
    yield 'deleted, and made anew by the next', w + sh('rm p') + sh('echo new > p') + START
    yield 'touch without a change', w + sh('touch p') + START + sh('touch -d 2001-01-01 p') + START
    yield 'the same text written again', w + sh('cat p > t; cat t > p; rm t') + START
    yield 'chmod by a program', w + sh('chmod 600 p') + START
    yield 'a program changes p and makes it unreadable, the next one readable', w + sh('echo x >> p; chmod 000 p') + sh('chmod 644 p') + START
    yield 'unreadable, then starts, then readable', w + sh('echo x >> p; chmod 000 p') + START * 2 + sh('chmod 644 p') + START
    yield 'unreadable to the end', w + sh('echo x >> p; chmod 000 p') + START
    yield 'unreadable, and a third program changes it', w + sh('echo x >> p; chmod 000 p') + sh('chmod 644 p; echo y >> p') + sh('echo z >> p') + START
    yield 'Tanda writes p three times, a program each time', w + sh(app) + 'write("p","2\\n"); ' + sh(app) + 'write("p","3\\n"); ' + sh(app) + START
    yield 'three writes, the last one in try that fails', w + sh(app) + 'write("p","2\\n"); ' + sh(app) + 'let r = try { write("p","3\\n"); ' + sh(app) + ' fail("own"); }; ' + sh(app) + START
    rd = 'let a{} = read("p"); '
    yield 'read p, a formatter, write p', w + rd.format(1) + sh(fmt) + 'write("p","again\\n"); ' + START
    yield 'read p, a formatter, write p, twice', w + rd.format(1) + sh(app) + 'write("p","2\\n"); ' + rd.format(2) + sh(app) + 'write("p","3\\n"); ' + START
    yield 'read p, a formatter, a start, edit p', w + rd.format(1) + sh(fmt) + START + 'edit("p","ONE","three"); ' + sh(app) + rd.format(2) + sh(app) + 'append("p","end\\n"); ' + START
    yield 'read p, two formatters, copy and rename p', w + rd.format(1) + sh(app) + sh(app) + 'copy("p","c"); rename("p","m"); ' + START
    yield 'read p, par_map changes it, write p', w + rd.format(1) + 'let r = (1..=24).map(|x| x).par_map(|i| { exec("sh",["-c",f"sleep 0.0{i % 7}; echo {i} >> p"]) }); write("p","after\\n"); ' + START
    yield 'read p, par_map changes it twice, append', w + rd.format(1) + 'let r = (1..=24).map(|x| x).par_map(|i| { exec("sh",["-c",f"sleep 0.0{i % 7}; echo {i} >> p"]) }); append("p","x\\n"); let s = (1..=24).map(|x| x).par_map(|i| { exec("sh",["-c",f"echo {i} >> p"]) }); append("p","y\\n"); ' + START
    for name, pend in (('nothing pending', ['', '', '']), ('something pending at each start', ['write("o","1"); ', 'write("o","2"); ', 'write("o","3"); '])):
        for what, cmd in (('appends to p', app), ('replaces p', 'sed -i s/one/ONE/ p'), ('deletes p and makes it anew', 'rm p; echo new > p'), ('touches p', 'touch p'), ('takes the old text back', "printf 'PRECIOUS\\n' > p")):
            for last, end in (('write p', 'write("p","again\\n"); '), ('append to p', 'append("p","again\\n"); '), ('rename p', 'rename("p","m"); '), ('remove p', 'remove("p"); ')):
                yield f'read p; a program {what}; exec; {last}; {name}', w + START + rd.format(1) + pend[0] + sh(cmd) + pend[1] + START + end + pend[2] + START, 
    yield 'read p before the first write; a program; exec; write p', rd.format(0) + w + sh(app) + START + 'write("p","again\\n"); ' + START
    yield 'read p, a library, a program appends, a library, write p', w + START + rd.format(1) + LIBRARY + sh(app) + LIBRARY + 'write("p","again\\n"); ' + LIBRARY
    yield 'read q and p, Tanda writes q, a program changes p, exec, write both', w + START + rd.format(1) + 'let b = read("q"); write("q","2\\n"); ' + sh(app) + START + 'write("q","3\\n"); write("p","3\\n"); ' + START
    yield 'read p in try that fails, a program changes p, exec, write p', w + START + 'let t = try { let a = read("p"); write("q","x"); ' + START + ' fail("own"); }; ' + sh(app) + START + 'write("p","3\\n"); ' + START
    yield 'read p, touch, write p', w + rd.format(1) + sh('touch p') + START + 'write("p","again\\n"); ' + START
    yield 'p becomes a folder and a file again', w + START + 'remove("p"); write("p/in","x"); ' + START + 'remove_all("p"); write("p","file\\n"); ' + START
    yield 'folders made, emptied by a program, made again', w + 'write("n/m/x","x"); ' + sh('rm -r n') + 'write("n/m/x","y"); ' + START
    yield 'a program goes on after its end and writes between two starts; p was read, then written', w + rd.format(1) + sh('(sleep 0.3; printf late > p; touch done) > /dev/null 2>&1 &') + 'while !exists("done") { } ' + START + 'write("p","again\\n"); ' + START
    yield 'renamed by a program', w + sh('mv p p3') + START
    yield 'renamed and back in two programs', w + sh('mv p p3') + sh('mv p3 p') + START
    yield 'replaced by a link', w + sh('mv p p3; ln -s p3 p') + START
    yield 'replaced by a folder', w + sh('rm p; mkdir p; echo x > p/in') + START
    yield 'Tanda writes p between two starts', w + sh(app) + 'write("p","tanda again\\n"); ' + sh(app) + START
    yield 'Tanda writes q between two starts', w + sh(app) + 'write("q","tanda again\\n"); ' + sh(app) + START
    yield 'Tanda deletes p, a program makes it anew', w + START + 'remove("p"); ' + sh('echo back > p') + START
    yield 'Tanda moves p, a program changes it', w + START + 'rename("p","m"); ' + sh('printf more >> m') + sh('printf more >> m') + START
    yield 'Tanda reads and edits p after the formatter', w + sh(fmt) + 'edit("p","ONE","three"); ' + sh(app) + START
    yield 'a failing program in try after a formatter', w + sh(fmt) + 'let r = try { write("q","in try"); ' + sh('printf more >> q; exit 3') + ' }; ' + START
    yield 'a missing program in try after a formatter', w + sh(fmt) + 'let r = try { write("q","in try"); exec("no-such-program",[]) }; ' + START
    yield 'fail() in try, after a formatter of that file', w + START + 'let r = try { write("p","in try"); ' + sh(app) + ' fail("own"); }; ' + START
    yield 'the run ends with an error', w + sh(fmt) + sh(app) + 'fail("own");'
    yield 'a program goes on after its end, and writes during the next', w + sh('(sleep 0.4; printf late > p) > /dev/null 2>&1 &') + 'exec("sleep",["0.8"]); ' + START
    yield 'a program goes on after its end, and writes between two starts', w + sh('(sleep 0.3; printf late > p; touch done) > /dev/null 2>&1 &') + 'while !exists("done") { } ' + START
    yield 'a program goes on after its end, and writes after the last start', w + sh('(sleep 0.3; printf late > p; touch done) > /dev/null 2>&1 &') + 'while !exists("done") { } '
    many = 'for i in 1..=40 { write(f"m{i}", "x"); } '; fn = '(1..=40).map(|x| x).par_map(|i| { exec("sh",["-c",f"sleep 0.0{i % 7}; echo $$ > m{i}; sleep 0.0{i % 5}"]) })'
    yield 'par_map: 40 programs, each changes its own file', w + many + f'let r = {fn}; print(r.len()); ' + START
    yield 'par_map twice', w + many + f'let r = {fn}; let s = {fn}; print(s.len()); ' + START
    yield 'par_map: all append to p', w + '(1..=24).map(|x| x).par_map(|i| { exec("sh",["-c",f"sleep 0.0{i % 7}; echo {i} >> p"]) }); ' + START
def rightly(times):
    make = lambda d: (put(d, 'p', 'PRECIOUS\n'), put(d, 'k', 'k')); differ, wrong, same = {}, {}, collections.Counter()
    def view(r):   # what must be equal: names and texts, without what differs by chance
        if isinstance(r, str): return r
        rc, said, mid, undo, end = r; plain = lambda t: {k: (v[0], v[2] if k[0] != 'm' and len(v) > 2 and k != 'p' else '') for k, v in t.items() if not k.startswith('.git')}
        return rc, plain(mid), [u[0] for u in undo], [u[1] for u in undo if u[0]], {k: v for k, v in end.items() if not k.startswith('.git')}
    def do(w):
        (name, code), t = w; out = []
        for tool in (TANDA, CONTROL):
            try: out.append(play(tool, code, [], make))
            except Exception as e: out.append(repr(e)[:300])
        return name, out
    cases = list(rightly_cases()); work = [(c, t) for c in cases for t in range(times * (4 if 'par_map' in c[0] or 'goes on after' in c[0] else 1))]
    with cf.ThreadPoolExecutor(2) as ex:
        for name, (a, b) in ex.map(do, work):
            if view(a) == view(b): same[name] += 1
            else: differ.setdefault(name, []).append((a, b))
            for who, r in (('new', a), ('control', b)):
                back = not isinstance(r, str) and r[4].get('p', (0, 0, 0))[2:] == (b'PRECIOUS\n',) and not any(k in r[4] for k in ('q', 'm1', 'out/f1'))
                if not back: wrong.setdefault((name, who), []).append(r)
    short = lambda r: r if isinstance(r, str) else (r[0], r[1][:160], 'p was ' + repr(r[2].get('p', ('none', '', ''))[-1])[:40], r[3][-2:], 'p is ' + repr(r[4].get('p', ('none', '', ''))[-1])[:40])
    print(f'{len(cases)} programs without a stranger, {len(work)} runs on each: the same as the control in {sum(same.values())}')
    for name, x in differ.items(): print(f'   DIFFERS {len(x)} x {name}\n      new     {short(x[0][0])}\n      control {short(x[0][1])}')
    for (name, who), x in wrong.items(): print(f'   NOT BACK AT THE START, {who}: {len(x)} x {name}\n      {short(x[0])}')
def price(times):
    for count in (1000, 10000):
        code = f'for i in 0..{count} {{ write(f"d/f{{i}}", f"text {{i}}"); }} for i in 0..100 {{ exec("true",[]); }}'; rows = {TANDA: [], CONTROL: []}
        for t in range(times):
            for tool in ((TANDA, CONTROL) if t % 2 else (CONTROL, TANDA)):
                d = fresh(lambda d: None); a = resource.getrusage(resource.RUSAGE_CHILDREN); s = time.time()
                p = subprocess.run([tool, *FLAGS, '-e', HEAD + code], cwd=d, capture_output=True, text=True, timeout=600); e = time.time() - s; b = resource.getrusage(resource.RUSAGE_CHILDREN)
                rows[tool].append((e, b.ru_utime + b.ru_stime - a.ru_utime - a.ru_stime)); shutil.rmtree(d, ignore_errors=True)
                if p.returncode: print('   error:', p.stderr[:200])
        for name, tool in (('new', TANDA), ('control', CONTROL)):
            x = rows[tool]; print(f'   {count} files, 100 starts, {name}: time best {min(a for a, _ in x):.2f} s, middle {sorted(a for a, _ in x)[len(x) // 2]:.2f} s; processor best {min(c for _, c in x):.2f} s, middle {sorted(c for _, c in x)[len(x) // 2]:.2f} s')
        sys.stdout.flush()
def race(times):
    """par_map without a stranger, again and again: programs of 8 to 40, short and long, that write at once or late. Undo must always go back to the start.
       Then with one: an edit after the par_map, when all have ended, must stay, also when some of them could not start or failed."""
    def code(n, late, own, twice):
        text = 'sleep 0.0{(i * 7) % 5}; ' + ('' if own else '') + ('echo $$ > m{i}' if own else 'echo {i} >> m1') + ('; sleep 0.0{(i * 3) % 6}' if not late else '')
        if late: text = 'sleep 0.{(i * 13) % 10}; ' + text
        f = f'(1..={n}).map(|x| x).par_map(|i| {{ exec("sh",["-c",f"{text}"]) }})'
        return 'for i in 1..=' + str(n) + ' { write(f"m{i}", "x"); } write("p","A wrote"); let r = ' + f + '; ' + (f'let s = {f}; ' if twice else '') + 'print(r.len());'
    kinds = [(n, late, own, twice) for n in (8, 16, 40) for late in (False, True) for own in (True, False) for twice in (False, True)]
    make = lambda d: (put(d, 'p', 'PRECIOUS'), put(d, 'k', 'k')); start = None; rows = collections.OrderedDict(); total = collections.Counter()
    def do(w):
        kind, who, tool, t = w
        try: rc, said, mid, undo, end = play(tool, code(*kind), [], make)
        except Exception as e: return kind, who, 'EXCEPTION ' + repr(e)[:200], None
        ok = rc == 0 and set(end) == {'p', 'k'} and end['p'][2] == b'PRECIOUS'
        return kind, who, 'back at the start' if ok else 'NOT BACK', None if ok else (rc, said[:160], undo[:2], sorted(end)[:6])
    work = [(k, 'new', TANDA, t) for t in range(times) for k in kinds] + [(k, 'control', CONTROL, t) for t in range(max(1, times // 5)) for k in kinds]
    with cf.ThreadPoolExecutor(2) as ex:
        for kind, who, what, ex_ in ex.map(do, work):
            total[(who, what)] += 1
            if what != 'back at the start': rows.setdefault((who, what, kind), []).append(ex_)
    print('   without a stranger:', {f'{a}: {b}': n for (a, b), n in total.items()})
    for (who, what, kind), x in rows.items(): print(f'   {len(x)} x {who}, {what}: programs, late, own file, twice = {kind}\n      {x[0]}')
    MISSING = 'let r = try { (1..=12).map(|x| x).par_map(|i| { if i % 4 == 0 { exec("no-such-program",[]) } else { exec("true",[]) } }) }; '
    FAILS = 'let r = try { (1..=12).map(|x| x).par_map(|i| { exec("sh",["-c",f"exit {i % 4}"]) }) }; '
    GOOD = 'let r = (1..=12).map(|x| x).par_map(|i| { exec("true",[]) }); '
    for name, par in (('all worked', GOOD), ('some could not start', MISSING), ('some failed', FAILS)):
        got = collections.Counter(); first = {}
        for t in range(max(3, times)):
            for who, tool in (('new', TANDA), ('control', CONTROL)):
                try: rc, said, mid, undo, end = play(tool, 'write("p","A wrote"); ' + par + pause(0) + START, [EDITS['longer']], make); r = 'the edit is kept' if end.get('p') == mid.get('p') else 'OVERWRITTEN'
                except Exception as e: r = 'EXCEPTION'; undo = repr(e)[:300]
                got[who + ': ' + r] += 1; first.setdefault(who + ': ' + r, undo[:2])
        print(f'   an edit after par_map, {name}: {dict(got)}\n      {first}')
def again(times):
    """The run writes p a second time after somebody's edit. Where is the edit after the run, and after undo to the end? Right is: the run does not overwrite it
       (R010), or undo refuses, or undo brings it back. Wrong is: undo works and the edit is nowhere."""
    s, W2 = START, 'write("p","C wrote");'
    shapes_ = {'exec, write p': s + W2, 'exec, append to p': s + 'append("p"," and C");', 'exec, read p, write p': s + 'let was = read("p"); ' + W2, 'exec, write p, exec': s + W2 + s, 'exec, write p, exec, exec': s + W2 + s + s,
      'exec, write p twice with exec': s + W2 + s + 'write("p","D wrote");' + s, 'a library, write p': LIBRARY + W2, 'a library, write p, a library': LIBRARY + W2 + LIBRARY, 'exec, write p, a formatter': s + W2 + sh('printf F >> p'),
      'exec, remove p': s + 'remove("p");', 'exec, rename p': s + 'rename("p","m");', 'exec, move another file onto p': s + 'remove("p"); rename("k","p");',
      'write p at once, no exec': W2, 'write p, exec': W2 + s, 'append to p at once, no exec': 'append("p"," and C");',
      'exec, write p and exec in try that fails': s + 'let r = try { ' + W2 + s + ' fail("own"); }; print("caught");', 'exec, write p, then the run fails': s + W2 + s + ' fail("own");',
      'READ p first; exec, write p': ('r', s + W2), 'READ p first; exec, append': ('r', s + 'append("p"," and C");'), 'READ p first; exec, exec, write p': ('r', s + s + W2), 'READ p first; a library, write p': ('r', LIBRARY + W2),
      'READ p first; exec, rename p': ('r', s + 'rename("p","m");'), 'READ p first; exec, copy p': ('r', s + 'copy("p","c");'), 'READ p first; exec, copy p and write p': ('r', s + 'copy("p","c"); ' + W2), 'READ p first; exec, remove p': ('r', s + 'remove("p");'),
      'READ p first; exec, k moved onto p': ('r', s + 'remove("p"); rename("k","p");'), 'READ p first; exec, read again, write p': ('r', s + 'let was = read("p"); ' + W2), 'READ p first; write in try, then again': ('r', s + 'let r = try { ' + W2 + s + ' }; print("caught"); let q = try { ' + W2 + s + ' }; print("again");'),
      'READ p first, a write PENDING; exec, write p': ('r', 'write("other","1"); ' + s + W2), 'READ p first, a write PENDING; exec, append': ('r', 'write("other","1"); ' + s + 'append("p"," and C");'), 'READ p first, a write PENDING; exec, exec, write p': ('r', 'write("other","1"); ' + s + s + W2), 'READ p first, a write PENDING; exec, write, exec, write p': ('r', 'write("other","1"); ' + s + 'write("other","2"); ' + s + W2), 'READ p first, a write PENDING; a library, write p': ('r', 'write("other","1"); ' + LIBRARY + W2), 'READ p first, a write PENDING; a library, a library, write p': ('r', 'write("other","1"); ' + LIBRARY + LIBRARY + W2), 'READ p first, a write PENDING; exec, rename p': ('r', 'write("other","1"); ' + s + 'rename("p","m");'), 'READ p first, a write PENDING; exec, copy p': ('r', 'write("other","1"); ' + s + 'copy("p","c");'), 'READ p first, a write PENDING; exec, remove p': ('r', 'write("other","1"); ' + s + 'remove("p");'), 'READ p first, a write PENDING; exec, k moved onto p': ('r', 'write("other","1"); ' + s + 'remove("p"); rename("k","p");'),
      'READ p first; exec in try, write p': ('r', 'let r = try { ' + s + ' }; print("x"); ' + W2), 'READ p first, a write PENDING in try that fails; exec, write p': ('r', 'let r = try { write("other","1"); ' + s + ' fail("own"); }; print("x"); ' + W2),
      'exec, copy p, write p': s + 'copy("p","c"); ' + W2, 'exec, p becomes a folder': s + 'remove("p"); write("p/in","x");', 'exec, p goes in a rename and comes new': s + 'rename("p","m"); ' + W2 + s,
      'exec, write p, exec, write p, exec': s + W2 + s + 'write("p","D wrote"); ' + s, 'the edit during par_map is over, write p': 'let r = (1..=8).map(|x| x).par_map(|i| { exec("true",[]) }); ' + W2 + s,
      'exec, write p back to the first text': s + 'write("p","A wrote");', 'exec, write p with the text of the edit': s + 'write("p","MY EDIT IS LONGER THAN IT WAS");'}
    def do(w):
        name, code, old, kind, tool = w; seen = ''
        if isinstance(code, tuple): seen, code = 'let first = read("p"); ', code[1]
        d = fresh(lambda d: (old and put(d, 'p', old), put(d, 'k', 'k'))); p = None; mark = {'longer': 'MY EDIT IS', 'same length': 'MY EDIT', 'the edit removes p': None}[kind]
        find = lambda: [x.replace(d + '/', '') for x in subprocess.run(['grep', '-rlI', '--exclude=journal*', mark, d], capture_output=True, text=True).stdout.split()] if mark else []
        try:
            p = subprocess.Popen([tool, *FLAGS, '-e', HEAD + 'write("p","A wrote"); ' + s + seen + pause(0).replace('exec("touch",["at0"]);', 'exec("touch",["at0"]); ' + seen.replace('first', 'first2')) + code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True); end = time.time() + 30
            while not os.path.exists(d + '/at0') and p.poll() is None and time.time() < end: time.sleep(.005)
            time.sleep(.25); (remove(d) if mark is None else put(d, 'p', {'longer': 'MY EDIT IS LONGER THAN IT WAS', 'same length': 'MY EDIT'}[kind])); put(d, 'go0', '')
            o, e = p.communicate(timeout=60); started(o + e, code); text = lambda: open(d + '/p').read() if os.path.isfile(d + '/p') else None; one_, w1 = text(), find(); raw = []; said = undo_all(tool, d, raw=raw); two, w2 = text(), find()
            worked = sum(1 for x in said if x[0] == 0 and 'nothing to undo' not in x[1])
            if mark is None: verdict = 'undo brought back a file that somebody removed' if worked and two is not None else 'fine'
            elif w2: verdict = 'the edit is in p' if two and mark in two else 'the edit is only in ' + ('.tanda/undo' if '.tanda' in w2[0] else w2[0])
            else: verdict = 'THE EDIT IS NOWHERE' + (' already after the run' if not w1 else ' after undo')
            if mark and w2 and not (two and mark in two):
                named = re.findall(r'(\.tanda/undo/\S+?)[ ,;)]', ' '.join(raw)); hold = [f for f in named if os.path.isfile(d + '/' + f) and mark in open(d + '/' + f).read()]
                if '.tanda' in w2[0]: verdict += ', the message names it' if hold else ', AND NO MESSAGE NAMES IT'
                if hold:
                    for i in range(25): subprocess.run([tool, *FLAGS, '-e', f'needs write\nwrite("later","{i}")'], cwd=d, capture_output=True)
                    verdict += '; after 25 later runs ' + ('it is still there' if os.path.isfile(d + '/' + hold[0]) else 'it is gone')
            if worked and mark and w1 and not w2: verdict += ', undo took it away'
            if 'R010' in (o + e) and 'somebody' not in verdict: verdict += ' (the run got R010)'
            return w, verdict, (p.returncode, clean((o + e).strip())[:200], f'p after the run {one_!r}', said[:2], f'p at the end {two!r}')
        except Exception as x: return w, 'EXCEPTION ' + repr(x)[:200], ''
        finally:
            if p: p.kill(); p.communicate()
            shutil.rmtree(d, ignore_errors=True)
    work = [(n, c, old, kind, tool) for n, c in shapes_.items() if os.environ.get('ONLY','') in n for old in ('PRECIOUS', None) for kind in ('longer', 'same length', 'the edit removes p') for tool in (TANDA, CONTROL) for _ in range(times)]; rows = collections.OrderedDict()
    with cf.ThreadPoolExecutor(3) as ex:
        for w, verdict, more in ex.map(do, work): rows.setdefault(w[0], {}).setdefault(('new' if w[4] == TANDA else 'control', verdict), []).append(((w[2], w[3]), more))
    for name, r in rows.items():
        print('   ' + name)
        for (who, verdict), x in sorted(r.items(), key=lambda t: t[0][0] != 'new'): print(f'      {who}: {len(x)} x {verdict}' + (f'\n         {x[0]}' if who == 'new' or 'NOWHERE' in verdict else ''))
def journals(times):
    'a run of one version, taken back by the other: with a stranger and without'
    code = 'write("p","A wrote"); ' + START + pause(0) + START
    for who, make_, back in (('control writes, new takes back', CONTROL, TANDA), ('new writes, control takes back', TANDA, CONTROL), ('new, new', TANDA, TANDA)):
        for name, tail, act in (('no stranger', '', lambda d: None), ('no stranger, written twice', 'write("p","C"); ' + START, lambda d: None), ('an edit', '', EDITS['longer']), ('an edit, and written over', 'write("p","C"); ' + START, EDITS['longer'])):
            d = fresh(lambda d: put(d, 'p', 'PRECIOUS')); p = subprocess.Popen([make_, *FLAGS, '-e', HEAD + code + tail], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            while not os.path.exists(d + '/at0') and p.poll() is None: time.sleep(.01)
            time.sleep(.25); act(d); put(d, 'go0', ''); p.communicate(timeout=60); mid = open(d + '/p').read(); said = undo_all(back, d); print(f'   {who}; {name}: exit {p.returncode}, p {mid!r} -> {open(d + "/p").read()!r}; {said[0]}'); shutil.rmtree(d)
if __name__ == '__main__':
    part, times = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 1; print(f'### {part}, new {os.path.basename(TANDA)}, control {os.path.basename(CONTROL)}'); {'edits': edits, 'rightly': rightly, 'price': price, 'race': race, 'again': again, 'journals': journals}[part](times)
    print(f'   programs that did not start, a mistake of this test: {len(REFUSED)}'); [print('      INVALID', k, '|', v) for k, v in REFUSED.items()]
    sys.exit(3 if REFUSED else 0)
