from lib import *
import signal
N = '--allow-net=127.0.0.1'; L = '--allow-listen'
HEAD = 'needs listen, net("127.0.0.1")\n'
PAIR = HEAD + 'let l = listen("0"); let at = f"127.0.0.1:{l.port()}"; let a = connect(at); let b = l.accept();\n'
show('item 0 waits for item 1, which fails', HEAD + 'let l = listen("0");\n[0, 1].par_map(|i| { if i == 0 { return l.accept().read(1).len(); } fail("the real error") })', L, N, '--seconds', '6')
show('the other way', HEAD + 'let l = listen("0");\n[0, 1].par_map(|i| { if i == 1 { return l.accept().read(1).len(); } fail("the real error") })', L, N, '--seconds', '6')
# waits and how they end
full = socket.socket(); full.bind(('127.0.0.1', 0)); full.listen(0); keep = []
for _ in range(4):
    k = socket.socket(); k.setblocking(False)
    try: k.connect(full.getsockname())
    except OSError: pass
    keep.append(k)
fp = full.getsockname()[1]
W = {'accept': HEAD + 'let l = listen("0"); print("up"); l.accept()', 'read': PAIR + 'a.read(1)', 'read_line': PAIR + 'b.write("half"); a.read_line()', 'wait': PAIR + 'a.wait(1e300)',
 'write': PAIR + 'let x = "0123456789abcdef".repeat(4000000); a.write(x)', 'connect': HEAD + f'connect("127.0.0.1:{fp}")', 'receive': HEAD + 'listen_udp("0").receive()',
 'par_map all': PAIR + '(0..16).par_map(|i| if i % 4 == 0 { l.accept().read(1).len() } else if i % 4 == 1 { a.read(1).len() } else if i % 4 == 2 { b.write("0123456789abcdef".repeat(4000000)); 1 } else { listen_udp("0").receive().1.len() })'}
for n, code in W.items():
    show('time ' + n, code, L, N, '--seconds', '2')
    if WIN: continue
    p = start(code, L, N, '--seconds', '60'); time.sleep(1.2); t = time.time(); p.send_signal(signal.SIGINT)
    try: o = p.communicate(timeout=20)[0]
    except subprocess.TimeoutExpired: p.kill(); o = b'HANGS'
    print(f'   ctrl-c {n}: {time.time()-t:.3f}s exit {p.returncode} {o[:100]}')
# connect takes ages to a full backlog
show('connect with room in time', W['connect'], L, N, '--seconds', '45')
# close, then listen on the same port while another thread waited
port = free(); bad = 0; O = []
for i in range(10):
    c, o, t = run(f'''needs listen("{port}")
let l = listen("{port}");
[0, 1].par_map(|i| {{ if i == 0 {{ return match try {{ l.accept(); }} {{ Ok(_) => "came", Err(e) => e }}; }}
  l.wait(0.2); l.close(); let again = listen("{port}"); "again" }})''', f'--allow-listen={port}', '--seconds', '10')
    bad += c != 0; O.append(o)
print('## listen again right after close(), another thread waiting: failed', bad, 'of 10:', O[0][:300])
bad = 0
for i in range(10):
    c, o, t = run(f'needs listen("{port}")\nlet l = listen("{port}"); l.close(); let m = listen("{port}"); m.port()', f'--allow-listen={port}'); bad += c != 0
print('   without another thread: failed', bad, 'of 10')
# a stranger in front of the good packet
c, o, t = show('wait(0) with a stranger in front', HEAD + '''let s = listen_udp("0"); let other = listen_udp("0"); let u = udp();
u.send_to(f"127.0.0.1:{s.port()}", "x"); let (from, _) = s.receive();
let out = (0..200).map(|_| {
  other.send_to(from, "stranger"); s.reply(from, "good");
  let first = u.wait(0); let second = u.wait(0); let got = u.receive().1.text();
  (first, second, got)
});
let wrong = out.filter(|x| !x.0).len(); let twice = out.filter(|x| !x.1).len();
let bad = out.filter(|x| x.2 != "good").len();
f"first wait(0) false {wrong} of 200, second false {twice}, strangers received {bad}"''', L, N)
# one byte at a time, half closed, reset
def client(name, act, body, *opts):
    port = free(); p = start(f'needs listen("{port}")\nlet l = listen("{port}"); let s = l.accept();\n{body}', f'--allow-listen={port}', *opts)
    c = dial(port); t = time.time(); r = None
    try: r = act(c)
    except Exception as e: r = repr(e)
    o = p.communicate()[0].decode().strip(); print(f'## {name} {time.time()-t:.2f}s client: {str(r)[:150]}\n   exit {p.returncode} {o[:300]}')
E_ = lambda x: 'match try { ' + x + ' } { Ok(v) => f"{v}", Err(e) => "ERR " + e }'
def slow(c):
    for b in b'hello\n': c.sendall(bytes([b])); time.sleep(.1)
    return c.recv(10)
client('a byte at a time', slow, 'let x = s.read_line(); s.write("ok"); x')
def half(c): c.sendall(b'abc'); c.shutdown(socket.SHUT_WR); time.sleep(.3); return c.recv(100)
client('half closed', half, 'let x = (s.read_line(), s.read_line(), s.read(5).len(), s.wait(0)); s.write("still"); x')
def reset(c): c.sendall(b'abc'); time.sleep(.1); c.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('hh' if WIN else 'ii', 1, 0)); c.close()
client('reset after data', reset, f'while !s.wait(0.05) {{}} let r = listen_none(); fn listen_none() -> Int {{ 1 }}\nlet c0 = clock(); while clock() - c0 < 0.4 {{ }} [{E_("s.read(2).text()")}, {E_("s.read(2).text()")}, {E_("s.read(2).text()")}, {E_("s.write(chr)")}]'.replace('s.write(chr)', 's.write("x")'))
def aborted(c): return 1
port = free(); p = start(f'needs listen("{port}")\nlet l = listen("{port}"); let c0 = clock(); while clock() - c0 < 1.0 {{ }}\nlet s = l.accept(); [{E_("s.read(2).text()")}]', f'--allow-listen={port}', '--seconds', '4')
c = dial(port); reset(c); print('## reset before accept', p.communicate()[0].decode()[:200])
