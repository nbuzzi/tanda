from lib import *
print(busy())
# small reads that are kept
for size in (1, 100):
    port = free()
    p = start(f'needs listen("{port}")\nlet l = listen("{port}"); let s = l.accept(); let mut all = []; for i in 0..20000 {{ all.push(s.read(65536)); s.write("k"); }} s.read(1); all.map(|x| x.len()).sum()', f'--allow-listen={port}')
    c = dial(port); a = rss(p.pid); c.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    for i in range(20000):
        try: c.sendall(b'x' * size); c.recv(1)
        except OSError as e: print('broke at', i, e); break
        if i in (4999, 19999): print(f'## {i+1} reads of {size} byte kept in a list: {rss(p.pid)} MB, before {a} MB', flush=True)
    c.close(); print(p.communicate()[0].decode()[:200], 'exit', p.returncode)
# 100,000 connections, one after the other
port = free()
p = start(f'''needs listen("{port}")
let l = listen("{port}");
(0..16).par_map(|_| {{ loop {{ let s = l.accept(); if let Some(x) = s.read_line() {{ s.write(x); if x == "stop" {{ fail("stop") }} }} s.close(); }} 1 }})''', f'--allow-listen={port}', '--seconds', '600')
dial(port).close(); t = time.time(); done = 0
def many(n, k):
    global done
    for i in range(n):
        s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('ii', 0, 0)); s.bind((f'127.0.{k+1}.1', 0)); s.connect(('127.0.0.1', port)); s.sendall(b'a\n'); assert s.recv(9) == b'a'; s.recv(9); s.close(); done += 1
ts = [threading.Thread(target=many, args=(12500, k)) for k in range(8)]
for x in ts: x.start()
while any(x.is_alive() for x in ts): print(f'   {done} connections {rss(p.pid)} MB {fds(p.pid)} fds {threads(p.pid)} threads {time.time()-t:.0f}s', flush=True); time.sleep(5)
print(f'## 100k accepted: {done} {rss(p.pid)} MB {fds(p.pid)} fds {threads(p.pid)} threads {time.time()-t:.1f}s {done/(time.time()-t):.0f}/s')
p.kill(); p.communicate()
# 100,000 from the program
s = socket.socket(); s.bind(('127.0.0.1', 0)); s.listen(200); sp = s.getsockname()[1]
def srv():
    while True:
        try: c, _ = s.accept(); c.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('ii', 1, 0)); c.recv(9); c.close()
        except OSError: pass
threading.Thread(target=srv, daemon=True).start()
t = time.time(); p = start(f'needs net("127.0.0.1")\nfor i in 0..100000 {{ let s = connect("127.0.0.1:{sp}"); s.write("a\\n"); s.read(9999); s.close(); }}'.replace('s.read(9999);', 'let _ = try { s.read(9999) };'), '--allow-net=127.0.0.1', '--seconds', '600')
n = 0
while p.poll() is None:
    try: m = (rss(p.pid), fds(p.pid), threads(p.pid))
    except OSError: break
    if n % 5 == 0: print('   ', f'{time.time()-t:.0f}s', m, flush=True)
    n += 1; time.sleep(1)
print('## 100k connects', m, f'{time.time()-t:.1f}s', p.communicate()[0].decode()[:200])
