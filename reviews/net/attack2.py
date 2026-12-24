# Attacks on the repairs at 015634f. Only the loopback address and names that do not exist.
from lib import *
import resource, signal, itertools
bad = 0
def say(good, name, text):
    global bad; bad += good is False
    print(('look ' if good is None else 'ok   ' if good else 'FAULT'), name + ':', text[:330].replace('\n', ' / '), flush=True)
def end(p, t=60):
    try: out = p.communicate(timeout=t)[0]
    except subprocess.TimeoutExpired: p.kill(); out = b'KILLED ' + p.communicate()[0]
    return p.returncode, out.decode('utf-8', 'replace').strip()
def test(f):
    if len(sys.argv) > 1 and f.__name__ not in sys.argv[1:]: return
    try: f()
    except Exception as e: say(None, f.__name__, f'the test itself failed: {e!r}')

@test
def nested():
    'a failure outside ends the waits of a par_map inside, and the other way round'
    h = 'needs listen, exec("sleep")\nlet l = listen("0"); let u = listen_udp("0");\n'
    R = 'fail("the real error")'
    for name, code in {
        'inner waits, outer fails': f'[0, 1].par_map(|i| {{ if i == 0 {{ [0, 1].par_map(|_| l.accept().read(1).len()).len() }} else {{ u.wait(0.3); {R} }} }})',
        'inner in try, outer fails': f'[0, 1].par_map(|i| {{ if i == 0 {{ let r = try {{ [0, 1].par_map(|_| l.accept().read(1).len()) }}; u.receive(); 1 }} else {{ u.wait(0.3); {R} }} }})',
        'wait after an inner one': f'[0, 1].par_map(|i| {{ if i == 0 {{ let x = [1, 2].par_map(|j| {{ u.wait(0.01); j }}); l.accept(); x.len() }} else {{ u.wait(0.5); {R} }} }})',
        'inner fails, its neighbour waits': f'[0, 1].par_map(|i| {{ [0, 1].par_map(|j| {{ if i == 1 && j == 1 {{ {R} }} else {{ l.accept(); 1 }} }}).len() }})',
        'try around accept, again and again': f'[0, 1].par_map(|i| {{ if i == 0 {{ loop {{ let _ = try {{ l.accept() }}; }} }} else {{ u.wait(0.3); {R} }} }})',
        'wait(100)': f'[0, 1].par_map(|i| {{ if i == 0 {{ wait(100); 1 }} else {{ u.wait(0.3); {R} }} }})',
        'sixteen wait, the last fails': f'(0..16).par_map(|i| {{ if i < 15 {{ l.accept(); 1 }} else {{ u.wait(0.3); {R} }} }})',
        'caught, then all is as before': f'let r = try {{ [0, 1].par_map(|i| {{ if i == 0 {{ l.accept(); 1 }} else {{ {R} }} }}) }}; let c = clock(); u.wait(0.5); if clock() - c < 0.4 {{ fail("wait ended early") }} [0, 1].par_map(|i| {{ u.wait(0.2); if i == 0 {{ {R} }} else {{ 1 }} }})',
        'exec of another (SPEC: is waited for)': f'[0, 1].par_map(|i| {{ if i == 0 {{ exec("sleep", ["2"]); 1 }} else {{ u.wait(0.3); {R} }} }})'}.items():
        c, o, t = run(h + code, '--allow-listen', '--allow-exec=sleep', '--seconds', '8'); say(None if 'neighbour' in name else c == 1 and 'the real error' in o and t < 5, 'nested', f'{name}: {t:.1f} s {o}')

@test
def close_twice():
    'close() from two threads: when it comes back, the port is free'
    P = free(); fails = [0, 0, 0]
    for way in range(3):
        for _ in range(15):
            # 0: one closer; 1: two closers, both listen in turn; 2: closer and waiters of all kinds
            body = {0: 'if i == 1 { l.wait(0.2); l.close(); listen("%d").close(); }' % P, 1: 'if i == 1 { l.wait(0.2); l.close(); } if i == 2 { l.wait(0.21); l.close(); listen("%d").close(); }' % P,
                    2: 'if i == 1 { l.wait(0.2); l.close(); listen("%d").close(); } if i == 2 { let _ = try { l.wait(9) }; }' % P}[way]
            c, o, t = run(f'needs listen("{P}")\nlet l = listen("{P}");\n[0, 1, 2].par_map(|i| {{ if i == 0 {{ let _ = try {{ l.accept() }}; }} {body} i }})', f'--allow-listen={P}', '--seconds', '8'); fails[way] += c != 0; last = o if c else ''
    say(fails == [0, 0, 0], 'close_twice', f'of 15 each failed: one closer {fails[0]}, two closers {fails[1]}, with a wait {fails[2]} {last}')
    c, o, t = run('needs listen, net("127.0.0.1")\nlet l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); let c = clock();\n(0..16).par_map(|i| { if i < 4 { let _ = try { a.read(9) }; } else if i < 8 { let _ = try { loop { a.write("x".repeat(100000)); } }; } else if i < 10 { let _ = try { a.wait_line(9) }; } else { wait(0.3); a.close(); } i }); clock() - c', '--allow-listen', '--allow-net=127.0.0.1')
    say(c == 0 and t < 3, 'close_twice', f'six closers, four readers, four writers on one Tcp: {t:.1f} s {o}')

def server(code, *o): 
    P = free(); return P, start(f'needs listen("{P}"), write("f")\nlet l = listen("{P}");\n' + code, f'--allow-listen={P}', '--seconds', '60', *o)
def flood(c, stop):
    try:
        while not stop.is_set(): c.sendall(b'z' * 65536)
    except OSError: pass

@test
def many_leave():
    'closing: the 65th; the end of a run with 1000 that send for ever, or never read; a stop meanwhile'
    for n in (40, 64, 65, 100, 300):
        # all send 200 KB that nobody reads, and are closed at once; who reads the answer?
        P, p = server(f'let all = (0..{n}).map(|_| l.accept()); for s in all {{ s.read_line(); }} for s in all {{ s.write("answer"); s.close(); }} wait(3)')
        cs = [dial(P) for _ in range(n)]
        def talk(c, got):
            try: c.sendall(b'x\n' + b'y' * 60000); time.sleep(.1); c.sendall(b'y' * 60000)
            except OSError: pass
            try: got.append(c.recv(99) == b'answer')
            except OSError: got.append(False)
        got = []; ts = [threading.Thread(target=talk, args=(c, got)) for c in cs]; [t.start() for t in ts]; [t.join(20) for t in ts]; p.kill(); end(p); [c.close() for c in cs]
        say(None if n > 64 else sum(got) == n, 'many_leave', f'{n} closed at the same moment, each with much unread: {sum(got)} have the answer')
    for how in ('send for ever', 'never read', 'silent'):
        for sig in (None, signal.SIGINT):
            P, p = server('let all = (0..990).map(|_| l.accept()); ' + ('let big = "b".repeat(100000); for s in all { let _ = try { s.write(big) }; }' if how == 'never read' else 'for s in all { s.write("answer"); }') + ' print("end"); ' + ('wait(50)' if sig else '1'))
            cs = [dial(P) for _ in range(990)]; stop = threading.Event()
            if how == 'send for ever': [threading.Thread(target=flood, args=(c, stop), daemon=True).start() for c in cs[:200]]
            time.sleep(2 if sig else 0); t = time.time()
            if sig: p.send_signal(sig)
            m = [0]; 
            while p.poll() is None and time.time() - t < 30: m.append(rss(p.pid)); time.sleep(.05)
            took = time.time() - t; stop.set(); c, o = end(p); [x.close() for x in cs]
            say(took < (3 if sig else 12) and (c == 130 if sig else c == 0), 'many_leave', f'990 open that {how}, {"stop" if sig else "end of the run"}: {took:.1f} s, exit {c}, at most {max(m)} MB, {o[-120:]}')

@test
def pauses():
    'who sends with pauses, or reads late, still gets the whole answer'
    for pause, late in ((.05, 0), (.15, 0), (.3, 0), (1, 0), (0, 1), (0, 3)):
        whole = 0
        for _ in range(3):
            P, p = server('let s = l.accept(); s.read_line(); s.write("a".repeat(1000000)); s.close(); wait(5)'); c = dial(P); got = 0
            try:
                c.sendall(b'x\n')
                for _ in range(4 if pause else 0): c.sendall(b'y' * 1000); time.sleep(pause)
            except OSError: pass
            time.sleep(late)
            try:
                while d := c.recv(65536): got += len(d)
            except OSError: pass
            whole += got == 1000000; p.kill(); end(p); c.close()
        say(whole == 3 if pause < .2 else None, 'pauses', f'pause {pause} s between four parts, reads after {late} s: whole {whole} of 3')
    P, p = server('let s = l.accept(); s.write("a".repeat(1000000));'); c = dial(P); c.settimeout(9); p.wait(20); time.sleep(1); got = 0
    try:
        while d := c.recv(65536): got += len(d)
    except OSError: pass
    say(got == 1000000, 'pauses', f'the program has ended before the other side reads: {got} of 1000000'); end(p)

@test
def files_left():
    'the usual limit of 1024 files of Linux'
    low = lambda: resource.setrlimit(resource.RLIMIT_NOFILE, (1024, 1024))
    P = free(); f = os.path.join(DIR, 'low.tanda')
    open(f, 'w').write(f'''needs listen("{P}"), write("f")
let l = listen("{P}"); let mut all = []; let mut no = "";
while no == "" {{ match try {{ l.accept() }} {{ Ok(s) => {{ all.push(s); }}, Err(e) => {{ no = e; }} }} }}
print(f"{{all.len()}} open, then {{no}}");
for s in all.take(100) {{ s.write("bye"); s.close(); }}
let more = try {{ (0..60).map(|_| l.accept()).len() }}; print(more);
let w = try {{ write("f", "saved"); save(); }}; print(w); print(read("f"));''')
    p = subprocess.Popen([BIN, f'--allow-listen={P}', '--seconds', '60', '--root', DIR, f], cwd=DIR, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, preexec_fn=low)
    cs = []
    try:
        for _ in range(1100): cs.append(dial(P, 400 if not cs else 5))
    except (OSError, SystemExit): pass
    c, o = end(p, 60); say('saved' in o and c == 0, 'files_left', f'{len(cs)} clients, exit {c}: {o}'); [c.close() for c in cs]

@test
def room():
    'many threads that wait for room'
    P, p = server('''let all = (0..1000 - 1).map(|_| l.accept()); print("full");
let got = (0..16).par_map(|i| { if i == 0 { for s in all.take(15) { wait(0.05); s.close(); } 0 } else { match try { l.accept() } { Ok(_) => 1, Err(e) => { print(e); 0 } } } });
print(got.sum()); let c = clock(); let r = try { l.accept() }; print(f"{clock() - c:.2f}"); print(r.is_err()); all[20].close(); l.accept(); "room again"''')
    cs = []
    try:
        for _ in range(1040): cs.append(dial(P, 400 if not cs else 20))
    except (OSError, SystemExit): pass
    c, o = end(p, 60); say(c == 0 and '\n15\n' in '\n' + o and 'room again' in o, 'room', f'{len(cs)} clients, exit {c}: {o}'); [c.close() for c in cs]
    P, p = server('''let all = (0..999).map(|_| l.accept()); print("full"); [0, 1].par_map(|i| { if i == 0 { match try { l.accept() } { Ok(_) => "came", Err(e) => e } } else { wait(0.4); let c = clock(); l.close(); f"{clock() - c:.2f}" } })''')
    cs = [dial(P, 400) for _ in range(1005)]; c, o = end(p, 60); say('closed' in o, 'room', f'close while another waits for room: exit {c}: {o}'); [c.close() for c in cs]

@test
def rules():
    'what the checker refuses, the host would have refused too'
    needs = ['127.0.0.1', '127.1', '127.0.0.1:9', '[::1]', '[::1]:9', 'localhost', 'LOCALHOST:9', 'http://localhost:9', 'http://localhost', '*.localhost', '*.x.invalid', 'x.invalid', 'X.invalid:09', 'ñ.invalid', 'xn--ida.invalid', 'http://127.1:9/a', 'localhost.', '0x7f.1', '*.invalid']
    to = ['127.0.0.1:9', '127.1:9', '0177.0.0.1:9', '[::1]:9', '[0:0::1]:9', 'localhost:9', 'LocalHost:09', 'localhost:10', 'localhost.:9', 'a.localhost:9', 'x.invalid:9', 'a.x.invalid:9', 'ax.invalid:9', 'ñ.invalid:9', 'XN--ida.invalid:9', 'x.invalid.:9', '[::ffff:127.0.0.1]:9']
    n = wrong = loose = 0; os.environ['T_TO'] = ''
    for d, t in itertools.product(needs, to):
        for call in ('connect("%s")', 'get("http://%s/").body', 'udp().send_to("%s", "x")'):
            seen = run(f'needs net("{d}")\n{call % t}', '--allow-net')[1]
            os.environ['T_TO'] = t; hidden = run(f'needs net("{d}"), env("T_TO")\nlet t = env("T_TO").or("");\n' + call.replace('"%s"', 't').replace('"http://%s/"', 'f"http://{t}/"'), '--allow-net', '--allow-env=T_TO')[1]; n += 1
            checker, host = 'C060' in seen, 'R011' in hidden
            if checker and not host: wrong += 1; print('   checker refuses, host allows:', d, '|', call % t, '|', hidden[:120])
            if not checker and ('R011' in seen) != host: print('   differs:', d, '|', call % t, '|', seen[:100], '|', hidden[:100])
            loose += host and not checker
    say(wrong == 0, 'rules', f'{n} pairs, refused only by the checker {wrong}, only by the host {loose}')

@test
def line():
    'wait_line'
    P, p = server('let s = l.accept(); let a = s.wait_line(0.3); let b = s.wait_line(5); let x = s.read_line(); let c = s.wait_line(5); let y = s.read(99); (a, b, x, c, y.text(), s.wait_line(5), s.read_line())')
    c = dial(P); c.sendall(b'ha'); time.sleep(.8); c.sendall(b'lf\r\nre'); time.sleep(.3); c.shutdown(1); r, o = end(p); say(r == 0, 'line', o)

@test
def long_line_again():
    'while c.wait_line(0) { try read_line() } after a line that is too long, or not UTF-8, or a broken connection'
    for name, data, how in (('too long', b'x' * 1200000 + b'\nnext\n', ''), ('not text', b'\xff\xfe\nnext\n', ''), ('the end', b'last', 'end'), ('reset', b'a\n', 'reset'), ('half a line, then a reset', b'whole\nhalf', 'reset'), ('two that are too long', b'x' * 1200000 + b'\n' + b'y' * 3000000 + b'\nnext\n', '')):
        P, p = server('let s = l.accept(); wait(1); let c = clock(); let mut n = 0; let mut no = 0; let mut none = 0; let mut last = ""; while s.wait_line(0) && clock() - c < 2.0 { n += 1; match try { s.read_line() } { Ok(x) => { if x.is_none() { none += 1; } else if none == 0 && n < 9 { print(f"line {x}"); } }, Err(e) => { no += 1; last = e; } } } print(f"{n} turns, {no} errors, {none} ends, {clock() - c:.2f} s, {last}"); let r = try { s.read(4) }; print(r.is_ok()); 1')
        c = dial(P); threading.Thread(target=lambda: c.sendall(data), daemon=True).start(); time.sleep(.6)
        if how == 'end': c.shutdown(1)
        if how == 'reset': c.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('ii', 1, 0)); c.close()
        e, o = end(p); errors = int(o.split(' turns, ')[1].split()[0]) if ' turns, ' in o else -1
        good = {'too long': errors == 1 and 'line next' in o, 'two that are too long': errors == 2 and 'line next' in o, 'not text': errors == 1 and 'line next' in o, 'the end': errors == 0 and 'line last' in o}.get(name, 'half' not in o and errors <= 1)
        say(good, 'long_line_again', f'{name}: exit {e}: {o}')

@test
def stopped_connect():
    'a stop ends connect at once, and the output says one thing'
    f = socket.socket(); f.bind(('127.0.0.1', 0)); f.listen(0); keep = []
    for _ in range(4):
        k = socket.socket(); k.setblocking(False)
        try: k.connect(f.getsockname())
        except OSError: pass
        keep.append(k)
    outs = []
    for i in range(20):
        p = start(f'needs net\nconnect("127.0.0.1:{f.getsockname()[1]}").read(1)', '--allow-net'); time.sleep(.3 + i * .01); t = time.time(); p.send_signal(signal.SIGINT); c, o = end(p); outs.append((c, round(time.time() - t, 1), o))
    say(all(c == 130 and t < 1 and 'R0' not in o for c, t, o in outs), 'stopped_connect', f'20 times, {sorted(set(outs))}')

@test
def saving():
    'save() with connections open: files before the message, for 30 rounds; a failed save; a save by exec; the end of the run'
    f = os.path.join(DIR, 'f'); late = 0
    P, p = server('let s = l.accept(); for i in 0..30 { s.read_line(); write("f", f"round {i}"); save(); s.write(f"saved {i}\\n"); } write("f", "the end"); s.write("bye\\n");')
    c = dial(P); r = c.makefile('rb')
    for i in range(30):
        c.sendall(b'go\n'); r.readline(); late += open(f).read() != f'round {i}'
    r.readline(); rest = r.read(); at_end = open(f).read(); e, o = end(p); say(late == 0 and rest == b'' and at_end == 'the end' and e == 0, 'saving', f'30 rounds, files late {late}; after the end of the connection the file is {at_end!r}; {o[-150:]}')
    open(f, 'w').write('1')
    P, p = server('let s = l.accept(); let a = read("f"); write("f", a + "2"); s.write("ready\\n"); s.read_line(); let r = try { save(); }; s.write(f"{r}\\n"); s.read_line(); write("f", read("f") + "3"); save(); s.write("saved\\n"); s.read_line(); fail("the end")')
    c = dial(P); r = c.makefile('rb'); r.readline(); time.sleep(.05); open(f, 'w').write('another'); c.sendall(b'a\n'); said = r.readline(); there = open(f).read(); c.sendall(b'b\n'); again = r.readline(); then = open(f).read(); c.sendall(b'c\n'); left = r.read(); e, o = end(p)
    say(b'another program' in said and there == 'another' and again == b'saved\n' and then == 'another3' and left == b'' and open(f).read() == 'another3', 'saving', f'a save that fails: {said!r}, {there!r}, then {again!r} {then!r}; exit {e} {o}')
    # an error at the end: files are back before the connection closes
    open(f, 'w').write('old'); back = 0
    for i in range(20):
        P, p = server('let s = l.accept(); write("f", "new"); exec("true"); s.write("x\\n"); s.read_line(); fail("no")'.replace('exec("true"); ', '')); c = dial(P); r = c.makefile('rb'); r.readline(); c.sendall(b'y\n'); r.read(); back += open(f).read() == 'old'; end(p)
    say(back == 20, 'saving', f'after an error the files were as before when the connection closed: {back} of 20')
    # exec and reads in par_map while others wait in accept and read
    c, o, t = run('needs listen, net("127.0.0.1"), exec("true"), write("g")\nlet l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); write("g", "1");\n(0..16).par_map(|i| { if i < 4 { a.wait(3); } else if i < 6 { let _ = try { l.wait(3) }; } else if i == 15 { wait(0.5); b.write("x"); } else { for _ in 0..20 { exec("true"); read("g"); } } i }).len()', '--allow-listen', '--allow-net=127.0.0.1', '--allow-exec=true', '--seconds', '30'); say(c == 0 and t < 10, 'saving', f'exec and read beside waits: {t:.1f} s {o}')

@test
def thirty_send():
    'a stop with 30 clients that keep sending, while the program reads, waits, saves or closes'
    for name, code in {'reads': 'all.par_map(|s| { loop { s.read(65536); } 1 })', 'waits': 'l.accept(); 1', 'saves': 'loop { write("f", clock().text()); save(); }', 'closes': 'for s in all { s.close(); } wait(50)', 'has not saved': 'write("f", "lost"); l.accept(); 1'}.items():
        worst, codes = 0, set()
        for i in range(8):
            open(os.path.join(DIR, 'f'), 'w').write('before'); P, p = server('let all = (0..30).map(|_| l.accept()); ' + code); cs = [dial(P) for _ in range(30)]; stop = threading.Event()
            for c in cs: threading.Thread(target=flood, args=(c, stop), daemon=True).start()
            time.sleep(.5 + i * .05); t = time.time(); p.send_signal(signal.SIGINT)
            e, o = end(p, 30); worst = max(worst, time.time() - t); stop.set(); [c.close() for c in cs]; codes.add((e, o[-90:] if name != 'saves' else 'saved' in o))
            left = [x for x in os.listdir(DIR) if 'tanda-tmp' in x]
            if left or name == 'has not saved' and open(os.path.join(DIR, 'f')).read() != 'before': codes.add('FILES WRONG')
        say(worst < 1.5 and all(c[0] == 130 for c in codes) and 'FILES WRONG' not in codes, 'thirty_send', f'{name}: slowest of 8 stops {worst:.2f} s, {codes}')
print('faults:', bad)
