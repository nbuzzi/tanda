from lib import *
import signal
N = '--allow-net=127.0.0.1'; L = '--allow-listen'
HEAD = 'needs listen, net("127.0.0.1")\n'
PAIR = HEAD + 'let l = listen("0"); let at = f"127.0.0.1:{l.port()}"; let a = connect(at); let b = l.accept();\n'
show('copies', PAIR + 'let c = a; let r = [{s: a, n: 1}]; let m = {"x": a}; let o = Some(a); r[0].s.close(); m["x"].close(); c.close(); (a == c, a == b, match try { c.write("x") } { Ok(_) => "ok", Err(e) => e }, match try { a.read(1) } { Ok(_) => "ok", Err(e) => e }, match o { Some(s) => match try { s.wait(0) } { Ok(_) => "ok", Err(e) => e }, None => "" }, b.read(5).len(), match try {b.read_line()} {Ok(None) => "none", Ok(_) => "some", Err(e) => e})', N, L)
show('try closes nothing', PAIR + 'let _ = try { a.write("x\\n"); fail("no") }; b.read_line()', N, L)
def peer(name, body, *opts, wait=5):
    s = socket.socket(); s.bind(('127.0.0.1', 0)); s.listen(5); s.settimeout(20); port = s.getsockname()[1]
    p = start(f'needs net("127.0.0.1"), listen\nlet s = connect("127.0.0.1:{port}"); s.write("hi");\n{body}', N, L, *opts)
    c, _ = s.accept(); c.settimeout(20); t = time.time()
    got = b''
    try:
        while True:
            d = c.recv(100)
            if not d: end = 'EOF'; break
            got += d
    except Exception as e: end = repr(e)
    t2 = time.time() - t; out = p.communicate()[0].decode().strip().replace(DIR, 'DIR')
    print(f'## {name}: peer got {got} then {end} after {t2:.2f}s; exit {p.returncode}: {out[:200]}')
peer('end', '1'); peer('error', 'fail("x")'); peer('list index', 'let x = [1]; x[7]'); peer('time', 'loop { }', '--seconds', '1'); peer('steps', 'loop { }', '--steps', '100000')
peer('inside of a list', 'let all = [{x: Some(s)}]; 1'); peer('in par_map', '[1, 2].par_map(|i| if i == 1 { fail("x") } else { s.read(1).len() })')
peer('memory limit', 'let mut t = "xxxxxxxx"; loop { t += t; }'); peer('depth', 'fn f(n: Int) -> Int { f(n + 1) + 1 }\nf(0)')
# 1000 open
port = free()
srv = f'''needs listen("{port}")
let l = listen("{port}");
let mut all = [];
print("up");
loop {{
  let r = try {{ all.push(l.accept()); 1 }};
}}'''
p = start(srv, f'--allow-listen={port}', '--seconds', '30'); cs = []; t = time.time()
try:
    for i in range(1100): cs.append(dial(port, 50 if i == 0 else 1) if i else dial(port)) 
except (SystemExit, OSError) as e: print('stopped at', i, repr(e))
time.sleep(.5); print('1000 idle connections:', len(cs), 'server alive' if p.poll() is None else 'server dead', f'{time.time()-t:.1f}s')
if p.poll() is None: p.kill()
print(p.communicate()[0].decode()[-300:])
for c in cs: c.close()
