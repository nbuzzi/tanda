from lib import *
LOAD = os.path.join(HERE, 'load.exe' if WIN else 'load')
def load(*a): return subprocess.run([LOAD, *map(str, a)], capture_output=True, text=True).stdout.strip()
print(busy())
HTTP = lambda port: f'''needs listen("{port}")
let l = listen("{port}");
fn serve(s: Tcp) {{
  loop {{
    let first = s.read_line();
    if first.is_none() {{ return; }}
    loop {{ match s.read_line() {{ Some(h) => {{ if h == "" {{ break; }} }}, None => {{ return; }} }} }}
    let body = {{path: first.or("").split(" ")[1], ok: true}}.to_json();
    s.write(f"HTTP/1.1 200 OK\\r\\ncontent-type: application/json\\r\\ncontent-length: {{body.len()}}\\r\\n\\r\\n{{body}}");
  }}
}}
(0..16).par_map(|_| {{ loop {{ let s = l.accept(); let _ = try {{ serve(s) }}; s.close(); }} 1 }})'''
for who in ('tanda', 'rust'):
    port = free()
    p = start(HTTP(port), f'--allow-listen={port}', '--seconds', '300') if who == 'tanda' else subprocess.Popen([LOAD, 'serve', str(port)])
    dial(port).close(); time.sleep(.3)
    for c in (1, 16, 64):
        u = cpu(p.pid); t = time.time(); r = load('http', port, c, 5); print(f'## {who} http {c:3} connections: {r}; server used {(cpu(p.pid)-u)/(time.time()-t):.2f} processors', flush=True)
    r = load('fresh', port, 8, 5); print(f'## {who} http, a connection for each request, 8 clients: {r}', flush=True)
    p.kill(); p.communicate()
    port = free()
    p = start(f'needs listen("{port}")\nlet l = listen("{port}"); loop {{ let s = l.accept(); loop {{ let d = s.read(1000); if d.len() == 0 {{ break; }} s.write(d); }} s.close(); }}', f'--allow-listen={port}', '--seconds', '300') if who == 'tanda' else subprocess.Popen([LOAD, 'echo', str(port)])
    dial(port).close(); time.sleep(.3); print(f'## {who} tcp echo 64 bytes, as fast as it goes: {load("ping", port, 20000, 0)}'); print(f'## {who} tcp echo at 60 per second: {load("ping", port, 300, 16)}', flush=True)
    p.kill(); p.communicate()
port = free()
p = start(f'needs listen("{port}")\nlet u = listen_udp("{port}"); loop {{ let (f, d) = u.receive(); u.reply(f, d); }}', f'--allow-listen={port}', '--seconds', '300'); time.sleep(.5)
print('## tanda udp echo:', load('uping', port, 20000, 0)); print('## tanda udp echo at 60 per second:', load('uping', port, 300, 16)); p.kill(); p.communicate()
for op, body in {'send_to an address': 'u.send_to(at, "x")', 'reply': 'u.reply(at, "x")', 'send_to a name': 'u.send_to(name, "x")'}.items():
    c, o, t = run(f'needs listen, net\nlet s = listen_udp("0"); let u = udp(); let at = f"127.0.0.1:{{s.port()}}"; let name = f"localhost:{{s.port()}}"; u.send_to(at, "x"); let c = clock(); for i in 0..20000 {{ {body}; }} f"{{(clock() - c) / 20000 * 1e6:.1f}} us for each packet"', '--allow-listen', '--allow-net'); print(f'## {op}: {o}')
# waiting
for name, code in {'one accept': 'let l = listen("0"); l.accept()', '16 accepts': 'let l = listen("0"); (0..16).par_map(|_| l.accept().read(1))',
  '200 connections looked at with wait(0)': 'let l = listen("0"); let at = f"127.0.0.1:{l.port()}"; let all = (0..200).map(|_| { let a = connect(at); l.accept() }); loop { for s in all { if s.wait(0) { s.read(1); } } l.wait(0.01); }',
  'a writer that waits for another': 'let l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); let x = "0123456789abcdef".repeat(4000000); (0..16).par_map(|_| a.write(x))'}.items():
    p = start('needs listen, net\n' + code, '--allow-listen', '--allow-net', '--seconds', '30'); time.sleep(2); u = cpu(p.pid); time.sleep(8); print(f'## waiting, {name}: {(cpu(p.pid)-u)/8*100:.2f} % of one processor', flush=True); p.kill(); p.communicate()
# two threads, one socket: who waits is late
print('## a wait() that takes the connection from accept():', run('''needs listen, net
let l = listen("0"); let at = f"127.0.0.1:{l.port()}";
[0, 1, 2].par_map(|i| { if i == 0 { return (0..40).map(|_| { l.accept().close(); 0.0 }).max().or(0.0); }
  if i == 1 { let c = clock(); while clock() - c < 3.0 { l.wait(3.0); } return 0.0; }
  let t = (0..40).map(|_| { let c = clock(); let s = connect(at); s.read(1); s.close(); clock() - c }).sort(); print(f"middle {t[20] * 1000:.1f} ms, longest {t[39] * 1000:.1f} ms"); 0.0 })''', '--allow-listen', '--allow-net')[1][:200])
print(busy())
