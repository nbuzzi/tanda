"""What one save() costs: calls and time. On memory and on a real disk."""
from common import *
import statistics
O = ['--seconds', '0']
def go(base, name, make, code, turns=9):
    out = []; calls = ''
    for i in range(turns):
        d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=base); make(d); subprocess.run(['sync', '-f', d])
        p = tanda(d, 'needs write\n' + code.replace('save();', 'let t = clock(); save(); print(clock() - t);'), *O, wait=600)
        if p.returncode: print('  ', name, p.stderr[:300]); shutil.rmtree(d); return
        out.append(float(p.stdout.split()[0]) * 1000); shutil.rmtree(d)
    if shutil.which('strace'):
        d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=base); make(d); q = subprocess.run(['strace', '-f', '-c', '-o', d + '-s', TANDA, *O, '-e', 'needs write\n' + code], cwd=d, capture_output=True, text=True)
        rows = [l.split() for l in open(d + '-s')][2:-2]; calls = ' | whole program: ' + ', '.join(f'{r[-1] if r[-1] != "" else r[-2]} {r[3]}' for r in sorted(rows, key=lambda r: -int(r[3]))[:9]); os.remove(d + '-s'); shutil.rmtree(d)
    print(f'   {base} {name}: save() {statistics.median(out):.1f} ms in the middle, {min(out):.1f} to {max(out):.1f}, {turns} runs{calls}', flush=True)
def big(d): open(d + '/big', 'wb').write(os.urandom(1 << 20) * 100); put(d, 's', '0')
def many(d): [put(d, f'f/{i}', 'x' * 2000) for i in range(1000)]
print('load', open('/proc/loadavg').read().strip())
for b in ('/dev/shm', '/var/tmp'):
    go(b, '100 MB there, 1 small file changed', big, 'write("s","1"); save();'); go(b, 'nothing large there, 1 small file', lambda d: put(d, 's', '0'), 'write("s","1"); save();')
    go(b, '100 MB moved', big, 'rename("big","big2"); save();', 5); go(b, '100 MB deleted', big, 'remove("big"); save();', 5); go(b, '100 MB replaced by a small text', big, 'write("big","1"); save();', 5)
    go(b, '1000 files changed', many, 'for i in 0..1000 { write(f"f/{i}", "y"); } save();', 5); go(b, '1000 files moved', many, 'for i in 0..1000 { rename(f"f/{i}", f"g{i}"); } save();', 5)
