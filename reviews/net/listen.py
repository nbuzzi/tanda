from lib import *
P = free()
places = ['P','localhost:P','LOCALHOST:P','127.0.0.1:P','127.1:P','[::1]:P','0.0.0.0:P','[::]:P','[::ffff:0.0.0.0]:P','[::ffff:127.0.0.1]:P','0x0:P','0:P','*:P',':P','localhost.:P','+P','0P',' P','127.0.0.2:P','0','[::1%1]:P','https://localhost:P']
# never ::/0.0.0.0 allowed, so nothing public can be opened
for a in ['P', '[::1]:P', '0', None]:
    opts = ['--allow-listen=' + a.replace('P', str(P))] if a else []
    for fn in ('listen', 'listen_udp'):
        items = ', '.join(json.dumps(p.replace('P', str(P))) for p in places)
        c, o, t = run(f'needs listen\nlet out = [{items}].map(|x| match try {{ let l = {fn}(x); l.close(); "LISTENS" }} {{ Ok(v) => v, Err(e) => e }}); out.to_json()', *opts, '--all')
        print(f'### allow {a} {fn} exit {c}')
        try: res = json.loads(o.splitlines()[-1])
        except Exception: print(o[:400]); continue
        for p, r in zip(places, res): print(f'   {p:24} {r.replace(str(P), "P")[:190]}')
show('needs wider', f'needs listen("0.0.0.0:{P}")\n1', f'--allow-listen={P}')
show('plan', f'needs listen\nlisten("{P}")', f'--allow-listen={P}', '--plan')
show('plan udp', 'udp()', '--plan')
show('plan connect', f'needs net\nconnect("localhost:{P}")', '--allow-net', '--plan')
show('test: no grant', f'needs listen\ntest "a" {{ listen("{P}").close() }}', cmd=['test'])
show('test: grant', f'needs listen\ntest "a" {{ let l = listen("{P}"); }}\ntest "b" {{ let l = listen("{P}"); assert l.port() == {P} }}\ntest "c" {{ let l = listen("{P}"); fail("x") }}\ntest "d" {{ let l = listen("{P}"); }}', f'--allow-listen={P}', cmd=['test'])
open(os.path.join(DIR, 'srv.tanda'), 'w').write(f'needs listen("{P}")\nfn go() -> Int {{ let l = listen("{P}"); l.port() }}')
open(os.path.join(DIR, 'cl.tanda'), 'w').write('fn go(a: Str) -> Tcp { connect(a) }')
show('used file, not declared', 'use "srv.tanda";\ngo()', f'--allow-listen={P}')
show('used file, declared', f'use "srv.tanda";\nneeds listen("{P}")\ngo()', f'--allow-listen={P}')
show('used file connects, not declared', f'use "cl.tanda";\ngo("localhost:{P}")', '--allow-net')
show('used file connects, declared other', f'use "cl.tanda";\nneeds net("localhost:1")\ngo("localhost:{P}")', '--allow-net')
show('declared narrower', f'needs net("localhost:1")\nlet p = "localhost:{P}"; connect(p)', '--allow-net')
for d, x in [('127.0.0.1','127.1:9'),('[::1]:9','[0:0::1]:9'),('ñandú.example','xn--and-6ma2c.example:9'),('LOCALHOST','localhost:9'),('localhost:9','localhost:09'),('http://localhost:9','localhost:9'),('http://localhost:9','localhost:10')]:
    show(f'checker {d} / {x}', f'needs net("{d}")\nconnect("{x}")', '--allow-net')
# MCP
def mcp(code, *opts):
    p = subprocess.Popen([BIN, 'mcp', *opts, '--root', DIR], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    def send(o): p.stdin.write((json.dumps(o) + '\n').encode()); p.stdin.flush()
    send({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"x","version":"1"}}}); p.stdout.readline()
    send({"jsonrpc":"2.0","method":"notifications/initialized"})
    send({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tanda","arguments":{"code":code}}})
    r = p.stdout.readline().decode(); p.stdin.close(); p.wait(20); return r.strip()[:500]
print('mcp none  ', mcp(f'needs listen\nlisten("{P}").port()'))
print('mcp none c', mcp(f'needs net\nconnect("localhost:{P}")'))
print('mcp allow ', mcp(f'needs listen("{P}")\nlisten("{P}").port()', f'--allow-listen={P}'))
print('mcp wider ', mcp(f'needs listen("0.0.0.0:{P}")\nlisten("0.0.0.0:{P}").port()', f'--allow-listen={P}'))
