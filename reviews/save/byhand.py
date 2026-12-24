"""Somebody edits p, which run A has written, while no program of A runs. Then something fails in A, `try` catches it, A goes on and ends well.
   Undo must refuse, or keep the edit. Works on versions without save() and wait() too."""
from common import *
import collections, re
def clean(s): return re.sub(r'\d{20}-\d+', '<run>', s.replace('\n', ' / '))
FLAGS = ['--allow-exec']
def script(first, middle, tail): return ('needs read, write, exec\nlet q = read("q"); let old = read("p"); write("p","A wrote"); ' + first + ' while !exists("go") { } ' + middle + ' ' + tail + 'write("y","1");')
def middles(f): return {
  'nothing fails, nothing more is written before the end': '',
  'nothing fails, one more write in the middle': f'write("x","A"); {f};',
  'an error of the disk in the write': ('disk', f'let r = try {{ write("x","A"); {f} }}; print(f"R {{r}}");'),
  'somebody else changed another file': ('q', f'let r = try {{ write("x","A"); write("q","A"); {f} }}; print(f"R {{r}}");'),
  'a path outside, nothing written yet in try': 'let r = try { write("x","A"); write("../outside/x","A") }; print(f"R {r}");',
  'a path outside, after a write that worked': f'let r = try {{ write("x","A"); {f}; write("../outside/x","A") }}; print(f"R {{r}}");',
  'a program that does not exist': 'let r = try { write("x","A"); exec("no-such-program",[]) }; print(f"R {r}");',
  'a command that fails': 'let r = try { write("x","A"); exec("false",[]) }; print(f"R {r}");',
  'fail() after a write that worked': f'let r = try {{ write("x","A"); {f}; fail("own"); }}; print(f"R {{r}}");'}
def one(first, middle, tail, at=0, how=None):
    d = fresh(lambda d: (put(d, 'p', 'PRECIOUS'), put(d, 'q', 'Q'))); p = None
    try:
        # the started program says that it has run; 0.3 s later it is over
        e = {**os.environ, **({'LD_PRELOAD': LIB, 'FP_ERR': '5', 'FP_LIST': f',{at},'} if at else {})}
        p = subprocess.Popen([TANDA, *FLAGS, '-e', script(first, middle, tail)], cwd=d, env=e, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        end = time.time() + 20
        while time.time() < end and p.poll() is None and not (open(d + '/p').read() == 'A wrote'): time.sleep(.01)
        time.sleep(.3)
        if p.poll() is not None: return 'ended too early', clean(p.communicate()[1])[:200], ''
        put(d, 'p', 'MY EDIT'); how == 'q' and put(d, 'q', 'CHANGED'); put(d, 'go', '')
        o, er = p.communicate(timeout=90); os.remove(d + '/go'); said = clean((o + er).strip())
        mid = open(d + '/p').read(); q = tanda(d, None, 'undo'); p2 = open(d + '/p').read(); lost = subprocess.run(['grep', '-rqI', 'MY EDIT', d]).returncode != 0
        a = 'A ends well' if p.returncode == 0 else 'A ends with an error'
        return a + ', ' + ('THE EDIT IS GONE after the run' if mid != 'MY EDIT' else f'THE EDIT IS GONE, undo wrote {p2!r}' + ('' if lost else ' (a copy is left)') if p2 != 'MY EDIT' else 'the edit is kept'), said[:260], clean((q.stdout + q.stderr).strip())[:200]
    finally:
        if p: p.kill(); p.communicate()
        shutil.rmtree(d, ignore_errors=True)
def main():
    lib(); has = '"Ok"' in (lambda p: p.stdout + p.stderr)(tanda(None or fresh(lambda d: None), 'needs write\nlet r = try { save() }; print(f"R {r}");')); print('save() exists here:', has)
    exact(has)
    for f, first in (('exec("true",[])', 'exec("true",[]);'), ('save()', 'save();')):
        if f == 'save()' and not has: continue
        for tail in ('', f + '; '):
            print(f'\n### written with {f}' + (', and once more after the failure' if tail else ''))
            for name, middle in middles(f).items():
                how, code = middle if isinstance(middle, tuple) else (None, middle); rows = collections.OrderedDict()
                for at in (range(1, 61) if how == 'disk' else (0, 0, 0)): r = one(first, code, tail, at, how); rows.setdefault(r[0], []).append((at, r[1], r[2]))
                print(f'   {name}')
                for r, x in rows.items(): print(f'      {len(x)} x {r}' + (f' (failing calls {[a[0] for a in x][:14]})' if how == 'disk' else '') + f'\n         A says {x[0][1]!r}\n         undo says {x[0][2]!r}')
            sys.stdout.flush()
EDITS = {'longer': 'MY EDIT IS LONGER THAN IT WAS', 'same length': 'MY EDIT', 'same length and time': 'MY EDIT', 'removed': None}
def text_of(f): return open(f).read() if os.path.exists(f) else None
def exact(has):
    'the sequences of the Windows run and mine, step by step'
    WAIT = ' while !exists("go") { } '
    S = {'(a) as on Windows: write p, exec, write q; EDIT; save() in try fails since q cannot be read; write r, save': ('hold', 'write("p","A wrote"); exec("true",[]); write("q","A");' + WAIT + 'let r = try { save() }; print(f"R {r}"); write("r","1"); save();'),
      '(a) with exec for save()': ('hold', 'write("p","A wrote"); exec("true",[]); write("q","A");' + WAIT + 'let r = try { exec("true",[]) }; print(f"R {r}"); write("r","1");'),
      '(c) as on Windows: write p, save(); EDIT; exec, end': (None, 'write("p","A wrote"); save();' + WAIT + 'exec("true",[]);'),
      'SECOND WAY: write p, exec; EDIT; exec, end': (None, 'write("p","A wrote"); exec("true",[]);' + WAIT + 'exec("true",[]);'),
      'SECOND WAY, but no exec after the edit': (None, 'write("p","A wrote"); exec("true",[]);' + WAIT),
      'FIRST WAY: write p, exec; EDIT; a command in try fails; end': (None, 'write("p","A wrote"); exec("true",[]);' + WAIT + 'let r = try { write("x","A"); exec("no-such-program",[]) }; print(f"R {r}");')}
    print('\n### exact sequences, each 5 times for each kind of edit, with a p that was there before and a new one')
    for name, (how, code) in S.items():
        if 'save()' in code and not has: continue
        print('   ' + name + '\n      ' + code)
        for old in ('PRECIOUS', None):
            for kind, text in EDITS.items():
                rows = collections.OrderedDict()
                for _ in range(5):
                    d = fresh(lambda d: (old and put(d, 'p', old), put(d, 'q', 'Q'))); p = None; f = d + '/p'
                    try:
                        p = subprocess.Popen([TANDA, *FLAGS, '-e', 'needs read, write, exec\n' + code], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
                        end = time.time() + 20
                        while time.time() < end and p.poll() is None and text_of(f) != 'A wrote': time.sleep(.01)
                        time.sleep(.4); s = os.stat(f)
                        if text is None: os.remove(f)
                        else: put(d, 'p', text)
                        'time' in kind and os.utime(f, ns=(s.st_atime_ns, s.st_mtime_ns))
                        how == 'hold' and os.chmod(d + '/q', 0); put(d, 'go', ''); o, er = p.communicate(timeout=90); how == 'hold' and os.chmod(d + '/q', 0o644)
                        mid = text_of(f); q = tanda(d, None, 'undo'); after = text_of(f)
                        rows.setdefault((p.returncode, clean((o + er).strip())[:240], f'p before undo {mid!r}', q.returncode, clean((q.stdout + q.stderr).strip())[:200], f'p after undo {after!r}', 'EDIT OVERWRITTEN' if after != text else 'edit kept'), []).append(1)
                    finally:
                        if p: p.kill(); p.communicate()
                        shutil.rmtree(d, ignore_errors=True)
                for r, n in rows.items(): print(f'      p before A: {old!r}; edit: {kind}: {len(n)} x {r[6]}\n         A ends with {r[0]}, says {r[1]!r}\n         {r[2]}; undo ends with {r[3]}, says {r[4]!r}; {r[5]}')
        sys.stdout.flush()
if __name__ == '__main__': main()
