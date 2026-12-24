from lib import *
N = '--allow-net=127.0.0.1'; L = '--allow-listen'
HEAD = 'needs listen, net("127.0.0.1")\n'
def feed(name, chunks, body, gap=0.0, quiet=False):
    port = free(); p = start(f'needs listen("{port}")\nlet l = listen("{port}"); let s = l.accept();\n{body}', f'--allow-listen={port}', '--seconds', '20')
    c = dial(port); c.settimeout(20)
    try:
        for ch in chunks:
            c.sendall(ch)
            if gap: time.sleep(gap)
        c.shutdown(socket.SHUT_WR)
    except OSError as e: pass
    o = p.communicate()[0].decode('utf-8', 'replace').strip(); c.close()
    if not quiet: print(f'## {name}: exit {p.returncode} {o[:260]!r}')
    return o
E_ = lambda x: 'match try { ' + x + ' } { Ok(v) => f"{v}", Err(e) => "ERR " + e }'
LINES = 'let mut out = []; loop { match s.read_line() { Some(x) => { out.push(x); }, None => { break; } } } out.to_json()'
feed('lines', [b'a\r\nb\n\n\r\nc\rd\n\0\nlast'], LINES); feed('last with cr', [b'a\r'], LINES); feed('cr and lf apart', [b'a\r', b'\nb'], LINES, .1); feed('nothing', [], LINES)
feed('bad utf8 and on', [b'\xff\xfe\nnext\n'], f'[{E_("s.read_line().or(chr)")}, {E_("s.read_line().or(chr)")}].to_json()'.replace('chr', '"none"'))
feed('cut character', ['ñ'.encode()[:1], 'ñ'.encode()[1:] + b'\n'], f'let a = s.read(1); let b = {E_("a.text()")}; (b, s.read(9).len())', .1)
M = 1 << 20
for n in [M - 1, M, M + 1, M + 4000, M + 8191, M + 8192, M + 8193, M + 9000, M + 16384, 2 * M]:
    res = {}
    for k in range(6):
        o = feed('', [b'x' * n + b'\n'], E_('s.read_line().map(|x| x.len()).or(-1)'), quiet=True); res[o[:60]] = res.get(o[:60], 0) + 1
    print(f'## line of 1 MB {n - M:+d}: {res}')
feed('read sizes', [b'x' * 300000], '[1, 65536, 65537, 1000000000000, 9223372036854775807].map(|n| { s.wait(0.2); s.read(n).len() }).to_json()')
for n in ['0', '-1', '-9223372036854775808']: feed('read ' + n, [b'x'], f's.read({n})')
for x in ['-1', '-0.0', '0.0/0.0', '1.0/0.0', '1e19']: feed('wait ' + x, [b'x'], f's.wait({x})')
UD = HEAD + 'let s = listen_udp("0"); let u = udp(); let at = f"127.0.0.1:{s.port()}";\n'
show('udp sizes', UD + '[0, 1, 1472, 65507].map(|n| { u.send_to(at, "x".repeat(n)); let (f, d) = s.receive(); s.reply(f, d); (d.len(), u.receive().1.len()) }).to_json()', N, L)
for n in (65508, 70000): show(f'udp {n}', UD + f'u.send_to(at, "x".repeat({n}))', N, L)
show('udp unused', 'let u = udp(); u.receive()'); show('udp unused port', 'let u = udp(); u.port()'); show('udp unused wait', 'let u = udp(); u.wait(0.1)')
show('udp reply to unknown', UD + 's.reply("127.0.0.1:9", "x")', N, L); show('udp reply nonsense', UD + 's.reply("x", "x")', N, L)
show('udp v6 from v4', 'needs net\n' + 'let u = udp(); u.send_to("127.0.0.1:9", "x"); u.send_to("[::1]:9", "x")', '--allow-net')
show('udp far after near', 'needs net\n' + 'let u = udp(); u.send_to("127.0.0.1:9", "x"); u.send_to("192.0.2.1:9", "x")', '--allow-net')
show('nobody takes it', 'needs net\n' + 'let u = udp(); u.send_to("127.0.0.1:9", "x"); u.send_to("127.0.0.1:9", "x"); u.wait(0.2)', '--allow-net')
show('udp to a stranger that answers', HEAD + 'let s = listen_udp("0"); let o = listen_udp("0"); let u = udp(); u.send_to(f"127.0.0.1:{s.port()}", "x"); let (f, _) = s.receive(); o.send_to(f, "evil"); (u.wait(0.3), match try { u.reply(f"127.0.0.1:{o.port()}", "x") } { Ok(_) => "sent", Err(e) => e })', N, L)
show('large both ways', HEAD + 'let l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); let x = "0123456789abcdef".repeat(4000000);\n[0, 1].par_map(|i| { if i == 0 { a.write(x); a.close(); return 0; } let mut n = 0; loop { let d = b.read(1000000); if d.len() == 0 { break; } n += d.len(); } n })', N, L)
# answers, then closes, with what was sent not read
def unread(extra, answer, n=20):
    port = free(); lost = {}
    p = start(f'''needs listen("{port}")
let l = listen("{port}"); let body = "y".repeat({answer});
for _ in 0..{n} {{ let s = l.accept(); s.read_line(); s.write("HTTP/1.1 413 Too large\\r\\nconnection: close\\r\\ncontent-length: {answer}\\r\\n\\r\\n" + body); s.close(); }}''', f'--allow-listen={port}')
    for _ in range(n):
        c = dial(port); c.settimeout(10); got = 0
        try:
            c.sendall(b'POST / HTTP/1.1\r\n' + b'x' * extra); time.sleep(.05)
            while True:
                d = c.recv(65536)
                if not d: r = 'whole' if got > answer else 'short'; break
                got += len(d)
        except OSError as e: r = type(e).__name__ + (' after all' if got > answer else ' LOST')
        c.close(); lost[r] = lost.get(r, 0) + 1
    p.kill(); p.communicate(); print(f'## answer {answer} with {extra} bytes not read: {lost}', flush=True)
for ex in (0, 100, 200000, 3000000):
    for an in (20, 100000, 1000000): unread(ex, an)
