"""Two programs add 1 to the same file, each inside of try, and try again after R010. No addition may be lost."""
from common import *
turns, extra, rounds = int(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
code = f'''needs write
let me = args()[0]; let mut done = 0; let mut again = 0;
while done < {turns} {{
  let r = try {{ write("n", f"{{read("n").trim().int() + 1}}\\n"); for i in 0..{extra} {{ write(f"{{me}}/{{i}}", f"{{done}}\\n"); }} save() }};
  match r {{ Ok(_) => {{ done += 1; }}, Err(e) => {{ again += 1; if !e.contains("changed by someone else") {{ print(e); }} }} }}
}}
print(f"{{me}} done {{done}} again {{again}}");'''
for r in range(rounds):
    base = sys.argv[4] if len(sys.argv) > 4 else BASE
    d = tempfile.mkdtemp(prefix='tanda-rvsave-', dir=base); put(d, 'n', '0\n')
    ps = [subprocess.Popen([TANDA, '--seconds', '0', '-e', code, '--', m], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) for m in 'AB']
    out = [p.communicate()[0] for p in ps]
    want, have = 2 * turns, open(d + '/n').read().strip()
    u = tanda(d, None, 'undo')
    print(f'additions said to be saved: {want}, in the file: {have} | undo: {u.returncode} {u.stderr.strip()[:120]} |', *[' / '.join(sorted(set(o.splitlines()))[:4])[:300] for o in out], flush=True)
    shutil.rmtree(d)
