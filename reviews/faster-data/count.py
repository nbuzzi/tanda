# count.py BIN[,BIN...] SET : counted instructions of user code
import sys,os,re,subprocess,shutil,hashlib,signal
from pathlib import Path
root=Path.cwd(); sys.path.insert(0,str(root/'bench/speed')); import run as bench
bins=sys.argv[1].split(','); which=sys.argv[2]
D=root/'target/bench'; data=D/'data'; data.mkdir(parents=True,exist_ok=True)
perf=shutil.which('perf') and subprocess.run(['perf','stat','-e','instructions:u','true'],capture_output=True,text=True).stderr
perf=bool(perf and re.search(r'[\d,.]+\s+instructions:u',perf))
if not perf and not shutil.which('valgrind'):
    if subprocess.run(['docker','image','inspect','zzr-valgrind'],capture_output=True).returncode:
        subprocess.run(['docker','build','-q','-t','zzr-valgrind','-'],input=b'FROM ubuntu:24.04\nRUN apt-get update -q && apt-get install -qy valgrind\n',check=True)
print('counted by','perf' if perf else 'valgrind callgrind',flush=True)
tree=bench.make_inputs(data)
progs=sorted((root/'bench/speed/tanda').glob('*.tanda')) if which=='bench' else []
subprocess.run([sys.executable,'zz-review/small.py',str(data)],check=True)
if which=='small': progs=sorted(data.glob('*.tanda'))
if which!='small' and which!='bench': progs=[root/'bench/speed/tanda'/(n+'.tanda') for n in which.split(',')]
def count(b,prog):
    shutil.rmtree(data/'.tanda',ignore_errors=True); (data/'out.json').unlink(missing_ok=True)
    if prog.stem=='rename_text': bench.make_tree(data,tree)
    shutil.copy(prog,data/'prog.tanda')
    cmd=[str(root/'target/bin'/b),'--seconds','2000','prog.tanda']
    if perf: full=['perf','stat','-x,','-e','instructions:u',*cmd]
    else:
        v=['valgrind','--tool=callgrind','--callgrind-out-file=/dev/null',*cmd]
        full=v if shutil.which('valgrind') else ['docker','run','--rm','--cpus','2','-m','4g','-u',f'{os.getuid()}:{os.getgid()}','-v',f'{root}/target:{root}/target','-w',str(data),'zzr-valgrind',*v]
    r=subprocess.run(full,capture_output=True,text=True,cwd=data)
    m=re.search(r'(\d+),,instructions:u',r.stderr) if perf else re.search(r'Collected : (\d+)',r.stderr)
    f='tree' if prog.stem=='rename_text' else 'out.json'
    return (int(m[1]) if m else None),r.returncode,hashlib.sha256(r.stdout.encode()).hexdigest()[:8],str(bench.seal(data/f)['sha256'])[:8] if prog.stem in bench.WRITES else ''
for p in progs:
    res=[count(b,p) for b in bins]
    same='same output' if len({r[1:] for r in res})==1 else 'OUTPUT DIFFERS '+str(res)
    print(f'{p.stem:16}',' '.join(f'{b}={r[0]/1e6:.2f}M ({(r[0]/res[0][0]-1)*100:+.1f}%)' if r[0] else f'{b}=?' for b,r in zip(bins,res)),same,flush=True)
