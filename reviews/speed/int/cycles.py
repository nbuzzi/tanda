# Cycles of the whole process, runs in turns; also how busy the machine was during each round
import ctypes as c, subprocess, sys, statistics as s, os
k=c.windll.kernel32; k.QueryProcessCycleTime.argtypes=[c.c_void_p,c.POINTER(c.c_uint64)]
def sysload():
    a=[c.c_uint64() for _ in range(3)]; k.GetSystemTimes(*map(c.byref,a)); return a[0].value,a[1].value+a[2].value
here=os.path.dirname(os.path.abspath(__file__)); bins=os.path.join(here,'..','win','bin')
rounds=int(sys.argv[1]); names=sys.argv[2:]; got={}; out={}
progs=['int_loop','int_var']; a=sysload()
for i in range(rounds):
    for p in progs:
        for n in (names if i%2 else names[::-1]):
            q=subprocess.Popen([os.path.join(bins,f'tanda-{n}.exe'),'run',os.path.join(here,p+'.tanda')],stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
            text=q.communicate()[0]; v=c.c_uint64(); assert k.QueryProcessCycleTime(int(q._handle),c.byref(v)); assert q.returncode==0,text
            assert out.setdefault(p,text)==text,(n,p,text)
            got.setdefault((p,n),[]).append(v.value/5e6)
b=sysload(); print('machine busy %.0f%%'%(100*(1-(b[0]-a[0])/(b[1]-a[1]))))
for (p,n),v in sorted(got.items()): print(f'{p:9} {n:6} cycles per turn: least {min(v):.1f} median {s.median(v):.1f} most {max(v):.1f} ({len(v)} runs)')
