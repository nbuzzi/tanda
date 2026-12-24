"""For a computer with Windows:  python review/win_two.py PATH\\TO\\tanda.exe [swap circle undo_kills case]
Kills save and undo right after the first change that is seen, so nearly every kill is in the middle. HITS=n in the environment is how many of them for each part (25).
Works only in a temporary folder of its own and stops only what it started."""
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

def seal(p):
    # os.stat asks only for attributes: it does not open the contents and is not in the way of a rename
    try: x=os.stat(p); return (x.st_ino,x.st_size)
    except OSError: return None
def wait_change(paths,before,p,limit=30):
    t=time.perf_counter(); n=0
    while time.perf_counter()-t<limit:
        for q in paths:
            if seal(q)!=before[q]:
                x=time.perf_counter()+random.random()*.005
                while time.perf_counter()<x: pass
                return True,n
        n+=1
        if n%200==0 and p.poll() is not None: return False,n
    return False,n
def stay(d):
    'after everything is taken back, 24 small runs: do more than 20 runs stay?'
    note=''
    for i in range(24):
        r=run(d,W+f'write("other","{i}x");')
        if r.returncode: return 'STAY: a later run failed: '+one(r)[:150]
        if i==23: note=' '.join(x for x in (r.stdout+r.stderr).split() if 'undo/' not in x)[:140]
    try: l=[x for x in os.listdir(d+'/.tanda/undo')]
    except OSError as e: return 'STAY: '+repr(e)
    q=[x for x in l if x.isdigit() or x.split('.')[0].split('-')[0].isdigit()]; return f'stay: {len(l)} entries in undo, {len(q)} of runs'+(' | note: '+note if note else '')
def loop(what,one_try,goal=int(os.environ.get('HITS','25')),limit=400):
    n=40; end=time.time()+limit; total=collections.Counter(); hits=0; group=collections.Counter()
    while time.time()<end and hits<goal:
        hit,notes=one_try(n); hits+=hit; group['tries']+=1; group['hits']+=hit; total[f'n={n}: tries']+=1; total[f'n={n}: in the middle']+=hit
        for x in notes: total[x]+=1
        if n==40 and group['tries']==25 and group['hits']<8: n=400
    print('  ',what,'IN THE MIDDLE',hits,dict(total),flush=True)
def kills(name,code):
    def one_try(n):
        d=new(); all=set(); out=[]
        for x in 'abc':
            for i in range(n): s=f'{x}{i:07d}'; put(f'{d}/{x}{i}',s,True); all.add(s)
        paths=[f'{d}/{x}{i}' for x in 'ab' for i in (0,n//2,n-1)]; before={q:seal(q) for q in paths}
        p=subprocess.Popen([T,*O,'-e',W+f'loop {{ for i in 0..{n} {{ {code} }} save(); }}'],cwd=d,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
        seen,_=wait_change(paths,before,p); early=p.poll(); p.kill(); e=p.communicate()[1]
        if early is not None: out.append('ended by itself: '+e.strip()[:160])
        if not seen: out.append('no change was seen')
        miss=all-set(files(d).values()); out.append('after the kill: '+('all in the folder' if not miss else 'some at no name in the folder'))
        o=run(d,W+'write("other","1"); save();'); cut='cut in the middle' in o.stdout+o.stderr
        if o.returncode: out.append('next run: '+one(o)[:160])
        out.append('after one more run: all somewhere' if all<=set(files(d,True).values()) else 'LOST')
        u=[run(d,None,'undo') for _ in range(2)]; out.append('after two undo: '+('all in the folder' if all<=set(files(d).values()) else 'SOME MISSING IN THE FOLDER'))
        for x in u:
            if x.returncode: out.append('undo: '+' '.join(y for y in one(x).split() if 'undo/' not in y)[:110])
        out.append(stay(d)); shutil.rmtree(d,ignore_errors=True); return cut,[('cut | ' if cut else 'not cut | ')+x for x in out]
    loop(name,one_try)
def undo_kills():
    def one_try(n):
        d=new()
        for x in 'abc':
            for i in range(n): put(f'{d}/{x}{i}',f'{x}{i:07d}',True)
        start=files(d); r=run(d,W+f'for i in 0..{n} {{ rename(f"a{{i}}","t"); rename(f"b{{i}}",f"a{{i}}"); rename("t",f"b{{i}}"); write(f"c{{i}}","new"); }} save();')
        if r.returncode: return False,['the run failed: '+one(r)[:150]]
        paths=[f'{d}/{x}{i}' for x in 'abc' for i in (0,n//2,n-1)]; before={q:seal(q) for q in paths}
        p=subprocess.Popen([T,'undo'],cwd=d,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); seen,_=wait_change(paths,before,p); p.kill(); p.wait(); s=files(d)
        o=run(d,W+'write("other","1"); save();')
        for _ in range(4):
            u=run(d,None,'undo')
            if u.returncode: break
        s2=files(d); st=stay(d); mid=s!=start and any(s.get(k)==start[k] for k in start); shutil.rmtree(d,ignore_errors=True)
        return mid,[('killed in the middle' if mid else 'before or after')+(' -> start' if s2==start else ' -> NOT START: '+one(u)[:120]),st]
    loop('undo_kills',one_try)
def case():
    'rename that changes only the case: in one step, and in two steps with a save between'
    for name,code in (('one step','rename("a0","A0");'),('two steps','rename("a0","t"); save(); rename("t","A0");'),('two steps without save','rename("a0","t"); rename("t","A0");')):
        d=new(); put(d+'/a0','text',True); r=run(d,W+code); print(f'   {name}: exit {r.returncode}, {one(r)!r}, names {[x for x in os.listdir(d) if x!=".tanda"]}',flush=True)
        for j in range(3):
            u=run(d,None,'undo'); print(f'      undo {j+1}: exit {u.returncode}, {one(u)[:150]!r}, names {[x for x in os.listdir(d) if x!=".tanda"]}',flush=True)
            if u.returncode: break
PARTS={'swap':lambda:kills('swap','rename(f"a{i}","t"); rename(f"b{i}",f"a{i}"); rename("t",f"b{i}");'),'circle':lambda:kills('circle','rename(f"a{i}","t"); rename(f"b{i}",f"a{i}"); rename(f"c{i}",f"b{i}"); rename("t",f"c{i}");'),'undo_kills':undo_kills,'case':case}
try:
    print(run(root,None,'--version').stdout.strip())
    for name,f in PARTS.items():
        if only and name not in only: continue
        try: f()
        except Exception as e: print('EXCEPTION',repr(e)[:300],flush=True)
finally: shutil.rmtree(root,ignore_errors=True)
