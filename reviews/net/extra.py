from lib import *
N = '--allow-net=127.0.0.1'; L = '--allow-listen'
HEAD = 'needs listen, net("127.0.0.1")\n'
PAIR = HEAD + 'let l = listen("0"); let at = f"127.0.0.1:{l.port()}"; let a = connect(at); let b = l.accept();\n'
for _ in range(5): show('16 writers do not mix, 16 readers get whole lines', PAIR + '''let out = (0..16).par_map(|i| { if i < 8 { for j in 0..200 { a.write(f"{i}-{j}-" + "abcdefghij".repeat(i * 500) + "\\n"); } return []; }
 (0..200).map(|_| b.read_line().or("")) }).flatten();
let bad = out.filter(|x| { let p = x.split("-"); p.len() != 3 || p[2] != "abcdefghij".repeat(p[0].int() * 500) }).len(); (out.len(), out.unique().len(), bad)''', L, N)
show('close in another thread', PAIR + '''let u = listen_udp("0");
let t = [0, 1, 2, 3].par_map(|i| { let c = clock(); if i == 3 { l.wait(0.5); a.close(); l.close(); u.close(); return "closed"; }
 let e = if i == 0 { try { a.read(1); } } else if i == 1 { try { l.accept(); } } else { try { u.receive(); } }; match e { Ok(_) => "came", Err(m) => f"{m} after {clock() - c:.3f}" } }); t''', L, N)
show('17 items, the first waits for the last', HEAD + 'let l = listen("0"); let at = f"127.0.0.1:{l.port()}"; (0..17).par_map(|i| if i < 16 { l.accept().read(1).len() } else { (0..16).map(|_| connect(at)).len() }).len()', L, N, '--seconds', '3')
show('16 items', HEAD + 'let l = listen("0"); let at = f"127.0.0.1:{l.port()}"; (0..16).par_map(|i| if i < 15 { l.accept().read(1).len() } else { let all = (0..15).map(|_| connect(at)); all.each(|s| s.close()); 0 }).len()', L, N, '--seconds', '5')
# redirections and a proxy
def web(answer):
    s = socket.socket(); s.bind(('127.0.0.1', 0)); s.listen(20); hits = []
    def go():
        while True:
            c, _ = s.accept(); hits.append(c.recv(4096).split(b'\r\n')[0]); c.sendall(answer()); c.close()
    threading.Thread(target=go, daemon=True).start(); return s.getsockname()[1], hits
ok = lambda: b'HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok'
target, seen = web(ok)
for to in (f'http://127.0.0.1:{target}/', f'http://LOCALHOST:{target}/', f'http://0x7f.1:{target}/', f'//[::ffff:127.0.0.1]:{target}/', f'http://localhost.:{target}/'):
    p1, _ = web(lambda: f'HTTP/1.1 302 x\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n'.encode())
    seen.clear(); print('redirect to', to.replace(str(target), 'T'), '|', run(f'needs net\nget("http://localhost:{p1}/").body', f'--allow-net=localhost:{p1}')[1][:230].replace(str(target), 'T').replace(str(p1), 'P'), '| hits', len(seen))
seen.clear(); os.environ['http_proxy'] = os.environ['HTTP_PROXY'] = f'http://127.0.0.1:{target}'
print('proxy of the environment |', run('needs net\nget("http://allowed.invalid/secret").body', '--allow-net=allowed.invalid')[1][:200], '| the address that is not allowed got', seen)
del os.environ['http_proxy']; os.environ.pop('HTTP_PROXY', None)
# 16 silent clients and a server of 16 threads
port = free()
p = start(f'needs listen("{port}")\nlet l = listen("{port}");\n(0..16).par_map(|_| {{ loop {{ let s = l.accept(); let r = try {{ s.read_line(); s.write("ok\\n") }}; s.close(); }} 1 }})', f'--allow-listen={port}', '--seconds', '12')
cs = [dial(port) for _ in range(16)]; time.sleep(.5); c = dial(port); c.sendall(b'hello\n'); c.settimeout(5); t = time.time()
try: print('17th client:', c.recv(9), f'{time.time()-t:.2f}s')
except OSError as e: print('17th client:', repr(e), f'after {time.time()-t:.1f}s')
p.kill(); p.communicate()
